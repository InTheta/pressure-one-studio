// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::sample_edits::SampleEdits;
fn sample() -> BreakLab {
    let mut s = BreakLab::with_rate(8000.).unwrap();
    let audio = (0..16000).map(|i| 0.1 + (i % 1000) as f32 / 2000. + (i / 1000) as f32 / 100.).collect::<Vec<_>>();
    s.load_sample(8000, 1, Arc::from(audio));
    s
}
fn play(s: &mut BreakLab, key: u8) {
    Device::event(s, NoteEvent::On { key, velocity: 1. });
}
fn render(s: &mut BreakLab, n: usize) -> Vec<f32> {
    let mut b = vec![0.; n * 2];
    s.process(&ProcessContext::default(), &mut b);
    b
}
#[test]
fn conforms_with_synthetic_source() {
    let errors = suhina_device_api::conformance::check(&|rate| {
        let mut s = BreakLab::with_rate(rate)?;
        s.load_sample(48000, 1, Arc::from(vec![0.5; 96000]));
        Ok(Box::new(s))
    });
    assert!(errors.is_empty(), "{errors:?}");
}
#[test]
fn panel_covers_all_parameters() {
    let layout = layout();
    layout.panel(&INFO).unwrap();
    let ui = layout.ui.unwrap();
    for p in &PARAMS {
        assert!(ui.controls.iter().any(|c| c.x.iter().chain(&c.y).any(|b| b.parameter == p.id)), "{}", p.id);
    }
}
#[test]
fn map_edits_and_hot_swap() {
    let mut s = sample();
    let edits = SampleEdits::new(vec![0.09], vec![(2, 1)]).unwrap();
    s.load_sample_edits(Some(Arc::new(edits)));
    play(&mut s, 37);
    assert_eq!(s.sample_position(), Some(0.09));
    let mut old = None;
    s.swap_sample_edits(&mut old);
    assert!(old.is_some());
    play(&mut s, 37);
    assert_eq!(s.sample_position(), Some(1. / 16.));
    s.set_param(SliceBy as usize, 3.);
    s.load_sample_slices(Some(Arc::from([0.125, 0.5])));
    play(&mut s, 37);
    assert_eq!(s.sample_position(), Some(0.125));
    let mut new = Some(Arc::<[f64]>::from([0.25]));
    s.swap_sample_slices(&mut new);
    assert_eq!(new.unwrap().len(), 2);
    play(&mut s, 37);
    assert_eq!(s.sample_position(), Some(0.25));
}
#[test]
fn timing_swing_rest_and_repeats() {
    let mut s = sample();
    s.set_param(Swing as usize, 1.);
    s.set_param(Step02 as usize, 0.);
    s.set_param(Roll01 as usize, 2.);
    play(&mut s, 60);
    render(&mut s, 751);
    assert_eq!(s.voice.pos, 1.);
    render(&mut s, 749);
    assert!(render(&mut s, 500).iter().all(|x| *x == 0.));
    render(&mut s, 1);
    assert_eq!(s.voice.pos, 2001.);
    s.set_param(Sync as usize, 0.);
    s.set_param(Bpm as usize, 60.);
    s.set_param(Swing as usize, 0.);
    play(&mut s, 60);
    render(&mut s, 1999);
    assert_eq!(s.voice.step, 0);
    render(&mut s, 2);
    assert_eq!(s.voice.step, 1);
}
#[test]
fn direct_speed_pitch_reverse_ramps_and_chop() {
    let mut s = sample();
    s.set_param(Speed as usize, 0.5);
    play(&mut s, 36);
    render(&mut s, 1500);
    assert_eq!(s.voice.pos, 750.);
    s.set_param(Pitch as usize, 12.);
    s.set_param(Reverse as usize, 1.);
    play(&mut s, 36);
    render(&mut s, 100);
    assert_eq!(s.voice.pos, 899.);
    s.set_param(Reverse as usize, 0.);
    for ramp in [-1., 1.] {
        s.set_param(Ramp as usize, ramp);
        play(&mut s, 36);
        render(&mut s, 400);
        assert_eq!((s.voice.pos - 400.).signum(), ramp);
    }
    s.set_param(Chop as usize, 1.);
    play(&mut s, 36);
    render(&mut s, 100);
    assert!(!s.voice.active);
}
#[test]
fn performances_and_effects_are_deterministic() {
    let take = |key, block: usize, fx| {
        let mut s = sample();
        if fx {
            for (k, x) in [(Filter, 2.), (Cutoff, 500.), (Resonance, 0.8), (Drive, 0.6), (Echo, 0.9), (Width, 1.)] {
                s.set_param(k as usize, x);
            }
        }
        play(&mut s, key);
        let mut b = vec![0.; 32000];
        for chunk in b.chunks_mut(block * 2) {
            s.process(&ProcessContext::default(), chunk)
        }
        assert!(b.iter().all(|x| x.is_finite()));
        b
    };
    let plain = take(60, 128, false);
    for key in 61..=63 {
        let a = take(key, 31, false);
        assert_ne!(plain, a);
        assert_eq!(a, take(key, 512, false));
        assert_ne!(a, take(key, 257, true));
    }
}
#[test]
fn stolen_occurrence_cannot_release_newer_note() {
    let mut s = sample();
    let id = |n| NoteInstanceId::from_parts(1, n).unwrap();
    for n in 1..=2 {
        NoteInstanceDevice::event(
            &mut s,
            id(n),
            NoteInstanceEvent::On { key: 36, velocity: 1., expression: Default::default() },
        )
        .unwrap();
    }
    assert!(NoteInstanceDevice::event(&mut s, id(1), NoteInstanceEvent::Choke { key: 36 }).is_err());
    assert!(s.voice.active);
    let mut done = [None; 2];
    assert_eq!(s.drain_finished(&mut done), 1);
    assert_eq!(done[0], Some(id(1)));
    NoteInstanceDevice::event(&mut s, id(2), NoteInstanceEvent::Off { key: 36, velocity: 0. }).unwrap();
    assert!(!s.voice.active);
}
#[test]
fn clock_changes_take_effect_mid_step_and_fit_scales_rate() {
    let mut s = sample();
    s.set_param(Fit as usize, 1.);
    play(&mut s, 60);
    render(&mut s, 500);
    let mut b = vec![0.; 500];
    s.process(&ProcessContext { tempo: 240., ..Default::default() }, &mut b);
    assert_eq!(s.voice.pos, 1000.);
    render(&mut s, 1);
    assert_eq!(s.voice.step, 1);
    let mut direct = sample();
    direct.load_shared_sample(16000, 2, Arc::new([0.5f32, -0.5].repeat(16000)));
    play(&mut direct, 36);
    let stereo = render(&mut direct, 16);
    assert_eq!(direct.voice.pos, 32.);
    assert!(stereo[30] > 0. && stereo[31] < 0.);
}
#[test]
fn echo_tail_and_reset() {
    let mut s = sample();
    s.set_param(Echo as usize, 1.);
    play(&mut s, 36);
    let out = render(&mut s, 3100);
    assert_eq!(out[5000], 0.);
    assert!(out[6100] > 0.);
    s.reset();
    assert!(render(&mut s, 6400).iter().all(|x| *x == 0.));
}
#[test]
fn bad_pcm_and_empty_crop_are_silent() {
    let mut s = sample();
    s.load_sample(8000, 1, Arc::from(vec![f32::NAN; 16000]));
    play(&mut s, 61);
    assert!(render(&mut s, 1000).iter().all(|x| *x == 0.));
    let mut s = sample();
    s.set_param(Start as usize, 1.);
    play(&mut s, 36);
    assert!(render(&mut s, 500).iter().all(|x| *x == 0.));
}

