# Stem EQ and Master Rebalance

Each separated track may start with its own Stem EQ. A level trim (−24 to +12 dB)
rebalances the source. Low shelf at 150 Hz, broad bell at 1.5 kHz and high shelf at
7 kHz each allow ±12 dB. Apply all four settings in dB with 10 ms ramps. At zero
the signal passes unchanged with no additional delay. The processor never modifies
source audio or runs a separation model. A boosted signal can exceed full scale.

The offline split accepts one ordered group of four numbers per output in `stemMix`
(level, low, mid, high). Omitting this option leaves the original workflow unchanged.
The model order comes from `separation.models`. The optional settings, source mute,
new tracks and clips share one undo step. Adjust each insert after splitting.
