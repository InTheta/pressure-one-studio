# Suhina WebAssembly reactor

This standalone GPL-3.0-or-later workspace builds the native model, project reader, engine,
device registry and a narrow byte-buffer API. It does not include a web service, account
client or plug-in host. It requires a single thread and a WASI Preview 1 host. No filesystem
preopens, environment or network access are needed. Provide entropy for random_get, a
monotonic clock for clock_time_get and return EBADF for unavailable descriptors.

For distribution, use a clean checkout with the pinned Rust toolchain, Python 3
and the wasm32-wasip1 target. From the repository root run
`python3 wasm-bridge/build-release.py ../suhina_web.wasm`. The release-module job
uses this same recipe. Keep the accompanying .json receipt with the SIMD module.
Use a dedicated CARGO_TARGET_DIR for each checkout. Compare hashes on the same
host toolchain. The local path check runs before the module is copied out.

From this directory, with the repository toolchain and wasm32-wasip1 installed, run
`cargo build --locked --release --lib --target wasm32-wasip1`. For a separate SIMD artifact,
set RUSTFLAGS to `-Ctarget-feature=+simd128`. Keep a scalar variant for hosts without SIMD.
The probe feature is for tests only. Run `cargo run --locked --features probe --example probe`
from an empty scratch directory using --manifest-path to point here. It writes numbered
binary reference files in the working directory. Compare each to probe_device(index) and
probe_length() in a build with the same feature. Both outputs are little-endian f32 on
the tested platforms. The LFO emits scope points and MIDI effects emit encoded events.

Call _initialize if exported. Call input(n), reject a zero pointer, then write exactly n
bytes to linear memory at the returned address. open_project(decodedByteBudget) consumes
a project JSON document. load_sample(index, kind) consumes one sample at a time. Kind 1 is
WAV, 2 MP3 and 3 FLAC. A FLAC proxy may replace a WAV at the same logical index. Validate
all archive hashes and media references before calling. view_project() writes JSON at
output() for output_length() bytes. Check missing devices and files before playback.

start_engine(rate) returns 1 on success. Use play, halt, seek_to(beat), repeat(start,end),
mix(track,field,value), levels, levels_length and playhead. Prewarm the largest required
render block and meters before live use. render(n) returns interleaved stereo f32 for at
most 4096 frames. Reacquire views after calls that may grow memory. Pointers are borrowed
until the next call. Never decode, rebuild the graph or perform I/O in a render callback.
Use a worker to isolate such operations. For a CLI-style offline render, call start_export
instead. It starts playing, enables implicit tones and returns the latency to discard in
frames, or -1 for failure. Process 512-frame blocks including the extra latency at the end.
This proof does not implement plug-in freezing or additional export tail trimming.

Send the desktop command object with id and params through input, call
execute_command(), and read the JSON reply from output. The return value is 1
on success and 0 on refusal. Check src/commands.rs for the exact allowlist.
Transport remains active. The renderer must accept the update before the
document and history advance. Keep this work on the render worker and keep
the output callback fed while preparing a device. unload_player releases the
renderer and retains the document. save_document() serializes it to output.

The host reuses desktop command bodies, argument parsing and project validation.
It stores up to 256 snapshots and keeps the id counter monotonic on undo and redo.
File paths, external plug-ins, recording, grouped gestures and disk history require
the native host. The portable chain editor handles top-level built-ins and stock
presets without external assets. Use resident audio for warp editing. The host
must check the mode exposed in the view before playback. Smooth and High Quality
are outside the tested cross-target sample tolerance.

For single-thread Wasm direct arrangement playback, call register_source(index, frames,
pageFrames) once per stereo 48 kHz source before building. Submit independent FLAC pages
using input then supply(index, firstFrame) between blocks. Preload previous, current and
next pages for interpolation and loop boundaries. Each file has three slots selected by
page number modulo three. The last page can be shorter. missing(index, 0) is the cumulative
missing sample count and missing(index, 1) the most recent missing page start. Missing
samples return silence. Keep decoding on the worker. Stretched and sampler assets still
need resident sources.
