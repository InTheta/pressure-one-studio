// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One request per process in an empty private directory. No project paths, plug-ins or commands.
use pressure_mix::{master, returns};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    sync::Arc,
};
use suhina_engine::{AudioPool, RenderInputs, RenderOptions, Renderer, model::*};

const RATE: u32 = 48_000;
/// Longest tail kept after the last clip, in seconds. accounts/render.mjs and
/// accounts/render-worker.mjs size their output limits for it.
const TAIL_SECONDS: usize = 30;
/// The end of the longest tail fades out, so an endless one does not stop with a click.
const TAIL_FADE_SECONDS: usize = 2;
/// Silence that ends a tail early. Longer than the gap between two echoes.
const TAIL_QUIET_SECONDS: usize = 8;
/// Sound below this level (−96 dBFS) does not lengthen the export.
const TAIL_SILENCE: f32 = 1.584_893_2e-5;
/// Two MPEG-1 Layer III frames. Without a Xing or LAME header a browser can count this much
/// more of an MP3 than the native decoder returns.
const MP3_END_FRAMES: f64 = 2304.0;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mix {
    format: Option<String>,
    #[serde(default = "legacy_tempo")]
    tempo: f64,
    tracks: Vec<Stem>,
    #[serde(default)]
    master: master::Master,
    #[serde(default)]
    returns: Vec<returns::Return>,
}

/// Earlier mixes had no tempo and the renderer interpreted one second as one beat.
fn legacy_tempo() -> f64 {
    60.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stem {
    audio: String,
    gain: f64,
    mute: bool,
    solo: bool,
    clips: Option<Vec<Cut>>,
    sends: Option<Vec<f64>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cut {
    start: f64,
    offset: f64,
    length: f64,
}

/// The part of a cut the decoded audio holds, or `None` when all of it lies past the end. Only
/// `slack` seconds past the end are forgiven.
fn playable(cut: &Cut, decoded: f64, slack: f64) -> Result<Option<f64>> {
    let end = cut.offset + cut.length;
    // Written so that a NaN fails too.
    let valid = cut.start >= 0.0
        && cut.offset >= 0.0
        && cut.length >= 1.0 / f64::from(RATE)
        && end <= decoded + slack + 1e-9
        && cut.start + cut.length <= 360.0 + 1e-9;
    if !valid {
        return Err("clip range".into());
    }
    if end <= decoded + 1e-9 {
        return Ok(Some(cut.length));
    }
    let rest = decoded - cut.offset;
    Ok((rest >= 1.0 / f64::from(RATE)).then_some(rest))
}

/// A sample that is not a number is not silent: it stays, and fails the export.
fn is_silent(sample: f32) -> bool {
    sample.abs() < TAIL_SILENCE
}

/// Fades the last seconds rendered, which are silent unless the tail ran to its limit, then cuts the silence after the last sound. The
/// arrangement itself, the first `frames`, is never shortened.
fn finish_tail(samples: &mut Vec<f32>, frames: usize) {
    let fade = TAIL_FADE_SECONDS * RATE as usize;
    let total = samples.len() / 2;
    let from = total.saturating_sub(fade).max(frames);
    for (left, frame) in samples.as_chunks_mut::<2>().0.iter_mut().skip(from).rev().enumerate() {
        let gain = left as f32 / fade as f32;
        frame.iter_mut().for_each(|s| *s *= gain);
    }
    let sound = samples.iter().rposition(|s| !is_silent(*s)).map_or(0, |i| i / 2 + 1);
    samples.truncate(sound.max(frames) * 2);
}

fn render(mix: Mix, directory: &std::path::Path) -> Result<Vec<f32>> {
    if !(1..=8).contains(&mix.tracks.len()) {
        return Err("track limit".into());
    }
    let mut project = Project::default();
    if !(20.0..=400.0).contains(&mix.tempo) {
        return Err("tempo".into());
    }
    // The browser saves unwarped cuts in seconds. Convert only the engine's beat coordinates.
    project.transport.tempo_bpm = mix.tempo;
    let beats = |seconds: f64| seconds * mix.tempo / 60.0;
    let mut pool = AudioPool::new();
    let mut budget = 10 * 1024 * 1024usize;
    let mut duration = 0.0_f64;
    let mut remaining = 360.0;
    let mut sends = Vec::new();
    for (index, stem) in mix.tracks.into_iter().enumerate() {
        let id = u32::try_from(index + 1)?;
        if !(0.0..=1.5).contains(&stem.gain) {
            return Err("gain".into());
        }
        let bytes = STANDARD.decode(stem.audio)?;
        budget = budget.checked_sub(bytes.len()).ok_or("size")?;
        let ext = if bytes.starts_with(b"RIFF") {
            "wav"
        } else if bytes.starts_with(b"fLaC") {
            "flac"
        } else {
            "mp3"
        };
        let file = format!("stem-{id}.{ext}");
        let path = directory.join(&file);
        let mut tmp = std::fs::File::create_new(&path)?;
        tmp.write_all(&bytes)?;
        drop(tmp);
        let data = suhina_media::decode_file_prefix(&path, remaining + 1.0)?;
        std::fs::remove_file(&path)?;
        if !(1..=2).contains(&data.channels) || data.sample_rate == 0 || data.samples.iter().any(|v| !v.is_finite()) {
            return Err("audio".into());
        }
        let length = data.samples.len() as f64 / f64::from(data.channels) / f64::from(data.sample_rate);
        if length <= 0.0 || length > remaining + 1e-9 {
            return Err("duration".into());
        }
        remaining -= length;
        let slack = if ext == "mp3" { MP3_END_FRAMES / f64::from(data.sample_rate) } else { 0.0 };
        let region = AudioRegion {
            sample_rate: Some(data.sample_rate),
            channels: Some(data.channels),
            duration_seconds: Some(length),
            ..AudioRegion::new(&file)
        };
        pool.files.insert(file, Arc::new(data));
        project.tracks.push(Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(id)),
            ..Track::new(TrackId(id), "Stem")
        });
        let mut channel = Channel::new(ChannelId(id), "Stem");
        channel.volume = stem.gain;
        channel.mute = stem.mute;
        channel.solo = stem.solo;
        project.channels.push(channel);
        project.contents.push(ClipContent {
            linked: false,
            id: ContentId(id),
            name: String::new(),
            length: beats(length),
            lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
            extensions: Extensions::default(),
            scale: None,
        });
        sends.push(stem.sends);
        let cuts = stem.clips.unwrap_or_else(|| vec![Cut { start: 0.0, offset: 0.0, length }]);
        if !(1..=64).contains(&cuts.len()) {
            return Err("clip limit".into());
        }
        let mut clips = Vec::new();
        let mut end = 0.0;
        for cut in cuts {
            if cut.start < end - 1e-9 {
                return Err("clip range".into());
            }
            if let Some(playing) = playable(&cut, length, slack)? {
                let mut clip = Clip::new(ContentId(id), beats(cut.start), beats(playing));
                clip.offset = beats(cut.offset);
                clips.push(clip);
            }
            // The saved length stays the export's, whatever the decoder returned.
            end = cut.start + cut.length;
        }
        duration = duration.max(end);
        project.arrangement.lanes.push(ArrangementLane {
            id: Default::default(),
            name: String::new(),
            track: Some(TrackId(id)),
            clips,
        });
    }
    let master::Applied { latency, tail } = mix.master.apply(&mut project)?;
    let parallel = !mix.returns.is_empty();
    let tail = returns::apply(&mix.returns, sends, &mut project)? || tail;
    project.assign_ids()?;
    let inputs = RenderInputs::from_audio(&pool, suhina_device_registry::factory());
    let mut renderer = Renderer::build(&project, inputs, RATE, RenderOptions::PLAYING)?;
    renderer.set_offline(true);
    if parallel {
        // Several effects over a long mix would pass the worker's time limit on one thread. The
        // samples are the same on any number.
        renderer.set_render_threads(suhina_engine::automatic_render_threads());
    }
    renderer.set_follow_loop(false);
    // Without a reverb or an echo, the export keeps the saved duration.
    let frames = (duration * f64::from(RATE)).round() as usize;
    let rest = if tail { TAIL_SECONDS * RATE as usize } else { 0 };
    let mut samples = vec![0.0; (latency + frames + rest) * 2];
    let (mut done, mut quiet) = (0, 0);
    for block in samples.chunks_mut(1024) {
        renderer.process(block);
        done += block.len();
        quiet = match block.iter().rposition(|s| !is_silent(*s)) {
            Some(last) => block.len() - last - 1,
            None => quiet + block.len(),
        };
        if done >= (latency + frames) * 2 && quiet >= TAIL_QUIET_SECONDS * RATE as usize * 2 {
            break;
        }
    }
    samples.truncate(done);
    samples.drain(..latency * 2);
    if tail {
        finish_tail(&mut samples, frames);
    }
    Ok(samples)
}

fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--catalog") {
        println!(
            "// SPDX-License-Identifier: GPL-3.0-or-later\n// Generated by pressure-render --catalog\nexport const effects = {};",
            master::catalog()
        );
        return Ok(());
    }
    let mut bytes = Vec::new();
    std::io::stdin().take(14 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 14 * 1024 * 1024 {
        return Err("input size".into());
    }
    let mix: Mix = serde_json::from_slice(&bytes)?;
    let flac = match mix.format.as_deref() {
        None | Some("wav") => false,
        Some("flac") => true,
        _ => return Err("format".into()),
    };
    let samples = render(mix, std::path::Path::new("."))?;
    if flac {
        use suhina_media::write::{AudioFileSpec, AudioFormat, BitDepth, WriteMode, write_audio_file};
        if !samples.iter().all(|s| s.is_finite()) {
            return Err("invalid sample".into());
        }
        let path = std::path::Path::new("mix.flac");
        let spec = AudioFileSpec {
            format: AudioFormat::Flac,
            depth: BitDepth::Pcm24,
            sample_rate: RATE,
            dither: false,
            seed: 7,
            mp3_rate: Default::default(),
            title: String::new(),
        };
        write_audio_file(path, &samples, &spec, WriteMode::Export { overwrite: false })?;
        std::io::copy(&mut std::fs::File::open(path)?, &mut std::io::stdout())?;
        std::fs::remove_file(path)?;
        return Ok(());
    }
    let mut wav = std::io::Cursor::new(Vec::new());
    let mut out = hound::WavWriter::new(
        &mut wav,
        hound::WavSpec { channels: 2, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int },
    )?;
    for sample in samples {
        if !sample.is_finite() {
            return Err("invalid sample".into());
        }
        out.write_sample((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16)?;
    }
    out.finalize()?;
    std::io::stdout().write_all(wav.get_ref())?;
    Ok(())
}

#[cfg(test)]
mod tests;
