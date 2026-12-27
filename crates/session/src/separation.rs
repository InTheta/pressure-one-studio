// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline separation. The session dispatcher owns the edit and its undo snapshot.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};
use suhina_engine::AudioData;
use suhina_model::{AudioRegion, Clip, ClipContent, ContentId, ContentLane, LaneData};
use suhina_separation::{Audio, Backend, BandSplitter, ModelManifest, ModelRegistry, Weighting, separate};

use crate::commands::{Args, named_arrangement_clip};
use crate::editing::{free_path, sanitized};
use crate::files::{TrackKind, absolute, insert_track};
use crate::notes::{ClipAt, clip_at, clip_mut};
use crate::{CommandError, Session, freeze_lock};

const BUILTIN: &str = "band-splitter";
const BANDS: [&str; 3] = ["Low", "Mid", "High"];

thread_local! {
    static ROOT: std::cell::RefCell<Option<(u64, PathBuf)>> = const { std::cell::RefCell::new(None) };
}

impl Session {
    /// Scope a private model registry to commands on this session on the calling thread.
    pub fn with_models_root<T>(&mut self, root: PathBuf, run: impl FnOnce(&mut Self) -> T) -> T {
        struct Restore(Option<(u64, PathBuf)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                ROOT.replace(self.0.take());
            }
        }
        let _restore = Restore(ROOT.replace(Some((self.identity, root))));
        run(self)
    }

    fn models_registry(&self) -> Result<ModelRegistry, CommandError> {
        ROOT.with_borrow(|entry| entry.as_ref().filter(|(id, _)| *id == self.identity).map(|(_, root)| root.clone()))
            .or_else(|| suhina_plugins::library::settings_folder().map(|dir| dir.join("models")))
            .map(ModelRegistry::new)
            .ok_or_else(|| "cannot locate the settings folder for separation models".into())
    }
}

pub(crate) fn models(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let mut models = vec![json!({
        "id": BUILTIN, "name": "Band splitter",
        "stems": BANDS.map(|name| json!({"id": name.to_ascii_lowercase(), "name": name, "color": null})),
        "license": {"spdx": "GPL-3.0-or-later"}, "installed": true, "usable": true, "reason": null
    })];
    for model in session.models_registry()?.list_models() {
        models.push(json!({
            "id": model.id, "name": model.name, "stems": model.stems, "license": model.license,
            "installed": true, "usable": model.usable(), "reason": model.unavailable
        }));
    }
    Ok(json!({"models": models}))
}

pub(crate) fn add_model(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let path = Path::new(Args::new(params).text("path")?);
    if ModelManifest::read(path).map_err(|e| e.to_string())?.id == BUILTIN {
        return Err("band-splitter is reserved for the built-in model".into());
    }
    let installed = session.models_registry()?.add_model(path).map_err(|e| e.to_string())?;
    Ok(json!({"model": installed.manifest.id}))
}

pub(crate) fn remove_model(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let id = Args::new(params).text("model")?;
    if id == BUILTIN {
        return Err("the built-in band splitter cannot be removed".into());
    }
    session.models_registry()?.remove_model(id).map_err(|e| e.to_string())?;
    Ok(json!({"model": id}))
}

/// Immutable input for an offline worker. Decoded audio is shared with the session.
pub struct SeparationJob {
    identity: u64,
    project: Box<suhina_model::Project>,
    source: Option<PathBuf>,
    data: Arc<AudioData>,
    name: String,
    registry: Option<ModelRegistry>,
    params: Value,
}

struct Output {
    key: String,
    title: String,
    color: Option<suhina_model::Rgb>,
    audio: AudioData,
}

/// Owns newly written files until the dispatcher accepts them.
pub struct SeparationResult {
    job: SeparationJob,
    outputs: Vec<Output>,
}

impl Drop for SeparationResult {
    fn drop(&mut self) {
        for output in &self.outputs {
            let _ = std::fs::remove_file(&output.key);
        }
    }
}

