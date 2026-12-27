# Six-Band Dynamics

A stereo dynamics effect with six bands. Each band can listen to a different frequency range from the one it changes, take its level from a sidechain and see peaks early through a shared lookahead. The id is `six-band`. It is separate from the three-band [Multiband](../multiband/src/lib.rs), whose sound, parameters and projects it does not touch.

The design is Suhina's own, built from the shared blocks in `crates/dsp`.

## Signal path

1. **Delay.** The sound is held back by the lookahead. The detectors are not.
2. **Split.** Five 24 dB/octave Linkwitz-Riley crossovers make six bands. The five crossover values are sorted, so dragging one past another never puts the bands out of order.
3. **Detect.** Each band has its own filter pair, a high-pass at Detect Low and a low-pass at Detect High, both 12 dB/octave. It runs over the undelayed input or the sidechain, never over the split band, so its range is free of the crossovers. If Low is above High, the two are swapped.
4. **Follow.** The louder of left and right drives one peak follower per band, with the band's Attack and Release. Both sides get the same gain, so the stereo image holds.
5. **Gain.** With `over` the level above Threshold in dB, softened by a fixed 6 dB knee, the change is `(1 - 1 / Ratio) * over`, held to the size of Range. A negative Range turns the band down when its detector is loud (compression, ducking). A positive Range turns it up (upward expansion). Band Gain is added after.
6. **Sum.** The bands are added back in phase. The sum is all-pass: flat in level, with the crossovers' phase shift.

Dry/Wet scales each band's gain rather than adding the untouched input. This gives the same result as mixing with a dry signal that has the crossovers' phase, so low settings do not comb filter. It also means 0% keeps the phase shift and the lookahead delay. Use the device's bypass for an untouched signal.

## Parameters

Bands are numbered 1 (lowest) to 6. `N` below is the band number.

| Id | Range | Default | What it does |
| --- | --- | --- | --- |
| `crossover1` to `crossover5` | 20 to 20,000 Hz | 100, 300, 1,000, 3,500, 9,000 | Where the bands split |
| `lookahead` | 0 to 20 ms | 0 | How early the detectors hear the sound. Adds the same delay |
| `mix` | 0 to 100% | 100% | Dry/Wet |
| `output` | -18 to +18 dB | 0 | Level after the bands |
| `bandNOn` | off, on | on | Off leaves the band unchanged |
| `bandNSolo` | off, on | off | While any band is soloed, only soloed bands are heard |
| `bandNThreshold` | -60 to 0 dB | -24 | Detector level where the change starts |
| `bandNRatio` | 1 to 20 | 1 | How strongly the change follows the level. 1 changes nothing |
| `bandNRange` | -24 to +24 dB | -12 | Largest change, and its direction |
| `bandNAttack` | 0.1 ms to 1 s | 10 ms | How fast the detected level rises |
| `bandNRelease` | 5 ms to 5 s | 120 ms | How fast it falls |
| `bandNGain` | -18 to +18 dB | 0 | Level of the band |
| `bandNDetectLow` | 20 to 20,000 Hz | the band's lower edge | Bottom of the detector's range |
| `bandNDetectHigh` | 20 to 20,000 Hz | the band's upper edge | Top of the detector's range |
| `bandNDetector` | Sidechain, Self | Sidechain | What the detector reads |

At the defaults no band changes level. Raise a Ratio to start.

A detector range is a value of its own. It starts at the band's default edges and does not follow when a crossover moves.

## Sidechain

With Detector on Sidechain, a band reads the key the host passes to `process_keyed`. With no key routed it reads the device's own input. On Self it always reads its own input, so one device can duck its low band from a kick while its high bands follow their own level. The key is only read, never heard. A key shorter than the block counts as silence for the missing frames.

To duck a bass from a kick, route the kick as the bass track's sidechain, set band 1's Detect Low and High around the kick, then raise its Ratio and lower its Threshold.

## Lookahead and latency

`latency()` reports the lookahead rounded to whole frames. The host delays the key to line up with the input, so a sidechain gets the same head start.

The delay is fixed when the device is built (`with_rate`, `prepare`, `built`). Changing Lookahead on a running device stores the value and leaves both the sound and `latency()` alone. The host's next graph holds a copy with the new delay and swaps it in, because the two latencies differ. The reported and actual delay therefore always agree. An automation lane on Lookahead sets only the delay the device is built with, so it does not move during playback.

The delay lines are allocated for the full 20 ms when the device is made or prepared.

## Real-time behavior

`process`, `process_keyed`, `set_param`, `built` and `reset` do not allocate, lock or panic. Non-finite input samples are read as silence. Levels ramp over 20 ms and frequencies over 50 ms, with filters retuned every 16 frames while they move, counted from the stream rather than the block. The result does not depend on block size.

## Limits

- Lookahead softens overshoot. This is not a brickwall or true peak limiter. Follow it with one when a ceiling matters.
- A band cannot turn down what falls below its threshold, so it does not work as a gate.
- Neighboring bands overlap at the crossovers, so a narrow band moves a sound by less than its own gain change. At the default crossovers, turning band 2 down 12 dB lowers a tone in its middle by about 8 dB.
- The crossovers are not linear phase.
- Detection is peak based and stereo linked, with no mid/side, RMS or auto-release setting. A slow attack reads below the true peak.
- Detector edges are 3 dB down at the set frequency and fall at 12 dB/octave, so strong sound just outside the range still counts.
- There is no way to listen to a detector's range, and the generated panel has no gain reduction meter.

## Verification

Run `cargo test --locked --offline -p suhina-device-six-band`. The tests use synthetic signals. They do not judge subjective quality or compare the effect with other software.
