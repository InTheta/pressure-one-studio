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

/// The renderer writes to the current directory, which a process has only one of.
static RENDERING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn export(audio: &[u8], clips: Value, master: Value) -> Result<Vec<f32>> {
    let _one = RENDERING.lock().unwrap();
    render(serde_json::from_value(json!({
        "tracks": [{"audio": STANDARD.encode(audio), "gain": 1.0, "mute": false, "solo": false, "clips": clips}],
        "master": master,
    }))?)
}

fn chain(id: &str, params: Value, bypass: bool) -> Value {
    json!({"chain": [{"id": id, "params": params, "bypass": bypass}]})
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |most, s| most.max(s.abs()))
}

fn decoded_seconds(audio: &[u8]) -> f64 {
    let path = std::env::temp_dir().join(format!("pressure-render-decode-{}.mp3", std::process::id()));
    std::fs::write(&path, audio).unwrap();
    let data = suhina_media::decode_file(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    data.samples.len() as f64 / f64::from(data.channels) / f64::from(data.sample_rate)
}

/// A 44.1 kHz MP3 without its first frame, the one with the LAME tag, and its length in seconds
/// by frame count, as the browser and the account service see it. The native decoder estimates
/// the length from the first frames instead: the stream starts where that comes out one short.
fn mp3_without_header() -> (Vec<u8>, f64) {
    let path = std::env::temp_dir().join(format!("pressure-render-{}.mp3", std::process::id()));
    let samples: Vec<f32> = (0..44_100 * 5).flat_map(|i| [(i as f32 * 0.05).sin() * 0.5; 2]).collect();
    let spec = AudioFileSpec {
        format: AudioFormat::Mp3,
        depth: BitDepth::Pcm16,
        sample_rate: 44_100,
        dither: false,
        seed: 7,
        mp3_rate: Default::default(),
        title: String::new(),
    };
    write_audio_file(&path, &samples, &spec, WriteMode::Export { overwrite: true }).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    const KBPS: [usize; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    let size = |b: &[u8]| 144_000 * KBPS[usize::from(b[2] >> 4)] / 44_100 + usize::from(b[2] >> 1 & 1);
    let mut start = 0;
    if bytes.starts_with(b"ID3") {
        start = 10 + bytes[6..10].iter().fold(0, |n, b| n * 128 + usize::from(*b));
    }
    bytes.drain(..start + size(&bytes[start..]));
    let mut ends = vec![0];
    while let Some(at) = ends.last().copied().filter(|at| *at < bytes.len()) {
        ends.push(at + size(&bytes[at..]));
    }
    for first in 0..60 {
        let length = ((ends.len() - 1 - first) * 1152) as f64 / 44_100.0;
        let short = (length - decoded_seconds(&bytes[ends[first]..])) * 44_100.0;
        if (short - 1152.0).abs() < 0.5 {
            return (bytes.split_off(ends[first]), length);
        }
    }
    panic!("the decoder now counts every frame: the fixture no longer shows the difference");
}

#[test]
fn an_mp3_without_a_header_exports_when_split_at_the_browsers_end() {
    let (mp3, browser) = mp3_without_header();
    let native = decoded_seconds(&mp3);
    assert_eq!(((browser - native) * 44_100.0).round(), 1152.0);
    let split = |end: f64| json!([{"start": 0.0, "offset": 0.0, "length": 1.0}, {"start": 1.0, "offset": 1.0, "length": end - 1.0}]);
    let samples = export(&mp3, split(browser), json!({})).unwrap();
    assert_eq!(samples.len() / 2, (browser * f64::from(RATE)).round() as usize, "the saved length is kept");
    assert!(peak(&samples[SECOND * 2 + 4800..SECOND * 3]) > 0.4, "the second part plays");
    // A sliver after the decoded end is silent, not an error.
    let sliver = json!([{"start": 0.0, "offset": 0.0, "length": 1.0},
        {"start": 1.0, "offset": native + 0.001, "length": 0.01}]);
    assert_eq!(peak(&export(&mp3, sliver, json!({})).unwrap()[SECOND * 2 + 960..]), 0.0);
    assert!(export(&mp3, split(native + 2305.0 / 44_100.0), json!({})).is_err());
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
