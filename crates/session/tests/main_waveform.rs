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
        .bus_track(9, "Main", ChannelRole::Master)
        .audio(1, "Low", 4.0, region("low.wav"))
        .audio(2, "High", 4.0, region("high.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .clip(2, Clip::new(ContentId(2), 0.0, 4.0))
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
    session.main_waveform_job().render(&AtomicBool::new(false)).unwrap().unwrap()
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
    let (stamp, job) = (session.main_waveform_stamp(), session.main_waveform_job());
    assert_eq!(session.main_waveform_stamp(), stamp, "a snapshot changes nothing");
    run(&mut session, "marker.add", json!({ "beat": 4, "name": "Drop" })).unwrap();
    assert_ne!(session.main_waveform_stamp(), stamp);
    assert!(session.main_waveform_job().sounds_like(&job));
    run(&mut session, "track.setSolo", json!({ "tracks": ["Low"], "solo": true })).unwrap();
    assert!(!session.main_waveform_job().sounds_like(&job));
    assert_eq!(session.project().arrangement.markers.len(), 1, "the project keeps its markers");

    assert!(job.render(&AtomicBool::new(true)).unwrap().is_none());
    let empty = render(&mut Session::new(Project::default()));
    assert!(empty.between(0.0, 100.0).full == 0.0);
}
