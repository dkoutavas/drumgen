# drumgen

A drum-part generator for labyrinthine heavy music. Hand-authored rhythmic
cells, assembled by seeded algorithms, humanized like a player, emitted live
from a native VST3/CLAP plugin, or written to `.mid` from a CLI.

No AI, no model, no inference: every note traces back to a musical decision
someone made on purpose. It stands in for the session drummer you don't have
at your desk, and leaves the composing to you.

Built for Bitwig Studio on native Linux + Ugritone drums. Targets
screamo/emoviolence, post-hardcore, math rock, noise rock, post-rock,
atmospheric black metal, and jazz-on-hardcore.

→ [PROJECT.md](PROJECT.md), purpose, beliefs, state, architecture, lessons
(read this to understand the project)
→ [BITWIG.md](BITWIG.md), plugin wiring, recording takes, yabridge
→ [NOTATION.md](NOTATION.md), handing charts to a human drummer

---

## The plugin (daily driver)

```bash
python -m venv .venv && source .venv/bin/activate
pip install -r requirements.txt

cd plugin && ./build-linux.sh     # builds + installs to ~/.vst3 and ~/.clap
```

Then in Bitwig: one instrument track, device chain = drumgen → your drum
sampler, press play. (Restart Bitwig after reinstalling, the old `.so` stays
in memory.) If the plugin does not show up: Settings → Locations, make sure
`~/.vst3` and `~/.clap` are scanned.

Building needs a Rust toolchain plus the X11 and OpenGL development headers the
GUI links. On Debian/Ubuntu (what CI installs):

```bash
sudo apt install pkg-config libx11-dev libxcb1-dev libx11-xcb-dev libxcursor-dev \
  libxkbcommon-dev libgl1-mesa-dev libxcb-icccm4-dev libxcb-dri2-0-dev
```

On openSUSE install the `-devel` packages of the same libraries. Without them
`cargo` stops early on a missing `gl.pc` or `x11-xcb.pc`.

### What the plugin gives you

