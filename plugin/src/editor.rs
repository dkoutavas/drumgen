//! The 8-bit editor: clean, playful, NES-era clarity. Built with nih_plug_egui.
//!
//! GUI is read-only on params via ParamSetter (begin/set/end). No audio-thread
//! work. The theme is installed once in the build closure.

use nih_plug::prelude::*;
use nih_plug_egui::resizable_window::ResizableWindow;
use nih_plug_egui::{create_egui_editor, egui};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use crate::engine::midi_math::PPQ;
use crate::export;
use crate::jam;
use crate::params::{self, DrumgenParams, Part, SlotGen};
use crate::pattern::Pattern;

// ── Sweetie-16 derived palette ──
const BG: egui::Color32 = egui::Color32::from_rgb(0x1A, 0x1C, 0x2C);
const PANEL: egui::Color32 = egui::Color32::from_rgb(0x33, 0x3C, 0x57);
const ACCENT_A: egui::Color32 = egui::Color32::from_rgb(0xA7, 0xF0, 0x70); // lime
const ACCENT_B: egui::Color32 = egui::Color32::from_rgb(0xFF, 0xCD, 0x75); // butter
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xF4, 0xF4, 0xF4);
const DIM: egui::Color32 = egui::Color32::from_rgb(0x94, 0xB0, 0xC2);
// Step-grid velocity shades (lime ramp derived from ACCENT_A).
const GRID_MID: egui::Color32 = egui::Color32::from_rgb(0x6E, 0xA0, 0x4B);
const GRID_FAINT: egui::Color32 = egui::Color32::from_rgb(0x3E, 0x5C, 0x38);

/// Space between the window edge and the controls.
const MARGIN: f32 = 8.0;

fn install_theme(ctx: &egui::Context) {
    // Pixel font, installed once.
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "pixel".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!("../assets/PressStart2P-Regular.ttf"))),
    );
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(fam).or_default().insert(0, "pixel".to_owned());
    }
    ctx.set_fonts(fonts);

    use egui::{FontFamily, FontId, TextStyle};
    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (TextStyle::Heading, FontId::new(16.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(8.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(8.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(8.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(8.0, FontFamily::Monospace)),
    ]
    .into();
    style.interaction.selectable_labels = false;

    // 8-bit visuals: hard corners, 2px borders, flat fills, no shadows.
    let corner = egui::CornerRadius::ZERO;
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL;
    v.window_corner_radius = corner;
    v.menu_corner_radius = corner;
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    v.selection.bg_fill = ACCENT_A;
    v.selection.stroke = egui::Stroke::new(2.0f32, BG);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = corner;
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(2.0f32, PANEL);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(2.0f32, TEXT);
    v.widgets.inactive.bg_fill = PANEL;
    v.widgets.inactive.weak_bg_fill = PANEL;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(2.0f32, TEXT);
    v.widgets.inactive.fg_stroke = egui::Stroke::new(2.0f32, TEXT);
    v.widgets.hovered.bg_fill = PANEL;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(2.0f32, ACCENT_B);
    v.widgets.hovered.fg_stroke = egui::Stroke::new(2.0f32, TEXT);
    v.widgets.active.bg_fill = ACCENT_A;
    v.widgets.active.bg_stroke = egui::Stroke::new(2.0f32, ACCENT_A);
    v.widgets.active.fg_stroke = egui::Stroke::new(2.0f32, BG);
    style.visuals = v;

    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(8.0, 6.0);
    style.spacing.interact_size = egui::vec2(24.0, 24.0);
    ctx.set_style(style);

    ctx.options_mut(|o| o.tessellation_options.feathering = false);
}

/// `value` moved by `delta`, wrapped into `[0, count)`.
fn step(value: i32, delta: i32, count: i32) -> i32 {
    (value + delta).rem_euclid(count.max(1))
}

/// Put a loop-or-song choice into the three numbers behind it.
fn set_part(s: &mut SlotGen, part: Part) {
    match part {
        Part::Loop => s.song = 0,
        Part::Written(song) => s.song = song,
        Part::Generated(_, seed) => s.form_seed = seed,
    }
    s.form = if let Part::Generated(form, _) = part { form } else { 0 };
}

/// One host gesture per drag: begin on press, end on release. Begin/set/end in
/// every frame made each frame its own undo/automation entry.
fn drag_gesture(setter: &ParamSetter, p: &impl Param, resp: &egui::Response) {
    if resp.drag_started() {
        setter.begin_set_parameter(p);
    }
    if resp.drag_stopped() {
        setter.end_set_parameter(p);
    }
}

/// Write what the user changed into the host params. `held` = a mouse button is
/// down, so the change comes from a drag and `drag_gesture` frames it. A click
/// arrives on release and is a gesture of its own.
fn write_params(setter: &ParamSetter, params: &DrumgenParams, now: SlotGen, edit: SlotGen, held: bool) {
    // SONG goes first and FORM last: FORM overrides SONG, so if the audio
    // thread looks between two writes, it finds the old choice or the new one.
    for (p, was, to) in [
        (&params.style, now.style, edit.style),
        (&params.bars, now.bars, edit.bars),
        (&params.seed, now.seed, edit.seed),
        (&params.meter, now.meter, edit.meter),
        (&params.fill, now.fill, edit.fill),
        (&params.song, now.song, edit.song),
        (&params.form_seed, now.form_seed, edit.form_seed),
        (&params.form, now.form, edit.form),
    ] {
        if was == to {
            continue;
        }
        if held {
            setter.set_parameter(p, to);
        } else {
            setter.begin_set_parameter(p);
            setter.set_parameter(p, to);
            setter.end_set_parameter(p);
        }
    }
    for (p, was, to) in [
        (&params.humanize, now.humanize, edit.humanize),
        (&params.swing, now.swing, edit.swing),
    ] {
        if was != to {
            setter.set_parameter(p, to);
        }
    }
}

/// What the editor did to the pads. A playing pad is edited in place, so this
/// is how you get the kept sound back.
#[derive(Default)]
struct PadEdits {
    /// Per pad: the sound before the first edit, and the sound after the last.
    edits: [Option<(SlotGen, SlotGen)>; params::BANK_SLOTS],
    /// Bit i = pad i changed and is not regenerated yet.
    unheard: u16,
}

impl PadEdits {
    /// The sound UNDO EDITS goes back to, None when there is nothing to undo.
    /// A pad that was cleared, kept again or restored since does not hold what
    /// the last edit left, so its old sound is forgotten.
    fn kept(&self, pad: usize, now: SlotGen) -> Option<SlotGen> {
        self.edits[pad].filter(|&(kept, left)| left == now && kept != now).map(|(kept, _)| kept)
    }

    /// Write an edit into the pad, and have it regenerated. HUMANIZE and SWING
    /// wait for the mouse button: a drag is 60 edits a second, and the ear needs
    /// only the last one.
    fn write(&mut self, bank: &params::BankShared, pad: usize, now: SlotGen, edit: SlotGen, held: bool) {
        if edit != now {
            self.edits[pad] = Some((self.kept(pad, now).unwrap_or(now), edit));
            bank.lock().slots[pad] = Some(params::SlotSnapshot::of(edit, &bank.styles));
            self.unheard |= 1 << pad;
        }
        let only_feel = SlotGen { humanize: now.humanize, swing: now.swing, ..edit } == now;
        if self.unheard != 0 && !(held && only_feel) {
            bank.bump(self.unheard);
            self.unheard = 0;
        }
    }
}

/// One button of a "pick one" group; the picked one is lit.
fn choice(ui: &mut egui::Ui, label: &str, picked: bool, hint: &str) -> bool {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(if picked { BG } else { TEXT }))
            .fill(if picked { ACCENT_B } else { PANEL }),
    )
    .on_hover_text(tip(hint))
    .clicked()
}

/// How long the part is and what shape it takes: a loop with its bars and
/// fills, or a song from one of the layouts. `plays` is the length of the
/// pattern that these controls made, None while something else plays.
fn part_row(ui: &mut egui::Ui, s: &mut SlotGen, last_song: &mut Option<Part>, plays: Option<usize>) {
    let part = Part::of(s.song, s.form, s.form_seed);
    let looping = part == Part::Loop;
    if !looping {
        *last_song = Some(part);
    }
    let mut pick = None;
    let every = params::fill_of(s.fill);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if choice(ui, "LOOP", looping, "a groove that repeats. You set its length and its fills") {
            pick = Some(Part::Loop);
        }
        if choice(ui, "SONG", !looping, "a whole song: sections that build, stop and change, \
            with their own fills. Pick a layout, then step through its songs")
            && looping
        {
            pick = Some(last_song.unwrap_or(Part::first(1)));
        }
        ui.add_space(8.0);

        if looping {
            let bars = s.bars;
            let hint = format!("loop length: {bars} bars (1 to 16)");
            ui.label(egui::RichText::new("BARS").color(DIM)).on_hover_text(tip(&hint));
            if ui.button("◀").clicked() {
                s.bars = (bars - 1).max(1);
            }
            ui.add_sized([24.0, 24.0], egui::Label::new(bars.to_string())).on_hover_text(tip(&hint));
            if ui.button("▶").clicked() {
                s.bars = (bars + 1).min(16);
            }
            ui.add_space(8.0);
            let hint = "a fill is a short drum break that closes a phrase";
            ui.label(egui::RichText::new("FILL").color(DIM)).on_hover_text(tip(hint));
            for i in 0..params::FILLS.len() as i32 {
                let label = params::fill_label(i).to_uppercase();
                if choice(ui, &label, s.fill == i, hint) {
                    s.fill = i;
                }
            }
        } else {
            for layout in params::layouts() {
                let first = Part::first(layout);
                let hint = format!("{}. Opens on: {}", params::layout_about(layout), first.label());
                let label = params::layout_label(layout).to_uppercase();
                if choice(ui, &label, part.layout() == layout, &hint) {
                    pick = Some(first);
                }
            }
        }
    });

    // Same height in both modes, so the grids below never jump.
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        let length = plays.map(|n| format!(" · {n} bars")).unwrap_or_default();
        if looping {
            let bars = s.bars as usize;
            let nth = if every == 2 { "2nd".to_string() } else { format!("{every}th") };
            let line = match (every, plays) {
                (0, _) => format!("repeats {bars} bars · no fill"),
                (_, Some(n)) if n != bars => {
                    format!("plays {bars} bars as a loop of {n}, so that every {nth} bar is a fill")
                }
                _ => format!("repeats {bars} bars · every {nth} bar is a fill"),
            };
            ui.label(egui::RichText::new(line).color(DIM));
            return;
        }
        ui.spacing_mut().item_spacing.x = 4.0;
        let (back, on) = (part.previous(), part.next());
        if ui
            .add_enabled(back.is_some(), egui::Button::new("◀"))
            .on_hover_text(tip("the song before this one in the layout"))
            .on_disabled_hover_text(tip("this is the first song in the layout"))
            .clicked()
        {
            pick = back;
        }
        if ui
            .add_enabled(on.is_some(), egui::Button::new("▶"))
            .on_hover_text(tip("the next song in the layout: the hand-written ones first, \
                then a new generated one with every click"))
            .on_disabled_hover_text(tip("this is the last of your own songs"))
            .clicked()
        {
            pick = on;
        }
        ui.add_space(4.0);
        let origin = match part {
            Part::Generated(..) => "generated",
            _ => "written by hand",
        };
        ui.label(format!("{} · {origin}{length}", part.label())).on_hover_text(tip(
            match part {
                Part::Generated(..) => "the same layout and number give the same song every \
                    time, in the CLI too (--form, --form-seed)".to_string(),
                _ => params::song_str(s.song).to_string(),
            },
        ));
    });

    if let Some(part) = pick {
        set_part(s, part);
    }
}

