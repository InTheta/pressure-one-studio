---
description: How stem separation behaves: an audio clip split offline into stems by a model the user supplies, the chunking, resampling and channels around the model, the test backend, limits, and what lands in the project
read_when: stem separation, separate stems, vocals drums bass other, separation crate, separation model, model manifest, inference backend, tract, ort, ONNX, overlap-add, chunking, window weighting, band splitter, test backend
type: spec
status: draft
last_verified: 2026-12-28
covers:
  - crates/separation/**
  - crates/session/src/separation.rs
  - crates/session/src/separation_download.rs
  - crates/session/src/commands/separation.rs
---

# Stem separation

An audio clip is split offline into its stems (vocals, drums, bass, other, or a two-stem split),
and the result lands as new audio tracks that behave like any other audio. The user
chooses which model runs; each model states what stems it gives, where it came from and under what
licence.

- **Sources:** own design, from issue [#146](https://github.com/suhina-daw/suhina-daw/issues/146)
  and the research posted on it (public papers, the models' own repositories and licence
  statements). No other program was observed for it.
- **Status:** frequency splitting, model management and time-domain ONNX inference are implemented.
  The desktop editor runs one background job at a time from the audio clip menu.

## Offline frequency split (implemented)

With playback and recording stopped, `separation.splitBands` takes an arrangement audio
clip by `clip` (id or unique name). It runs the weight-free band splitter at the source rate
with 250 Hz and 2500 Hz crossovers, 16384-frame Hann windows and an 8192-frame hop.
This synchronous session command splits the complete source so the three clips can keep
the original offset, loop, warp settings, fades and arrangement timing. It creates Low, Mid
and High audio tracks after the source track and returns their `tracks` and `clips` ids.
It disables only the selected clip unless `muteSource` is false. One undo restores the
previous arrangement. Float WAV files in `Separated` beside the project (in temporary
storage for an unsaved project) remain available for redo. Collect temporary files with
the project to keep them permanently. No weights or network access are involved.

## Naming

This feature is *stem separation*; what it gives are *separated stems*. A *Stems file* is something
else (`.stem.mp4`, [`stems-format.md`](stems-format.md)), and nothing here is called one.

## Models and their licences (implemented)

### HTDemucs four-stem quick start

1. Open **Options → Separation models…** or right-click an audio clip and choose **Separate stems…**.
   Review the model card, then choose **Download & install (166 MB)**. The app selects HTDemucs 4
   after installation. Only the model download contacts Hugging Face. Audio stays local.
2. You can also select the optional HTDemucs download at the end of Windows Setup, pass
   `-InstallStems` to a full portable Windows update, or run `suhina-cli --install-stems`.
   These options use the system's curl and skip an already verified copy. They are off by default.
   For offline installation, keep the original [htdemucs_fp16weights.onnx filename](https://huggingface.co/StemSplitio/htdemucs-onnx/blob/d54ed9eb60e258ea82131c6ee14578628816456a/htdemucs_fp16weights.onnx)
   and use **Browse… → Install model**. Both routes check the 165,612,636 bytes and SHA-256 against
   the [built-in manifest](../../crates/separation/src/htdemucs-4.json). A different export needs its own accurate manifest.
3. Stop playback and recording, right-click one arrangement audio clip and choose **Separate stems…**.
   Check the selected model and whether the original clip should be muted. Run the split to create
   **Drums**, **Bass**, **Other** and **Vocals** in that order. Undo removes the edit in one step.

The [Demucs project](https://github.com/adefossez/demucs) publishes its own checkpoints.
This preset takes the single-file ONNX conversion, not a Python checkpoint or a safetensors file.
The [export card](https://huggingface.co/StemSplitio/htdemucs-onnx) lists MIT terms.
Model terms and training data terms are separate considerations. No weights ship in the installer.

The Rust CPU backend was exercised with synthetic input. A full window is 7.8 seconds at 44.1 kHz.
Silent windows return exact silence. For this particular graph, a sparse impulse produced very large
values in both tract and ONNX Runtime. The backend aborts when a stem peak exceeds both full scale
and four times the input peak. This check does not limit normal output or certify separation quality.

### Other models

- Other models require local files. A user adds a model from a file they have
  (`separation.addModel`); it is kept in `<settings>/models/<id>/`.
- A model is described by a **manifest** (`ModelManifest`), data and not code: id, name, architecture (which backend
  runs it), its stems (id, name, color), sample rate, channels, window, hop and weighting, each
  file with its SHA-256 and size, the rights holder's licence with its source URL and the date it
  was checked, the training data, and any credit it requires.
- `ModelRegistry` rejects missing licences and licences outside its allowlist. Broken
  installations stay visible with the reason they cannot run. A file whose SHA-256 differs from its manifest is refused by name, and nothing is
  written.
- Weights Suhina may ship one day are trained on permissively licensed or self-made audio; that is
  its own issue.

## The pipeline

The model sees one window of audio at its own sample rate and channel count, and gives each stem's
share of that window. Everything around it belongs to Suhina, whatever runtime runs the model, and
is tested without one.

```text
source clip ─resample─> model rate ─windows─> backend ─weighted overlap-add─> stems ─resample─> source rate
```

### Channels (implemented)

| Source | Model | What runs |
|---|---|---|
| mono | mono, or stereo | stereo model: the mono signal on both inputs, the two outputs averaged back to one |
| stereo | stereo | one pass |
| stereo | mono | one pass per side, so the stems stay stereo |

A source has one or two channels. Each stem comes back with the source's channels, sample rate and
length.

### Resampling (implemented)

A source at another rate than the model's is resampled to the model's rate and the stems back to
the source's. Band-limited interpolation: a Blackman-windowed sinc with 16 zero crossings on each
side, cut off at 0.94 of the lower Nyquist frequency, read from a table of 512 points per input
frame with linear interpolation, its gain at each position divided out so a constant stays
constant. The position of each output frame is computed in integers, so nothing drifts over a long
file and repeated runs agree to the bit. Above the cut-off the source cannot reach the model, so
the stems add up to the source as the model's rate can hold it.

### Chunking (implemented)

- **Windows.** The model's manifest gives a window length and a hop in frames at its rate; windows
  start at frame 0 and every hop after it, and overlap by `window − hop` frames.
- **The padded tail.** The last window starts at the first hop position from which it reaches the
  final frame; past the end of the source it is filled with silence, and that part of its output
  is dropped. A source shorter than one window is one padded window.
- **Weighting.** Each window's output is multiplied by a weighting before the windows are added
  up, and the sum of the weights at each frame is divided out, so the gain is exactly one at every
  frame whatever the weighting and the overlap. Three weightings: *flat*, *triangle* (rising from
  the window's edges to its centre, as htdemucs weights its windows) and *Hann* (sampled between
  its zeros, as MDX-Net weights its windows). Each is above zero at every frame, so the first and
  last frames, which one window alone covers, divide out exactly. With overlap, a weighting that
  falls towards the edges crosses neighbouring windows over gradually, so windows whose outputs
  differ meet without a click; with *flat* they meet with a step.
- **Memory.** One sum per stem and channel and one sum of weights per frame, shared by all of
  them: about `stems × channels × frames × 4` bytes, roughly 0.5 GB for six minutes of stereo at
  44.1 kHz and four stems. No stem is complete before the last window, so nothing is written until
  the run ends.

### Backends (implemented)

A backend runs a model on one window: it states the model's shape and turns `[channel][frame]`
samples into `[stem][channel][frame]` samples. Windows are independent; the same window always
gives the same output. A failure in a backend stops the run with its message and the window's
number; a sample that is not a finite number stops it too, since a model that gives NaN gives
nothing usable.

- **The test backend (implemented).** A band splitter with no weights: second-order Butterworth
  low-passes at given crossovers, run over each window from silence; the first stem is the lowest
  low-pass, each next one the difference of two neighbouring low-passes, the last the input minus
  the highest. Its stems add up to its input by construction, so the pipeline's own error can be
  measured, and it runs the whole pipeline in `cargo test`.
- **Time-domain ONNX (implemented).** The default `onnx` feature uses `tract-onnx` on CPU.
  `OnnxBackend` accepts input `[1, channels, window]` and output `[1, stems, channels, window]`
  or `[1, stems × channels, window]`. Installation checks metadata and files. Graph loading can
  still fail when separation starts. Spectrogram masking is unsupported.

### Progress and cancellation

Progress is windows done out of windows in total, over every pass, starting at 0. Cancel is
checked before every window; a cancelled run keeps nothing, since resuming would mean keeping the
sums (about the size of the stems). The editor starts a worker for the selected clip and checks the session identity and source before
applying the result. Cancellation takes effect between windows, not during a single inference.

### Limits (implemented)

- Sample rates of source and model from 8 kHz to 384 kHz; a model takes one or two channels and
  gives 1 to 16 stems.
- A window from 16 to 2²⁴ frames; a hop from 1 frame to the window, and no smaller than the window
  divided by 16 (no frame under more than 16 windows).
- A source of one or two channels of equal, non-zero length, every sample finite, at most 30
  minutes long, and whose stems fit 2³⁰ samples at both rates. Everything is checked before any
  work starts.

## Session commands (implemented)

- `separation.models` returns a `models` array with the built-in `band-splitter` first, then
  installed models by id. Entries give id, name, stems, license, installed and usable flags,
  and a reason when unavailable.
- `separation.addModel { path }` installs the pinned HTDemucs graph directly or a local manifest and its listed files.
  `separation.removeModel { model }` deletes the installed copy. Both return the id under
  `model`. These settings changes are outside project history and unavailable to agents
  attached to the editor.
- `separation.separate { clip, model, muteSource?, stemMix? }` uses the same stopped transport, source,
  float WAV storage, alignment and single undo step as `separation.splitBands`. The built-in
  id runs that split. An installed model creates one track per manifest stem in output order,
  named after the source and stem, with the stem color. The synchronous command returns
  `tracks` and `clips` arrays. It disables the original clip unless `muteSource` is false.

## Planned

Queued jobs and remote job IDs, progress queries and cancellation commands remain future work.

## Tests

- **(implemented)** Chunking: unity gain on a constant for every weighting and several overlaps; an
  identity model gives the source back, the padded tail included; the padded tail window holds the
  last frames at its start and silence after them; windows whose outputs differ meet without a
  click (and the same windows with *flat* weighting show the step); mono and stereo in every
  combination; a source at another rate than the model's.
- **(implemented)** The stems of the test backend add up to the source within 1e-5 at the model's
  rate, and within 1e-3 after resampling there and back for a source below 0.4 times the lower
  rate; a golden render of the test backend over a fixed input
  (`crates/separation/tests/golden/README.md`); the same run twice is byte-identical.
- **(implemented)** Hostile input: every shape out of bounds, sources that cannot be separated,
  sources over the limits, a failing backend and one that gives NaN; progress from 0 to the window
  count, and cancel at the first, a middle and the last window.
- **(implemented)** Manifest, license, hash and registry checks, ONNX tests with self-authored
  graphs, session model management, stem placement, float WAVs and undo/redo.
- **(planned)** Concurrent job requests, cancellation and closing a project mid-run.

## Not in v1

- Training, fine-tuning or shipping any weights.
- Writing a Stems file from the result.
- GPU inference; CPU first.
- Separating while playing, on input or while recording.
- RoFormer-family models: they cut windows differently and the widely used checkpoints carry no
  licence.


## Stem EQ and Master Rebalance

Both `separation.separate` and `separation.splitBands` accept optional `stemMix`.
Omit it to leave the new tracks free of inserts. When supplied, provide four numbers
per output in the order returned by `separation.models`. Each group is Level (−24 to
+12 dB), Low, Mid and High (each −12 to +12 dB). The three-band frequency split uses
Low, Mid, High order. For example, `[-3,0,0,0, 0,0,0,0, 0,0,0,1]` trims the low track
by 3 dB and adds 1 dB of high shelf on the high track. The list is checked before
inference and file creation. Each output gets an editable [Stem EQ](../../devices/stem-eq/README.md).
The output WAVs remain unchanged. Creating these inserts is part of the same undo step
as the split. For real instrument separation a compatible model is still required.