| Control | Does |
|---|---|
| STYLE | 30 genre pools: each produces a distinctly different beat. The button at the top right opens all of them, in six families |
| LOOP | A groove that repeats: BARS sets its length, FILL puts a drum break on every 8th, 4th or 2nd bar |
| SONG | A whole 12–40 bar song skeleton with section dynamics, stops and meter turns. Pick a layout (Verse/Chor, Arc, Stop/Go, Quiet/Loud, Maze, Slow Burn), then step through its songs with ◀ ▶: the 9 hand-written ones first, then generated ones that never run out. Your own songs (below) get a MINE layout. A generated song is named by layout and number, and gives the same song in the CLI (`--form arc --form-seed 7919`) |
| NEW BEAT / PREVIOUS / SEED | Roll new notes for the loop or the song, or go back to the roll before. Same seed = same notes, forever; drag SEED to scrub |
| KEEP: pads 1–16 | The pattern bank. Click an empty pad (the next one shows `+`) and it keeps what is playing: the pad that is playing, or the knobs when no pad is. Click a kept pad to switch to it on the next barline; MIDI notes 36–51 (C1 up in Bitwig's note names) trigger the same pads. Right-click clears. While a pad plays, the controls change that pad, and UNDO EDITS brings back the sound you kept. Pads persist with the project; patterns regenerate from their seeds |
| HUMANIZE / SWING | Velocity variance, timing tendencies, flam, ghost clustering / triplet lean (0.50 = full triplet) |
| METER | Auto follows the host's time signature live, or force 3/4 · 4/4 · 5/4 · 6/4 · 6/8 · 7/8 |
| Timeline | A big countdown line (`CHORUS ▶ BLAST IN 2`), the whole part as one strip of coloured sections with a playhead, and below it the bar that plays now next to the one that comes next: so you can keep both hands on the guitar. A taller block is a louder hit. BLAST means that the drummer really blasts; in a style that does not, the same section says PEAK. While stopped, click the strip to look at any bar |
| SAVE .MID | Writes the pattern to `~/drumgen_output/`: and renders a drum chart too, if you install the hook |
| SAVE JAM | Stop the transport, then write what you just played as one `.mid` on one bar grid, from the loop that you started on to the last pad, plus a `.txt` cue sheet of its time signatures (Bitwig drops meter changes on import, so you type them into the ruler). It holds the newest 64 entries: each start, pad switch, stop and exit from the pads is one |
| Hover texts | Hover any control to see what it is set to and what a click does (a greyed-out one says why). Hover a section on the timeline to see which cell plays there |
| Session log | The plugin writes one line per decision (triggers, switches, regenerations) to `~/drumgen_output/drumgen.log`, including every song or generated form as a ready `songs.txt` line. Attach it to a bug report, or watch it live with `tail -f` |

### Your own song forms

Edit `~/.config/drumgen/songs.txt` (the plugin plants a commented starter file
on first run), then restart the DAW:

```
My Maze | 2:atmospheric 3:verse@7/8 1:fill 2:blast 3:verse@7/8 4:build 1:fill 4:blast 2:outro
```

A song with one section is a loop that you can keep on a pad. `BITWIG.md` shows
how to jam with three of them.

Sections: `intro build verse chorus drive blast breakdown atmospheric silence
fill outro`. Meters via `@N/M`: /4 or /8, with 1 to 15 beats. A section has at
most 32 bars, a song at most 64. A bad line is rejected whole and logged
rather than silently played wrong.

### Charts for your drummer

```bash
./scripts/install-notation-hook.sh    # once
```

Now every SAVE .MID also writes a `.musicxml` next to it. Open it in
MuseScore 4 (free, native Linux) → export PDF: a real drum staff with ghost
notes in parentheses, x-notehead cymbals, accents, and explicit meter changes.
Details and the Guitar Pro verdict in [NOTATION.md](NOTATION.md).

---

## The CLI (authoring workshop)

```bash
# A pattern
python drumgen.py --style kidcrash --tempo 165 --bars 8 -o verse.mid

# A song form
python drumgen.py --style euro_screamo -a "2:intro 8:build 1:fill 4:blast" --tempo 140

# A generated song form: a shape and a form seed (0-9999). Same pair, same
# form, every time; --seed still rolls the notes. Shapes: verse_chorus, arc,
# stop_go, quiet_loud, maze, slow_burn. It prints a songs.txt line for the plugin.
python drumgen.py --style fugazi --form maze --form-seed 2 --tempo 140

# Mixed meters per section
python drumgen.py --style faraquet -a "4:verse@7/8 1:fill 4:drive@6/8" --tempo 150

# Generative (probability grids + Euclidean cells re-realize per seed)
python drumgen.py --style zona --generative --tempo 140 --bars 8 --swing 0.4
python drumgen.py --style faraquet --generative --variations 3 --tempo 140

# Layer instruments from different cells
python drumgen.py --kick blast_traditional --cymbal shellac_floor_tom_drive --bars 4

# Fills, notation, listings
python drumgen.py --style raein --bars 8 --fill-every 4
python drumgen.py --style zona --bars 8 --musicxml       # also writes a chart
python drumgen.py --list-cells                           # all cells + style pools
python drumgen.py --test-mapping ugritone                # one hit per instrument
```

Key options: `--style` / `--cell`, `-a/--arrangement`, `--form` /
`--form-seed`, `--tempo`, `--bars`,
`--time-sig`, `--humanize`, `--swing`, `--seed`, `--vary`, `--fill-every`,
`--generative`, `--variations`, `--kit`, `--musicxml`, `-o`.

A Streamlit GUI covers the same ground: `./run-drumgen` (or
`streamlit run app.py`). Its optional WAV preview needs FluidSynth
(`sudo zypper install fluidsynth fluid-soundfont-gm` on openSUSE); it plays
General MIDI sounds, so it will not match your real kit.

Bad input is a message, not a traceback: tempo, bars, time signatures
(`N/D`, D one of 2, 4, 8, 16), section names and the 0.0-1.0 options are
checked up front.

---

## Library

126 cells across 30 plugin style pools — 37 probability grids, 5 Euclidean
polymeter cells, 26 fills, the rest fixed patterns. `python drumgen.py
--list-cells` prints the current inventory; `styles/drumgen-style-dna.md`
documents the rhythmic vocabulary per genre.

Three cell kinds:

- fixed: exact hits, the same every time.
- probability grid: each hit has a firing probability, re-realized per
  seed. Trig conditions (`A:B` pass ratios, `1st`, `last`, `pre`, `!pre`) give
  cells memory, so a figure can state itself and then answer itself.
- Euclidean: per-limb `E(pulses, steps)` cycles that tile across bars
  without resetting, so co-prime limbs phase for many bars.

Generated bars are steered rather than simply rolled. A syncopation guard keeps each
bar inside the groove sweet spot, a tension envelope thickens the pattern as it
progresses, and section dynamics give builds a real rise (velocity floor and
density climbing together).

## Import your own MIDI

```bash
# Ableton projects → .mid → cells
python als_extractor.py project.als --drums-only -o extracted/
python midi_reader.py extracted/ --auto-tag --kit addictive_drums
python drumgen.py --cell my_imported_cell --bars 4 --tempo 120

# Maintenance
python midi_reader.py --list | --stats | --validate | --retag | --dedup
# CAUTION: copy user_cells/ before --retag. It erases tags that you added by hand.
```

Imported cells land in `user_cells/` as JSON and auto-join style pools by tag.

## Kits

`kit_mappings/*.json` map instrument names to MIDI notes: `ugritone.json`
(default, 25 instruments), `addictive_drums.json` (note 48 = snare),
`general_midi.json`. Kits support an `aliases` field. MIDI channel 10 (0-based 9 in the code), PPQ 480.

## Development

```bash
python -m pytest test_drumgen.py -q     # 555 tests, incl. the data-drift checks
python validate_midi.py                  # pipeline sanity across configs (--full: exhaustive)
python export_cells.py                   # after ANY cell_library.py edit
python export_cells.py --check           # is plugin/cells/builtin.json current?
python export_golden.py --check          # is the cross-engine golden vector current?
cd plugin && cargo test                  # 196 tests
cd plugin && ./build-linux.sh            # build + install
```

No DAW to hand? These check work by eye and ear on any Linux box (each
script's header lists what to apt-install):

```bash
python scripts/gui-smoke.py --url http://localhost:8765   # the Streamlit GUI, headless
python scripts/ab_render.py --out /tmp/ab        # before/after MP3s of an engine change
python scripts/audition_cells.py --out /tmp/c    # candidate cells, loop and in a song
python scripts/audition_forms.py --out /tmp/f    # one generated form per shape
scripts/editor-shots.sh /tmp/shots               # the plugin editor, screenshotted
```

CI (`.github/workflows/build-plugin.yml`) runs the Python suite and `cargo test`
on pushes to `main` and `plugin-hardening` and on every pull request, builds Linux, Windows and macOS bundles, and
cuts a release from a `v*` tag, which must equal the version in
`plugin/Cargo.toml`.

The engine is hand-duplicated: Python (`assembler.py`, `cell_library.py`,
`humanizer.py`, `midi_engine.py`) and Rust (`plugin/src/engine/*.rs`). Changes
to engine logic must land in both. Cells are data, edit `cell_library.py`,
run `export_cells.py`. See [CLAUDE.md](CLAUDE.md) for conventions and
[PROJECT.md](PROJECT.md) for the reasoning behind all of it.

## License

drumgen is free software, released under the
[GNU General Public License v3.0 or later](LICENSE). Self-hosted: no cloud, no
accounts, no telemetry. Everything runs on your own machine.

Why GPL rather than something more permissive: the plugin exports VST3 through
nih-plug's VST3 bindings, which are GPLv3, so any VST3 build has to comply with
the GPLv3 anyway. One licence for the whole repository keeps the source and the
binaries saying the same thing. The bundled Press Start 2P font keeps its own
licence (SIL OFL 1.1, in `plugin/assets/OFL.txt`).
