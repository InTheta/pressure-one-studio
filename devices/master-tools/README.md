# Pressure One mix and mastering inserts

These source-build effects can be inserted independently. Start with the track or Main at a conservative level. Bypass and compare at matched loudness before deciding whether to keep an edit.

| Effect | What to listen for | Controls and limits |
| --- | --- | --- |
| Stereo Gate | Background noise in rests | Stereo-linked detector with separate opening and closing thresholds, 25 ms hold and a finite attenuation range. No lookahead. Reduce the range to leave some room tone. |
| De-Esser | Harsh S or T consonants | Set Frequency where consonants stand out. A band-pass detector drives attenuation in that band only. Speech recognition is not involved. |
| Bass Control | Overlapping bass and kick peaks | The detector tracks a first-order low-pass band. Threshold, Range and Release set how far and how long the lows duck. The control responds to both channels together. |
| Transient Shaper | Attack versus sustain | Two envelope speeds estimate onset strength. Attack Gain changes the leading edge and Body changes sustained audio. Keep Fast shorter than Slow. Positive gain can raise peaks. |
| [Vintage Filter](../vintage-filter/src/lib.rs) | Sweeps and resonant color | Four cascaded trapezoidal stages with saturating feedback. Cutoff moves logarithmically. Drive adds input gain and saturation. Resonance can boost peaks. |
| [Stereo Imager and True Peak Maximizer](../../docs/spec/mastering-dsp.md) | Stereo spread and output ceiling | Check mono compatibility after widening. Test the rendered file for inter-sample peaks, especially after encoding. |

For the first four devices, Mix blends the gain change back into the untouched input. At zero the dry signal passes through. Filter history and smoothing continue during automation. De-Esser and Bass Control use a fixed 4:1 detector ratio and a maximum cut set by Range. They respond to energy in a frequency band and cannot separate instruments.

## Verification

Run `cargo test --locked -p suhina-device-master-tools -p suhina-device-vintage-filter -p suhina-device-registry`. Synthetic tests check frequency selectivity, linked gating, transient response, channel isolation, extreme sample values, deterministic block partitioning and reset. These tests do not establish subjective quality or equivalence to other software.
