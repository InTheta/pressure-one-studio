// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::{Value, json};
use suhina_media::write::{AudioFileSpec, AudioFormat, BitDepth, WriteMode, write_audio_file};

const SECOND: usize = RATE as usize;

/// Half a second of tone, then half a second that is silent.
fn hit() -> Vec<f32> {
    (0..SECOND).map(|i| if i < SECOND / 2 { (i as f32 * 0.05).sin() * 0.5 } else { 0.0 }).collect()
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let spec =
        hound::WavSpec { channels: 1, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::new(&mut out, spec).unwrap();
    for s in samples {
        writer.write_sample((s * 32767.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
    out.into_inner()
}

fn export(audio: &[u8], clips: Value, master: Value) -> Result<Vec<f32>> {
    let mix = serde_json::from_value(json!({
        "tracks": [{"audio": STANDARD.encode(audio), "gain": 1.0, "mute": false, "solo": false, "clips": clips}],
        "master": master,
    }))?;
    // Nextest runs tests in separate processes sharing one working directory.
    // Give each render its own empty directory, as the cloud worker does.
    static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let dir = std::env::temp_dir().join(format!("pressure-render-{}-{nanos}-{run}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let result = render(mix, &dir);
    std::fs::remove_dir_all(&dir)?;
    result
}

fn chain(id: &str, params: Value, bypass: bool) -> Value {
    json!({"chain": [{"id": id, "params": params, "bypass": bypass}]})
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |most, s| most.max(s.abs()))
}

/// A 44.1 kHz stereo MP3 without its first frame, the one with the LAME tag, and its length in
/// seconds by frame count, as the browser and the account service see it.
fn mp3_without_header(rate: suhina_media::write::Mp3Rate, samples: &[f32]) -> (Vec<u8>, f64) {
    static FILES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let file = FILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pressure-render-{}-{file}.mp3", std::process::id()));
    let spec = AudioFileSpec {
        format: AudioFormat::Mp3,
        depth: BitDepth::Pcm16,
        sample_rate: 44_100,
        dither: false,
        seed: 7,
        mp3_rate: rate,
        title: String::new(),
    };
    write_audio_file(&path, samples, &spec, WriteMode::Export { overwrite: true }).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    const KBPS: [usize; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    let size = |b: &[u8]| 144_000 * KBPS[usize::from(b[2] >> 4)] / 44_100 + usize::from(b[2] >> 1 & 1);
    bytes.drain(..size(&bytes));
    let (mut at, mut frames) = (0, 0);
    while at < bytes.len() {
        at += size(&bytes[at..]);
        frames += 1152;
    }
    assert_eq!(at, bytes.len());
    (bytes, f64::from(frames) / 44_100.0)
}

/// Loud noise, then a quiet tone: a variable bitrate's first frames are far larger than the rest.
fn noise_then_tone() -> Vec<f32> {
    let mut seed = 1u32;
    (0..44_100 * 5)
        .flat_map(|i| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = ((seed >> 16) as f32 / 32_768.0 - 1.0) * 0.8;
            [if i < 44_100 * 2 { noise } else { (i as f32 * 0.05).sin() * 0.5 }; 2]
        })
        .collect()
}

#[test]
fn an_mp3_without_a_header_exports_to_its_end_whole_or_split() {
    use suhina_media::write::Mp3Rate;
    for rate in [Mp3Rate::Vbr(2), Mp3Rate::Cbr(128)] {
        let (mp3, browser) = mp3_without_header(rate, &noise_then_tone());
        let frames = (browser * f64::from(RATE)).round() as usize;
        let split = |end: f64| {
            json!([{"start": 0.0, "offset": 0.0, "length": 1.0},
                {"start": 1.0, "offset": 1.0, "length": end - 1.0}])
        };
        for clips in [Value::Null, split(browser)] {
            let samples = export(&mp3, clips, json!({})).unwrap();
            assert_eq!(samples.len() / 2, frames, "{rate:?}");
            // The encoder pads the last frames with silence, so look just before them.
            let end = samples.len() - SECOND / 5;
            assert!(peak(&samples[end - SECOND / 10..end]) > 0.4, "{rate:?} loses its end");
        }
        // A browser may still count up to two frames more. The saved length is kept.
        let slack = MP3_END_FRAMES / 44_100.0;
        let longer = export(&mp3, split(browser + slack), json!({})).unwrap();
        assert_eq!(longer.len() / 2, ((browser + slack) * f64::from(RATE)).round() as usize);
        // A sliver after the decoded end is silent, not an error.
        let sliver = json!([{"start": 0.0, "offset": 0.0, "length": 1.0},
            {"start": 1.0, "offset": browser + 0.001, "length": 0.01}]);
        assert_eq!(peak(&export(&mp3, sliver, json!({})).unwrap()[SECOND * 2 + 960..]), 0.0);
        assert!(export(&mp3, split(browser + slack + 1.0 / 44_100.0), json!({})).is_err());
    }
}

#[test]
fn only_an_mp3_end_is_forgiven_and_only_by_two_frames() {
    let cut = |start, offset, length| Cut { start, offset, length };
    let slack = MP3_END_FRAMES / 44_100.0;
    assert_eq!(playable(&cut(0.0, 1.0, 1.0), 2.0, slack).unwrap(), Some(1.0));
    assert_eq!(playable(&cut(0.0, 1.0, 1.0 + slack), 2.0, slack).unwrap(), Some(1.0));
    assert_eq!(playable(&cut(0.0, 2.0, slack), 2.0, slack).unwrap(), None);
    for bad in [
        cut(0.0, 1.0, 1.0 + slack + 1.0 / 44_100.0),
        cut(0.0, 2.1, 0.01),
        cut(-0.1, 0.0, 1.0),
        cut(0.0, -0.1, 1.0),
        cut(0.0, 0.0, 0.0),
        cut(359.5, 0.0, 1.0),
        cut(f64::NAN, 0.0, 1.0),
        cut(0.0, f64::NAN, 1.0),
        cut(0.0, 0.0, f64::NAN),
        cut(0.0, 0.0, f64::INFINITY),
    ] {
        assert!(playable(&bad, 2.0, slack).is_err());
    }
    let past = json!([{"start": 0.0, "offset": 0.5, "length": 0.5 + 1.0 / f64::from(RATE)}]);
    assert!(export(&wav(&hit()), past, json!({})).is_err(), "a WAV has an exact length");
}

#[test]
fn reverb_and_echo_tails_ring_out_and_stop_at_silence() {
    let audio = wav(&hit()[..SECOND / 2]);
    let clip = json!([{"start": 0.0, "offset": 0.0, "length": 0.5}]);
    let dry = export(&audio, clip.clone(), json!({})).unwrap();
    assert_eq!(dry.len(), SECOND);
    for (id, params) in
        [("reverb", json!({})), ("delay", json!({})), ("dub-roll", json!({"echo": 1.0, "feedback": 0.45}))]
    {
        let wet = export(&audio, clip.clone(), chain(id, params.clone(), false)).unwrap();
        println!("{id} {} s", wet.len() as f64 / 96_000.0);
        assert!(wet.len() > dry.len() + SECOND, "{id} rings on");
        assert!(wet.len() < (TAIL_SECONDS + 1) * SECOND * 2, "{id} stops once it is silent");
        assert!(peak(&wet[dry.len()..]) > 0.01, "{id} is heard after the last clip");
        assert!(peak(&wet[wet.len() - 2..]) >= TAIL_SILENCE, "{id} ends on its last sound");
        assert!(peak(&wet[wet.len() - 960..]) < 0.001, "{id} is not cut while it is loud");
        assert_eq!(export(&audio, clip.clone(), chain(id, params, true)).unwrap(), dry, "{id} bypassed");
    }
}

#[test]
fn airlift_throw_repeats_after_the_clip_and_bypass_stays_dry() {
    let audio = wav(&hit()[..SECOND / 2]);
    let clip = json!([{"start": 0.0, "offset": 0.0, "length": 0.5}]);
    let dry = export(&audio, clip.clone(), json!({})).unwrap();
    let params = json!({"effect": 2, "amount": 1.0});
    let wet = export(&audio, clip.clone(), chain("airlift", params.clone(), false)).unwrap();
    assert!(wet.len() > dry.len() && peak(&wet[dry.len()..]) > 0.01);
    assert!(export(&audio, clip, chain("airlift", params, true)).unwrap() == dry);
}

#[test]
fn an_endless_tail_fades_out_at_the_limit() {
    let audio = wav(&hit()[..SECOND / 2]);
    let clip = json!([{"start": 0.0, "offset": 0.0, "length": 0.5}]);
    let wet = export(&audio, clip, chain("reverb", json!({"decay": 60.0}), false)).unwrap();
    let end = SECOND + TAIL_SECONDS * SECOND * 2;
    assert!(wet.len() <= end && wet.len() > end - SECOND);
    let fade = end - TAIL_FADE_SECONDS * SECOND * 2;
    assert!(peak(&wet[fade - SECOND..fade]) > 0.001, "still sounding when the fade starts");
    assert!(peak(&wet[wet.len() - 200..]) < 0.0001);
}

#[test]
fn a_trailing_silence_of_the_arrangement_is_kept() {
    let mut samples = vec![0.0; 40];
    finish_tail(&mut samples, 10);
    assert_eq!(samples.len(), 20);
    let mut samples = vec![0.0; 40];
    samples[25] = f32::NAN;
    finish_tail(&mut samples, 10);
    assert_eq!(samples.len(), 26);
}

#[test]
fn browser_catalog_matches_the_native_effects_and_every_default_is_accepted() {
    use suhina_device_api::Role;
    use suhina_device_registry::{DEVICES, is_file_device, listed_in_browser};
    let catalog = master::catalog();
    let effects = catalog.as_array().unwrap();
    let visible = |role| DEVICES.iter().filter(|d| d.role == role && listed_in_browser(&d.id)).count();
    println!(
        "{} registered, {} visible audio effects, {} instruments, {} MIDI effects, {} cloud inserts",
        DEVICES.len(),
        visible(Role::Effect),
        visible(Role::Instrument),
        visible(Role::MidiEffect),
        effects.len()
    );
    for device in DEVICES {
        let id = device.id.as_ref();
        let allowed = device.role == Role::Effect && listed_in_browser(id) && !is_file_device(id);
        let available = effects.iter().find(|d| d["id"] == id);
        assert_eq!(available.is_some(), allowed, "{id}");
        let params: serde_json::Map<_, _> =
            device.params.iter().map(|p| (p.id.to_string(), json!(p.default))).collect();
        let master: master::Master = serde_json::from_value(chain(id, Value::Object(params), false)).unwrap();
        assert_eq!(master.apply(&mut Project::default()).is_ok(), allowed, "{id}");
    }
}

/// A new effect with a tail has to join `TAILS`, or its end is cut off.
#[test]
fn every_other_effect_is_quiet_soon_after_its_input() {
    let audio = wav(&hit());
    let info = master::catalog();
    for id in info.as_array().unwrap().iter().filter_map(|d| d["id"].as_str()) {
        if master::TAILS.contains(&id) {
            continue;
        }
        let out = export(&audio, Value::Null, chain(id, json!({}), false)).unwrap();
        assert_eq!(out.len(), SECOND * 2, "{id} keeps the saved length");
        assert!(peak(&out[SECOND / 10 * 19..]) < 0.001, "{id} still sounds");
    }
}
