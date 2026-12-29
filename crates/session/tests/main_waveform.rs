// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Main's waveform: its bands, its place in the arrangement and what it follows.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde_json::json;
use suhina_model::*;
use suhina_session::{BandPeak, MainWaveform, Session};
use suhina_test_support::{ProjectBuilder, sine};

use crate::support::run;

const RATE: u32 = 48_000;

/// Two audio tracks at 120 BPM, four beats each: "Low" plays 80 Hz and "High" 8 kHz.
fn session() -> Session {
    let region = |file: &str| AudioRegion {
        sample_rate: Some(RATE),
        channels: Some(1),
        duration_seconds: Some(2.0),
        ..AudioRegion::new(file)
    };
    let project = ProjectBuilder::new()
        .tempo(120.0)
        .audio_track(1, "Low")
        .audio_track(2, "High")
        .midi_track(3, "Synth")
        .midi_track(4, "Rest")
        .notes(3, "Notes", 4.0, vec![Note::new(0.0, 2.0, 60, 1.0)])
        .notes(4, "Nothing", 4.0, Vec::new())
        .bus_track(9, "Main", ChannelRole::Master)
        .audio(1, "Low", 4.0, region("low.wav"))
        .audio(2, "High", 4.0, region("high.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .clip(2, Clip::new(ContentId(2), 0.0, 4.0))
        .clip(3, Clip::new(ContentId(3), 0.0, 4.0))
        .clip(4, Clip::new(ContentId(4), 0.0, 4.0))
        .build();
    let mut pool = suhina_engine::AudioPool::new();
    for (name, hz) in [("low.wav", 80.0), ("high.wav", 8_000.0)] {
        let samples = sine(hz, f64::from(RATE), RATE as usize * 2, 0.5);
        pool.files.insert(name.into(), Arc::new(suhina_engine::AudioData { sample_rate: RATE, channels: 1, samples }));
    }
    let mut session = Session::new(project);
    session.set_audio(pool);
    session
}

#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn render(session: &mut Session) -> MainWaveform {
    session.main_waveform_job(false).render(&AtomicBool::new(false)).unwrap().unwrap()
}

/// The middle of the clips, away from the filters' first moments and the clips' ends.
fn middle(waveform: &MainWaveform) -> BandPeak {
    waveform.between(1.0, 3.0)
}

#[test]
fn the_main_waveform_tells_low_from_high_and_follows_solo_mute_and_the_fader() {
    let mut session = session();
    let mix = middle(&render(&mut session));
    assert!(mix.low > 0.05 && mix.high > 0.05 && mix.mid < mix.low * 0.1, "{mix:?}");

    run(&mut session, "track.setSolo", json!({ "tracks": ["Low"], "solo": true })).unwrap();
    let low = middle(&render(&mut session));
    assert!(low.low > 0.05 && low.high < low.low * 0.01 && low.mid < low.low * 0.1, "{low:?}");

    run(&mut session, "track.setSolo", json!({ "tracks": ["High"], "solo": true, "exclusive": true })).unwrap();
    let high = middle(&render(&mut session));
    assert!(high.high > 0.05 && high.low < high.high * 0.01 && high.mid < high.high * 0.1, "{high:?}");

    // The solo ended, the whole mix is back.
    run(&mut session, "track.setSolo", json!({ "tracks": ["High"], "solo": false })).unwrap();
    assert_eq!(middle(&render(&mut session)), mix);

    run(&mut session, "track.setMute", json!({ "tracks": ["Low"], "mute": true })).unwrap();
    assert!(middle(&render(&mut session)).low < 0.001);
    run(&mut session, "track.setMute", json!({ "tracks": ["Low"], "mute": false })).unwrap();
    run(&mut session, "mixer.setMainVolume", json!({ "db": -6.0 })).unwrap();
    let quiet = middle(&render(&mut session));
    assert!((quiet.full / mix.full - 0.501).abs() < 0.01, "{quiet:?} {mix:?}");
}

/// The peaks are counted in beats, so a clip after a tempo change is where the timeline shows it.
#[test]
fn the_main_waveform_lines_up_with_the_beats_through_a_tempo_change() {
    let mut session = session();
    run(&mut session, "track.delete", json!({ "tracks": ["High"] })).unwrap();
    let clip = session.project().arrangement.lanes[0].clips[0].id.0;
    run(&mut session, "clip.move", json!({ "clip": clip, "start": 16 })).unwrap();
    run(&mut session, "tempo.addPoint", json!({ "beat": 8, "bpm": 60 })).unwrap();
    let waveform = render(&mut session);
    assert_eq!(waveform.between(0.0, 15.9).full, 0.0);
    assert!(waveform.between(16.0, 17.0).low > 0.05);
    assert_eq!(waveform.between(500.0, 600.0), BandPeak::default(), "past the end");
    assert_eq!(waveform.between(f64::NAN, 1.0), BandPeak::default());
}

/// An edit that is not heard leaves the snapshot the same, so nothing renders again; a cancelled
/// render gives nothing; an empty arrangement has no peaks.
#[test]
fn the_main_waveform_is_rendered_again_only_for_what_is_heard() {
    let mut session = session();
    let (stamp, job) = (session.main_waveform_stamp(), session.main_waveform_job(false));
    assert_eq!(session.main_waveform_stamp(), stamp, "a snapshot changes nothing");
    run(&mut session, "marker.add", json!({ "beat": 4, "name": "Drop" })).unwrap();
    assert_ne!(session.main_waveform_stamp(), stamp);
    assert!(session.main_waveform_job(false).sounds_like(&job));
    run(&mut session, "track.setSolo", json!({ "tracks": ["Low"], "solo": true })).unwrap();
    assert!(!session.main_waveform_job(false).sounds_like(&job));
    assert_eq!(session.project().arrangement.markers.len(), 1, "the project keeps its markers");

    assert!(job.render(&AtomicBool::new(true)).unwrap().is_none());
    let empty = render(&mut Session::new(Project::default()));
    assert!(empty.between(0.0, 100.0).full == 0.0);
}

/// Each clip's sound is taken after its track's effects and before its fader, mute and solo, so it
/// shows what the track makes of it; a MIDI clip has the sound its instrument plays.
#[test]
fn clips_are_summed_up_after_their_tracks_effects_and_instruments() {
    let mut session = session();
    run(&mut session, "device.add", json!({ "track": "High", "id": "utility" })).unwrap();
    run(&mut session, "device.setParam", json!({ "track": "High", "device": 0, "param": "gain", "value": -12.0 }))
        .unwrap();
    run(&mut session, "device.add", json!({ "track": "Synth", "id": "subtractive" })).unwrap();
    let clip = session_clip(&session, 1);
    run(&mut session, "clip.move", json!({ "clip": clip, "start": 8 })).unwrap();
    run(&mut session, "track.setMute", json!({ "tracks": ["High"], "mute": true })).unwrap();
    let waveform = session.main_waveform_job(true).render(&AtomicBool::new(false)).unwrap().unwrap();
    let [low, high, synth, rest] = [0, 1, 2, 3].map(|lane| waveform.clip(ClipId(session_clip(&session, lane))));
    let low = low.unwrap().between(1.0, 3.0, 0.0);
    assert!(low.low > 0.05 && low.high < low.low * 0.01, "{low:?}");
    let high = high.unwrap();
    let loud = high.between(1.0, 3.0, 0.0);
    assert!(loud.high > 0.05 && loud.low < loud.high * 0.01, "muted, and still what it sounds like: {loud:?}");
    // Six samples a cycle miss the sine's top: 0.866 of it.
    assert!((loud.full / low.full - 0.251 * 0.866).abs() < 0.01, "12 dB down after its device: {loud:?} {low:?}");
    // Trimmed by a beat since: the sound stays where it was in the clip.
    assert_eq!(high.between(1.0, 2.0, 0.0), high.between(0.0, 1.0, 1.0));
    assert_eq!(high.between(4.5, 5.0, 0.0), BandPeak::default(), "past the clip");
    assert!(synth.unwrap().between(0.0, 1.0, 0.0).full > 0.01, "a MIDI clip has its instrument's sound");
    assert!(rest.is_none(), "a clip without notes makes none");

    // Asked for Main alone, nothing is kept of the tracks, and that is not enough for clips.
    let main = session.main_waveform_job(false);
    assert!(main.render(&AtomicBool::new(false)).unwrap().unwrap().clip(ClipId(session_clip(&session, 0))).is_none());
    assert!(!session.main_waveform_job(true).sounds_like(&main));
    assert!(main.sounds_like(&session.main_waveform_job(true)));
}

/// The parts a render gives on its way are the start of what it ends with, whenever they come.
#[test]
fn a_render_in_parts_ends_with_the_whole() {
    let mut session = session();
    let job = session.main_waveform_job(true);
    let mut parts = Vec::new();
    let whole = job.render_in_parts(&AtomicBool::new(false), |part| parts.push(part)).unwrap().unwrap();
    assert_eq!(whole, job.render(&AtomicBool::new(false)).unwrap().unwrap());
    let calls = std::cell::Cell::new(0);
    let resumed = job
        .render_interactive(
            || {
                calls.set(calls.get() + 1);
                if calls.get() == 10 {
                    std::thread::sleep(std::time::Duration::from_millis(30));
                }
                false
            },
            |_| {},
        )
        .unwrap()
        .unwrap();
    assert!(calls.get() > 10);
    assert_eq!(whole, resumed);
    let stop = calls.get() / 2;
    calls.set(0);
    assert!(
        job.render_interactive(
            || {
                calls.set(calls.get() + 1);
                calls.get() >= stop
            },
            |_| {}
        )
        .unwrap()
        .is_none()
    );
    for part in parts {
        // The last peak was still being gathered.
        let known = part.peaks.len().saturating_sub(1);
        assert_eq!(part.peaks[..known], whole.peaks[..known]);
    }
}

fn session_clip(session: &Session, lane: usize) -> u32 {
    session.project().arrangement.lanes[lane].clips[0].id.0
}

#[test]
fn main_key_follows_the_solo_bus() {
    let mut session = session();
    let mut pool = suhina_engine::AudioPool::new();
    for (name, root) in [("low.wav", 261.626), ("high.wav", 293.665)] {
        let samples = (0..RATE * 2)
            .map(|i| {
                let t = f64::from(i) * std::f64::consts::TAU / f64::from(RATE);
                [0., 4., 7.].map(|n| (t * root * 2f64.powf(n / 12.)).sin() as f32 * 0.15).iter().sum()
            })
            .collect();
        pool.files.insert(name.into(), Arc::new(suhina_engine::AudioData { sample_rate: RATE, channels: 1, samples }));
    }
    session.set_audio(pool);
    for (track, name) in [("Low", "C major"), ("High", "D major")] {
        run(&mut session, "track.setSolo", json!({ "tracks": [track], "solo": true, "exclusive": true })).unwrap();
        let job = session.main_waveform_job(false);
        assert_eq!(job.main_key(&AtomicBool::new(false)).unwrap().unwrap().name, name);
        assert!(job.main_key(&AtomicBool::new(true)).unwrap().is_none());
    }
}

#[test]
fn the_main_tempo_uses_continuous_audio_and_is_independent_of_the_key() {
    let project = ProjectBuilder::new()
        .tempo(120.)
        .audio_track(1, "Click")
        .bus_track(9, "Main", ChannelRole::Master)
        .audio(1, "Click", 36., AudioRegion::new("click.wav"))
        .clip(1, Clip::new(ContentId(1), 0., 36.))
        .build();
    let mut samples = vec![0.; 18 * RATE as usize];
    for n in 0..38 {
        let start = 1000 + n * 22500;
        samples[start..start + 240].fill(0.5);
    }
    let data = Arc::new(AudioData { sample_rate: RATE, channels: 1, samples });
    let source = suhina_session::MusicEstimate::source(&data);
    assert_eq!(source.bpm, Some(128.));
    assert!(source.key.is_none());
    let mut pool = suhina_engine::AudioPool::new();
    pool.files.insert("click.wav".into(), data);
    let mut session = Session::new(project);
    session.set_audio(pool);
    let job = session.main_waveform_job(false);
    let main = job.main_music(&AtomicBool::new(false)).unwrap();
    assert_eq!(main.bpm, source.bpm);
    assert!(main.key.is_none());
    assert!(job.main_music(&AtomicBool::new(true)).unwrap().bpm.is_none());
}

/// Opt-in regression check on a local, disposable project copy. No audio is exported.
#[test]
#[ignore = "requires PRESSURE_WAVEFORM_FIXTURE pointing to a local project copy"]
fn private_project_renders_to_completion_without_losing_progress() {
    let path = std::path::PathBuf::from(std::env::var_os("PRESSURE_WAVEFORM_FIXTURE").unwrap());
    let (mut session, mut warnings) = Session::open(&path).expect("open waveform fixture");
    warnings.extend(suhina_session::Projects::new().load_audio(&mut session));
    let job = session.main_waveform_job(true);
    let mut last = 0;
    let mut parts = 0;
    let result = job
        .render_interactive(
            || false,
            |part| {
                assert!(part.peaks.len() >= last);
                last = part.peaks.len();
                parts += 1;
                if parts % 20 == 0 {
                    eprintln!("progress={last}");
                }
            },
        )
        .unwrap()
        .unwrap();
    assert!(!result.peaks.is_empty() && result.peaks.len() >= last);
    assert!(result.peaks.iter().any(|p| p.full > 0.0));
    eprintln!(
        "peaks={} parts={parts} open_warnings={} render_notices={}",
        result.peaks.len(),
        warnings.len(),
        result.notices.len()
    );
}