/// All the styles, filed by kind of drumming. Returns the pool name of a
/// clicked one. It stays open after a pick, so that you can try several while
/// the music plays.
fn style_panel(ui: &mut egui::Ui, current: &str, open: &mut bool) -> Option<&'static str> {
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("DONE").clicked() {
                *open = false;
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let line = format!("{}: {}", params::style_label(current), params::style_about(current));
                ui.add(egui::Label::new(egui::RichText::new(line).color(DIM)).truncate());
            });
        });
    });
    // Everything fits at the default size. A smaller window scrolls.
    egui::ScrollArea::vertical().show(ui, |ui| {
        for row in params::STYLE_FAMILIES.chunks(3) {
            ui.columns(row.len(), |columns| {
                for (ui, (family, styles)) in columns.iter_mut().zip(row) {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(family.to_uppercase()).color(ACCENT_B));
                    ui.add_space(2.0);
                    for &(pool, label, about) in *styles {
                        let picked = pool == current;
                        let button = egui::Button::new(
                            egui::RichText::new(label).color(if picked { BG } else { TEXT }),
                        )
                        .fill(if picked { ACCENT_B } else { PANEL })
                        .stroke(egui::Stroke::NONE)
                        .min_size(egui::vec2(ui.available_width(), 22.0))
                        .truncate();
                        if ui.add(button).on_hover_text(tip(format!("{label}: {about}"))).clicked() {
                            pick = Some(pool);
                        }
                    }
                }
            });
        }
    });
    pick
}

/// A labelled ◀ value ▶ stepper. Returns the chosen delta (-1/0/+1).
/// `hint` is the hover text on the title and the value: what it is now, and
/// what a click does.
fn stepper(ui: &mut egui::Ui, label: &str, value: &str, value_width: f32, hint: &str) -> i32 {
    let mut delta = 0;
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).color(DIM)).on_hover_text(tip(hint));
        ui.horizontal(|ui| {
            if ui.button("◀").clicked() {
                delta = -1;
            }
            ui.add_sized(
                [value_width, 24.0],
                egui::Label::new(egui::RichText::new(value).color(TEXT)),
            )
            .on_hover_text(tip(hint));
            if ui.button("▶").clicked() {
                delta = 1;
            }
        });
    });
    delta
}

/// A vertical pixel "knob": drag to change a 0..1 value. Draws a stack of
/// square cells that light up to the current value.
fn pixel_knob(ui: &mut egui::Ui, label: &str, value: &mut f32, hint: &str) -> egui::Response {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).color(DIM)).on_hover_text(tip(hint));
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, PANEL);
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(2.0f32, TEXT), egui::StrokeKind::Inside);

        let cells = 5;
        let lit = (*value * cells as f32).round() as i32;
        let inner = rect.shrink(4.0);
        let ch = inner.height() / cells as f32;
        for i in 0..cells {
            let from_bottom = cells - 1 - i;
            let y = inner.top() + i as f32 * ch;
            let cell = egui::Rect::from_min_size(
                egui::pos2(inner.left(), y + 1.0),
                egui::vec2(inner.width(), ch - 2.0),
            );
            let on = from_bottom < lit;
            painter.rect_filled(cell, 0.0, if on { ACCENT_A } else { BG });
        }

        if resp.dragged() {
            *value = (*value - resp.drag_delta().y / 100.0).clamp(0.0, 1.0);
        }
        ui.label(egui::RichText::new(format!("{:>3.0}%", *value * 100.0)).color(TEXT));
        resp.on_hover_text(tip(hint))
    })
    .inner
}

/// Draggable seed readout: horizontal/vertical drag scrubs it.
/// `acc` carries sub-pixel drag remainder across frames (slow drags register).
fn seed_drag(ui: &mut egui::Ui, seed: &mut i32, acc: &mut f32) -> egui::Response {
    let hint = format!(
        "seed {seed:04} names this take: same seed and settings, same notes. Drag to scrub"
    );
    ui.vertical(|ui| {
        ui.label(egui::RichText::new("SEED").color(DIM)).on_hover_text(tip(&hint));
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(64.0, 24.0), egui::Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, PANEL);
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(2.0f32, TEXT), egui::StrokeKind::Inside);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{seed:04}"),
            egui::FontId::proportional(8.0),
            TEXT,
        );
        if resp.dragged() {
            *acc += resp.drag_delta().x - resp.drag_delta().y;
            let steps = *acc as i32;
            *acc -= steps as f32;
            *seed = step(*seed, steps, 10000);
        } else {
            *acc = 0.0;
        }
        resp.on_hover_text(tip(&hint))
    })
    .inner
}

// ── Step-grid pattern preview ──

const GRID_LANES: usize = 6;
const LANE_LABELS: [&str; GRID_LANES] = ["CRASH", "RIDE", "HATS", "TOMS", "SNARE", "KICK"];
// The widest bar the plugin can be in: 15/4 = 60 sixteenths. That is the cap
// `songs.txt` enforces (1..=15 beats) and the cap on a normalized host meter,
// so no reachable bar is clamped. It was 24, which clamped 7/4 (28) and made
// every hit past column 23 pile into the last cell at full velocity.
const MAX_COLS: usize = 64;

/// GM drum note → grid lane (top to bottom: crash, ride, hats, toms, snare, kick).
fn lane_of(note: u8) -> Option<usize> {
    match note {
        49 | 50 | 57 | 58 | 52 | 61 | 55 | 56 | 59 => Some(0), // crashes/china/splash/fx
        51 | 53 | 54 => Some(1),                               // ride family
        42 | 46 | 32 | 44 => Some(2),                          // hihats
        48 | 47 | 45 | 43 | 41 => Some(3),                     // toms
        38 | 37 => Some(4),                                    // snare
        36 => Some(5),                                         // kick
        _ => None,
    }
}

/// Bar-1 sixteenth grid: max note-on velocity per (lane, column), plus the
/// number of sixteenth columns the bar actually has (capped at MAX_COLS).
fn grid_cells(pattern: &Pattern, bar: usize) -> ([[u8; MAX_COLS]; GRID_LANES], usize) {
    let mut grid = [[0u8; MAX_COLS]; GRID_LANES];
    let start = pattern.bar_starts.get(bar).copied().unwrap_or(0);
    let end = pattern
        .bar_starts
        .get(bar + 1)
        .copied()
        .unwrap_or(pattern.total_ticks);
    let sixteenth = PPQ / 4;
    let len = (end - start).max(1);
    let ncols = ((len + sixteenth - 1) / sixteenth).clamp(1, MAX_COLS as i64) as usize;
    for ev in &pattern.events {
        if !ev.is_note_on || ev.tick < start || ev.tick >= end {
            continue;
        }
        if let Some(lane) = lane_of(ev.note) {
            // Round to the nearest sixteenth so humanized jitter stays on-cell.
            let col = ((ev.tick - start + sixteenth / 2) / sixteenth) as usize;
            let col = col.min(ncols - 1);
            grid[lane][col] = grid[lane][col].max(ev.velocity);
        }
    }
    (grid, ncols)
}

/// Reduce the audio thread's published playhead TICK into this pattern
/// snapshot's bar index. Re-reduction (mod total_ticks) guards the pending-
/// swap window where the audio thread's pattern length differs from the GUI
/// snapshot. -1 = stopped.
fn ph_bar_of(tick: i64, pattern: &Pattern) -> i64 {
    if tick < 0 {
        return -1;
    }
    let t = tick.rem_euclid(pattern.total_ticks.max(1));
    (pattern.bar_starts.partition_point(|&b| b <= t) as i64 - 1).max(0)
}

/// How far through its bar the playhead is, 0 to 1.
fn through_bar(tick: i64, pattern: &Pattern) -> f32 {
    let bar = ph_bar_of(tick, pattern).max(0) as usize;
    let t = tick.rem_euclid(pattern.total_ticks.max(1));
    let start = pattern.bar_starts.get(bar).copied().unwrap_or(0);
    let end = pattern.bar_starts.get(bar + 1).copied().unwrap_or(pattern.total_ticks);
    ((t - start) as f32 / (end - start).max(1) as f32).clamp(0.0, 1.0)
}

