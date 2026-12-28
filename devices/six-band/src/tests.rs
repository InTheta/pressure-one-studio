// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::f64::consts::TAU;

use suhina_device_api::conformance::test_signal;

use super::*;

const SR: f64 = 48_000.0;
/// Frames that hold whole periods of every tone here (multiples of 10 Hz).
const WINDOW: usize = 4_800;

suhina_device_api::conformance_test!(SixBand::with_rate);

fn device(settings: &[(usize, f64)]) -> SixBand {
    device_at(SR, settings)
}

/// A device built as the engine builds one: made, set, `built`, `reset`.
fn device_at(sample_rate: f64, settings: &[(usize, f64)]) -> SixBand {
    let mut device = SixBand::with_rate(sample_rate).unwrap();
    for &(index, value) in settings {
        device.set_param(index, value);
    }
    device.built();
    device.reset();
    device
}

/// A parameter of band `band`, counted from 1 as the panel does.
fn b(band: usize, which: usize) -> usize {
    param::band(band - 1, which)
}

/// A band that follows its detector's level closely: ratio 4 over -24 dB.
fn working(band: usize) -> Vec<(usize, f64)> {
    vec![
        (b(band, param::RATIO), 4.0),
        (b(band, param::RANGE), -24.0),
        (b(band, param::ATTACK), 0.0001),
        (b(band, param::RELEASE), 1.0),
    ]
}

/// `working`, hearing everything, in a band from 200 Hz to 18 kHz (band 4): its neighbors' slopes
/// hold next to nothing of a tone in the middle, so its change is heard whole.
fn wide(band: usize) -> Vec<(usize, f64)> {
    let mut settings = working(band);
    settings.extend([(b(band, param::DETECT_LOW), 20.0), (b(band, param::DETECT_HIGH), 20_000.0)]);
    settings.extend([(0, 20.0), (1, 40.0), (2, 200.0), (3, 18_000.0), (4, 20_000.0)]);
    settings
}

/// The sum of (hertz, amplitude) tones, the same on both sides.
fn tones(list: &[(f64, f64)], frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|n| {
            let x: f64 = list.iter().map(|(hz, a)| a * (TAU * hz * n as f64 / SR).sin()).sum();
            [x as f32; 2]
        })
        .collect()
}

/// The left side's level at `hz` over the last [`WINDOW`] frames, in dB.
fn level(signal: &[f32], hz: f64) -> f64 {
    let frames = signal.len() / 2;
    let (mut re, mut im) = (0.0, 0.0);
    for n in frames - WINDOW..frames {
        let (sin, cos) = (TAU * hz * n as f64 / SR).sin_cos();
        re += f64::from(signal[n * 2]) * cos;
        im += f64::from(signal[n * 2]) * sin;
    }
    20.0 * (2.0 * re.hypot(im) / WINDOW as f64).max(1e-9).log10()
}

fn run(device: &mut SixBand, key: Option<&[f32]>, mut signal: Vec<f32>) -> Vec<f32> {
    match key {
        Some(key) => device.process_keyed(&ProcessContext::default(), key, &mut signal),
        None => device.process(&ProcessContext::default(), &mut signal),
    }
    signal
}

/// How much the device changes a tone of `amplitude` at `hz`, in dB.
fn change(settings: &[(usize, f64)], hz: f64, amplitude: f64) -> f64 {
    let input = tones(&[(hz, amplitude)], 24_000);
    let before = level(&input, hz);
    level(&run(&mut device(settings), None, input), hz) - before
}

