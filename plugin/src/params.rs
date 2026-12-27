use nih_plug::params::persist::PersistentField;
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::pattern::Pattern;
use crate::worker::GenRequest;

/// Pattern bank size. 16 slots = the MIDI notes 36..51 (a pad grid's bottom
/// two rows) and the GUI's one-row-of-cells budget.
pub const BANK_SLOTS: usize = 16;

/// Lowest MIDI note that triggers a slot (C1); slot n = FIRST_TRIGGER_NOTE + n.
pub const FIRST_TRIGGER_NOTE: u8 = 36;

/// One stored bank slot: everything needed to regenerate its pattern.
///
/// Patterns themselves are never persisted — same seed + same params = the
/// same notes, so a snapshot IS the pattern. Tempo is deliberately absent:
/// patterns bake tempo (humanization is ms-based), so a slot re-generates at
/// whatever the transport currently says.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SlotSnapshot {
    /// Style NAME, so a slot survives cells being added to the library (which
    /// re-sorts the style list and shifts every index).
    pub style_name: String,
    /// Style index at store time — the fallback when the name is gone, and
    /// the value the audio thread actually uses (it never touches the String).
    pub style_index: i32,
    pub humanize: f32,
    pub bars: i32,
    pub seed: i32,
    pub swing: f32,
    /// METER param INDEX (0 = Auto), not an effective meter: an Auto slot must
    /// keep following the host after a reload.
    pub meter: i32,
    pub fill: i32,
    /// SONG param INDEX at store time. An index into a list that includes the
    /// user's songs.txt, so it moves when they edit that file.
    pub song: i32,
    /// The song's NAME ("" = Off): what the slot actually means. `sanitize_bank`
    /// resolves it back to an index, so reordering or inserting a line in
    /// songs.txt cannot silently turn a pad into a different form.
    /// `serde(default)`: banks saved before this field existed still load (an
    /// empty name keeps the stored index, the old behaviour).
    #[serde(default)]
    pub song_name: String,
    /// FORM param INDEX at store time (0 = Off). Resolved from `form_name` on
    /// restore, like `song`.
    #[serde(default)]
    pub form: i32,
    /// The form shape's KEY ("" = Off): what the slot means. Shapes are built
    /// in, but a key survives a reordered table where an index would not.
    #[serde(default)]
    pub form_name: String,
    /// FORM SEED. With the shape, it regenerates the identical form.
    #[serde(default)]
    pub form_seed: i32,
}

impl SlotSnapshot {
    /// Name what `sound` holds, so that it survives a changed library.
    pub fn of(sound: SlotGen, styles: &[String]) -> Self {
        Self {
            style_name: styles.get(sound.style as usize).cloned().unwrap_or_default(),
            style_index: sound.style,
            humanize: sound.humanize,
            bars: sound.bars,
            seed: sound.seed,
            swing: sound.swing,
            meter: sound.meter,
            fill: sound.fill,
            song: sound.song,
            song_name: song_name_for(sound.song),
            form: sound.form,
            form_name: form_key(sound.form).to_string(),
            form_seed: sound.form_seed,
        }
    }

    /// The Copy projection the audio thread reads (no String, no allocation).
    pub fn gen_part(&self) -> SlotGen {
        SlotGen {
            style: self.style_index,
            humanize: self.humanize,
            bars: self.bars,
            seed: self.seed,
            swing: self.swing,
            meter: self.meter,
            fill: self.fill,
            song: self.song,
            form: self.form,
            form_seed: self.form_seed,
        }
    }
}

/// Copy-only slice of a slot, safe to memcpy off the bank mutex on the audio
/// thread while the lock is held for a few nanoseconds. Also what the editor's
/// controls show and change, whether it comes from the params or from a pad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotGen {
    pub style: i32,
    pub humanize: f32,
    pub bars: i32,
    pub seed: i32,
    pub swing: f32,
    pub meter: i32,
    pub fill: i32,
    pub song: i32,
    pub form: i32,
    pub form_seed: i32,
}

impl SlotGen {
    /// What the host params say.
    pub fn of(params: &DrumgenParams) -> Self {
        Self {
            style: params.style.value(),
            humanize: params.humanize.value(),
            bars: params.bars.value(),
            seed: params.seed.value(),
            swing: params.swing.value(),
            meter: params.meter.value(),
            fill: params.fill.value(),
            song: params.song.value(),
            form: params.form.value(),
            form_seed: params.form_seed.value(),
        }
    }

    /// Build a generation request for this slot. Mirrors
    /// `ParamSnapshot::to_request` in lib.rs.
    ///
    /// An Auto-meter slot bakes the host meter in force when it generated; a
    /// later host meter flip re-dirties Auto slots only (lib.rs `dirty_force`).
    pub fn to_request(&self, tempo: f32, host_meter: (i32, i32), generation: u64) -> GenRequest {
        GenRequest {
            style: self.style,
            humanize: self.humanize as f64,
            bars: self.bars,
            seed: self.seed as u64,
            swing: self.swing as f64,
            generative: true,
            tempo: tempo as f64,
            meter: effective_meter(self.meter, host_meter),
            fill_every: fill_of(self.fill),
            song: self.song,
            form: self.form,
            form_seed: self.form_seed as u64,
            meter_auto: self.meter == 0,
            generation,
        }
    }
}

/// The persisted bank payload: 16 optional slots.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct BankState {
    pub slots: Vec<Option<SlotSnapshot>>,
}

impl BankState {
    pub fn empty() -> Self {
        Self { slots: vec![None; BANK_SLOTS] }
    }

    /// Slot accessor that tolerates a short/long restored vector.
    pub fn slot(&self, i: usize) -> Option<&SlotSnapshot> {
        self.slots.get(i).and_then(|s| s.as_ref())
    }

    /// Bit i set = slot i holds a snapshot.
    pub fn filled_mask(&self) -> u16 {
        let mut m = 0u16;
        for i in 0..BANK_SLOTS {
            if self.slot(i).is_some() {
                m |= 1 << i;
            }
        }
        m
    }
}

/// Repair a restored bank against the CURRENT style list and song table.
///
/// A project can outlive the library it was saved against: cells get added
/// (re-sorting styles), a style gets deleted, songs.txt gets edited. Rules,
/// in order of trust:
///   1. style_name found in `styles` → use that index (names are the truth).
///   2. name gone but style_index still in range → keep the index, refresh the
///      name so the GUI stops showing a style that no longer exists.
///   3. neither resolves → the slot is dropped (an empty pad beats a wrong one).
/// Everything else is clamped into range: an out-of-range song (songs.txt
/// shrank) falls back to Off rather than silently playing a different form.
pub fn sanitize_bank(state: BankState, styles: &[String]) -> BankState {
    let n_songs = n_songs() as i32;
    let labels: Vec<String> = (0..n_songs).map(song_label).collect();
    let mut slots = vec![None; BANK_SLOTS];

    for (i, dst) in slots.iter_mut().enumerate() {
        let Some(s) = state.slot(i) else { continue };

        let resolved = match styles.iter().position(|n| n == &s.style_name) {
            Some(idx) => Some((idx as i32, s.style_name.clone())),
            None => styles
                .get(s.style_index as usize)
                .map(|n| (s.style_index, n.clone())),
        };
        let Some((style_index, style_name)) = resolved else { continue };
        let song = resolve_song(&s.song_name, s.song, &labels);
        let form = form_index(&s.form_name);

        *dst = Some(SlotSnapshot {
            style_name,
            style_index,
            humanize: s.humanize.clamp(0.0, 1.0),
            bars: s.bars.clamp(1, 16),
            seed: s.seed.rem_euclid(10000),
            swing: s.swing.clamp(0.0, 1.0),
            meter: if (0..METERS.len() as i32).contains(&s.meter) { s.meter } else { 0 },
            fill: if (0..FILLS.len() as i32).contains(&s.fill) { s.fill } else { 0 },
            song,
            song_name: song_name_for(song),
            form,
            form_name: form_key(form).to_string(),
            form_seed: s.form_seed.rem_euclid(10000),
        });
    }

    BankState { slots }
}

