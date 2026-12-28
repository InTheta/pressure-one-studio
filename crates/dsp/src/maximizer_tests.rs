// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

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
