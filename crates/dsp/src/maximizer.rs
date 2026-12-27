// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Lookahead true-peak maximizer with 4x oversampled polyphase FIR inter-sample peak detection,
//! bounded pre-allocated lookahead ring buffer, soft-clip character, exact integer frame latency
//! for engine delay compensation, and gain-reduction readout (`docs/spec/mastering-dsp.md`).
//!
//! Real-time safe: all buffers are allocated once in `new`; `process_frame`, `set_params`,
//! `latency_frames`, `gain_reduction_db`, and `reset` perform zero heap allocations, locks, or
//! I/O and never panic on any input.

use crate::follower::AttackRelease;
use crate::gain::db_to_gain;
use crate::smooth::Smoother;
use crate::{flush, usable_sample_rate};

/// Exact integer delay of the 4x polyphase FIR true-peak detector, in base-rate frames.
const DETECTOR_DELAY_FRAMES: usize = 6;
/// Number of base-rate taps per polyphase branch of the 4x interpolator.
const DETECTOR_TAPS: usize = 12;
/// Kaiser window beta for the 4x true-peak interpolator (flat passband matching ITU-R BS.1770-4).
const KAISER_BETA: f64 = 4.0;
/// Lookahead attack window in seconds (1.5 ms).
const LOOKAHEAD_SECONDS: f64 = 0.0015;
/// Upper bound on lookahead frames to keep allocations bounded even at extreme sample rates.
const MAX_LOOKAHEAD_FRAMES: usize = 1 << 16;
/// Parameter smoothing ramp while audio is flowing.
const PARAM_RAMP_SECONDS: f64 = 0.005;
/// Maximum reported gain reduction in decibels.
const MAX_GAIN_REDUCTION_DB: f64 = 120.0;

const DEFAULT_THRESHOLD_DB: f32 = 0.0;
const DEFAULT_CEILING_DBTP: f32 = -1.0;
const DEFAULT_RELEASE_MS: f32 = 50.0;
const DEFAULT_CHARACTER: f32 = 0.0;

/// Lookahead window length in frames at `sample_rate`, rounded up, at least one.
fn lookahead_frames(sample_rate: f64) -> usize {
    let frames = (LOOKAHEAD_SECONDS * sample_rate - 1e-6).ceil();
    if frames.is_finite() && frames >= 1.0 { (frames as usize).min(MAX_LOOKAHEAD_FRAMES) } else { 1 }
}

/// Modified Bessel function of the first kind, order zero.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..50 {
        let f = x / (2.0 * k as f64);
        term *= f * f;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// Builds the three fractional polyphase branches (+0.25, +0.50, +0.75) of the 4x Kaiser-windowed
/// sinc interpolator. Phase 0 is the exact sample at `history[DETECTOR_DELAY_FRAMES - 1]`.
fn detector_phases() -> [[f64; DETECTOR_TAPS]; 3] {
    let mut phases = [[0.0; DETECTOR_TAPS]; 3];
    let i0_beta = bessel_i0(KAISER_BETA);
    let half_span = DETECTOR_DELAY_FRAMES as f64;
    for (p_idx, branch) in phases.iter_mut().enumerate() {
        let frac = (p_idx + 1) as f64 * 0.25;
        let mut sum = 0.0;
        for (j, tap) in branch.iter_mut().enumerate() {
            let d = (DETECTOR_DELAY_FRAMES as f64 - 1.0 - j as f64) + frac;
            let pi_d = std::f64::consts::PI * d;
            let sinc = if d.abs() < 1e-12 { 1.0 } else { pi_d.sin() / pi_d };
            let ratio = (d / half_span).clamp(-1.0, 1.0);
            let window = bessel_i0(KAISER_BETA * (1.0 - ratio * ratio).max(0.0).sqrt()) / i0_beta;
            let coeff = sinc * window;
            *tap = coeff;
            sum += coeff;
        }
        if sum.is_finite() && sum.abs() > 1e-12 {
            for tap in branch.iter_mut() {
                *tap /= sum;
            }
        }
    }
    phases
}

/// 4x oversampled linear-phase FIR true-peak detector for one channel.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TruePeakDetector {
    phases: [[f64; DETECTOR_TAPS]; 3],
    history: [f64; DETECTOR_TAPS],
}