/// What the drummer does next: (line text, hot). `ph_bar` is the 0-based
/// playhead bar (-1 = stopped -> None). Song mode walks the section map;
/// loop mode counts down to the next fill bar. Pure — unit tested.
fn telegraph(
    sections: &[(String, i32, String)],
    total_bars: usize,
    ph_bar: i64,
    fill_every: i32,
) -> Option<(String, bool)> {
    if ph_bar < 0 || total_bars == 0 {
        return None;
    }
    let bar = (ph_bar as usize % total_bars) as i32 + 1; // 1-based

    if !sections.is_empty() {
        // Song mode: current section + what's next (wrapping to the top).
        let mut cum = 0;
        for (i, (name, bars, _)) in sections.iter().enumerate() {
            let start = cum + 1;
            cum += bars;
            if bar <= cum {
                let (next_name, _, _) = &sections[(i + 1) % sections.len()];
                let left = cum - bar + 1; // bars remaining incl. current
                let hot = bar == start; // just landed on this section
                let line = if hot {
                    format!("▶ {} NOW", name.to_uppercase())
                } else {
                    format!("{} ▶ {} IN {}", name.to_uppercase(), next_name.to_uppercase(), left)
                };
                return Some((line, hot || left == 1));
            }
        }
        return None;
    }

    if fill_every > 0 {
        // Loop mode: count down to the next fill bar (bar % fill_every == 0).
        if bar % fill_every == 0 {
            return Some(("▶ FILL NOW".to_string(), true));
        }
        let left = fill_every - (bar % fill_every);
        return Some((format!("FILL IN {}", left), left == 1));
    }
    None
}

/// The bank's line: a queued slot outranks the section/fill countdown, because
/// it is the thing the player just asked for. Pure — unit tested.
fn telegraph_bank(queued: i32) -> Option<(String, bool)> {
    (queued >= 0).then(|| (format!("▶ PAD {} NEXT BAR", queued + 1), true))
}

/// The 16-slot pattern bank: keep the current sound, trigger it later.
///
/// Reads the audio thread's `active`/`queued` atomics for display and writes
/// `trigger` for a click. Storing locks the bank outright — this is the GUI
/// thread, and the audio side only ever `try_lock`s.
fn bank_row(
    ui: &mut egui::Ui,
    params: &DrumgenParams,
    blink_on: bool,
    save_msg: &mut String,
) {
    let bank = &params.bank;
    let active = bank.active.load(Ordering::Relaxed);
    let queued = bank.queued.load(Ordering::Relaxed);
    // A pad is only playable once the audio thread holds its pattern; showing
    // every stored pad as ready would promise a trigger that cannot fire yet.
    let ready = bank.ready.load(Ordering::Relaxed);

    ui.horizontal(|ui| {
        // Tight gaps: the label, 16 pads and SAVE JAM must fit the default
        // window. A wider row pushes every right-aligned control off the edge.
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(egui::RichText::new("KEEP").color(DIM)).on_hover_text(tip(
            "click an empty pad to keep what is playing: the pad that is playing, \
             or the knobs when none is. Pads save with the project",
        ));

        // One lock per frame for the masks and the pad summaries (GUI
        // thread; the audio side only ever try_locks).
        let (filled_mask, summaries): (u16, Vec<Option<String>>) = {
            let guard = bank.lock();
            let sums = (0..params::BANK_SLOTS).map(|i| guard.slot(i).map(slot_summary)).collect();
            (guard.filled_mask(), sums)
        };
        // The first empty pad looks like a button: that is where the next
        // sound goes. Any other empty pad takes it too.
        let next_empty = summaries.iter().position(Option::is_none);
        let mut keep_in: Option<usize> = None;
        let mut clear: Option<usize> = None;

        for (i, holds) in summaries.iter().enumerate() {
            let filled = filled_mask & (1 << i) != 0;
            let is_ready = ready & (1 << i) != 0;
            let is_active = i as i32 == active;
            let is_queued = i as i32 == queued;
            let (rect, resp) = ui.allocate_exact_size(
                egui::vec2(28.0, 24.0),
                egui::Sense::click(),
            );
            let state = pad_state(filled, is_ready, is_active);
            let fill = pad_fill(state, is_queued && blink_on);
            ui.painter().rect_filled(rect, egui::CornerRadius::ZERO, fill);
            // The playing pad gets a hard border: on a pixel panel a shade-only
            // difference is not a difference.
            if is_active || is_queued || next_empty == Some(i) {
                ui.painter().rect_stroke(
                    rect,
                    egui::CornerRadius::ZERO,
                    egui::Stroke::new(2.0_f32, TEXT),
                    egui::StrokeKind::Inside,
                );
            }
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if next_empty == Some(i) { "+".to_string() } else { format!("{}", i + 1) },
                egui::FontId::new(8.0, egui::FontFamily::Proportional),
                if is_active || (is_queued && blink_on) {
                    BG
                } else if filled || next_empty == Some(i) {
                    TEXT
                } else {
                    DIM
                },
            );

            let resp = resp.on_hover_text(tip(pad_hint(
                i + 1,
                state,
                is_queued,
                holds.as_deref(),
            )));
            if resp.clicked() {
                if filled {
                    // slot+1, so 0 can mean "nothing pending".
                    bank.trigger.store(i as i32 + 1, Ordering::Relaxed);
                } else {
                    keep_in = Some(i);
                }
            }
            if resp.secondary_clicked() {
                clear = Some(i);
            }
        }

        // SAVE JAM: export the performance, not the pattern. Lit once
        // something played: every pass opens with an entry.
        let jam_entries = bank.jam.snapshot();
        let has_jam = !jam_entries.is_empty();
        // Always clickable: a greyed button that cannot say why it is greyed
        // is a worse answer than a click that explains what is missing.
        let jam_btn = ui
            .button(egui::RichText::new("SAVE JAM").color(if has_jam { TEXT } else { DIM }))
            .on_hover_text(if has_jam {
                "export what you just played as one .mid, from the first loop\n\
                 to the last pad, + a cue sheet of its time signatures\n\
                 (~/drumgen_output). Stop the transport first."
            } else {
                "nothing recorded yet — press play, then click pads to switch\n\
                 between them. Stop, and this saves the performance."
            });
        if jam_btn.clicked() {
            // GUI thread: locking the mirror outright is the contract (the
            // audio thread only ever try_locks it).
            let slots = bank.slot_view.lock().unwrap_or_else(|e| e.into_inner());
            *save_msg = match jam::stitch(&jam_entries, &slots[..]) {
                Some((pat, segs)) => {
                    let cues = jam::cue_sheet(
                        &segs,
                        &pat,
                        bank.jam.truncated(),
                        jam::had_gaps(&jam_entries),
                    );
                    match export::save_jam(&pat, &cues) {
                        Ok(path) => {
                            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
                            format!("SAVED {name} + cues")
                        }
                        Err(e) => format!("JAM SAVE FAILED: {e}"),
                    }
                }
                None => "JAM: nothing recorded yet — press play first".to_string(),
            };
        }

        if let Some(i) = keep_in {
            let knobs = || params::SlotSnapshot::of(SlotGen::of(params), &bank.styles);
            // The pad that is playing if one is, else the knobs.
            let snapshot = {
                let guard = bank.lock();
                params::store_source(active, &guard.slots, knobs)
            };
            bank.lock().slots[i] = Some(snapshot);
            bank.bump(1 << i);
        }
        if let Some(i) = clear {
            bank.lock().slots[i] = None;
            bank.bump(1 << i);
        }
    });
}

// ── Help: hover texts and pad states ──

/// Hover text with room between wrapped lines: Press Start 2P has no line
/// gap, so at 8px two wrapped lines touch.
fn tip(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into()).line_height(Some(12.0))
}
// Every hover names the control's STATE and what a click DOES. The text and
// colour builders are pure, so tests read them without a window.

/// What a pad holds, in one line: "Fugazi · seed 0042 · 7/8 · Maze 7919".
fn slot_summary(s: &params::SlotSnapshot) -> String {
    let mut parts = vec![params::style_label(&s.style_name).to_string(), format!("seed {:04}", s.seed)];
    if s.meter != 0 {
        parts.push(params::meter_label(s.meter));
    }
    if s.form > 0 {
        let shape = params::FORM_SHAPES.get(s.form as usize).map(|f| f.0).unwrap_or("?");
        parts.push(format!("{shape} {:04}", s.form_seed));
    } else if !s.song_name.is_empty() {
        parts.push(s.song_name.clone());
    } else {
        parts.push(format!("{} bars", s.bars));
    }
    parts.join(" · ")
}

/// What a pad is doing. Decides its colour and its hover text.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PadState {
    Empty,
    /// Stored, its pattern still being generated: a click queues it.
    Generating,
    Ready,
    Playing,
}

fn pad_state(filled: bool, ready: bool, active: bool) -> PadState {
    if active {
        PadState::Playing
    } else if ready {
        PadState::Ready
    } else if filled {
        PadState::Generating
    } else {
        PadState::Empty
    }
}

/// A pad's fill.
fn pad_fill(state: PadState, queued_blink: bool) -> egui::Color32 {
    if queued_blink {
        return ACCENT_B;
    }
    match state {
        PadState::Empty => PANEL,
        PadState::Generating => GRID_FAINT,
        PadState::Ready => GRID_MID,
        PadState::Playing => ACCENT_A,
    }
}

/// Hover text for pad `n` (1-based): what it holds and what a click does now.
fn pad_hint(n: usize, state: PadState, queued: bool, holds: Option<&str>) -> String {
    let holds = holds.unwrap_or("");
    if queued {
        return format!("pad {n}: {holds}. Takes over at the next bar");
    }
    match state {
        PadState::Empty => format!("pad {n} is empty. Click: keep what is playing here"),
        PadState::Generating => format!(
            "pad {n}: {holds}. Still generating: click now and it plays at the next bar once ready \
             · right-click: clear"
        ),
        PadState::Ready => format!(
            "pad {n}: {holds}. Click, or send MIDI note {}: play from the next bar · right-click: clear",
            n + 35
        ),
        PadState::Playing => format!(
            "pad {n} is playing: {holds}. The controls above change this pad. Click it to go \
             back to the settings you had before the pads · right-click: clear"
        ),
    }
}