/// How many pad switches one jam pass remembers. Past this the ring keeps the
/// NEWEST entries — in a long pass the recent material is the jam.
pub const JAM_CAP: usize = 64;

/// Slot bytes that are not pads: they close a run.
pub const JAM_END_STOP: u8 = 0xFF;
/// A param tweak ended bank mode mid-pass; the pads stopped sounding there.
pub const JAM_END_EXIT: u8 = 0xFE;
/// Slot byte of what the knobs played before the first pad. Its pattern is the
/// last one in `BankShared::slot_view`, after the pads.
pub const JAM_KNOBS: u8 = BANK_SLOTS as u8;
/// Added to the slot byte of the entry that opens a pass. Its tick is where
/// playing started, which can be anywhere in the pattern: only this entry is
/// anchored to the timeline and not to its own bar 1.
pub const JAM_OPENING: u8 = 0x40;

/// The live performance: what played when the pass started, then every pad
/// switch, with the absolute tick its bar 1 landed on.
///
/// Written by the audio thread (two relaxed/Release stores per switch — no
/// allocation, no lock), read by the GUI when exporting. Never persisted: a
/// jam belongs to the pass that played it.
pub struct JamRing {
    /// `(abs_tick << 8) | slot_byte`. Tick is clamped at 0 (host pre-roll
    /// reports negative positions), leaving 55 bits — ~2000 hours at 480 PPQ.
    entries: [AtomicI64; JAM_CAP],
    /// Entries ever written this pass; entry `i` lives at `i % JAM_CAP`.
    /// Stored with Release AFTER its entry, so a reader that Acquires this
    /// count sees every entry the count covers.
    count: AtomicU32,
}

impl Default for JamRing {
    fn default() -> Self {
        Self {
            entries: std::array::from_fn(|_| AtomicI64::new(0)),
            count: AtomicU32::new(0),
        }
    }
}

impl JamRing {
    pub fn pack(tick: i64, slot_byte: u8) -> i64 {
        (tick.max(0) << 8) | slot_byte as i64
    }

    pub fn unpack(raw: i64) -> (i64, u8) {
        (raw >> 8, (raw & 0xFF) as u8)
    }

    /// Audio-thread safe: two atomic stores, no allocation, never blocks.
    pub fn push(&self, tick: i64, slot_byte: u8) {
        let n = self.count.load(Ordering::Relaxed) as usize;
        self.entries[n % JAM_CAP].store(Self::pack(tick, slot_byte), Ordering::Relaxed);
        self.count.store(n as u32 + 1, Ordering::Release);
    }

    /// Audio-thread safe. Called at transport start: a new pass is a new jam,
    /// and it opens with what plays there (a pad, or `JAM_KNOBS`).
    pub fn open(&self, tick: i64, slot_byte: u8) {
        self.count.store(0, Ordering::Release);
        self.push(tick, slot_byte | JAM_OPENING);
    }

    /// The knobs opened this pass and no pad has played yet.
    pub fn on_opening_knobs(&self) -> bool {
        self.count.load(Ordering::Relaxed) == 1
            && Self::unpack(self.entries[0].load(Ordering::Relaxed)).1 == JAM_KNOBS | JAM_OPENING
    }

    /// GUI-side: the pass so far, oldest first (at most `JAM_CAP` entries).
    ///
    /// Deliberately no seqlock. The workflow reads this stopped, so the only
    /// way to catch a torn entry is exporting mid-pass, and the cost is one
    /// re-exportable file — not worth an epoch loop on the audio thread.
    pub fn snapshot(&self) -> Vec<(i64, u8)> {
        let n = self.count.load(Ordering::Acquire) as usize;
        let first = n.saturating_sub(JAM_CAP);
        (first..n)
            .map(|i| Self::unpack(self.entries[i % JAM_CAP].load(Ordering::Relaxed)))
            .collect()
    }

    /// Whether more switches happened than the ring could hold.
    pub fn truncated(&self) -> bool {
        self.count.load(Ordering::Acquire) as usize > JAM_CAP
    }
}

/// Everything the pattern bank shares between the GUI, the audio thread and
/// plugin state.
///
/// The bank is a PLAYBACK OVERLAY: it never writes params (the audio thread
/// cannot — `ProcessContext` has no `set_parameter`), and any param tweak
/// exits bank mode. Params stay the single editing surface.
///
/// Threading contract:
///   - `state` is locked outright by the GUI thread and `try_lock`ed ONLY by
///     the audio thread, which copies `SlotGen`s out and drops the guard
///     immediately. A failed try_lock just delays a background pre-generation
///     by one buffer.
///   - the atomics are the realtime channel: `trigger` GUI→audio,
///     `active`/`queued` audio→GUI, `changed` says which slots of `state` moved.
pub struct BankShared {
    pub state: Mutex<BankState>,
    /// GUI → audio: bit i = slot i was stored, edited, cleared or restored and
    /// needs regenerating. The audio thread takes it with `swap(0)`. One bit per
    /// slot, so an edit to the playing pad does not wait behind the other 15.
    pub changed: AtomicU32,
    /// GUI → audio slot trigger, as slot+1 (0 = nothing pending). The audio
    /// thread takes it with `swap(0)`.
    pub trigger: AtomicI32,
    /// Audio → GUI: currently playing slot, -1 = bank inactive.
    pub active: AtomicI32,
    /// Audio → GUI: slot queued for the next bar boundary, -1 = none.
    pub queued: AtomicI32,
    /// Audio → GUI: bit i = the audio thread holds a generated pattern for slot
    /// i. A stored pad is not playable until its pattern lands, and the GUI must
    /// show that difference rather than claiming every stored pad is ready.
    pub ready: AtomicU32,
    /// GUI → audio: bit i = slot i holds a snapshot. The audio thread cannot
    /// lock the bank on every buffer to find out, and gating triggers on the
    /// PATTERN instead would silently swallow a press during the generation
    /// window — a dead pad with no explanation.
    pub stored: AtomicU32,
    /// The style list this bank resolves names against. Set once at
    /// construction, never mutated.
    pub styles: Vec<String>,

    /// The live performance: what the current pass played.
    pub jam: JamRing,
    /// GUI-visible mirror of the audio thread's baked pad patterns, then the
    /// knob pattern that opened the pass (`JAM_KNOBS`), so the jam exporter can
    /// stitch them. The audio thread publishes into it with try_lock (same
    /// contract as `pattern_view`); the GUI locks it outright, and only when
    /// exporting.
    pub slot_view: Mutex<[Option<Arc<Pattern>>; BANK_SLOTS + 1]>,
}

impl BankShared {
    pub fn new(styles: Vec<String>) -> Self {
        Self {
            state: Mutex::new(BankState::empty()),
            changed: AtomicU32::new(0),
            trigger: AtomicI32::new(0),
            active: AtomicI32::new(-1),
            queued: AtomicI32::new(-1),
            ready: AtomicU32::new(0),
            stored: AtomicU32::new(0),
            styles,
            jam: JamRing::default(),
            slot_view: Mutex::new(Default::default()),
        }
    }

    /// Lock the bank, ignoring poisoning (a panicked GUI frame must not brick
    /// the bank for the rest of the session).
    pub fn lock(&self) -> std::sync::MutexGuard<'_, BankState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Mark slots changed so the audio thread re-generates them, and republish
    /// which pads hold a snapshot. Call after every store, edit, clear or restore.
    pub fn bump(&self, slots: u16) {
        let mask = self.lock().filled_mask() as u32;
        self.stored.store(mask, Ordering::Relaxed);
        self.changed.fetch_or(slots as u32, Ordering::Relaxed);
    }
}

/// Persist the bank with the plugin state. Restoring runs `sanitize_bank` (the
/// library may have moved under the project) and marks every slot changed, so
/// that the audio thread regenerates them.
impl PersistentField<'_, BankState> for Arc<BankShared> {
    fn set(&self, new_value: BankState) {
        let sane = sanitize_bank(new_value, &self.styles);
        *self.lock() = sane;
        self.bump(u16::MAX);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&BankState) -> R,
    {
        f(&self.lock())
    }
}