fn difference(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    assert!(a.iter().chain(b).all(|x| x.is_finite()));
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

/// A tone in the middle of each band, away from the crossovers.
const CENTERS: [f64; BANDS] = [40.0, 170.0, 550.0, 1_870.0, 5_600.0, 14_000.0];

#[test]
fn the_indices_name_the_parameters_they_say() {
    let id = |index: usize| INFO.params[index].id.to_string();
    assert_eq!(id(param::CROSSOVER + 4), "crossover5");
    assert_eq!(id(param::LOOKAHEAD), "lookahead");
    assert_eq!(id(param::MIX), "mix");
    assert_eq!(id(param::OUTPUT), "output");
    let names = [
        "On",
        "Solo",
        "Threshold",
        "Ratio",
        "Range",
        "Attack",
        "Release",
        "Gain",
        "DetectLow",
        "DetectHigh",
        "Detector",
    ];
    for band in 1..=BANDS {
        for (which, name) in names.iter().enumerate() {
            assert_eq!(id(b(band, which)), format!("band{band}{name}"));
        }
    }
}

#[test]
fn the_bands_add_up_flat_wherever_the_crossovers_are() {
    let moved = [(0, 5_000.0), (1, 60.0), (2, 60.0), (3, 700.0), (4, 200.0)];
    for settings in [&[][..], &moved] {
        for hz in [20.0, 60.0, 100.0, 200.0, 300.0, 700.0, 1_000.0, 3_500.0, 5_000.0, 9_000.0, 18_000.0] {
            let gain = change(settings, hz, 0.5);
            assert!(gain.abs() < 0.02, "{hz} Hz with {settings:?}: {gain} dB");
        }
    }
}

#[test]
fn each_band_changes_its_own_range_only() {
    for band in 1..=BANDS {
        for (i, hz) in CENTERS.into_iter().enumerate() {
            let gain = change(&[(b(band, param::GAIN), -12.0)], hz, 0.5);
            if i + 1 == band {
                // Not the whole 12 dB: the neighbors' slopes hold a little of the tone.
                assert!(gain < -7.5, "band {band} at {hz} Hz: {gain} dB");
            } else {
                assert!(gain.abs() < 2.5, "band {band} at {hz} Hz: {gain} dB");
            }
        }
    }
}

#[test]
fn by_default_each_detector_hears_its_own_band() {
    for band in 1..=BANDS {
        for (i, hz) in CENTERS.into_iter().enumerate() {
            let gain = change(&working(band), hz, 0.2);
            assert!((gain < -4.0) == (i + 1 == band), "band {band} at {hz} Hz: {gain} dB");
        }
    }
}

#[test]
fn the_change_follows_threshold_ratio_and_range() {
    // -6 dB is 18 dB over the threshold: a ratio of 4 takes 13.5 dB off.
    let hz = CENTERS[3];
    let mut settings = wide(4);
    let cut = change(&settings, hz, 0.5);
    assert!((cut + 13.5).abs() < 0.2, "{cut} dB");
    assert!(change(&settings, hz, 0.02).abs() < 0.1, "10 dB under the threshold nothing moves");
    settings.push((b(4, param::RANGE), -6.0));
    let held = change(&settings, hz, 0.5);
    assert!((held + 6.0).abs() < 0.05, "held to Range: {held} dB");
    settings.push((b(4, param::RANGE), 6.0));
    let lifted = change(&settings, hz, 0.5);
    assert!((lifted - 6.0).abs() < 0.05, "a positive Range lifts: {lifted} dB");
    settings.push((b(4, param::ON), 0.0));
    assert!(change(&settings, hz, 0.5).abs() < 0.02, "a band that is off changes nothing");
}

#[test]
fn a_detector_range_is_free_of_the_band_it_moves() {
    let (bass, voice) = (70.0, CENTERS[3]);
    let ranged = |low: f64, high: f64| {
        let mut settings = working(4);
        settings.extend([(b(4, param::DETECT_LOW), low), (b(4, param::DETECT_HIGH), high)]);
        settings
    };
    let both = tones(&[(bass, 0.5), (voice, 0.1)], 24_000);
    let (bass_in, voice_in) = (level(&both, bass), level(&both, voice));
    // Band 4 (1 to 3.5 kHz) listens around the bass, whichever way round the edges are set.
    for (low, high) in [(40.0, 120.0), (120.0, 40.0)] {
        let out = run(&mut device(&ranged(low, high)), None, both.clone());
        let (bass_out, voice_out) = (level(&out, bass) - bass_in, level(&out, voice) - voice_in);
        assert!(voice_out < -9.0, "the bass ducks the voice: {voice_out} dB");
        assert!(bass_out.abs() < 0.1, "and is left alone: {bass_out} dB");
        assert!(change(&ranged(low, high), voice, 0.5).abs() < 0.1, "the voice alone is out of range");
    }
    // The same band listening high up hears neither.
    let out = run(&mut device(&ranged(10_000.0, 20_000.0)), None, both);
    assert!((level(&out, voice) - voice_in).abs() < 0.1);
}

#[test]
fn moving_a_detector_range_while_running_takes_effect() {
    let hz = CENTERS[3];
    let mut d = device(&working(4));
    let input = tones(&[(hz, 0.5)], 48_000);
    let before = level(&input, hz);
    assert!(level(&run(&mut d, None, input.clone()), hz) - before < -9.0);
    d.set_param(b(4, param::DETECT_LOW), 30.0);
    d.set_param(b(4, param::DETECT_HIGH), 60.0);
    d.set_param(b(4, param::RELEASE), 0.05);
    let after = level(&run(&mut d, None, input), hz) - before;
    assert!(after.abs() < 0.1, "{after} dB");
}

#[test]
fn a_sidechain_moves_only_the_bands_that_read_it() {
    let hz = CENTERS[3];
    let quiet = tones(&[(hz, 0.03)], 24_000);
    let loud = tones(&[(hz, 0.5)], 24_000);
    let silence = vec![0.0; loud.len()];
    let changed = |settings: &[(usize, f64)], key: Option<&[f32]>, input: &[f32]| {
        level(&run(&mut device(settings), key, input.to_vec()), hz) - level(input, hz)
    };
    let sidechain = wide(4);
    let mut own = sidechain.clone();
    own.push((b(4, param::DETECTOR), 1.0));
    assert!(changed(&sidechain, Some(&loud), &quiet) < -12.0, "the key ducks a quiet sound");
    assert!(changed(&sidechain, Some(&silence), &loud).abs() < 0.02, "a silent key ducks nothing");
    assert!(changed(&sidechain, None, &loud) < -12.0, "without a key a band reads the input");
    assert!(changed(&own, Some(&loud), &quiet).abs() < 0.02, "Self does not hear the key");
    assert!(changed(&own, Some(&silence), &loud) < -12.0, "Self hears the input");
    assert!(changed(&sidechain, Some(&[]), &loud).abs() < 0.02, "a missing key frame is silence");
    let out = run(&mut device(&sidechain), Some(&loud), silence);
    assert!(out.iter().all(|x| *x == 0.0), "the key is never heard");
}

#[test]
fn a_sidechain_goes_through_the_detectors_range() {
    let hz = CENTERS[3];
    let quiet = tones(&[(hz, 0.03)], 24_000);
    let mut settings = working(4);
    settings.extend([(b(4, param::DETECT_LOW), 40.0), (b(4, param::DETECT_HIGH), 120.0)]);
    let ducked = |key_hz: f64| {
        let key = tones(&[(key_hz, 0.5)], 24_000);
        level(&run(&mut device(&settings), Some(&key), quiet.clone()), hz) - level(&quiet, hz)
    };
    assert!(ducked(70.0) < -9.0, "a kick in the range");
    assert!(ducked(8_000.0).abs() < 0.1, "a hat over it");
}

#[test]
fn the_reported_latency_is_the_delay_at_every_rate() {
    for sample_rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 384_000.0] {
        for seconds in [0.0, 0.0013, 0.005, MAX_LOOKAHEAD_SECONDS] {
            let input = test_signal(12_000);
            let straight = run(&mut device_at(sample_rate, &[]), None, input.clone());
            let mut d = device_at(sample_rate, &[(param::LOOKAHEAD, seconds)]);
            let latency = d.latency() as usize;
            assert_eq!(latency, (seconds * sample_rate).round() as usize);
            let late = run(&mut d, None, input);
            assert!(late[..latency * 2].iter().all(|x| *x == 0.0));
            let kept = straight.len() - latency * 2;
            assert_eq!(late[latency * 2..], straight[..kept], "{seconds} s at {sample_rate} Hz");
        }
    }
}