impl TruePeakDetector {
    fn new(phases: [[f64; DETECTOR_TAPS]; 3]) -> Self {
        Self { phases, history: [0.0; DETECTOR_TAPS] }
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        self.history.copy_within(1.., 0);
        if let Some(last) = self.history.last_mut() {
            *last = flush(x);
        }
        // Phase 0: exact sample at delay DETECTOR_DELAY_FRAMES.
        let mut peak = self.history[DETECTOR_DELAY_FRAMES - 1].abs();
        // Phases 1..=3: +0.25, +0.50, +0.75 inter-sample instants.
        for branch in &self.phases {
            let mut acc = 0.0;
            for (&coeff, &sample) in branch.iter().zip(&self.history) {
                acc += coeff * sample;
            }
            peak = peak.max(acc.abs());
        }
        peak
    }

    fn reset(&mut self) {
        self.history = [0.0; DETECTOR_TAPS];
    }
}

/// Fixed-capacity monotonic deque returning the smallest value in the last `window` frames
/// in O(1) amortized time per frame, with zero allocations after `new`.
#[derive(Debug, Clone)]
struct SlidingMinimum {
    slots: Vec<(u64, f64)>,
    head: usize,
    len: usize,
    window: u64,
}

impl SlidingMinimum {
    fn new(window: usize) -> Self {
        let cap = window.max(1);
        Self { slots: vec![(0, 1.0); cap], head: 0, len: 0, window: cap as u64 }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    #[inline]
    fn slot(&self, offset: usize) -> usize {
        (self.head + offset) % self.slots.len().max(1)
    }

    #[inline]
    fn push(&mut self, frame: u64, value: f64) -> f64 {
        while self.len > 0 && self.slots.get(self.slot(self.len - 1)).is_some_and(|s| s.1 >= value) {
            self.len -= 1;
        }
        while self.len > 0 && self.slots.get(self.head).is_some_and(|s| s.0 + self.window <= frame) {
            self.head = self.slot(1);
            self.len -= 1;
        }
        if self.len < self.slots.len() {
            let at = self.slot(self.len);
            if let Some(slot) = self.slots.get_mut(at) {
                *slot = (frame, value);
                self.len += 1;
            }
        }
        self.slots.get(self.head).map_or(value, |s| s.1.min(value))
    }
}

/// Odd, C1-continuous soft-knee saturator approaching `ceiling` when `character > 0`.
/// Exact identity for `|x| <= knee` or `character == 0`.
#[inline]
fn soft_clip(x: f64, ceiling: f64, character: f64) -> f64 {
    if character <= 0.0 || ceiling <= 0.0 {
        return x;
    }
    let knee = ceiling * (1.0 - 0.35 * character);
    let abs_x = x.abs();
    if abs_x <= knee {
        return x;
    }
    let headroom = (ceiling - knee).max(1e-12);
    let over = (abs_x - knee) / headroom;
    x.signum() * (knee + headroom * over.tanh())
}

/// Stereo-linked 4x oversampled lookahead true-peak maximizer.
#[derive(Debug, Clone)]
pub struct TruePeakMaximizer {
    sample_rate: f64,
    lookahead: usize,
    delay: Vec<[f64; 2]>,
    delay_pos: usize,
    detector: [TruePeakDetector; 2],
    minimum: SlidingMinimum,
    gains: Vec<f64>,
    gain_pos: usize,
    gain_sum: f64,
    released_gain: f64,
    applied_gain: f64,
    dynamics: AttackRelease,
    drive: Smoother,
    ceiling: Smoother,
    character: Smoother,
    frame: u64,
}

impl TruePeakMaximizer {
    /// Creates a new maximizer for `sample_rate`, pre-allocating all lookahead buffers.
    pub fn new(sample_rate: f64) -> Self {
        let rate = usable_sample_rate(sample_rate);
        let lookahead = lookahead_frames(rate);
        let total_delay = DETECTOR_DELAY_FRAMES + lookahead;
        let window = lookahead + 1;
        let phases = detector_phases();
        let ramp = Smoother::ramp_frames(PARAM_RAMP_SECONDS, rate);
        let default_ceiling = db_to_gain(DEFAULT_CEILING_DBTP);

        Self {
            sample_rate: rate,
            lookahead,
            delay: vec![[0.0; 2]; total_delay],
            delay_pos: 0,
            detector: [TruePeakDetector::new(phases), TruePeakDetector::new(phases)],
            minimum: SlidingMinimum::new(window),
            gains: vec![1.0; window],
            gain_pos: 0,
            gain_sum: window as f64,
            released_gain: 1.0,
            applied_gain: 1.0,
            dynamics: AttackRelease::new(0.0, f64::from(DEFAULT_RELEASE_MS) * 0.001, rate),
            drive: Smoother::new(1.0, ramp),
            ceiling: Smoother::new(default_ceiling, ramp),
            character: Smoother::new(DEFAULT_CHARACTER, ramp),
            frame: 0,
        }
    }

