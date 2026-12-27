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

## Mid and side

Each of the first four devices has a Channels control (`channels`: 0 Stereo, 1 Mid, 2 Side). Stereo is the default, and projects saved before the control existed open with it.

- **Mid** is what both speakers share, half of left plus right. Use it to soften a centered vocal's S sounds while wide cymbals keep their level, or to duck a centered bass.
- **Side** is the difference, half of left minus right. Use it to steady wide low end or quiet wide room noise. A mono track has no side, so Side does nothing there.

The detector listens only to the chosen part, and the other part passes through with no more than rounding error. A sound panned to one side is present in both parts. In Stereo the detector reads the louder channel, which equals the mid level plus the side level, so Mid or Side alone reads lower on wide material. Set Threshold again after switching. Changing Channels ramps over 10 ms.

Changing one part changes the stereo balance between them. Check the result in mono. To treat both parts with different settings, insert the device twice. There is no solo for the chosen part, no latency and no added oversampling.

## Verification

Run `cargo test --locked -p suhina-device-master-tools -p suhina-device-vintage-filter -p suhina-device-registry`. Synthetic tests check frequency selectivity, linked gating, transient response, channel isolation, extreme sample values, deterministic block partitioning and reset. For Mid and Side they also check that the other part is preserved, that the detector ignores it, that Mid matches Stereo on a mono signal and that switching ramps. The registry tests check that automation and processing allocate nothing. These tests do not establish subjective quality or equivalence to other software.
