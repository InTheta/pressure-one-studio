// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::conformance::{self, test_signal};
use suhina_device_api::{Device, ProcessContext};
use suhina_dsp::gain::db_to_gain_f64;
use suhina_dsp::measurement::Meter;

use super::*;

const RATE: f64 = 48_000.0;
const MODES: [Mode; 4] = [Mode::Compressor, Mode::Eq, Mode::Limiter, Mode::Tape];

/// A processor at 48 kHz with parameters set by id, settled on them.
fn device(mode: Mode, settings: &[(&str, f64)]) -> Processor {
    let mut device = Processor::with_rate(mode, RATE).unwrap();
    for &(id, value) in settings {
        set(&mut device, id, value);
    }
    device.reset();
    device
}

fn set(device: &mut Processor, id: &str, value: f64) {
    let index = device.info().param_index(id).unwrap_or_else(|| panic!("no parameter {id}"));
    device.set_param(index, value);
}

/// `frames` of a sine on both sides, each side times its gain.
fn sine(hz: f64, level: f64, sides: [f64; 2], frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|n| {
            let x = level * (std::f64::consts::TAU * hz * n as f64 / RATE).sin();
            sides.map(|side| (x * side) as f32)
        })
        .collect()
}

fn run(device: &mut Processor, mut audio: Vec<f32>) -> Vec<f32> {
    device.process(&ProcessContext::default(), &mut audio);
    audio
}

fn side(audio: &[f32], side: usize) -> Vec<f64> {
    audio.as_chunks::<2>().0.iter().map(|frame| f64::from(frame[side])).collect()
}

/// Amplitude and phase of `hz` in `signal`, over a whole number of its cycles.
fn tone(signal: &[f64], hz: f64) -> (f64, f64) {
    let (mut re, mut im) = (0.0, 0.0);
    for (n, x) in signal.iter().enumerate() {
        let phase = std::f64::consts::TAU * hz * n as f64 / RATE;
        re += x * phase.sin();
        im += x * phase.cos();
    }
    let scale = 2.0 / signal.len() as f64;
    ((re * scale).hypot(im * scale), im.atan2(re))
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.max(1e-12).log10()
}

/// Gain at `hz` for a sine of peak `level` once settled: the second of two seconds.
fn settled_gain(device: &mut Processor, hz: f64, level: f64) -> f64 {
    let out = side(&run(device, sine(hz, level, [1.0, 1.0], 96_000)), 0);
    db(tone(&out[48_000..], hz).0 / level)
}

fn rms(signal: &[f64]) -> f64 {
    (signal.iter().map(|x| x * x).sum::<f64>() / signal.len() as f64).sqrt()
}

#[test]
fn every_mode_passes_the_device_conformance_checks() {
    for mode in MODES {
        let failures = conformance::check(&|rate| Ok(Box::new(Processor::with_rate(mode, rate)?) as Box<dyn Device>));
        assert!(failures.is_empty(), "{mode:?}: {failures:#?}");
    }
}

#[test]
fn ids_and_names_are_the_agreed_ones() {
    let expected = [
        (&COMPRESSOR, "vintage-compressor", "Vintage Compressor"),
        (&EQ, "vintage-eq", "Vintage EQ"),
        (&LIMITER, "vintage-limiter", "Vintage Limiter"),
        (&TAPE, "vintage-tape", "Vintage Tape"),
    ];
    for (mode, (info, id, name)) in MODES.into_iter().zip(expected) {
        assert_eq!((&*info.id, &*info.name), (id, name));
        assert_eq!(device(mode, &[]).info(), info);
    }
}

/// The input, `latency` frames later, sample for sample.
fn assert_delayed_copy(what: &str, device: &mut Processor) {
    let input = test_signal(8_192);
    let output = run(device, input.clone());
    let late = device.latency() as usize * 2;
    assert!(output[..late].iter().all(|x| *x == 0.0), "{what}: sound before the latency");
    for (n, (x, y)) in input.iter().zip(&output[late..]).enumerate() {
        assert!((x - y).abs() < 1e-6, "{what}: sample {n} is {y}, not {x}");
    }
}

#[test]
fn neutral_settings_pass_an_exact_delayed_copy() {
    assert_delayed_copy("compressor", &mut device(Mode::Compressor, &[("ratio", 1.0), ("color", 0.0)]));
    assert_delayed_copy("eq", &mut device(Mode::Eq, &[]));
}

