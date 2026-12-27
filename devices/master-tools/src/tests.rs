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

/// A loud right channel must drive both sides without shifting the stereo image.
/// The inverted left copy is below every detector threshold. A per-channel detector
/// would change the ratio, while a left-only detector would miss the loud side.
#[test]
fn stereo_link_preserves_balance_and_polarity_across_render_block_sizes() {
    for mode in MODES {
        let mut device = Processor::new(mode, 48000.0).unwrap();
        let hz = match mode {
            Mode::Bass => 50.0,
            Mode::DeEsser => 6500.0,
            Mode::Gate | Mode::Punch => 1000.0,
        };
        let mut input = vec![0.0; 24000];
        for (i, frame) in input.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let loud = (0.8 * (std::f64::consts::TAU * hz * i as f64 / 48000.0).sin()) as f32;
            *frame = [-loud / 4096.0, loud];
        }
        let mut output = input.clone();
        let ctx = ProcessContext::default();
        device.process(&ctx, &mut output);
        let mut peak = 0.0_f32;
        for &[quiet, loud] in output.as_chunks::<2>().0 {
            assert!((quiet * 4096.0 + loud).abs() < 1e-6, "unlinked {}", device.info().id);
            peak = peak.max(loud.abs());
        }
        match mode {
            Mode::Gate => assert!((peak - 0.8).abs() < 1e-5),
            Mode::Punch => assert!(peak > 0.9),
            Mode::Bass | Mode::DeEsser => {
                let settled = output[12000..].iter().fold(0.0_f32, |p, s| p.max(s.abs()));
                assert!(settled < 0.65, "no reduction on {}", device.info().id);
            }
        }
        device.reset();
        for frame in input.as_chunks_mut::<2>().0 {
            frame.swap(0, 1);
        }
        for block in input.chunks_mut(2 * 127) {
            device.process(&ctx, block);
        }
        for (a, b) in input.as_chunks::<2>().0.iter().zip(output.as_chunks::<2>().0) {
            assert_eq!(*a, [b[1], b[0]], "channel swap changed {}", device.info().id);
        }
    }
}

#[test]
fn rate_changes_clear_signal_history_and_snap_unfinished_automation_to_its_target() {
    let ctx = ProcessContext { playing: true, ..ProcessContext::default() };
    for mode in MODES {
        let mut reused = Processor::new(mode, 44100.0).unwrap();
        for rate in [96000.0, 48000.0, 192000.0, 44100.0] {
            // Excite the filters, envelopes and gate hold, then switch rates
            // only 17 frames into the 10 ms mix ramp.
            reused.process(&ctx, &mut [0.8; 1024]);
            reused.set_param(3, 0.003);
            reused.set_param(5, 0.625);
            reused.process(&ctx, &mut [0.7, -0.1].repeat(17));
            reused.prepare(rate).unwrap();

            let mut fresh = Processor::new(mode, rate).unwrap();
            fresh.set_param(3, 0.003);
            fresh.set_param(5, 0.625);
            fresh.reset();
            assert_eq!(reused.param(3), fresh.param(3));
            assert_eq!(reused.param(5), fresh.param(5));

            // Quiet first frames reveal stale gate hold. The following onset
            // checks rate-dependent filters, attack coefficients and mix ramps.
            for mix in [0.625, 1.0] {
                let mut actual = [0.7, -0.1, -0.3, 0.5].repeat(1024);
                actual[..64].fill(0.0001);
                let mut expected = actual.clone();
                fresh.set_param(5, mix);
                reused.set_param(5, mix);
                fresh.process(&ctx, &mut expected);
                reused.process(&ctx, &mut actual);
                assert!(actual == expected, "{} diverged after preparing at {rate} Hz, mix {mix}", fresh.info().id);
            }
        }
    }
}

