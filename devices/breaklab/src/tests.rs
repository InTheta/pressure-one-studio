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
