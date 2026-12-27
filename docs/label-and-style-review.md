# Review of labels and styles

Status: built on 2026-12-27, all five steps. The text below is the plan as it was. These parts changed later on the same day:

- A loan can name one cell per meter. The cell whose bar is as long as the bar of the section plays, or else the first one.
- `lord_snow` and `kidcrash` have their own quiet cells in 4/4 and 3/4, in place of `feedback_wash_outro_4_4` and `euro_bell_intro_4_4`.
- `lord_snow` has its own loud chorus, `lord_snow_crash_drive_4_4`. Before, a verse and a chorus could be the same groove.
- brainsnares has a step that finds quiet passages, `quiet_parts.py`.
- Other commits came after the quiet loans. To remove one loan, delete its line in `SECTION_LOANS`.

`SECTION_LOANS` in `cell_library.py` is the current table.

drumgen writes drum parts for heavy music, as a plugin for a music program (Bitwig) and as a command-line tool. Its author, who is also its main user, reported two faults. Many sections with the label BLAST do not blast, and the true blasts sound stiff. This review also asks where styles lack patterns, and if existing patterns can fill those gaps. They can, for each intro, build, atmospheric section and outro.

## How drumgen works

- **Cell**: a short written drum pattern with tags, for example `blast` or `sparse`. A groove cell carries a section. A fill cell leads into the next one.
- **Style**: a name with a pool of cells. The plugin has 30 styles.
- **Song**: a list of sections, for example `2:intro 4:blast`, which means two bars of intro and four bars of blast. The plugin has nine written songs. The user can add more in the file `songs.txt`.
- **Loop**: one cell from the pool, repeated. Loops do not use sections.
- **Pad**: a stored loop or song. The user switches between pads while the music plays.
- **Seed**: a number that decides each random choice. The same seed gives the same notes.
- **HUMANIZE**: a control from 0 to 100% that varies timing and loudness.
- **Two engines**: the Python code in the root folder is for the command line and for new cells. The Rust code in `plugin/src/engine/` is what the plugin plays. Both follow the same rules by hand.
- **brainsnares**: a separate tool of the same author. It writes down what a drummer played on a record.

For each section, the engine keeps the cells in the meter of the section. If there are none, it keeps the whole pool and later stretches or cuts the cell to the bar. Then it scores each cell by its tags. The seed decides between cells with the same score.

| Section | Tags that fit, best first |
|---|---|
| intro | build, sparse, atmospheric, quiet |
| build | build, crescendo, atmospheric |
| atmospheric | atmospheric, sparse, quiet |
| outro | sparse, atmospheric, quiet |
| verse | driving, groovy, melodic |
| chorus | driving, intense |
| drive | driving, intense, tremolo |
| blast | blast, intense, extreme |
| breakdown | breakdown, halftime, heavy, slow |

In this document, the quiet sections are intro, build, atmospheric and outro. Code format marks a tag, a cell or a style, for example the tag `blast`. Capital letters mark a word on the screen, for example BLAST.

## Problem

The counts below come from 8,100 songs that the plugin engine built: 30 styles, 6 meters, 9 songs and 5 seeds.

### The label shows the plan, not the music

A blast section shows BLAST in all 30 styles. In 20 styles, the cell that plays is not a blast. This count uses the notes: a blast has at least 1.5 kicks and 1.5 snares per quarter note. The basic blast in the style guide has 2 of each.

In 8 of the 20 styles, no cell has a tag that fits. In 11, the best cell has only the tag `intense`, which also fits a loud groove. In `lord_snow`, the cell has the tag `blast`, but its notes do not blast.

### Quiet sections often have no quiet cell

If no tag fits, the engine plays a normal groove of the style. In 4/4, this happens in 80 of 270 pairs of style and section.

| Section | Styles without a fitting cell, of 30 |
|---|---|
| intro | 14 |
| build | 15 |
| atmospheric | 15 |
| outro | 15 |
| verse | 9 |
| blast | 8 |
| chorus | 2 |
| drive | 2 |
| breakdown | 0 |

The four quiet rows add up to 59. In other meters, the same number is 59 to 64.

A tag is not a promise. `kidcrash` and `zona` open a song with a cell that fits by tag, but it is a verse groove with 3 loud hits per quarter note. `lord_snow` opens with kick and crash on each eighth note.

A verse without a fitting tag plays a normal groove, and that is correct for a verse. The exception is `zona`: the seed picks one of five cells, and one of the five is a blast.

### The meter outranks the section