#[test]
fn fully_dry_is_an_exact_delayed_copy_whatever_else_is_set() {
    let compressor = [("threshold", -40.0), ("color", 1.0), ("makeup", 12.0), ("mix", 0.0)];
    assert_delayed_copy("compressor", &mut device(Mode::Compressor, &compressor));
    let eq = [("lowBoost", 12.0), ("highBoost", 12.0), ("color", 1.0), ("mix", 0.0)];
    assert_delayed_copy("eq", &mut device(Mode::Eq, &eq));
    let tape = [("drive", 18.0), ("headBump", 6.0), ("flutter", 1.0), ("mix", 0.0)];
    assert_delayed_copy("tape", &mut device(Mode::Tape, &tape));
}

#[test]
fn latency_does_not_depend_on_settings() {
    for mode in MODES {
        let mut device = device(mode, &[]);
        let latency = device.latency();
        for (index, param) in device.info().params.clone().iter().enumerate() {
            for value in [param.min, param.max] {
                device.set_param(index, value);
                assert_eq!(device.latency(), latency, "{mode:?} {}", param.id);
            }
        }
    }
}

#[test]
fn compressor_reduction_follows_its_documented_curve() {
    let gain = |level_db: f64| {
        let settings = [("threshold", -24.0), ("ratio", 4.0), ("color", 0.0), ("sidechainHighPass", 20.0)];
        settled_gain(&mut device(Mode::Compressor, &settings), 1_000.0, db_to_gain_f64(level_db))
    };
    assert!(gain(-30.0).abs() < 0.01, "under the threshold: {}", gain(-30.0));
    for level in [-18.0, -12.0, 0.0] {
        let over: f64 = level + 24.0;
        let expected = -0.75 * over * over / (over + 6.0);
        assert!((gain(level) - expected).abs() < 0.3, "at {level} dBFS: {}, expected {expected}", gain(level));
    }
}

#[test]
fn compressor_and_limiter_keep_the_balance_between_sides() {
    for (mode, settings) in
        [(Mode::Compressor, &[("threshold", -40.0), ("color", 0.0)][..]), (Mode::Limiter, &[("drive", 18.0)][..])]
    {
        let out = run(&mut device(mode, settings), sine(1_000.0, 0.8, [1.0, 0.25], 48_000));
        let (left, right) = (side(&out, 0), side(&out, 1));
        assert!(rms(&left[24_000..]) > 0.05, "{mode:?} is near silent");
        for (l, r) in left.iter().zip(&right) {
            assert!((l * 0.25 - r).abs() < 1e-5, "{mode:?}: {l} against {r}");
        }
    }
}

#[test]
fn compressor_side_chain_high_pass_makes_bass_count_less() {
    let gain = |high_pass: f64| {
        let settings = [("threshold", -30.0), ("ratio", 4.0), ("color", 0.0), ("sidechainHighPass", high_pass)];
        settled_gain(&mut device(Mode::Compressor, &settings), 50.0, 0.5)
    };
    assert!(gain(20.0) < -10.0, "{}", gain(20.0));
    assert!(gain(500.0) > -0.5, "{}", gain(500.0));
}

/// Gain left on a quiet tone `after` seconds past a loud one lasting `loud` seconds.
fn recovery(program: f64, loud: f64, after: f64) -> f64 {
    let settings = [("threshold", -30.0), ("ratio", 4.0), ("color", 0.0), ("attack", 0.001), ("program", program)];
    let mut device = device(Mode::Compressor, &settings);
    run(&mut device, sine(1_000.0, 0.8, [1.0, 1.0], (loud * RATE) as usize));
    let quiet = side(&run(&mut device, sine(1_000.0, 0.01, [1.0, 1.0], ((after + 0.1) * RATE) as usize)), 0);
    db(tone(&quiet[(after * RATE) as usize..][..4_800], 1_000.0).0 / 0.01)
}

#[test]
fn program_release_recovers_slower_after_sustained_loudness() {
    let (short, long) = (recovery(1.0, 0.03, 0.8), recovery(1.0, 2.0, 0.8));
    assert!(short > long + 3.0, "after a burst {short} dB, after sustained sound {long} dB");
    let plain = recovery(0.0, 2.0, 0.8);
    assert!(plain > -1.0 && plain > long + 3.0, "without program release {plain} dB, with it {long} dB");
}

