# Vintage mastering processors

Four native stereo effects for a mix bus or Main. Each is an original design built from general, published signal-processing ideas. None models, measures or claims to match a particular hardware unit or another plug-in. Their names describe what they do.

| Effect | ID | Use it for |
| --- | --- | --- |
| Vintage Compressor | `vintage-compressor` | Slow, linked bus compression whose release adapts to the program |
| Vintage EQ | `vintage-eq` | Broad low and high tone shaping, with boost and attenuation that overlap |
| Vintage Limiter | `vintage-limiter` | Leveling into a true-peak ceiling, with optional color |
| Vintage Tape | `vintage-tape` | Saturation with memory, head bump, speed-dependent treble loss and optional flutter |

## Shared design

**Color path.** Nonlinear stages compute only the *difference* between the shaped and the unshaped sample. That difference runs at twice the sample rate through a linear-phase half-band filter (`Oversampler2x`) and a 5 Hz DC blocker, and is added to a plain copy delayed by the same 31 frames. With no color the difference is zero and the copy passes sample for sample, with no filter ripple near Nyquist.

**Latency.** Every effect reports a fixed delay for its sample rate, whatever its settings, so automation never moves a track. The dry side of Dry/Wet has the same delay.

**Real time.** Buffers are allocated when a device is made or prepared for a new rate. Processing, parameter changes and reset allocate nothing. Continuous controls ramp over 20 ms and filters follow those ramps on every frame, so a moving control does not step and output does not depend on block size. Attack, Release and the detector's high-pass change at once: they steer the gain and are not in the sound's path. Non-finite input reads as silence.

**Transformer curve** (Compressor, EQ, Limiter). `f(x) = (tanh(g x + b) - tanh b) / (g (1 - tanh² b))`, with `b = 0.25` and `g` rising with the control. Its slope at zero is 1, so quiet sound keeps its level. The offset `b` adds even harmonics to the odd ones. The control blends in `f(x) - x`.

**Level rider** (Compressor, Limiter). With `o` decibels over the threshold and knee constant `K`, the wanted reduction is `s o² / (o + K)`. It starts gently and the ratio grows with level toward the set slope `s`. A fast follower uses Attack and Release. A slow one charges from it over 250 ms and releases six times slower. Program Release sets how much of the slow one is kept, and the larger reduction applies. A short peak therefore recovers quickly and sustained loudness recovers slowly. Both channels take one gain.

## Controls

IDs are the project and automation names. Levels are in dB, times in seconds, frequencies in Hz and percentages as 0 to 1.

### Vintage Compressor

`threshold` (-48 to 0, -18), `ratio` (1 to 10, 2), `attack` (0.0005 to 0.1, 0.02), `release` (0.03 to 2, 0.2), `program` (0 to 1, 0.5), `sidechainHighPass` (20 to 500, 60), `color` (0 to 1, 0.1), `makeup` (-12 to 24, 0), `mix` (0 to 1, 1).

The detector high-passes each side, squares it, takes the louder side and averages over 5 ms, scaled so a sine reads its peak level. `K` is 6 dB. The averaging limits how quickly even the shortest Attack can respond. The high-pass affects detection only. There is no external sidechain and no automatic makeup.

### Vintage EQ

`lowFrequency` (20 to 200, 60), `lowBoost` (0 to 12, 0), `lowCut` (0 to 12, 0), `highFrequency` (2000 to 16000, 8000), `highBoost` (0 to 12, 0), `highWidth` (0 to 1, 0.5), `highCutFrequency` (4000 to 20000, 10000), `highCut` (0 to 12, 0), `color` (0 to 1, 0), `output` (-24 to 12, 0), `mix` (0 to 1, 1).

Low Boost is a first-order shelf centered on Low Frequency. Low Attenuation is a second one centered 2.5 times higher. Used together they do not cancel: the deep lows return near their original level while the low mids dip. High Boost is a bell whose Q runs from 2.5 (width 0) down to 0.4 (width 1). High Attenuation is a first-order shelf. Boosts can exceed full scale.

### Vintage Limiter

`drive` (0 to 24, 0), `ceiling` (-6 to 0, -1), `release` (0.01 to 1, 0.08), `program` (0 to 1, 0.5), `color` (0 to 1, 0).

Drive feeds a level rider starting 3 dB under the ceiling, with a 1 ms attack, slope 1 and `K` = 3 dB. Color follows. The shared `TruePeakMaximizer`, with its own drive and soft clip off, then catches what passed with 1.5 ms of lookahead. Sound within 3 dB of the ceiling is turned down slightly even with no Drive. There is no Dry/Wet, because an unlimited dry signal would break the ceiling. Keep this last in the chain. Lossy encoding can still raise peaks, so check the encoded file.

Sample peaks never pass the ceiling. Between samples the guard is an estimate. Its 12-tap detector reads low close to Nyquist: driven 18 dB with white noise and hard-switched tones, output stayed within 0.1 dB of the ceiling on a BS.1770 meter at 44.1 and 48 kHz, but a 128-tap, 16-times reference found peaks up to 1.5 dB above it. With noise limited to 0.4 of the rate the reference stayed within 0.5 dB. The standalone True Peak Maximizer shares the detector and behaves the same way. Allow extra margin for very bright, heavily driven material.

### Vintage Tape

`drive` (-12 to 18, 0), `bias` (0 to 1, 0.5), `speed` (0 = 7.5, 1 = 15, 2 = 30 ips, default 15), `headBump` (0 to 6, 1.5), `flutter` (0 to 1, 0), `output` (-24 to 12, 0), `mix` (0 to 1, 1).

1. A first-order shelf lifts highs by 6 dB around 4 kHz before saturation, and its exact inverse follows. Highs therefore saturate sooner than lows.
2. Memory comes from a play (backlash) operator: `p` moves only as far as needed to stay within `r = 0.05` of the input `x`. The value `x - w (x - p)` feeds `1.5 tanh(u / 1.5)`, with `w = 0.3 (1 - bias)`. This traces a real, rate-independent hysteresis loop and stays bounded for any input. It is not a magnetic simulation.
3. Drive is undone after the curve, so it changes saturation more than level.
4. A bell (Q 0.9) makes the head bump at 28, 55 or 110 Hz for the three speeds. A first-order shelf at 7, 12 or 16 kHz loses 6, 4 or 2.5 dB, times `0.5 + bias`.
5. Flutter moves a short delay with two sines, 0.55 Hz (up to 0.15% speed change) and 7.7 Hz (up to 0.08%). Both channels move together. At zero the delay is a whole number of frames.

Lower Bias widens the loop and makes very quiet sound up to 3.1 dB quieter (1.4 dB at the default). Higher Bias is cleaner and darker. With Flutter up, a partial Dry/Wet combs like a chorus. There is no hiss, crosstalk, dropout or print-through.

## Verification

Run `cargo test --locked --offline -p suhina-device-vintage-master`. The tests are synthetic. They cover the device contract (rates, block sizes, reset, latency, hostile values), exact transparency at neutral settings, static compression, linking, two-speed release, EQ response, true-peak ceiling, tape memory, harmonic content, aliasing, flutter and clicks while controls move. The registry's tests check that nothing allocates. They do not establish how the processors sound on music, or that they resemble any equipment. No panel shows live gain reduction yet: controls are the generated list.