The engine keeps the cells in the meter first, even if none of them fits. In 7/8, `black_metal` has one cell, and it is a quiet one. So a blast section in 7/8 plays almost nothing.

### Blasts differ from the style guide

These numbers are for the style `screamo` in a song, at 168 BPM and 40% HUMANIZE.

| | drumgen today | Style guide, section 1A |
|---|---|---|
| Snare velocity | 116 to 127, 27% at exactly 127 | 110 to 120, never below 105 |
| Kick velocity | 117 to 127, 22% at exactly 127 | 110 to 127 |
| Snare timing | less than 1 ms after the kick on average | 3 to 8 ms late |

The style guide is `styles/drumgen-style-dna.md`. The engine does not apply its rules for blasts. A blast section adds 7 to each velocity, and 127 is the limit, so many hits have the same loudness. More HUMANIZE makes this worse: 42% of the snares are at the limit at 100%.

### Which gaps matter most

The plugin writes a log of each session. In the current log, five styles make up 75% of 145 style changes.

| Style | Changes | Gaps |
|---|---|---|
| `black_metal` | 28 | blast in 7/8 |
| `daitro` | 27 | none |
| `zona` | 22 | verse, intro |
| `q_and_not_u` | 19 | intro, build, atmospheric, outro |
| `raein` | 13 | intro, build, atmospheric, outro, blast |

## Goals

- BLAST appears only if the cell that plays is a blast.
- Each quiet section plays a cell with a tag that fits, in each meter. One case stays: a `zona` build in 7/8 keeps its own 7/8 groove, because that is better than a 4/4 build cut to 7/8.
- An intro, atmospheric section or outro has at most 2.5 loud hits per quarter note, over all instruments of the cell. An accent counts as 1, a normal hit as 0.8, a soft hit as 0.5 and a ghost note as 0.25.
- A `zona` verse does not blast.
- At 40% HUMANIZE, no kick or snare of a blast is at 127. On average, the snare is 2 to 5 ms later than the kick, and 7 to 8 ms at 100%. Both are measured from their own places on the grid.

## Non-goals

- No new controls, and no change to the parameters that Bitwig sees. Saved projects still load with the same settings.
- No new cells. Four finished sketches already wait in the library, and nobody has listened to them yet. More new cells also wait for a listener. If a style gets its own quiet cell later, the author changes one line in the loan table.
- No blast for bands that do not blast.
- No other cell for a chorus or drive that blasts. In `zona` and `city_of_caterpillar`, the only loud cell is a blast, so the chorus plays it too. CHORUS names the place in the song, and it stays true.
- No other cell for a verse in `black_metal`, `blast`, `deafheaven` and `liturgy`. Blasts are the normal groove of that music. The new feel of a blast applies there too.
- No cells from brainsnares. Transcriptions of songs by other people do not go into the public repository or the plugin.

## Proposal

| Part | Where | Engine |
|---|---|---|
| 1. True labels | The build step in `plugin/src/worker.rs` | Rust. The command line prints the word of the song with the cell name next to it, and that stays. |
| 2. Loans | A table in `cell_library.py`. The export file `plugin/cells/builtin.json` carries it to the plugin. | both |
| 3. Looser blasts | The function that turns a bar into notes, and the humanizer | both |
| 4. `zona` verse | Tags in `cell_library.py`, carried by the same file | both |

### 1. True labels

If a blast section plays a cell without the tag `blast`, the screen shows PEAK in place of BLAST. The label reads the tag, and a test counts the notes. After the loans, 12 styles show BLAST: `blast`, `black_metal`, `city_of_caterpillar`, `daitro`, `deafheaven`, `emoviolence`, `euro_screamo`, `liturgy`, `lord_snow`, `raein`, `screamo` and `zona`. The other 18 show PEAK.

Only the word and its color change. `lord_snow_blast_lift` loses the tag `blast`, because it has one kick per quarter note. A comparison of 240 loops shows that no loop reads this tag. Songs, `songs.txt` and the log keep the word `blast`.

### 2. Loans

A loan names the cell that a style plays in one section, in each meter, in place of its pool. An empty field means that the style keeps its own pool. All cells exist today.

