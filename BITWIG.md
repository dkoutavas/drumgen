# drumgen in Bitwig Studio (Linux), the golden path

drumgen is a note generator: it makes no sound of its own (the stereo output is
a silent dummy some hosts require). It emits MIDI drum notes while the transport
runs, and whatever drum instrument sits *after* it in the chain plays them.

## 1. Wire it up (one track, two devices)

Bitwig passes note events *downstream* through a track's device chain, exactly like
audio. So everything lives on one instrument track:

```
[Track: DRUMS]  →  drumgen  →  Ugritone Drums  →  (track audio out)
```

1. Create an Instrument Track.
2. Add drumgen, prefer the CLAP build (`~/.clap`); the VST3 works too.
3. Add Ugritone Drums (the yabridged VST3) *after* drumgen in the same chain.
4. Press Play. That's it, drumgen only emits notes while the transport is
   running.

No Note Receiver, no second track, no MIDI routing menus. If you hear nothing:

- Transport must be playing (stopped = silence by design).
- Track monitor must be on (the little speaker icon) if the track isn't record-armed.
- Don't debug "drumgen makes no sound": it never does; the sound is Ugritone's.

Turn knobs / flip styles / hit NEW BEAT while playing, the pattern regenerates and
swaps in immediately.

## 2. Capture a loop as an editable MIDI clip

Bitwig has no retrospective MIDI capture, and plugin-generated notes aren't
recorded just by playing — so record them the explicit way:

1. Keep drumgen on Track A (temporarily bypass/remove Ugritone there so you're
   only routing notes).
2. Create Track B (instrument track), and in its input chooser (Inspector or
   the small input selector on the track header) pick Track A as the note
   source.
3. Arm Track B, enable its monitor, press Record.
4. Let it run for the bars you want, stop. Track B now holds a normal note clip, open the piano roll, edit, quantize, whatever.
5. Drop Ugritone on Track B (or move the clip to your drum track and bypass
   drumgen there) so the clip drives the kit.

