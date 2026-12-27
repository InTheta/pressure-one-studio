// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

suhina_device_api::conformance_test!(AirLift::with_rate);

const RATE: f64 = 8000.0;
const LAT: usize = 6112;

fn impulse(mode: usize, tempo: f64, frames: usize) -> Vec<f32> {
    let mut fx = AirLift::with_rate(RATE).unwrap();
    assert_eq!(fx.latency() as usize, LAT);
    fx.set_param(param::EFFECT, mode as f64);
    let mut audio = vec![0.0; frames * 2];
    audio[..2].copy_from_slice(&[1.0, 1.0]);
    for block in audio.chunks_mut(254) {
        fx.process(&ProcessContext { tempo, ..Default::default() }, block);
    }
    audio
}

#[test]
fn seeded_rooms_match_direct_convolution() {
    // Direct time-domain convolution of a unit impulse through the two
    // one-poles and seeded IR, independent of FFT partitioning.
    let reverse = impulse(0, 120.0, LAT);
    let halo = impulse(1, 120.0, LAT + 5600);
    assert!(reverse[..2 * BLOCK].iter().all(|&v| v == 0.0));
    assert!(halo[..2 * LAT].iter().all(|&v| v == 0.0));
    for (i, l, r, hl, hr) in [
        (31, 0.000033618, 0.000097928, 0.01027487, 0.02041831),
        (511, 0.000463626, -0.000316137, -0.000021891, -0.01032135),
        (1024, 0.000204010, 0.000400626, -0.002761888, -0.008798872),
        (2753, 0.00218173, 0.001462706, 0.001436508, 0.002623497),
        (5350, 0.01424248, 0.01132316, -0.000062008, 0.000182491),
        (5577, 0.01230289, -0.006591716, 0.000007575, 0.000032054),
    ] {
        for (out, offset, want) in [(&reverse, BLOCK, [l, r]), (&halo, LAT, [hl, hr])] {
            for k in 0..2 {
                let got = out[2 * (offset + i) + k];
                assert!((got - want[k]).abs() < 1e-7, "{i} channel {k}: {got} vs {}", want[k]);
            }
        }
    }
}

#[test]
fn echoes_cross_channels_follow_tempo_and_wrap() {
    for tempo in [40.0, 123.4, 400.0] {
        let delay = (RATE * 45.0 / tempo).round() as usize;
        for (mode, step, taps) in [
            (2, delay, &[[0.88_f64, 0.56], [0.24, 0.56], [0.23, 0.23]][..]),
            (3, delay / 3, &[[0.78, 0.78], [0.53, 0.53], [0.30, 0.30], [0.19, 0.19]][..]),
        ] {
            let mut fx = AirLift::with_rate(RATE).unwrap();
            fx.set_param(param::EFFECT, mode as f64);
            let mut audio = vec![0.0; 2 * (LAT + step * taps.len() + 5)];
            audio[0] = 0.5;
            audio[1] = -1.0;
            fx.process(&ProcessContext { tempo, ..Default::default() }, &mut audio);
            let mut expected = vec![0.0; audio.len()];
            expected[2 * LAT..2 * LAT + 2].copy_from_slice(&[0.5, -1.0]);
            for (n, [left, right]) in taps.iter().enumerate() {
                let at = 2 * (LAT + step * (n + 1));
                expected[at] = (0.34 * (-*left).tanh()) as f32;
                expected[at + 1] = (0.34 * (0.5_f64 * right).tanh()) as f32;
            }
            assert!(audio.iter().zip(expected).all(|(x, y)| (x - y).abs() < 1e-7));
        }
    }
}

#[test]
fn automation_preserves_history_and_fades_to_aligned_bypass() {
    let mut fx = AirLift::with_rate(RATE).unwrap();
    let ctx = ProcessContext::default();
    fx.set_param(param::EFFECT, 2.0);
    let mut audio = vec![0.0; 2 * (LAT + 1000)];
    audio[0] = 1.0;
    fx.process(&ctx, &mut audio);
    assert_eq!(audio[2 * LAT], 1.0);
    fx.set_param(param::EFFECT, 3.0);
    fx.set_param(param::AMOUNT, 1.0);
    let mut first = [0.0; 2];
    fx.process(&ctx, &mut first);
    let step = 1.0 - (-1.0_f64 / 48.0).exp();
    let want = (0.34 + 0.66 * step) * (0.78 * step).tanh();
    assert!((f64::from(first[1]) - want).abs() < 1e-7);
    fx.set_param(param::BYPASS, 1.0);
    let mut rest = vec![0.0; 4000];
    fx.process(&ctx, &mut rest);
    assert!(rest.iter().all(|x| x.abs() < 1e-7));
    fx.reset();
    let mut bypass = suhina_device_api::conformance::test_signal(2 * LAT);
    let original = bypass.clone();
    fx.process(&ctx, &mut bypass);
    assert!(bypass[..2 * LAT].iter().all(|&x| x == 0.0));
    assert_eq!(bypass[2 * LAT..], original[..2 * LAT]);
}

