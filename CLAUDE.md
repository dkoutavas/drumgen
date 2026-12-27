# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Read `PROJECT.md` first. It carries the project's purpose, aesthetics, core
beliefs (honesty, anti-generative-AI-music, DIY/open-source), current state,
hard-won lessons, and open threads. This file is the mechanical reference:
commands, architecture, conventions.

## Project Overview

drumgen is a pure-algorithmic drum MIDI generator — no AI, no model, no
inference. Hand-authored rhythmic "cells" are assembled by seeded algorithms,
humanized, and either written to `.mid` or emitted live from a VST3/CLAP plugin.
Primary host: Bitwig Studio on native Linux, driving Ugritone drums (via
yabridge). Targets screamo/emoviolence, post-hardcore, math rock, noise rock,
post-rock, atmospheric black metal, and jazz-on-hardcore ("zona").

Two frontends share one hand-duplicated engine: Python (authoring, CLI, GUI,
tools) and Rust (`plugin/`, the daily driver). Cells are data, exported from
Python into the plugin.

## Commands

```bash
# Setup
python -m venv .venv
source .venv/bin/activate  # or .venv/bin/activate.fish
pip install -r requirements.txt

# Run CLI
python drumgen.py --style screamo --tempo 180 --bars 4
python drumgen.py --style euro_screamo -a "8:build 8:drive 4:blast" --tempo 140
python drumgen.py --list-cells

# Generative mode (probability grids — different output each seed)
python drumgen.py --style faraquet --generative --tempo 140 --bars 8
python drumgen.py --style faraquet --generative --variations 3 --tempo 140 --bars 8

# Layer mode (mix instrument layers from different cells)
python drumgen.py --kick blast_traditional --cymbal shellac_floor_tom_drive --bars 4 --tempo 160

# Generated song form (shape + form seed; docs/generated-arrangements.md)
python drumgen.py --style fugazi --form arc --form-seed 42 --tempo 140

# Mixed meters in arrangement mode
python drumgen.py --style fugazi -a "4:verse@7/8 2:verse@4/4 4:verse@7/8" --tempo 130

# Run GUI
./run-drumgen              # auto-activates venv
# or manually: streamlit run app.py

# Test a kit mapping (one hit per instrument)
python drumgen.py --test-mapping ugritone

# Drummer notation: .mid -> MusicXML (open in MuseScore 4 -> PDF)
python notation.py ~/drumgen_output/take.mid
python drumgen.py --style zona --tempo 140 --bars 8 --musicxml   # generate + notate
./scripts/install-notation-hook.sh       # SAVE .MID in the plugin auto-notates

# Run tests (555 Python)
python -m pytest test_drumgen.py -v

# Validate the MIDI pipeline across many configurations (CI runs the quick mode)
python validate_midi.py                  # quick mode (8 styles)
python validate_midi.py --full           # exhaustive matrix
python validate_midi.py --style fugazi   # single style
```

### VST3/CLAP Plugin (Rust / nih-plug)

The plugin builds VST3 + CLAP. Native Linux + Bitwig is the target (Bitwig
loads either; prefer CLAP). Ableton Live is Windows/macOS only and does not
support CLAP, only the Windows VST3 artifact could ever load there.

After installing, restart the DAW — a loaded `.so` stays in memory, so
re-adding the device is not always enough to pick up a new build.

```bash
# Regenerate the embedded cell library after editing cell_library.py
python export_cells.py                   # writes plugin/cells/builtin.json
python export_cells.py --check           # exit 1 if it is stale (pytest checks too)
python export_golden.py [--check]        # the cross-engine golden vector; only regenerate when
                                         # the reference engine's output changed ON PURPOSE

# Native Linux build + install (-> ~/.vst3 and ~/.clap)
cd plugin && ./build-linux.sh            # --check to build without installing

# Manual fallback: cross-compile a Windows VST3/CLAP from Linux (mingw) -> plugin/dist/windows/
# (needs: rustup target add x86_64-pc-windows-gnu
#         openSUSE: sudo zypper in mingw64-cross-gcc)
cd plugin && ./build-windows.sh          # --install DIR to also copy the bundle

# Run Rust tests (196)
cd plugin && cargo test

# CI (.github/workflows/build-plugin.yml) builds Linux + Windows (native MSVC) +
# macOS bundles on push; a v* tag cuts a release. Prefer the CI MSVC artifact
# over the mingw cross-build for anything you actually install on Windows.
```

### MIDI Import & ALS Extraction

```bash
# Import a MIDI file as a cell
python midi_reader.py input.mid --name my_cell --tags blast,intense --kit ugritone

# Import from Addictive Drums source (note 48 = snare, not tom_high)
python midi_reader.py input.mid --kit addictive_drums --auto-tag

# Import all .mid files in a directory (auto-detect tags from content)
python midi_reader.py input_dir/ --auto-tag --kit addictive_drums

# List imported cells
python midi_reader.py --list

# Maintenance commands
python midi_reader.py --validate --kit addictive_drums
python midi_reader.py --stats
python midi_reader.py --retag            # CAUTION: erases hand-made tags (mined, band and style names); copy user_cells/ first
python midi_reader.py --dedup [--confirm]

# Extract MIDI clips from an Ableton .als project
python als_extractor.py project.als -o extracted/ --drums-only --verbose

# Recursively extract from a directory of .als files
python als_extractor.py /path/to/projects/ --recursive --drums-only

# Dry run (list clips without writing)
python als_extractor.py project.als --dry-run

# Full pipeline: extract → import → generate
python als_extractor.py project.als --drums-only -o /tmp/extract/
python midi_reader.py /tmp/extract/ --auto-tag --kit addictive_drums
python drumgen.py --cell my_imported_cell --bars 4 --tempo 120
```

## Architecture