| Style | intro, outro | build | atmospheric | blast |
|---|---|---|---|---|
| `raein` | `euro_bell_intro_4_4` | `daitro_quiet_build` | as intro | `daitro_blast_release` |
| `faraquet`, `kidcrash` | `euro_bell_intro_4_4` | `daitro_quiet_build` | as intro | |
| `posthardcore`, `fugazi`, `q_and_not_u`, `drive_like_jehu`, `atdi` | `dc_pulse_intro_4_4` | `daitro_quiet_build` | as intro | |
| `post_punk`, `preoccupations`, `shame`, `wipers` | `motorik_pulse_intro_4_4` | `motorik_build` | as intro | |
| `blast`, `liturgy` | `feedback_wash_outro_4_4` | `deafheaven_build_to_blast` | `blackmetal_atmospheric` | |
| `dbeat` | `feedback_wash_outro_4_4` | `daitro_quiet_build` | `blackmetal_atmospheric` | |
| `lord_snow` | `feedback_wash_outro_4_4` | | as intro | `emoviolence_blast_crash` |
| `zona` | `zona_atmos_4_4` | | as intro | `zona_bomb_blast_4_4` |
| `black_metal` | | | | `liturgy_burst_beat` |
| `noise_rock` | | `unwound_dynamics` | | |

The last three styles own their cells already. They play them in 4/4, but not in each other meter, because the engine keeps the cells in the meter first. The loan names the same cell for all meters.

Four cells have `intro` or `outro` in the name and come from no pool. They are the four sketches. The author wrote one sketch for each family of styles. Their use in atmospheric sections, and in `kidcrash` and the `lord_snow` intro, is new.

`raein` and `lord_snow` get a real blast because both bands play blasts. The command line has three more style names, `math`, `blood_brothers` and `dry_cleaning`. Each is a second name for a style above, and it uses the loans of that style.

### 3. Looser blasts

This change follows the cell, not the section. It applies to each groove cell with the tag `blast`.

- In a song, kick and snare do not get the extra loudness of the section. Cymbals keep it.
- In songs and loops, the snare comes 8 ms times HUMANIZE late, in place of 2 ms today. The random timing of each instrument gets 1.5 times as wide. At 40%, the snare is 3.2 ms late, and the random part grows from about 2.4 to 3.6 ms.

In the burst beat of Liturgy, the snare follows the kick by about 7 ms. That gap is part of the cell, and the late snare adds to it: 10 ms at 40% HUMANIZE and 14 ms at 100%. Section 1B of the style guide allows 5 to 15 ms. `black_metal` plays this cell in each blast section.

### 4. A `zona` verse that does not blast

Three groove cells get the tag `groovy`, which fits a verse. Only `zona` uses these cells, and loops do not read this tag.

## Alternatives

| Alternative | Reason against it |
|---|---|
| Write quiet cells for each style now | `PROJECT.md` names this as the full answer, but each new cell needs a listener. The loan table closes the gaps first, one line per style. |
| Add the borrowed cells to the pools | Each loop of those styles changes, because the seed then picks from a longer list. |
| Change the rule that keeps the meter first | It adds three conditions to both engines. After the loans, it repairs only three more styles, and three lines in the table do the same. |
| Keep the timing of the burst beat | The fear was that kick and snare change places. A count over 40 seeds shows no more such pairs than today: 2% at 40% HUMANIZE, and 11% at 100% (14% today). |
| Give `zona` a loan for its verse | A loan removes the choice between cells. The tag keeps three grooves for the seed. |
| Give all styles a blast | `PROJECT.md` says that a good share of the styles do not blast by design, for example `unwound`. |
| Remove BLAST from the screen | Twelve styles do blast. There, the word is true and useful. |
| Count the notes to decide the label | The result can change with the seed. The tag is one lookup. |
| Lower the whole blast | Cymbals then lose the lift that marks the peak of the song. |
| Transcribe more albums first | brainsnares finds grooves: 83 of the first 86 cells it wrote. Quiet cells are missing, not grooves. |

## Compatibility, risks and limits