#[test]
fn eq_boost_and_attenuation_overlap_into_a_low_mid_dip() {
    let gain = |settings: &[(&str, f64)], hz: f64| settled_gain(&mut device(Mode::Eq, settings), hz, 0.1);
    let boost = [("lowBoost", 8.0)];
    assert!((gain(&boost, 60.0) - 4.0).abs() < 0.1, "{}", gain(&boost, 60.0));
    assert!(gain(&boost, 5_000.0).abs() < 0.1);
    let both = [("lowBoost", 8.0), ("lowCut", 8.0)];
    let (deep, dip, high) = (gain(&both, 10.0), gain(&both, 95.0), gain(&both, 5_000.0));
    assert!(deep.abs() < 0.5 && high.abs() < 0.1, "ends at {deep} and {high} dB");
    assert!(dip < -2.0, "dip of {dip} dB");
}

#[test]
fn eq_highs_boost_at_their_frequency_and_width_widens_them() {
    let gain =
        |width: f64, hz: f64| settled_gain(&mut device(Mode::Eq, &[("highBoost", 9.0), ("highWidth", width)]), hz, 0.1);
    assert!((gain(0.5, 8_000.0) - 9.0).abs() < 0.1, "{}", gain(0.5, 8_000.0));
    assert!(gain(1.0, 4_000.0) > gain(0.0, 4_000.0) + 2.0);
    let cut = |hz: f64| settled_gain(&mut device(Mode::Eq, &[("highCut", 10.0)]), hz, 0.1);
    assert!((cut(10_000.0) + 5.0).abs() < 0.1, "{}", cut(10_000.0));
    assert!(cut(100.0).abs() < 0.1);
}

/// The highest peak between samples: 16 points per sample through a 128-tap windowed sinc,
/// independent of both the limiter's detector and the meter.
fn reference_peak(audio: &[f32]) -> f64 {
    let kernels: Vec<Vec<f64>> = (0..16)
        .map(|step| {
            (0..128)
                .map(|tap| {
                    let d = f64::from(tap) - 63.0 - f64::from(step) / 16.0;
                    let phase = std::f64::consts::PI * d;
                    let sinc = if d.abs() < 1e-12 { 1.0 } else { phase.sin() / phase };
                    sinc * (0.5 + 0.5 * (phase / 64.5).cos())
                })
                .collect()
        })
        .collect();
    let mut peak = 0.0f64;
    for channel in 0..2 {
        for window in side(audio, channel).windows(128) {
            for kernel in &kernels {
                peak = peak.max(window.iter().zip(kernel).map(|(x, k)| x * k).sum::<f64>().abs());
            }
        }
    }
    peak
}

#[test]
fn limiter_holds_the_ceiling_on_a_loudness_meter() {
    for rate in [44_100u32, 48_000] {
        for (ceiling, color) in [(-1.0, 0.0), (-3.0, 1.0)] {
            let mut device = Processor::with_rate(Mode::Limiter, f64::from(rate)).unwrap();
            for (id, value) in [("drive", 18.0), ("ceiling", ceiling), ("release", 0.01), ("color", color)] {
                set(&mut device, id, value);
            }
            device.reset();
            // Noise, bursts of it, and a tone at a quarter of the rate whose peaks fall between
            // samples.
            let mut audio = test_signal(rate as usize);
            for (n, frame) in audio.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let tone = (std::f64::consts::FRAC_PI_2 * n as f64 + std::f64::consts::FRAC_PI_4).sin() as f32;
                match n / 4_000 % 3 {
                    0 => *frame = [tone, tone],
                    1 => *frame = frame.map(|x| x * 0.05),
                    _ => {}
                }
            }
            device.process(&ProcessContext::default(), &mut audio);
            let mut meter = Meter::new(rate).unwrap();
            meter.add(&audio).unwrap();
            let measured = meter.finish().unwrap();
            for (peak, sample) in measured.true_peak.into_iter().zip(measured.peak) {
                assert!(db(f64::from(sample)) <= ceiling + 0.001, "sample peak {sample} at {rate} Hz");
                println!("{rate} Hz, ceiling {ceiling}, color {color}: {:.3} dBTP", db(peak));
                assert!(db(peak) <= ceiling + 0.1, "{} dBTP at {rate} Hz, ceiling {ceiling}", db(peak));
                assert!(db(peak) > ceiling - 3.0, "only {} dBTP at {rate} Hz", db(peak));
            }
        }
    }
}