#[test]
fn sample_timed_automation_matches_single_frame_render_with_irregular_host_blocks() {
    const FRAMES: usize = 8197;
    let mut source = suhina_device_api::conformance::test_signal(FRAMES);
    // Cross the gate hold time and exercise release, then restart on a transient.
    source[2 * 600..2 * 3700].fill(0.00001);
    source[2 * 3700] = 0.95;

    for mode in MODES {
        for rate in [44100.0, 96000.0] {
            let render = |blocks: &[usize], automate: bool| {
                let mut device = Processor::new(mode, rate).unwrap();
                let mut audio = source.clone();
                let mut pos = 0;
                // Adjacent events retarget a ramp in flight. Split callbacks at
                // each event without moving subsequent host block boundaries.
                let mut events = [
                    (31, 5, 0.2),
                    (32, 5, 0.8),
                    (127, 0, 0.2),
                    (128, 1, 0.8),
                    (511, 2, 0.2),
                    (601, 4, 0.2),
                    (3699, 3, 0.2),
                    (3700, 2, 0.8),
                    (3701, 0, 0.8),
                    (4097, 5, 0.2),
                    (4500, 6, 0.5),
                    (4620, 6, 1.0),
                    (6143, 1, 0.2),
                    (7001, 6, 0.0),
                ]
                .into_iter()
                .peekable();
                for &size in blocks.iter().cycle() {
                    let end = (pos + size).min(FRAMES);
                    while pos < end {
                        if let Some((_, index, fraction)) = events.next_if(|&(at, ..)| at == pos)
                            && automate
                        {
                            let param = &device.info().params[index];
                            device.set_param(index, param.min + fraction * (param.max - param.min));
                        }
                        let stop = events.peek().map_or(end, |&(at, ..)| at.min(end));
                        let ctx = ProcessContext { playing: true, beat: pos as f64 * 2.0 / rate, ..Default::default() };
                        device.process(&ctx, &mut audio[2 * pos..2 * stop]);
                        pos = stop;
                    }
                    if pos == FRAMES {
                        break;
                    }
                }
                assert!(events.next().is_none());
                audio
            };
            let reference = render(&[1], true);
            assert!(reference.iter().all(|s| s.is_finite()));
            assert!(reference != render(&[1], false), "automation did not change any sample");
            for blocks in [&[128][..], &[1, 31, 257, 3, 1024, 19, 63, 511][..]] {
                let output = render(blocks, true);
                let mismatch = reference.iter().zip(output).position(|(a, b)| a.to_bits() != b.to_bits());
                assert_eq!(
                    mismatch,
                    None,
                    "{} at {rate} Hz with {blocks:?}",
                    Processor::new(mode, rate).unwrap().info().id
                );
            }
        }
    }
}

/// A frequency each mode's detector responds to.
fn active_hz(mode: Mode) -> f64 {
    match mode {
        Mode::Bass => 50.0,
        Mode::DeEsser => 6500.0,
        Mode::Gate | Mode::Punch => 1000.0,
    }
}

/// Settings under which a full-level part is audibly changed in every mode.
fn working(mode: Mode, channels: f64) -> Processor {
    let mut device = Processor::new(mode, 48000.0).unwrap();
    let (first, second) = match mode {
        Mode::Gate => (0.0, 40.0),
        Mode::Punch => (6.0, -6.0),
        Mode::Bass | Mode::DeEsser => (-30.0, 12.0),
    };
    device.set_param(0, first);
    device.set_param(1, second);
    device.set_param(6, channels);
    device.reset();
    device
}

fn mid_side(audio: &[f32]) -> Vec<[f32; 2]> {
    audio.as_chunks::<2>().0.iter().map(|[l, r]| [0.5 * (l + r), 0.5 * (l - r)]).collect()
}

fn power(parts: &[[f32; 2]], index: usize) -> f64 {
    parts.iter().map(|p| f64::from(p[index]).powi(2)).sum::<f64>()
}

#[test]
fn channels_is_appended_and_starts_at_stereo() {
    for mode in MODES {
        let device = Processor::new(mode, 48000.0).unwrap();
        let params = &device.info().params;
        assert_eq!(params.len(), 7);
        assert_eq!(params[5].id, "mix");
        assert_eq!(params[6].id, "channels");
        assert_eq!(device.param(6), Some(0.0));
    }
}

#[test]
fn mid_and_side_change_their_own_part_and_leave_the_other() {
    for mode in MODES {
        for (channels, target) in [(1.0, 0), (2.0, 1)] {
            let mut device = working(mode, channels);
            let mut audio = vec![0.0; 48000];
            for (i, frame) in audio.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let phase = std::f64::consts::TAU * active_hz(mode) * i as f64 / 48000.0;
                let (m, s) = (0.4 * phase.sin(), 0.4 * phase.cos());
                *frame = [(m + s) as f32, (m - s) as f32];
            }
            let before = mid_side(&audio);
            device.process(&ProcessContext::default(), &mut audio);
            let after = mid_side(&audio);
            let id = &device.info().id;
            let other = 1 - target;
            for (a, b) in after.iter().zip(&before) {
                assert!((a[other] - b[other]).abs() < 1e-6, "{id} changed the part it was not aimed at");
            }
            let change = 10.0 * (power(&after[12000..], target) / power(&before[12000..], target)).log10();
            assert!(change < -3.0, "{id} changed its own part by {change} dB");
        }
    }
}

