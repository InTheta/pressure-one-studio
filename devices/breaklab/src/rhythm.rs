// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// Random access by step keeps a take independent of block boundaries and previous notes.
fn draw(seed: usize, step: usize) -> usize {
    let mut x = (seed as u32).wrapping_mul(0x9e3779b9).wrapping_add(step as u32);
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    x.wrapping_mul(0x85ebca6b) as usize
}
impl BreakLab {
    fn bar_steps(&self) -> usize {
        match self.get(Meter) as u8 {
            1 => 14,
            2 => 10,
            _ => 16,
        }
    }
    pub(super) fn trigger(&mut self) {
        let bar = self.bar_steps();
        let cycle = bar << self.get(Bars) as usize;
        let step = self.voice.step % cycle;
        let slot = step % bar;
        let from_end = bar - slot;
        let requested = self.params.get(Roll01 as usize + slot) as usize;
        let key = self.voice.key;
        let pattern = self.voice.pattern;
        let mut reverse = self.get(Reverse) > 0.;
        let mut hits = if self.voice.one_shot { 1 } else { self.get(Stutter) as usize };
        let mut ratio = 1.;
        let mut rest = false;
        let mut index = usize::from(key.saturating_sub(self.get(Root) as u8));
        let mut duration = 0.25;
        if pattern {
            let number = self.params.get(Step01 as usize + slot) as usize;
            rest = number == 0;
            index = number.saturating_sub(1);
            hits = hits.max(requested);
            if self.get(Grid) > 0. {
                // Two editable slots span an eighth. Place two strikes in the first
                // two thirds and the answer in the final third, without swing.
                if slot.is_multiple_of(2) {
                    duration = 1. / 3.;
                    hits = hits.max(2);
                } else {
                    duration = 1. / 6.;
                }
            } else {
                duration *= 1. + self.get(Swing) * if slot.is_multiple_of(2) { 0.5 } else { -0.5 };
            }
            let style = match key {
                61 => 2,
                62 => 4,
                63 => 3,
                _ => self.get(Style) as usize,
            };
            let random = draw(self.get(Seed) as usize, step);
            let tail = step + 4 >= cycle;
            let amount = self.get(Variation).max(self.wheel).max(if key == 61 { 0.85 } else { 0. });
            let fill = self.get(Fill).max(if key == 63 { 1. } else { 0. });
            let change = ((random % 1000) as f64) < amount * 1000.;
            if change && !slot.is_multiple_of(4) && (style != 3 || tail) {
                index = match style {
                    0 => (index + 4 * (1 + (random >> 10) % 3)) % 16,
                    2 => (random >> 12) % 16,
                    _ => index ^ 1,
                };
            }
            if tail && ((random % 997) as f64) < fill * 997. {
                hits = hits.max(2 << (4 - from_end));
                index = if from_end > 2 { 4 } else { 12 };
            }
            match style {
                1 if from_end <= 2 => hits = hits.max(if from_end == 2 { 2 } else { 4 }),
                2 if matches!(slot, 3 | 7 | 11 | 14 | 15) => {
                    hits = hits.max(match slot {
                        7 | 14 => 8,
                        15 => 16,
                        _ => 4,
                    });
                    reverse ^= slot == 11;
                    ratio = if slot == 14 { 0.75 } else { 1. };
                }
                3 if tail => hits = hits.max(2 << (4 - from_end)),
                4 => {
                    // Carry a syllable across a beat, with short pitched answers.
                    index = self.params.get(Step01 as usize + (slot & !3)) as usize;
                    // Muting a leader also mutes the syllable it would have carried.
                    rest |= index == 0;
                    index = index.saturating_sub(1);
                    ratio = [1., 1.5, 0.75, 1.25][slot % 4];
                    if slot % 4 == 3 {
                        hits = hits.max(3);
                        reverse = !reverse;
                    }
                }
                _ => {}
            }
            if style != 4 && slot.is_multiple_of(4) {
                let anchor = self.get(if slot.is_multiple_of(8) { Kick } else { Snare }) as usize;
                if anchor > 0 {
                    index = anchor - 1;
                }
            }
        }
        let whole = !pattern && self.get(Playback) != 3.;
        // Source slicing follows the waveform's project grid. Free BPM only
        // changes the performance clock, never which audio a pad refers to.
        let selection = if whole { source::Selection::Whole } else { source::Selection::Pad(index) };
        let (lo, hi) = self.source.region(&self.params, self.tempo, selection).unwrap_or_default();
        let v = &mut self.voice;
        // Both sides of a marker must agree which whole PCM frame starts the next hit.
        v.lo = lo.round();
        v.hi = if rest { v.lo } else { hi.round() };
        v.duration = duration;
        v.hits = hits;
        v.added_hits = pattern && hits > requested;
        v.reverse = reverse;
        v.ratio = ratio;
        v.strike = 0;
        self.rewind();
    }
    /// Audition a zero-based waveform slice independently of MIDI keys and pattern styles.
    /// Returns false without interrupting playback for a stale index or empty region.
    pub fn audition_slice(&mut self, index: usize, velocity: f32) -> bool {
        if !velocity.is_finite() || velocity <= 0. {
            return false;
        }
        let Some((lo, hi)) = self.source.region(&self.params, self.tempo, source::Selection::Audition(index)) else {
            return false;
        };
        if lo.round() >= hi.round() {
            return false;
        }
        self.stop();
        self.voice = Voice {
            active: true,
            one_shot: true,
            audition: true,
            velocity: f64::from(velocity.min(1.)),
            lo: lo.round(),
            hi: hi.round(),
            reverse: self.get(Reverse) > 0.,
            hits: 1,
            ratio: 1.,
            duration: 0.25,
            ..Default::default()
        };
        self.rewind();
        true
    }
    fn rewind(&mut self) {
        let shift = (self.get(StrikePitch) * self.voice.strike as f64).clamp(-48., 48.);
        let v = &mut self.voice;
        v.strike_ratio = (shift / 12.).exp2();
        v.pos = if v.reverse { (v.hi - 1.).max(v.lo) } else { v.lo };
        v.position_error = 0.;
        v.age = 0.;
    }
    pub(super) fn tick(&mut self, inc: f64, speed: f64) -> [f64; 2] {
        if !self.voice.active {
            return [0.; 2];
        }
        if self.voice.phase + 1e-12 >= self.voice.duration && (self.voice.pattern || self.voice.hits > 1) {
            self.voice.phase = (self.voice.phase - self.voice.duration).max(0.);
            self.voice.step = (self.voice.step + 1) % (self.bar_steps() << self.get(Bars) as usize);
            self.trigger();
        }
        let strike = (self.voice.phase * self.voice.hits as f64 / self.voice.duration + 1e-12) as usize;
        if self.voice.hits > 1 && strike != self.voice.strike {
            self.voice.strike = strike;
            self.rewind();
        }
        let ramp = self.get(Ramp);
        let gate = 1. - 0.96 * self.get(Chop);
        let fit = self.get(Fit) > 0.;
        let v = &mut self.voice;
        let scheduled = v.pattern || v.hits > 1;
        let interval = v.duration / v.hits as f64;
        let length = v.hi - v.lo;
        let natural = self.source.rate / self.rate;
        let mut progress = if scheduled {
            (v.phase / interval - v.strike as f64).clamp(0., 1.)
        } else if v.reverse {
            (v.hi - 1. - v.pos).max(0.) / length.max(1.)
        } else {
            (v.pos - v.lo) / length.max(1.)
        };
        // Wrap before reading. A dedicated rewind frame would lengthen every loop.
        if !scheduled && v.looping && length > 0. && progress >= gate {
            let offset = (progress * length) % (gate * length);
            v.pos = if v.reverse { v.hi - 1. - offset } else { v.lo + offset };
            v.position_error = 0.;
            v.age = 0.;
            progress = offset / length;
        }
        let factor = if ramp == 0. { 1. } else { (ramp * progress).exp2() };
        let stride = if fit && scheduled { length * inc / interval } else { natural }
            * speed
            * factor
            * v.ratio
            * v.strike_ratio;
        let mut out = [0.; 2];
        if let Some(pos) = v.read_position()
            && progress < gate
        {
            let edge = if v.reverse { v.pos - v.lo + 1. } else { v.hi - v.pos };
            let remaining = if scheduled {
                (gate - progress) * interval / inc
            } else {
                (gate - progress) * length / stride.max(1e-10)
            };
            let fade = (v.age + 1.).min(edge / stride.max(1e-10)).min(remaining).max(0.);
            let amp = v.velocity * (fade / (self.rate * 0.001)).min(1.);
            out = self.source.read(pos, v.hi).map(|x| x * amp);
            // Compensate fractional strides so rate conversion cannot accumulate a
            // spurious extra frame. Snap only roundoff at the exclusive endpoint,
            // keeping real overshoot for the next loop.
            let delta = if v.reverse { -stride } else { stride } - v.position_error;
            let next = v.pos + delta;
            v.position_error = (next - v.pos) - delta;
            let end = if v.reverse { v.lo - 1. } else { v.hi };
            v.pos = if (next - end).abs() <= 4. * f64::EPSILON * v.hi { end } else { next };
        } else if !scheduled {
            // The strike already faded out. Only an interrupted strike needs a release tail.
            self.finish();
            return out;
        }
        v.phase += inc;
        v.age += 1.;
        out
    }
}
