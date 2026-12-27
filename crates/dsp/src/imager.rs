// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 3-band Mid/Side stereo imager with phase-coherent Linkwitz-Riley crossovers, optional Bass
//! Mono folding, and a real-time stereo correlation estimator (`docs/spec/mastering-dsp.md`).
//!
//! Real-time safe: zero heap allocations, locks, or I/O in `process_frame`, `set_params`,
//! `correlation`, and `reset`, and panic-free on any input.

use crate::crossover::{LinkwitzRiley, Slope};
use crate::smooth::{OnePole, Smoother};
use crate::{filter_sample_rate, flush, usable_frequency};

const DEFAULT_LOW_HZ: f64 = 120.0;
const DEFAULT_HIGH_HZ: f64 = 2_500.0;
const DEFAULT_BASS_MONO_HZ: f64 = 120.0;
const WIDTH_RAMP_SECONDS: f64 = 0.005;
const CORRELATION_SECONDS: f64 = 0.1;
const CORRELATION_FLOOR: f64 = 1e-24;

/// Configuration for [`MultibandImager`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImagerParams {
    /// Low/Mid crossover frequency in Hz (20..=2000, kept below `high_hz`).
    pub low_hz: f64,
    /// Mid/High crossover frequency in Hz (200..=18000, kept above `low_hz`).
    pub high_hz: f64,
    /// Low-band stereo width (`0.0` mono, `1.0` unity, `2.0` wide).
    pub low_width: f32,
    /// Mid-band stereo width (`0.0` mono, `1.0` unity, `2.0` wide).
    pub mid_width: f32,
    /// High-band stereo width (`0.0` mono, `1.0` unity, `2.0` wide).
    pub high_width: f32,
    /// When true, folds frequencies below `bass_mono_hz` to mono after band summing.
    pub bass_mono: bool,
    /// Bass Mono cutoff frequency in Hz (20..=500).
    pub bass_mono_hz: f64,
}

impl Default for ImagerParams {
    fn default() -> Self {
        Self {
            low_hz: DEFAULT_LOW_HZ,
            high_hz: DEFAULT_HIGH_HZ,
            low_width: 1.0,
            mid_width: 1.0,
            high_width: 1.0,
            bass_mono: false,
            bass_mono_hz: DEFAULT_BASS_MONO_HZ,
        }
    }
}

/// Phase-coherent 3-band Mid/Side stereo imager with Bass Mono and correlation readout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultibandImager {
    sample_rate: f64,
    low_hz: f64,
    high_hz: f64,
    bass_mono: bool,
    bass_mono_hz: f64,
    low_xover: [LinkwitzRiley; 2],
    high_xover: [LinkwitzRiley; 2],
    low_allpass: [LinkwitzRiley; 2],
    bass_mono_xover: [LinkwitzRiley; 2],
    low_width: Smoother,
    mid_width: Smoother,
    high_width: Smoother,
    avg_lr: OnePole,
    avg_ll: OnePole,
    avg_rr: OnePole,
    corr_lr: f64,
    corr_ll: f64,
    corr_rr: f64,
    started: bool,
}

impl MultibandImager {
    /// Creates a new imager for `sample_rate` with unity width across all three bands.
    pub fn new(sample_rate: f64) -> Self {
        let rate = filter_sample_rate(sample_rate);
        let defaults = ImagerParams::default();
        let (low_hz, high_hz, bass_mono_hz) = sanitize_frequencies(defaults, rate);
        let ramp = Smoother::ramp_frames(WIDTH_RAMP_SECONDS, rate);
        Self {
            sample_rate: rate,
            low_hz,
            high_hz,
            bass_mono: defaults.bass_mono,
            bass_mono_hz,
            low_xover: [LinkwitzRiley::with_slope(rate, low_hz, Slope::Db24); 2],
            high_xover: [LinkwitzRiley::with_slope(rate, high_hz, Slope::Db24); 2],
            low_allpass: [LinkwitzRiley::with_slope(rate, high_hz, Slope::Db24); 2],
            bass_mono_xover: [LinkwitzRiley::with_slope(rate, bass_mono_hz, Slope::Db24); 2],
            low_width: Smoother::new(1.0, ramp),
            mid_width: Smoother::new(1.0, ramp),
            high_width: Smoother::new(1.0, ramp),
            avg_lr: OnePole::new(CORRELATION_SECONDS, rate),
            avg_ll: OnePole::new(CORRELATION_SECONDS, rate),
            avg_rr: OnePole::new(CORRELATION_SECONDS, rate),
            corr_lr: 0.0,
            corr_ll: 0.0,
            corr_rr: 0.0,
            started: false,
        }
    }