- **Songs change.** A song with a loan, a blast or a `zona` verse plays different notes for the same seed. Its other sections change too, because all sections share one row of random numbers. A pad that holds such a song changes when the project loads, because a pad stores the settings and not the notes. `PROJECT.md` promises the same notes "forever", so this breaks a rule on purpose. To keep a take, save it as MIDI before the update. After the update, no setting brings it back.
- **Few loops change.** Only loops with a blast cell change. In a comparison of 2,400 loops, 292 changed, all in styles with a blast cell. In 285 of them, only timing and loudness changed. Seven gained or lost one snare stroke, because the engine places ghost notes by their distance to an accent.
- **The sketches wait for a listener.** The change stays on a branch until the author hears it in normal use. The quiet loans are the last commit, so the author can drop them and keep the labels and the blasts. To replace one sketch, write another quiet cell in the table.
- **Songs start more alike.** Five styles share one intro, four share another, and four share a third. This is accepted: a shared intro is better than a loud one.
- **A build can restart.** `motorik_build` has 4 bars, so it climbs two times in a build of 8 bars. The section gets louder through all 8 bars, so the second climb is louder. This is accepted for the four post-punk styles.
- **A build can stop early.** `daitro_quiet_build` and `deafheaven_build_to_blast` have 8 bars. In a build of 4 bars, only the quiet first half plays. This is accepted: that half also climbs, and `daitro` and `black_metal` play the same today.
- **A loan hides other cells.** If a pool gets a new quiet cell, or an imported one, songs still play the loan until the author removes the line from the table. `scripts/audition_cells.py` ignores the loans, so it still shows a new cell in a song.
- **Loans are in 4/4.** In another meter, the engine stretches or cuts them, as it does today for each style without a cell in the meter. A style with its own cells in that meter loses them in the borrowed sections.
- **A blast stroke is softer than a chorus stroke.** The center is 116, and 121 in a chorus. The blast has more than two times the strokes, and its cymbals keep the lift.
- **At 100% HUMANIZE, some hits stay at the limit.** The share of snares at 127 falls from 42% to about 22%.
- **The timing factor 1.5 is a first value.** Section 7A of the style guide asks for 8 ms of random timing in the loosest blasts, and 100% HUMANIZE gives 9 ms. No recording confirms the factor.
- **The two engines can drift apart.** The feel of a blast exists two times, and the same test runs in both languages. The loan table exists one time, as data.
- **PEAK is a new word.** The hover text of the timeline shows the name of the cell, as today.

Security and scale do not apply: the change adds no input, no network and no new work while the music plays.

## Later, in separate plans

- **brainsnares.** It transcribed the full drum parts of 24 songs, including four from the Lord Snow album *Riften*. Quiet passages and endings are in those parts, but its search for repeated patterns drops them. The first test is small: write one intro by hand from an existing part. If the author likes it, brainsnares gets a step that finds such passages.

## Detailed Implementation Plan

Each step is one commit on the branch `plugin-hardening`. The quiet loans come last, with their own documentation, so the author can drop that one commit. Before each commit, these commands pass from the root folder:

- `python -m pytest test_drumgen.py -q` and `(cd plugin && cargo test)`
- `python export_cells.py`, if the library changed. Then `python export_cells.py --check`.
- `python export_golden.py --check`. The file `plugin/fixtures/golden_vector.json` compares both engines on two loops without a blast and on the text of the generated songs. No step changes it.

The Python tests use the choices of the plugin: built-in cells only and `prefer_generative=True`. Without `-g`, the command line can still pick a blast for a verse in `emoviolence` and `city_of_caterpillar`. "Six meters" means 4/4, 3/4, 5/4, 6/4, 7/8 and 6/8. The Python tests of a section use 20 seeds.

| File | Steps |
|---|---|
| `cell_library.py`, `plugin/cells/builtin.json` | 1, 3, 5 |
| `assembler.py`, `plugin/src/engine/assembler.rs` | 1, 2 |
| `export_cells.py`, `plugin/src/engine/cell_library.rs`, `plugin/src/generation.rs`, `plugin/src/editor.rs`, `plugin/src/pattern.rs` | 1 |
| `plugin/src/worker.rs` | 1, 5 |
| `humanizer.py`, `plugin/src/engine/humanizer.rs`, `scripts/ab_render.py` | 2 |
| `scripts/audition_cells.py` | 5 |
| `test_drumgen.py` | 1, 2, 3, 5 |
| `CLAUDE.md`, `PROJECT.md`, `README.md` | 4, 5 |

### Step 1: True labels and the four blast loans

