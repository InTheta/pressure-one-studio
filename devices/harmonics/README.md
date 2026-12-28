# Exciter and Unlimiter

Both are native stereo effects with generated parameter panels. They share a parallel signal path. Mix blends the change into the original samples. Leave headroom downstream since either effect can increase peaks. Start with Mix at zero and bring it up while comparing at matched listening levels.

## Exciter design

Split each channel with first-order low passes at 200 Hz and 3 kHz. Subtract the low output from the upper low pass for the middle band and subtract the upper low pass from the input for the top band. These overlapping bands sum to the input before shaping.

Drive sets the common pre-gain for a soft symmetric saturation curve. At twice the project rate compute the difference between the shaped sample (with pre-gain undone) and the band sample. Add these differences back in proportions set by Low, Mid and High. Zero band amounts leave the dry signal intact. Expect odd harmonics and peak rounding. The IIR filters shift the phase of the added signal and oversampling reduces aliasing without eliminating it.

## Unlimiter design

Hold the louder channel’s peak for 12 ms and compare this envelope with a slower follower of the same envelope. Attack sets the slower rise time. Release sets the decay of both. Scale Boost by the envelope difference divided by the fast peak, with Floor setting a minimum denominator to reduce emphasis on quiet detail. Apply the same gain to both channels. A sustained plateau returns towards unity. This can emphasise surviving onsets in limited material. It cannot infer lost peaks or undo clipping.

## Verification

Use generated tones, steps and impulses. Check harmonic content, band selectivity, bounded onset gain, stereo balance, sustained levels, dry identity, reset, parameter changes and block boundaries. All state is fixed-size and retained between callbacks.