    /// Updates crossover frequencies, per-band widths, and Bass Mono settings.
    /// Non-finite values fall back to defaults.
    pub fn set_params(&mut self, params: ImagerParams) {
        let (low_hz, high_hz, bass_mono_hz) = sanitize_frequencies(params, self.sample_rate);
        if (low_hz - self.low_hz).abs() > f64::EPSILON {
            self.low_hz = low_hz;
            for xover in &mut self.low_xover {
                xover.set_frequency(self.sample_rate, low_hz);
            }
        }
        if (high_hz - self.high_hz).abs() > f64::EPSILON {
            self.high_hz = high_hz;
            for xover in &mut self.high_xover {
                xover.set_frequency(self.sample_rate, high_hz);
            }
            for ap in &mut self.low_allpass {
                ap.set_frequency(self.sample_rate, high_hz);
            }
        }
        if (bass_mono_hz - self.bass_mono_hz).abs() > f64::EPSILON {
            self.bass_mono_hz = bass_mono_hz;
            for xover in &mut self.bass_mono_xover {
                xover.set_frequency(self.sample_rate, bass_mono_hz);
            }
        }
        self.bass_mono = params.bass_mono;

        let lw = sanitize_width(params.low_width);
        let mw = sanitize_width(params.mid_width);
        let hw = sanitize_width(params.high_width);
        if self.started {
            self.low_width.set_target(lw);
            self.mid_width.set_target(mw);
            self.high_width.set_target(hw);
        } else {
            self.low_width.reset(lw);
            self.mid_width.reset(mw);
            self.high_width.reset(hw);
        }
    }

    /// Processes one stereo frame and returns the imaged `(left, right)` output.
    #[inline]
    pub fn process_frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.started = true;
        let in_l = if l.is_finite() { f64::from(l) } else { 0.0 };
        let in_r = if r.is_finite() { f64::from(r) } else { 0.0 };

        let wl = f64::from(self.low_width.next_value());
        let wm = f64::from(self.mid_width.next_value());
        let wh = f64::from(self.high_width.next_value());

        let (low_l, mh_l) = self.low_xover[0].split(in_l);
        let (mid_l, high_l) = self.high_xover[0].split(mh_l);
        let low_l = self.low_allpass[0].allpass(low_l);

        let (low_r, mh_r) = self.low_xover[1].split(in_r);
        let (mid_r, high_r) = self.high_xover[1].split(mh_r);
        let low_r = self.low_allpass[1].allpass(low_r);

        let (low_out_l, low_out_r) = apply_width(low_l, low_r, wl);
        let (mid_out_l, mid_out_r) = apply_width(mid_l, mid_r, wm);
        let (high_out_l, high_out_r) = apply_width(high_l, high_r, wh);

        let mut out_l = low_out_l + mid_out_l + high_out_l;
        let mut out_r = low_out_r + mid_out_r + high_out_r;

        if self.bass_mono {
            let (sub_l, top_l) = self.bass_mono_xover[0].split(out_l);
            let (sub_r, top_r) = self.bass_mono_xover[1].split(out_r);
            let sub_mono = 0.5 * (sub_l + sub_r);
            out_l = sub_mono + top_l;
            out_r = sub_mono + top_r;
        }

        out_l = flush(out_l);
        out_r = flush(out_r);

        self.corr_lr = self.avg_lr.process(out_l * out_r);
        self.corr_ll = self.avg_ll.process(out_l * out_l);
        self.corr_rr = self.avg_rr.process(out_r * out_r);

