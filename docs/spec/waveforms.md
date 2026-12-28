---
description: How waveforms are computed and drawn in clips, the browser's preview and the sample map's tooltips: peak levels with RMS, lanes per channel, the shape, samples close up, the dB scale, the frame budget
read_when: waveform, peaks, RMS, waveform drawing, zoom, samples, stereo lanes, dB scale, clip waveform, preview waveform, sample map tooltip, frame budget, RGB waveform, frequency colors
type: spec
status: current
last_verified: 2026-12-02
covers:
  - crates/ui/src/kit/waveform.rs
  - crates/ui/src/kit/waveform/tests.rs
  - crates/ui/src/kit/waveform/bands.rs
  - crates/ui/src/app/clip_bands.rs
  - crates/ui/tests/waveforms.rs
---

# Waveforms

One renderer draws every waveform: audio clips in the Arrangement view, the browser's preview
strip and the tooltip of a point on the sample map. It is in `crates/ui/src/kit/waveform.rs`.

## What other editors do (public documentation)

- Audacity draws the peak envelope (lowest and highest sample per pixel column) with a lighter
  RMS band inside it, and the samples themselves, joined by a line with a dot on each, once
  zoomed in far enough. Its vertical scale is linear, linear-dB or log-dB.
- Ardour reads precomputed peak files rather than the audio, because reading the audio of a long
  file for every redraw is slow.

No existing crate under a GPL-compatible licence does both the summary and the drawing:
`waveform` (waveform-rs, MIT/Apache-2.0, last released 2017) bins min/max at several resolutions
but renders images and has no RMS; `audio-visualizer` plots for debugging. Computing peaks is a
few dozen lines; drawing them is specific to egui. Both are written here.

## Peaks

A file is summarised once, when it is decoded (the project's audio, a dropped file, the
browser's selected or hovered file), off the drawing thread:

- **Levels.** Buckets of 256, 2048 and 16384 frames (`LEVELS`), each eight of the one before.
  Every bucket holds, per lane, the lowest sample, the highest sample and the RMS level. A
  10-minute stereo file at 44.1 kHz needs about 2.9 MB.
- **Lanes.** A mono file has one; a file with two or more channels has two, left and right.
  Channels after the second are not drawn. A mixed reading combines both lanes.
- **Samples.** The decoded samples stay reachable from the peaks (shared with the audio pool,
  not copied), for drawing closer than the finest level. The browser's cache of files keeps the
  peaks without the samples, except for the selected file.
- Samples that are not numbers count as silence; an empty or channel-less file gives no columns.

## Reading a column

Each pixel column shows a stretch of the file (from a clip's mapping of beats to the file,
warps and loops included, or a steady zoom). The column reads:

- the **samples** themselves when the stretch is shorter than the finest level (256 frames);
- otherwise the **coarsest level** with at least one bucket in the stretch, so a column reads at
  most eight buckets per lane at any zoom.

The RMS of several buckets is the root of their mean square, weighted by frames.

## Drawing

- **Lanes.** A stereo file in a box at least 40 points tall (`STEREO_MIN_HEIGHT`) is two lanes,
  left above right, two points apart; shorter, one mixed lane.
- **Envelope.** Per column, from the highest to the lowest sample, at least a point tall so
  silence shows as a line. It is a filled strip between the columns' tops and bottoms (a
  triangle mesh) in the color at 55 %, its top and bottom edges smoothed in the same mesh: it
  fades to clear a point above the top and below the bottom (four vertices a column). A stroked
  line along each edge cost a frame three times the triangles, and a Launcher of 28 tracks of
  audio clips drew over 300,000 indices a frame.
  The RMS band, from −RMS to +RMS and never outside the envelope, is drawn over it in the color
  itself. Columns outside the file break the strip.
- **Samples.** When a column covers less than one frame, the samples are joined by a line;
  samples six points apart or more get a dot each.
- **Gain.** A clip's gain and fades scale each column, as the engine plays them.
- **Scale.** Linear (full scale at the edges of a lane), or decibels (Settings › Appearance ›
  Waveforms › Waveform scale; `waveform_scale = linear|db` in `settings.txt`): full scale at
  the edges, 48 dB below it (`DB_RANGE`) and quieter in the middle, so quiet parts show. The
  setting applies to every waveform.