    /// Updates threshold (`-30.0..=0.0` dB), ceiling (`-6.0..=0.0` dBTP), release
    /// (`1.0..=2000.0` ms), and soft-clip character (`0.0..=1.0`). Non-finite inputs fall back
    /// to defaults.
    pub fn set_params(&mut self, threshold_db: f32, ceiling_dbtp: f32, release_ms: f32, character: f32) {
        let threshold = if threshold_db.is_finite() { threshold_db.clamp(-30.0, 0.0) } else { DEFAULT_THRESHOLD_DB };
        let ceiling_db = if ceiling_dbtp.is_finite() { ceiling_dbtp.clamp(-6.0, 0.0) } else { DEFAULT_CEILING_DBTP };
        let release = if release_ms.is_finite() { release_ms.clamp(1.0, 2_000.0) } else { DEFAULT_RELEASE_MS };
        let char_amt = if character.is_finite() { character.clamp(0.0, 1.0) } else { DEFAULT_CHARACTER };

        let drive_db = (ceiling_db - threshold).max(0.0);
        let drive_lin = db_to_gain(drive_db);
        let ceiling_lin = db_to_gain(ceiling_db);

        self.dynamics = AttackRelease::new(0.0, f64::from(release) * 0.001, self.sample_rate);
        if self.frame == 0 {
            self.drive.reset(drive_lin);
            self.ceiling.reset(ceiling_lin);
            self.character.reset(char_amt);
        } else {
            self.drive.set_target(drive_lin);
            self.ceiling.set_target(ceiling_lin);
            self.character.set_target(char_amt);
        }
    }

    /// Exact processing latency in base-rate frames, for automatic engine delay compensation.
    pub fn latency_frames(&self) -> usize {
        DETECTOR_DELAY_FRAMES + self.lookahead
    }

    /// Processes one stereo frame and returns the true-peak-limited `(left, right)` output.
    #[inline]
    pub fn process_frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        let drive = f64::from(self.drive.next_value());
        let ceiling = f64::from(self.ceiling.next_value()).max(1e-6);
        let character = f64::from(self.character.next_value());

        let in_l = if l.is_finite() { f64::from(l) * drive } else { 0.0 };
        let in_r = if r.is_finite() { f64::from(r) * drive } else { 0.0 };

        let shaped_l = flush(soft_clip(in_l, ceiling, character));
        let shaped_r = flush(soft_clip(in_r, ceiling, character));

        // Read the delayed frame exiting the lookahead line and store the new frame.
        let (delayed_l, delayed_r) = if let Some(slot) = self.delay.get_mut(self.delay_pos) {
            let out = (slot[0], slot[1]);
            *slot = [shaped_l, shaped_r];
            out
        } else {
            (shaped_l, shaped_r)
        };
        let delay_len = self.delay.len().max(1);
        self.delay_pos = (self.delay_pos + 1) % delay_len;

        // 4x oversampled stereo-linked true-peak detection (at delay DETECTOR_DELAY_FRAMES).
        let tp_l = self.detector[0].process(shaped_l);
        let tp_r = self.detector[1].process(shaped_r);
        let true_peak = tp_l.max(tp_r);
        let needed = if true_peak > ceiling { (ceiling / true_peak).clamp(0.0, 1.0) } else { 1.0 };

        // Sliding minimum over lookahead + 1 frames, instant attack, smooth release.
        let min_gain = self.minimum.push(self.frame, needed);
        self.released_gain = self.dynamics.fall(self.released_gain, min_gain).clamp(0.0, 1.0);