/// Plugin parameters exposed to the DAW for automation.
#[derive(Params)]
pub struct DrumgenParams {
    /// Style index — maps to the sorted style list. Displayed as the genre name.
    #[id = "style"]
    pub style: IntParam,

    /// Master humanize amount (0.0 = robotic, 1.0 = loose).
    /// Controls velocity variance, timing drift, flam, ghost clustering.
    #[id = "humanize"]
    pub humanize: FloatParam,

    /// Pattern length in bars (1-16).
    #[id = "bars"]
    pub bars: IntParam,

    /// RNG seed — the "dice". Each value re-rolls the groove.
    #[id = "seed"]
    pub seed: IntParam,

    /// Swing amount: 0.0 = straight, 0.50 = full triplet swing (values above
    /// push past triplet toward dotted feel). For zona comping, 0.35-0.50.
    #[id = "swing"]
    pub swing: FloatParam,

    /// Time signature. 0 = Auto (follows the HOST's time signature, falling
    /// back to the style's native meter when the host reports none); otherwise
    /// forces a meter. The meter is a promise: a style with no cell in it gets
    /// its closest cell adapted to the bar (see `assemble`), never silence.
    #[id = "meter"]
    pub meter: IntParam,

    /// Fill frequency — index into FILLS. A tag-matched fill cell replaces the
    /// groove every N bars (0 = off).
    #[id = "fill"]
    pub fill: IntParam,

    /// Song structure — index into SONGS. 0 = Off (loop mode); otherwise the
    /// pattern is a whole arranged song skeleton (sections, dynamics, stops).
    #[id = "song"]
    pub song: IntParam,

    /// Generated song form — index into FORM_SHAPES. 0 = Off; otherwise the
    /// pattern is a form generated from the shape and FORM SEED, and it
    /// overrides SONG. Appended after SONG so saved projects keep their state.
    #[id = "form"]
    pub form: IntParam,

    /// The form's own dice: same shape + same form seed = the same form, in
    /// the plugin and the CLI (`--form-seed`). The note SEED stays separate,
    /// so a form you like survives any number of note rolls.
    #[id = "form_seed"]
    pub form_seed: IntParam,

    /// Editor window state (size / open) — persisted with the plugin state.
    /// Key is versioned: old projects saved 480x320 under "editor-state" and
    /// would silently stomp the new default; unknown keys are ignored, so v2
    /// makes every project pick up the cockpit size (a deliberately resized
    /// old window is lost once — accepted).
    #[persist = "editor-state-v2"]
    pub editor_state: Arc<EguiState>,

    /// The 16-slot pattern bank. Snapshots only — patterns regenerate from
    /// them, so a saved project restores the bank without storing any MIDI.
    #[persist = "bank-v1"]
    pub bank: Arc<BankShared>,
}

/// Editor window size (logical px). 720x440 fits the full control stack and
/// two bars of lanes without clipping.
pub const EDITOR_WIDTH: u32 = 720;
pub const EDITOR_HEIGHT: u32 = 440;

/// Meter param index → (numerator, denominator). Index 0 is Auto = (0,0).
pub const METERS: [(i32, i32); 7] = [(0, 0), (3, 4), (4, 4), (5, 4), (6, 4), (6, 8), (7, 8)];

pub fn meter_of(index: i32) -> (i32, i32) {
    *METERS.get(index as usize).unwrap_or(&(0, 0))
}

/// Resolve the METER param to an effective meter: Auto (index 0) follows the
/// host time signature; a forced index wins outright. (0,0) still means
/// "style's native meter" downstream.
pub fn effective_meter(index: i32, host_meter: (i32, i32)) -> (i32, i32) {
    if index == 0 { host_meter } else { meter_of(index) }
}

pub fn meter_label(index: i32) -> String {
    match meter_of(index) {
        (0, 0) => "Auto".to_string(),
        (n, d) => format!("{}/{}", n, d),
    }
}

/// Clamp the HOST's reported time signature to what the engine can play.
///
/// Under METER Auto the host's signature was stamped verbatim, so anything the
/// DAW could say reached the engine: a denominator above 1920 gives a zero-tick
/// beat, 1/1 or 3/16 or 31/4 are meters the cells and the grid were never
/// authored for. What survives is the vocabulary the plugin has: /4 and /8 with
/// 1..=15 beats (the same bounds `songs.txt` enforces). A /2 bar is the same
/// length as a /4 bar of twice the beats, so 2/2 plays as 4/4 and 3/2 as 6/4.
/// Anything else is "the host said something we cannot play": (0,0), which the
/// engine reads as the style's native meter, same as a host that says nothing.
pub fn normalize_host_meter(n: i32, d: i32) -> (i32, i32) {
    let (n, d) = if d == 2 { (n.saturating_mul(2), 4) } else { (n, d) };
    if (1..=15).contains(&n) && (d == 4 || d == 8) {
        (n, d)
    } else {
        (0, 0)
    }
}

/// What a click on an empty pad keeps: the pad that is PLAYING if one is, otherwise
/// the knobs. In bank mode the bank is an overlay and the knobs are not what
/// the user hears, so storing them would capture a sound that is not playing
/// (and the header says "PAD n"). So this is also how a playing pad is copied
/// before you change it.
pub fn store_source(
    active: i32,
    slots: &[Option<SlotSnapshot>],
    knobs: impl FnOnce() -> SlotSnapshot,
) -> SlotSnapshot {
    usize::try_from(active)
        .ok()
        .and_then(|i| slots.get(i))
        .and_then(|s| s.clone())
        .unwrap_or_else(knobs)
}

/// Fill param index → fill-every-N-bars (0 = off), ordered by intensity.
pub const FILLS: [i32; 4] = [0, 8, 4, 2];

pub fn fill_of(index: i32) -> i32 {
    *FILLS.get(index as usize).unwrap_or(&0)
}

pub fn fill_label(index: i32) -> String {
    match fill_of(index) {
        0 => "Off".to_string(),
        n => format!("Every {}", n),
    }
}

/// The styles, filed by kind of drumming for the editor's style panel:
/// (family, [(pool name, display name, what it plays)]). The STYLE param, saved
/// pads and file names keep the pool name, so a label can change freely.
pub const STYLE_FAMILIES: [(&str, &[(&str, &str, &str)]); 6] = [
    ("Screamo", &[
        ("screamo", "Screamo", "blasts, builds and angular breakdowns"),
        ("emoviolence", "Emoviolence", "crash blasts and sudden angular drops"),
        ("euro_screamo", "Euro screamo", "tremolo drives, quiet builds, blast releases"),
        ("daitro", "Daitro", "quiet build, tremolo drive, blast release"),
        ("raein", "Raein", "melodic drive and an all-limbs groove"),
        ("city_of_caterpillar", "City of Caterpillar", "long builds that tip into blasts"),
    ]),
    ("Math and jazz", &[
        ("kidcrash", "Kidcrash", "inverted drives, tumbles, crash washes"),
        ("lord_snow", "Lord Snow", "twinkly comping against a static wall"),
        ("zona", "Zona", "jazz comping on hardcore, broken time"),
        ("faraquet", "Faraquet", "displaced backbeats, 7/8 and 5/4"),
    ]),
    ("Post-hardcore", &[
        ("posthardcore", "Post-hardcore", "the widest pool: driving, angular, six meters"),
        ("fugazi", "Fugazi", "driving chorus feel in six meters"),
        ("q_and_not_u", "Q and Not U", "busy dance-punk and angular grooves"),
        ("drive_like_jehu", "Drive Like Jehu", "athletic, angular, explosive"),
        ("atdi", "At the Drive-In", "busy post-punk pulse, angular turns"),
    ]),
    ("Post-punk", &[
        ("post_punk", "Post-punk", "machine pulse and busier variants"),
        ("preoccupations", "Preoccupations", "the machine pulse, kept cold"),
        ("shame", "Shame", "machine pulse with a busy side"),
        ("wipers", "Wipers", "the machine pulse, straight ahead"),
    ]),
    ("Noise and slow", &[
        ("noise_rock", "Noise rock", "floor-tom drives, odd-meter locks"),
        ("unwound", "Unwound", "dynamics, machine pulse, explosions"),
        ("oxbow", "Oxbow", "floor-tom weight and eruptions"),
        ("sonic_youth", "Sonic Youth", "motorik build and loose post-punk"),
        ("slint", "Slint", "patient motorik, then the explosion"),
        ("postrock", "Post-rock", "6/4 swells and long builds"),
    ]),
    ("Blast and metal", &[
        ("blast", "Blast", "blast beats in four meters"),
        ("dbeat", "D-beat", "the D-beat, and its 7/8 cousin"),
        ("black_metal", "Black metal", "burst beats and atmosphere"),
        ("liturgy", "Liturgy", "burst beat and pillar stabs"),
        ("deafheaven", "Deafheaven", "shimmer blasts and slow builds"),
    ]),
];