- **Colors.** A clip uses its track's color (paler while muted or disabled); the browser's
  preview uses `text.secondary` for the part played and `text.hint` for the rest; the map's
  tooltip `text.secondary`.

## Frequency colors

With **Settings › Arrangement › View › RGB waveforms** on (off by default), or the **Toggle RGB clip
waveforms** button over the track headers, waveforms are drawn in the color of what sounds in each
column: red below 250 Hz, green up to 2.5 kHz, blue above, the bands and colors of
[Main's waveform](arrangement-editing.md#mains-waveform). The colors are mixed by the squares of the
bands' levels, the middle counted 1.4 times and the treble 2.2 times as loud, as music falls toward
the treble.

- **Arrangement clips** take the colors of what their track plays there, after its instrument and
  effects (the clip's transpose, gain and warping included) and before its fader, mute and solo. An
  audio clip keeps the shape of its file, so an edit is as exact as before. **A MIDI clip** shows the
  sound its instrument makes under its notes; one whose track plays nothing shows its notes alone.
  The render is Main's waveform's, which gives each track as well: once the project has been left alone
  for 0.4 seconds, on a worker, and from the start of the song on the first time, so clips take their
  colors as it goes. A clip moved or trimmed since keeps the sound it had there until the next.
- **Until then**, and for a clip its track plays silently or a take lane's, an audio clip takes the
  colors of its file: each is split once by two Linkwitz-Riley crossovers into the mean square of each
  band, over the same stretches as its peaks (`LEVELS`), on a worker, and kept with them. A 10-minute
  file at 44.1 kHz needs about 1.4 MB.
- **On the clip**, Settings › Arrangement › View › **RGB waveform background**
  (`rgb_waveform_background` in `settings.txt`) says what they are drawn on:
  - **Auto** (`auto`, the default): the clip's color on a clip less than 52 points tall, as on Tiny,
    Compact and Small tracks, and the dark backing on a taller one.
  - **Clip color** (`clip`): the clip's color, or the selection's, runs on under the waveform as it
    does under the name, one surface with no divider. Each band's color moves toward the ink that
    reads on it until its contrast is 3:1, deep red, green and blue on a bright clip and light ones
    on a dark clip; a mix of them reads as well. The peaks are solid and the RMS band a step nearer
    the ink.
  - **Dark backing** (`dark`): a dark plate tinted by the clip's color, where they show at their full
    strength. The name bar, the leading edge and a rim keep the clip's color, or the selection's.

  Notes over them are edged in what is under them, and notes, fades and the gain envelope take an ink
  that reads on it. A muted clip's colors step back, and those under ARA notes dim.
- **A take being recorded** is colored as it comes in, by the recording thread.
- **The audio editor, the browser's preview and the sample map's tooltip** take the colors of the
  file, moved toward the ink that reads on their background until they stand out; in the browser the
  part not played yet is fainter.

Nothing of this runs on the audio thread, or at all while it is off.

## Where

- **Clips** (Arrangement view): inside the clip under its name, in view only.
- **Browser preview strip**: the whole file across the strip; a click previews from there
  ([browser spec](browser.md)).
- **Sample map**: the tooltip of a point the pointer rests on for 0.15 s shows the file's
  waveform, 220 × 36 points, once the browser's reader has decoded it
  ([sample map spec](sample-map.md)).

## Budget

Drawing a 10-minute stereo file 2000 points wide, at every zoom from the whole file to single
samples, in one or two lanes, in decibels, painted and tessellated, stays within a frame at 60
frames a second (16.7 ms); about 6 ms at worst in the dev profile on the machine it was measured
on, at 255 frames a column, where columns read the samples. Summarising the file takes about
0.3 s, once, off the drawing thread.

## Tests

- `src/kit/waveform/tests.rs`: levels and reading per lane, odd files, the dB scale, geometry at
  several zooms against text snapshots in `crates/ui/tests/golden/waveform-*.txt`
  (`SUHINA_BLESS=1` rewrites them), and the frame budget (ignored, for an idle machine:
  `cargo test -p suhina-ui --release --lib a_ten_minute_file -- --ignored --nocapture`).
- `tests/waveforms.rs` (ignored, needs a GPU): renders the waveform at several zooms to
  `target/ui-snapshots/waveforms.png` for looking at.