        (out_l as f32, out_r as f32)
    }

    /// Short-term stereo correlation estimate in `-1.0..=+1.0` (`0.0` during silence).
    pub fn correlation(&self) -> f32 {
        let denom_sq = self.corr_ll * self.corr_rr;
        if denom_sq.is_finite() && denom_sq > CORRELATION_FLOOR {
            (self.corr_lr / denom_sq.sqrt()).clamp(-1.0, 1.0) as f32
        } else {
            0.0
        }
    }

    /// Clears filter and correlation states and snaps width smoothers to their targets.
    pub fn reset(&mut self) {
        for xover in &mut self.low_xover {
            xover.reset();
        }
        for xover in &mut self.high_xover {
            xover.reset();
        }
        for ap in &mut self.low_allpass {
            ap.reset();
        }
        for xover in &mut self.bass_mono_xover {
            xover.reset();
        }
        let lw = self.low_width.target();
        let mw = self.mid_width.target();
        let hw = self.high_width.target();
        self.low_width.reset(lw);
        self.mid_width.reset(mw);
        self.high_width.reset(hw);
        self.avg_lr.reset(0.0);
        self.avg_ll.reset(0.0);
        self.avg_rr.reset(0.0);
        self.corr_lr = 0.0;
        self.corr_ll = 0.0;
        self.corr_rr = 0.0;
        self.started = false;
    }
}

#[inline]
fn apply_width(l: f64, r: f64, width: f64) -> (f64, f64) {
    let mid = 0.5 * (l + r);
    let side = 0.5 * (l - r) * width;
    (mid + side, mid - side)
}

fn sanitize_width(width: f32) -> f32 {
    if width.is_finite() { width.clamp(0.0, 2.0) } else { 1.0 }
}