// ── The timeline: what plays now, and what comes next ──

/// One block of the timeline: a section of a song, or one bar of a loop.
#[derive(Debug, PartialEq)]
struct Block {
    /// First bar, 0-based.
    start: usize,
    bars: usize,
    /// The section type; in a loop "fill" for a fill bar and "" for the rest.
    kind: String,
    meter: (i32, i32),
    /// The cell that plays there; "" in a loop. A song form asks for a section
    /// type, but not every style has a cell of that type, so the cell is the
    /// honest answer to "what am I hearing".
    cell: String,
}

/// Cut a pattern into timeline blocks. Every bar is in exactly one block.
fn blocks(pattern: &Pattern, fill_every: i32) -> Vec<Block> {
    let total = pattern.bar_starts.len().saturating_sub(1).max(1);
    if pattern.sections.is_empty() {
        return (0..total)
            .map(|bar| {
                let fill = fill_every > 0 && (bar as i32 + 1) % fill_every == 0;
                Block {
                    start: bar,
                    bars: 1,
                    kind: if fill { "fill" } else { "" }.to_string(),
                    meter: meter_at(pattern, bar),
                    cell: String::new(),
                }
            })
            .collect();
    }
    let mut start = 0;
    pattern
        .sections
        .iter()
        .map(|(kind, bars, cell)| {
            let block = Block {
                start,
                bars: *bars as usize,
                kind: kind.clone(),
                meter: meter_at(pattern, start),
                cell: cell.clone(),
            };
            start += block.bars;
            block
        })
        .collect()
}

/// The time signature of a bar (0-based): a song changes meter on the way.
fn meter_at(pattern: &Pattern, bar: usize) -> (i32, i32) {
    let number = bar as i32 + 1;
    pattern
        .time_signatures
        .iter()
        .find(|ts| ts.bar_start <= number && number <= ts.bar_end)
        .or(pattern.time_signatures.first())
        .map_or((4, 4), |ts| (ts.numerator, ts.denominator))
}

/// Fill and text colour of a block, from the same 16-colour palette.
fn block_colours(kind: &str) -> (egui::Color32, egui::Color32) {
    let rgb = egui::Color32::from_rgb;
    match kind {
        "intro" | "outro" => (rgb(0x56, 0x6C, 0x86), TEXT),
        "atmospheric" => (rgb(0x3B, 0x5D, 0xC9), TEXT),
        "build" => (rgb(0x25, 0x71, 0x79), TEXT),
        "verse" => (rgb(0x38, 0xB7, 0x64), BG),
        "drive" => (rgb(0xEF, 0x7D, 0x57), BG),
        // "peak" is a blast section of a style that does not blast (worker.rs).
        "chorus" | "peak" => (rgb(0x73, 0xEF, 0xF7), BG),
        "blast" => (rgb(0xB1, 0x3E, 0x53), TEXT),
        "breakdown" => (rgb(0x5D, 0x27, 0x5D), TEXT),
        "fill" => (TEXT, BG),
        "silence" => (BG, DIM),
        _ => (PANEL, TEXT),
    }
}

/// The big line above the timeline: what the drummer does next, readable
/// mid-riff, and the bar number. It is always there, so nothing below moves.
fn now_line(ui: &mut egui::Ui, next: Option<(String, bool)>, playing: bool, bar: usize, total: usize) {
    ui.horizontal(|ui| {
        let (line, colour) = match next {
            Some((line, hot)) => (line, if hot { ACCENT_A } else { ACCENT_B }),
            None if playing => (String::new(), DIM),
            None => ("PRESS PLAY IN YOUR DAW".to_string(), DIM),
        };
        ui.label(egui::RichText::new(line).heading().color(colour));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(format!("BAR {} OF {total}", bar + 1)).color(DIM));
        });
    });
}

/// The whole part as one strip: sections in colour, or the bars of a loop.
/// `playhead` is a position in bars (2.5 = the middle of bar 3). While stopped,
/// a click or a drag picks the bar that the lanes below show.
fn timeline(
    ui: &mut egui::Ui,
    pattern: &Pattern,
    blocks: &[Block],
    view_bar: &mut usize,
    playhead: Option<f32>,
) {
    let total = pattern.bar_starts.len().saturating_sub(1).max(1);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click_and_drag());
    let x_of = |bar: f32| (rect.left() + bar / total as f32 * rect.width()).round();
    let bar_at = |x: f32| {
        let bar = (x - rect.left()) / rect.width() * total as f32;
        (bar.max(0.0) as usize).min(total - 1)
    };
    let painter = ui.painter_at(rect);
    for block in blocks {
        let (fill, text) = block_colours(&block.kind);
        let area = egui::Rect::from_min_max(
            egui::pos2(x_of(block.start as f32), rect.top()),
            egui::pos2(x_of((block.start + block.bars) as f32) - 1.0, rect.bottom()),
        );
        painter.rect_filled(area, 0.0, fill);
        if block.kind == "silence" {
            painter.rect_stroke(area, 0.0, egui::Stroke::new(1.0f32, PANEL), egui::StrokeKind::Inside);
        }
        if (block.start..block.start + block.bars).contains(view_bar) {
            painter.rect_stroke(area, 0.0, egui::Stroke::new(2.0f32, TEXT), egui::StrokeKind::Inside);
        }
        // The longest label that fits; a narrow block has its colour and hover.
        let (n, d) = block.meter;
        let name = if block.kind.is_empty() {
            format!("{}", block.start + 1)
        } else {
            block.kind.to_uppercase()
        };
        let turns = block.meter != meter_at(pattern, 0);
        let labels = [if turns { format!("{name} {n}/{d}") } else { name.clone() }, name];
        // Press Start 2P at 8px is 8px per character.
        if let Some(label) = labels.iter().find(|l| l.len() as f32 * 8.0 + 4.0 <= area.width()) {
            painter.text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(8.0),
                text,
            );
        }
    }
    if let Some(at) = playhead {
        let x = x_of(at);
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(x - 2.0, rect.top()), egui::pos2(x + 2.0, rect.bottom())),
            0.0,
            BG,
        );
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(x - 1.0, rect.top()), egui::pos2(x + 1.0, rect.bottom())),
            0.0,
            ACCENT_B,
        );
    }

    if playhead.is_none() {
        if let Some(pos) = resp.interact_pointer_pos() {
            *view_bar = bar_at(pos.x);
        }
    }
    if let Some(pos) = resp.hover_pos() {
        let bar = bar_at(pos.x);
        if let Some(block) = blocks.iter().find(|b| (b.start..b.start + b.bars).contains(&bar)) {
            resp.on_hover_text(tip(block_hint(block, playhead.is_some())));
        }
    }
}

/// Hover text of a timeline block. Pure, so tests read it without a window.
fn block_hint(block: &Block, playing: bool) -> String {
    let what = if block.kind.is_empty() { "groove" } else { &block.kind };
    let bars = if block.bars == 1 {
        format!("bar {}", block.start + 1)
    } else {
        format!("bars {} to {}", block.start + 1, block.start + block.bars)
    };
    let (n, d) = block.meter;
    let cell = if block.cell.is_empty() { String::new() } else { format!(" · plays {}", block.cell) };
    let click = if playing { "" } else { ". Click: see this bar below" };
    format!("{what} · {bars} · {n}/{d}{cell}{click}")
}

/// Two bars in detail: `bar`, and the one after it in a darker shade. One
/// column per sixteenth; the taller the hit, the louder. `playhead` is how far
/// through `bar` the transport is, 0 to 1.
fn lanes(ui: &mut egui::Ui, pattern: &Pattern, blocks: &[Block], bar: usize, playhead: Option<f32>) {
    let total = pattern.bar_starts.len().saturating_sub(1).max(1);
    let gutter = 48.0;
    let gap = 16.0;
    let caption = 14.0;
    // The lanes take all the room that is left, in both directions.
    let size = ui.available_size();
    let lane_h = ((size.y - caption) / GRID_LANES as f32).floor().max(13.0);
    let bar_w = ((size.x - gutter - gap) / 2.0).floor();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(size.x, caption + lane_h * GRID_LANES as f32),
        egui::Sense::hover(),
    );
    // The hint sits on the labels only: over the hits it would cover the
    // timeline each time the cursor rests here.
    let labels = egui::Rect::from_min_size(rect.min, egui::vec2(gutter, rect.height()));
    ui.interact(labels, ui.id().with("lane-labels"), egui::Sense::hover()).on_hover_text(tip(
        "this bar, and the next one in a darker shade. One column is a sixteenth note. \
         The taller the block, the louder the hit",
    ));
    let painter = ui.painter_at(rect);
    let top = rect.top() + caption;
    for (lane, label) in LANE_LABELS.iter().enumerate() {
        painter.text(
            egui::pos2(rect.left(), top + (lane as f32 + 0.5) * lane_h),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(8.0),
            DIM,
        );
    }
    for i in 0..2 {
        let shown = (bar + i) % total;
        let (grid, ncols) = grid_cells(pattern, shown);
        let (n, d) = meter_at(pattern, shown);
        let left = rect.left() + gutter + i as f32 * (bar_w + gap);
        let half = ui.painter_at(egui::Rect::from_min_size(
            egui::pos2(left, rect.top()),
            egui::vec2(bar_w, rect.height()),
        ));
        let cell = blocks
            .iter()
            .find(|b| (b.start..b.start + b.bars).contains(&shown))
            .map_or("", |b| b.cell.as_str());
        let cell = if cell.is_empty() { String::new() } else { format!(" · {cell}") };
        let which = if i == 0 { "BAR" } else { "NEXT" };
        half.text(
            egui::pos2(left, rect.top()),
            egui::Align2::LEFT_TOP,
            format!("{which} {} · {n}/{d}{cell}", shown + 1),
            egui::FontId::proportional(8.0),
            if i == 0 { TEXT } else { DIM },
        );
        // One beat = 4 sixteenths in /4 meters, 2 in /8.
        let pulse = if d == 8 { 2 } else { 4 };
        let col_w = (bar_w / ncols as f32).floor().max(2.0);
        for (lane, hits) in grid.iter().enumerate() {
            for (col, &velocity) in hits.iter().enumerate().take(ncols) {
                let slot = egui::Rect::from_min_size(
                    egui::pos2(left + col as f32 * col_w, top + lane as f32 * lane_h),
                    egui::vec2(col_w - 1.0, lane_h - 2.0),
                );
                if col % pulse == 0 {
                    half.rect_filled(slot, 0.0, PANEL);
                }
                let share = loudness(velocity);
                if share > 0.0 {
                    let h = (slot.height() * share).round();
                    let hit = egui::Rect::from_min_size(
                        egui::pos2(slot.left(), (slot.center().y - h / 2.0).round()),
                        egui::vec2(slot.width(), h),
                    );
                    half.rect_filled(hit, 0.0, if i == 0 { ACCENT_A } else { GRID_MID });
                }
            }
        }
        if let (0, Some(at)) = (i, playhead) {
            let x = (left + at * col_w * ncols as f32).round();
            half.rect_filled(
                egui::Rect::from_min_max(egui::pos2(x - 1.0, top), egui::pos2(x + 1.0, rect.bottom())),
                0.0,
                ACCENT_B,
            );
        }
    }
}

