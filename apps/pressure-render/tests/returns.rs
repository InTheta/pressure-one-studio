// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Return channels through the real worker process, one private directory per render.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

const RATE: usize = 48_000;

/// Where the click is: past the short fade at the start of a clip.
const CLICK: f64 = 0.1;

/// One second of 16-bit stereo: silence around a single sample at half scale.
fn click() -> String {
    let mut out = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(&mut out, spec).unwrap();
    for i in 0..RATE * 2 {
        writer.write_sample(if i / 2 == RATE / 10 { 16384_i16 } else { 0 }).unwrap();
    }
    writer.finalize().unwrap();
    STANDARD.encode(out.into_inner())
}

/// The mix as 24-bit samples, left channel first, or `None` when the worker refuses it.
/// `stems` are changes to a unity stem that plays the click.
fn play(stems: &[Value], rest: Value) -> Option<Vec<f32>> {
    static RUN: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pressure-returns-{}-{}",
        std::process::id(),
        RUN.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let audio = click();
    let tracks: Vec<Value> = stems
        .iter()
        .map(|change| {
            let mut stem = json!({"audio": audio, "gain": 1.0, "mute": false, "solo": false});
            stem.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            stem
        })
        .collect();
    let mut mix = json!({"tracks": tracks, "format": "flac"});
    mix.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
    let mut child = Command::new(env!("CARGO_BIN_EXE_pressure-render"))
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(mix.to_string().as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    let samples = output.status.success().then(|| {
        let path = dir.join("result.flac");
        std::fs::write(&path, &output.stdout).unwrap();
        suhina_media::decode_file(&path).unwrap().samples.to_vec()
    });
    std::fs::remove_dir_all(&dir).unwrap();
    samples
}

fn delay(gain: f64, mute: bool) -> Value {
    json!({"type": "delay", "gain": gain, "mute": mute, "params": {"time": 0.25, "feedback": 0.5}})
}

fn reverb(decay: f64) -> Value {
    json!({"type": "reverb", "gain": 1.0, "mute": false, "params": {"decay": decay, "predelay": 0.02}})
}

/// The loudest left sample within a millisecond of `seconds` after the click.
fn at(samples: &[f32], seconds: f64) -> f32 {
    let frame = ((CLICK + seconds) * RATE as f64).round() as usize;
    let near = samples.iter().step_by(2).skip(frame.saturating_sub(48)).take(97);
    near.fold(0.0, |most, s| most.max(s.abs()))
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.001, "{a} is not {b}");
}

#[test]
fn saved_tempo_sets_echo_spacing_without_moving_the_clips() {
    // Source click at 0.1 s, 0.05 s into a clip placed at 0.25 s.
    let stems = [json!({"clips":[{"start":0.25,"offset":0.05,"length":0.5}]})];
    let master = json!({"chain":[{"id":"airlift","params":{"effect":2,"amount":1.0},"bypass":false}]});
    for bpm in [20.0, 92.5, 120.0, 400.0] {
        let dry = play(&stems, json!({"tempo":bpm})).unwrap();
        assert_eq!(dry.len(), RATE * 3 / 2);
        near(at(&dry, 0.2), 0.5);
    }
    let legacy = play(&stems, json!({"master":master})).unwrap();
    let wet = play(&stems, json!({"tempo":120,"master":master})).unwrap();
    // AirLift Throw repeats after three quarters of a beat. Old requests keep the 60 BPM default.
    near(at(&legacy, 0.2 + 0.375), 0.0);
    assert!(at(&legacy, 0.2 + 0.75) > 0.1);
    near(at(&wet, 0.2), 0.5);
    assert!(at(&wet, 0.2 + 0.375) > 0.1);
    for bpm in [json!(19.9), json!(400.1), json!("120"), Value::Null] {
        assert!(play(&stems, json!({"tempo":bpm})).is_none());
    }
}

#[test]
fn a_delay_return_repeats_post_fader_sends_at_its_level_and_rings_out() {
    let out = play(&[json!({"gain": 0.8, "sends": [0.5]})], json!({"returns": [delay(0.5, false)]})).unwrap();
    // Click 0.5 x fader 0.8, then x send 0.5 x return 0.5, halved by the feedback each time.
    // returns-browser.test.mjs expects the same numbers from the browser.
    near(at(&out, 0.0), 0.4);
    for (repeat, level) in [0.1, 0.05, 0.025, 0.0125, 0.00625].into_iter().enumerate() {
        near(at(&out, 0.25 * (repeat + 1) as f64), level);
    }
    assert_eq!(at(&out, 0.125), 0.0);
    assert!(out.len() > RATE * 2 * 2 && out.len() < RATE * 2 * 10, "rings past the clip, then stops");
}