impl Session {
    /// Snapshot the target before handing work to a thread.
    pub fn prepare_separation(&self, params: &Value) -> Result<SeparationJob, CommandError> {
        let session = self;
        let model = Args::new(params).text("model")?;
        Args::new(params).opt_bool("mute_source")?;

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

        let data = session.audio().files.get(region.pool_key().as_ref()).ok_or("the clip's audio file is missing")?;

        Ok(SeparationJob {
            identity: self.identity,
            project: Box::new(p.clone()),
            source: self.source.clone(),
            data: Arc::clone(data),
            name,
            params: params.clone(),
            registry: if model == BUILTIN { None } else { Some(self.models_registry()?) },
        })
    }

    /// Reenter the normal command dispatcher for one undoable edit.
    pub fn finish_separation(&mut self, result: SeparationResult) -> Result<Value, CommandError> {
        let params = result.job.params.clone();
        self.prepared_separation = Some(result);
        let outcome = self.execute("separation.separate", &params);
        self.prepared_separation = None;
        outcome
    }
}

impl SeparationJob {
    /// Validate and load the model, run inference and write WAV files off the UI thread.
    pub fn render(
        self,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<SeparationResult, CommandError> {
        let data = &self.data;
        let id = Args::new(&self.params).text("model")?;
        let model = self.registry.as_ref().map(|r| r.model(id)).transpose().map_err(|e| e.to_string())?;
        let labels = if let Some(model) = &model {
            model
                .manifest
                .stems
                .iter()
                .map(|stem| {
                    let color = crate::clip_color::parse_color(&json!({"color": stem.color}), "color")?;
                    Ok::<_, CommandError>((stem.name.as_str(), color))
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            BANDS.map(|name| (name, None)).to_vec()
        };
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
        let mut backend: Box<dyn Backend> = match &model {
            Some(model) => model.backend().map_err(|e| e.to_string())?,
            None => Box::new(
                BandSplitter::new(rate, channels, 16384, 8192, Weighting::Hann, &[250.0, 2500.0])
                    .map_err(|e| e.to_string())?,
            ),
        };
        if backend.shape().stems != labels.len() {
            return Err("the backend's stem count differs from its labels".into());
        }
        let source = Audio::from_interleaved(rate, channels, &data.samples).map_err(|e| e.to_string())?;
        let stems = separate(&source, backend.as_mut(), cancel, &mut |p| progress(p.done, p.total))
            .map_err(|e| e.to_string())?;
        drop(source);

        let folder = self
            .source
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .unwrap_or_else(|| std::env::temp_dir().join("Suhina"))
            .join("Separated");

        std::fs::create_dir_all(&folder).map_err(|e| format!("cannot create the separation folder: {e}"))?;
        let mut result = SeparationResult { job: self, outputs: Vec::new() };
        let name = &result.job.name;
        for (index, (&(label, color), stem)) in labels.iter().zip(stems.stems).enumerate() {
            let title = format!("{name} · {label}");
            let prefix = if color.is_some() { format!("{} - {}", sanitized(name), index + 1) } else { sanitized(name) };
            let path = free_path(&folder, &format!("{prefix} - {}", sanitized(label)))?;
            let key = absolute(&path).to_str().ok_or("the stem path is not valid UTF-8")?.to_owned();

            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("separation canceled".into());
            }
            let audio = AudioData { sample_rate: rate, channels: channels as u16, samples: stem.interleaved() };
            write_stem(&key, &audio)?;
            result.outputs.push(Output { key, title, color, audio });
        }
        Ok(result)
    }
}

pub(crate) fn split_bands(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let mut args = params.clone();
    let map = args.as_object_mut().ok_or("expected clip parameters")?;
    map.insert("model".into(), json!(BUILTIN));
    separate_clip(session, &args)
}

pub(crate) fn separate_clip(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let mut result = match session.prepared_separation.take() {
        Some(result) => result,
        None => session.prepare_separation(params)?.render(&AtomicBool::new(false), &mut |_, _| {})?,
    };
    let job = &result.job;
    if session.identity != job.identity
        || session.source != job.source
        || session.project != *job.project
        || params != &job.params
    {
        return Err("project changed during separation; select the clip again".into());
    }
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

    let length = content.length;
    let data = session.audio().files.get(region.pool_key().as_ref()).ok_or("the clip's audio file is missing")?;

    if !Arc::ptr_eq(data, &job.data) || result.outputs.iter().any(|out| session.audio().files.contains_key(&out.key)) {
        return Err("audio changed during separation".into());
    }
    let mut after = track;
    let mut tracks = Vec::new();
    let mut clips = Vec::new();

    let p = &mut session.project;
    if mute {
        clip_mut(p, at).ok_or("the source clip is missing")?.enabled = false;
    }

    for output in &result.outputs {
        let Output { key, title, color, audio: stem } = output;
        let color = *color;
        let rate = stem.sample_rate;
        let channels = stem.channels;
        let region = AudioRegion {
            file: key.clone(),
            absolute_file: Some(key.clone()),
            sample_rate: Some(rate),
            channels: Some(channels),
            duration_seconds: Some(stem.frames() as f64 / f64::from(rate)),
            stream: None,
        };
        after = insert_track(p, TrackKind::Audio, title, Some(after), None)?;
        if color.is_some() {
            p.track_mut(after).ok_or("the new track is missing")?.color = color;
        }
        let id =
            ContentId(p.contents.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many clips")?);
        p.contents.push(ClipContent {
            id,
            name: title.clone(),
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
            color: color.or(clip.color),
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
    }
    for output in result.outputs.drain(..) {
        session.add_audio(output.key, output.audio);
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

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn separation_worker_rejects_stale_audio_edits_and_other_tabs() {
        let project = ProjectBuilder::new()
            .audio_track(1, "Source")
            .audio(1, "Test", 1.0, AudioRegion::new("in.wav"))
            .clip(1, Clip::new(ContentId(1), 0.0, 1.0))
            .build();
        let args = json!({"clip": project.arrangement.lanes[0].clips[0].id.0, "model": BUILTIN});
        let path = std::env::temp_dir().join(format!("separation-worker-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let dir = TempDir(path);
        let mut s = Session::new(project.clone());
        s.source = Some(dir.0.join("test.suhina"));
        let data = || AudioData { sample_rate: 48000, channels: 1, samples: vec![0.25; 64] };
        s.add_audio("in.wav".into(), data());
        let render = |s: &Session| {
            let job = s.prepare_separation(&args).unwrap();
            std::thread::spawn(move || job.render(&AtomicBool::new(false), &mut |_, _| {})).join().unwrap().unwrap()
        };
        assert!(s.prepare_separation(&args).unwrap().render(&AtomicBool::new(true), &mut |_, _| {}).is_err());
        let mut other = Session::new(project);
        other.source = s.source.clone();
        other.set_audio(s.audio().clone());
        assert!(other.finish_separation(render(&s)).is_err());
        assert!(!other.can_undo());
        let result = render(&s);
        s.add_audio("in.wav".into(), data());
        assert!(s.finish_separation(result).is_err());
        let result = render(&s);
        s.project.tracks[0].name = "Edited".into();
        assert!(s.finish_separation(result).is_err());
        assert!(!s.can_undo());
        assert_eq!(std::fs::read_dir(dir.0.join("Separated")).unwrap().count(), 0);
        let result = render(&s);
        s.finish_separation(result).unwrap();
        assert_eq!(s.project.tracks.len(), 4);
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.project.tracks.len(), 1);
        assert!(!s.can_undo());
    }

    #[test]
    fn local_model_commands_validate_install_run_and_remove() {
        let path = std::env::temp_dir().join(format!("suhina-model-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let dir = TempDir(path);
        let root = dir.0.join("models");
        let path = dir.0.join("manifest.json");
        let project = ProjectBuilder::new()
            .audio_track(1, "Input")
            .audio(1, "Source", 1.0, AudioRegion::new("mix.wav"))
            .clip(1, Clip::new(ContentId(1), 2.0, 1.0))
            .build();
        let clip = project.arrangement.lanes[0].clips[0].id.0;
        let mut session = Session::new(project);
        session.source = Some(dir.0.join("test.suhina"));
        session.add_audio("mix.wav".into(), AudioData { sample_rate: 8000, channels: 1, samples: vec![0.25; 128] });
        session.with_models_root(root.clone(), |s| {
            let list = |s: &mut Session| s.execute("separation.models", &json!({})).unwrap()["models"].clone();
            assert_eq!(list(s)[0]["id"], BUILTIN);
            let manifest = json!({
                "id":"local", "name":"Local", "architecture":"band_splitter",
                "sample_rate":8000, "channels":1, "window":64, "hop":32, "weighting":"hann",
                "stems":[{"id":"a","name":"Bass","color":"#12ab34"},{"id":"b","name":"Rest","color":"#abcdef"}],
                "crossovers":[500.0],
                "license":{"spdx":"MIT","source_url":"https://example.invalid/license","checked_date":"2026-12-27"}
            });
            std::fs::write(dir.0.join("data"), b"x").unwrap();
            let add = json!({"path": path});
            for (key, value) in [
                ("id", json!("../escape")),
                ("id", json!(BUILTIN)),
                ("license", json!({})),
                ("files", json!([{"path":"data","size":1,"sha256":"0".repeat(64)}])),
            ] {
                let mut bad = manifest.clone();
                bad[key] = value;
                std::fs::write(&path, bad.to_string()).unwrap();
                assert!(s.execute("separation.addModel", &add).is_err());
                assert!(!root.exists());
            }
            std::fs::write(&path, manifest.to_string()).unwrap();
            assert_eq!(s.execute("separation.addModel", &add).unwrap()["model"], "local");
            assert!(s.execute("separation.addModel", &add).is_err());
            let installed = list(s);
            assert_eq!(installed[1]["stems"], manifest["stems"]);
            assert_eq!(installed[1]["license"], manifest["license"]);
            assert_eq!(installed[1]["usable"], true);
            assert_eq!(installed[1]["installed"], true);
            assert!(!s.can_undo());
            let args = json!({"model":"local","clip":clip});
            s.execute("separation.separate", &args).unwrap();
            assert_eq!(s.project.tracks[1].name, "Source · Bass");
            assert_eq!(s.project.tracks[1].color, Some(suhina_model::Rgb(0x12, 0xab, 0x34)));
            s.execute("edit.undo", &json!({})).unwrap();
            std::fs::write(root.join("local/manifest.json"), "{}").unwrap();
            assert_eq!(list(s)[1]["usable"], false);
            assert!(list(s)[1]["reason"].is_string());
            assert!(s.execute("separation.separate", &args).is_err());
            let remove = json!({"model":"local"});
            s.execute("separation.removeModel", &remove).unwrap();
            assert!(!root.join("local").exists());
            assert!(path.exists());
            assert_eq!(list(s).as_array().unwrap().len(), 1);
            assert!(s.execute("separation.removeModel", &remove).is_err());
            assert!(!s.can_undo());
        });
    }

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
            let result = if channels == 1 {
                s.execute(COMMAND, &args).unwrap()
            } else {
                args["model"] = json!(BUILTIN);
                s.execute("separation.separate", &args).unwrap()
            };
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
            for id in
                [COMMAND, "separation.models", "separation.addModel", "separation.removeModel", "separation.separate"]
            {
                assert!(list.as_array().unwrap().iter().any(|c| c["id"] == id));
            }
        }
    }
}
