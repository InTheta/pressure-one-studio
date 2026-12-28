// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Check the native controls against the shared processors, including units and channel order.

use suhina_device_api::{Device, ProcessContext, conformance};
use suhina_device_registry::create;
use suhina_dsp::{ImagerParams, MultibandImager, TruePeakMaximizer};

fn compare(device: &mut dyn Device, mut reference: impl FnMut(f32, f32) -> (f32, f32)) {
    let mut actual = conformance::test_signal(4096);
    let mut expected = actual.clone();
    for [left, right] in expected.as_chunks_mut::<2>().0 {
        (*left, *right) = reference(*left, *right);
    }
    for block in actual.chunks_mut(254) {
        device.process(&ProcessContext::default(), block);
    }
    assert!(actual.iter().any(|s| s.abs() > 0.001));
    assert!(actual == expected, "the native device diverged from the DSP block");
}

#[test]
fn imager_controls_survive_prepare_and_match_the_stereo_processor() {
    let mut device = create("imager", 44100.0).unwrap();
    for (index, value) in [215.0, 3100.0, 0.25, 0.75, 1.75, 1.0, 95.0].into_iter().enumerate() {
        device.set_param(index, value);
    }
    device.prepare(48000.0).unwrap();
    assert_eq!(device.latency(), 0);
    let mut reference = MultibandImager::new(48000.0);
    reference.set_params(ImagerParams {
        low_hz: 215.0,
        high_hz: 3100.0,
        low_width: 0.25,
        mid_width: 0.75,
        high_width: 1.75,
        bass_mono: true,
        bass_mono_hz: 95.0,
    });
    compare(device.as_mut(), |l, r| reference.process_frame(l, r));
}

#[test]
fn maximizer_converts_seconds_and_reports_the_measured_delay_after_prepare() {
    let mut device = create("maximizer", 44100.0).unwrap();
    assert_eq!(device.latency(), 73);
    for (index, value) in [-14.0, -2.0, 0.125, 0.65].into_iter().enumerate() {
        device.set_param(index, value);
    }
    device.prepare(48000.0).unwrap();
    assert_eq!(device.latency(), 78);
    let mut reference = TruePeakMaximizer::new(48000.0);
    reference.set_params(-14.0, -2.0, 125.0, 0.65);
    compare(device.as_mut(), |l, r| reference.process_frame(l, r));
    device.reset();
    let mut impulse = [0.0; 256];
    impulse[0] = 0.01;
    device.process(&ProcessContext::default(), &mut impulse);
    assert_eq!(impulse.iter().position(|s| *s != 0.0), Some(device.latency() as usize * 2));
}

#[test]
fn mastering_automation_and_processing_allocate_nothing() {
    for id in ["imager", "maximizer", "vintage-filter", "gate", "de-esser", "bass-control", "transient-shaper"] {
        let mut device = create(id, 48000.0).unwrap();
        let params = device.info().params.clone();
        let mut signal = conformance::test_signal(1024);
        let context = ProcessContext::default();
        let counted = allocation_counter::measure(|| {
            for block in signal.chunks_mut(128) {
                for (index, param) in params.iter().enumerate() {
                    device.set_param(index, param.max);
                }
                device.process(&context, block);
                for (index, param) in params.iter().enumerate() {
                    device.set_param(index, param.min);
                }
                device.process(&context, block);
            }
        });
        assert_eq!((counted.count_total, counted.count_current), (0, 0), "{id}");
        assert!(signal.iter().all(|sample| sample.is_finite()));
    }
}

#[test]
fn maximizer_links_both_channels_on_inter_sample_peaks() {
    // A quarter-rate sine starting at 45 degrees has a peak sqrt(2) times
    // its sample peak. Measure the steady-state amplitude without the detector.
    for rate in [44100.0, 48000.0, 96000.0] {
        let mut device = create("maximizer", rate).unwrap();
        device.set_param(1, -2.0);
        device.reset();
        let mut audio = vec![0.0; 32768];
        for (i, frame) in audio.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let s = if i % 4 < 2 { 1.0 } else { -1.0 } * std::f32::consts::FRAC_1_SQRT_2;
            frame.copy_from_slice(&[s, -0.25 * s]);
        }
        for block in audio.chunks_mut(254) {
            device.process(&ProcessContext::default(), block);
        }
        for [l, r] in audio[24576..].as_chunks::<2>().0 {
            let db = 20.0 * (l.abs() * std::f32::consts::SQRT_2).log10();
            assert!((-2.1..=-1.95).contains(&db), "{rate} Hz, reconstructed peak {db} dB");
            assert!((r + 0.25 * l).abs() < 1e-6, "stereo balance shifted at {rate} Hz");
        }
    }
}