#[test]
fn mute_solo_and_silent_sends_reach_the_return() {
    let returns = json!({"returns": [delay(1.0, false)]});
    let heard = |stems: &[Value]| at(&play(stems, returns.clone()).unwrap(), 0.25);
    near(heard(&[json!({"sends": [1.0]})]), 0.5);
    near(heard(&[json!({"sends": [1.0], "mute": true})]), 0.0);
    near(heard(&[json!({"sends": [1.0], "gain": 0.0})]), 0.0);
    near(heard(&[json!({"sends": [1.0]}), json!({"solo": true})]), 0.0);
    near(heard(&[json!({"sends": [1.0], "solo": true}), json!({"sends": [1.0]})]), 0.5);
    near(heard(&[json!({"sends": [1.0]}), json!({"sends": [0.5]})]), 0.75);
}

#[test]
fn an_unused_or_muted_return_leaves_the_mix_as_it_was() {
    let dry = play(&[json!({})], json!({})).unwrap();
    assert_eq!(dry.len(), RATE * 2);
    for (stem, bus) in [
        (json!({}), delay(1.0, false)),
        (json!({"sends": [0.0]}), delay(1.0, false)),
        (json!({"sends": [1.0]}), delay(1.0, true)),
        (json!({"sends": [1.0]}), delay(0.0, false)),
    ] {
        assert_eq!(play(&[stem], json!({"returns": [bus]})).unwrap(), dry);
    }
}

#[test]
fn returns_pass_through_the_main_chain_and_mix_with_each_other() {
    let master = json!({"maximizer": {"threshold": -1.0, "ceiling": -1.0}});
    let stems = [json!({"sends": [1.0, 0.0]}), json!({"sends": [0.0, 1.0]})];
    let returns = json!([delay(1.0, false), delay(1.0, false)]);
    let out = play(&stems, json!({"returns": returns})).unwrap();
    near(at(&out, 0.25), 1.0);
    let limited = play(&stems, json!({"returns": returns, "master": master})).unwrap();
    assert!(at(&limited, 0.25) < 0.9 && at(&limited, 0.25) > 0.5);
}

#[test]
fn invalid_returns_and_sends_are_refused() {
    let with = |key: &str, value: Value| {
        let mut bus = delay(1.0, false);
        bus.as_object_mut().unwrap().insert(key.into(), value);
        bus
    };
    for bus in [
        with("type", json!("compressor")),
        with("gain", json!(1.51)),
        with("gain", json!(-0.1)),
        with("path", json!("x")),
        with("params", json!({"time": 0.25})),
        with("params", json!({"time": 2.1, "feedback": 0.5})),
        with("params", json!({"time": 0.25, "feedback": 0.91})),
        with("params", json!({"time": 0.25, "mix": 0.5})),
    ] {
        assert!(play(&[json!({"sends": [1.0]})], json!({"returns": [bus]})).is_none());
    }
    for sends in [json!([]), json!([1.1]), json!([-0.1]), json!([0.5, 0.5])] {
        assert!(play(&[json!({"sends": sends})], json!({"returns": [delay(1.0, false)]})).is_none());
    }
    assert!(play(&[json!({"sends": [1.0]})], json!({})).is_none());
    assert!(play(&[json!({})], json!({"returns": vec![delay(1.0, false); 5]})).is_none());
}

/// The browser's room is fitted to these energies (accounts/returns.test.mjs). A change of the
/// reverb that moves them needs a new fit in site/mobile/returns.mjs.
#[test]
fn a_reverb_return_has_the_decay_and_energy_the_browser_is_fitted_to() {
    for (decay, expected) in [(0.2, 0.006), (1.0, 0.0598), (1.8, 0.1341), (5.0, 0.433)] {
        let out = play(&[json!({"sends": [1.0]})], json!({"returns": [reverb(decay)]})).unwrap();
        let energy = |from: f64| -> f64 {
            let frame = ((CLICK + from) * RATE as f64).round() as usize + 1;
            // For a click at full scale.
            out.iter().skip(frame * 2).map(|s| (f64::from(*s) * 2.0).powi(2)).sum()
        };
        let level = 10.0 * (energy(0.0) / expected).log10();
        assert!(level.abs() < 0.5, "{decay} s is {level} dB off");
        let half = 10.0 * (energy(decay / 2.0) / energy(0.0)).log10();
        assert!((-37.0..-18.0).contains(&half), "{decay} s falls {half} dB by half");
    }
}