The pipeline flows: CLI/GUI -> Assembler -> Cell Library + Humanizer -> MIDI Engine -> .mid file

A second frontend exists as a Rust VST3/CLAP plugin (`plugin/`) that ports the same engine and emits MIDI in real time inside a DAW instead of writing files (see "VST3 Plugin" below).

- `drumgen.py`: CLI entry point (argparse). Parses args, delegates to `assemble()`, `assemble_arrangement()`, or `assemble_layered()`, then `write_midi()`. Supports `--generative`, `--variations`, and layer mode (`--kick/--snare/--cymbal/--toms`). `OUTPUT_DIR` comes from `platform_paths.default_output_dir()`: `output/` next to the code on Linux/macOS, Windows Documents on Windows and (legacy) WSL. Bad input exits with a message, not a traceback (`_validate_args`; the engine validates time signatures, tempo, bars and section names). `_ts_suffix()` appends time signature to filenames for non-4/4 meters.
- `app.py`: Streamlit GUI. Same generation pipeline as CLI, mode-aware controls (Style/Cell disabled in layer mode, Bars disabled in arrangement mode), smart auto-filename, a MIDI-import expander. "Open folder" goes through `platform_paths.open_folder` (xdg-open on Linux). It reports the cell that actually played (`assemble()` returns `cell_name`). WSL path display helpers remain for the legacy WSL setup only.
- `pattern_text.py`: the GUI's text step-grid preview, kept out of `app.py` so pytest covers it. One column per sixteenth in every meter, bars from the real meter map (mixed-meter arrangements preview each bar in its own meter).
- `scripts/gui-smoke.py`: headless Playwright check of the Streamlit GUI (loop, forced 7/8, Open folder, arrangement, layer mode). Not in CI; run it when `app.py` changes (instructions in its docstring).
- `scripts/ab_render.py`: renders the same take from the engine at an older commit and at HEAD (git worktree), to MP3 via FluidSynth + a GM soundfont, plus MusicXML and a MuseScore PDF, with a listening sheet. How to judge an engine change by ear without a DAW. Cases live at the top of the file.
- `scripts/audition_cells.py`: renders candidate cells (loop, and inside a song with the cell added to a pool in-process only) so a new cell can be heard before it joins a pool. Candidates are listed at the top.
- `platform_paths.py`: where output goes and how to open it. WSL is detected from the kernel (`/proc/version`), never from `/mnt/c` existing.
- `assembler.py`: Core orchestrator. Three main functions:
  - `assemble()`: Single-cell mode: repeats a cell for N bars, inserting fills if requested. Supports `generative=True` to prefer probability grid cells.
  - `assemble_arrangement()`: Multi-section mode: parses arrangement strings like `"4:build 8:drive@7/8 2:blast"`, picks best cell per section via tag scoring. Supports per-section time signatures via `@N/M` suffix and `generative=True`.
  - `assemble_layered()`: Layer mode: mixes instrument layers (kick/snare/cymbal/toms) from different cells into one pattern, with conflict resolution.
  - Also handles: hit normalization (4-tuple to 5-tuple), probability grid realization (`realize_probability_grid`), physical constraint validation, layer extraction/conflict resolution, variation mutations (`vary_hits`), velocity drift per section, per-bar humanize overrides. All three assemble functions apply advanced humanization post-processing (flam, ghost clustering) after bar loop and pass section drift into `_process_bar()`.