        // Moving average over lookahead + 1 frames for smooth pre-transient ramp.
        let gains_len = self.gains.len().max(1);
        if let Some(slot) = self.gains.get_mut(self.gain_pos) {
            self.gain_sum += self.released_gain - *slot;
            *slot = self.released_gain;
        }
        self.gain_pos = (self.gain_pos + 1) % gains_len;
        if self.gain_pos == 0 {
            // Recompute once per window to eliminate cumulative floating-point drift.
            self.gain_sum = self.gains.iter().sum();
        }
        let gain = (self.gain_sum / gains_len as f64).clamp(0.0, 1.0);
        self.applied_gain = gain;
        self.frame = self.frame.saturating_add(1);

        let out_l = flush(delayed_l * gain).clamp(-ceiling, ceiling);
        let out_r = flush(delayed_r * gain).clamp(-ceiling, ceiling);
        (out_l as f32, out_r as f32)
    }

    /// Gain reduction applied to the most recent output frame, in decibels (zero or positive).
    pub fn gain_reduction_db(&self) -> f32 {
        if self.applied_gain >= 1.0 {
            0.0
        } else if self.applied_gain > 0.0 {
            (-20.0 * self.applied_gain.log10()).clamp(0.0, MAX_GAIN_REDUCTION_DB) as f32
        } else {
            MAX_GAIN_REDUCTION_DB as f32
        }
    }