#[test]
fn a_running_device_keeps_the_delay_it_was_built_with() {
    let mut d = device(&[(param::LOOKAHEAD, 0.005)]);
    let mut same = device(&[(param::LOOKAHEAD, 0.005)]);
    let first = run(&mut d, None, test_signal(1_000));
    assert_eq!(first, run(&mut same, None, test_signal(1_000)));
    d.set_param(param::LOOKAHEAD, 0.02);
    assert_eq!(d.param(param::LOOKAHEAD), Some(0.02));
    assert_eq!(d.latency(), 240);
    assert_eq!(run(&mut d, None, test_signal(4_000)), run(&mut same, None, test_signal(4_000)));
    d.reset();
    assert_eq!(d.latency(), 240, "a reset does not change what the host compensates");
    d.built();
    assert_eq!(d.latency(), 960);
    d.prepare(96_000.0).unwrap();
    assert_eq!(d.latency(), 1_920);
}

/// The loudest sample of the first 5 ms of a burst after 50 ms of silence, seen where the burst
/// comes out. The burst is the input, or the key over a steady quiet tone.
fn onset(lookahead: f64, keyed: bool) -> f32 {
    let mut settings = wide(4);
    settings.extend([(b(4, param::ATTACK), 0.002), (param::LOOKAHEAD, lookahead)]);
    let mut d = device(&settings);
    let (start, frames) = (2_400, 9_600);
    let mut burst = tones(&[(CENTERS[3], 0.5)], frames);
    burst[..start * 2].fill(0.0);
    let out =
        if keyed { run(&mut d, Some(&burst), tones(&[(CENTERS[3], 0.1)], frames)) } else { run(&mut d, None, burst) };
    let from = (start + d.latency() as usize) * 2;
    out[from..from + 480].iter().fold(0.0, |peak, x| x.abs().max(peak))
}

