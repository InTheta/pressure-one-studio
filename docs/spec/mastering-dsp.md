---
description: Clean-room specification for shared mastering DSP blocks in suhina-dsp: 3-band M/S stereo imager and 4x oversampled lookahead true-peak maximizer
read_when: mastering dsp, stereo imager, multiband imager, bass mono, stereo correlation, true-peak maximizer, inter-sample peak, lookahead limiter
type: spec
status: accepted
last_verified: 2026-12-27
covers:
  - crates/dsp/src/imager.rs
  - crates/dsp/src/maximizer.rs
  - devices/imager/**
  - devices/maximizer/**
  - crates/device-registry/tests/mastering.rs
---

# Mastering DSP blocks

Two shared, real-time-safe stereo mastering blocks in `crates/dsp`, independent of the engine,
model and device layer:

- **3-Band M/S Stereo Imager** (`suhina_dsp::imager::MultibandImager`): phase-coherent
  Linkwitz-Riley 3-band split with per-band Mid/Side width control, optional low-frequency mono
  folding (Bass Mono), and a real-time stereo correlation estimator.
- **Lookahead True-Peak Maximizer** (`suhina_dsp::maximizer::TruePeakMaximizer`): 4x oversampled
  inter-sample peak detector, bounded lookahead ring buffer, ceiling-bounded limiting with release
  and soft-clip character, exact integer frame latency for engine delay compensation, and a
  gain-reduction readout.

Both blocks pre-allocate all buffers in `new`, perform zero heap allocations, locks or I/O in
`process_frame` and `reset`, and sanitize non-finite inputs and parameters without panicking.

## Native inserts

Choose **Stereo Imager** (`imager`) or **True Peak Maximizer** (`maximizer`) in the
audio effects browser. Both work on tracks and Main. The generated parameter panels,
`device.setParam` and `automation.addPoint` use the same parameter bank. For example,
`device.add` with `{"track":"main","id":"maximizer"}` appends the maximizer to Main.
For a final ceiling, place it after any effects that change level or stereo width.

- The imager exposes `lowCrossover`, `highCrossover` and `bassMonoFrequency` in Hz,
  `lowWidth`, `midWidth` and `highWidth` as ratios (1 means 100%), and the `bassMono`
  toggle. Unity width preserves magnitude but the crossover changes phase.
- The maximizer exposes `threshold` in dB, `ceiling` in dBTP, `release` in **seconds**
  (0.001 to 2, default 0.05) and `character` as a ratio. The device converts release to
  milliseconds for the block. The engine compensates 73 frames at 44.1 kHz or 78 at
  48 kHz. The imager adds no frames.
- The correlation and gain reduction readings are available on the native processors.
  The generated controls do not display live meters.

Project files store the device IDs, settings and automation lanes. Playback and export
use the same registry factories. Preparing at a new sample rate preserves knob values
and clears the filter and delay state.

## Building a native master

Open the audio effects browser and add only the stages the mix needs. The following
chain uses built-in Rust devices. It works without a commercial plug-in or an agent.

| Where | What to try | What to check |
| --- | --- | --- |
| Vocal track | Tune [De-Esser](../../devices/master-tools/README.md) to the consonants and increase Range gradually. | S sounds soften while vowels retain their brightness. |
| Drum bus | Use Transient Shaper to adjust attack separately from body. | Compare the snare attack and the space between hits. Compensate for extra peak level. |
| Main, first | Use a [dynamic EQ band](eq.md) for occasional resonance or [Multiband](multiband.md) for broader changes in level. | Listen to the same loud and quiet passages with the effect bypassed. |
| Main, next | Start Stereo Imager at unity. Narrow Low Width or enable Bass Mono for a moving low end. | Fold the output to mono and check the bass and lead remain audible. |
| Main, last | Set the True Peak Maximizer ceiling, then lower Threshold for more drive. Increase Character for more soft clipping. | Compare transients at matched loudness and measure the exported file again after encoding. |

The original Limiter controls sample peaks. True Peak Maximizer also estimates peaks
between samples. A listening comparison made with Limiter cannot qualify Maximizer.
The three-band imager and maximizer are independent inserts. Adding either to a
project does not replace an existing chain.

### Reproducing the checks

Run these commands at the repository root with the locked dependencies.

```sh
cargo test --locked -p suhina-dsp imager::
cargo test --locked -p suhina-dsp maximizer::
cargo test --locked -p suhina-device-master-tools -p suhina-device-vintage-filter
cargo test --locked -p suhina-device-registry --test mastering
cargo test --locked -p suhina-session --test main export::mastering_
```

- The [processor tests](../../crates/dsp/src/maximizer_tests.rs) measure a synthetic
  inter-sample peak with a separate meter, check quiet signals and impulse timing,
  and exercise soft clipping and non-finite inputs.
- The [registry tests](../../crates/device-registry/tests/mastering.rs) drive the same
  device factories used by the editor. A quarter-rate sine has samples at −3.01 dBFS
  and reaches 0 dB between them. With a −2 dBTP ceiling, the test checks the settled
  peak and the quieter channel's inverted 1:4 amplitude ratio at 44.1, 48 and 96 kHz.
  A separate check counts allocations while changing parameters and processing audio.
- The [export test](../../crates/session/tests/export.rs) checks the 78-frame delay at
  48 kHz, aligns the quiet render against dry audio, then saves and reopens automation.
  Removing either lane must change the render. Keeping both must reproduce it exactly.
  A second test sets Transient Shaper Channels through `device.setParam`, saves
  each mode and compares the reopened WAV render to the original. A centred test
  tone should sound identical in Stereo and Mid and pass unchanged in Side.

These fixtures check specific signals and settings. They cannot establish perceived
quality against Ozone or FabFilter. For a listening comparison, keep the same premaster
and upstream effects, swap one stage at a time, align the renders, match playback
loudness and hide the labels. Record the exact processors, versions and settings.

## 3-Band M/S Stereo Imager (`imager`)

### Parameters (`ImagerParams`)

| Field | Range | Default | Meaning |
|---|---|---|---|
| `low_hz` | 20 – 2 000 Hz | 120 Hz | Low/Mid crossover frequency, clamped below `high_hz` |
| `high_hz` | 200 – 18 000 Hz | 2 500 Hz | Mid/High crossover frequency, clamped above `low_hz` and below Nyquist |
| `low_width` | 0.0 – 2.0 | 1.0 | Low-band side gain (`0.0` mono, `1.0` unity, `2.0` wide) |
| `mid_width` | 0.0 – 2.0 | 1.0 | Mid-band side gain (`0.0` mono, `1.0` unity, `2.0` wide) |
| `high_width` | 0.0 – 2.0 | 1.0 | High-band side gain (`0.0` mono, `1.0` unity, `2.0` wide) |
| `bass_mono` | off / on | off | Enables dedicated low-frequency mono folding after band summing |
| `bass_mono_hz` | 20 – 500 Hz | 120 Hz | Cutoff frequency for Bass Mono |

Non-finite parameter values fall back to their defaults. Crossover frequencies are constrained to
usable filter frequencies for the active sample rate (`low_hz < high_hz`).

### Behaviour

1. **Band splitting.** Each channel is split into Low and Mid+High by a 24 dB/octave
   Linkwitz-Riley crossover (`LinkwitzRiley`, `Slope::Db24`) at `low_hz`. Mid+High is split into
   Mid and High by a second 24 dB/octave Linkwitz-Riley crossover at `high_hz`. The Low band
   passes through a matching Linkwitz-Riley all-pass at `high_hz` so all three bands align in
   phase and sum to a flat magnitude response when all widths are `1.0`.
2. **Per-band Mid/Side width.** Each stereo band `(l, r)` is encoded as `m = 0.5 * (l + r)` and
   `s = 0.5 * (l - r)`, scaled by its smoothed width `w`, and decoded back to
   `(m + w * s, m - w * s)`. Width changes ramp linearly over 5 ms while playing; changes applied
   before the first processed frame or followed by `reset` take effect immediately.
3. **Bass Mono.** When `bass_mono` is enabled, the summed stereo signal passes through a
   24 dB/octave Linkwitz-Riley split at `bass_mono_hz`. The low band is folded to mono
   `0.5 * (low_l + low_r)` on both channels and recombined with the stereo high band.
4. **Stereo correlation estimator.** Three one-pole exponential averages (100 ms time constant)
   track `out_l * out_r`, `out_l^2` and `out_r^2` on the block's output. `correlation()` returns
   `avg_lr / sqrt(avg_ll * avg_rr)` clamped to `-1.0..=+1.0`, or `0.0` during silence: `+1.0`
   for identical mono channels, `-1.0` for phase-inverted stereo, and near `0.0` for uncorrelated
   signals.
5. **Latency.** Zero frames (minimum-phase IIR crossover).

## Lookahead True-Peak Maximizer (`maximizer`)

### Parameters

`set_params(threshold_db, ceiling_dbtp, release_ms, character)`:

| Parameter | Range | Default | Meaning |
|---|---|---|---|
| `threshold_db` | −30.0 – 0.0 dB | 0.0 dB | Limiting threshold; automatic input drive is `max(0.0, ceiling_dbtp - threshold_db)` dB |
| `ceiling_dbtp` | −6.0 – 0.0 dBTP | −1.0 dBTP | Maximum output true-peak level |
| `release_ms` | 1.0 – 2 000.0 ms | 50.0 ms | Gain-recovery time constant |
| `character` | 0.0 – 1.0 | 0.0 | Soft-clip transient character (`0.0` transparent, `1.0` soft-knee saturation into the detector) |

Non-finite parameter values fall back to their defaults.

### Behaviour

1. **Drive and soft-clip character.** Input frames are scaled by the linear drive
   `db_to_gain(max(0.0, ceiling_dbtp - threshold_db))`. When `threshold_db >= ceiling_dbtp`, drive
   is unity (`1.0`), so signals below the ceiling pass at unity gain. When `character > 0.0`, an
   odd, C1-continuous knee saturator with knee `ceiling * (1.0 - 0.35 * character)` rounds peaks
   approaching the ceiling while leaving signals below the knee untouched. Because saturation runs
   before the true-peak detector, any inter-sample peaks it introduces are also limited.
2. **4x oversampled true-peak detection.** Each channel feeds a 4x linear-phase polyphase FIR
   interpolator (12 taps per phase, Kaiser-windowed sinc, normalized to unity DC gain per phase,
   exact integer group delay of 6 base-rate frames). Phase 0 is the exact delayed input sample;
   phases 1, 2 and 3 reconstruct the +0.25, +0.50 and +0.75 inter-sample instants. The stereo
   linked true peak is the maximum absolute value across all 4 phases and both channels.
3. **Lookahead gain computer.** The audio path is delayed by `latency_frames() = 6 + lookahead`,
   where `lookahead` is 1.5 ms rounded up to whole frames (at least 1, capped at 65 536). For each
   detected true peak, the required gain `min(1.0, ceiling / true_peak)` enters a fixed-capacity
   sliding-minimum queue of length `lookahead + 1`, followed by an instant-attack / `release_ms`
   follower and a moving average of length `lookahead + 1`. Every gain averaged at the frame a
   peak leaves the delay line is at or below the gain that peak needs, so the gain ramps down
   smoothly ahead of the peak and holds output true peaks at or below `ceiling_dbtp`.
4. **Latency and readout.** `latency_frames()` returns the exact integer frame delay (`6 + lookahead`)
   for automatic engine delay compensation. `gain_reduction_db()` returns the gain reduction
   applied to the most recent output frame in decibels, zero or positive (`0.0` when idle).
5. **Determinism.** Processing is strictly deterministic; repeated runs from `new` or `reset`
   produce bit-identical output.

## Tests

- `crates/dsp/src/imager.rs`: unity width preserves stereo energy; low-band width `0.0` collapses
  sub-100 Hz stereo difference to mono while preserving 4 kHz stereo width; Bass Mono folds
  low-frequency stereo to mono; correlation reads `+1.0` for mono, `-1.0` for phase-inverted
  stereo and near `0.0` for uncorrelated signals; NaN and Inf inputs never panic or poison state.
- `crates/dsp/src/maximizer.rs`: `fs/4` phase-shifted sine (sample peak `0.707`, true peak `1.0`)
  is detected and held at or below a `-1.0 dBTP` ceiling (verified with both 4x FIR and `ebur128`
  true-peak measurement); quiet signals below threshold pass cleanly with `0.0 dB` gain reduction;
  `latency_frames() > 0` matches the measured impulse delay; soft-clip character keeps true peak
  within ceiling; NaN and Inf inputs stay finite; repeated runs are bit-identical.

## Coverage and next tests

This is a workflow comparison for the Pressure One source tree. A related processor
can cover part of a job without sharing another product's algorithms or sound. The
references are the manufacturers' public feature descriptions. Keep the measurements
for each implementation separate from the listening comparison.

### Ozone 12 Advanced

The [iZotope module table](https://izotope.com/products/ozone-advanced) lists 20 modules.
Master Assistant and Stem Focus are additional workflows. Pressure can propose and
audition a chain and can split audio with a locally installed model. Its separated
tracks are editable project audio, not a stem selector inside each processor.

| Module | Native starting point | Missing capability or next check |
| --- | --- | --- |
| Bass Control | Bass Control ducks a low band | Independent punch and harmonic drive controls |
| Clarity | Clarity detects excess low-mid energy relative to presence | Compare against listening targets on varied mixes |
| Dynamic EQ | Level-sensitive EQ bands | Check attack and release across gain changes |
| Dynamics | Three-band Multiband and Six-Band Dynamics with external key | Per-band limiting and gain meters |
| Equalizer | 24-band EQ with stereo placement | Compare measured curves across sample rates |
| Exciter | Three independent excitation amounts with 2× oversampling | Independent drive curves per band |
| Imager | Three width bands and Bass Mono | Fourth band, stereo synthesis and correlation display |
| Impact | Transient Shaper | Independent envelope controls per band |
| Low End Focus | Bass Control and Transient Shaper | Frequency-limited contrast shaping |
| Master Rebalance | Set levels while separating, then adjust each Stem EQ | Inline source gain in a stereo insert |
| Match EQ | Five-band adaptive matching from a routed reference | Capture and recall a static reference profile |
| Maximizer | Fourfold peak detection, lookahead and soft clipping | Alternative limiting modes and loudness targeting |
| Spectral Shaper | Spectral EQ and De-Esser | Dedicated spectral dynamics over a chosen range |
| Stabilizer | Spectral Balance adapts five bands to a target slope | Genre-specific curves |
| Stem EQ | Optional editable EQ and trim on each split track | Inline selection inside a stereo insert |
| Unlimiter | Bounded transient boost from surviving attacks | Lost waveform peaks cannot be recovered |
| Vintage Compressor | Linked compression with programme-dependent release | Listening tests across programme types |
| Vintage EQ | Broad boosts and overlapping attenuation | Measure interactions on complete masters |
| Vintage Limiter | Coloured levelling and oversampled peak detection | Verify encoded files with an independent meter |
| Vintage Tape | Speed, bias, saturation with memory, head bump and flutter | No crosstalk, dropout or print-through |

### FabFilter

The [FabFilter catalogue](https://www.fabfilter.com/products) also includes creative
effects and synthesizers. The closest native starting point is listed even where it
belongs outside the mastering chain.

| Product | Native starting point | Remaining work |
| --- | --- | --- |
| Pro-Q 4 | Dynamic and spectral EQ | Reference matching and multi-instance views |
| Pro-C 3 | Compressor with external key | Style-dependent envelopes and advanced key filtering |
| Pro-L 2 | Limiter and True Peak Maximizer | Alternative algorithms and integrated delivery meters |
| Pro-R 2 | Reverb | Frequency-dependent decay editing |
| Pro-MB | [Six-Band Dynamics](../../devices/six-band/README.md) and [Multiband](multiband.md#duck-bass-from-a-kick) | Selectable phase modes and detector audition |
| Pro-DS | De-Esser | Audition detector and compare split versus broadband reduction |
| Pro-G | Stereo Gate | External key and lookahead |
| Saturn 2 | Saturator and three-band Exciter | Per-band distortion models and modulation |
| Timeless 3 | Delay and Dub Roll | Modulated multi-tap feedback network |
| Volcano 3 | Vintage Filter | Multiple routable filter stages and modulation |
| Twin 3 | Subtractive synth | Compare oscillator, voice and modulation routing |
| One | Subtractive synth | Dedicated simplified single-oscillator workflow |
| Simplon | Vintage Filter | Two filters with configurable routing |
| Micro | Vintage Filter | Envelope-following filter control |

### Multiband design target

[Pro-MB](https://www.fabfilter.com/products/pro-mb-multiband-compressor-plug-in)
supports six freely positioned bands, multiple phase modes and up to 20 ms of
lookahead. Its [expert controls](https://www.fabfilter.com/help/pro-mb/using/expertbandcontrols)
separate the trigger frequency range from the processing range. Choose between two compatible workflows.

- **Multiband** uses two shared crossovers. Each band can listen to itself, the full
  key or a key band. Gain can target Stereo, Mid or Side independently of detection.
- **Six-Band Dynamics** uses five adjustable splits and six independent pairs of
  detector filters. Each band can use the shared external key or its own input.
  Set Ratio above 1 to engage processing. Negative Range cuts and positive Range
  boosts. Set Lookahead before playback. The delay is fixed at graph construction,
  so live automation cannot sweep it. Its crossovers change phase even at zero mix.

For kick-triggered ducking, insert `six-band` on Bass. Use `device.setKey` with
Kick as the source. Start band 1 with Detect Low at 35 Hz, Detect High at 100 Hz,
Threshold at −24 dB, Ratio at 4 and Range at −6 dB. Try 5 ms of lookahead
(`lookahead` = 0.005 seconds). At 48 kHz the engine compensates 240 frames.
Adjust the detector edges to follow the kick while keeping the audio split fixed.

### Working with the new inserts

Open Mastering and choose an insert in **Tone**, **Dynamics**, **Colour** or
**Width & output**. These shortcuts append to Main. Use the effects browser
for individual tracks. Each insert uses the same device and settings in playback
and offline export.

- [Match EQ, Clarity and Spectral Balance](../../devices/spectral-master/README.md).
  For Match EQ, put a reference on a separate track, send it to the sidechain
  before the fader and turn the reference fader down. Play both together. Match EQ
  compares relative energy across five broad regions. A silent connected key fades
  the correction over Response. Disconnecting it returns the signal to dry.
- [Exciter and Unlimiter](../../devices/harmonics/README.md). Start with a low Mix,
  compare at equal loudness and leave peak headroom. Unlimiter emphasises attacks
  still present in the recording. It cannot reconstruct a clipped waveform.
- [Vintage processors](../../devices/vintage-master/README.md). Try Tape before
  Compressor for smoother peaks. Compare the EQ with overlapping low boost and
  attenuation. Place Limiter after any stage that increases level. Recheck the
  final render, especially near Nyquist.
- [Stem EQ and Master Rebalance](../../devices/stem-eq/README.md). In Separate
  stems, enable **Stem EQ & Rebalance**. Set the initial trim and three tone controls
  per output. Later edits use each track's own insert without running inference again.

The controls use generated panels. There are no new live reduction meters, selectable
linear-phase crossovers or claims of commercial processor equivalence. Tests use
synthetic signals. Listening comparisons and encoded-delivery checks remain separate.

## Sources

- S. H. Linkwitz, "Active Crossover Networks for Noncoincident Drivers", *Journal of the Audio
  Engineering Society*, vol. 24, no. 1, pp. 2–8, 1976 (4th-order Linkwitz-Riley phase-coherent
  crossover topology).
- ITU-R BS.1770-4, *Algorithms to measure audio programme loudness and true-peak audio level*,
  Annex 2 (4x oversampled true-peak estimation via polyphase FIR interpolation).
- Standard sliding-minimum and moving-average lookahead peak limiting, as already used in
  `devices/limiter/src/lib.rs`.
- Standard Mid/Side stereo sum-and-difference matrix and exponentially weighted Pearson
  correlation.
