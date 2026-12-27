# AirLift FX

AirLift keeps the dry signal at unity and adds a soft-saturated stereo effect.
The Amount dial sets the level of the added signal. Leave headroom for the sum.
Bypass fades out the effect while preserving the dry delay and the room history.

| Effect | Sound | Quick preset |
| --- | --- | --- |
| Reverse | A 700 ms swell into the dry sound | Rise · 34% |
| Halo | The same seeded room in forward time | Haze · 21% |
| Throw | Three cross-channel repeats at dotted eighth intervals | Bounce · 46% |
| Flutter | Four cross-channel sixteenth repeats | Scatter · 30% |

The upper buttons switch effect and retain Amount. The lower buttons recall
both settings together and leave Bypass unchanged. The display illustrates
the selected pattern. Effect, Amount and Bypass support host automation.
Gain and mode changes use a 6 ms time constant.

## Timing

All modes report `round(0.7 × sample rate) + 512` frames of latency, including
bypass. At 48 kHz that is 34,112 frames. Allow pre-roll for Reverse and space
for tails at the end of a render. The last Throw repeat at 40 BPM arrives
3.375 seconds after the delayed dry signal. Tempo follows the host from
40 to 400 BPM, falling back to the last rounded valid tempo or initially 120.

## How to check it

1. Add AirLift FX to a stereo track with isolated short transients and space before and after each hit.
2. Compare Rise and Haze. Listen for a swell before the hit, then a decay after it.
3. Feed a left-only impulse at 120 BPM. Bounce should repeat on the right every 375 ms and Scatter every 125 ms.
4. Automate Amount, switch effect, then toggle Bypass. Check the dry hit stays in place.
5. Save and reopen the project. Check the three parameter values and automation.

The native device uses the host's stereo f32 buffers and partitioned convolver.
It has no external impulse files or plug-in state importer.