- `cell_library.py`: All rhythmic cells defined as Python functions returning dicts. Includes both fixed cells (with `hits`) and probability grid cells (with `type: "probability"` and `grid`). Contains `CELLS` registry, `STYLE_POOLS` (style -> list of cell names), `SECTION_PREFERENCES` (section type -> preferred tags), `SECTION_LOANS` (style -> section type -> the cell, or one cell per meter, that a song plays there in place of the pool), and lookup functions (`get_cell`, `get_pool`, `get_section_loan`, `get_cell_for_section`). Loads user-imported cells from `user_cells/` via `load_user_cells()` and auto-integrates them into `STYLE_POOLS` via `TAG_TO_POOLS` tag-to-pool mapping.
- `test_drumgen.py`: Test suite (pytest, 555 tests). Covers cell integrity, time signatures, style pools, assembler, humanizer, MIDI engine, end-to-end generation, probability grids, layer mode, mixed meters (including note position verification), variations, Phase 3 style palette expansion, advanced humanization (velocity contour, flam, section drift, ghost clustering, seed reproducibility), MIDI duration overshoot verification for odd meters, Stage-1 shaped randomness (trig conditions, Euclidean realization, steering determinism), section dynamics, into-aware fill sections, the zona pool's format discipline, the notation round-trip, generated song forms, section loans and the blast feel.
- `midi_reader.py`: Standalone CLI + importable library. Reads `.mid` files via mido, converts to drumgen's native cell format (flat 5-tuple hits), saves as JSON in `user_cells/`. Includes content-based auto-tagging (`auto_tag_cell()`, which also detects `quiet` and `build`/`crescendo` with thresholds pinned to authored cells), validation (`validate_cell()`), hit deduplication, trailing bar trim, and content hashing for dedup. Auto-generated cell names include `_{bpm}bpm` suffix when BPM metadata is available (explicit `--name` is not affected). Exposes `midi_to_cell()`, `save_cell()`, `auto_tag_cell()`, `validate_cell()` for GUI use.
- `als_extractor.py`: Standalone CLI. Opens `.als` files (gzip-compressed XML), finds MidiClip elements from both Session and Arrangement views, writes each as a `.mid` file to `extracted/`. Filters non-drum tracks via name blacklist (synth, sampler, pad, etc.) when `--drums-only` is used.
- `arrangement_gen.py`: generated song forms. `FORMS` holds six shape templates as data (slots of section types, bar choices, per-mille chances, `repeat` groups); `generate_form(shape, form_seed, style)` returns an ordinary arrangement string. Every choice comes from SplitMix64 (`Dice`), never an engine RNG, so the Rust port can produce the identical form: stream 0 rolls structure, stream 1 meter turns (verses/drives only, into meters the style's BUILT-IN cells own, only when the meter is Auto). Tidy rules (fills only before intense sections, silence caps, merging, 12–40 bars) use no dice. Mirrored in `plugin/src/engine/arrangement_gen.rs`; the plugin exposes it as the FORM and FORM SEED params.
- `scripts/audition_forms.py`: renders one form per shape (MP3, MusicXML, PDF) with a sheet giving each section's start time and cell.
- `scripts/editor-shots.sh OUT`: screenshots the PLUGIN editor without a DAW. Builds a throwaway copy of `plugin/` with nih-plug's `standalone` feature and a `[patch]`ed baseview (Xvfb's llvmpipe has no sRGB framebuffer), runs it on a virtual display with a scratch HOME, clicks through `STEPS` (window coordinates, update them when the layout moves) and grabs PNGs plus the session log. Needs xvfb, libgl1-mesa-dri, xdotool, ffmpeg. Run it when `editor.rs` changes; tests cannot see a layout or a missing glyph.
- `humanizer.py`: `Humanizer` class with seeded RNG. Per-instrument velocity variance tables (25 instruments), timing tendencies (e.g., snare slightly late, ride slightly early), swing application. Advanced humanization: velocity contour (wrist pattern for cymbals including hihat_wide_open + beat-1 emphasis), section push/pull drift (verse drags, chorus pushes, build gradually pushes), kick-snare flam (kick pulled 5-12ms early on simultaneous hits), and ghost note clustering (ghosts gravitate toward snare accents, style-dependent via `_CLUSTER_TAG_AMOUNTS`). Module-level helpers: `get_cluster_amount(cell)`, `infer_section_type(cell)`.
- `midi_engine.py`: Position-to-tick math and MIDI file writing via `mido`. Constants: PPQ=480, note duration=30 ticks, MIDI channel=9. Includes note overlap prevention (inserts early note_off when humanizer timing causes pitch collisions). Note_off events are clamped to the expected bar boundary so MIDI clips don't overshoot the grid in DAWs (especially important for odd meters). Time signature meta messages and note events are interleaved in a single sorted pass (by absolute tick) to avoid mixed-meter delta calculation bugs. Resolves kit aliases so aliased instrument names map to the correct MIDI note. `unique_filepath()` utility auto-increments filename suffix (`_1`, `_2`, etc.) to prevent overwriting existing files, used by both CLI and GUI.
- `notation.py`: `.mid` → drum-staff MusicXML for a human drummer. Snaps ticks to the sixteenth grid (lossless: the whole vocabulary is 16th-based), recovers velocity levels via `midi_reader._classify_velocity`, emits two voices (hands stems-up / feet stems-down with `<backup>`), x noteheads for cymbals, circle-x for open hats, parenthesized ghost snares, accents, and a fresh `<time>` at every meter change. `<midi-unpitched>` is 1-based (classic silent off-by-one). Open the result in MuseScore 4 → PDF. See `NOTATION.md`.
- `scripts/install-notation-hook.sh`: Writes `~/.config/drumgen/on_save`, the executable the plugin spawns after SAVE .MID (detached, fire-and-forget). Installing it makes every plugin save also render a score.
- `validate_midi.py`: Standalone validation script (run directly; CI runs its quick mode; it has no pytest tests). Generates MIDI across many style/cell/meter/tempo configurations and checks pipeline correctness (bar alignment, note bounds, round-trip via `midi_to_cell`).
- `setup.sh`: first setup in one step: the venv, the packages, and the folders `output/` and `user_cells/`.
- `run-drumgen`: Bash launcher script. Activates venv and runs `streamlit run app.py`. Under WSL only, sets `BROWSER=explorer.exe` so Streamlit opens in the Windows browser.
- `export_golden.py`: writes `plugin/fixtures/golden_vector.json`, the cross-engine fixture the Rust side checks: a list of vectors, today a 4/4 fixed cell and a 7/8 Euclidean cell over 4 bars (Euclidean placement uses no RNG, so it pins the /8 tick math and the Euclidean port exactly). Ticks, notes and order must match; velocity within ±6. A `forms` list pins generated song forms (216 cases: shape × form seed × style × home meter × Auto) and must match exactly, since form dice are integer SplitMix64. `--check` writes nothing.
- `preview.py`: Optional FluidSynth-based WAV rendering for the Streamlit GUI.
- `kit_mappings/`: JSON files mapping instrument names to MIDI note numbers. Default: `ugritone.json` (25 instruments including chokes, fx cymbals, ride_crash, china_2, hihat_wide_open, tom_mid_high). Also `addictive_drums.json` (note 48 = snare) and `general_midi.json`. Kit files support an `aliases` field for additional note-to-instrument mappings (e.g., `floor_tom` → `tom_floor`).
- `user_cells/`: Directory for imported cell JSON files (gitignored). Loaded automatically by `cell_library.py` at import time.
- `extracted/`: Directory for MIDI files extracted from .als projects (gitignored).
- `styles/drumgen-style-dna.md`: Reference document describing rhythmic vocabulary per genre (blast beats, d-beats, Shellac precision, etc.). Genre reference, not an inventory of pools (the `shellac` pool is gone, newer styles are not covered). Build-time guidance for a human or agent; no code reads it.

### VST3 Plugin (`plugin/`)

A Rust port of the core engine as a VST3/CLAP plugin (nih-plug). Pure MIDI
generator, no audio processing: it reads the DAW transport and emits notes that
drive a drum sampler after it in the same Bitwig device chain (see
`BITWIG.md`). A dummy stereo output exists only because some DAWs refuse to load
a plugin without one, never remove it.