#[test]
fn boundary_retrigger_does_not_accumulate_the_previous_attack() {
    let mut s = sample();
    s.load_sample(8000, 1, Arc::from(vec![0.5; 1600]));
    s.set_param(Gain as usize, 0.);
    for _ in 0..64 {
        play(&mut s, 36);
        assert!(render(&mut s, 1)[0] <= 0.5);
    }
}

#[test]
fn boundary_reverse_half_speed_holds_first_frame_inside_slice() {
    let mut s = sample();
    s.load_sample(8000, 1, Arc::from([1., 1., -1., -1.]));
    s.set_param(SliceBy as usize, 3.);
    s.load_sample_slices(Some(Arc::from([0.5])));
    s.set_param(Reverse as usize, 1.);
    s.set_param(Speed as usize, 0.5);
    play(&mut s, 37);
    render(&mut s, 3);
    assert_eq!(s.sample_position(), Some(0.5));
    assert!(render(&mut s, 1)[0] < 0.);
    assert_eq!(render(&mut s, 1)[0], 0.);
}

#[test]
fn boundary_loop_period_has_no_inserted_silent_frame() {
    for reverse in [0., 1.] {
        let mut s = sample();
        s.load_sample(8000, 1, Arc::from([0.1, 0.2, 0.3, 0.4]));
        s.set_param(Playback as usize, 2.);
        s.set_param(Reverse as usize, reverse);
        play(&mut s, 36);
        let first = render(&mut s, 4);
        assert_eq!(render(&mut s, 4), first);
    }
}

