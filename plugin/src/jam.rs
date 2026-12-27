//! Jam export: turn a recorded run of pad switches into one playable pattern.
//!
//! The plugin records what played when the transport started, and then every
//! switch with the absolute tick that pad's bar 1 landed on
//! (`params::JamRing`). This module stitches those anchors and the baked
//! patterns into a single `Pattern` — tiling each pad across its span,
//! re-basing the meter map onto one running bar grid — plus a cue sheet.
//!
//! The cue sheet exists because Bitwig discards MIDI time-signature meta on
//! import and no plugin (nor its controller API) can write the arranger ruler.
//! The `.mid` still carries the meter map for hosts and notation tools that
//! honor it; the `.txt` is what a Bitwig user types in by hand.
//!
//! GUI-side and allocation-heavy on purpose: it runs on a button click, never
//! on the audio thread.

use std::sync::Arc;

use crate::engine::assembler::consolidate_time_signatures;
use crate::engine::midi_math::{self, TimeSigEntry, NOTE_DURATION, PPQ};
use crate::params::{JAM_END_EXIT, JAM_END_STOP, JAM_KNOBS, JAM_OPENING};
use crate::pattern::{content_key, finalize_events, MidiEvent, Pattern};

/// One pad's stretch of the performance, for the cue sheet.
pub struct JamSegment {
    pub out_start_bar: i32,
    pub bars: i32,
    /// The pad, or `JAM_KNOBS` for what the knobs played before the first pad.
    pub slot: usize,
    pub style_name: String,
    pub seed: u64,
    /// Distinct meters this stretch plays, in order.
    pub meters: Vec<(i32, i32)>,
}

/// How far past a barline a stretch can end without a bar of its own. A jump of
/// the host position lands within an audio buffer, not on the exact tick, and one
/// tick too many used to mean one bar too many.
const SEAM: i64 = PPQ / 8;

fn is_end_marker(byte: u8) -> bool {
    byte == JAM_END_STOP || byte == JAM_END_EXIT
}

/// One stretch of a pass: what played, from where to where.
struct Stretch {
    anchor: i64,
    slot: usize,
    /// `None` only for a final stretch that the recorder never closed (the host
    /// died mid-pass). The caller then falls back to one pass of the pattern.
    end: Option<i64>,
    /// The first of the pass: `anchor` is where playing started, not bar 1.
    opening: bool,
}

/// Every stretch of the pass.
///
/// The whole pass, not the last unbroken run: a param tweak mid-jam is a
/// player exploring, not a decision to throw away everything played before it.
/// An `JAM_END_EXIT` therefore ENDS that pad's stretch (the params were
/// driving after it, which is not a pad and cannot be exported) and the next
/// pad simply starts the next stretch. Gaps are closed up, so the file is the
/// pads you played back to back, each cycling on its own meter — the cue sheet
/// says when that happened.
fn pass_stretches(entries: &[(i64, u8)]) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::new();
    for (i, &(tick, byte)) in entries.iter().enumerate() {
        if is_end_marker(byte) {
            continue;
        }
        let slot = byte & !JAM_OPENING;
        if slot > JAM_KNOBS {
            continue;
        }
        // This stretch ends at whatever comes next — another pad, or a marker.
        let end = entries.get(i + 1).map(|(t, _)| *t);
        out.push(Stretch { anchor: tick, slot: slot as usize, end, opening: byte != slot });
    }
    out
}

/// Whether a pass dropped out of bank mode at least once (the cue sheet says
/// so, because the exported timeline is then shorter than the performance).
pub fn had_gaps(entries: &[(i64, u8)]) -> bool {
    // The recorder only writes an EXIT while the transport runs, so playing
    // went on without a pad, and that stretch is not in the file.
    entries.iter().any(|(_, b)| *b == JAM_END_EXIT)
}