#[test]
fn the_detector_ignores_the_part_it_is_not_aimed_at() {
    for mode in MODES {
        // Loud material with nothing in the selected part comes out bit for bit.
        for (channels, right) in [(1.0, -1.0), (2.0, 1.0)] {
            let mut audio = vec![0.0; 9600];
            for (i, frame) in audio.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let x = (0.8 * (std::f64::consts::TAU * active_hz(mode) * i as f64 / 48000.0).sin()) as f32;
                *frame = [x, right * x];
            }
            let original = audio.clone();
            let mut device = working(mode, channels);
            device.process(&ProcessContext::default(), &mut audio);
            assert!(audio == original, "{} reacted to the wrong part", device.info().id);
        }
    }
}

#[test]
fn mid_on_a_mono_signal_matches_stereo() {
    for mode in MODES {
        let mut stereo = suhina_device_api::conformance::test_signal(9600);
        for frame in stereo.as_chunks_mut::<2>().0 {
            frame[1] = frame[0];
        }
        let mut mid = stereo.clone();
        working(mode, 0.0).process(&ProcessContext::default(), &mut stereo);
        working(mode, 1.0).process(&ProcessContext::default(), &mut mid);
        assert!(stereo == mid);
    }
}

#[test]
fn the_stereo_peak_is_the_sum_of_the_mid_and_side_levels() {
    // Just off full stereo takes the matrix path, which must land on the stereo path's result.
    let nearly = 1.0 - f64::EPSILON;
    for band in [[0.8, 0.3], [-0.8, 0.3], [0.1, -0.9], [-0.5, -0.5], [0.0, 0.7], [0.0, 0.0]] {
        let (plain, peak) = select(band, [1.0, 1.0]);
        let (matrixed, sum) = select(band, [nearly, nearly]);
        assert!((peak - sum).abs() < 1e-12);
        assert!((plain[0] - matrixed[0]).abs() < 1e-12 && (plain[1] - matrixed[1]).abs() < 1e-12);
    }
}

#[test]
fn switching_channels_ramps_instead_of_stepping() {
    // A held level through a closed gate: the output only moves because Channels does.
    let mut gate = working(Mode::Gate, 0.0);
    gate.set_param(1, 90.0);
    gate.reset();
    let mut last = [0.0_f32; 2];
    // Mid is 0.3 and side 0.2: what is left is the part the gate is not aimed at.
    for (channels, expected) in
        [(0.0, [0.0, 0.0]), (1.0, [0.2, -0.2]), (2.0, [0.3, 0.3]), (1.0, [0.2, -0.2]), (0.0, [0.0, 0.0])]
    {
        gate.set_param(6, channels);
        let mut audio = [0.5, 0.1].repeat(4800);
        gate.process(&ProcessContext::default(), &mut audio);
        for frame in audio.as_chunks::<2>().0 {
            for (now, before) in frame.iter().zip(last) {
                assert!((now - before).abs() < 0.003, "stepped from {before} to {now}");
            }
            last = *frame;
        }
        for (now, settled) in last.iter().zip(expected) {
            assert!((now - settled).abs() < 1e-4, "settled at {last:?} with Channels at {channels}");
        }
    }
}

#[test]
fn mid_and_side_stay_finite_on_extreme_input_at_every_rate() {
    for mode in MODES {
        for rate in [44100.0, 48000.0, 96000.0, 192000.0] {
            for channels in [1.0, 2.0] {
                let mut device = Processor::new(mode, rate).unwrap();
                device.set_param(6, channels);
                let mut loud = [f32::MAX, -f32::MAX, f32::INFINITY, f32::NAN, f32::MAX, f32::MAX].repeat(200);
                device.process(&ProcessContext::default(), &mut loud);
                assert!(loud.iter().all(|v| v.is_finite()));
                device.reset();
                let mut silence = [0.0; 128];
                device.process(&ProcessContext::default(), &mut silence);
                assert_eq!(silence, [0.0; 128]);
            }
        }
    }
}
