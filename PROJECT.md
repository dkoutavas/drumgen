# drumgen, project primer

Read this first. It carries the whole context: what this tool is, who it's
for, what we believe, where the code stands, and what comes next. Written to be
handed to a fresh collaborator, human or agent, so they arrive knowing why the
files look the way they do.

---

## 1. What this is

A drum-part generator for labyrinthine heavy music, built as:

- a native Linux VST3/CLAP plugin (Rust, nih-plug): the daily driver,
  used inside Bitwig Studio to write demos and jam guitar over;
- a Python engine + CLI + Streamlit GUI: the authoring workshop where
  rhythmic material and tooling get built and tested;
- a notation pipeline: generated parts become standard drum charts a
  human drummer reads cold.

It generates MIDI in real time from hand-authored rhythmic "cells" assembled
by seeded algorithms. No machine learning. No model weights. No inference.
Every note traces back to a musical decision someone made on purpose.

Target genres: screamo / emoviolence / skramz, post-hardcore, math rock, noise
rock, post-rock, atmospheric black metal, and the jazz-on-hardcore corner
(Monster Machismo, Zona Mexicana). Reference shelf: Orchid, Saetia, pg.99,
Daitro, Raein, La Quiete, Mihai Edrisch, Lord Snow, Ampere, Louise Cyphre,
Hot Cross, Sweep the Leg Johnny, City of Caterpillar, Envy, Fugazi, Faraquet,
Drive Like Jehu, At the Drive-In, Shellac, Slint, Unwound, Deafheaven, Liturgy.

## 2. Who it's for

The author: a 33-year-old guitarist with a full-time job, writing dense
mathy riffs in an office, in a band with an excellent improvising drummer. Not
a drummer himself. Has decades of listening taste and limited hours.

The tool exists so that writing a demo does not require programming drums
by hand for an evening. It replaces the session drummer he doesn't have at
his desk. The composer stays him; so does the drummer in the room.

Also for: younger players rediscovering skramz in the 2020s, and older
listeners raised on the classics. A niche tool for a niche scene.

## 3. What we believe

Honesty. Never claim something works because tests pass. Nothing is
"done" until it has been *heard* in the DAW. Commit messages record what is
unverified. When a diagnosis is wrong, say so and find the real cause. Every
big feature in this project's history was gated on the author's ears, and
several confident fixes turned out to be wrong, that record stays visible.

A tool, not a generator. Suno-style generative music takes over the
composer's job; this project deliberately stays on the other side of that
line and stands in for the session player only. The author still chooses the
form, the seed, the keepers, where the stops land, and what gets deleted.
The creative decisions stay human, and every design choice should protect
that.

Musical payoff first. Musical payoff per session beats architectural
elegance. When output feels dead, the fix is usually musical
(phrasing, dynamics, structure), not more infrastructure.

Practicality / DIY. Laziest thing that works ships first (ponytail
principle: YAGNI, stdlib before deps, one line before fifty). Deliberate
shortcuts get a `ponytail:` comment naming the ceiling and the upgrade path.
No dependency gets added for what a hundred lines can do (the SMF writer and
the MusicXML writer are both hand-rolled for this reason).

Open source, self-hosted, no cloud. Everything runs on the author's Linux
box. Public repo, free CI, no accounts, no telemetry, no services.

Determinism as a feature. Same seed + same settings = the exact same
notes, forever. A groove you loved is recoverable by writing down a number.
(Broken once on purpose, 2026-12-27: songs with a loan or a blast changed.
A change like that must spare loops where it can, and say so.)

Taste is data. The cell library is a curated vocabulary rather than a dataset.
The author's ear is the training signal, applied at authoring time.

## 4. Where it stands (2026-12-27)