#[test]
fn limiter_holds_the_ceiling_between_samples_below_the_top_octave_edge() {
    // Noise up to 0.4 of the rate: closer to Nyquist the shared detector reads low (README).
    let taps: Vec<f64> = (-127..=127)
        .map(|n| {
            let phase = std::f64::consts::PI * f64::from(n);
            let sinc = if n == 0 { 0.8 } else { (0.8 * phase).sin() / phase };
            sinc * (0.5 + 0.5 * (phase / 128.0).cos())
        })
        .collect();
    let noise = test_signal(16_384);
    let sides = [0, 1].map(|channel| {
        side(&noise, channel)
            .windows(taps.len())
            .map(|window| window.iter().zip(&taps).map(|(x, k)| x * k).sum::<f64>() as f32)
            .collect::<Vec<f32>>()
    });
    let band: Vec<f32> = sides[0].iter().zip(&sides[1]).flat_map(|(l, r)| [*l, *r]).collect();
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        for color in [0.0, 1.0] {
            let mut device = Processor::with_rate(Mode::Limiter, rate).unwrap();
            for (id, value) in [("drive", 18.0), ("release", 0.01), ("color", color)] {
                set(&mut device, id, value);
            }
            device.reset();
            let peak = db(reference_peak(&run(&mut device, band.clone())));
            println!("{rate} Hz, ceiling -1, color {color}: {peak:.3} dB between samples");
            assert!((-3.0..=-0.5).contains(&peak), "{peak} dB at {rate} Hz with color {color}");
        }
    }
}

#[test]
fn limiter_leaves_sound_well_under_the_ceiling_alone() {
    let mut device = device(Mode::Limiter, &[]);
    let input = sine(997.0, 0.5, [1.0, -1.0], 9_600);
    let output = run(&mut device, input.clone());
    for (x, y) in input.iter().zip(&output[device.latency() as usize * 2..]) {
        assert!((x - y).abs() < 1e-5, "{y} for {x}");
    }
}

#[test]
fn tape_saturates_louder_sound_more_and_drive_raises_distortion() {
    let third = |drive: f64, level: f64| {
        let mut device = device(Mode::Tape, &[("drive", drive), ("bias", 1.0), ("headBump", 0.0)]);
        let out = side(&run(&mut device, sine(1_000.0, level, [1.0, 1.0], 96_000)), 0);
        tone(&out[48_000..], 3_000.0).0 / tone(&out[48_000..], 1_000.0).0
    };
    let (quiet, normal, driven) = (third(0.0, 0.05), third(0.0, 0.5), third(12.0, 0.5));
    println!("third harmonic at -26, -6 and driven -6 dBFS: {:.1}, {:.1}, {:.1} dB", db(quiet), db(normal), db(driven));
    assert!(quiet < 0.001 && normal > 0.003 && driven > 4.0 * normal, "{quiet} {normal} {driven}");
    let mut device = device(Mode::Tape, &[("headBump", 0.0), ("bias", 1.0)]);
    let gain = settled_gain(&mut device, 1_000.0, 0.001) - settled_gain(&mut device, 1_000.0, 2.0);
    assert!(gain > 2.0, "a +6 dBFS tone is only {gain} dB compressed");
}

/// How much of the third harmonic of a slow sine only a loop, not a plain curve, can make.
fn loop_width(bias: f64) -> f64 {
    let settings = [("bias", bias), ("headBump", 0.0)];
    let mut device = device(Mode::Tape, &settings);
    let out = side(&run(&mut device, sine(100.0, 0.4, [1.0, 1.0], 96_000)), 0);
    let settled = &out[48_000..];
    let (fundamental, phase) = tone(settled, 100.0);
    let (third, third_phase) = tone(settled, 300.0);
    // Turn the third harmonic to the fundamental's zero crossing: its cosine part is the memory.
    (third / fundamental * (third_phase - 3.0 * phase).sin()).abs()
}

#[test]
fn tape_has_memory_that_bias_reduces() {
    let (low, high) = (loop_width(0.0), loop_width(1.0));
    println!("out-of-phase third harmonic at no bias and full bias: {:.1}, {:.1} dB", db(low), db(high));
    assert!(low > 0.002, "no loop: {low}");
    assert!(high < 0.1 * low, "full bias keeps {high} of {low}");
}

#[test]
fn tape_speed_moves_the_head_bump_and_the_treble_loss() {
    let gain = |speed: f64, hz: f64| {
        settled_gain(&mut device(Mode::Tape, &[("speed", speed), ("headBump", 6.0), ("bias", 1.0)]), hz, 0.01)
    };
    let around = |speed: f64, hz: f64| gain(speed, hz) - gain(speed, 1_000.0);
    assert!((around(0.0, 28.0) - 6.0).abs() < 0.3, "{}", around(0.0, 28.0));
    assert!((around(2.0, 110.0) - 6.0).abs() < 0.3, "{}", around(2.0, 110.0));
    assert!(around(0.0, 110.0) < 2.0 && around(2.0, 28.0) < 2.0);
    let losses = [0.0, 1.0, 2.0].map(|speed| around(speed, 15_000.0));
    assert!(losses[0] < losses[1] - 2.0 && losses[1] < losses[2] - 1.0, "{losses:?}");
}

