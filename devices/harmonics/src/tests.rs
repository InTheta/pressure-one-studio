// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::f64::consts::TAU;

fn device(mode: Mode) -> Processor {
    Processor::with_rate(mode, 48000.0).unwrap()
}

fn run(d: &mut Processor, samples: &mut [f32]) {
    d.process(&ProcessContext::default(), samples);
}

fn tone(hz: f64) -> Vec<f32> {
    (0..9600).flat_map(|i| [(0.5 * (TAU * hz * i as f64 / 48000.0).sin()) as f32, 0.0]).collect()
}

fn third(hz: f64, band: usize, drive: f64) -> f64 {
    let mut d = device(Mode::Exciter);
    for i in 0..3 {
        d.set_param(i, if i == band { 1.0 } else { 0.0 });
    }
    d.set_param(3, drive);
    d.reset();
    let mut samples = tone(hz);
    run(&mut d, &mut samples);
    assert!(samples.iter().skip(1).step_by(2).all(|&v| v == 0.0));
    // Last 100 ms contain an integer number of cycles for every test tone.
    let mut re = 0.0;
    let mut im = 0.0;
    for (i, &v) in samples[9600..].iter().step_by(2).enumerate() {
        let phase = TAU * 3.0 * hz * i as f64 / 48000.0;
        re += v as f64 * phase.cos();
        im += v as f64 * phase.sin();
    }
    re.hypot(im) / 2400.0
}

#[test]
fn bands_prefer_their_own_tones_and_drive_adds_harmonics() {
    for (i, hz) in [50.0, 800.0, 6000.0].into_iter().enumerate() {
        let levels = [0, 1, 2].map(|b| third(hz, b, 12.0));
        println!("{hz} Hz third harmonic amplitudes {levels:?}");
        assert!(levels[i] > 0.02);
        assert!(levels[i] > 2.0 * third(hz, i, 0.0));
        for (b, level) in levels.into_iter().enumerate() {
            if b != i {
                assert!(levels[i] > 2.0 * level);
            }
        }
    }
}

#[test]
fn linked_onset_is_bounded_and_settles_to_unity() {
    let mut d = device(Mode::Unlimiter);
    d.set_param(0, 6.0);
    d.reset();
    let mut samples = [0.125, -0.5].repeat(12000);
    run(&mut d, &mut samples);
    assert!(samples[0] > 0.248);
    for pair in samples.as_chunks::<2>().0 {
        assert_eq!(pair[1], -4.0 * pair[0]);
        assert!((0.125..=0.24941).contains(&pair[0]));
    }
    assert!((samples[23998] - 0.125).abs() < 1e-6);
}

#[test]
fn floor_attack_and_release_shape_the_detector() {
    let render = |floor, attack, release| {
        let mut d = device(Mode::Unlimiter);
        d.set_param(1, floor);
        d.set_param(2, attack);
        d.set_param(3, release);
        d.reset();
        let mut block = vec![0.1; 1920];
        run(&mut d, &mut block);
        run(&mut d, &mut [0.0; 9600]);
        let mut hit = [0.1; 2];
        run(&mut d, &mut hit);
        (block[0], block[1918], hit[0])
    };
    let baseline = render(-60.0, 0.01, 0.01);
    assert!(baseline.0 > render(0.0, 0.01, 0.01).0);
    assert!(baseline.1 < render(-60.0, 0.05, 0.01).1);
    assert!(baseline.2 > render(-60.0, 0.01, 1.0).2);
}

#[test]
fn dry_and_neutral_are_exact() {
    for mode in [Mode::Exciter, Mode::Unlimiter] {
        let mut d = device(mode);
        for indices in [&[4][..], &[0, 1, 2][..]] {
            d.set_param(4, 1.0);
            for &i in indices {
                d.set_param(i, 0.0);
            }
            d.reset();
            let original = tone(640.0);
            let mut out = original.clone();
            run(&mut d, &mut out);
            assert_eq!(out, original);
        }
    }
}

#[test]
fn automation_is_independent_of_blocks_and_reset_replays() {
    for mode in [Mode::Exciter, Mode::Unlimiter] {
        let mut d = device(mode);
        let render = |d: &mut Processor, size| {
            d.set_param(4, 0.0);
            d.reset();
            d.set_param(4, 1.0);
            let mut block = tone(450.0);
            for chunk in block.chunks_mut(size) {
                run(d, chunk);
            }
            assert_ne!(block, tone(450.0));
            block
        };
        assert_eq!(render(&mut d, 34), render(&mut d, 19200));
    }
}

#[test]
fn invalid_inputs_and_rate_changes() {
    for mode in [Mode::Exciter, Mode::Unlimiter] {
        let mut d = device(mode);
        assert!(d.prepare(f64::NAN).is_err());
        d.set_param(usize::MAX, 5.0);
        assert_eq!(d.param(5), None);
        d.set_param(4, 0.75);
        for rate in [8000.0, 44100.0, 384000.0] {
            d.prepare(rate).unwrap();
            assert_eq!(d.param(4), Some(0.75));
            let mut data = [f32::NAN, f32::INFINITY, f32::MAX, f32::MIN, 1.0, -1.0, 7.0];
            run(&mut d, &mut data);
            assert!(data.iter().all(|v| v.is_finite()));
            assert_eq!(data[6], 7.0);
            d.reset();
            let mut silence = [0.0; 128];
            run(&mut d, &mut silence);
            assert_eq!(silence, [0.0; 128]);
        }
    }
}

#[test]
fn steady_tones_are_not_given_constant_makeup_gain() {
    for hz in [50.0, 1000.0] {
        let mut d = Processor::with_rate(Mode::Unlimiter, 48000.0).unwrap();
        d.set_param(0, 12.0);
        d.set_param(2, 0.1);
        d.set_param(3, 0.01);
        d.reset();
        let input: Vec<_> = (0..72000)
            .flat_map(|n| [0.5 * (n as f64 * hz * std::f64::consts::TAU / 48000.0).sin() as f32; 2])
            .collect();
        let mut output = input.clone();
        run(&mut d, &mut output);
        assert!(output.iter().zip(&input).skip(120000).all(|(a, b)| (a - b).abs() < 0.0001), "{hz} Hz");
    }
}