/// Share of the lane height that a hit fills: ghost, normal, accent.
fn loudness(velocity: u8) -> f32 {
    match velocity {
        0 => 0.0,
        1..=55 => 0.3,
        56..=95 => 0.65,
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::midi_math::TimeSigEntry;
    use crate::pattern::MidiEvent;

    fn slot(form: i32, song: &str, meter: i32) -> params::SlotSnapshot {
        params::SlotSnapshot {
            style_name: "fugazi".into(),
            style_index: 0,
            humanize: 0.4,
            bars: 4,
            seed: 42,
            swing: 0.0,
            meter,
            fill: 0,
            song: if song.is_empty() { 0 } else { 1 },
            song_name: song.into(),
            form,
            form_name: params::form_key(form).into(),
            form_seed: 7919,
        }
    }

    #[test]
    fn a_pad_summary_names_what_it_will_play() {
        assert_eq!(slot_summary(&slot(0, "", 0)), "Fugazi · seed 0042 · 4 bars");
        assert_eq!(slot_summary(&slot(0, "Verse/Chor", 6)), "Fugazi · seed 0042 · 7/8 · Verse/Chor");
        // A form wins over the song it was stored next to, as in playback.
        assert_eq!(slot_summary(&slot(5, "Verse/Chor", 0)), "Fugazi · seed 0042 · Maze 7919");
    }

    /// Each pad state has its own colour, the queued blink is distinct from
    /// all of them.
    #[test]
    fn every_pad_state_reads_differently() {
        let states = [PadState::Empty, PadState::Generating, PadState::Ready, PadState::Playing];
        let mut colours: Vec<egui::Color32> = states.iter().map(|&s| pad_fill(s, false)).collect();
        colours.push(pad_fill(PadState::Ready, true));
        let mut unique = colours.clone();
        unique.sort_by_key(|c| c.to_array());
        unique.dedup();
        assert_eq!(unique.len(), colours.len(), "{colours:?}");
        assert_eq!(pad_state(true, true, true), PadState::Playing);
        assert_eq!(pad_state(true, true, false), PadState::Ready);
        assert_eq!(pad_state(true, false, false), PadState::Generating);
        assert_eq!(pad_state(false, false, false), PadState::Empty);
    }

    /// The hover says what the pad holds and what a click will do now.
    #[test]
    fn a_pad_hover_says_what_a_click_does_now() {
        let holds = Some("Fugazi · seed 0042 · 4 bars");
        let ready = pad_hint(3, PadState::Ready, false, holds);
        assert!(ready.starts_with("pad 3: Fugazi") && ready.contains("play from the next bar"), "{ready}");
        let gen = pad_hint(3, PadState::Generating, false, holds);
        assert!(gen.contains("Still generating"), "{gen}");
        let playing = pad_hint(3, PadState::Playing, false, holds);
        assert!(playing.contains("change this pad") && playing.contains("go back"), "{playing}");
        assert!(pad_hint(3, PadState::Ready, true, holds).contains("next bar"));
        assert!(pad_hint(3, PadState::Empty, false, None).contains("keep what is playing"));
    }

    /// Every non-ASCII character this editor shows must exist in a loaded
    /// font. A missing one renders as an empty box, and nothing else catches
    /// it: the DICE button's die (U+2684) and the telegraph's arrow (U+25B8)
    /// were boxes in Bitwig for months. Scans the string literals of this
    /// file, so a new glyph is checked the day it is typed.
    #[test]
    fn every_glyph_the_editor_shows_is_in_a_font() {
        let ctx = egui::Context::default();
        install_theme(&ctx);
        let mut missing = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let font = egui::FontId::new(8.0, egui::FontFamily::Proportional);
            for line in include_str!("editor.rs").lines() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                // Characters inside "..." on this line.
                for (i, lit) in code.split('"').enumerate() {
                    if i % 2 == 1 {
                        for c in lit.chars().filter(|c| !c.is_ascii()) {
                            if !ctx.fonts(|f| f.has_glyph(&font, c)) {
                                missing.push(c);
                            }
                        }
                    }
                }
            }
        });
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "glyphs with no font: {missing:?}");
    }

    #[test]
    fn bank_telegraph_outranks_the_section_line() {
        // Nothing queued: the bank stays out of the way entirely.
        assert_eq!(telegraph_bank(-1), None);
        // Queued: 1-based pad number, always hot.
        assert_eq!(
            telegraph_bank(6),
            Some(("▶ PAD 7 NEXT BAR".to_string(), true))
        );
        // It must win over a live section countdown — the pad press is the
        // thing the player just did, and the swap is what happens next.
        let sections = vec![("verse".to_string(), 4, "cell".to_string())];
        let section_line = telegraph(&sections, 4, 1, 0);
        assert!(section_line.is_some(), "the section line exists to be beaten");
        let shown = telegraph_bank(0).or(section_line);
        assert_eq!(shown.unwrap().0, "▶ PAD 1 NEXT BAR");
    }

    fn test_pattern(events: Vec<MidiEvent>) -> Pattern {
        Pattern {
            events,
            total_ticks: 2 * 4 * PPQ,
            bar_starts: vec![0, 4 * PPQ, 8 * PPQ],
            time_signatures: vec![TimeSigEntry { bar_start: 1, bar_end: 2, numerator: 4, denominator: 4 }],
            generation: 0,
            content_key: 0,
            seed: 0,
            tempo: 120.0,
            style_name: "test".into(),
            song_name: String::new(),
            arrangement: String::new(),
            sections: Vec::new(),
        }
    }

    fn on(tick: i64, note: u8, velocity: u8) -> MidiEvent {
        MidiEvent { tick, note, velocity, is_note_on: true }
    }

    #[test]
    fn grid_cells_maps_bar1_hits() {
        let sixteenth = PPQ / 4;
        let pat = test_pattern(vec![
            on(0, 36, 110),                      // kick, beat 1 → lane 5 col 0, accent
            on(2 * PPQ + 7, 38, 70),             // snare beat 3, jittered late → lane 4 col 8
            on(15 * sixteenth - 5, 42, 40),      // hihat last 16th, jittered early → lane 2 col 15
            on(5 * PPQ, 49, 127),                // crash in bar 2 → excluded from bar-1 view
            MidiEvent { tick: 0, note: 36, velocity: 0, is_note_on: false }, // note-off ignored
        ]);
        let (grid, ncols) = grid_cells(&pat, 0);
        assert_eq!(ncols, 16);
        assert_eq!(grid[5][0], 110);
        assert_eq!(grid[4][8], 70);
        assert_eq!(grid[2][15], 40);
        assert!(grid[0].iter().all(|&v| v == 0), "bar-2 crash must not leak into bar 1");

        // Pager: bar 2's window must show that crash (beat 2 -> col 4).
        let (grid2, ncols2) = grid_cells(&pat, 1);
        assert_eq!(ncols2, 16);
        assert_eq!(grid2[0][4], 127, "bar-2 view must contain the bar-2 crash");
    }

    #[test]
    fn ph_bar_of_reduces_ticks_into_the_snapshot() {
        let pat = test_pattern(vec![on(0, 36, 100)]); // 2 bars of 4/4, 3840 ticks
        assert_eq!(ph_bar_of(-1, &pat), -1);
        assert_eq!(ph_bar_of(0, &pat), 0);
        assert_eq!(ph_bar_of(1919, &pat), 0);
        assert_eq!(ph_bar_of(1920, &pat), 1);
        // Tick published against a LONGER audio-side pattern reduces safely
        // into this snapshot (the pending-swap guard).
        assert_eq!(ph_bar_of(3840, &pat), 0);
        assert_eq!(ph_bar_of(5000, &pat), 0);
        assert_eq!(ph_bar_of(5761, &pat), 1);
    }

    #[test]
    fn telegraph_loop_mode_counts_down_to_fill() {
        let none: &[(String, i32, String)] = &[];
        assert_eq!(
            telegraph(none, 4, 0, 4),
            Some(("FILL IN 3".to_string(), false))
        );
        assert_eq!(telegraph(none, 4, 2, 4), Some(("FILL IN 1".to_string(), true)));
        assert_eq!(telegraph(none, 4, 3, 4), Some(("▶ FILL NOW".to_string(), true)));
        // FILL off, no sections: nothing to telegraph.
        assert_eq!(telegraph(none, 4, 1, 0), None);
    }

    #[test]
    fn telegraph_song_mode_walks_sections() {
        let sections = vec![
            ("intro".to_string(), 2, String::new()),
            ("build".to_string(), 2, String::new()),
            ("blast".to_string(), 4, String::new()),
        ];
        assert_eq!(
            telegraph(&sections, 8, 0, 0),
            Some(("▶ INTRO NOW".to_string(), true))
        );
        assert_eq!(
            telegraph(&sections, 8, 1, 0),
            Some(("INTRO ▶ BUILD IN 1".to_string(), true))
        );
        assert_eq!(
            telegraph(&sections, 8, 4, 0),
            Some(("▶ BLAST NOW".to_string(), true))
        );
        // Mid-blast: next wraps to the top of the form.
        assert_eq!(
            telegraph(&sections, 8, 5, 0),
            Some(("BLAST ▶ INTRO IN 3".to_string(), false))
        );
    }

    #[test]
    fn telegraph_wraps_playhead_past_pattern_end() {
        let sections = vec![("intro".to_string(), 2, String::new()), ("blast".to_string(), 2, String::new())];
        // ph 5 wraps to bar 2 (0-based 1) -> intro's last bar.
        assert_eq!(telegraph(&sections, 4, 5, 0), telegraph(&sections, 4, 1, 0));
    }

    #[test]
    fn telegraph_stopped_is_silent() {
        let sections = vec![("intro".to_string(), 2, String::new())];
        assert_eq!(telegraph(&sections, 2, -1, 4), None);
        let none: &[(String, i32, String)] = &[];
        assert_eq!(telegraph(none, 0, 0, 4), None);
    }

    #[test]
    fn lane_of_covers_every_instrument_note() {
        // lane_of hardcodes note numbers; this pins it to the single source of
        // truth (Instrument::midi_note) so a kit remap can't silently drop an
        // instrument from the preview grid.
        use crate::engine::cell::Instrument;
        for inst in Instrument::ALL {
            assert!(
                lane_of(inst.midi_note()).is_some(),
                "{:?} (note {}) has no grid lane",
                inst,
                inst.midi_note()
            );
        }
    }

    #[test]
    fn grid_cells_odd_meter_column_count() {
        let mut pat = test_pattern(vec![on(0, 36, 100)]);
        // One 7/8 bar = 7 eighths = 14 sixteenths = 7 * PPQ/2 ticks.
        pat.bar_starts = vec![0, 7 * PPQ / 2, 7 * PPQ];
        pat.time_signatures =
            vec![TimeSigEntry { bar_start: 1, bar_end: 2, numerator: 7, denominator: 8 }];
        let (_, ncols) = grid_cells(&pat, 0);
        assert_eq!(ncols, 14);

        // 5/4 = 20 sixteenths and 6/4 = 24 must fit without truncation.
        let mut pat = test_pattern(vec![on(0, 36, 100)]);
        pat.bar_starts = vec![0, 5 * PPQ, 10 * PPQ];
        pat.time_signatures =
            vec![TimeSigEntry { bar_start: 1, bar_end: 2, numerator: 5, denominator: 4 }];
        let (_, ncols) = grid_cells(&pat, 0);
        assert_eq!(ncols, 20);

        let mut pat = test_pattern(vec![on(0, 36, 100)]);
        pat.bar_starts = vec![0, 6 * PPQ, 12 * PPQ];
        pat.time_signatures =
            vec![TimeSigEntry { bar_start: 1, bar_end: 2, numerator: 6, denominator: 4 }];
        let (_, ncols) = grid_cells(&pat, 0);
        assert_eq!(ncols, 24);
    }

    /// Every bar the plugin can be in must get its true column count. The cap
    /// was 24, so 7/4 and anything wider silently piled hits into one cell.
    #[test]
    fn grid_covers_every_reachable_meter_without_clamping() {
        for n in 1..=15i64 {
            for d in [4i64, 8] {
                let bar = n * PPQ * 4 / d;
                let mut pat = test_pattern(vec![on(0, 36, 100)]);
                pat.bar_starts = vec![0, bar, 2 * bar];
                pat.time_signatures = vec![TimeSigEntry {
                    bar_start: 1, bar_end: 2, numerator: n as i32, denominator: d as i32,
                }];
                let (_, ncols) = grid_cells(&pat, 0);
                let want = ((bar + PPQ / 4 - 1) / (PPQ / 4)) as usize;
                assert_eq!(ncols, want, "{n}/{d} was clamped");
            }
        }
    }

    /// Late hits in a wide bar land on their own column, not the last one.
    #[test]
    fn a_hit_late_in_a_wide_bar_keeps_its_column() {
        // 7/4 = 28 sixteenths; a snare on the 28th sixteenth's neighbor.
        let bar = 7 * PPQ;
        let sixteenth = PPQ / 4;
        let mut pat = test_pattern(vec![on(26 * sixteenth, 38, 100), on(27 * sixteenth, 36, 100)]);
        pat.bar_starts = vec![0, bar, 2 * bar];
        pat.time_signatures =
            vec![TimeSigEntry { bar_start: 1, bar_end: 2, numerator: 7, denominator: 4 }];
        let (grid, ncols) = grid_cells(&pat, 0);
        assert_eq!(ncols, 28);
        assert_eq!(grid[4][26], 100, "snare on column 26");
        assert_eq!(grid[5][27], 100, "kick on column 27");
        assert_eq!(grid[4][23], 0, "nothing piled into the old clamp column");
    }

    #[test]
    fn theme_and_font_bake_without_panic() {
        // Exercise the risky runtime path headlessly: embedding the pixel font
        // and baking the glyph atlas + theme. A corrupt TTF or misused egui API
        // would panic here instead of only in the host.
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            install_theme(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("DRUMGEN");
                ui.label("posthardcore");
            });
        });
    }

    /// Every bar of a pattern is in exactly one timeline block, in order.
    #[test]
    fn timeline_blocks_cover_every_bar_once() {
        let mut song = test_pattern(vec![on(0, 36, 100)]);
        song.bar_starts = (0..=6).map(|b| b * 4 * PPQ).collect();
        song.time_signatures = vec![
            TimeSigEntry { bar_start: 1, bar_end: 2, numerator: 4, denominator: 4 },
            TimeSigEntry { bar_start: 3, bar_end: 6, numerator: 7, denominator: 8 },
        ];
        song.sections = vec![
            ("intro".into(), 2, "a".into()),
            ("verse".into(), 3, "b".into()),
            ("fill".into(), 1, "c".into()),
        ];
        let in_song = blocks(&song, 4);
        song.sections.clear();
        let in_loop = blocks(&song, 4);
        for (blocks, count) in [(&in_song, 3), (&in_loop, 6)] {
            assert_eq!(blocks.len(), count);
            let mut next = 0;
            for b in blocks {
                assert_eq!(b.start, next, "{blocks:?}");
                next += b.bars;
            }
            assert_eq!(next, 6);
        }
        assert_eq!((in_song[0].meter, in_song[1].meter), ((4, 4), (7, 8)));
        assert_eq!(block_hint(&in_song[1], true), "verse · bars 3 to 5 · 7/8 · plays b");
        // In a loop, every 4th bar is the fill, as the telegraph counts it.
        let fills: Vec<_> = in_loop.iter().map(|b| b.kind == "fill").collect();
        assert_eq!(fills, [false, false, false, true, false, false]);
        assert!(blocks(&song, 0).iter().all(|b| b.kind.is_empty()));
    }

    /// Labels on the timeline must be readable: WCAG AA, 4.5 to 1.
    #[test]
    fn every_section_label_has_enough_contrast() {
        let light = |c: egui::Color32| {
            let part = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
        };
        for kind in params::SECTIONS.iter().chain([&"peak", &""]) {
            let (fill, text) = block_colours(kind);
            let (a, b) = (light(fill), light(text));
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 4.5, "{kind:?} has {ratio:.2} to 1");
            // A section without its own colour would look like a loop bar.
            assert!(kind.is_empty() || fill != PANEL, "{kind} has no colour");
        }
    }

    /// Loudness is height: the three levels must differ clearly.
    #[test]
    fn a_louder_hit_is_a_taller_block() {
        let levels = [0u8, 40, 80, 120].map(loudness);
        assert!(levels.windows(2).all(|l| l[1] - l[0] >= 0.25), "{levels:?}");
    }

    /// The line above the timeline is there in every state, at one height, so
    /// the timeline and the lanes never jump. It used to come and go.
    #[test]
    fn the_now_line_keeps_its_height() {
        let states = [
            (None, false),
            (None, true),
            (Some(("▶ PAD 16 NEXT BAR".to_string(), true)), true),
            (Some(("ATMOSPHERIC ▶ BREAKDOWN IN 12".to_string(), false)), true),
        ];
        let sizes: Vec<egui::Vec2> = states
            .into_iter()
            .map(|(line, playing)| {
                let ctx = egui::Context::default();
                let mut size = egui::Vec2::ZERO;
                for _ in 0..2 {
                    let _ = ctx.run(default_window(Vec::new()), |ctx| {
                        install_theme(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let row = ui.scope(|ui| now_line(ui, line.clone(), playing, 119, 120));
                            size = row.response.rect.size();
                        });
                    });
                }
                size
            })
            .collect();
        assert!(sizes.windows(2).all(|s| s[0].y == s[1].y), "{sizes:?}");
        assert!(sizes.iter().all(|s| s.x <= params::EDITOR_WIDTH as f32 - 2.0 * MARGIN), "{sizes:?}");
    }

    /// Input for a frame of the default window.
    fn default_window(events: Vec<egui::Event>) -> egui::RawInput {
        let size = egui::vec2(params::EDITOR_WIDTH as f32, params::EDITOR_HEIGHT as f32);
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        }
    }

    /// Stopped, a click on the timeline picks the bar to look at. Playing, the
    /// transport decides, and a click does nothing.
    #[test]
    fn a_click_on_the_timeline_picks_a_bar_only_while_stopped() {
        let mut pat = test_pattern(vec![on(0, 36, 100)]);
        pat.bar_starts = (0..=8).map(|b| b * 4 * PPQ).collect();
        pat.total_ticks = 8 * 4 * PPQ;
        for (playhead, want) in [(None, 5), (Some(0.5), 0)] {
            let ctx = egui::Context::default();
            let mut view_bar = 0;
            // 8 bars across 704px from x = 8: bar 6 (index 5) starts at 448.
            let at = egui::pos2(470.0, 20.0);
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            for events in [vec![], vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
                let _ = ctx.run(default_window(events), |ctx| {
                    install_theme(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        timeline(ui, &pat, &blocks(&pat, 4), &mut view_bar, playhead);
                    });
                });
            }
            assert_eq!(view_bar, want, "playhead {playhead:?}");
        }
    }

    #[test]
    fn the_playhead_moves_through_its_bar() {
        let pat = test_pattern(vec![on(0, 36, 100)]); // 2 bars of 4/4
        assert_eq!(through_bar(0, &pat), 0.0);
        assert_eq!(through_bar(2 * PPQ, &pat), 0.5);
        assert_eq!(through_bar(4 * PPQ, &pat), 0.0, "a new bar starts at its left edge");
        assert_eq!(through_bar(8 * PPQ + PPQ, &pat), 0.25, "and the next pass wraps");
    }

    /// A host that only writes down what the editor asks of it.
    #[derive(Default)]
    struct Host(Mutex<Vec<(&'static str, ParamPtr)>>);
    impl GuiContext for Host {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Standalone
        }
        fn request_resize(&self) -> bool {
            false
        }
        unsafe fn raw_begin_set_parameter(&self, p: ParamPtr) {
            self.0.lock().unwrap().push(("begin", p));
        }
        unsafe fn raw_set_parameter_normalized(&self, p: ParamPtr, _: f32) {
            self.0.lock().unwrap().push(("set", p));
        }
        unsafe fn raw_end_set_parameter(&self, p: ParamPtr) {
            self.0.lock().unwrap().push(("end", p));
        }
        fn get_state(&self) -> nih_plug::wrapper::state::PluginState {
            unimplemented!("no test saves state")
        }
        fn set_state(&self, _: nih_plug::wrapper::state::PluginState) {}
    }

    /// The host records every write, so a click must write only what it changed.
    #[test]
    fn a_click_writes_only_the_params_it_changed() {
        let params = DrumgenParams::new(vec!["fugazi".into(), "zona".into()]);
        let now = SlotGen::of(&params);
        let wrote = |edit: SlotGen, held: bool| {
            let host = Host::default();
            write_params(&ParamSetter::new(&host), &params, now, edit, held);
            host.0.into_inner().unwrap()
        };
        let seed = params.seed.as_ptr();
        assert_eq!(wrote(now, false), []);
        let new_beat = SlotGen { seed: 7919, ..now };
        assert_eq!(wrote(new_beat, false), [("begin", seed), ("set", seed), ("end", seed)]);
        // A drag frames itself, so each step is a bare set.
        assert_eq!(wrote(new_beat, true), [("set", seed)]);
        // FORM overrides SONG, so it must arrive last.
        let mut song = now;
        set_part(&mut song, Part::Generated(5, 7919));
        let order: Vec<ParamPtr> =
            wrote(song, false).into_iter().filter(|w| w.0 == "set").map(|w| w.1).collect();
        assert_eq!(order, [params.form_seed.as_ptr(), params.form.as_ptr()]);
    }

    /// The controls edit a playing pad in place. Only that pad changes and
    /// regenerates, and UNDO EDITS brings back the sound that was kept.
    #[test]
    fn a_pad_edit_stays_in_its_pad_and_can_be_undone() {
        let params = DrumgenParams::new(vec!["fugazi".into(), "zona".into()]);
        let bank = &params.bank;
        let kept = SlotGen { seed: 42, ..SlotGen::of(&params) };
        for i in [0, 1] {
            bank.lock().slots[i] = Some(params::SlotSnapshot::of(kept, &bank.styles));
        }
        let sound = |i: usize| bank.lock().slot(i).unwrap().gen_part();
        let rebuilt = || bank.changed.swap(0, Ordering::Relaxed);
        let mut edits = PadEdits::default();
        assert_eq!(edits.kept(1, kept), None, "nothing to undo yet");

        let style = SlotGen { style: 1, ..kept };
        edits.write(bank, 1, kept, style, false);
        let seed = SlotGen { seed: 43, ..style };
        edits.write(bank, 1, style, seed, false);
        assert_eq!((sound(0), sound(1)), (kept, seed));
        assert_eq!(bank.lock().slot(1).unwrap().style_name, "zona");
        assert_eq!(rebuilt(), 1 << 1, "the other pads are left alone");
        assert_eq!(params.seed.value(), SlotGen::of(&params).seed);
        assert_ne!(params.seed.value(), 43, "the host params are not touched");

        // A knob drag is stored at once and heard when you let go.
        let loose = SlotGen { humanize: 0.9, ..seed };
        edits.write(bank, 1, seed, loose, true);
        assert_eq!((sound(1), rebuilt()), (loose, 0));
        edits.write(bank, 1, loose, loose, false);
        assert_eq!(rebuilt(), 1 << 1);

        // Back over all three edits, and then there is nothing left to undo.
        let back = edits.kept(1, loose).expect("undo is offered");
        assert_eq!(back, kept);
        edits.write(bank, 1, loose, back, false);
        assert_eq!((sound(1), edits.kept(1, back)), (kept, None));

        // Another sound kept in the same pad: the old one is not offered.
        edits.write(bank, 1, kept, seed, false);
        assert_eq!(edits.kept(1, SlotGen { seed: 5, ..kept }), None);
    }

    /// The Loop / Song row fits the default window in every state, and keeps
    /// one height, so that the grids below it never jump.
    #[test]
    fn the_part_row_fits_and_never_changes_height() {
        let sound = SlotGen::of(&DrumgenParams::new(vec!["posthardcore".into()]));
        let mut parts = vec![Part::Loop];
        parts.extend(params::layouts().map(Part::first));
        parts.push(Part::Generated(params::form_index("quiet_loud"), 9999));
        let mut heights = Vec::new();
        for part in parts {
            let ctx = egui::Context::default();
            let mut size = egui::Vec2::ZERO;
            for _ in 0..2 {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    install_theme(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let row = ui.scope(|ui| {
                            let mut s = sound;
                            set_part(&mut s, part);
                            part_row(ui, &mut s, &mut None, Some(120));
                        });
                        size = row.response.rect.size();
                    });
                });
            }
            let room = params::EDITOR_WIDTH as f32 - 2.0 * MARGIN;
            assert!(size.x > 300.0 && size.x <= room, "{part:?} is {}px, room is {room}px", size.x);
            heights.push(size.y);
        }
        assert!(heights.windows(2).all(|h| h[0] == h[1]), "the row changes height: {heights:?}");
    }

    /// Every style is in view at the default size, below the header, and a
    /// click on its name returns its pool.
    #[test]
    fn the_style_panel_shows_all_styles_at_once() {
        let ctx = egui::Context::default();
        let mut seen = Vec::new();
        let mut picks = Vec::new();
        let mut lowest = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            let out = ctx.run(default_window(events), |ctx| {
                install_theme(ctx);
                egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(MARGIN)).show(ctx, |ui| {
                    ui.horizontal(|ui| ui.set_min_height(24.0));
                    ui.separator();
                    picks.extend(style_panel(ui, "fugazi", &mut true));
                });
            });
            // Whole buttons, not only their text: 2px too many bring a scroll bar.
            lowest = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill == PANEL => Some(r.rect.bottom()),
                    _ => None,
                })
                .fold(0.0, f32::max);
            seen = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if s.clip_rect.contains_rect(t.visual_bounding_rect()) => {
                        Some((t.galley.text().to_string(), t.visual_bounding_rect().center()))
                    }
                    _ => None,
                })
                .collect();
            seen.clone()
        };
        frame(vec![]);
        let texts = frame(vec![]);
        for (_, styles) in params::STYLE_FAMILIES {
            for (_, label, _) in styles {
                assert!(texts.iter().any(|(t, _)| t == label), "{label} is not in view");
            }
        }
        let pos = texts.iter().find(|(t, _)| t == "Deafheaven").unwrap().1;
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        assert_eq!(picks, ["deafheaven"]);
        let edge = params::EDITOR_HEIGHT as f32 - MARGIN;
        assert!(lowest > 300.0 && lowest <= edge, "lowest button ends at {lowest}, the edge is {edge}");
    }

    /// The bank row is the widest row. When SAVE JAM joined it, it grew to
    /// 752px in the 720px default window and pushed the bar pager, the help
    /// overlay's CLOSE and itself off the right edge.
    #[test]
    fn the_bank_row_fits_the_default_window() {
        let params = DrumgenParams::new(vec!["posthardcore".into()]);
        let ctx = egui::Context::default();
        let mut width = 0.0;
        // Two frames: egui knows its text sizes only after the first.
        for _ in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                install_theme(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let row = ui.scope(|ui| {
                        bank_row(ui, &params, false, &mut String::new());
                    });
                    width = row.response.rect.width();
                });
            });
        }
        let room = params::EDITOR_WIDTH as f32 - 2.0 * MARGIN;
        assert!(width > 500.0 && width <= room, "bank row is {width}px, room is {room}px");
    }
}