/// Meter of a pattern's bar `bar_idx` (0-based, wrapping).
fn meter_of_bar(p: &Pattern, bar_idx: usize) -> (i32, i32) {
    let bars = p.bar_starts.len().saturating_sub(1).max(1);
    let bar = (bar_idx % bars) as i32 + 1;
    midi_math::get_time_sig_for_bar(bar, &p.time_signatures)
}

/// Stitch the last recorded run into one pattern plus its segment map.
/// `slots` is `BankShared::slot_view`: the pads, then the opening knob pattern.
///
/// Returns `None` when nothing was recorded, or when the first pad of the run
/// no longer holds a pattern (it was cleared before the export).
pub fn stitch(
    entries: &[(i64, u8)],
    slots: &[Option<Arc<Pattern>>],
) -> Option<(Pattern, Vec<JamSegment>)> {
    let run = pass_stretches(entries);
    if run.is_empty() {
        return None;
    }

    // The output timeline starts with the bar in which playing started,
    // whatever the transport position was.
    let mut raw: Vec<MidiEvent> = Vec::new();
    let mut bar_starts: Vec<i64> = vec![0];
    let mut per_bar_meters: Vec<(i32, i32)> = Vec::new();
    let mut segments: Vec<JamSegment> = Vec::new();

    for &Stretch { anchor, slot, end, opening } in run.iter() {
        let Some(pat) = slots.get(slot).and_then(|p| p.as_ref()) else {
            // A pad cleared mid-pass has no notes to stitch. Close the jam
            // here: butting the next segment against the previous one would
            // silently shorten the performance and lie about the bar map.
            break;
        };
        if pat.total_ticks <= 0 {
            break;
        }

        // Where this pad stops sounding. With no recorded end (the host died
        // mid-pass) fall back to one full pass of the pattern — enough to make
        // the file playable, never a fabricated arrangement.
        let raw_end = end.unwrap_or(anchor + pat.total_ticks);
        if raw_end <= anchor + SEAM {
            continue;
        }

        // Bars are the unit: a TimeSigEntry cannot describe a partial bar, and
        // a ruler that ends mid-bar is useless to the reader. Interior anchors
        // already sit on bar boundaries (the swap is bar-quantized), so only a
        // start or a stop mid-bar needs rounding — outwards, keeping what was
        // played.
        let pat_bars = pat.bar_starts.len().saturating_sub(1).max(1);
        // The opening pattern sits on the timeline from tick 0, so its first
        // bar is the one the start tick falls into.
        let (first_bar, late) = if opening {
            let phase = anchor.rem_euclid(pat.total_ticks);
            let bar = pat.bar_starts.partition_point(|&b| b <= phase) - 1;
            (bar, phase - pat.bar_starts[bar])
        } else {
            (0, 0)
        };
        let span_raw = raw_end - anchor + late;
        let mut bars_in_span = 0i32;
        let mut span = 0i64;
        while span + SEAM < span_raw {
            let b = bar_idx_ticks(pat, pat_bars, first_bar + bars_in_span as usize);
            span += b;
            bars_in_span += 1;
        }

        // Tile the pad across the span, bar by bar, so each output bar carries
        // the meter of the source bar it came from.
        for b in first_bar..first_bar + bars_in_span as usize {
            let src_bar = b % pat_bars;
            let bar_ticks = bar_idx_ticks(pat, pat_bars, b);
            let out_bar_start = *bar_starts.last().unwrap();
            let src_start = pat.bar_starts[src_bar];
            let src_end = pat.bar_starts[src_bar + 1];

            // Note-ONS only; offs are reconstructed, which makes the boundary
            // clip exact and guarantees nothing hangs past the barline.
            for e in pat.events.iter().filter(|e| e.is_note_on) {
                if e.tick < src_start || e.tick >= src_end {
                    continue;
                }
                let tick = out_bar_start + (e.tick - src_start);
                raw.push(MidiEvent { tick, note: e.note, velocity: e.velocity, is_note_on: true });
            }

            per_bar_meters.push(meter_of_bar(pat, src_bar));
            bar_starts.push(out_bar_start + bar_ticks);
        }

        let mut meters: Vec<(i32, i32)> = Vec::new();
        for b in first_bar..first_bar + bars_in_span as usize {
            let m = meter_of_bar(pat, b % pat_bars);
            if meters.last() != Some(&m) {
                meters.push(m);
            }
        }
        segments.push(JamSegment {
            out_start_bar: (bar_starts.len() as i32 - 1) - bars_in_span + 1,
            bars: bars_in_span,
            slot,
            style_name: pat.style_name.clone(),
            seed: pat.seed,
            meters,
        });
    }

    if segments.is_empty() {
        return None;
    }
    let total_ticks = *bar_starts.last().unwrap();
    if total_ticks <= 0 {
        return None;
    }

    // Every note-on gets an off inside the pattern, clamped like from_assemble.
    let ons: Vec<MidiEvent> = raw.clone();
    for e in ons {
        let off = (e.tick + NOTE_DURATION).min(total_ticks - 1);
        raw.push(MidiEvent { tick: off, note: e.note, velocity: 0, is_note_on: false });
    }

    // One TimeSigEntry per output bar, then consolidated — which also merges
    // equal meters ACROSS a segment boundary (two 4/4 pads read as one run).
    let ts: Vec<TimeSigEntry> = per_bar_meters
        .iter()
        .enumerate()
        .map(|(i, &(n, d))| TimeSigEntry {
            bar_start: i as i32 + 1,
            bar_end: i as i32 + 1,
            numerator: n,
            denominator: d,
        })
        .collect();

    // Tempo and seed name the take after the FIRST pad that actually made it
    // into the file (an earlier one may have been cleared before the export).
    let first = slots[segments[0].slot].as_ref().expect("segment implies a pattern");
    let events = finalize_events(raw);
    let pattern = Pattern {
        content_key: content_key(&events, total_ticks, &bar_starts),
        events,
        total_ticks,
        bar_starts,
        time_signatures: consolidate_time_signatures(&ts),
        generation: 0,
        seed: first.seed,
        tempo: first.tempo,
        style_name: "jam".to_string(),
        // The stem is `style_song`, so "jam" must not appear twice.
        song_name: format!("{} segments", segments.len()),
        arrangement: String::new(),
        sections: Vec::new(),
    };
    Some((pattern, segments))
}