#[test]
fn multiband_key_routing_and_crossover_automation_do_not_allocate() {
    let mut d = create("multiband", 48000.0).unwrap();
    let key = conformance::test_signal(1024);
    let mut audio = key.clone();
    let context = ProcessContext::default();
    let measured = allocation_counter::measure(|| {
        d.process_keyed(&context, &key, &mut audio);
        d.set_param(0, 250.0);
        d.process_keyed(&context, &key, &mut audio);
        d.process(&context, &mut audio);
        d.process_keyed(&context, &key, &mut audio);
    });
    assert_eq!(measured.count_total, 0);
    assert!(audio.iter().all(|s| s.is_finite()));
}

#[test]
fn mastering_suite_is_allocation_free_across_rates_and_extreme_controls() {
    let context = ProcessContext::default();
    for id in [
        "six-band",
        "stem-eq",
        "match-eq",
        "clarity",
        "spectral-balance",
        "exciter",
        "unlimiter",
        "vintage-compressor",
        "vintage-eq",
        "vintage-tape",
        "vintage-limiter",
    ] {
        let mut d = create(id, 44100.0).unwrap();
        let params = d.info().params.clone();
        let key = conformance::test_signal(2048);
        for rate in [44100.0, 48000.0, 96000.0] {
            d.prepare(rate).unwrap();
            let mut audio = key.clone();
            let measured = allocation_counter::measure(|| {
                for (i, p) in params.iter().enumerate() {
                    d.set_param(i, p.max);
                }
                d.built();
                d.reset();
                for (block, reference) in audio.chunks_mut(254).zip(key.chunks(254)) {
                    d.process_keyed(&context, reference, block);
                    for (i, p) in params.iter().enumerate() {
                        d.set_param(i, p.min);
                    }
                    d.process(&context, block);
                }
            });
            assert_eq!(measured.count_total, 0, "{id} at {rate}");
            assert!(audio.iter().all(|s| s.is_finite()), "{id} at {rate}");
        }
    }
}

#[test]
fn vintage_limiter_settles_after_a_ceiling_change_and_reset_matches_fresh() {
    use suhina_dsp::measurement::Meter;
    let ctx = ProcessContext::default();
    for rate in [44100u32, 48000, 96000] {
        let mut d = create("vintage-limiter", f64::from(rate)).unwrap();
        let ceiling = d.info().param_index("ceiling").unwrap();
        let drive = d.info().param_index("drive").unwrap();
        d.set_param(drive, 18.0);
        d.reset();
        let tone = [0.707_f32, 0.707, 0.707, 0.707, -0.707, -0.707, -0.707, -0.707].repeat(rate as usize / 4);
        let mut audio = tone.clone();
        d.process(&ctx, &mut audio);
        for value in [-4.0, -1.0] {
            d.set_param(ceiling, value);
            audio.copy_from_slice(&tone);
            for block in audio.chunks_mut(254) {
                d.process(&ctx, block);
            }
            assert!(audio.iter().all(|s| s.is_finite()));
            let mut meter = Meter::new(rate).unwrap();
            let tail = &mut audio[rate as usize..];
            // Verify the raw, settled quarter-rate tone before feeding the meter.
            // Each quadrature pair determines its amplitude at this frequency.
            for [l, _, next, _] in tail.as_chunks::<4>().0 {
                let peak = f64::from(*l).hypot(f64::from(*next));
                let db = 20.0 * peak.log10();
                assert!(db <= value + 0.1 && db > value - 3.0, "raw {db} at {rate} Hz, requested {value}");
            }
            // The meter pads both ends of its window with silence. Cutting
            // into a steady tone at full amplitude creates a false edge peak.
            let last = tail.len() / 2 - 1;
            for (n, frame) in tail.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                for sample in frame {
                    *sample *= n.min(last - n).min(512) as f32 / 512.0;
                }
            }
            meter.add(tail).unwrap();
            for peak in meter.finish().unwrap().true_peak {
                let db = 20.0 * peak.log10();
                assert!(db <= value + 0.1 && db > value - 3.0, "{db} dBTP at {rate} Hz, requested {value}");
            }
        }
        let mut fresh = create("vintage-limiter", f64::from(rate)).unwrap();
        fresh.set_param(drive, 18.0);
        fresh.set_param(ceiling, -1.0);
        fresh.reset();
        d.reset();
        audio.copy_from_slice(&tone);
        let mut expected = tone;
        fresh.process(&ctx, &mut expected);
        d.process(&ctx, &mut audio);
        assert!(audio == expected);
    }
}