fn style_entry(pool: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    STYLE_FAMILIES.iter().flat_map(|f| f.1).find(|s| s.0 == pool)
}

/// How the editor writes a style. An unfiled pool shows its own name.
pub fn style_label(pool: &str) -> &str {
    style_entry(pool).map_or(pool, |s| s.1)
}

pub fn style_about(pool: &str) -> &'static str {
    style_entry(pool).map_or("", |s| s.2)
}

/// Generated-form shapes: (layout label, shape key in builtin.json `forms`,
/// what it does, for the layout's hover text). Index 0 = Off. Pinned to the
/// library's `forms` list (the Python `arrangement_gen.FORMS`) by a test, so
/// the editor and the templates can never disagree.
pub const FORM_SHAPES: [(&str, &str, &str); 7] = [
    ("Off", "", ""),
    ("Verse/Chor", "verse_chorus", "intro, two verse/chorus rounds, sometimes a bridge and a last chorus, outro"),
    ("Arc", "arc", "one long rise: an 8-bar build erupting into the peak, then the landing"),
    ("Stop/Go", "stop_go", "short bursts punched apart by dead air, then the weight lands"),
    ("Quiet/Loud", "quiet_loud", "fragile, erupts, holds its breath, fragile again, then the full wall"),
    ("Maze", "maze", "a run of short, odd-length sections with fills between and meter turns"),
    ("Slow Burn", "slow_burn", "a long rise to a peak that never comes: it holds its breath and fades"),
];

/// Shape key for a FORM index ("" = Off or out of range).
pub fn form_key(index: i32) -> &'static str {
    FORM_SHAPES.get(index as usize).map(|f| f.1).unwrap_or("")
}

/// FORM index for a stored shape key; unknown or empty = Off.
pub fn form_index(key: &str) -> i32 {
    if key.is_empty() {
        return 0;
    }
    FORM_SHAPES.iter().position(|f| f.1 == key).map(|i| i as i32).unwrap_or(0)
}

fn form_label(index: i32) -> String {
    FORM_SHAPES.get(index as usize).map(|f| f.0).unwrap_or("Off").to_string()
}

/// Song structure presets: (label, arrangement string, layout). The layout is a
/// FORM_SHAPES key: the editor files each song next to the generated forms of
/// the same shape (the grouping is docs/generated-arrangements.md's). Index 0 =
/// Off (loop mode). The order is the SONG param's, so only ever append. Strings use the engine's section vocabulary and were verified
/// against SECTION_PREFERENCES + the style pools (see the Song Mode design).
/// Forms use `fill` sections and per-section meters (`@N/M`) where the record
/// they come from does.
pub const SONGS: [(&str, &str, &str); 10] = [
    ("Off", "", ""),
    // 20 bars — the workhorse Fugazi/ATDI verse-chorus skeleton.
    ("Verse/Chor", "2:intro 4:verse 3:chorus 1:fill 4:verse 4:chorus 2:outro", "verse_chorus"),
    // 16 bars — Daitro/City of Caterpillar: 8-bar crescendo (matches the
    // 8-bar build cells) erupting into blast, heavy landing.
    ("Skramz Arc", "2:intro 8:build 1:fill 4:blast 1:breakdown", "arc"),
    // 16 bars — Orchid/pg.99 start-stop stabs; silences are real dead air.
    ("Stop/Go", "2:blast 1:silence 2:blast 1:silence 2:blast 1:silence 4:breakdown 3:chorus", "stop_go"),
    // 20 bars — Saetia quiet-loud-quiet: fragile passage, eruption, a held
    // silence (the gasp), fragile again, full blast, decay.
    ("Quiet/Loud", "4:atmospheric 4:drive 1:silence 4:atmospheric 4:blast 3:outro", "quiet_loud"),
    // 16 bars — Orchid eruption form: uneasy calm punched apart by silences
    // and blast bursts, a halftime weight in the middle.
    ("Eruption", "2:atmospheric 1:silence 3:blast 2:breakdown 4:blast 1:silence 3:blast", "stop_go"),
    // 32 bars — Envy post-rock scale-build: long build, 6/8 lift, blast wall,
    // long comedown. Pair with styles that have 6/8 cells (fugazi, posthardcore).
    ("Post-Rock", "4:intro 8:build 4:drive@6/8 1:fill 7:blast 4:atmospheric 4:outro", "arc"),
    // 24 bars — black-metal blast-forward with a 7/8 tremolo passage.
    ("Blast Fwd", "2:intro 7:blast 1:fill 4:drive@7/8 8:blast 2:breakdown", "maze"),
    // 24 bars — Lord Snow logic: twinkle/burst alternation through a maze of
    // short sections, meters flipping under your feet, stops as punctuation.
    ("Labyrinth", "2:intro 3:verse@7/8 1:fill 2:blast 3:verse@7/8 4:build 1:fill 4:blast 2:breakdown 2:outro", "maze"),
    // 14 bars — Ampere: the whole song is the climax; in and out in a minute.
    ("Ampere", "1:intro 3:blast 1:silence 2:blast 2:breakdown 1:fill 3:blast 1:outro", "stop_go"),
];

// ── User song forms: ~/.config/drumgen/songs.txt ────────────────────────────
// One song per line: `Name | 3:verse@7/8 2:blast 1:silence ...`. Loaded ONCE
// at plugin instantiation (restart the DAW to reload). A bad line is rejected
// WHOLE with a log — a typo must never silently become a mediocre song.

use std::sync::OnceLock;

static USER_SONGS: OnceLock<Vec<(String, String)>> = OnceLock::new();

/// Known section vocabulary — must match SECTION_PREFERENCES keys.
pub const SECTIONS: [&str; 11] = [
    "intro", "build", "verse", "chorus", "drive", "blast", "breakdown",
    "atmospheric", "silence", "fill", "outro",
];

/// Strict arrangement validator. The engine's parse_arrangement is lenient
/// (defaults on bad tokens); user input gets no such mercy.
pub fn valid_arrangement(arr: &str) -> bool {
    let mut total = 0i64;
    let mut any = false;
    for token in arr.split_whitespace() {
        let Some((bars, rest)) = token.split_once(':') else { return false };
        let Ok(bars) = bars.parse::<i64>() else { return false };
        if !(1..=32).contains(&bars) {
            return false;
        }
        let section = match rest.split_once('@') {
            Some((sec, ts)) => {
                let Some((n, d)) = ts.split_once('/') else { return false };
                let (Ok(n), Ok(d)) = (n.parse::<i32>(), d.parse::<i32>()) else { return false };
                if !(1..=15).contains(&n) || !(d == 4 || d == 8) {
                    return false;
                }
                sec
            }
            None => rest,
        };
        if !SECTIONS.contains(&section.to_lowercase().as_str()) {
            return false;
        }
        total += bars;
        any = true;
    }
    any && total <= 64
}