/// Ticks in bar `idx` of a tiled pattern (wrapping at its own length).
fn bar_idx_ticks(p: &Pattern, pat_bars: usize, idx: usize) -> i64 {
    let b = idx % pat_bars;
    p.bar_starts[b + 1] - p.bar_starts[b]
}

/// The hand-entry sheet: what to type into Bitwig's ruler, and what played.
pub fn cue_sheet(
    segments: &[JamSegment],
    pattern: &Pattern,
    truncated: bool,
    gaps: bool,
) -> String {
    let bars = pattern.bar_starts.len().saturating_sub(1);
    let mut out = String::new();
    out.push_str(&format!(
        "drumgen jam - {} segments, {} bars, {:.0} BPM\n",
        segments.len(),
        bars,
        pattern.tempo
    ));
    out.push_str(
        "Bitwig discards time signatures on MIDI import. Enter the ruler lines\n\
         at the bottom of this file into the arranger by hand.\n",
    );
    if truncated {
        out.push_str("NOTE: the pass had more switches than the recorder holds; this is the last 64.\n");
    }
    if gaps {
        out.push_str(
            "NOTE: a param tweak left the bank mid-pass. Those stretches played the\n\
             knob pattern, not a pad, so they are not here — the pads are butted\n\
             together and this file is shorter than the performance.\n",
        );
    }

    out.push_str("\nSEGMENTS\n");
    for s in segments {
        let meters: Vec<String> = s.meters.iter().map(|(n, d)| format!("{n}/{d}")).collect();
        let played = if s.slot == JAM_KNOBS as usize {
            "knobs ".to_string()
        } else {
            format!("pad {:>2}", s.slot + 1)
        };
        out.push_str(&format!(
            "bar {:>3}: {played} - {} - seed {:04} - {} bars - {}\n",
            s.out_start_bar,
            s.style_name,
            s.seed,
            s.bars,
            meters.join(" ")
        ));
    }

    out.push_str("\nTIME SIGNATURES (ruler)\n");
    for ts in &pattern.time_signatures {
        out.push_str(&format!(
            "bar {:>3}: {}/{}\n",
            ts.bar_start, ts.numerator, ts.denominator
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::{JamRing, BANK_SLOTS};

    /// A pad pattern: `bars` bars of `num/den`, one kick per bar start.
    fn pad(bars: i32, num: i32, den: i32, note: u8, seed: u64, style: &str) -> Arc<Pattern> {
        let bar_ticks = num as i64 * (PPQ * 4 / den as i64);
        let mut events = Vec::new();
        let mut bar_starts = vec![0i64];
        for b in 0..bars as i64 {
            events.push(MidiEvent {
                tick: b * bar_ticks,
                note,
                velocity: 100,
                is_note_on: true,
            });
            bar_starts.push((b + 1) * bar_ticks);
        }
        Arc::new(Pattern {
            content_key: content_key(&events, bars as i64 * bar_ticks, &bar_starts),
            events,
            total_ticks: bars as i64 * bar_ticks,
            bar_starts,
            time_signatures: vec![TimeSigEntry {
                bar_start: 1,
                bar_end: bars,
                numerator: num,
                denominator: den,
            }],
            generation: 0,
            seed,
            tempo: 168.0,
            style_name: style.to_string(),
            song_name: String::new(),
            arrangement: String::new(),
            sections: Vec::new(),
        })
    }

    fn bank(entries: Vec<(usize, Arc<Pattern>)>) -> [Option<Arc<Pattern>>; BANK_SLOTS + 1] {
        let mut b: [Option<Arc<Pattern>>; BANK_SLOTS + 1] = Default::default();
        for (i, p) in entries {
            b[i] = Some(p);
        }
        b
    }

    const BAR_4_4: i64 = 4 * PPQ;

    #[test]
    fn one_pad_tiles_across_its_span_and_ends_on_a_barline() {
        // A single pad held for two and a half bars: the jam keeps what was
        // played and rounds UP to the barline, because a TimeSigEntry cannot
        // describe a partial bar and a ruler must land on one.
        let slots = bank(vec![(0, pad(1, 4, 4, 36, 7, "kidcrash"))]);
        let entries = vec![(1000, 0u8), (1000 + BAR_4_4 * 5 / 2, JAM_END_STOP)];
        let (p, segs) = stitch(&entries, &slots).expect("stitches");

        assert_eq!(p.bar_starts, vec![0, BAR_4_4, BAR_4_4 * 2, BAR_4_4 * 3]);
        assert_eq!(p.total_ticks, BAR_4_4 * 3);
        assert_eq!(segs.len(), 1);
        assert_eq!((segs[0].bars, segs[0].out_start_bar), (3, 1));
        // The pad tiled: one kick per bar, none past the end.
        let ons: Vec<i64> = p.events.iter().filter(|e| e.is_note_on).map(|e| e.tick).collect();
        assert_eq!(ons, vec![0, BAR_4_4, BAR_4_4 * 2]);
        assert!(p.events.iter().all(|e| e.tick < p.total_ticks), "nothing escapes the loop");
    }

    #[test]
    fn a_meter_change_rebases_onto_one_bar_grid() {
        // THE point of the exporter: pad A in 4/4 then pad B in 7/8 must come
        // out as one timeline whose bar map describes both, so the cue sheet
        // can tell the user exactly where to put the ruler change.
        let a = pad(1, 4, 4, 36, 1, "euro_screamo");
        let b = pad(1, 7, 8, 38, 2, "faraquet");
        let slots = bank(vec![(0, a), (7, b)]);
        let bar_7_8 = 7 * (PPQ * 4 / 8);
        let entries = vec![
            (0, 0u8),
            (BAR_4_4 * 2, 7u8),
            (BAR_4_4 * 2 + bar_7_8 * 2, JAM_END_STOP),
        ];
        let (p, segs) = stitch(&entries, &slots).expect("stitches");

        assert_eq!(
            p.time_signatures
                .iter()
                .map(|t| (t.bar_start, t.bar_end, t.numerator, t.denominator))
                .collect::<Vec<_>>(),
            vec![(1, 2, 4, 4), (3, 4, 7, 8)],
            "meter map re-based onto the stitched bar numbers"
        );
        assert_eq!(p.bar_starts.last().copied().unwrap(), p.total_ticks);
        assert_eq!(p.total_ticks, BAR_4_4 * 2 + bar_7_8 * 2);
        assert_eq!(segs.len(), 2);
        assert_eq!((segs[1].out_start_bar, segs[1].bars), (3, 2));
        assert_eq!(segs[1].meters, vec![(7, 8)]);
        // Pad B's notes start exactly at the switch, in phase from ITS bar 1.
        let ons: Vec<i64> =
            p.events.iter().filter(|e| e.is_note_on && e.note == 38).map(|e| e.tick).collect();
        assert_eq!(ons, vec![BAR_4_4 * 2, BAR_4_4 * 2 + bar_7_8]);
    }

    #[test]
    fn equal_meters_merge_across_a_pad_change() {
        // Two 4/4 pads are one meter run; the ruler must not get a pointless
        // 4/4 -> 4/4 change at the switch.
        let slots = bank(vec![
            (0, pad(1, 4, 4, 36, 1, "a")),
            (1, pad(1, 4, 4, 38, 2, "b")),
        ]);
        let entries = vec![(0, 0u8), (BAR_4_4, 1u8), (BAR_4_4 * 2, JAM_END_STOP)];
        let (p, segs) = stitch(&entries, &slots).expect("stitches");
        assert_eq!(p.time_signatures.len(), 1, "one 4/4 run, not two");
        assert_eq!(segs.len(), 2, "still two segments in the cue sheet");
    }

    #[test]
    fn a_param_tweak_mid_pass_keeps_both_stretches() {
        // A tweak mid-jam is a player exploring, not a decision to throw away
        // what came before. Both pads survive; the tweak just ends the first
        // one's stretch, and the gap where the knobs were driving is closed up
        // (the cue sheet says so).
        let slots = bank(vec![
            (0, pad(1, 4, 4, 36, 1, "a")),
            (1, pad(1, 4, 4, 38, 2, "b")),
        ]);
        let entries = vec![
            (0, 0u8),
            (BAR_4_4, JAM_END_EXIT), // pad A played exactly one bar
            (BAR_4_4 * 4, 1u8),      // three bars of knob-driven playback, not exported
            (BAR_4_4 * 6, JAM_END_STOP),
        ];
        let (p, segs) = stitch(&entries, &slots).expect("stitches");
        assert_eq!(segs.len(), 2, "both stretches kept");
        assert_eq!((segs[0].slot, segs[0].bars), (0, 1));
        assert_eq!((segs[1].slot, segs[1].bars), (1, 2));
        assert_eq!(segs[1].out_start_bar, 2, "butted against the first, no gap");
        assert_eq!(p.total_ticks, BAR_4_4 * 3);
        assert!(had_gaps(&entries), "the cue sheet must warn about the tweak");
        assert!(!had_gaps(&[(0, 0u8), (BAR_4_4, JAM_END_STOP)]), "a clean pass has no gaps");
        assert!(had_gaps(&[(0, 0u8), (BAR_4_4, JAM_END_EXIT)]), "the knobs played the end");
    }

    #[test]
    fn a_jam_starts_with_what_played_first() {
        // The part you start on is the bottom of the scaffold. The recorder
        // used to begin at the first SWITCH, so the file began with part two.
        let slots = bank(vec![
            (0, pad(4, 4, 4, 36, 1, "a")),
            (1, pad(1, 4, 4, 38, 2, "b")),
            (JAM_KNOBS as usize, pad(4, 4, 4, 40, 3, "c")),
        ]);
        for (first, note) in [(0u8, 36u8), (JAM_KNOBS, 40)] {
            let ring = JamRing::default();
            // Play is pressed in the middle of bar 7, which is bar 3 of a
            // four-bar pattern. Bar 11 brings pad 2, and it stops after bar 12.
            ring.open(BAR_4_4 * 13 / 2, first);
            ring.push(BAR_4_4 * 10, 1);
            ring.push(BAR_4_4 * 12, JAM_END_STOP);
            let (p, segs) = stitch(&ring.snapshot(), &slots).expect("stitches");

            let played: Vec<_> = segs.iter().map(|s| (s.slot, s.out_start_bar, s.bars)).collect();
            assert_eq!(played, vec![(first as usize, 1, 4), (1, 5, 2)]);
            let ons: Vec<_> =
                p.events.iter().filter(|e| e.is_note_on).map(|e| (e.tick / BAR_4_4, e.note)).collect();
            assert_eq!(ons, vec![(0, note), (1, note), (2, note), (3, note), (4, 38), (5, 38)]);
        }

        // The file starts with the bar that played, not with bar 1 of the pattern.
        let mut marked = Arc::into_inner(pad(4, 4, 4, 36, 1, "a")).unwrap();
        marked.events.retain(|e| e.tick == BAR_4_4 * 2);
        let slots = bank(vec![(0, Arc::new(marked))]);
        let entries = [(BAR_4_4 * 6, JAM_OPENING), (BAR_4_4 * 10, JAM_END_STOP)];
        let (p, _) = stitch(&entries, &slots).expect("stitches");
        assert_eq!(p.events[0].tick, 0, "bar 3 of the pattern opens the file");
    }

    #[test]
    fn a_seam_a_few_ticks_off_costs_no_bar() {
        // After a loop jump the recorded ticks are a hair early or late.
        let slots = bank(vec![(0, pad(1, 4, 4, 36, 1, "a")), (1, pad(1, 4, 4, 38, 2, "b"))]);
        for off in [-9, -1, 0, 1, 9] {
            let entries = [(0, 0u8), (BAR_4_4 * 8 + off, 1), (BAR_4_4 * 10, JAM_END_STOP)];
            let (_, segs) = stitch(&entries, &slots).expect("stitches");
            assert_eq!(segs.iter().map(|s| s.bars).collect::<Vec<_>>(), vec![8, 2], "{off} ticks");
        }
    }

    #[test]
    fn an_unclosed_run_falls_back_to_one_pass_of_the_pattern() {
        // The host died mid-pass: no end marker. Emit something playable
        // rather than nothing, but never fabricate a long arrangement.
        let slots = bank(vec![(3, pad(2, 4, 4, 36, 5, "a"))]);
        let (p, segs) = stitch(&[(500, 3u8)], &slots).expect("stitches");
        assert_eq!(segs[0].bars, 2, "exactly one pass of a 2-bar pad");
        assert_eq!(p.total_ticks, BAR_4_4 * 2);
    }

    #[test]
    fn field_session_2026_08_01_lengths_match_what_was_played() {
        // Replay of a real pass: five pad switches, a param tweak that ended
        // that run, then one more pad held ~7.5 bars before stop. The export
        // claimed 20 bars — a full pass of the pad's own pattern, i.e. the
        // no-marker fallback — instead of the eight bars actually played.
        let p3 = pad(20, 3, 4, 36, 6578, "noise_rock"); // 20-bar 3/4 song pad
        let slots = bank(vec![
            (1, pad(20, 4, 4, 38, 2821, "oxbow")),
            (2, p3),
            (3, pad(20, 7, 8, 40, 6578, "kidcrash")),
            (5, pad(20, 7, 8, 42, 6578, "euro_screamo")),
        ]);
        let entries = vec![
            (11520, 1u8),
            (19200, 3u8),
            (27600, 2u8),
            (31920, 3u8),
            (40320, 5u8),
            (58464, JAM_END_EXIT),
            (63360, 2u8),
            (74256, JAM_END_STOP),
        ];
        let (_p, segs) = stitch(&entries, &slots).expect("stitches");
        // Whole pass: all six pad stretches, not just the one after the tweak.
        assert_eq!(segs.len(), 6, "every pad played this pass");
        assert_eq!(
            segs.last().unwrap().bars,
            8,
            "10896 ticks of 3/4 is 7.5 bars, rounded up to 8 — not a full 20-bar pass"
        );
        // And the exported lengths must match the ticks actually held, so the
        // stitcher never silently substitutes a whole pattern pass.
        let played: Vec<i32> = segs.iter().map(|s| s.bars).collect();
        // 4/4 bars are 1920 ticks, 7/8 bars 1680, 3/4 bars 1440 — each stretch
        // is its own held ticks divided by ITS meter, rounded up to a barline.
        assert_eq!(played, vec![4, 5, 3, 5, 11, 8], "bars per stretch as performed");
    }

    #[test]
    fn nothing_recorded_exports_nothing() {
        let slots = bank(vec![(0, pad(1, 4, 4, 36, 1, "a"))]);
        assert!(stitch(&[], &slots).is_none());
        assert!(stitch(&[(0, JAM_END_STOP)], &slots).is_none());
        // A pad cleared before the export cannot be stitched.
        let empty = bank(vec![]);
        assert!(stitch(&[(0, 0u8), (BAR_4_4, JAM_END_STOP)], &empty).is_none());
    }

    #[test]
    fn the_cue_sheet_names_every_switch_and_ruler_change() {
        let a = pad(1, 4, 4, 36, 1, "euro_screamo");
        let b = pad(1, 7, 8, 38, 2521, "faraquet");
        let slots = bank(vec![(0, a), (7, b)]);
        let bar_7_8 = 7 * (PPQ * 4 / 8);
        let entries = vec![(0, 0u8), (BAR_4_4 * 2, 7u8), (BAR_4_4 * 2 + bar_7_8, JAM_END_STOP)];
        let (p, segs) = stitch(&entries, &slots).unwrap();
        let sheet = cue_sheet(&segs, &p, false, false);

        assert!(sheet.contains("3 bars"), "header counts bars:\n{sheet}");
        assert!(sheet.contains("168 BPM"));
        assert!(sheet.contains("pad  1"), "1-based pad numbers:\n{sheet}");
        assert!(sheet.contains("pad  8"));
        assert!(sheet.contains("euro_screamo") && sheet.contains("faraquet"));
        assert!(sheet.contains("seed 2521"));
        // The ruler block must carry the change, at the stitched bar number.
        let ruler = sheet.split("TIME SIGNATURES").nth(1).expect("ruler block");
        assert!(ruler.contains("bar   1: 4/4"), "{ruler}");
        assert!(ruler.contains("bar   3: 7/8"), "{ruler}");
        assert!(cue_sheet(&segs, &p, true, false).contains("last 64"));

        let slots = bank(vec![(JAM_KNOBS as usize, pad(1, 4, 4, 36, 9, "raein"))]);
        let (p, segs) = stitch(&[(0, JAM_KNOBS | JAM_OPENING), (BAR_4_4, JAM_END_STOP)], &slots).unwrap();
        let sheet = cue_sheet(&segs, &p, false, false);
        assert!(sheet.contains("bar   1: knobs  - raein"), "no pad 17:\n{sheet}");
    }
}
