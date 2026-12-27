// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const MODES: [Mode; 4] = [Mode::Gate, Mode::Bass, Mode::DeEsser, Mode::Punch];

fn gain(mode: Mode, hz: f64) -> f64 {
    let mut device = Processor::new(mode, 48000.0).unwrap();
    device.set_param(0, -24.0);
    device.set_param(1, 12.0);
    device.reset();
    let mut audio = vec![0.0; 48000];
    for (i, frame) in audio.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        frame[0] = (0.8 * (std::f64::consts::TAU * hz * i as f64 / 48000.0).sin()) as f32;
    }
    device.process(&ProcessContext::default(), &mut audio);
    assert!(audio.as_chunks::<2>().0.iter().all(|p| p[1] == 0.0));
    let power = audio[24000..].iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
    10.0 * (power / (12000.0 * 0.32)).log10()
}

#[test]
fn de_esser_controls_sibilance_and_leaves_low_tones_alone() {
    assert!(gain(Mode::DeEsser, 6500.0) < -8.0);
    assert!(gain(Mode::DeEsser, 200.0).abs() < 0.05);
}

#[test]
fn bass_control_reduces_low_energy_without_cutting_treble() {
    assert!(gain(Mode::Bass, 50.0) < -4.0);
    assert!(gain(Mode::Bass, 6000.0).abs() < 0.05);
}

#[test]
fn linked_gate_holds_across_zero_crossings_then_releases() {
    let mut g = Processor::new(Mode::Gate, 48000.0).unwrap();
    let ctx = ProcessContext::default();
    let mut audio = [0.0001; 4800];
    g.process(&ctx, &mut audio);
    assert!(audio[0] < 0.000001);
    for f in audio.as_chunks_mut::<2>().0 {
        f[0] = 0.25;
        f[1] = 0.0001;
    }
    g.process(&ctx, &mut audio);
    assert!((audio[4799] - 0.0001).abs() < 0.000001);
    let mut decay = vec![0.0001; 96000];
    g.process(&ctx, &mut decay);
    assert!(decay[2000] > 0.000099);
    assert!(decay[95999] < 0.000001);
}

#[test]
fn transient_gain_settles_back_to_unity() {
    let mut p = Processor::new(Mode::Punch, 48000.0).unwrap();
    let mut step = vec![0.2; 48000];
    p.process(&ProcessContext::default(), &mut step);
    assert!(step[100] > 0.26);
    assert!((step[47999] - 0.2).abs() < 0.0001);
}

#[test]
fn dry_signal_and_reset_are_exact_at_multiple_rates() {
    for mode in MODES {
        let mut p = Processor::new(mode, 44100.0).unwrap();
        for rate in [44100.0, 48000.0, 96000.0, 192000.0] {
            p.set_param(5, 0.0);
            p.prepare(rate).unwrap();
            let mut x = [-0.2, 0.3, 0.5, 0.0, 0.7];
            let original = x;
            p.process(&ProcessContext::default(), &mut x);
            assert_eq!(x, original);
            p.set_param(5, 1.0);
            p.set_param(usize::MAX, 10.0);
            p.reset();
            let mut loud = [f32::MAX, f32::INFINITY, f32::NAN, -f32::MAX];
            p.process(&ProcessContext::default(), &mut loud);
            assert!(loud.iter().all(|v| v.is_finite()));
            p.reset();
            let mut silence = [0.0; 128];
            p.process(&ProcessContext::default(), &mut silence);
            assert_eq!(silence, [0.0; 128]);
        }
    }
}

#[test]
fn automation_is_invariant_to_buffer_partition() {
    for mode in MODES {
        let mut a = Processor::new(mode, 48000.0).unwrap();
        let mut b = Processor::new(mode, 48000.0).unwrap();
        for value in [0.2, 0.8, 0.0, 1.0] {
            let mut input = [0.15; 2048];
            let mut copy = input;
            a.set_param(5, value);
            b.set_param(5, value);
            a.process(&ProcessContext::default(), &mut input);
            for block in copy.chunks_mut(22) {
                b.process(&ProcessContext::default(), block);
            }
            assert_eq!(input, copy);
        }
    }
}

#[test]
fn default_gate_preserves_the_leading_edge_at_high_sample_rates() {
    for rate in [44100.0, 48000.0, 96000.0, 192000.0] {
        let mut gate = Processor::new(Mode::Gate, rate).unwrap();
        let mut frame = [1.0, 0.0];
        gate.process(&ProcessContext::default(), &mut frame);
        assert!(frame[0] > 0.01, "first sample at {rate} Hz was {}", frame[0]);
        assert_eq!(frame[1], 0.0);
    }
}