- `plugin/src/engine/`: Hand-duplicated port of the Python engine: `midi_math.rs` (PPQ=480, position→tick), `cell.rs` (instruments, `TrigCond`, `Limb`), `humanizer.rs`, `assembler.rs`, `cell_library.rs`, `arrangement_gen.rs` (song forms; its templates come from `builtin.json`'s `forms` list, exported from `arrangement_gen.FORMS`, so only the rules are duplicated and the draw order is the contract). When changing engine logic in Python, mirror it here (and vice versa).
- `plugin/src/lib.rs`: nih-plug `Plugin` impl. Change detection (discrete params regenerate instantly; continuous ones use a 150ms settle), immediate pattern swap with note flush, `u128` active-note mask, host tempo + time signature reading, and relaxed atomic stores per buffer publishing the playhead tick and the bank state (active/queued/ready) for the GUI. Beyond those the audio thread only does `try_lock` on the bank and the pattern view, `try_send` of Copy log events, and the bounded `await_pending` wait (lesson 12 in PROJECT.md). Keep it that way. `window_start` (pattern-relative buffer start), `seam_start` in `playback.rs` (closes double/dropped hits on a buffer seam), `SlotWatch` (re-requests an unanswered pad build) and `narrow_dirty` are pure helpers with their own tests.
- `plugin/src/params.rs`: DAW-automatable params: `style`, `humanize`, `bars`, `seed`, `swing`, `meter`, `fill`, `song`, `form`, `form_seed` (appended last so saved projects keep their state). Also owns `METERS`/`FILLS`/`SONGS`/`FORM_SHAPES` tables (`FORM_SHAPES` is pinned to builtin.json's `forms` order by a test), the `songs.txt` loader (`OnceLock`, strict validator, starter-file planting), the editor size + persisted `editor-state-v2` key, and the pattern bank types (`SlotSnapshot`/`BankState`/`BankShared`, persisted under `bank-v1`; `sanitize_bank` repairs a restored bank against the current library — style name wins, index is the fallback, unresolvable slots drop; a form is stored by shape KEY plus form seed, an unknown key restores as Off).
- `plugin/src/worker.rs`: `GenWorker`: the generation thread. `GenRequest` in, `Arc<Pattern>` out, crossbeam channels with latest-wins coalescing. `request()` returns whether the send was accepted, the caller must not record a dropped request as sent. Bank slots use `request_slot`/`try_recv_slot`: per-slot latest-wins, NEVER coalesced across slots (a 16-slot refresh must produce 16 patterns), delivered on a dedicated channel. `build_pattern` is shared by both paths so a stored slot is note-identical to the live pattern it captured. The live channel carries `Published` (a pattern, or `Failed { generation }` when a build panicked), so `await_pending` stops waiting the moment its request fails; `try_recv_latest`/`recv_timeout` skip or end on a failure.
- `plugin/src/pattern.rs`: Immutable baked `Pattern`: sorted events, `bar_starts`, `time_signatures`, `sections`, tempo, the raw display seed (not the salted one), `song_name` (a SONG's label or a form's "MAZE 7919") and `arrangement` (the string that built it; empty in loop mode).
- `plugin/src/playback.rs`: Stateless, allocation-free scan of a tick window into a reused scratch `Vec`; pattern-relative offsets (an absolute-position bug once collapsed all humanization after loop 1).
- `plugin/src/generation.rs`: `GenerationManager`: owns the `CellLibrary`; `generate()` (loop mode), `generate_arrangement()` (Song Mode) and `form_arrangement()` (a generated form's name and string). Applies the two plugin-boundary policies: FNV-1a style-name seed salt and the vary floor when no probability cell is reachable.
- `plugin/src/editor.rs`: The 8-bit GUI (see Key Concepts). 720×440, resizable grip, countdown line (`now_line`), `timeline`, two-bar `lanes`, the LOOP / SONG row (`part_row`), NEW BEAT/PREVIOUS/SEED/SAVE. The controls never write a param themselves: they change a copy of a `SlotGen` (`now` → `edit`), and one commit per frame sends the difference to the host params (`write_params`) or to the playing pad (`PadEdits::write`). `UiState.pad` says which, and holds still while a mouse button is down.
- `plugin/src/export.rs`: Hand-rolled SMF (format 0) writer for SAVE .MID, plus the `on_save` hook spawn. File and track names carry the song or form (`fugazi_arc42_140bpm_…`). `save_pattern` and `save_jam` share `create_unique`: the `_1`, `_2` suffix is chosen with `create_new`, one atomic step, so two instances cannot truncate each other's take.
- `plugin/src/jam.rs`: The jam recorder. `JamRing` (in `params.rs`, inside the bank) records what plays at transport start (the active pad, or `JAM_KNOBS` for the knob pattern) and every pad switch with the absolute tick that pad's bar 1 landed on. The first entry carries `JAM_OPENING`: its tick is where playing started, not a bar 1. A new knob pattern before the first pad restarts the jam (`Drumgen::open_jam`), except when only the host's tempo moved. A stop or a bank exit closes the run with an end marker (`exit_bank` writes its own). Ticks count played time (`jam_shift`), because the arranger loop moves the host position back. `stitch` tiles each pad across its span into one `Pattern` on one running bar grid, with the meter map re-based and equal meters merged, and `cue_sheet` renders that map as text. SAVE JAM writes the `.mid` plus the `.txt` cue sheet under one stem, because Bitwig discards MIDI time-signature meta on import. The ring costs the audio thread two atomic stores per switch.
- `plugin/cells/builtin.json`: Built-in cells + style pools + section preferences embedded into the plugin. Generated by `export_cells.py` from `cell_library.py` (imported user cells are excluded), rerun the export after adding or editing built-in cells.
- `plugin/build-windows.sh`: manual fallback; cross-compiles with `cargo xtask bundle` (mingw-w64 target) into `plugin/dist/windows/`, `--install DIR` copies the bundle. Prefer CI's native MSVC artifact.
- `export_cells.py`: Serializes `CELLS`/`STYLE_POOLS`/`SECTION_PREFERENCES`/`SECTION_LOANS` to `plugin/cells/builtin.json`.

## Key Concepts

Cell format: Each cell is a dict with `name`, `tags`, `time_sig`, `num_bars`, `humanize`, `role` (groove/fill/transition), and `hits`. Single-bar cells use 4-tuples `(beat, sub, instrument, velocity_level)`. Multi-bar cells use 5-tuples `(bar, beat, sub, instrument, velocity_level)`. Sub values: 0.0=on beat, 0.25=sixteenth, 0.5=eighth, 0.75=dotted eighth.

Probability grid cells: Cells with `type: "probability"` use `grid` instead of `hits`. Grid entries are 5-tuples `(beat, sub, instrument, probability, velocity_level)` for single-bar or 6-tuples `(bar, beat, sub, instrument, probability, velocity_level)` for multi-bar. Each entry has a probability (0.0-1.0) that determines whether the hit is included on each realization. Different seeds produce different patterns from the same grid. Physical constraints (limb conflicts) are validated after realization.

Euclidean cells: `type: "euclidean"` with `limbs`, each `{instrument, pulses, steps, rotation, velocity, dice_rotate}`. Each limb tiles its own `steps`-slot cycle across the pattern with no bar reset (polymeter), so co-prime limbs phase for many bars. `dice_rotate: true` limbs take a seed-derived rotation (the dice re-voices them); anchors hold. Slots are sixteenths: 4 per beat in /4 meters, 2 per beat in /8. Deterministic, consumes no RNG.

Trig conditions: an optional trailing string on a probability-grid entry, evaluated before the roll (so a failed condition consumes no RNG): `"A:B"` fires on pass A of every B cell cycles, `"1st"`/`"last"` gate by pattern position, `"pre"`/`"!pre"` react to whether the previous entry in that bar fired. This is how cells get memory and phrase logic. Malformed conditions fail open in both engines.

Shaped randomness: `realize_probability_grid` applies a syncopation guard (a bar whose kick/snare offbeat ratio leaves `[0.10, 0.60]` is re-rolled once — Witek et al.'s inverted-U) and a tension envelope ramping mid-band probabilities across the pattern, scaled per section. Tuning knobs: `SYNC_LO/SYNC_HI`, `TENSION_START/TENSION_END` at the top of the Stage-1 block in `assembler.py` and `assembler.rs`, keep them in sync.

Section dynamics: `SECTION_DYNAMICS` (assembler.py) / `section_dynamics()` (assembler.rs) maps each section type to `(vel_base, vel_slope_per_bar, tension_mult)`. A build starts −12 velocity and climbs ~15 over 8 bars while running denser; atmospheric sits −14 and thin; blast lands +7 and thick, but the kick and snare of a blast cell skip that boost (see Blast feel). Supersedes the old up/down drift.

Song Mode: the `song` param picks an arrangement string from `SONGS` (params.rs; index 0 is Off, so 9 built-in forms) grounded in real records — or from the user's `~/.config/drumgen/songs.txt` (`Name | 3:verse@7/8 2:blast …`, loaded once at instantiation, strict validator, whole-line reject with `nih_log`, starter file planted when missing). Song Mode drives the same `assemble_arrangement` the Python CLI uses; BARS/FILL are ignored while a song is active and METER is its home meter.

Generated forms (FORM + FORM SEED): the worker turns (shape, form seed, style, home meter, METER-is-Auto) into an arrangement string with `engine/arrangement_gen.rs` (`GenerationManager::form_arrangement`), then plays it exactly like a SONG; FORM overrides SONG. The editor shows SONG, FORM and FORM SEED as one choice, `params::Part` (`Loop`, `Written(song)`, `Generated(form, seed)`): the third column of `SONGS` files each hand-written song under a layout, and `Part::next`/`previous` walk a layout. The three host params stay, for saved projects and automation. `GenRequest.meter_auto` exists because under Auto `meter` carries the host's meter, and only Auto may turn meters. The pattern carries `song_name` ("MAZE 7919") and `arrangement`; the log writes a `SONG` line with both. Same shape + seed + style = the CLI's `--form/--form-seed` output, pinned by the cross-engine fixture.

Fill sections: a `fill` section resolves via `get_cell_for_section`'s special case — `role == "fill"` cells library-wide (fills deliberately live outside style pools), meter-filtered, preferring cells tagged `into_<next_section>`. In loop mode the FILL param swaps a meter-matched fill in every N bars, drawn per fill bar so consecutive fills differ.

Velocity levels: `ghost`, `soft`, `normal`, `accent`, mapped to numeric ranges by the Humanizer.

Style pools vs STYLE_MAP: `STYLE_POOLS` maps a style name to a list of cell names (used in arrangement mode for section-aware selection). `STYLE_MAP` is a backward-compat shortcut mapping each style to its first cell.

Arrangement mode: Parses `"N:section_type"` or `"N:section_type@num/den"` tokens. Section types (intro, build, verse, chorus, drive, blast, breakdown, atmospheric, silence, fill, outro) have preferred tags in `SECTION_PREFERENCES`. The assembler scores pool cells against these preferences to pick the best match. Per-section time signatures are supported via the `@N/M` suffix (e.g. `"4:verse@7/8 2:fill@4/4"`).

Section loans: `SECTION_LOANS` (cell_library.py) names the cell that a style plays in one section instead of scoring its pool. A loan can name one cell per meter: the one whose bar is as long as the section's plays (a 3/4 cell also fits 6/8), else the first, adapted. A loan exists when the pool has no cell that suits the section, or not in every meter. Only songs read it, never loops: adding the cell to the pool instead would change every saved loop of the style, because the seed picks from the pool. The table is data in `builtin.json`, so only the lookup is mirrored (`section_loan` in `cell_library.rs`).

True labels: the plugin names a `blast` section `peak` on screen when its cell lacks the tag `blast` (`build_pattern` in `worker.rs`). 12 styles blast, 18 show PEAK, and tests pin both the list and the note count behind the tag. The arrangement string, the log and `songs.txt` only know `blast`.

Meter adapter: a bar's meter can differ from its cell's (a style with no cell in a forced meter, a host meter the pool lacks). `_adapt_to_bar` / `adapt_to_bar` fit the cell to the bar: same denominator, vamp the head of the figure to fill a wider bar and clip a narrower one, counting beats; different denominators, convert by TIME first so a quarter stays a quarter (a 4/4 cell in a 6/8 bar used to play its quarters as eighths, at double speed), then the same vamp/clip. The equal-denominator path decides RNG order for bars already heard and is pinned by a test against the old logic. The plugin also clamps the HOST's meter (`params::normalize_host_meter`: /4 or /8, 1..=15 beats, /2 folds to /4, anything else reads as "no host meter") before it reaches the engine. Intense sections (chorus, blast, breakdown, drive) get a crash and a kick on beat 1, each added only when the cell's own opening bar does not already play it (stacking them made a flam at every section change).

Layer mode: Mix instrument layers from different cells. Four layer groups: `kick`, `snare` (includes snare_ghost, snare_rim), `cymbal` (hihat, hihat_wide_open, ride, ride_crash, crash, crash chokes, china, china_2, splash, fx_cymbal_1/2), `toms` (tom_high, tom_mid_high, tom_mid, tom_low, tom_floor). Conflicts at the same position are resolved by priority (crash/china > ride_crash/fx/splash > ride > hihat, snare > tom). CLI: `--kick/--snare/--cymbal/--toms cell_name`. GUI: "Layer Mode" expander.

Generative mode: When `--generative` / `-g` is used, the assembler prefers probability grid cells from the style pool. Each seed produces a unique pattern. Use `--variations N` to generate N outputs with sequential seeds.

Advanced humanization: Four physics-based features that model real drumming, all scaling from the master humanize slider:
- Velocity contour: Wrist-pattern shaping for cymbals (ride, hihat, hihat_wide_open). Downbeat sub=0.0 gets +6, weakest sub=0.75 gets -5. Beat 1 gets an extra +4 boost. Deterministic (no RNG).
- Section push/pull drift: Timing shifts per bar based on section type. Verses gradually drag (+ms), choruses/blasts constantly push (-ms), builds gradually push, breakdowns drag. Deterministic.
- Kick-snare flam: When kick and snare land on the same tick (both velocity > 75), kick is pulled 5-12ms earlier. Only fires at humanize >= 0.2. Uses RNG.
- Ghost note clustering: Ghost notes gravitate toward nearby snare accents. Style-dependent intensity via `_CLUSTER_TAG_AMOUNTS` (faraquet=0.7, shellac=0.0). May add paired ghost notes. Uses RNG.

Blast feel: a groove cell with the tag `blast` (songs and loops, burst beats too) gets a snare that lands 8 ms × humanize late and random timing 1.5 times as wide (`BLAST_SNARE_LATE_MS`, `BLAST_JITTER`, in both humanizers, keep them in sync; not in layer mode), and its kick and snare ignore a positive section velocity offset: accents centre on 116, and +7 on top put a quarter of the strokes at exactly 127. Draws no extra RNG.

Processing order in `_process_bar()`: position_to_ticks → swing → humanize_timing → section drift → humanize_velocity → velocity_contour → velocity_offset clamp. Flam and ghost clustering are applied as post-processing after all bars are assembled.

At humanize=0, all advanced features early-return with no RNG calls, preserving backward compatibility.

Plugin GUI (8-bit): Sweetie-16 palette, Press Start 2P at 8/16px, feathering off, `CornerRadius::ZERO`. 720×440 with a plugin-side resize grip (the DAW's own border cannot resize it, nih-plug limitation); the lanes absorb any dragged space. Elements: the style button (shows `PAD n · style` while a pad plays; a click opens `style_panel`, all 30 styles in the six `params::STYLE_FAMILIES`, in place of everything below the header, and it stays open so that you can try several), HUMANIZE/SWING pixel knobs, a METER stepper, NEW BEAT (prime-stride seed roll) + PREVIOUS (the same stride back) + drag-scrub SEED + SAVE .MID + UNDO EDITS (only on a changed pad), the LOOP / SONG row (`part_row`: LOOP shows BARS and FILL, SONG shows the layouts and ◀ ▶ through their songs), the bank row (16 pads, the next empty one shows `+`, and SAVE JAM: the last pass, from its first loop to its last pad, as one `.mid` plus a cue sheet; meant for a stopped transport, but the button does not enforce it), a countdown line that never leaves its place (`CHORUS ▶ BLAST IN 2` → `▶ BLAST NOW`; a queued pad overrides it with `▶ PAD n NEXT BAR`), the timeline (`blocks` cuts the pattern into coloured sections, or bars in a loop; stopped, a click picks the bar to look at), and the lanes (this bar and the next, one column per sixteenth, height = loudness). Fill bars come from the playing pad's own FILL, not the knob's. Every control has a hover text naming its current state and what a click does, and a greyed-out control says why it is off; hover texts go through `tip()` for line spacing (the pixel font has no line gap). Pad hovers name what the pad holds (`slot_summary`). Repaint is 16ms while playing, 100ms stopped. Only characters a loaded font has: Press Start 2P plus egui's fallbacks miss many symbols (the die ⚄ and the small arrow ▸ rendered as boxes for months); `every_glyph_the_editor_shows_is_in_a_font` checks every string literal in editor.rs. If you change the window size, bump the `#[persist = "editor-state-vN"]` key or saved projects will restore the old size forever.

Pattern bank: 16 slots, each a param snapshot (style by NAME) with a pre-generated pattern, triggered by MIDI notes 36..51 or pad clicks, switch quantized to the next bar boundary. The bank is a PLAYBACK OVERLAY — it never writes params, and any host-side param change except tempo exits bank mode (tempo re-generates all slots instead, since patterns bake tempo). The host is not the user: `classify_change` in lib.rs tracks the METER param index next to the effective meter, so a host time-signature flip regenerates the live pattern and re-bakes Auto-meter pads (`plan_pump`'s auto mask) without exiting the bank, while a METER param change — even one that lands on the same effective meter — is a tweak and exits. The editor does not touch params while a pad plays: it edits the pad in place (`BankShared.changed` has one bit per slot, so only that pad regenerates; the new pattern keeps `origin`). `press()` decides what a pad press does: a click on the playing pad leaves the bank (or drops a queued pad), a MIDI hit there does nothing. Playback position is measured from `origin` (a `Drumgen` field, not on `Pattern`): normally 0, moved to the boundary on a slot switch so the new slot starts from its bar 1. Trigger gate reads the `stored` atomic mask (NOT "pattern arrived") so a press during the generation window queues instead of dying; the swap waits for the pattern. A click on an empty pad keeps what is playing (`params::store_source`): the pad that is active in bank mode, else the knobs. In bank mode the params are not what the user hears. Pad colors: dark empty, faint stored-generating, solid ready, lime+border playing, blinking queued. HARD-WON: never gate the bank pump on `ProcessMode` — Bitwig reports its live engine as Offline; the pump is non-blocking try_sends and needs no bounce protection (only `await_pending` does).

Output: The plugin writes to `~/drumgen_output/` (auto-incrementing filenames, the song or form and the time signature (non-4/4) in the name) and then spawns `~/.config/drumgen/on_save` if present. The Python CLI/GUI default to `output/` on Linux (`platform_paths.py`; the legacy WSL path display remains in `app.py`); the GUI folder is configurable and persisted in `.drumgen_config.json`.

Session log: the plugin appends one line per decision to `~/drumgen_output/drumgen.log` — transport edges, host meter flips, pad triggers (with the reject reason), swaps (with the origin tick), bank exits (with the cause), dirty causes, and every generation (`GEN`/`BUILT` with style name, bars, meters, event count, plus a `SONG name | arrangement` line in song or form mode, ready to paste into songs.txt; `BUILD FAILED` on a panic). The audio thread only try_sends Copy-only `LogEvent`s to the worker (drop-on-full — the log is a trace, not a ledger); the worker formats, writes, and flushes on a 250ms `recv_timeout` wake. Starts fresh past 1 MB. When debugging a field report, read the log before asking for screenshots: `tail -f ~/drumgen_output/drumgen.log` during a session shows the plugin's decisions live.

## Adding New Cells

1. Define a function in `cell_library.py` returning a cell dict (follow existing patterns).
2. Add the cell to the `CELLS` registry dict at the bottom of `cell_library.py`.
3. Add the cell name to relevant entries in `STYLE_POOLS`. A new style also needs a line in `STYLE_FAMILIES` (`plugin/src/params.rs`), or the editor cannot reach it; a test fails until it has one.
4. Use tags that match `SECTION_PREFERENCES` keys so arrangement mode can select the cell appropriately. If `SECTION_LOANS` has an entry for that style and section, songs play the loan, not your cell: remove the entry.

Adding probability grid cells: Same as above, but the cell dict uses `"type": "probability"` and `"grid"` instead of `"hits"`. Include `"generative"` in tags. Entries are 5-tuples `(beat, sub, inst, prob, vel)`, 6-tuples (either `(bar, …)` or `(…, cond)`, disambiguated by whether position 2 is a string), or 7-tuples with both.

Authoring lesson (important): probability where *structure* belongs reads as noise. Give a cell a dependable spine at 0.85–0.95 and let the dice pick the *variation*, not whether the groove exists. Two-bar phrase logic via trig conditions (`1:2` states a figure, `2:2` answers it) is what makes a cell sound like a drummer with intention, see the `zona` pool for the reference implementation.

Adding Euclidean cells: `"type": "euclidean"` with a `limbs` list. Keep one or two limbs as anchors (`dice_rotate: false`) so the groove has ground, and give the rest co-prime `steps` so they phase.

After ANY `cell_library.py` edit: run `python export_cells.py` to regenerate `plugin/cells/builtin.json`, then rebuild the plugin. Alias styles (`math`→`faraquet`, `blood_brothers`→`atdi`, `dry_cleaning`→`preoccupations`) are skipped at export while their pools stay byte-identical — if you add a cell to one, add it to its twin.

## Importing Cells from MIDI

Imported cells are stored as JSON in `user_cells/` and loaded automatically into `CELLS` at import time. They auto-integrate into `STYLE_POOLS` based on tag-to-pool mapping (`TAG_TO_POOLS` in `cell_library.py`; every pool is reachable, a test enforces it; style-name tags like `zona` or `fugazi` are applied by hand). They work seamlessly with `--cell`, `--list-cells`, arrangement mode, and the GUI.

Import format: Each JSON file contains a cell dict with `name`, `tags`, `time_sig`, `num_bars`, `humanize`, `role`, `hits` (flat 5-tuple list), `source: "imported"`, `source_file`, `content_hash`, and optionally `source_bpm`.

Kit selection: Use `--kit addictive_drums` when importing from Addictive Drums sources (note 48 = snare). Use `--kit ugritone` (default) for Ugritone sources. Kit mappings support an `aliases` field for multi-note-to-instrument mappings.

Import pipeline features:
- Content-based auto-tagging (`--auto-tag`): detects blast beats, halftime, backbeat, fills, density, ghost notes, odd meters, etc.
- Content hashing for dedup: identical patterns are skipped automatically
- Hit deduplication: multi-track merges resolved by keeping highest velocity
- Trailing bar trim: single-hit boundary bleed bars are removed
- Validation: rejects non-drum patterns (by name and content), pure-cymbal cells, and cells with <3 notes
- Non-drum track filtering in ALS extractor: synth/sampler/pad tracks blacklisted

Full pipeline: Use `als_extractor.py` to get .mid files from Ableton projects, then `midi_reader.py` to convert them to cells. Or upload .mid files directly through the Streamlit GUI's "Import MIDI as Cell" expander (supports preview, auto-tagging, and validation).

## Mined cells from reference records (`brainsnares`, 2026-07-26)

On the author's machine `user_cells/` holds 49 cells transcribed from reference records (it is gitignored, so a fresh clone has none):
Kidcrash *Snacks* (40), Lord Snow, and Ruined Families. They came from
brainsnares (`~/dev/brainsnares`, named after Kidcrash *Snacks* track 6), which
runs demucs → LarsNet per-drum stems → onset transcription → interpretation →
recurring-bar clustering. Its `README.md` covers the use, its `NOTES.md` the
reasons, the measured rules and what failed, and its `CLAUDE.md` the commands.
Its `quiet_parts.py` finds calm passages; the `*_slow_six_*` cells were measured
on two of them and then written by hand. Treat it as drumgen's companion tool for the library-building phase.

That tool measures and counts. It detects onsets, arbitrates energy between
stems, and finds consensus over repeated bars, so no model generates notes and
the anti-generative-AI line holds. The cells are still transcriptions rather
than authored vocabulary, and that distinction drives everything below.

### Identifying them

Tagged `mined` plus the source band (`kidcrash`, `lord_snow`,
`ruined_families`), on top of the usual `imported` and content-derived tags.
Names follow `<band>_<track>_<rank>_x<recurrence>`, as in
`kc_mountains_01_x13`, where `x13` means that bar figure recurred 13 times in
the track. Higher recurrence means the figure carried more of the song.

### Treat them as raw material

- Velocities skew accent-heavy, because the transcriber anchors velocity at the
  95th percentile of each drum's hit energy, which maps to 120. Hand-edit
  levels in the JSON if a cell reads hot.
- Kick and snare interplay is the weakest part of the transcription. Toms,
  crash-riding, and overall density were verified good by ear.
- Everything is quantized to sixteenths. The source drummer's microtiming could
  not be recovered, since the beat grid is unreliable on this material, so feel
  has to come from the humanizer rather than the imported timing.

### Do not ship them

`export_cells.py` skips `source == "imported"`, so mined cells never reach
`plugin/cells/builtin.json` or the VST. That is deliberate, so keep it that
way. They are for the Python CLI and GUI, and for dragging into the DAW.

Rhythms are not copyrightable, but transcriptions of identifiable songs should
not be published. If a mined figure earns permanence, hand-author it into
`cell_library.py` as its own cell, which is also the only form that reaches the
plugin. That re-authoring step is the intended path rather than a formality.

### Importing more of them

`auto_tag_cell` rebuilds the tag set from scratch and silently discards
caller-supplied `--tags`, and `_import_directory` accepts no `--name` or
`--tags` at all. Bulk directory import therefore yields doubled
`_<bpm>bpm_<bpm>bpm` names and no provenance. Import per file with an explicit
`--name`, then patch tags into the JSON afterwards, which is how the current 49
were done. Two source cells were correctly rejected by `validate_cell` as
pure-cymbal patterns. That guardrail is working, so do not `--force` past it.

## Physical Constraints

Cells must respect real drummer limb constraints (documented in `styles/drumgen-style-dna.md` section 13): no ride+crash simultaneously, no hi-hat+ride simultaneously, no snare+tom simultaneously, no cymbals during fills (except crash at the end). Hand+foot combinations are legal (`hihat_pedal` counts as a foot and coexists with cymbals). The assembler enforces these after realization via `_validate_physical_constraints` / `validate_physical_constraints`.

## Working agreements

- Nothing is "done" until it has been heard in the DAW. Tests green + build installed means ready to verify; verification is the listen itself. Say so in commit messages.
- Mirror engine changes across `*.py` and `plugin/src/engine/*.rs`. Cross-engine RNG bit-parity is impossible (Mersenne Twister vs ChaCha8) and not a goal; structural parity is.
- Determinism is a feature: same seed + same params = identical notes. Never introduce unseeded randomness or `HashMap` iteration into an RNG-consuming path (use `BTreeMap`).
- The audio thread does no allocation, no blocking lock (`try_lock` only), no file IO, and no generation. It publishes state to the GUI with relaxed atomics (playhead tick, bank state). The one wait it can make, `await_pending`, is bounded by `OFFLINE_WAIT`: an unbounded wait hung the audio thread when a build panicked.
- The repository is GPL-3.0-or-later (`LICENSE`), because nih-plug's VST3 bindings are GPLv3. A new dependency has to be GPLv3-compatible (MIT, ISC, Apache-2.0 and BSD are; a proprietary or GPLv2-only crate is not).
- Deliberate shortcuts get a `ponytail:` comment naming the ceiling and the upgrade path.
- Run `python -m pytest test_drumgen.py -q` and `cd plugin && cargo test` before committing anything that touches shared behavior.