/// Written once when songs.txt doesn't exist yet — teaches the format with
/// zero active lines. Never overwrites an existing file.
const STARTER_SONGS_TXT: &str = "\
# drumgen custom song forms — one per line, restart the DAW to reload.\n\
#\n\
#   Name | bars:section bars:section@meter ...\n\
#\n\
# Sections: intro build verse chorus drive blast breakdown atmospheric\n\
#           silence fill outro\n\
# Meters:   @3/4 @5/4 @6/4 @6/8 @7/8 (omit for the song's home meter, 4/4)\n\
# Rules:    1-32 bars per section, 64 bars total max. A bad line is\n\
#           skipped whole (check the DAW's plugin log).\n\
#\n\
# Example labyrinth (remove the leading # to activate):\n\
# My Maze | 2:atmospheric 3:verse@7/8 1:fill 2:blast 3:verse@7/8 4:build 1:fill 4:blast 2:outro\n\
";

fn load_user_songs() -> Vec<(String, String)> {
    let Some(home) = std::env::var_os("HOME") else { return Vec::new() };
    let dir = std::path::PathBuf::from(home).join(".config/drumgen");
    let path = dir.join("songs.txt");
    if !path.exists() {
        // First run: plant the starter file so the feature is discoverable.
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&path, STARTER_SONGS_TXT);
    }
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    let mut songs = Vec::new();
    for (ln, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, arr)) = line.split_once('|') else {
            nih_plug::nih_log!("drumgen songs.txt line {}: missing '|' — skipped", ln + 1);
            continue;
        };
        let name: String = name.trim().chars().take(10).collect();
        let arr = arr.trim().to_string();
        if name.is_empty() || !valid_arrangement(&arr) {
            nih_plug::nih_log!(
                "drumgen songs.txt line {}: invalid arrangement — skipped",
                ln + 1
            );
            continue;
        }
        songs.push((name, arr));
    }
    if !songs.is_empty() {
        nih_plug::nih_log!("drumgen: loaded {} user song(s) from songs.txt", songs.len());
    }
    songs
}

/// User songs, loaded once (never on the audio thread — first call happens at
/// plugin instantiation in Default).
pub fn user_songs() -> &'static [(String, String)] {
    USER_SONGS.get_or_init(load_user_songs)
}

/// Built-in presets + user songs.
pub fn n_songs() -> usize {
    SONGS.len() + user_songs().len()
}

pub fn song_str(index: i32) -> &'static str {
    let i = index as usize;
    if i < SONGS.len() {
        SONGS[i].1
    } else {
        user_songs()
            .get(i - SONGS.len())
            .map(|(_, s)| s.as_str())
            .unwrap_or("")
    }
}

/// One NEW BEAT roll: a prime stride through the 0..10000 seed space.
/// It is a dice, so it must FEEL like one — the old seed+1 read as a counter.
/// Chosen over real randomness on purpose: no RNG state anywhere in the GUI,
/// the same press-path from the same start forever (determinism is a feature),
/// one automatable/undoable param touch, and the SEED display still names the
/// exact take.
///
/// Why a prime stride and not an LCG scramble: the engine turns the seed into
/// a cell-rotation index (`salted % pool_len`), and an LCG's consecutive
/// outputs can differ by a multiple of the pool length — measured on
/// noise_rock, two presses in eight landed on the same sparse fixed cell and
/// changed nothing audible. 7919 is prime, so consecutive rolls can never
/// agree modulo any real pool size; the rotation is guaranteed to advance,
/// exactly the property seed+1 had. Coprime to 10000 → all 10000 seeds are
/// visited once before the path repeats, and no seed maps to itself.
pub fn dice_roll(seed: i32) -> i32 {
    (seed + 7919) % 10000
}

/// PREVIOUS: the roll before this one, the same stride backwards.
pub fn dice_unroll(seed: i32) -> i32 {
    (seed + 10000 - 7919) % 10000
}

/// The layout after the six shapes: the user's own songs.txt lines.
pub const MINE: i32 = FORM_SHAPES.len() as i32;

/// What the SONG, FORM and FORM SEED params choose together. The host keeps
/// three params, because saved projects and automation need them; the editor
/// shows one choice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// No song and no form: BARS and FILL shape a loop.
    Loop,
    /// A hand-written song, by SONG index.
    Written(i32),
    /// A generated song: FORM index and FORM SEED.
    Generated(i32, i32),
}

impl Part {
    /// FORM wins over SONG, as in the worker's `build_pattern`.
    pub fn of(song: i32, form: i32, form_seed: i32) -> Self {
        if form > 0 {
            Part::Generated(form, form_seed)
        } else if song_str(song).is_empty() {
            Part::Loop
        } else {
            Part::Written(song)
        }
    }

    /// The layout this part is filed under: a FORM index, or MINE. 0 = a loop.
    pub fn layout(self) -> i32 {
        match self {
            Part::Loop => 0,
            Part::Written(i) => SONGS.get(i as usize).map_or(MINE, |s| form_index(s.2)),
            Part::Generated(form, _) => form,
        }
    }

    /// The song's name: "Skramz Arc", or shape and number for a generated one.
    pub fn label(self) -> String {
        match self {
            Part::Loop => "Loop".to_string(),
            Part::Written(i) => song_label(i),
            Part::Generated(form, seed) => format!("{} {seed:04}", form_label(form)),
        }
    }

    /// Where a layout opens: its first hand-written song, or its first
    /// generated one when it has none.
    pub fn first(layout: i32) -> Self {
        written_in(layout).next().map_or(Part::Generated(layout, 0), Part::Written)
    }

    /// The next song in the same layout: the hand-written ones in order, then
    /// generated ones, which never run out. None = the last of your own songs.
    pub fn next(self) -> Option<Self> {
        match self {
            Part::Loop => None,
            Part::Written(i) => {
                let layout = self.layout();
                written_in(layout)
                    .find(|&s| s > i)
                    .map(Part::Written)
                    .or((layout != MINE).then_some(Part::Generated(layout, 0)))
            }
            Part::Generated(form, seed) => Some(Part::Generated(form, dice_roll(seed))),
        }
    }

    /// `next`, backwards. Generated songs start at form seed 0, so from there
    /// the way back leads to the hand-written ones.
    pub fn previous(self) -> Option<Self> {
        match self {
            Part::Loop => None,
            Part::Written(i) => {
                written_in(self.layout()).take_while(|&s| s < i).last().map(Part::Written)
            }
            Part::Generated(form, 0) => written_in(form).last().map(Part::Written),
            Part::Generated(form, seed) => Some(Part::Generated(form, dice_unroll(seed))),
        }
    }
}

/// The layouts to offer: the six shapes, and Mine if songs.txt holds a song.
pub fn layouts() -> impl Iterator<Item = i32> {
    (1..=MINE).filter(|&l| l != MINE || !user_songs().is_empty())
}

pub fn layout_label(layout: i32) -> String {
    if layout == MINE { "Mine".to_string() } else { form_label(layout) }
}

/// What a layout does, in words.
pub fn layout_about(layout: i32) -> &'static str {
    match FORM_SHAPES.get(layout as usize) {
        Some(shape) => shape.2,
        None => "your own songs, from ~/.config/drumgen/songs.txt (restart the DAW to reload)",
    }
}

/// SONG indices of the hand-written songs in a layout, in table order.
fn written_in(layout: i32) -> impl Iterator<Item = i32> {
    (1..n_songs() as i32).filter(move |&i| Part::Written(i).layout() == layout)
}

/// The name a snapshot stores for a SONG index ("" = Off).
pub fn song_name_for(index: i32) -> String {
    if index <= 0 {
        String::new()
    } else {
        song_label(index)
    }
}

/// Resolve a stored song back to an index. `labels[i]` is the label of song
/// index `i` (`labels[0]` = Off).
///   - a stored NAME wins: found → its index now; gone → Off (an Off pad beats
///     a pad that silently plays a different form);
///   - no name (Off, or a bank saved before names existed) → keep the stored
///     index if it is still in range, else Off.
fn resolve_song(name: &str, index: i32, labels: &[String]) -> i32 {
    if !name.is_empty() {
        return labels
            .iter()
            .skip(1)
            .position(|l| l == name)
            .map(|p| p as i32 + 1)
            .unwrap_or(0);
    }
    if (0..labels.len() as i32).contains(&index) {
        index
    } else {
        0
    }
}