The work of 2026-12-27 is on `plugin-hardening`, in
[PR #3](https://github.com/dkoutavas/drumgen/pull/3), open and not merged. It
holds the simpler editor (one LOOP / SONG switch, pads you edit in place, one
timeline), PEAK for a blast section that does not blast, looser blasts,
borrowed quiet cells for songs (`docs/label-and-style-review.md`), and the
first quiet cells measured on records with brainsnares. SAVE JAM starts with
the loop you started on, and Lord Snow has its own loud chorus.

The author used the new editor in Bitwig and liked a Lord Snow song with the
4/4 quiet cell. The final build ran in Bitwig on the same evening. In one pass,
the author switched through five pads, changed them about 30 times while they
played, and saved the jam six times. The log shows no error. §8 lists what is
still open.

The goal of the next sessions is to jam a Kidcrash or Lord Snow song: one loop,
a quiet part, a heavy part and a break on four pads (`BITWIG.md`), both hands on
the guitar. A button that makes the next part was considered and dropped. Each
direction has one groove per band, so three prepared pads do the same. More
loud and broken-down grooves add more than a control does.

The last tag is v0.2.0 (2026-07-26): the hardening batch, the vocabulary
work, kidcrash/lord_snow, and the dice roll, merged after the author's
listening pass (the final dice commit was waived onto the tag on his call,
covered by the permutation + audibility tests). CI builds Linux / Windows /
macOS artifacts and cuts the GitHub Release from a tag.

`main` stands at the 2026-10-12 no-DAW session ([PR #1](https://github.com/dkoutavas/drumgen/pull/1)
and PR #2, merged after green CI on all three platforms). It also holds the
2026-10-02 review pass and the first part of the 2026-08-01 session below. Much
of that is still unheard (§8).

On 2026-10-18 the author's ears signed off the 2026-08-01 build's loop-wrap
fix in Bitwig (drums held through a loop region wrapping a pad switch), and
`plugin-hardening` took `main` back. Two things had been built twice while
the branch sat: generated forms (main's FORM / FORM SEED kept, with its
Python mirror and cross-engine fixture; the branch's plugin-only "Gen" song
entry and `composer.rs` dropped) and the silence-behind-the-anchor bug
(main's `window_start` kept, which wraps a negative position periodically;
the branch's ear-verified `rewind_origin` dropped as redundant, so the loop
wrap is back on the listen list). The branch's own contribution came across
intact: the jam recorder (`jam.rs`, SAVE JAM with a cue sheet) and a guard
that keeps drum-channel MIDI from triggering pads.

The 2026-08-01 session shipped three things on `plugin-hardening`, all
verified in Bitwig (the last one via the session log, not screenshots):

- Meter is a promise. A requested meter (forced, or Auto from the host)
  is always what the pattern plays in; a style with no cell in that meter
  gets its fallback cell adapted, never a lying 4/4 against a 3/4 host.
- The pattern bank: 16 pads, each a stored param snapshot with a
  pre-generated pattern. MIDI notes 36–51 or pad clicks switch playback on
  the next barline. A host time-signature flip re-bakes Auto pads and keeps
  the playing pad. The editor changes a playing pad in place, and a click on
  that pad (or a host-side param change) leaves the bank.
- The session log at `~/drumgen_output/drumgen.log`: one line per decision
  (trigger, swap, bank exit, dirty cause, each generation). Field debugging
  now reads a text file instead of annotated screenshots.

Verified in Bitwig by ear across sessions: styles are distinct, Song Mode
arcs work, zona grooves after a phrasing rework, the kidcrash style is
"awesome" (the mined-to-authored pipeline works), pad switching lands on the
barline both directions, and a generated `atdi` take rendered to a correct
PDF drum chart — the notation chain is proven end-to-end. lord_snow reads as
"pretty confined": three cells don't span Erik Anderson's range yet (songs
also play a quiet and a loud one since 2026-12-27); widen it as more Lord Snow material gets mined.

Scale: 126 cells (37 probability grids, 5 Euclidean, 26 fills) across 30
plugin style pools (33 Python pools incl. 3 CLI-only aliases), 9 built-in song
forms plus unlimited user forms plus 6 generated-form shapes, ~12,400 lines of
Rust (plugin + engine), ~5,800 lines of Python engine/tools plus 4,400 of
cells, 555 Python + 196 Rust tests green.

The 2026-10-12 session had no DAW, so it turned "unverified" into "verified
without ears" where a Linux box could, and built what needs no host:

- Generated song forms, end to end: a shape and a form seed become an
  arrangement string (`arrangement_gen.py`, CLI `--form/--form-seed`), the
  Rust engine produces the identical form (216 cross-engine fixture cases),
  and the plugin has FORM and FORM SEED controls, pads that keep a form, and
  the form in the log and the file name. Design and decisions:
  `docs/generated-arrangements.md`.
- Ways to check work without Bitwig: `scripts/gui-smoke.py` (Streamlit GUI,
  headless), `scripts/ab_render.py` (before/after audio of an engine change),
  `scripts/audition_cells.py` and `scripts/audition_forms.py` (candidate cells
  and forms as MP3 + chart), `scripts/editor-shots.sh` (the plugin editor,
  screenshotted from a standalone build on a virtual display).
- Engine hardening: a 7/8 Euclidean golden vector; a panicking live build now
  ends `await_pending` at once (`Published::Failed`).
- Corpus blockers: auto-tagging detects `quiet` and `build`, and every style
  pool is reachable by an import tag.
- Four intro/outro sketch cells, in no pool. Songs borrow them since
  2026-12-27 (`SECTION_LOANS`).
- Two editor glyphs no font had (the DICE die, the telegraph arrow) drew as
  boxes; found by the screenshots, fixed, and guarded by a test.

The 2026-10-02 review pass (a full code, plugin, parity and docs review, each
finding checked against the source before fixing) found and fixed, on both
engines unless noted: a lone `hihat_pedal` played twice; every intense section
start in Song Mode stacked a second kick/crash a few ticks from the cell's own
(a flam at nearly every section change); layer mode lost Euclidean phasing and
trig conditions and doubled hits in odd meters (Python); and the meter adapter
counted beats instead of time, so a /4 cell in a /8 bar played at double speed.
In the plugin: an unbounded wait hung the audio thread when a build panicked,
rewinding after a pad switch played silence, forced-meter pads never generated
after a project load, an unanswered pad build was never retried, a hit on a
buffer seam could fire twice or never, SONG in a pad was an index into an
editable file, and the step grid clamped at 24 columns. The cause of the 2 FAIL
and 32 WARN `validate_midi --full` had been reporting while pytest read green
was the first two; it is clean now. CI runs the quick
mode, `--full` is for a run by hand.

### Feature inventory

| Area | State |
|---|---|
| Style pools | 30 in plugin; every style produces distinct MIDI (regression-tested) |
| Cell types | fixed hits, probability grids (per-seed realization), Euclidean limbs (polymeter) |
| Trig conditions | `A:B` pass ratios, `1st`, `last`, `pre`, `!pre`: memory across the pattern |
| Shaped randomness | syncopation guard (Witek inverted-U band), tension envelope per pattern |
| Song Mode | 9 forms (Verse/Chor, Skramz Arc, Stop/Go, Quiet/Loud, Eruption, Post-Rock, Blast Fwd, Labyrinth, Ampere) + `~/.config/drumgen/songs.txt` |
| Generated forms | 6 shapes (Verse/Chor, Arc, Stop/Go, Quiet/Loud, Maze, Slow Burn) × form seed 0–9999; same form in CLI and plugin; meter turns only on Auto, only into meters the style owns |
| Section dynamics | per-section velocity base/slope + tension multiplier (builds rise and thicken) |
| Fills | 26 cells, meter-matched, chosen by `into_<next_section>` intent, alternating per fill bar |
| Humanization | velocity variance, timing tendencies, swing, wrist contour, section drift, kick-snare flam, ghost clustering |
| Meter | a promise, never a filter: host time signature followed live in Auto; forced 3/4 · 4/4 · 5/4 · 6/4 · 6/8 · 7/8; per-section `@N/M`; fallback cells adapt to the requested bar |
| Pattern bank | 16 pads (MIDI notes 36–51 + GUI), stored param snapshots (song and form included), bar-quantized switching, persists with the project, patterns regenerate from seeds |
| Session log | `~/drumgen_output/drumgen.log`: one line per decision (triggers, swaps, bank exits, dirty causes, generations), every song or form as a `songs.txt` line |
| GUI | 8-bit (Sweetie-16 + Press Start 2P), 720×440 resizable, one LOOP / SONG switch (songs filed under six layouts), NEW BEAT + PREVIOUS, bank row, countdown line, one timeline of coloured sections w/ playhead, lanes for this bar and the next (height = loudness) |
| Export | SAVE .MID (hand-rolled SMF, file named after the song or form) + `on_save` hook → auto MusicXML score |
| No-DAW checks | Streamlit smoke test, before/after audio renders, cell and form auditions, plugin editor screenshots (`scripts/`) |
| Notation | `notation.py` → MusicXML → MuseScore 4 (installed via Flatpak) → PDF |
| RT safety | generation and the session log on a worker thread; audio thread uses relaxed atomics and `try_lock`/`try_send` only, no allocation, one bounded wait (`await_pending`) |

## 5. Architecture

```
       Python (authoring + tools)              Rust plugin (performance)
  ┌───────────────────────────────┐      ┌────────────────────────────────┐
  │ cell_library.py  (vocabulary) │      │ engine/cell_library.rs         │
  │ assembler.py     (assembly)   │─────▶│ engine/assembler.rs            │
  │ humanizer.py     (feel)       │ port │ engine/humanizer.rs            │
  │ midi_engine.py   (ticks/SMF)  │      │ engine/midi_math.rs            │
  │ arrangement_gen.py (forms)    │      │ engine/arrangement_gen.rs      │
  └───────────────────────────────┘      ├────────────────────────────────┤
        │              │                  │ worker.rs   (gen thread)      │
        │              └── export_cells.py│ generation.rs (params→pattern)│
        │                    ↓ builtin.json│ pattern.rs  (immutable bake)  │
        │              (cells embedded)   │ playback.rs (tick→sample scan)│
        ▼                                 │ lib.rs      (nih-plug host)   │
  drumgen.py / app.py                     │ editor.rs   (8-bit GUI)       │
  notation.py / midi_reader.py            │ export.rs   (SMF + hook)      │
  als_extractor.py                        └────────────────────────────────┘
```

The load-bearing rule: the engine is *hand-duplicated* across languages.
Any change to assembly, humanization, or tick math must land in both
`*.py` and `plugin/src/engine/*.rs`, or the plugin and the CLI drift. Cells
are data, edit `cell_library.py`, run `python export_cells.py`, done.

Cross-engine bit-parity is impossible (Mersenne Twister vs ChaCha8) and
that's accepted; parity is asserted on structure and behavior rather than bytes.
The one exception is song forms: they use their own integer dice (SplitMix64),
so the CLI and the plugin produce the identical form, pinned exactly by the
fixture.

Plugin-boundary policy: seeds are salted with the style name in
`generation.rs` (so two styles never share an RNG stream), and a "vary floor"
engages when no probability cell is reachable. These live at the boundary, not
in the engine, so the engine stays a faithful port.

## 6. How to work on it

```bash
# Python side
source .venv/bin/activate
python -m pytest test_drumgen.py -q          # 555 tests
python validate_midi.py                      # pipeline sanity
python export_cells.py                       # after ANY cell_library.py edit

# Rust side
cd plugin && cargo test                      # 196 tests
./build-linux.sh                             # → ~/.vst3 + ~/.clap

# Then: restart Bitwig (a loaded .so stays in memory), re-add the device.

# No DAW to hand (all in scripts/, each documents its own setup)
python scripts/ab_render.py --out /tmp/ab        # before/after audio of an engine change
python scripts/audition_forms.py --out /tmp/f    # one generated form per shape
scripts/editor-shots.sh /tmp/shots               # the plugin editor, screenshotted
```

The loop that works: implement → both suites green → build/install → the
author listens in Bitwig → fix what the ears reject → commit with an honest
message → push. Merges to `main` wait for ear confirmation.

Multi-agent orchestration (the `ultracode` keyword) has been used
repeatedly and productively: parallel research crews for design questions,
and an adversarial verification workflow that has caught genuine bugs
(silent Euclidean phasing loss in arrangement mode, request stranding on a
full worker queue, a dead vary floor under forced meters, a seed-label race).
Use it for anything ambiguous or risky; it earns its cost.

## 7. Hard-won lessons (do not relearn these)

1. Probability where structure belongs is noise. A drummer repeats a
   motif and varies the *answer*. Comping cells use two-bar phrase logic:
   odd passes state a dependable figure (0.85–0.95), even passes answer it.
   The dice picks *which* answer, never *whether* the groove exists. This
   single change turned zona from "random" into "grooving".
2. Silence works as a spice and fails as a texture. Cutting silence sections out of
   Labyrinth and trimming Eruption/Quiet-Loud made the forms move.
3. The plugin holds the `.so` in memory, reinstalling isn't enough;
   restart the DAW when verifying a build.
4. `EguiState` persistence stomps new window defaults. Bump the
   `#[persist = "editor-state-vN"]` key in the same commit as any size change.
5. Realized cell hits, probability and Euclidean alike, are keyed by output
   bar. Arrangement and layered paths must key on `i+1`, never the fixed-cell
   modulo, or phasing silently dies.
6. Fills must match the bar's meter, or a 4/4 fill overflows a 3/4 bar
   into hung notes.
7. Never feed raw humanized MIDI to a notation app — it becomes 32nd
   soup. Snap to the sixteenth grid (lossless here: the whole vocabulary is
   16th-based, jitter is under half a sixteenth).
8. MuseScore 4 has no MIDI import panel. MusicXML is the only clean door.
9. Guitar Pro 5 survives as a file format; the application is gone (Wine is a dead end;
   TuxGuitar converts MusicXML → .gp5 if a drummer insists).
10. The audio thread publishes to the GUI with relaxed atomics only (playhead
    tick, bank state). Locks are `try_lock`, the log and all file IO live on the
    worker. Everything else derives GUI-side.
11. Features that exist only as files do not exist. songs.txt and the
    notation pipeline both had to be surfaced (starter file planted on first
    run; save hook; hover texts) before the author found them.
12. Bitwig reports its live engine as `ProcessMode::Offline`. Never gate
    behavior on the host's claimed process mode unless the code truly
    blocks. The bank pump starved for three debug rounds on this lie.
13. The host is not the user. A Bitwig time-signature flip and a METER
    stepper press both change the effective meter; only the second is a
    tweak. Track the param index separately, or host automation kicks the
    playing pad out of the bank.
14. Test harnesses cannot catch a lying host. The bank's full cycle passed
    99 tests and still froze in the field, because no harness mislabels its
    process mode. The session log exists so the next field-only bug costs
    one text file, not three screenshots.
15. Every wait on the audio thread needs a deadline. `await_pending` blocked on
    an unbounded `recv()`; a generation that panicked published nothing while
    the worker lived on, so the wait never ended. Under lesson 12's Offline lie
    that was the live audio thread. It is bounded (`OFFLINE_WAIT`) now.
16. "Before the pattern" is only silence where the pattern really starts. A
    pad swapped in at bar 20 left `origin` there; rewinding or looping to
    before it produced a negative window, which played nothing until the
    transport climbed back. A negative start is legitimate only in the buffer
    the swap lands in.
17. A flag where a mask belongs loses events. `dirty_auto_only: bool` let one
    host meter report overwrite the load-time dirty set of every forced-meter
    pad, so they never generated. Overlapping causes need per-cause sets.
18. Look at the editor, not just its tests. The DICE die and the telegraph
    arrow are in no loaded font and drew as boxes for months; no test could
    see it and no one mentioned it. `scripts/editor-shots.sh` renders the real
    editor without a DAW, and a test now rejects any glyph no font has.
19. When two engines must agree exactly, give them their own integer dice.
    Engine RNGs cannot match across languages; a ten-line SplitMix64 can, and
    a fixture then pins it byte for byte (generated forms).

## 8. Open threads

### Next session

1. Know how the pads get used. In the first real session (2026-12-27), the author
   tried styles and whole songs on the pads. `Quiet` played on one pad, and
   `Heavy` and `Break` did not play. For later sessions, read
   `~/drumgen_output/drumgen.log`: `SWAP -> pad` is a switch, `bank edited` is a
   change on a pad. Count only sessions with a `JAM START` line, because older
   builds never wrote one.
2. If the author says that the build is good, merge
   [PR #3](https://github.com/dkoutavas/drumgen/pull/3). If something feels
   wrong, correct it on `plugin-hardening` first.
3. Do the work below on a new branch from `main` after the merge. Before the
   merge, it makes PR #3 larger with work that nobody heard.
4. Close two gaps of SAVE JAM. That first session met both:
   - A save while the transport plays writes one pass of the last pattern, not
     the played length: 25 bars in place of 42. All six saves were like that. The
     open stretch needs the current position as its end (`stitch` in `jam.rs`).
   - A pad that changes during the jam has its last sound in the whole file. So
     the file does not hold what the author heard. For that, the ring must keep
     patterns, not slot numbers. Make a plan first, because this touches memory
     on the audio thread.
5. If the three parts get used, write one breakdown for Lord Snow and one for
   Kidcrash:
   - Measure the loud, slow bars in the brainsnares data (`work/bars/`) or in
     the mined cells with the tag `breakdown`, then write the cell by hand.
   - Name the cell in `SECTION_LOANS` under `breakdown`, and not in a pool,
     because a longer pool changes saved loops. 4/4 is enough to start.
   - All songs of that style then play the new breakdown, also saved ones. This
     is intended. Change the names in `test_the_three_parts_to_jam_on` with it.
6. Correct three small code faults. They need no listening:
   - `grid_cells` in `editor.rs` draws an early downbeat in the bar before
     (item 5 of the 2026-08-01 queue). Look at it with `scripts/editor-shots.sh`.
   - `midi_reader.py --retag` erases hand-made tags, for example `mined` and
     band names. The place is `cmd_retag`, because the GUI also calls
     `auto_tag_cell`. Add a test, then remove the warnings in `README.md` and
     `CLAUDE.md`.
   - `app.py` still detects WSL by `/mnt/c`. Use `is_wsl` in
     `platform_paths.py`, and run `scripts/gui-smoke.py`.
7. Ask the author for one decision: five cells change their HUMANIZE amount from
   bar to bar (`humanize_per_bar`). The export drops that field, so the plugin
   plays them with one even feel. A correction changes the feel of saved loops.

Do not tag v0.3.0 as a part of the merge. A tag publishes a release, so it needs
a yes from the author (item 6 of the 2026-08-01 queue).

### Waiting for the author's ears

Tests are green and the data files are current. Each entry says what was heard.

From 2026-10-18 (the merge that brought the jam recorder across):

- The jam recorder: build two or three pads, play, switch pads a few times,
  stop, SAVE JAM. The `.mid` must be one clip with each pad tiled across its
  span and every switch on a barline; the `.txt` next to it must list the
  meter changes in order. A stop or a bank exit must close the run.
- Loop wrap behind a pad switch, again: the 2026-08-01 fix the ears passed
  was replaced by main's `window_start`. The same loop region must hold in
  both directions, and stop → relocate before the switch point → play must
  sound from bar 1 (the origin re-anchors to the timeline on start).
- The drum-channel MIDI guard: notes on the drum channel must not fire pads.

From 2026-12-27 (editor simplification, steps 1 to 4 of 5; used in Bitwig since
that day, these questions are open):

- LOOP / SONG in Bitwig: is every hand-written song under the layout where you
  look for it? Does SONG after LOOP come back to the song you left?
- One click on a layout can write two host params (Song and Form). Does one
  undo in Bitwig take you back, or two?
- Keep by clicking an empty pad: does a stray click in a jam bother you?
- The timeline: can you read the countdown from where you stand with the
  guitar? Do you miss the four-bar strip or the `?` panel?
- Blasts: are they loose or sloppy? The knobs are `BLAST_SNARE_LATE_MS` and
  `BLAST_JITTER` in both humanizers. HUMANIZE scales both, and it no longer
  pushes strokes into the 127 ceiling, so try it above 40%.
- PEAK: does the word tell you enough?
- FORM SEED is `.non_automatable()` as a trial. nih-plug's VST3 wrapper changes
  a param during audio only when the host sends the edit back, and nobody has
  seen yet whether Bitwig does that for a non-automatable one. The session log
  answers it: `form=N:SEED` must move in a session where ▶ steps through
  generated songs. If it moves, do the same for the other seven pickers
  (style, seed, song, form, meter, bars, fill). If it does not, remove the
  flag. The reason for the flag: `test drumgen` replayed recorded Seed, Meter
  and Song lanes at every play for months, and it looked like a plugin bug.

From 2026-10-12 (renders were sent with listening sheets; regenerate them
with the scripts in §6):

- Generated forms by ear (`scripts/audition_forms.py`): does each shape
  read as its name? Taste calls: is a meter turn at the Arc's peak a lift or a
  stumble, and is Slow Burn's missing payoff tension or anticlimax?
- Generated songs in Bitwig: ▶ past the hand-written ones, a pad that stores a form surviving a project reload, a host meter
  flip under Auto re-baking a form pad, and the `SONG` line in the log.
- The four intro/outro sketch cells (`scripts/audition_cells.py`): keep,
  rework or drop? Songs of 14 plugin styles open and end on them since 2026-12-27, so
  normal use answers it. To drop one, change its line in `SECTION_LOANS`.
- `lord_snow_slow_six_4_4` (2026-12-27): the quiet stretch of Shrine Of Azura
  (*Riften*), measured from the stems (one snare every six ride strokes, the
  kick halfway) and then written by hand. Songs of `lord_snow` open, rest and
  end on it, in place of `feedback_wash_outro_4_4`. Heard in Bitwig on
  2026-12-27 in a Lord Snow song, and it stays. In 3/4 and 6/8 the meter
  adapter cut beat 4 and the snare with it, so songs there now play
  `lord_snow_slow_six_3_4`. That one is not heard yet.
- `kidcrash_slow_six_4_4` and `_3_4` (2026-12-27): the same six-beat cycle from
  the ending of Space Between Mountains (*Snacks*), but busy before the snare
  and open after it. Songs of `kidcrash` open, rest and end on it, in place of
  `euro_bell_intro_4_4`. Not heard yet.
- `lord_snow_crash_drive_4_4` (2026-12-27): the chorus of `lord_snow` songs, in
  place of `lord_snow_static_wall`, which the verse can pick too. Written by
  hand after 13 loud bars that Shrine Of Azura and Dark Cloud share: crash in
  eighths, snare on 2 and 4, kick in pairs, and one kick right after the snare
  on 4. It played in Bitwig on 2026-12-27, and the author gave no verdict yet.
- SAVE JAM from the first loop (2026-12-27): used in Bitwig on the same evening.
  The file holds the opening loop, and each finished part has the played number
  of bars (12, 63, 31, 28 and 6). The last part does not, see "Next session". A
  jam with the arranger loop on is not tried yet.
- The telegraph arrow is `▶`: check it at Bitwig's scale.
- SAVE .MID in song or form mode now puts the name in the file
  (`fugazi_arc42_…`); check the hook and the score still run.
- The help pass: hover texts at Bitwig's scale and tooltip delay.

From 2026-10-02:

- Song Mode into a chorus / blast: one kick and one crash on the downbeat, not
  a stacked pair. A zona groove: no doubled chick on beats 2 and 4.
- A /4 style forced to 6/8 and 7/8: it now keeps its pulse and loses the end of
  the figure, instead of playing at double speed. This one is a taste call.
- Store two pads, one with a forced meter, save, reopen: both play. Jam, stop,
  rewind, play: sound from bar 1. Loop a region across a pad switch.
- Clicking an empty pad while a pad plays copies that pad. Drag a knob: one undo step.
- Playback across a tempo ramp; a host in 9/8 or 12/8 under Auto; a 7/4 bar in
  the lanes.
- Open question, not a bug report: drumgen consumes the track's incoming notes
  as pad triggers and forwards none. Check that finger-drumming through the
  chain behaves the way you want.

Verified without a DAW (2026-10-12):

- The Streamlit GUI, headless via `scripts/gui-smoke.py`. Loop mode, a forced
  7/8 (reports the 7/8 cell that played), Open folder on a box with no file
  manager, a `2:blast 8:verse@7/8` arrangement and a Euclidean toms layer all
  generate with no error. The run found and fixed a preview bug: /8 bars drew
  four columns per eighth, and mixed-meter arrangements were bucketed by the
  first section's meter.
- The plugin editor, via `scripts/editor-shots.sh`: FORM to Maze, a form seed
  roll, STORE on a pad and a trigger. The forms the plugin built matched the
  CLI's exactly, the pad swapped on the barline (session log), and the header
  read `PAD 1 · posthardcore · MAZE 7919`.
- CI on [PR #1](https://github.com/dkoutavas/drumgen/pull/1): Python tests, Rust tests, and the Linux, Windows and macOS
  bundles all green.

Also open from the review, deliberately not touched: `vary_hits` still mutates
fills at bar 2+ (changing it alters ear-verified fill variety); `CLAUDE.md` is
long and carries narrative that belongs here; the Windows/WSL branches of the
Python GUI remain, small and labelled legacy.

Licence (decided 2026-10-02): GPL-3.0-or-later. nih-plug's VST3 bindings are
GPLv3, so the shipped VST3 binaries must comply with it regardless of what the
source says; one licence for the whole repo keeps the two consistent.

The 2026-08-01 queue, in order:

1. ~~Does Bitwig apply the meter map on `.mid` import?~~ No, it drops the
   time-signature changes. So SAVE JAM writes a `.txt` cue sheet with the
   bars where you enter them into the ruler.
2. ~~GUI help pass~~ built 2026-10-12: every control's hover names its state
   and what a click does (greyed-out ones say why), pad hovers name what the
   pad holds, and a `?` overlay explains build-then-jam with the pad colour
   legend. The overlay went on 2026-12-27, when keeping a pad became one click.
   Seen via `scripts/editor-shots.sh`; the test is whether the next
   person to meet the bank gets it without being told.
3. ~~Generated arrangements~~ built 2026-10-12 (CLI, engine port, plugin
   controls, bank), see `docs/generated-arrangements.md`. What is left is the
   listen above, then tuning the shapes by ear: they are data (`FORMS` in
   `arrangement_gen.py`, exported to the plugin), so a shape that reads wrong
   is an edit, an export and a fixture regeneration, not code.
4. `await_pending` still blocks the audio thread on every live param change,
   because Bitwig mislabels its engine as offline (lesson 12). It is bounded,
   a live request no longer waits behind a whole 16-slot refresh, and a failed
   build announces itself (`Published::Failed`, 2026-10-12) so the wait ends at
   once instead of stalling 500 ms. It remains a real-time violation by
   design; removing it needs a reliable live/offline signal Bitwig does not
   give.
5. ~~Editing a stored pad means trigger → tweak (exits bank) → re-store~~ built
   2026-12-27: the controls edit the playing pad, UNDO EDITS goes back. SAVE JAM
   exports each pad as it is at that moment, so an edit in mid-jam changes that
   pad in the whole export. If that matters, the ring must store patterns.
   A stretch that the knobs play after a pad is still not in the file, and the
   cue sheet says so.
   The two-bar view draws a downbeat that lands a hair early as the last
   sixteenth of the bar before (`grid_cells`). Sections that push, such as a
   chorus, show it often. The notes are right.
6. Tag v0.3.0 after `plugin-hardening` is merged into `main` and the author
   says yes. Open entries in the lists above do not block it if the author
   accepts them: bump `plugin/Cargo.toml`
   from `0.3.0-dev` and tag (CI refuses a tag that disagrees with it).

### The vocabulary matrix (measured 2026-07-25, the live problem)

Cells were authored per style as grooves, never per section function,
and Song Mode asks for the second. Coverage of a section = "some cell in the
pool carries one of that section's `SECTION_PREFERENCES` tags"; where none
does, `get_cell_for_section` picks at random from the pool. That is why an
`unwound` BLAST section played `slint_explosion`, correct engine behaviour
(it is the most intense cell Unwound owns), wrong-looking label. Since
2026-12-27 the screen says PEAK there: BLAST appears only over a cell that
blasts (`docs/label-and-style-review.md`).

Coin-flip pairs: 128/288 (44%) → 96/288 (33%) after the breakdown work →
80/270 (30%) re-measured 2026-10-12 over the 30 plugin pools (aliases are
exported once, so 270 pairs). Weighted by what the 9 shipped song forms demand:

| section | coin-flip pools | forms using it | priority |
|---|---|---|---|
| intro | 14 | 6 | 84 |
| outro | 15 | 5 | 75 |
| blast | 8 | 8 | 64 |
| build | 15 | 3 | 45 |
| atmospheric | 15 | 3 | 45 |

The intro/outro gaps are four families: DC/post-hardcore (posthardcore,
fugazi, q_and_not_u, drive_like_jehu, atdi), post-punk (post_punk,
preoccupations, shame, wipers), raein and faraquet, and blast/dbeat/liturgy
(+ lord_snow for outro). Lord Snow and Kidcrash have their own cells since
2026-12-27. One sketch per family was authored 2026-10-12
(`dc_pulse_intro_4_4`, `motorik_pulse_intro_4_4`, `euro_bell_intro_4_4`,
`feedback_wash_outro_4_4`). They are in NO pool, because joining one re-maps
which cell each seed picks in loop mode. Since 2026-12-27 songs borrow them,
and existing quiet cells for build and atmospheric, through `SECTION_LOANS`.
With that, every intro, build, atmospheric section and outro plays a fitting
cell in every meter, except a zona build in 7/8, which keeps its own groove.
The table above is the pools alone. A cell written for one style still beats a
shared one: write it, add it to the pool, remove the loan.

Blast is settled: 12 styles blast in every meter (four of them through a loan,
see `SECTION_LOANS`), and 18 do not and say PEAK. Intro and outro have loans, but two to
five styles share each borrowed one: sparse, deconstructing material of their own is
still the honest next target.

Two cheap fixes were measured and rejected — do not re-propose them:
appending each section's own name to its preference list changes 4 picks of 288
(coin flips 128→127, because `driving` already carries the load), and a
mechanical density-based tag pass only reaches 117 while zeroing the two
sections that were already healthiest. The gap is arc vocabulary; that means
authoring cells.

17 groove cells are functionally mute — no preference tag at all, so they
score 1 against a tagged sibling's 4 and can never win a section. For
`faraquet` and `math` it is their entire pool, which is why those two pick at
random everywhere. Ratcheted by a test; drive it down, never up.

Open taste call: six pools took a breakdown from a neighbouring family
because they had none of their own, zona, postrock, dbeat, raein,
sonic_youth, slint. Whether those styles should break down at all is the same
question as "unwound shouldn't blast", and it is the author's.

Queued, gated on need:
- Intro/outro cells for the pools that lack them (the intro/outro rows
  above): four sketches exist, one per family, and songs borrow them; their
  verdict decides whether the rest get authored in that shape.
- Tagging the 17 mute cells. Cheap, but measured as low-yield on its own;
  worth doing alongside authoring rather than in place of it.
- Corpus stage: two of its three blockers are closed (2026-10-12).
  `auto_tag_cell` now detects `quiet` and `build`/`crescendo` (thresholds pinned
  to authored cells), so imported material can win intro, build, atmospheric
  and outro sections in the CLI/GUI (not where the style has a loan: remove the
  `SECTION_LOANS` entry first); and `TAG_TO_POOLS` reaches every pool
  (style-name tags such as `zona`, `fugazi`, `raein`, applied by hand like the
  mined cells' provenance tags). The third stays by design: `export_cells.py`
  keeps imported cells out of the plugin, so Song Mode in the plugin only ever
  plays authored cells. A figure that earns it gets re-authored.
- Phrase-logic retrofit for older chatty grids (euro_screamo, posthardcore).
- Corpus stage: mass-import the author's years of Ableton projects
  (`als_extractor.py` → `midi_reader.py`), then the missing piece — a
  cells→probability-grid synthesizer that turns clusters of imported
  patterns into generative grids in his own voice. Blocked on nothing but
  need; the trigger is "output sounds generic-drumgen rather than like me".
- ML sits behind an explicit, possibly-never trigger: only if phrase-level
  development is still missing after real corpus use, and then only as an
  offline cell breeder in Python (never runtime inference), so the
  no-AI-at-runtime ethos survives.

Naming: "drumgen" is a placeholder. Greek direction chosen. Shortlist:
Áno Teleía (άνω τελεία, the raised dot: a pause that isn't a full stop;
the author's own phrase, and exactly how this music breathes), Palmós
(pulse), Chásma (the gap), Anása (breath), Diastolí (the heart's
expansion / the musical pause mark), Ripí (burst). Rename touches the
display name and docs only — `VST3_CLASS_ID` and `CLAP_ID` stay frozen so
saved projects never break.

## 9. Working style that fits this author

Terse and technical. He has limited hours and strong taste; respect
both. Lead with the outcome. When he reports something feels wrong, believe
him and find the mechanism; his instincts have been right every time so far
(the fills *were* mechanically static; the styles *were* bit-identical; the
grid *was* clipped). Ask before assuming a musical judgment. Ship in evening-
sized pieces with a listen at the end of each. Two behavioral modes are
usually active in his sessions: caveman (terse prose; normal prose in
code, commits, and security notes) and ponytail (laziest working
solution). Both are hook-enforced, honor them.

His guitar context, for pairing suggestions: tuning B–G♯–C♯–F♯–B–D♯,
mathy dissonant riffing, labyrinthine forms. He builds songs from loops first
and gives the drums to a human drummer later.

---

*Documentation map: `README.md` (install + usage), `CLAUDE.md` (repo
conventions, commands, architecture detail), `BITWIG.md` (wiring, recording,
yabridge), `NOTATION.md` (drummer handoff), `docs/generated-arrangements.md` (song forms: design and decisions, built),
`docs/label-and-style-review.md` (labels, loans and blasts: the reasons, built), `styles/drumgen-style-dna.md`
(genre rhythmic vocabulary reference).*