#[test]
fn a_full_room_tail_survives_block_splits_and_resets_cleanly() {
    let mut fx = AirLift::with_rate(RATE).unwrap();
    let ctx = ProcessContext::default();
    let render = |fx: &mut AirLift, size| {
        let mut audio = suhina_device_api::conformance::test_signal(40_000);
        for (section, mode) in audio.chunks_mut(20_000).zip([0.0, 1.0, 2.0, 3.0]) {
            fx.set_param(param::EFFECT, mode);
            for block in section.chunks_mut(size) {
                fx.process(&ctx, block);
            }
        }
        audio
    };
    let reference = render(&mut fx, 20_000);
    fx.reset();
    let split = render(&mut fx, 74);
    assert!(reference.iter().zip(split).all(|(a, b)| (a - b).abs() < 1e-6));
}

#[test]
fn settled_bypass_and_zero_amount_null_exactly_without_losing_the_tail() {
    for (parameter, muted, active) in [(param::BYPASS, 1.0, 0.0), (param::AMOUNT, 0.0, 1.0)] {
        let mut fx = AirLift::with_rate(RATE).unwrap();
        let ctx = ProcessContext::default();
        fx.set_param(param::EFFECT, 2.0);
        fx.set_param(param::AMOUNT, 1.0);
        // At 120 BPM the first Throw repeat is 3000 frames after the dry hit.
        let mut start = vec![0.0; 2 * (LAT + 1800)];
        start[0] = 1.0;
        fx.process(&ctx, &mut start);
        assert_eq!(start[2 * LAT], 1.0);
        fx.set_param(parameter, muted);
        let mut first = vec![0.0; 2 * 1201];
        fx.process(&ctx, &mut first);
        assert_eq!(first[2401], 0.0, "muted parameter {parameter} leaked a repeat");
        fx.set_param(parameter, active);
        let mut rest = vec![0.0; 2 * 7000];
        fx.process(&ctx, &mut rest);
        assert_eq!(fx.latency() as usize, LAT);
        assert!((rest[2 * 2999 + 1] - 0.56_f32.tanh()).abs() < 1e-7);
        assert!((rest[2 * 5999 + 1] - 0.23_f32.tanh()).abs() < 1e-7);
        assert!(rest[2 * 6000..].iter().all(|&x| x == 0.0));
    }
}

#[test]
fn switching_from_throw_to_halo_stops_cross_channel_repeats() {
    let mut fx = AirLift::new();
    let ctx = ProcessContext::default();
    fx.set_param(param::EFFECT, 2.0);
    let latency = fx.latency() as usize;
    let mut start = vec![0.0; 2 * (latency + 1)];
    start[0] = 1.0;
    fx.process(&ctx, &mut start);
    fx.set_param(param::EFFECT, 1.0);
    let mut tail = vec![0.0; 2 * 56_000];
    for block in tail.chunks_mut(514) {
        fx.process(&ctx, block);
    }
    assert!(tail.iter().all(|v| v.is_finite()));
    assert!(tail.iter().step_by(2).any(|v| v.abs() > 1e-4));
    assert!(tail.iter().skip(1).step_by(2).all(|&v| v == 0.0));
    assert!(tail[2 * 36_000..].iter().all(|v| v.abs() < 1e-7));
}

#[test]
fn repeated_presets_keep_tails_finite_and_reset_clears_every_path() {
    let mut fx = AirLift::with_rate(RATE).unwrap();
    let ctx = ProcessContext { tempo: 40.0, ..Default::default() };
    // Rise, Haze, Bounce and Scatter. Change while each previous fade is still active.
    let recall = |device: &mut AirLift, i: usize| {
        device.set_param(param::EFFECT, (i % 4) as f64);
        device.set_param(param::AMOUNT, [0.34, 0.21, 0.46, 0.30][i % 4]);
    };
    let mut signal = suhina_device_api::conformance::test_signal(17_023);
    for (i, block) in signal.chunks_mut(2 * 137).enumerate() {
        recall(&mut fx, i);
        fx.process(&ctx, block);
    }
    assert!(signal.iter().all(|x| x.is_finite() && x.abs() < 2.0));
    assert!(signal[2 * LAT..].iter().any(|x| x.abs() > 0.1));
    let mut tail = vec![0.0; 2 * 5003];
    fx.process(&ctx, &mut tail);
    assert!(tail.iter().any(|x| x.abs() > 0.01));
    for room in &fx.rooms {
        assert_eq!((room.low, room.high), (0.0, 0.0));
    }

    // Reset off a partition boundary with long echoes still pending.
    fx.reset();
    assert_eq!(fx.param(param::AMOUNT), Some(0.34));
    let mut silence = vec![0.0; 2 * (LAT + 3 * 9000 + BLOCK)];
    for (i, block) in silence.chunks_mut(2 * 193).enumerate() {
        recall(&mut fx, i);
        fx.process(&ctx, block);
    }
    assert!(silence.iter().all(|&x| x == 0.0));
}
