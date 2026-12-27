# SAVE JAM: two gaps and a plan

Status: draft of 2026-12-27. Nothing here is built. The author decides on gap 2 before any code.

SAVE JAM writes the last pass of the transport as one `.mid` file. The first real session in Bitwig (five pads, about 30 changes on pads, eight saves) showed two gaps.

| Case | In the file | Played |
|---|---|---|
| Save after the stop | 12, 63, 31, 28, 6 and 43 bars | The same |
| Save during playback, last part | 25 bars | About 42 bars |
| Pad 1, which changed style two times | `lord_snow` in all 63 bars | `q_and_not_u`, `unwound`, then `lord_snow` |

## Gap 1: a save during playback

The recorder (`JamRing` in `plugin/src/params.rs`) writes an end mark only at a stop or at an exit from the pads. During playback, the last part has no end. `stitch` in `plugin/src/jam.rs` then writes one pass of the pattern.

Plan:

1. Add one atomic number to `JamRing`: the current position on the clock of the jam.
2. In `process` in `plugin/src/lib.rs`, store `jam_tick` of the end of each buffer while the transport plays. This is one relaxed store.
3. In `stitch`, use that number as the end of an open part. Keep the one-pass rule for the case that the number is not after the start of the part.
4. Correct the comment above `JamRing::snapshot`. It says that the author saves only after a stop.

Tests: an open part of 42 bars gives 42 bars, and `an_unclosed_run_falls_back_to_one_pass_of_the_pattern` still passes. No notes of a loop or a song change.

## Gap 2: a pad that changes during the jam

The ring keeps pad numbers, not patterns. The export then reads the pattern that the pad has at that moment. A changed pad takes over at once and keeps its phase (the `bank_swapped` branch in `process`), but the recorder does not see this.

Three options:

| Option | Result | Cost |
|---|---|---|
| A. Keep a pattern for each entry of the ring | The file holds what you heard. | An array of 64 shared pattern pointers on the audio thread, and a copy for the editor. Old pointers go to the bin of the worker. |
| B. Keep the settings for each entry, and build the patterns again at the export | The same file, less memory. | The export waits for the worker. The audio thread does not have the settings today. |
| C. Change nothing, and say it in the cue sheet | The file stays wrong, but it says so. | One flag. |

Recommendation: option A. The seed makes B possible, but A has fewer steps that can fail.

Open points of option A:

- A change starts in the middle of a bar, and its pattern keeps the phase of the pad. An entry needs two numbers: where it starts, and where bar 1 of the pattern is. Today, only the opening entry can start in the middle of a pattern.
- A part that starts in the middle of a bar needs a rule. `stitch` writes full bars only. The simplest rule: the new sound owns the bar in which it starts.
- About 30 changes in four minutes fill half of the 64 entries. A change that lasts less than one bar can replace the entry before it.
- The ring is lock-free. A pattern pointer is not one number, so the copy for the editor needs the `try_lock` pattern of `publish_slot_views`.

Tests: a pad that changes in bar 5 of 8 gives two parts with 4 bars each, with the right notes in each. The audio thread does not allocate and does not wait.