/// Editor-local UI state (not persisted).
#[derive(Default)]
struct UiState {
    /// Last SAVE .MID outcome.
    save_msg: String,
    /// Sub-pixel remainder for the SEED drag widget.
    seed_acc: f32,
    /// The bar that the lanes show while stopped (0-based). While playing, they
    /// follow the playhead.
    view_bar: usize,
    /// The song that SONG goes back to after a visit to LOOP. Not persisted:
    /// the params hold what is playing.
    last_song: Option<Part>,
    /// The style panel is open, in place of everything below the header.
    choosing_style: bool,
    /// The pad that the controls show and change, None = the host params.
    pad: Option<usize>,
    pad_edits: PadEdits,
}

pub fn create(
    params: Arc<DrumgenParams>,
    pattern_view: Arc<Mutex<Arc<Pattern>>>,
    playhead_tick: Arc<AtomicI64>,
) -> Option<Box<dyn Editor>> {
    let egui_state = params.editor_state.clone();
    create_egui_editor(
        egui_state,
        UiState::default(),
        |ctx, _| install_theme(ctx),
        move |ctx, setter, ui_state| {
            let pattern = pattern_view.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let ph_tick = playhead_tick.load(Ordering::Relaxed);
            // 16ms while playing (smooth cursor), lazy 100ms poll when stopped.
            // A queued pad blinks, so it needs the fast rate even when stopped.
            let queued_now = params.bank.queued.load(Ordering::Relaxed) >= 0;
            ctx.request_repaint_after(std::time::Duration::from_millis(
                if ph_tick >= 0 || queued_now { 16 } else { 100 },
            ));

            // ResizableWindow: same CentralPanel underneath (panel_fill == BG)
            // plus a drag grip in the bottom-right corner.
            ResizableWindow::new("drumgen-window")
                .min_size(egui::Vec2::new(480.0, 320.0))
                .show(ctx, params.editor_state.as_ref(), |ui| {
                    // ResizableWindow lays its content out on the clip rect, so
                    // the panel's own margin never applies. Put it back here.
                    let inside = ui.max_rect().shrink(MARGIN);
                    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(inside));

                    // What is playing now, for the hover texts below.
                    let loop_bars = pattern.bar_starts.len().saturating_sub(1).max(1);
                    let bank_active = params.bank.active.load(Ordering::Relaxed);

                    // The controls belong to what you hear: the pad that plays,
                    // else the host params. A mouse press keeps the pad it
                    // started on, so a switch in mid-drag cannot redirect it.
                    let (held, released) =
                        ui.input(|i| (i.pointer.any_down(), i.pointer.any_released()));
                    if !held && !released {
                        ui_state.pad = usize::try_from(bank_active).ok();
                    }
                    let on_pad = ui_state
                        .pad
                        .and_then(|i| params.bank.lock().slot(i).map(|s| (i, s.gen_part())));
                    let pad = on_pad.map(|(i, _)| i);
                    let now = on_pad.map_or_else(|| SlotGen::of(&params), |(_, sound)| sound);
                    let mut edit = now;
                    let mut commit = |edits: &mut PadEdits, edit: SlotGen| match pad {
                        Some(i) => edits.write(&params.bank, i, now, edit, held),
                        None => write_params(setter, &params, now, edit, held),
                    };
                    let style = params.bank.styles.get(now.style as usize).map_or("", |s| s.as_str());

                    // Header: logo, save result, style button.
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("DRUMGEN").heading().color(ACCENT_A));
                        // The save result lives up here because a file name needs
                        // the room; the hover shows a long one in full.
                        if !ui_state.save_msg.is_empty() {
                            ui.add_sized(
                                [308.0, 24.0],
                                egui::Label::new(egui::RichText::new(&ui_state.save_msg).color(DIM)).truncate(),
                            )
                            .on_hover_text(tip(ui_state.save_msg.as_str()));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let name = params::style_label(style);
                            let about = params::style_about(style);
                            let (label, hint) = match pad.map(|i| i + 1) {
                                Some(n) => (
                                    format!("PAD {n} · {name} ▼"),
                                    format!(
                                        "{about}. Click to choose another style for pad {n}. It is \
                                         playing, so all the controls change it. A click on its pad \
                                         goes back to the settings you had before"
                                    ),
                                ),
                                None => (
                                    format!("{name} ▼"),
                                    format!("{about}. Click to choose another style"),
                                ),
                            };
                            let open = ui_state.choosing_style;
                            let text = egui::RichText::new(label).color(match (open, pad.is_some()) {
                                (true, _) => BG,
                                (_, true) => ACCENT_A,
                                _ => TEXT,
                            });
                            let button = egui::Button::new(text)
                                .fill(if open { ACCENT_B } else { PANEL })
                                .truncate();
                            if ui.add_sized([264.0, 24.0], button).on_hover_text(tip(hint)).clicked() {
                                ui_state.choosing_style = !open;
                            }
                        });
                    });
                    ui.separator();

                    if ui_state.choosing_style {
                        if let Some(pool) = style_panel(ui, style, &mut ui_state.choosing_style) {
                            if let Some(i) = params.bank.styles.iter().position(|s| s == pool) {
                                edit.style = i as i32;
                            }
                        }
                        commit(&mut ui_state.pad_edits, edit);
                        return;
                    }

                    // The knobs, and the buttons for a new beat.
                    let part = Part::of(now.song, now.form, now.form_seed);
                    ui.horizontal_top(|ui| {
                        let hint = format!(
                            "humanize {:.0}%: velocity and timing feel, flams, ghost notes. \
                             0% is a machine. Drag up/down",
                            now.humanize * 100.0
                        );
                        let humanize = pixel_knob(ui, "HUMANIZE", &mut edit.humanize, &hint);
                        let hint = format!(
                            "swing {:.0}%: 0% is straight, 50% full triplet, beyond leans \
                             dotted. Drag up/down",
                            now.swing * 100.0
                        );
                        let swing = pixel_knob(ui, "SWING", &mut edit.swing, &hint);
                        ui.add_space(4.0);

                        // On Auto, a generated song may turn meters; a forced
                        // METER holds all of it.
                        let generated = matches!(part, Part::Generated(..));
                        let meter = params::meter_label(now.meter);
                        let meter_hint = if now.meter == 0 {
                            format!("Auto: follows the host's time signature{}. ◀ ▶ forces a meter",
                                if generated { ", and a generated song may turn sections into the \
                                    style's other meters" } else { "" })
                        } else {
                            format!("forced {meter}: plays it whatever the host says{}. ◀ ▶ back to Auto",
                                if generated { ", and holds the whole song" } else { "" })
                        };
                        let dm = stepper(ui, "METER", &meter, 40.0, &meter_hint);
                        if dm != 0 {
                            edit.meter = step(now.meter, dm, params::METERS.len() as i32);
                        }
                        ui.add_space(16.0);

                        let seed = now.seed;
                        let new_beat = ui
                            .add_sized(
                                [96.0, 40.0],
                                egui::Button::new(egui::RichText::new("NEW BEAT").color(BG)).fill(ACCENT_A),
                            )
                            .on_hover_text(tip(format!(
                                "roll new notes (seed {seed:04} now). The style and the song stay"
                            )));
                        if new_beat.clicked() {
                            edit.seed = params::dice_roll(seed);
                        }
                        let previous = ui.add_sized([80.0, 40.0], egui::Button::new("PREVIOUS"));
                        if previous
                            .on_hover_text(tip("back to the beat before this one. Every click goes one further back"))
                            .clicked()
                        {
                            edit.seed = params::dice_unroll(seed);
                        }
                        let scrub = seed_drag(ui, &mut edit.seed, &mut ui_state.seed_acc);
                        if pad.is_none() {
                            drag_gesture(setter, &params.humanize, &humanize);
                            drag_gesture(setter, &params.swing, &swing);
                            drag_gesture(setter, &params.seed, &scrub);
                        }
                        let save = ui.add_sized([88.0, 40.0], egui::Button::new("SAVE .MID")).on_hover_text(tip(format!(
                            "write these {loop_bars} bars to ~/drumgen_output, named after the style, \
                             seed and song. An on_save hook also renders a score (NOTATION.md)"
                        )));
                        if save.clicked() {
                            ui_state.save_msg = match export::save_pattern(&pattern) {
                                Ok(path) => {
                                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
                                    if export::save_hook_installed() {
                                        format!("SAVED {name} ▶ score")
                                    } else {
                                        format!("SAVED {name}")
                                    }
                                }
                                Err(e) => format!("SAVE FAILED: {e}"),
                            };
                        }
                        if let Some((n, kept)) =
                            pad.and_then(|i| Some((i + 1, ui_state.pad_edits.kept(i, now)?)))
                        {
                            let undo = ui.add_sized([64.0, 40.0], egui::Button::new("UNDO\nEDITS"));
                            let hint = format!("pad {n} goes back to the sound you kept, before all your changes");
                            if undo.on_hover_text(tip(hint)).clicked() {
                                edit = kept;
                            }
                        }
                    });

                    let plays = (pad == usize::try_from(bank_active).ok()).then_some(loop_bars);
                    part_row(ui, &mut edit, &mut ui_state.last_song, plays);
                    commit(&mut ui_state.pad_edits, edit);

                    ui.add_space(4.0);

                    // The bank: 16 pads, kept sounds, triggered live.
                    let blink_on = (ui.input(|i| i.time) * 4.0) as i64 % 2 == 0;
                    bank_row(ui, &params, blink_on, &mut ui_state.save_msg);

                    // What plays now and what comes next.
                    let total_bars = loop_bars;
                    let ph_bar = ph_bar_of(ph_tick, &pattern);
                    let fill_every = params::fill_of(now.fill);
                    let blocks = blocks(&pattern, fill_every);
                    let through = (ph_bar >= 0).then(|| through_bar(ph_tick, &pattern));
                    if ph_bar >= 0 {
                        ui_state.view_bar = ph_bar as usize;
                    }
                    // The pattern can be shorter than the one before it.
                    ui_state.view_bar = ui_state.view_bar.min(total_bars - 1);

                    let queued = params.bank.queued.load(Ordering::Relaxed);
                    let next = telegraph_bank(queued)
                        .or_else(|| telegraph(&pattern.sections, total_bars, ph_bar, fill_every));
                    ui.add_space(4.0);
                    now_line(ui, next, ph_bar >= 0, ui_state.view_bar, total_bars);
                    let playhead = through.map(|t| ph_bar as f32 + t);
                    timeline(ui, &pattern, &blocks, &mut ui_state.view_bar, playhead);
                    lanes(ui, &pattern, &blocks, ui_state.view_bar, through);
                });
        },
    )
}