fn sanitize_frequencies(params: ImagerParams, sample_rate: f64) -> (f64, f64, f64) {
    let nyquist_cap = usable_frequency(18_000.0, sample_rate);
    let low_cap = 2_000.0f64.min(nyquist_cap * 0.5).max(20.0);
    let low_hz = if params.low_hz.is_finite() {
        params.low_hz.clamp(20.0, low_cap)
    } else {
        DEFAULT_LOW_HZ.clamp(20.0, low_cap)
    };
    let high_min = (low_hz * 1.1).max(200.0).min(nyquist_cap);
    let high_hz = if params.high_hz.is_finite() {
        params.high_hz.clamp(high_min, nyquist_cap)
    } else {
        DEFAULT_HIGH_HZ.clamp(high_min, nyquist_cap)
    };
    let bass_mono_cap = 500.0f64.min(nyquist_cap).max(20.0);
    let bass_mono_hz = if params.bass_mono_hz.is_finite() {
        params.bass_mono_hz.clamp(20.0, bass_mono_cap)
    } else {
        DEFAULT_BASS_MONO_HZ.clamp(20.0, bass_mono_cap)
    };
    (low_hz, high_hz, bass_mono_hz)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn sine(hz: f64, n: usize, phase: f64) -> f32 {
        (std::f64::consts::TAU * hz * n as f64 / SR + phase).sin() as f32
    }

    #[test]
    fn unity_width_preserves_stereo_energy() {
        let mut imager = MultibandImager::new(SR);
        let mut in_energy_l = 0.0f64;
        let mut in_energy_r = 0.0f64;
        let mut out_energy_l = 0.0f64;
        let mut out_energy_r = 0.0f64;
        for n in 0..16_000 {
            let l = 0.4 * sine(60.0, n, 0.0) + 0.3 * sine(800.0, n, 0.4) + 0.3 * sine(6_000.0, n, 1.1);
            let r = 0.4 * sine(60.0, n, 0.7) + 0.3 * sine(800.0, n, 1.9) + 0.3 * sine(6_000.0, n, 2.5);
            let (ol, or) = imager.process_frame(l, r);
            if n >= 4_000 {
                in_energy_l += f64::from(l) * f64::from(l);
                in_energy_r += f64::from(r) * f64::from(r);
                out_energy_l += f64::from(ol) * f64::from(ol);
                out_energy_r += f64::from(or) * f64::from(or);
            }
        }
        let ratio_l = out_energy_l / in_energy_l;
        let ratio_r = out_energy_r / in_energy_r;
        assert!((ratio_l - 1.0).abs() < 0.02, "left energy ratio {ratio_l}");
        assert!((ratio_r - 1.0).abs() < 0.02, "right energy ratio {ratio_r}");
    }

    #[test]
    fn low_width_zero_collapses_sub_100hz_to_mono_while_keeping_4khz_stereo() {
        let mut imager = MultibandImager::new(SR);
        imager.set_params(ImagerParams {
            low_hz: 200.0,
            high_hz: 2_000.0,
            low_width: 0.0,
            mid_width: 1.0,
            high_width: 1.0,
            bass_mono: false,
            bass_mono_hz: 120.0,
        });

        // Sub-100 Hz stereo difference (L = +sine, R = -sine at 60 Hz) should collapse to near zero.
        let mut low_diff_rms = 0.0f64;
        for n in 0..16_000 {
            let s = sine(60.0, n, 0.0);
            let (ol, or) = imager.process_frame(s, -s);
            if n >= 6_000 {
                let d = f64::from(ol - or);
                low_diff_rms += d * d;
            }
        }
        low_diff_rms = (low_diff_rms / 10_000.0).sqrt();
        assert!(low_diff_rms < 0.015, "sub-100 Hz stereo diff should collapse: {low_diff_rms}");

        // 4 kHz stereo difference should remain intact.
        imager.reset();
        let mut high_diff_rms = 0.0f64;
        let mut high_in_diff_rms = 0.0f64;
        for n in 0..16_000 {
            let s = sine(4_000.0, n, 0.0);
            let (ol, or) = imager.process_frame(s, -s);
            if n >= 4_000 {
                let d_out = f64::from(ol - or);
                let d_in = f64::from(2.0 * s);
                high_diff_rms += d_out * d_out;
                high_in_diff_rms += d_in * d_in;
            }
        }
        let ratio = (high_diff_rms / high_in_diff_rms).sqrt();
        assert!((ratio - 1.0).abs() < 0.02, "4 kHz stereo width should stay intact: {ratio}");
    }

    #[test]
    fn bass_mono_folds_low_frequency_stereo_even_with_unity_band_widths() {
        let mut imager = MultibandImager::new(SR);
        imager.set_params(ImagerParams { bass_mono: true, bass_mono_hz: 150.0, ..Default::default() });
        let mut diff_rms = 0.0f64;
        let mut in_diff_rms = 0.0f64;
        for n in 0..16_000 {
            let s = sine(50.0, n, 0.0);
            let (ol, or) = imager.process_frame(s, -s);
            if n >= 6_000 {
                let d = f64::from(ol - or);
                let d_in = f64::from(2.0 * s);
                diff_rms += d * d;
                in_diff_rms += d_in * d_in;
            }
        }
        let ratio = (diff_rms / in_diff_rms).sqrt();
        assert!(ratio < 0.015, "bass mono rejection ratio {ratio}");
    }

    #[test]
    fn correlation_reports_mono_inverted_and_uncorrelated() {
        let mut imager = MultibandImager::new(SR);
        for n in 0..24_000 {
            let s = sine(440.0, n, 0.0);
            imager.process_frame(s, s);
        }
        assert!((imager.correlation() - 1.0).abs() < 0.01, "mono corr: {}", imager.correlation());

        imager.reset();
        for n in 0..24_000 {
            let s = sine(440.0, n, 0.0);
            imager.process_frame(s, -s);
        }
        assert!((imager.correlation() + 1.0).abs() < 0.01, "inverted corr: {}", imager.correlation());

        // Orthogonal sines (sin and cos at same frequency) are uncorrelated (correlation ~ 0).
        imager.reset();
        for n in 0..24_000 {
            let l = sine(440.0, n, 0.0);
            let r = sine(440.0, n, std::f64::consts::FRAC_PI_2);
            imager.process_frame(l, r);
        }
        assert!(imager.correlation().abs() < 0.05, "uncorrelated corr: {}", imager.correlation());
    }

    #[test]
    fn nan_and_inf_inputs_never_panic_or_poison_state() {
        let mut imager = MultibandImager::new(SR);
        imager.set_params(ImagerParams {
            low_hz: f64::NAN,
            high_hz: f64::INFINITY,
            low_width: f32::NAN,
            mid_width: f32::NEG_INFINITY,
            high_width: f32::INFINITY,
            bass_mono: true,
            bass_mono_hz: f64::NAN,
        });
        for (l, r) in [(f32::NAN, 0.5), (f32::INFINITY, f32::NEG_INFINITY), (0.0, f32::NAN), (f32::MAX, -f32::MAX)] {
            let (ol, or) = imager.process_frame(l, r);
            assert!(ol.is_finite() && or.is_finite(), "{ol}, {or}");
            assert!(imager.correlation().is_finite());
        }
        for n in 0..2_000 {
            let s = 0.5 * sine(1_000.0, n, 0.0);
            let (ol, or) = imager.process_frame(s, s);
            assert!(ol.is_finite() && or.is_finite(), "{n}: {ol}, {or}");
        }
        assert!(imager.correlation().is_finite());
    }
}