    /// Clears delay, detector, and gain history without reallocating, snapping smoothers to
    /// their current targets.
    pub fn reset(&mut self) {
        self.delay.fill([0.0; 2]);
        self.delay_pos = 0;
        for det in &mut self.detector {
            det.reset();
        }
        self.minimum.clear();
        self.gains.fill(1.0);
        self.gain_pos = 0;
        self.gain_sum = self.gains.len() as f64;
        self.released_gain = 1.0;
        self.applied_gain = 1.0;
        let d = self.drive.target();
        let c = self.ceiling.target();
        let ch = self.character.target();
        self.drive.reset(d);
        self.ceiling.reset(c);
        self.character.reset(ch);
        self.frame = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measurement::Meter;

    const SR: f64 = 48_000.0;

    #[test]
    fn intersample_peak_at_fs_over_4_is_held_below_ceiling() {
        let mut maximizer = TruePeakMaximizer::new(SR);
        maximizer.set_params(0.0, -1.0, 50.0, 0.0);

        let ceiling_lin = f64::from(db_to_gain(-1.0));
        let mut out_interleaved = Vec::with_capacity(24_000 * 2);
        let mut max_sample_in = 0.0f32;
        let mut max_gr = 0.0f32;

        // fs/4 sine shifted by pi/4: every sample is +/-0.7071 (-3.01 dBFS), true peak is 1.0 (0 dBTP).
        for n in 0..24_000 {
            let phase = std::f64::consts::FRAC_PI_2 * n as f64 + std::f64::consts::FRAC_PI_4;
            let fade = (n.min(23_999 - n).min(512) as f64) / 512.0;
            let s = (phase.sin() * fade) as f32;
            max_sample_in = max_sample_in.max(s.abs());
            let (ol, or) = maximizer.process_frame(s, s);
            max_gr = max_gr.max(maximizer.gain_reduction_db());
            out_interleaved.push(ol);
            out_interleaved.push(or);
        }

        // Verify the input really had sample peak ~0.7071 (well below the -1.0 dBTP = 0.8913 ceiling).
        assert!(max_sample_in < 0.71 && max_sample_in > 0.70, "input sample peak {max_sample_in}");
        // Verify gain reduction actually engaged (~1.0 dB).
        assert!(max_gr > 0.8 && max_gr < 1.3, "expected ~1 dB GR, got {max_gr}");

        // Measure output true peak with EBU R128 meter (independent 4x true-peak oracle).
        let mut meter = Meter::new(48_000).unwrap();
        meter.add(&out_interleaved).unwrap();
        let m = meter.finish().unwrap();
        for ch_tp in m.true_peak {
            let tp_db = 20.0 * ch_tp.log10();
            assert!(
                tp_db <= -0.95,
                "output true peak {tp_db:.3} dBTP exceeded -1.0 dBTP ceiling (linear {ch_tp}, ceiling {ceiling_lin})"
            );
        }
    }

    #[test]
    fn quiet_signals_below_threshold_pass_cleanly() {
        let mut maximizer = TruePeakMaximizer::new(SR);
        maximizer.set_params(0.0, -1.0, 50.0, 0.0);
        let latency = maximizer.latency_frames();

        let input: Vec<f32> =
            (0..2_000).map(|n| 0.1 * (std::f64::consts::TAU * 1_000.0 * n as f64 / SR).sin() as f32).collect();
        let mut output = Vec::with_capacity(input.len());
        for &s in &input {
            let (ol, or) = maximizer.process_frame(s, s);
            assert_eq!(maximizer.gain_reduction_db(), 0.0);
            assert_eq!(ol, or);
            output.push(ol);
        }

        let max_err = (latency..input.len()).map(|n| (output[n] - input[n - latency]).abs()).fold(0.0f32, f32::max);
        assert!(max_err < 1e-6, "quiet signal altered: max_err={max_err}");
    }

    #[test]
    fn latency_frames_matches_actual_impulse_delay() {
        let mut maximizer = TruePeakMaximizer::new(SR);
        maximizer.set_params(0.0, -1.0, 50.0, 0.0);
        let latency = maximizer.latency_frames();
        assert!(latency > 0);

        let mut peak_idx = 0usize;
        let mut peak_val = 0.0f32;
        for n in 0..(latency + 32) {
            let s = if n == 0 { 0.25 } else { 0.0 };
            let (ol, _) = maximizer.process_frame(s, s);
            if ol.abs() > peak_val {
                peak_val = ol.abs();
                peak_idx = n;
            }
        }
        assert_eq!(peak_idx, latency, "impulse peaked at {peak_idx}, expected {latency}");
        assert!((peak_val - 0.25).abs() < 1e-6, "impulse amplitude {peak_val}");
    }

    #[test]
    fn soft_clip_character_still_respects_true_peak_ceiling() {
        let mut maximizer = TruePeakMaximizer::new(SR);
        maximizer.set_params(-6.0, -1.0, 40.0, 0.8);
        let mut out_interleaved = Vec::with_capacity(16_000 * 2);
        for n in 0..16_000 {
            let phase = std::f64::consts::FRAC_PI_2 * n as f64 + std::f64::consts::FRAC_PI_4;
            let s = (0.9 * phase.sin()) as f32;
            let (ol, or) = maximizer.process_frame(s, s);
            out_interleaved.push(ol);
            out_interleaved.push(or);
        }
        let mut meter = Meter::new(48_000).unwrap();
        meter.add(&out_interleaved).unwrap();
        let m = meter.finish().unwrap();
        for ch_tp in m.true_peak {
            let tp_db = 20.0 * ch_tp.log10();
            assert!(tp_db <= -0.95, "soft-clip true peak {tp_db:.3} dBTP exceeded ceiling");
        }
    }

    #[test]
    fn repeated_runs_are_bit_identical() {
        let mut a = TruePeakMaximizer::new(SR);
        let mut b = TruePeakMaximizer::new(SR);
        a.set_params(-6.0, -1.0, 35.0, 0.4);
        b.set_params(-6.0, -1.0, 35.0, 0.4);

        let run = |m: &mut TruePeakMaximizer| -> Vec<(u32, u32)> {
            (0..2_048)
                .map(|n| {
                    let l = (0.9 * (std::f64::consts::TAU * 330.0 * n as f64 / SR).sin()) as f32;
                    let r = (0.8 * (std::f64::consts::TAU * 523.0 * n as f64 / SR).cos()) as f32;
                    let (ol, or) = m.process_frame(l, r);
                    (ol.to_bits(), or.to_bits())
                })
                .collect()
        };

        let first = run(&mut a);
        let second = run(&mut b);
        assert_eq!(first, second);

        a.reset();
        let after_reset = run(&mut a);
        assert_eq!(first, after_reset);
    }

    #[test]
    fn nan_and_inf_inputs_stay_finite() {
        let mut maximizer = TruePeakMaximizer::new(SR);
        maximizer.set_params(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN);
        for (l, r) in [(f32::NAN, 0.5), (f32::INFINITY, f32::NEG_INFINITY), (f32::MAX, -f32::MAX)] {
            let (ol, or) = maximizer.process_frame(l, r);
            assert!(ol.is_finite() && or.is_finite(), "{ol}, {or}");
            assert!(maximizer.gain_reduction_db().is_finite());
        }
        for n in 0..500 {
            let s = 0.5 * (std::f64::consts::TAU * 440.0 * n as f64 / SR).sin() as f32;
            let (ol, or) = maximizer.process_frame(s, s);
            assert!(ol.is_finite() && or.is_finite());
        }
    }
}