#[test]
fn flutter_wavers_the_pitch_and_is_off_by_default() {
    let deviation = |flutter: f64| {
        let mut device = device(Mode::Tape, &[("flutter", flutter)]);
        let out = side(&run(&mut device, sine(1_000.0, 0.1, [1.0, 1.0], 144_000)), 0);
        // Phase of the tone every 10 ms, and from it the largest change of speed.
        let phases: Vec<f64> = out[4_800..].as_chunks::<480>().0.iter().map(|part| tone(part, 1_000.0).1).collect();
        phases
            .windows(2)
            .map(|pair| {
                let turn = (pair[1] - pair[0]) / std::f64::consts::TAU;
                (turn - turn.round()).abs() / 10.0
            })
            .fold(0.0, f64::max)
    };
    let (off, on) = (deviation(0.0), deviation(1.0));
    println!("largest speed change with flutter off and full: {off:.6}, {on:.6}");
    assert!(off < 1e-6, "{off}");
    assert!((0.001..0.0024).contains(&on), "{on}");
}

#[test]
fn color_adds_harmonics_but_little_aliasing() {
    for mode in [Mode::Compressor, Mode::Eq, Mode::Limiter] {
        let settings: &[(&str, f64)] = match mode {
            Mode::Compressor => &[("ratio", 1.0), ("color", 1.0)],
            _ => &[("color", 1.0)],
        };
        let out = side(&run(&mut device(mode, settings), sine(1_000.0, 0.5, [1.0, 1.0], 96_000)), 0);
        let (first, second) = (tone(&out[48_000..], 1_000.0).0, tone(&out[48_000..], 2_000.0).0);
        assert!(second / first > 0.01, "{mode:?}: second harmonic {}", second / first);
        assert!(out[48_000..].iter().sum::<f64>().abs() / 48_000.0 < 1e-3, "{mode:?} leaves an offset");
    }
    // The third harmonic of 15 kHz is 45 kHz, which would fold to 3 kHz.
    let settings = [("ratio", 1.0), ("color", 1.0)];
    let out = side(&run(&mut device(Mode::Compressor, &settings), sine(15_000.0, 0.5, [1.0, 1.0], 96_000)), 0);
    let alias = tone(&out[48_000..], 3_000.0).0 / tone(&out[48_000..], 15_000.0).0;
    let naive: Vec<f64> = side(&sine(15_000.0, 0.5, [1.0, 1.0], 48_000), 0)
        .into_iter()
        .map(|x| x + shared::transformer(x, 1.0))
        .collect();
    let folded = tone(&naive, 3_000.0).0 / tone(&naive, 15_000.0).0;
    println!("15 kHz folded to 3 kHz: {:.1} dB, {:.1} dB without oversampling", db(alias), db(folded));
    assert!(alias < 0.03 * folded, "{alias} against {folded}");
}

#[test]
fn moving_controls_does_not_click() {
    // A click is a step far beyond the tone's own largest one.
    for mode in MODES {
        let params = device(mode, &[]).info().params.clone();
        for param in params.iter() {
            for (from, to) in [(param.min, param.max), (param.max, param.min)] {
                let mut device = device(mode, &[(&*param.id, from)]);
                let level = 0.05;
                let largest = |audio: &[f32]| {
                    let audio = side(audio, 0);
                    audio.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f64::max)
                };
                run(&mut device, sine(100.0, level, [1.0, 1.0], 48_000));
                let before = largest(&run(&mut device, sine(100.0, level, [1.0, 1.0], 4_800)));
                set(&mut device, &param.id, to);
                let during = largest(&run(&mut device, sine(100.0, level, [1.0, 1.0], 4_800)));
                run(&mut device, sine(100.0, level, [1.0, 1.0], 48_000));
                let after = largest(&run(&mut device, sine(100.0, level, [1.0, 1.0], 4_800)));
                let limit = 3.0 * before.max(after) + 2e-3 * level;
                assert!(during < limit, "{mode:?} {} {from} to {to}: {during}, limit {limit}", param.id);
            }
        }
    }
}
