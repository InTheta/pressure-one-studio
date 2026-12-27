// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::conformance;

const MODES: [Mode; 3] = [Mode::Match, Mode::Clarity, Mode::Balance];

fn tones(low: f32, high: f32) -> Vec<f32> {
    (0..24000)
        .flat_map(|n| {
            let t = std::f64::consts::TAU * f64::from(n) / 48000.0;
            [low * (250.0 * t).sin() as f32, high * (3200.0 * t).sin() as f32]
        })
        .collect()
}

fn render(mode: Mode, input: &[f32], key: &[f32], shape: f64) -> Vec<f32> {
    let mut p = Processor::with_rate(mode, 48000.0).unwrap();
    p.set_param(0, 1.0);
    p.set_param(3, shape);
    let mut out = input.to_vec();
    p.process_keyed(&ProcessContext::default(), key, &mut out);
    out
}

// Measure simultaneous tones independently, one on each channel.
fn ratio(audio: &[f32]) -> f64 {
    let [mut low, mut high] = [0.0, 0.0];
    for &[l, r] in audio[24000..].as_chunks::<2>().0 {
        low += f64::from(l).powi(2);
        high += f64::from(r).powi(2);
    }
    10.0 * (high / low).log10()
}

#[test]
fn sdk_contract() {
    for mode in MODES {
        let failures = conformance::check(&|rate| Ok(Box::new(Processor::with_rate(mode, rate)?)));
        assert!(failures.is_empty(), "{failures:?}");
    }
}

#[test]
fn match_follows_reference_shape_in_both_directions_independent_of_level() {
    let input = tones(0.2, 0.2);
    let bright = render(Mode::Match, &input, &tones(0.1, 0.4), 0.0);
    let dark = render(Mode::Match, &input, &tones(0.4, 0.1), 0.0);
    assert!(ratio(&bright) > 3.0 && ratio(&dark) < -3.0);
    assert_eq!(bright, render(Mode::Match, &input, &tones(0.025, 0.1), 0.0));
    assert_eq!(input, render(Mode::Match, &input, &tones(0.1, 0.1), 0.0));
    assert!(ratio(&render(Mode::Match, &input, &input, 3.0)) > 1.0);
}

#[test]
fn key_cannot_leak_and_disconnection_releases_to_dry() {
    let input = tones(0.2, 0.2);
    let silence = vec![0.0; input.len()];
    assert_eq!(silence, render(Mode::Match, &silence, &input, 0.0));
    assert_eq!(input, render(Mode::Match, &input, &silence, 0.0));
    assert_eq!(input, render(Mode::Match, &input, &[], 0.0));
    let mut p = Processor::with_rate(Mode::Match, 48000.0).unwrap();
    let mut out = input.clone();
    p.process_keyed(&ProcessContext::default(), &tones(0.4, 0.1), &mut out);
    assert_ne!(out, input);
    out.copy_from_slice(&input);
    p.process(&ProcessContext::default(), &mut out);
    assert_eq!(out[256..], input[256..]);
}

#[test]
fn clarity_only_corrects_excess_low_mids() {
    let muddy = tones(0.4, 0.08);
    let bright = tones(0.08, 0.4);
    assert!(ratio(&render(Mode::Clarity, &muddy, &[], 2.0)) > ratio(&muddy) + 2.0);
    assert_eq!(bright, render(Mode::Clarity, &bright, &[], 2.0));
    let mild = tones(0.3, 0.2);
    assert_eq!(mild, render(Mode::Clarity, &mild, &[], 12.0));
    assert_ne!(mild, render(Mode::Clarity, &mild, &[], -6.0));
}

#[test]
fn balance_adapts_to_either_extreme_and_follows_tilt() {
    for input in [tones(0.4, 0.08), tones(0.08, 0.4)] {
        assert!(ratio(&render(Mode::Balance, &input, &[], 0.0)).abs() < ratio(&input).abs() - 2.0);
    }
    let input = tones(0.2, 0.2);
    assert!(ratio(&render(Mode::Balance, &input, &[], 3.0)) > ratio(&render(Mode::Balance, &input, &[], -3.0)) + 2.0);
}

#[test]
fn keyed_render_is_invariant_to_block_size_and_prepare_clears_history() {
    let input = tones(0.3, 0.1);
    let key = tones(0.1, 0.3);
    for mode in MODES {
        let mut p = Processor::with_rate(mode, 8000.0).unwrap();
        p.process_keyed(&ProcessContext::default(), &key, &mut input.clone());
        p.set_param(0, 1.0);
        p.set_param(3, 0.0);
        p.prepare(48000.0).unwrap();
        let mut out = input.clone();
        for (chunk, reference) in out.chunks_mut(74).zip(key.chunks(74)) {
            p.process_keyed(&ProcessContext::default(), reference, chunk);
        }
        assert_eq!(out, render(mode, &input, &key, 0.0));
        for index in [0, 1] {
            p.set_param(index, 0.0);
            p.reset();
            let mut dry = input.clone();
            p.process_keyed(&ProcessContext::default(), &key, &mut dry);
            assert_eq!(dry, input);
            p.set_param(index, 1.0);
        }
    }
}

#[test]
fn hostile_samples_short_key_and_odd_tail() {
    for mode in MODES {
        let mut p = Processor::with_rate(mode, 384000.0).unwrap();
        let mut out = [f32::MAX, f32::NAN, f32::MIN, f32::INFINITY].repeat(100);
        out.push(0.125);
        p.set_param(usize::MAX, f64::NAN);
        p.process_keyed(&ProcessContext::default(), &[f32::NAN, 1.0, 0.0], &mut out);
        assert!(out.iter().all(|x| x.is_finite()));
        assert_eq!(out.last(), Some(&0.125));
    }
}

#[test]
fn response_controls_relearning_and_amount_automation_returns_to_dry() {
    let input = tones(0.2, 0.2);
    let run = |response| {
        let mut p = Processor::with_rate(Mode::Match, 48000.0).unwrap();
        p.set_param(2, response);
        let mut out = input.clone();
        p.process_keyed(&ProcessContext::default(), &tones(0.4, 0.1), &mut out);
        out.copy_from_slice(&input);
        let bright = tones(0.1, 0.4);
        p.process_keyed(&ProcessContext::default(), &bright, &mut out);
        let measured = ratio(&out);
        p.set_param(0, 0.0);
        out.copy_from_slice(&input);
        p.process_keyed(&ProcessContext::default(), &bright, &mut out);
        assert_eq!(out[256..], input[256..]);
        measured
    };
    assert!(run(0.03) > run(2.0) + 1.0);
}

#[test]
fn a_short_reference_pause_preserves_the_learned_tone() {
    let mut p = Processor::with_rate(Mode::Match, 48000.0).unwrap();
    let mut out = tones(0.1, 0.4);
    let ctx = ProcessContext::default();
    p.process_keyed(&ctx, &tones(0.4, 0.1), &mut out);
    let correction = |p: &Processor| p.gains.iter().map(|g| g.target().abs()).fold(0.0_f32, f32::max);
    let before = correction(&p);
    assert!(before > 0.1);
    p.process_keyed(&ctx, &[0.0; 256], &mut out[..256]);
    assert!(correction(&p) > before * 0.95);
    let silence = vec![0.0; out.len()];
    p.process_keyed(&ctx, &silence, &mut out);
    assert!(correction(&p) < before * 0.3);
}
