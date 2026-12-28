# BreakLab

Load a loop in Source, then hold MIDI note 60 to play a pattern. Playback starts at the note. Sync follows the host tempo, while Free BPM sets the clock when Sync is off. Fit slice repitches each slice to fill its strike. With Fit off, short hits leave space and long hits stop at the next strike.

## Playing

| MIDI | Action |
| --- | --- |
| 36 and up by default | Trigger slices from the adjustable first pad. Higher keys wrap around the available slices. |
| 60 | Play the edited pattern with the selected style |
| 61 | Jungle crossovers, reverse pickup and fast rolls |
| 62 | Repeat the first syllable of each beat with pitched answers |
| 63 | Play a closing fill over the last beat |
| Pitch bend | Shift up or down one octave |
| Mod wheel | Increase variation |
| Pressure | Increase drive |

The four performance keys always take precedence. A new note takes over the single voice. Gate, One shot and Loop play the trimmed region on the ordinary keys. Slices maps them to individual hits. Use Manual to supply markers or correct the automatic map with pins and deletions. The region grid starts at 16 slices. Sensitivity sets the region count, onset threshold or beat interval according to the selected method.

## Editing

Steps has sixteen columns. Set Slice to zero for a rest or select a one-based source number. Hits sets the repeat count from 1 to 16. The same grid repeats over one, two or four bars. Seeded variations can differ between bars. Fill targets the last four steps of the cycle. Swing delays alternate steps without changing the cycle length.

Motion controls the sequence and playback rate. Ramp is the change in octaves over each strike. Negative values brake and positive values accelerate. Chop shortens the audible window. Stutter sets the minimum number of strikes per step and repeats held slices. Direct one-shots ignore stutter.

FX has resonant low-pass, band-pass and high-pass modes, drive, alternating stereo delay and tempo-linked panning. The delay uses a dotted eighth note capped at one second. Adjust gain after setting resonance and feedback.

No audio ships with the instrument. Tests synthesize PCM in memory.
