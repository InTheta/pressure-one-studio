---
description: How stem separation behaves: an audio clip split offline into stems by a model the user supplies, the chunking, resampling and channels around the model, the test backend, limits, and what lands in the project
read_when: stem separation, separate stems, vocals drums bass other, separation crate, separation model, model manifest, inference backend, tract, ort, ONNX, overlap-add, chunking, window weighting, band splitter, test backend
type: spec
status: draft
last_verified: 2026-12-28
covers:
  - crates/separation/**
  - crates/session/src/separation.rs
  - crates/session/src/commands/separation.rs
  - crates/automation/src/server/split.rs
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

No model ships with the app, its setup or its updater. The app and `suhina-cli` can download one,
HTDemucs 4, when a person accepts its terms (below). Listing, adding and running a model use local
files only.

### HTDemucs weights: scientific use only

The [Demucs project](https://github.com/facebookresearch/demucs) publishes its code under MIT. Its
author says the pretrained weights "are not covered by the MIT license, and are provided only for
scientific purposes" ([issue 327](https://github.com/facebookresearch/demucs/issues/327#issuecomment-1134828611)).
Re-uploads and conversions whose cards say MIT do not change that
([audit](../research/separation-weights-licence-audit.md)). Suhina therefore does not ship them, and
says these terms where it offers them. Whether a use is within them is for the person who accepts.

- The built-in manifest and the model list give these weights the license id
  `LicenseRef-Demucs-Weights-Scientific-Only` with that statement as its source. The dialog shows
  **Scientific use only**, says why, and links to the statement.
- The terms go with the file's SHA-256, not with what a manifest says. The four-source export and the
  known six-source one get them under any id, also when an earlier version installed them with a
  manifest that says MIT. Such an installed model stays listed and usable. No other weights may use
  this license id.

### Downloading HTDemucs 4 (optional)

It is the same on Windows, macOS and Linux, and in every package, as it is in the app and not in a setup.

1. **Stem splitting…** on the start page, **Options → Separation models…** or **Separate stems…** on a
   clip opens the dialog. While HTDemucs 4 is not installed it shows the offer, whatever else is.
2. The dialog says what it is, its size, its terms and where it comes from, above **Accept terms and
   download (166 MB)**. Nothing is fetched before that button. Closing cancels the transfer. Once verification
   and installation start, they finish in the background.
3. The file comes from one pinned revision of
   [StemSplitio/htdemucs-onnx](https://huggingface.co/StemSplitio/htdemucs-onnx) on Hugging Face, over
   HTTPS through the system's `curl`. It is installed only when its size and SHA-256 are those of the
   built-in manifest. A failed or canceled download leaves nothing, and an installed model is kept.

`suhina-cli --install-stems` says the terms and downloads nothing; `--accept-terms` after it accepts them
and downloads. The session and MCP interfaces do not expose this download.

### Using an HTDemucs file you already have

1. Open **Options → Separation models…** or right-click an audio clip and choose **Separate stems…**.
2. Use **Browse… → Install model** on the ONNX export under its original name,
   `htdemucs_fp16weights.onnx`. Its 165,612,636 bytes and SHA-256 are checked against the
   [built-in manifest](../../crates/separation/src/htdemucs-4.json). A different export needs its own
   accurate manifest.
3. Stop playback and recording, right-click one arrangement audio clip and choose **Separate stems…**.
   Check the selected model and whether the original clip should be muted. Run the split to create
   **Drums**, **Bass**, **Other** and **Vocals** in that order. Undo removes the edit in one step.

This preset takes the single-file ONNX conversion, not a Python checkpoint or a safetensors file.
Projects do not depend on a model: separated stems are ordinary audio files, so a project that has
them opens and plays without one.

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
- `ModelRegistry` rejects missing licences and licences outside its allowlist, except for the known
  Demucs weights under their own terms (above). Broken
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
- **Threads (implemented).** The matrix products inside one window are shared among the physical
  cores less two, from one to eight threads. The output is the same to the bit for any number.
  Windows still run one after another, so memory does not grow with the threads. The threads belong
  to the loaded model and end with it.
- The four-stem HTDemucs export unrolls a constant iSTFT window sum into 680 scatter operations.
  For its exact verified bytes, sum the exported squared window in double precision in hop order.
  Preserve the graph's final trimming, clipping and casts. All other graphs follow the ordinary path.
- Only this pinned export may keep one runnable plan in memory. Check the license, file hashes and
  shape again before reuse. No samples or execution state are cached. Poll every five seconds to
  release the plan after three idle minutes or below 1 GiB available memory. Never evict a running
  split. The dialog may start preparation on a dedicated low-priority worker with 3 GiB available.
  Closing the dialog or changing models cancels preparation. A split can reuse preparation in progress.
  No additional files are written.

Measured on 2026-12-30 with `cargo bench -p suhina-separation --bench inference` on an i9-10900K
(10 cores, 20 threads), Windows 11, about 40 % busy with other programs, one process per model size.
The graph is synthetic with random weights, so this shows how the runtime scales and says nothing
about the time a real model takes:

| 156 MiB graph, one 7.8 s window | Result |
|---|---|
| Load, first and second in one process | 2.43 s, 2.35 s |
| Peak memory of the process while loading | 637 MiB |
| One thread, median of 3 | 6.38 s, 409 MiB peak |
| Eight threads, median of 3 | 1.42 s, 420 MiB peak |
| Memory with the model loaded, and after freeing it | 362 MiB, 25 MiB |

On a 70 MiB graph the medians were 2.90 s on 1 thread, 1.20 s on 2, 0.77 s on 4, 0.62 s on 8 and
0.52 s on 16. Keeping this model loaded would hold about 340 MiB to save 2.4 s, so synthetic models are released.
Compare the original and folded graphs with a locally installed, licensed model using
`SUHINA_PROFILE_MODEL=/path/to/htdemucs-4 nice -n 10 cargo test --locked --release -p suhina-separation --lib profile_splitter -- --ignored --nocapture`.

### Progress and cancellation

Progress is windows done out of windows in total, over every pass, starting at 0. Cancel is
checked before every window; a cancelled run keeps nothing, since resuming would mean keeping the
sums (about the size of the stems). Cancellation takes effect between model preparation passes and between
windows. An individual pass or inference finishes first. The dialog says **Getting the splitter ready…** until the first window
starts, and that a canceled separation is still stopping when another is asked for meanwhile.

The editor starts a worker for the selected clip. Before the result is applied, the project (the
session and its file), the clip, its content and its decoded audio must be the ones the worker
started from; otherwise nothing is added and the written files are deleted. Other edits made
meanwhile are kept: the stems land in the project as it is now.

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

### Attached agents (implemented)

An agent attached to the window runs `separation.separate` and `separation.splitBands` with
`command_run` or as steps of `command_batch`, and the window stays usable meanwhile:

1. On a frame: the parameters, the write permission for the `Separated` folder and the stopped
   transport are checked and the clip is taken. The split keeps this project when the person changes
   tabs.
2. On a worker: the model is loaded and run. Nothing is written yet.
3. On a frame: the permission and the clip are checked again. While the project plays or records,
   the call waits for it to stop.
4. On a worker: the WAV files are written.
5. On a frame, with the same checks and wait: the tracks are added as one undo step.

The answer comes when the split has ended, which with a model takes minutes. When the client cancels
the call, or the person disconnects it or closes the project, nothing is added and the worker stops
at its next window. A client whose tool calls time out sooner cannot finish a model split; the clip's
**Separate stems…** has no such limit. One split runs at a time for all agents, and another is
refused until the worker has stopped. In a batch whose steps name no project, the steps after a
split do not run when the active project has changed.

A server with its own projects (`suhina-cli mcp`) has no window to block and runs the split in the
call, as before.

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
- **(implemented)** Attached agents, with the band splitter: the window runs other jobs during a split;
  a deleted clip, a withdrawn folder permission, a closed project and a dropped call add nothing and
  leave no files; one split at a time; a batch stops when the active project changed.
- **(implemented)** One, two, three and eight threads give the same bits. An attached agent splits with
  the hand-written model in `crates/separation/tests/fixtures`, in a process with its own settings
  folder. A client's `notifications/cancelled` adds nothing. The dialog runs a split to its end, and a
  canceled one adds nothing even when its stems were finished.
- **(by hand)** `an_attached_agent_splits_with_the_model_named_in_the_environment` in
  `crates/automation` runs a local model named by `SUHINA_SPLIT_MANIFEST` and prints the longest
  frame. No run of a trained model is recorded.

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
