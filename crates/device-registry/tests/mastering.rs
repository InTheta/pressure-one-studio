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
