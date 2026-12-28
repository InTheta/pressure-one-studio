// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One request per process in an empty private directory. No project paths, plug-ins or commands.
mod master;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    sync::Arc,
};
use suhina_engine::{AudioPool, RenderInputs, model::*, render_offline_from};

const RATE: u32 = 48_000;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mix {
    format: Option<String>,
    tracks: Vec<Stem>,
    #[serde(default)]
    master: master::Master,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stem {
    audio: String,
    gain: f64,
    mute: bool,
    solo: bool,
    clips: Option<Vec<Cut>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cut {
    start: f64,
    offset: f64,
    length: f64,
}

fn render(mix: Mix) -> Result<Vec<f32>> {
    if !(1..=8).contains(&mix.tracks.len()) {
        return Err("track limit".into());
    }
    let mut project = Project::default();
    // The mobile timeline is in seconds. At 60 BPM a beat equals a second.
    project.transport.tempo_bpm = 60.0;
    let mut pool = AudioPool::new();
    let mut budget = 10 * 1024 * 1024usize;
    let mut duration = 0.0_f64;
    let mut remaining = 360.0;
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
        let mut tmp = std::fs::File::create_new(&file)?;
        tmp.write_all(&bytes)?;
        drop(tmp);
        let data = suhina_media::decode_file_prefix(file.as_ref(), remaining + 1.0)?;
        std::fs::remove_file(&file)?;
        if !(1..=2).contains(&data.channels) || data.sample_rate == 0 || data.samples.iter().any(|v| !v.is_finite()) {
            return Err("audio".into());
        }
        let length = data.samples.len() as f64 / f64::from(data.channels) / f64::from(data.sample_rate);
        if length <= 0.0 || length > remaining + 1e-9 {
            return Err("duration".into());
        }
        remaining -= length;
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
            length,
            lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
            extensions: Extensions::default(),
            scale: None,
        });
        let cuts = stem.clips.unwrap_or_else(|| vec![Cut { start: 0.0, offset: 0.0, length }]);
        if !(1..=64).contains(&cuts.len()) {
            return Err("clip limit".into());
        }
        let mut clips = Vec::new();
        let mut end = 0.0;
        for cut in cuts {
            if cut.start < 0.0
                || cut.start < end - 1e-9
                || cut.offset < 0.0
                || cut.length < 1.0 / f64::from(RATE)
                || cut.offset + cut.length > length + 1e-9
                || cut.start + cut.length > 360.0 + 1e-9
            {
                return Err("clip range".into());
            }
            let mut clip = Clip::new(ContentId(id), cut.start, cut.length);
            clip.offset = cut.offset;
            clips.push(clip);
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
    let latency = mix.master.apply(&mut project)?;
    project.assign_ids()?;
    let inputs = RenderInputs::from_audio(&pool, suhina_device_registry::factory());
    let mut samples = render_offline_from(&project, inputs, RATE, 512, None)?;
    // These devices have no musical release tail. Keep the saved duration and alignment.
    let frames = (duration * f64::from(RATE)).round() as usize;
    if latency * 2 > samples.len() {
        return Err("short render".into());
    }
    samples.drain(..latency * 2);
    samples.truncate(frames * 2);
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
    let samples = render(mix)?;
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