Alternatively, and this is the laziest, most reliable path: SAVE .MID in
the drumgen GUI writes the current pattern to `~/drumgen_output/`, and you can
drag that file straight from your file manager onto the Bitwig arranger (or
browse it via the Browser's Files tab). Drop it on the drumgen/Ugritone track
itself: the clip now drives Ugritone directly, so you can bypass/remove drumgen
there and the part is locked in as a normal editable note clip.

## 2b. Record the chain as AUDIO

1. Create an Audio track.
2. Open its input chooser (where a mic input would normally be picked) and
   select Ugritone Drums, any track's output can be another track's input
   in Bitwig.
3. Arm the audio track, press Record, let the loop play. Done.

Or skip live capture entirely: once a SAVE .MID clip is on the track (see
above), right-click the clip → Bounce. Bouncing works on real clips —
it does NOT work on live generator output, which is why recording the raw
drumgen track directly bounces to silence.

## 3. Suggested workflow for loop farming

1. One track: drumgen → Ugritone. Play.
2. Pick a style (button at the top right) / hit NEW BEAT until something grabs you. HUMANIZE ~40% is the sweet
   spot; BARS 4; METER Auto follows the project's time signature (below).
3. SAVE .MID (or record to Track B) each keeper. After a pad run, stop and
   SAVE JAM: it writes one .mid plus a cue sheet of its meter changes to type
   into the ruler. The file starts with the loop that played before the first
   pad. If you changed that loop while it played, the file starts at the last
   change.
4. Drag keepers into your song, delete/bypass drumgen when arranging.

Same SEED + same settings = the exact same pattern again, forever. NEW BEAT
jumps the seed by a prime stride so every press lands on a different groove,
and PREVIOUS takes the same step back. Dragging the SEED readout scrubs it one at a time. Write down a seed if you love it.

**Three parts to jam on.** Prepare a quiet part, a heavy part and a break, and
then play over them. You do this once per project, because pads are saved with
it.

1. If `~/.config/drumgen/songs.txt` does not have these lines yet, add them at
   the end and restart Bitwig:

   ```
   Quiet | 12:atmospheric
   Heavy | 8:chorus
   Break | 4:breakdown
   ```

2. If the button at the top right shows `PAD n`, click that pad to leave it. While
   a pad plays, each step below changes that pad.
3. Press play. Click LOOP, and choose a style and a loop that you like. Click `+`
   to keep it. This is pad 1 in an empty bank.
4. Click SONG, then MINE. Press ▶ until `Quiet` shows. Click `+`.
5. Press ▶ until `Heavy` shows, then click `+`. Do the same for `Break`.
6. Click LOOP. Your loop plays again.

To jam, press play and click pad 1. Another pad starts at the next bar. To go
back to the loop, click pad 1 again. To save the drums, stop, and click SAVE JAM
before you press play again: each start begins a new jam. If you save while it
plays, the last part has the wrong length. If you changed a pad during the jam,
the file has its last sound in all its bars.

- To change parts without the mouse, put a note clip on the drumgen track: note
  36 (C1) is pad 1, 37 is pad 2, and so on. Place each note a little before the
  bar line, because a note on the line can wait one more bar.
- A pad with one part counts down to itself, for example `CHORUS ▶ CHORUS IN 5`.
  That is the loop point, and nothing changes there.
- BARS and FILL do nothing on these three pads. `songs.txt` sets the length.
- For Kidcrash, some loops already are the heavy part or the break. If a pad
  sounds like your loop, choose another loop with NEW BEAT.
- The lines name no style, because the pad holds it. Do not change the names
  later: a pad finds its song by name.
- The quiet part is 12 bars long because the quiet Lord Snow and Kidcrash grooves
  repeat every six beats. Over 8 bars of 4/4, the loop point breaks that pulse.

**METER Auto** follows Bitwig's time signature live. It plays what the plugin
has cells for: /4 or /8 with up to 15 beats (2/2 plays as 4/4). Anything else
the host reports plays the style's native meter. If the style has no cell in
the meter you asked for, its closest cell is adapted to the bar: the pulse is
kept (a quarter stays a quarter) and the figure is repeated to fill, or cut at
the barline.

**FILL and loop length.** FILL "Every N" puts a fill on every Nth bar, so the
loop is stretched to hold the whole cycle: the least common multiple of BARS
and N. BARS 4 with Every 8 loops 8 bars (the figure twice, a fill closing bar
8); BARS 15 with Every 8 is 120 bars. The Python CLI keeps BARS as the exact
file length instead.

**LOOP or SONG.** LOOP repeats a groove: you set BARS and FILL. SONG plays a
whole arrangement that places its own fills, so BARS and FILL are hidden, and
METER becomes the song's home meter. Six layouts hold the songs. Each layout
opens on its first hand-written song, ◀ ▶ step through the others, and after
the last one ▶ generates a new song with every click. Slow Burn has no
hand-written song and opens on a generated one. Your own songs live in
`~/.config/drumgen/songs.txt` (see the README) and appear under MINE; restart
the DAW after editing it.

With METER on Auto, a generated Arc or Maze may turn a verse or a drive into
another meter the style has cells for; a forced METER holds the whole song.
NEW BEAT still rolls only the notes, so a song you like survives any number of
rolls. A generated song is named by layout and number (`MAZE 7919` on a
playing pad's header), and the session log writes each one as a `songs.txt`
line, ready to paste and edit.

In Bitwig's device panel and automation the choice is still three parameters:
Song, Form and Form Seed. Form overrides Song, and both at Off is a loop.

If a knob jumps to an old value each time you press play, the track has
recorded automation. When Bitwig's automation write is on, a click in the
plugin becomes a lane, and that lane wins at every play. Show the track's
automation lanes and delete the ones for drumgen. Form Seed can no longer be
automated. It is a trial before the other pickers follow (see PROJECT.md).

## 3b. The pattern bank: switching grooves while it plays

Sixteen pads sit in the bank row under the knobs. Hovering a
pad says what it holds and what a click will do. A pad is a snapshot of the
sound: style, humanize, bars, seed, swing, meter, fill, song and form. Tempo is not
stored, a pad regenerates at whatever the transport says.

- **Keep:** click an empty pad (the next free one shows `+`). It keeps what is
  playing: the pad that is playing if one is, otherwise the knobs. So you can
  also copy a pad to another slot while jamming, or before you change it.
- **Play:** click a pad, or send the track MIDI note 36 to 51 (C1 to D#2 in
  Bitwig's note names, where middle C is C3). The switch lands on the next
  barline of what is playing: the pad blinks while it waits, and the big
  line reads `▶ PAD n NEXT BAR`. A pad that is still generating waits, the press
  is not lost.
- **Clear:** right-click a pad.
- **Change:** while a pad plays, the controls above the pads show that pad and
  change it, and you hear the change in place. HUMANIZE and SWING are heard when
  you let go of the knob. Your own settings from before the pads stay as they
  were. UNDO EDITS brings back the sound you kept. It works until you close the
  project.
- **Leaving the bank:** click the playing pad again. Playback goes back to your
  own settings. If another pad is queued, the click only drops that one. A MIDI
  hit on the playing pad does nothing, so a double hit cannot end a jam. Moving
  a drumgen parameter in Bitwig itself (device panel, automation) also leaves
  the bank. A tempo change or a time-signature flip from the host does not: the
  playing pad stays. Pads re-bake to the new tempo, and pads set to METER Auto
  also re-bake to the new meter (a pad with a forced meter keeps it).
- **Saving:** pads are stored with the project and regenerate from their
  settings. A pad that stored a song remembers it by NAME, so reordering lines in
  `songs.txt` cannot turn it into a different form.
- **Pad colours:** dark is empty, faint is kept and still generating, solid is
  ready, lime with a border is playing, blinking is queued.

drumgen consumes the notes arriving on its track as pad triggers and does not
pass them on to the drum instrument after it. To play the kit by hand, do it on
a separate track.

## 4. Ugritone via yabridge (already set up on this machine)

`~/.vst3/Ugritone Drums.vst3` is a native yabridge bridge to the Windows VST3 in
`~/.wine/drive_c/Program Files/Common Files/VST3/`. If you ever reinstall or add
Ugritone kits:

```bash
yabridgectl sync        # re-create bridges after (re)installing Windows plugins
```

(`yabridgectl` isn't on PATH on this machine — it lives wherever yabridge was
unpacked, typically `~/.local/share/yabridge/yabridgectl`. Find it with
`find ~ -name yabridgectl -type f 2>/dev/null` if the plain command errors.)

Then rescan plugins in Bitwig (Settings → Locations → rescan). Sample-heavy kits
load slowly the first time under Wine, raise the audio buffer if you get xruns
while it loads.

## 5. Troubleshooting

- Something odd mid-jam? The plugin writes one line per decision (transport,
  host meter flips, pad presses and why one was ignored, switches, bank exits,
  every generation, a failed build) to `~/drumgen_output/drumgen.log`. Read it
  with `tail -f` during a session, and attach it to a bug report.

- Reinstalled drumgen but nothing changed? Bitwig keeps the old `.so` in
  memory. Remove the drumgen device and re-add it (or restart Bitwig).
- Plugin missing from browser? Settings → Locations: make sure `~/.vst3` and
  `~/.clap` are listed, then rescan.
- Bridged plugin misbehaving? Check `~/.BitwigStudio/log/engine.log`: yabridge
  plugin output lands there.
- Rebuild + reinstall drumgen: `cd plugin && ./build-linux.sh`
