// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn make(resonance: f64) -> VintageFilter {
    let mut filter = VintageFilter::with_rate(48_000.0).unwrap();
    filter.set_param(0, 1000.0);
    filter.set_param(1, resonance);
    filter.reset();
    filter
}

fn level(hz: f64, resonance: f64) -> f64 {
    let mut filter = make(resonance);
    let mut audio = vec![0.0; 48_000];
    for (i, pair) in audio.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        pair[0] = (0.001 * (std::f64::consts::TAU * hz * i as f64 / 48000.0).sin()) as f32;
    }
    filter.process(&ProcessContext::default(), &mut audio);
    assert!(audio.as_chunks::<2>().0.iter().all(|p| p[1] == 0.0));
    let power = audio[24000..].iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
    10.0 * (power / 0.006).log10()
}

#[test]
fn four_pole_rolloff_and_resonance() {
    assert!(level(50.0, 0.0).abs() < 0.1);
    assert!((level(1000.0, 0.0) + 12.04).abs() < 0.1);
    let slope = level(4000.0, 0.0) - level(8000.0, 0.0);
    assert!((23.0..28.0).contains(&slope), "{slope}");
    assert!(level(1000.0, 0.92) > 0.0);
}

#[test]
fn sweeps_are_independent_of_block_boundaries() {
    let mut a = make(0.5);
    let mut b = make(0.5);
    let ctx = ProcessContext::default();
    for i in 0..48 {
        let mut x = [0.2; 512];
        let mut y = x;
        for f in [&mut a, &mut b] {
            f.set_param(0, 20.0 * 2.0_f64.powf(f64::from(i) / 5.0));
            f.set_param(1, f64::from(i) / 48.0);
            f.set_param(2, f64::from(i) / 2.0);
        }
        a.process(&ctx, &mut x);
        for chunk in y.chunks_mut(14) {
            b.process(&ctx, chunk);
        }
        assert_eq!(x, y);
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 4.0));
    }
}

#[test]
fn extreme_rates_drive_and_feedback_stay_finite_and_reset_clears_memory() {
    let ctx = ProcessContext::default();
    for rate in [44100.0, 48000.0, 96000.0, 192000.0] {
        let mut f = make(1.0);
        f.set_param(0, 20000.0);
        f.set_param(2, 24.0);
        f.prepare(rate).unwrap();
        let mut input = [0.0; 4096];
        input[..6].copy_from_slice(&[f32::INFINITY, f32::NAN, f32::MAX, -f32::MAX, 1.0, -1.0]);
        f.process(&ctx, &mut input);
        assert!(input.iter().all(|v| v.is_finite() && v.abs() < 4.0));
        f.reset();
        let mut silence = [0.0; 256];
        f.process(&ctx, &mut silence);
        assert_eq!(silence, [0.0; 256]);
    }
}

#[test]
fn dry_path_is_exact_and_parameter_access_is_safe() {
    let mut f = make(1.0);
    f.set_param(3, 0.0);
    f.set_param(usize::MAX, 0.0);
    assert_eq!(f.param(usize::MAX), None);
    f.reset();
    let mut data = [0.3, -0.3, 0.5, 0.0, 0.7];
    let expected = data;
    f.process(&ProcessContext::default(), &mut data);
    assert_eq!(data, expected);
}
