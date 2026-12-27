// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline separation. The session dispatcher owns the edit and its undo snapshot.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};
use suhina_engine::AudioData;
use suhina_model::{AudioRegion, Clip, ClipContent, ContentId, ContentLane, LaneData};
use suhina_separation::{Audio, Backend, BandSplitter, Weighting, separate};

use crate::commands::{Args, named_arrangement_clip};
use crate::editing::{free_path, sanitized};
use crate::files::{TrackKind, absolute, insert_track};
use crate::notes::{ClipAt, clip_at, clip_mut};
use crate::{CommandError, Session, freeze_lock};

pub(crate) fn split_bands(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    split(session, params, &["Low", "Mid", "High"], |rate, channels| {
        BandSplitter::new(rate, channels, 16384, 8192, Weighting::Hann, &[250.0, 2500.0])
            .map_err(|e| e.to_string().into())
    })
}

/// A backend provides only the window processor. Source resolution, timing, files and
/// history are independent of the number of stems and the backend's internal rate.
fn split<B: Backend>(
    session: &mut Session,
    params: &Value,
    labels: &[&str],
    backend: impl FnOnce(u32, usize) -> Result<B, CommandError>,
) -> Result<Value, CommandError> {
    let mute = Args::new(params).opt_bool("mute_source")?.unwrap_or(true);
    if session.is_recording() || session.player().is_some_and(|p| p.monitor().running()) {
        return Err("stop playback and recording before separating audio".into());
    }
    let p = session.project();
    let (track, lane, index) = named_arrangement_clip(p, params)?.ok_or("give an arrangement clip")?;
    freeze_lock::refuse(p, track, "clips")?;
    let at = ClipAt::Arrangement(lane, index);
    let clip = clip_at(p, at).cloned().ok_or("the clip is missing")?;
    let content = p.content(clip.content).ok_or("the clip's content is missing")?;
    let [ContentLane { data: LaneData::Audio(region), .. }] = content.lanes.as_slice() else {
        return Err("separation needs a single audio lane".into());
    };
    let name = if content.name.trim().is_empty() { p.shown_track_name(track) } else { content.name.clone() };
    let length = content.length;
    let data = session.audio().files.get(region.pool_key().as_ref()).ok_or("the clip's audio file is missing")?;
    let channels = usize::from(data.channels);
    let rate = data.sample_rate;
    if !(1..=2).contains(&channels) || !data.samples.len().is_multiple_of(channels) {
        return Err("expected whole mono or stereo frames".into());
    }
    if data.frames() > suhina_separation::MAX_SOURCE_SECONDS.saturating_mul(rate as usize)
        || data.samples.len().saturating_mul(labels.len()) > suhina_separation::MAX_STEM_SAMPLES
    {
        return Err("the source is too long to separate".into());
    }
    let mut backend = backend(rate, channels)?;
    if backend.shape().stems != labels.len() {
        return Err("the backend's stem count differs from its labels".into());
    }
    let source = Audio::from_interleaved(rate, channels, &data.samples).map_err(|e| e.to_string())?;
    let stems = separate(&source, &mut backend, &AtomicBool::new(false), &mut |_| {}).map_err(|e| e.to_string())?;
    drop(source);

    let folder = session
        .source()
        .and_then(Path::parent)
        .map(Path::to_owned)
        .unwrap_or_else(|| std::env::temp_dir().join("Suhina"))
        .join("Separated");
    let mut after = track;
    let mut tracks = Vec::new();
    let mut clips = Vec::new();
    let mut outputs = Vec::new();
    let p = &mut session.project;
    if mute {
        clip_mut(p, at).ok_or("the source clip is missing")?.enabled = false;
    }
    // Resolve all fallible project edits before writing. Session::execute rolls back
    // the project on error. Pool entries are installed only after every file succeeds.
    for (label, stem) in labels.iter().zip(stems.stems) {
        let title = format!("{name} · {label}");
        let path = free_path(&folder, &format!("{} - {}", sanitized(&name), sanitized(label)))?;
        let key = absolute(&path).to_str().ok_or("the stem path is not valid UTF-8")?.to_owned();
        if session.audio.pool.files.contains_key(&key) {
            return Err("a stem file is already in use by this project".into());
        }
        let region = AudioRegion {
            file: key.clone(),
            absolute_file: Some(key.clone()),
            sample_rate: Some(rate),
            channels: Some(channels as u16),
            duration_seconds: Some(stem.frames() as f64 / f64::from(rate)),
            stream: None,
        };
        after = insert_track(p, TrackKind::Audio, &title, Some(after), None)?;
        let id =
            ContentId(p.contents.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many clips")?);
        p.contents.push(ClipContent {
            id,
            name: title,
            length,
            linked: false,
            scale: None,
            extensions: Default::default(),
            lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
        });
        let copy = Clip {
            id: p.new_clip_id()?,
            content: id,
            enabled: true,
            ara: None,
            extensions: Default::default(),
            ..clip.clone()
        };
        tracks.push(after.0);
        clips.push(copy.id.0);
        p.arrangement
            .lanes
            .iter_mut()
            .find(|l| l.track == Some(after))
            .ok_or("the new track has no lane")?
            .clips
            .push(copy);
        outputs.push((key, AudioData { sample_rate: rate, channels: channels as u16, samples: stem.interleaved() }));
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("cannot create the separation folder: {e}"))?;
    for (i, (key, data)) in outputs.iter().enumerate() {
        if let Err(error) = write_stem(key, data) {
            for (written, _) in outputs.iter().take(i) {
                let _ = std::fs::remove_file(written);
            }
            return Err(error);
        }
    }
    for (key, data) in outputs {
        session.add_audio(key, data);
    }
    Ok(json!({ "tracks": tracks, "clips": clips }))
}

/// Preserve mono and floating-point headroom. Never replace an existing file.
fn write_stem(key: &str, data: &AudioData) -> Result<(), CommandError> {
    let file = File::create_new(key).map_err(|e| format!("cannot create a stem: {e}"))?;
    let spec = hound::WavSpec {
        channels: data.channels,
        sample_rate: data.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let result = hound::WavWriter::new(BufWriter::new(file), spec).and_then(|mut writer| {
        for &sample in &data.samples {
            writer.write_sample(sample)?;
        }
        writer.finalize()
    });
    result.map_err(|e| {
        let _ = std::fs::remove_file(key);
        format!("cannot write a stem: {e}").into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_test_support::ProjectBuilder;

    const COMMAND: &str = "separation.splitBands";

    #[test]
    fn split_reconstructs_the_source_and_is_one_edit() {
        for channels in [1u16, 2] {
            let name = format!("Mix-{}-{channels}", std::process::id());
            let mut clip = Clip::new(ContentId(1), 3.5, 0.75);
            clip.offset = 0.125;
            clip.fade_in = 0.05;
            let project = ProjectBuilder::new()
                .audio_track(1, "Input")
                .audio(1, &name, 1.0, AudioRegion::new("mix.wav"))
                .clip(1, clip)
                .build();
            let original = project.arrangement.lanes[0].clips[0].clone();
            let mut s = Session::new(project);
            let project = s.project.clone();
            let samples: Vec<f32> = (0..24001)
                .flat_map(|i| {
                    (0..channels).map(move |c| {
                        let t = std::f32::consts::TAU * i as f32 / 48000.0;
                        ((65.0 * t).sin() + (900.0 * t).sin() + (8000.0 * t).sin()) * (0.2 + f32::from(c) * 0.1)
                    })
                })
                .collect();
            s.add_audio("mix.wav".into(), AudioData { sample_rate: 48000, channels, samples: samples.clone() });
            let mut args = json!({"clip": original.id.0});
            if channels == 1 {
                args["mute_source"] = json!(false);
            }
            let result = s.execute(COMMAND, &args).unwrap();
            assert_eq!(s.project.tracks.len(), 4);
            assert_eq!(s.project.clip(original.id).unwrap().enabled, channels == 1);
            let mut sum = vec![0.0f32; samples.len()];
            let mut keys = Vec::new();
            for (i, label) in ["Low", "Mid", "High"].iter().enumerate() {
                let track = &s.project.tracks[i + 1];
                assert_eq!(result["tracks"][i], track.id.0);
                assert_eq!(track.name, format!("{name} · {label}"));
                let lane = s.project.arrangement.lanes.iter().find(|l| l.track == Some(track.id)).unwrap();
                assert_eq!(lane.clips.len(), 1);
                let copy = &lane.clips[0];
                assert_eq!(result["clips"][i], copy.id.0);
                assert!(copy.enabled);
                assert_eq!((copy.start, copy.length, copy.offset, copy.fade_in), (3.5, 0.75, 0.125, 0.05));
                let region = crate::audio_timing::region(&s.project, copy.content).unwrap();
                let data = &s.audio().files[&region.file];
                assert_eq!((data.sample_rate, data.channels, data.frames()), (48000, channels, 24001));
                let mut wav = hound::WavReader::open(&region.file).unwrap();
                assert_eq!((wav.spec().sample_rate, wav.spec().channels), (48000, channels));
                assert_eq!(wav.samples::<f32>().collect::<Result<Vec<_>, _>>().unwrap(), data.samples);
                assert!(data.samples.iter().any(|v| v.abs() > 0.01));
                for (total, value) in sum.iter_mut().zip(&data.samples) {
                    *total += value;
                }
                keys.push(region.file.clone());
            }
            assert!(sum.iter().zip(samples).all(|(a, b)| (a - b).abs() < 1e-5));
            let split = s.project.clone();
            s.execute("edit.undo", &json!({})).unwrap();
            // Undo reserves the new ids so later edits cannot reuse them.
            assert_eq!(s.project, suhina_model::Project { next_id: split.next_id, ..project });
            assert!(!s.can_undo());
            s.execute("edit.redo", &json!({})).unwrap();
            assert_eq!(s.project, split);
            for key in keys {
                assert!(s.audio().files.contains_key(&key));
                std::fs::remove_file(key).unwrap();
            }
        }
    }

    #[test]
    fn invalid_and_midi_clips_leave_no_history() {
        let project = ProjectBuilder::new()
            .midi_track(1, "MIDI")
            .notes(1, "Notes", 4.0, vec![])
            .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
            .build();
        let id = project.arrangement.lanes[0].clips[0].id.0;
        let mut s = Session::new(project);
        let project = s.project.clone();
        for params in [
            json!({}),
            json!({"clip":999}),
            json!({"clip":false}),
            json!({"clip":id}),
            json!({"clip":id,"mute_source":"yes"}),
        ] {
            assert!(s.execute(COMMAND, &params).is_err());
            assert_eq!(s.project, project);
            assert!(!s.can_undo());
        }
    }

    #[test]
    fn command_list_exposes_the_split() {
        let mut s = Session::new(Default::default());
        for list in [s.execute("command.list", &json!({})).unwrap(), crate::all_commands()] {
            assert!(list.as_array().unwrap().iter().any(|c| c["id"] == COMMAND));
        }
    }
}