#[test]
fn boundary_fractional_marker_keeps_adjacent_impulse_out() {
    for reverse in [0., 1.] {
        let mut s = sample();
        s.load_sample(8000, 1, Arc::from([0., 1., 0., 0.]));
        s.set_param(SliceBy as usize, 3.);
        s.load_sample_slices(Some(Arc::from([0.475])));
        s.set_param(Reverse as usize, reverse);
        play(&mut s, 37);
        assert!(render(&mut s, 4).iter().all(|v| *v == 0.));
    }
}

#[test]
fn boundary_retrigger_after_complete_slice_leaves_silent_neighbor_silent() {
    for reverse in [0., 1.] {
        let mut s = sample();
        s.load_sample(8000, 1, Arc::from([1., 1., 0., 0.]));
        s.set_param(SliceBy as usize, 3.);
        s.load_sample_slices(Some(Arc::from([0.5])));
        s.set_param(Reverse as usize, reverse);
        play(&mut s, 36);
        assert!(render(&mut s, 2).iter().all(|x| *x > 0.));
        play(&mut s, 37);
        assert!(render(&mut s, 2).iter().all(|x| *x == 0.));
    }
}

#[test]
fn exact_resampled_impulse_end_does_not_bleed_on_retrigger() {
    // Ten milliseconds of source at half speed must finish in exactly 20 ms.
    let mut failures = Vec::new();
    for source_rate in [44100_u32, 48000, 96000] {
        let frames = source_rate as usize / 100;
        for rate in [44100, 48000, 96000] {
            let mut s = BreakLab::with_rate(rate as f64).unwrap();
            for reverse in [false, true] {
                let mut pcm = vec![0.; frames * 2];
                pcm[if reverse { 0 } else { frames - 1 }] = 1.;
                s.load_sample(source_rate, 1, Arc::from(pcm));
                s.set_param(SliceBy as usize, 3.);
                s.load_sample_slices(Some(Arc::from([0.5])));
                s.set_param(Reverse as usize, f64::from(reverse));
                s.set_param(Speed as usize, 0.5);
                for _ in 0..3 {
                    play(&mut s, 36);
                    let hit = render(&mut s, rate / 50);
                    assert!(*hit.last().unwrap() > 0.);
                    let head = s.sample_position();
                    play(&mut s, 37);
                    let bleed = render(&mut s, 8).into_iter().fold(0_f32, f32::max);
                    if head.is_some() || bleed > 0. {
                        failures.push((source_rate, rate, reverse, head, bleed));
                        break;
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn rapid_alternating_impulse_retriggers_stay_bounded_at_device_rates() {
    for rate in [44100, 48000, 96000] {
        let mut s = BreakLab::with_rate(f64::from(rate)).unwrap();
        let mut pcm = vec![0.; 512];
        pcm[0] = 1.;
        pcm[511] = -1.;
        s.load_sample(48000, 1, Arc::from(pcm));
        s.set_param(SliceBy as usize, 3.);
        s.load_sample_slices(Some(Arc::from([0.5])));
        s.set_param(Speed as usize, 0.5);
        s.set_param(Gain as usize, 0.);
        for i in 0..256 {
            let reverse = i % 2 == 1;
            s.set_param(Reverse as usize, f64::from(reverse));
            play(&mut s, if reverse { 37 } else { 36 });
            assert_eq!(s.sample_position(), Some(if reverse { 511. / 512. } else { 0. }));
            let hit = render(&mut s, 1 + i % 3);
            assert!(hit.iter().all(|v| v.is_finite() && v.abs() <= 1.));
        }
    }
}

#[test]
fn muted_vocal_leader_silences_answers_even_when_their_slots_are_set() {
    for key in [60, 62] {
        let mut s = sample();
        s.set_param(Style as usize, 4.);
        for (slot, number) in [0., 7., 0., 9.].into_iter().enumerate() {
            s.set_param(Step01 as usize + slot, number);
        }
        play(&mut s, key);
        assert!(render(&mut s, 4000).iter().all(|x| *x == 0.));
        assert!(render(&mut s, 100).iter().any(|x| *x != 0.));
    }
}

#[test]
fn free_pattern_clock_keeps_the_project_beat_grid_and_corrections() {
    let mut s = sample();
    s.set_context(&ProcessContext { tempo: 120., ..Default::default() });
    s.set_param(SliceBy as usize, 1.);
    s.set_param(Sensitivity as usize, 0.4);
    s.set_param(Bpm as usize, 180.);
    for sync in [0., 1.] {
        s.set_param(Sync as usize, sync);
        play(&mut s, 37);
        assert_eq!(s.voice.lo, 4000.);
        let waveform: Vec<_> = suhina_device_sdk::sample_instrument::PARAMS
            .iter()
            .map(|p| INFO.param_index(&p.id).and_then(|i| s.param(i)).unwrap_or(p.default))
            .collect();
        let identity = suhina_device_sdk::sample_instrument::SliceAnalysis::identity(&waveform, 16000, 8000., 0.25);
        let mut moved = Some(Arc::new(SampleEdits::new(vec![0.3], vec![(1, identity)]).unwrap()));
        s.swap_sample_edits(&mut moved);
        play(&mut s, 37);
        assert_eq!(s.voice.lo, 4800.);
        s.swap_sample_edits(&mut moved);
        play(&mut s, 37);
        assert_eq!(s.voice.lo, 4000.);
        play(&mut s, 60);
        render(&mut s, 800);
        assert_eq!(s.voice.step, usize::from(sync == 0.));
    }
}

#[test]
fn indexed_auditions_bypass_shortcuts_without_remapping_keys() {
    let mut s = sample();
    s.set_param(Sensitivity as usize, 1.);
    for root in [36., 44.] {
        s.set_param(Root as usize, root);
        for index in 23..=28 {
            s.reset();
            assert!(s.audition_slice(index, 1.));
            assert!(!s.voice.pattern);
            assert_eq!(s.voice.lo, (index * 500) as f64);
            assert_eq!(s.voice.hi, ((index + 1) * 500) as f64);
            assert!(render(&mut s, 500).iter().any(|x| *x > 0.));
            assert!(render(&mut s, 10).iter().all(|x| *x == 0.));
        }
        for key in 60..=63 {
            play(&mut s, key);
            assert!(s.voice.pattern);
        }
    }
    s.set_param(SliceBy as usize, 3.);
    s.load_sample_slices(Some(Arc::from((1..128).map(|i| f64::from(i) / 128.).collect::<Vec<_>>())));
    for index in [92, 100, 127] {
        assert!(s.audition_slice(index, 1.));
        assert_eq!(s.voice.lo, (125 * index) as f64);
    }
    assert!(!s.audition_slice(128, 1.));
    assert!(!s.audition_slice(0, f32::NAN));
    assert_eq!(s.voice.lo, 15875.);
}

#[test]
fn replacement_discards_old_pins_manual_slices_and_echo() {
    let mut s = sample();
    s.set_param(Echo as usize, 1.);
    s.set_param(SliceBy as usize, 3.);
    s.load_sample_slices(Some(Arc::from([0.125])));
    let original = Arc::new(SampleEdits::new(vec![0.25], vec![]).unwrap());
    s.load_sample_edits(Some(original.clone()));
    assert!(s.audition_slice(1, 1.));
    assert_eq!(s.voice.lo, 4000.);
    assert!(render(&mut s, 500).iter().any(|v| *v > 0.));
    s.load_shared_sample(16000, 2, Arc::new(vec![0_f32; 16000]));
    assert_eq!(s.sample_position(), None);
    assert!(!s.audition_slice(1, 1.));
    assert!(s.audition_slice(0, 1.));
    assert_eq!(s.voice.hi, 8000.);
    assert!(render(&mut s, 5000).iter().all(|v| *v == 0.));
    s.load_sample(8000, 1, Arc::from(vec![0.25; 16000]));
    s.load_sample_edits(Some(original));
    assert!(s.audition_slice(1, 1.));
    assert_eq!(s.voice.lo, 4000.);
}

#[test]
fn triplets_land_every_sixth_beat_and_wrap_on_the_meter() {
    for (meter, pairs) in [(0., 8), (1., 7), (2., 5)] {
        for block in [31, 512] {
            let mut s = sample();
            let mut pcm = vec![0.; 16000];
            for x in pcm.iter_mut().step_by(1000) {
                *x = 1.;
            }
            s.load_sample(8000, 1, Arc::from(pcm));
            s.set_param(Sync as usize, 0.);
            s.set_param(Bpm as usize, 100.);
            s.set_param(Meter as usize, meter);
            s.set_param(Grid as usize, 1.);
            s.set_param(Swing as usize, 1.);
            play(&mut s, 60);
            let mut b = vec![0.; 2 * (2400 * pairs + 1)];
            for chunk in b.chunks_mut(2 * block) {
                s.process(&ProcessContext::default(), chunk);
            }
            let onsets: Vec<_> = b.iter().step_by(2).enumerate().filter_map(|(i, x)| (*x > 0.).then_some(i)).collect();
            assert_eq!(onsets, (0..=pairs * 3).map(|i| i * 800).collect::<Vec<_>>());
            assert_eq!(s.voice.step, 0);
        }
    }
}

#[test]
fn groove_anchors_pitch_and_live_roll_override() {
    for shift in [-12., 12.] {
        let mut s = sample();
        s.set_param(Kick as usize, 3.);
        s.set_param(Snare as usize, 7.);
        s.set_param(Stutter as usize, 2.);
        s.set_param(StrikePitch as usize, shift);
        play(&mut s, 60);
        assert_eq!(s.voice.lo, 2000.);
        assert_eq!(s.readouts().unwrap()[0], 2.);
        render(&mut s, 501);
        assert_eq!(s.voice.pos, 2000. + (shift / 12.).exp2());
        render(&mut s, 3500);
        assert_eq!(s.voice.lo, 6000.);
        s.set_param(Stutter as usize, 1.);
        play(&mut s, 61);
        render(&mut s, 3001);
        assert_eq!(s.readouts().unwrap()[0], 4.);
    }
}

#[test]
fn releasing_a_waveform_preview_never_cuts_a_replacement_performance_key() {
    let mut s = sample();
    s.set_param(Sensitivity as usize, 1.);
    for key in 60..=63 {
        assert!(SampleSource::audition_slice(&mut s, usize::from(key - 36), 1., 120.));
        assert!(s.voice.audition && !s.voice.pattern);
        play(&mut s, key);
        SampleSource::release_slice(&mut s);
        assert!(s.voice.active && s.voice.pattern && !s.voice.audition);
        assert!(render(&mut s, 100).iter().any(|v| *v != 0.));
    }
}
