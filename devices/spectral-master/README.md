# Spectral mastering devices

Original design using Suhina first-order low-pass filters. Take differences between
parallel filters at 140, 500, 1800 and 6000 Hz and keep the outer residuals.
These five broad, overlapping bands sum to the input. Scale the edges together
at low sample rates to keep the highest edge below Nyquist. Add only the gain
changes to the dry signal. No lookahead, FFT, reference storage or file access.

Measure stereo energy per band with an exponential average. Every 64 frames
calculate gain targets and interpolate to them over the next 64 frames.
Amount scales the correction, Range limits each band's change in dB and
Response sets the averaging time. The SDK generates these controls and a fourth for each mode.

* Match EQ compares each band's share of measured power with its share in
  the external stereo key. Route a reference as the key and play both together.
  Turning the reference up alone should leave the result unchanged. A silent connected key fades the correction over Response. Disconnecting the key returns to dry within two 64-frame hops. Key audio never enters the output. Tilt adjusts the reference by the same slope used in Spectral Balance.
* Clarity reduces excess low mids relative to presence and adds a smaller
  presence lift. Threshold sets the low-mid to presence ratio in dB where processing starts. A bright source needs no correction.
* Spectral Balance moves the distribution towards equal power per band.
  Tilt adjusts the target slope in dB per band, positive for brighter sound.
  Limit boosts in weak bands to avoid chasing silence.

These are moving broad corrections. They cannot restore absent frequencies,
match narrow resonances or guarantee peak headroom. Leave room for boosts.
Check with synthetic tones using the package tests. For a listening check,
compare a bass-heavy mix with a brighter key, then mute the key, turn Amount
down to zero and check the dry sound. Try Clarity on a low-mid-heavy mix
and sweep Tilt on Spectral Balance.