1. In `cell_library.py`, add `SECTION_LOANS`: a style maps section types to one cell name each. Fill in the blast column of the table above: `raein`, `lord_snow`, `zona` and `black_metal`.
2. Add `get_section_loan(style, section_type)`, which returns the cell or `None`. It accepts capital letters, as `get_pool` does.
3. Remove the tag `blast` from `lord_snow_blast_lift`.
4. In `assemble_arrangement` in `assembler.py`, use the loan if there is one. If not, call `get_cell_for_section` as before. Change the warning about a cell in another meter: it said "no matching cell", which is not true for a loan.
5. In `export_cells.py`, write the table as `section_loans`, for the exported styles only.
6. In `plugin/src/engine/cell_library.rs`, read `section_loans` with `#[serde(default)]` and add `section_loan`. In `assemble_arrangement` in `plugin/src/engine/assembler.rs`, use the loan first.
7. In `plugin/src/generation.rs`, add `is_blast(&self, cell_name: &str) -> bool`, which reads the tag.
8. In `build_pattern` in `plugin/src/worker.rs`, name a `blast` section `peak` if its cell is not a blast. This changes the list of sections for the screen, not the text of the song.
9. In `block_colours` in `plugin/src/editor.rs`, give `peak` the color of a chorus. Add it to the contrast test, but not to `params::SECTIONS`, because `songs.txt` then accepts the word.
10. Test in Rust, for each style, six meters and 5 seeds: exactly the twelve styles above show BLAST.
11. Test in Python, for each style and six meters: each cell with the tag `blast` that plays in a blast section has at least 1.5 kicks and 1.5 snares per quarter note. A cell with chance counts with its probabilities. Each loan names a cell that exists and has a tag that fits.

### Step 2: Looser blasts

The change draws no new random numbers.

1. In `_process_bar` in `assembler.py` and `process_bar` in `plugin/src/engine/assembler.rs`, find out if the cell is a groove with the tag `blast`. This applies in each section type. A cell of the layer mode has no tags, so it keeps its feel.
2. If it is a blast, ignore a positive velocity offset of the section on `kick` and `snare`. Loops have no such offset.
3. In `humanize_timing` in both humanizers, add the argument `blast`. If it is true, the `snare` is 8 ms times HUMANIZE late, in place of 2 ms, and the random part of each instrument is 1.5 times as wide. The crash and kick that the engine adds at the start of a section pass `false`.
4. Test in both languages, for a blast section at 168 BPM and 40% HUMANIZE over 10 seeds, in 4/4. Measure each hit from its own place on the grid, and compare the mean of the snares with the mean of the kicks. In `screamo`, the snare is 2 to 5 ms later. In `liturgy`, it is 8 to 15 ms later. No kick or snare is at 127.
5. Test in Python: only a groove with the tag `blast` gets the new timing.
6. In `scripts/ab_render.py`, change the control case. It uses a blast loop as the take that never changes.

### Step 3: A `zona` verse that does not blast

1. Add the tag `groovy` to `prob_jazz_comp_4_4`, `zona_broken_4_4` and `euclid_zona_broken_4_4`.
2. Test in Python, for each style and six meters: no verse plays a cell with the tag `blast`, except in `black_metal`, `blast`, `deafheaven` and `liturgy`.
3. Lower the limit of cells that no section can pick from 19 to 17.

### Step 4: Documentation

1. In `CLAUDE.md`, describe the loans, PEAK and the feel of a blast. Correct "blast lands +7 and thick" and the test counts.
2. In `PROJECT.md`, add the exception to "forever", the new questions for the next listen, and the result for blasts in the vocabulary matrix.
3. In `README.md`, explain BLAST and PEAK.

### Step 5: Quiet loans

1. Add the intro, outro, build and atmospheric columns to `SECTION_LOANS`. Give `math` the entry of `faraquet`, `blood_brothers` the entry of `atdi`, and `dry_cleaning` the entry of `preoccupations`.
2. Test in Python, for each style and six meters: each quiet section plays a cell with a tag that fits, except a `zona` build in 7/8.
3. Test in Python: an intro, atmospheric section or outro has at most 2.5 loud hits per quarter note, with the weights from the goals.
4. Test in Rust: the song Verse/Chor in `fugazi` opens with `dc_pulse_intro_4_4`.
5. In `scripts/audition_cells.py`, ignore the loans of the style while a new cell plays in a song.
6. In `PROJECT.md`, update the parts about the sketches and the vocabulary matrix.

### Evidence, without a commit

A temporary test in two copies of the plugin, from commit `07e6ee2` and from the end of step 5, writes the results. All takes use 168 BPM and 40% HUMANIZE.

1. Loops: 30 styles, 4 meters (Auto, 3/4, 5/4, 7/8) and 20 seeds, with 4 bars and a fill in bar 4. Compare the notes, the velocity and the timing.
2. Songs: 30 styles, 6 meters, 9 songs and 5 seeds. Compare the labels and the cells.
3. Eight takes as MIDI files in `~/drumgen_output/before-after/`, so that the author can compare them on the drum sounds in Bitwig.