/// Display name for a song index — built-in preset or user songs.txt entry.
/// The worker stamps this onto the Pattern for the GUI/telegraph, so it must
/// cover the user table too (indexing SONGS alone left user songs unnamed).
pub fn song_label(index: i32) -> String {
    let i = index as usize;
    if i < SONGS.len() {
        SONGS[i].0.to_string()
    } else {
        user_songs()
            .get(i - SONGS.len())
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| "Off".to_string())
    }
}

impl DrumgenParams {
    /// Build the params bound to the given sorted style names, so the Style
    /// param covers every style and shows genre names instead of bare indices.
    pub fn new(style_names: Vec<String>) -> Self {
        let count = style_names.len().max(1);
        let max_style = (count - 1) as i32;
        // Default to the persona's home genre; fall back to index 0.
        let default_style = style_names
            .iter()
            .position(|s| s == "posthardcore")
            .unwrap_or(0) as i32;

        // value_to_string maps the index to the genre name (also seen in the
        // host-generic UI, so even without the custom editor it never shows a bare int).
        let bank = Arc::new(BankShared::new(style_names.clone()));
        let names = Arc::new(style_names);
        let names_fmt = names.clone();
        let style_fmt = Arc::new(move |v: i32| {
            names_fmt
                .get(v as usize)
                .cloned()
                .unwrap_or_else(|| v.to_string())
        });

        Self {
            style: IntParam::new("Style", default_style, IntRange::Linear { min: 0, max: max_style })
                .with_value_to_string(style_fmt),

            humanize: FloatParam::new("Humanize", 0.40, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),

            bars: IntParam::new("Bars", 4, IntRange::Linear { min: 1, max: 16 }),

            seed: IntParam::new("Seed", 0, IntRange::Linear { min: 0, max: 9999 }),

            swing: FloatParam::new("Swing", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),

            meter: IntParam::new("Meter", 0, IntRange::Linear { min: 0, max: (METERS.len() - 1) as i32 })
                .with_value_to_string(Arc::new(meter_label)),

            // Default "Every 4": a tasteful fill closing each 4-bar phrase.
            fill: IntParam::new("Fill", 2, IntRange::Linear { min: 0, max: (FILLS.len() - 1) as i32 })
                .with_value_to_string(Arc::new(fill_label)),

            song: IntParam::new("Song", 0, IntRange::Linear { min: 0, max: n_songs() as i32 })
                .with_value_to_string(Arc::new(song_label)),

            form: IntParam::new("Form", 0, IntRange::Linear { min: 0, max: (FORM_SHAPES.len() - 1) as i32 })
                .with_value_to_string(Arc::new(form_label)),

            // Not automatable: the pickers are clicked, and a host in automation
            // write mode records every click as a lane that later overrides the
            // editor. FORM SEED goes first as a trial. In VST3 a click reaches the
            // engine only if the host sends it back, and it is not known yet
            // whether Bitwig does that for a non-automatable parameter.
            form_seed: IntParam::new("Form Seed", 0, IntRange::Linear { min: 0, max: 9999 })
                .non_automatable(),

            editor_state: EguiState::from_size(EDITOR_WIDTH, EDITOR_HEIGHT),

            bank,
        }
    }
}

impl Default for DrumgenParams {
    /// Fallback with no style names (host never uses this path — the plugin
    /// builds params via `new()` with the real list).
    fn default() -> Self {
        Self::new(Vec::new())
    }
}


#[cfg(test)]
mod tests {
    /// A pool that is not filed could only be reached from the host's own list.
    #[test]
    fn the_style_panel_files_every_style_once() {
        let mut filed: Vec<&str> =
            super::STYLE_FAMILIES.iter().flat_map(|f| f.1).map(|s| s.0).collect();
        filed.sort_unstable();
        assert_eq!(filed, crate::generation::GenerationManager::new().style_names());
        // params.rs is outside the editor's glyph check, so keep these plain.
        for (family, styles) in super::STYLE_FAMILIES {
            assert!(family.is_ascii());
            assert!(styles.iter().all(|s| s.1.is_ascii() && s.2.is_ascii()));
        }
    }

    use super::*;