#[test]
fn lookahead_catches_an_onset_the_attack_misses() {
    for keyed in [false, true] {
        let (without, with) = (onset(0.0, keyed), onset(0.01, keyed));
        assert!(with < without * 0.6, "keyed {keyed}: {without} without lookahead, {with} with");
    }
}

#[test]
fn both_sides_get_the_same_change() {
    let mut input = tones(&[(CENTERS[3], 0.5)], 24_000);
    for [_, right] in input.as_chunks_mut::<2>().0 {
        *right *= 0.25;
    }
    let out = run(&mut device(&wide(4)), None, input);
    for [left, right] in out.as_chunks::<2>().0 {
        assert!((left * 0.25 - right).abs() < 1e-6, "{left} {right}");
    }
}

#[test]
fn solo_leaves_only_the_soloed_bands() {
    let solo = [(b(4, param::SOLO), 1.0)];
    assert!(change(&solo, CENTERS[3], 0.5).abs() < 1.5);
    assert!(change(&solo, CENTERS[0], 0.5) < -60.0);
    assert!(change(&solo, CENTERS[5], 0.5) < -30.0);
}

#[test]
fn no_wet_is_the_signal_through_the_crossovers_alone() {
    let mut settings = working(4);
    settings.extend([(b(2, param::GAIN), 12.0), (param::OUTPUT, 9.0), (param::MIX, 0.0)]);
    let dry = run(&mut device(&settings), None, test_signal(8_192));
    let neutral = run(&mut device(&[]), None, test_signal(8_192));
    assert!(difference(&dry, &neutral) < 1e-6);
    // Half wet of a band 12 dB down is the mean of the two gains, with no comb filter.
    let half = change(&[(b(4, param::GAIN), -12.0), (param::MIX, 0.5)], CENTERS[3], 0.5);
    let full = change(&[(b(4, param::GAIN), -12.0)], CENTERS[3], 0.5);
    let expected = 20.0 * (0.5 + 0.5 * 10f64.powf(full / 20.0)).log10();
    assert!((half - expected).abs() < 0.3, "{half} dB, expected {expected}");
}

/// Renders with a key in blocks of `sizes`, every parameter moving every 1,024 frames.
fn automated(sizes: &[usize]) -> Vec<f32> {
    let mut d = device(&[(param::LOOKAHEAD, 0.004)]);
    let mut signal = test_signal(8_192);
    let key: Vec<f32> = test_signal(8_192).into_iter().rev().collect();
    let (mut at, mut sizes) = (0, sizes.iter().cycle());
    while at < 8_192 {
        if at % 1_024 == 0 {
            for (i, info) in INFO.params.iter().enumerate() {
                let share = ((at / 1_024 + i) % 5) as f64 / 4.0;
                d.set_param(i, info.from_normalized(share));
            }
        }
        let end = at + sizes.next().unwrap().min(&(1_024 - at % 1_024));
        d.process_keyed(&ProcessContext::default(), &key[at * 2..end * 2], &mut signal[at * 2..end * 2]);
        at = end;
    }
    signal
}

#[test]
fn a_keyed_render_does_not_depend_on_the_blocks() {
    let whole = automated(&[1_024]);
    for sizes in [&[1][..], &[7, 64, 333], &[512]] {
        assert_eq!(difference(&whole, &automated(sizes)), 0.0, "{sizes:?}");
    }
}

#[test]
fn hostile_input_and_keys_leave_a_finite_device() {
    let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN, 1e-45, 0.0, 1.0];
    let mut d = device(&wide(4));
    for band in 1..=BANDS {
        d.set_param(b(band, param::GAIN), 18.0);
    }
    for shift in 0..bad.len() {
        let input: Vec<f32> = bad.iter().cycle().skip(shift).take(1_001).copied().collect();
        let key: Vec<f32> = bad.iter().cycle().skip(shift * 3).take(777).copied().collect();
        assert!(run(&mut d, Some(&key), input).iter().take(1_000).all(|x| x.is_finite()));
    }
    d.reset();
    let recovered = run(&mut d, None, test_signal(4_096));
    let mut fresh_settings = wide(4);
    fresh_settings.extend((1..=BANDS).map(|band| (b(band, param::GAIN), 18.0)));
    assert_eq!(recovered, run(&mut device(&fresh_settings), None, test_signal(4_096)));
}