    fn styles() -> Vec<String> {
        ["blast", "kidcrash", "posthardcore", "zona"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn snap(name: &str, index: i32) -> SlotSnapshot {
        SlotSnapshot {
            style_name: name.to_string(),
            style_index: index,
            humanize: 0.4,
            bars: 4,
            seed: 42,
            swing: 0.0,
            meter: 0,
            fill: 2,
            song: 0,
            song_name: String::new(),
            form: 0,
            form_name: String::new(),
            form_seed: 0,
        }
    }

    fn bank_with(slots: Vec<(usize, SlotSnapshot)>) -> BankState {
        let mut b = BankState::empty();
        for (i, s) in slots {
            b.slots[i] = Some(s);
        }
        b
    }

    #[test]
    fn bank_state_survives_a_serde_round_trip() {
        // The bank is persisted as plugin state; a slot must come back byte-
        // identical or a reopened project plays something else than it saved.
        let bank = bank_with(vec![
            (0, snap("kidcrash", 1)),
            (7, SlotSnapshot { meter: 6, fill: 0, song: 3, ..snap("zona", 3) }),
        ]);
        let json = serde_json::to_string(&bank).expect("serializes");
        let back: BankState = serde_json::from_str(&json).expect("deserializes");
        assert_eq!(bank, back);
        assert_eq!(back.filled_mask(), (1 << 0) | (1 << 7));
    }

    #[test]
    fn sanitize_resolves_a_style_that_moved_in_the_list() {
        // Adding cells re-sorts the style list, so a saved index points at a
        // different genre. The NAME is the truth; the index gets rewritten.
        let saved = bank_with(vec![(0, snap("zona", 0))]); // index 0 was zona once
        let out = sanitize_bank(saved, &styles());
        let s = out.slot(0).expect("slot survives");
        assert_eq!(s.style_index, 3, "index re-resolved from the name");
        assert_eq!(s.style_name, "zona");
    }

    #[test]
    fn sanitize_falls_back_to_the_index_when_the_style_is_gone() {
        // A deleted style (shellac) still has a usable index — keep playing
        // something rather than dropping the slot, but refresh the label so
        // the GUI never shows a genre that no longer exists.
        let saved = bank_with(vec![(2, snap("shellac", 1))]);
        let out = sanitize_bank(saved, &styles());
        let s = out.slot(2).expect("slot survives via index");
        assert_eq!(s.style_index, 1);
        assert_eq!(s.style_name, "kidcrash");
    }

    #[test]
    fn sanitize_drops_a_slot_that_resolves_to_nothing() {
        // Name gone AND index out of range: an empty pad beats a wrong one.
        let saved = bank_with(vec![(3, snap("shellac", 99))]);
        assert!(sanitize_bank(saved, &styles()).slot(3).is_none());
    }

    #[test]
    fn sanitize_clamps_every_out_of_range_field() {
        // songs.txt shrinking must not leave a slot pointing at a form that
        // no longer exists — it falls back to Off, not to a random song.
        let wild = SlotSnapshot {
            humanize: 4.0,
            bars: 99,
            seed: -5,
            swing: -1.0,
            meter: 42,
            fill: 42,
            song: 9999,
            ..snap("blast", 0)
        };
        let out = sanitize_bank(bank_with(vec![(1, wild)]), &styles());
        let s = out.slot(1).expect("clamped, not dropped");
        assert_eq!((s.humanize, s.swing), (1.0, 0.0));
        assert_eq!((s.bars, s.meter, s.fill, s.song), (16, 0, 0, 0));
        assert!((0..10000).contains(&s.seed));
    }

    #[test]
    fn storing_publishes_the_pad_mask_the_trigger_gate_reads() {
        // The audio thread gates a press on `stored`, not on "the pattern
        // arrived" — a press during the generation window must take, or the pad
        // is dead with no explanation. That only works if every store/clear
        // republishes the mask.
        let bank = BankShared::new(styles());
        assert_eq!(bank.stored.load(Ordering::Relaxed), 0);

        bank.lock().slots[0] = Some(snap("kidcrash", 1));
        bank.bump(1);
        assert_eq!(bank.stored.load(Ordering::Relaxed), 1, "pad 1 is triggerable");

        bank.lock().slots[3] = Some(snap("zona", 3));
        bank.bump(1 << 3);
        assert_eq!(bank.stored.load(Ordering::Relaxed), 0b1001);

        bank.lock().slots[0] = None;
        bank.bump(1);
        assert_eq!(bank.stored.load(Ordering::Relaxed), 0b1000, "a cleared pad stops firing");
        // The two pads that moved, and no other, are regenerated.
        assert_eq!(bank.changed.load(Ordering::Relaxed), 0b1001);
    }

    #[test]
    fn jam_entries_pack_and_unpack_losslessly() {
        // The ring squeezes (tick, slot) into one atomic so the audio thread
        // writes a switch with a single store. A lossy pack would misplace a
        // segment in the exported jam.
        for tick in [0i64, 1, 1920, 198_720, (1i64 << 54) - 1] {
            for byte in [0u8, 15, JAM_KNOBS | JAM_OPENING, JAM_END_EXIT, JAM_END_STOP] {
                let (t, b) = JamRing::unpack(JamRing::pack(tick, byte));
                assert_eq!((t, b), (tick, byte), "tick {tick} byte {byte}");
            }
        }
        // Host pre-roll reports negative positions; clamp rather than corrupt
        // the slot byte with sign bits.
        assert_eq!(JamRing::unpack(JamRing::pack(-500, 3)), (0, 3));
    }

    #[test]
    fn the_jam_ring_keeps_the_newest_switches() {
        let ring = JamRing::default();
        assert!(ring.snapshot().is_empty());

        for i in 0..5i64 {
            ring.push(i * 1920, i as u8);
        }
        assert_eq!(
            ring.snapshot(),
            (0..5i64).map(|i| (i * 1920, i as u8)).collect::<Vec<_>>()
        );
        assert!(!ring.truncated());

        // Past capacity the recent material is the jam.
        for i in 5..(JAM_CAP as i64 + 10) {
            ring.push(i * 1920, (i % 16) as u8);
        }
        let snap = ring.snapshot();
        assert_eq!(snap.len(), JAM_CAP);
        assert_eq!(snap[0].0, 10 * 1920, "oldest kept entry");
        assert!(ring.truncated());

        // A new pass is a new jam, and it knows what it opened on.
        ring.open(1920, JAM_KNOBS);
        assert_eq!(ring.snapshot(), vec![(1920, JAM_KNOBS | JAM_OPENING)]);
        assert!(!ring.truncated());
        assert!(ring.on_opening_knobs());
        ring.push(3840, 0);
        assert!(!ring.on_opening_knobs(), "a pad took over");
        ring.open(0, 3);
        assert!(!ring.on_opening_knobs(), "this pass opened on a pad");
    }

    #[test]
    fn restoring_the_bank_sanitizes_and_marks_every_slot() {
        // The mark is what makes the audio thread regenerate restored
        // slots — without it a reopened project has snapshots but no patterns.
        let shared = Arc::new(BankShared::new(styles()));
        PersistentField::set(&shared, bank_with(vec![(0, snap("zona", 0))]));
        assert_eq!(shared.lock().slot(0).expect("restored").style_index, 3);
        assert_eq!(shared.changed.load(Ordering::Relaxed), u16::MAX as u32);
    }

    #[test]
    fn slot_gen_resolves_auto_meter_from_the_host() {
        // An Auto slot must keep following the host after a reload; a forced
        // slot must ignore the host entirely.
        let auto = snap("blast", 0).gen_part();
        assert_eq!(auto.to_request(120.0, (7, 8), 1).meter, (7, 8));
        let forced = SlotSnapshot { meter: 1, ..snap("blast", 0) }.gen_part();
        assert_eq!(forced.to_request(120.0, (7, 8), 1).meter, (3, 4));
        // FILL index 2 = every 4 bars, not the literal index.
        assert_eq!(auto.to_request(120.0, (4, 4), 1).fill_every, 4);
    }

    #[test]
    fn dice_roll_is_a_full_permutation_with_no_fixed_points() {
        // Every seed must be reachable (10000 rolls visit all 10000 seeds
        // exactly once) and no press may leave the seed unchanged — a dice
        // that can roll its own number again is a dead press.
        let mut seen = vec![false; 10000];
        let mut s = 0i32;
        for _ in 0..10000 {
            s = dice_roll(s);
            assert!((0..10000).contains(&s));
            assert!(!seen[s as usize], "cycle shorter than 10000 at seed {s}");
            seen[s as usize] = true;
        }
        assert!(seen.iter().all(|&v| v), "not a full permutation");
        for seed in 0..10000 {
            assert_ne!(dice_roll(seed), seed, "fixed point at {seed}");
        }
    }

    /// Every built-in song names a real layout, so none is lost in the editor.
    #[test]
    fn every_builtin_song_has_a_layout() {
        for (i, (name, _, key)) in SONGS.iter().enumerate().skip(1) {
            assert!(form_index(key) > 0, "{name} names no layout: {key:?}");
            assert_eq!(Part::Written(i as i32).layout(), form_index(key));
        }
        // A songs.txt line sits past the built-in table: it is filed under Mine.
        assert_eq!(Part::Written(SONGS.len() as i32).layout(), MINE);
    }

    /// Walking a layout with the arrows reaches every hand-written song once,
    /// then generated ones, and the way back is the same way.
    #[test]
    fn the_arrows_walk_a_layout_there_and_back() {
        let mut met = Vec::new();
        for layout in 1..MINE {
            let mut walk = vec![Part::first(layout)];
            for _ in 0..6 {
                walk.push(walk.last().unwrap().next().expect("a shape never runs out"));
            }
            assert!(walk.iter().all(|p| p.layout() == layout), "{walk:?}");
            assert_eq!(walk[0].previous(), None, "the first one has nothing before it");
            for pair in walk.windows(2) {
                assert_eq!(pair[1].previous(), Some(pair[0]), "{walk:?}");
            }
            met.extend(walk.iter().filter_map(|p| match p {
                Part::Written(i) => Some(*i),
                _ => None,
            }));
        }
        met.sort_unstable();
        assert_eq!(met, (1..SONGS.len() as i32).collect::<Vec<_>>());
        // Slow Burn has no hand-written song and opens on a generated one.
        assert_eq!(Part::first(form_index("slow_burn")), Part::Generated(form_index("slow_burn"), 0));
    }

    /// The editor must name the same source the worker builds from.
    #[test]
    fn a_form_wins_over_a_song_and_off_is_a_loop() {
        assert_eq!(Part::of(0, 0, 42), Part::Loop);
        assert_eq!(Part::of(3, 0, 42), Part::Written(3));
        assert_eq!(Part::of(3, 2, 42), Part::Generated(2, 42));
        // The SONG param's range ends one past the last song.
        assert_eq!(Part::of(n_songs() as i32, 0, 0), Part::Loop);
        for seed in [0, 1, 2080, 2081, 7919, 9999] {
            assert_eq!(dice_unroll(dice_roll(seed)), seed);
        }
    }

    #[test]
    fn every_builtin_song_passes_the_strict_validator() {
        for (name, arr, _) in SONGS.iter().skip(1) {
            assert!(valid_arrangement(arr), "builtin preset {} failed validation", name);
        }
    }

    #[test]
    fn validator_rejects_the_footguns() {
        assert!(valid_arrangement("3:verse@7/8 2:blast 1:silence"));
        assert!(!valid_arrangement("")); // empty
        assert!(!valid_arrangement("4:vers")); // typo'd section
        assert!(!valid_arrangement("4:verse@7/0")); // div-by-zero meter
        assert!(!valid_arrangement("4:verse@7/3")); // non 4/8 denominator
        assert!(!valid_arrangement("99999:blast")); // hang-scale bars
        assert!(!valid_arrangement("0:blast")); // zero bars
        assert!(!valid_arrangement("blast")); // missing count
        assert!(!valid_arrangement("33:verse 32:blast")); // > 64 total
        assert!(!valid_arrangement("4:verse@x/y")); // garbage meter
    }

    fn labels(names: &[&str]) -> Vec<String> {
        std::iter::once("Off").chain(names.iter().copied()).map(String::from).collect()
    }

    /// The reason the name exists: songs.txt is edited by hand, and an index
    /// into it silently re-meant a pad when a line was inserted above it.
    #[test]
    fn a_reordered_songs_file_cannot_change_which_form_a_pad_plays() {
        let before = labels(&["Verse/Chor", "Mine", "Other"]);
        let after = labels(&["Verse/Chor", "Other", "Mine"]); // user swapped two lines
        assert_eq!(resolve_song("Mine", 2, &before), 2);
        assert_eq!(resolve_song("Mine", 2, &after), 3, "must follow the NAME, not the index");
    }

    #[test]
    fn a_deleted_song_falls_back_to_off_not_to_another_form() {
        let after = labels(&["Verse/Chor", "Other"]);
        assert_eq!(resolve_song("Mine", 2, &after), 0);
    }

    #[test]
    fn a_nameless_song_keeps_its_index_if_in_range() {
        // Off (empty name, index 0) and banks saved before names existed.
        let l = labels(&["Verse/Chor", "Mine"]);
        assert_eq!(resolve_song("", 0, &l), 0);
        assert_eq!(resolve_song("", 2, &l), 2);
        assert_eq!(resolve_song("", 9, &l), 0, "out of range falls back to Off");
        assert_eq!(resolve_song("", -1, &l), 0);
    }

    #[test]
    fn a_bank_saved_before_song_names_still_loads() {
        // Adding a required field would have made every existing `bank-v1`
        // payload fail to deserialize, and nih-plug then keeps the default:
        // all pads silently lost.
        let old = r#"{"style_name":"a","style_index":0,"humanize":0.4,"bars":4,
                      "seed":1,"swing":0.0,"meter":0,"fill":0,"song":1}"#;
        let s: SlotSnapshot = serde_json::from_str(old).expect("old payload must load");
        assert_eq!(s.song, 1);
        assert_eq!(s.song_name, "");
    }

    #[test]
    fn song_names_round_trip_and_off_is_empty() {
        assert_eq!(song_name_for(0), "");
        assert_eq!(song_name_for(1), song_label(1));
        let mut s = snap("a", 0);
        s.song = 1;
        s.song_name = song_label(1);
        let back: SlotSnapshot = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn host_meters_the_engine_can_play_pass_through() {
        for (n, d) in [(3, 4), (4, 4), (5, 4), (6, 4), (6, 8), (7, 8), (2, 4), (9, 8), (12, 8), (15, 4)] {
            assert_eq!(normalize_host_meter(n, d), (n, d));
        }
    }

    #[test]
    fn a_half_note_denominator_folds_to_quarters() {
        // Same bar length: 2/2 = 4/4, 3/2 = 6/4.
        assert_eq!(normalize_host_meter(2, 2), (4, 4));
        assert_eq!(normalize_host_meter(3, 2), (6, 4));
    }

    #[test]
    fn host_meters_the_engine_cannot_play_become_native() {
        // 1/1, 3/16, 7/32, 16/4, 0/4 and a denominator that would give a
        // zero-tick beat all mean "no usable host meter".
        for (n, d) in [(1, 1), (3, 16), (7, 32), (16, 4), (0, 4), (4, 0), (4, 4096), (-3, 4), (8, 2)] {
            assert_eq!(normalize_host_meter(n, d), (0, 0), "{n}/{d}");
        }
    }

    fn pad(name: &str) -> SlotSnapshot {
        SlotSnapshot { seed: 77, ..snap(name, 0) }
    }

    /// The editor edits a pad as numbers and writes it back by name. Nothing
    /// may get lost on the way, or an edit would change more than you touched.
    #[test]
    fn a_pad_survives_the_round_trip_through_the_editor() {
        let styles = styles();
        let form = form_index("maze");
        let sound = SlotGen {
            style: 3, humanize: 0.7, bars: 6, seed: 4902, swing: 0.2,
            meter: 2, fill: 1, song: 1, form, form_seed: 35,
        };
        let pad = SlotSnapshot::of(sound, &styles);
        assert_eq!(pad.gen_part(), sound);
        assert_eq!((pad.style_name.as_str(), pad.form_name.as_str()), (styles[3].as_str(), "maze"));
        // A project reload resolves the names again and lands on the same sound.
        let back = sanitize_bank(bank_with(vec![(0, pad.clone())]), &styles);
        assert_eq!(back.slot(0), Some(&pad));
    }

    #[test]
    fn store_copies_the_playing_pad_not_the_knobs() {
        let mut slots = vec![None; BANK_SLOTS];
        slots[3] = Some(pad("playing"));
        let knobs = || snap("knobs", 1);
        let got = store_source(3, &slots, knobs);
        assert_eq!(got.style_name, "playing");
        assert_eq!(got.seed, 77);
    }

    #[test]
    fn store_takes_the_knobs_when_no_pad_is_playing() {
        let slots = vec![None; BANK_SLOTS];
        assert_eq!(store_source(-1, &slots, || snap("knobs", 1)).style_name, "knobs");
        // A stale active index pointing at an empty or out-of-range slot must
        // not lose the store either.
        assert_eq!(store_source(5, &slots, || snap("knobs", 1)).style_name, "knobs");
        assert_eq!(store_source(99, &slots, || snap("knobs", 1)).style_name, "knobs");
    }

    /// The editor's layouts and the templates in builtin.json are two lists that
    /// must name the same shapes in the same order.
    #[test]
    fn form_shapes_match_the_library() {
        let lib = crate::engine::cell_library::CellLibrary::new();
        let shipped: Vec<(&str, &str, &str)> = lib
            .forms()
            .iter()
            .map(|f| (f.label.as_str(), f.key.as_str(), f.about.as_str()))
            .collect();
        assert_eq!(&FORM_SHAPES[1..], shipped.as_slice());
        assert_eq!((form_index("maze"), form_key(5)), (5, "maze"));
        assert_eq!((form_index(""), form_index("sonata"), form_key(99)), (0, 0, ""));
    }

    #[test]
    fn a_form_pad_restores_by_name_and_an_unknown_shape_is_off() {
        let pad = SlotSnapshot {
            form: 1, // a stale index: the name must win
            form_name: "arc".into(),
            form_seed: 10042,
            ..snap("zona", 3)
        };
        let gone = SlotSnapshot { form: 3, form_name: "sonata".into(), ..snap("zona", 3) };
        let out = sanitize_bank(bank_with(vec![(0, pad), (1, gone)]), &styles());
        let a = out.slot(0).unwrap();
        assert_eq!((a.form, a.form_name.as_str(), a.form_seed), (2, "arc", 42));
        let b = out.slot(1).unwrap();
        assert_eq!((b.form, b.form_name.as_str()), (0, ""));
    }

    /// Banks saved before forms existed have no form fields; they still load.
    #[test]
    fn a_bank_saved_before_forms_still_loads() {
        let old = r#"{"slots":[{"style_name":"zona","style_index":3,"humanize":0.4,
            "bars":4,"seed":7,"swing":0.0,"meter":0,"fill":0,"song":0}]}"#;
        let bank: BankState = serde_json::from_str(old).expect("old bank parses");
        let s = bank.slot(0).unwrap();
        assert_eq!((s.form, s.form_name.as_str(), s.form_seed), (0, "", 0));
    }

    #[test]
    fn a_slot_request_carries_the_form_and_whether_the_meter_is_auto() {
        let auto = SlotSnapshot { form: 5, form_name: "maze".into(), form_seed: 2, ..snap("zona", 3) };
        let r = auto.gen_part().to_request(140.0, (4, 4), 1);
        assert_eq!((r.form, r.form_seed, r.meter_auto), (5, 2, true));
        let forced = SlotSnapshot { meter: 6, ..auto };
        assert!(!forced.gen_part().to_request(140.0, (4, 4), 1).meter_auto);
    }
}
