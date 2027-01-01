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
use suhina_model::{
    AudioRegion, Clip, ClipContent, ClipId, ContentId, ContentLane, Device, DeviceKind, DeviceParam, LaneData,
};
use suhina_separation::{Audio, Backend, BandSplitter, ModelRegistry, Weighting, separate};

use crate::commands::{Args, named_arrangement_clip};
use crate::editing::{free_path, sanitized};
use crate::files::{TrackKind, absolute, insert_track};
use crate::notes::{ClipAt, clip_at, clip_mut};
use crate::{CommandError, Session, freeze_lock};

#[path = "separation_download.rs"]
mod download;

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

    /// Called on a dedicated low-priority preparation worker, never the audio or UI thread.
    pub fn prewarm_splitter(&self, cancel: &AtomicBool) {
        if let Ok(registry) = self.models_registry() {
            suhina_separation::OnnxBackend::prewarm(&registry, cancel);
        }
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
    clip: ClipId,
    content: ClipContent,
    source: Option<PathBuf>,
    data: Arc<AudioData>,
    name: String,
    registry: Option<ModelRegistry>,
    params: Value,
}

/// Stems still in memory: nothing is written until [`SeparatedStems::write`].
pub struct SeparatedStems {
    job: SeparationJob,
    stems: Vec<Stem>,
}

struct Stem {
    label: String,
    color: Option<suhina_model::Rgb>,
    audio: Audio,
    eq: Option<Device>,
}

struct Output {
    key: String,
    title: String,
    color: Option<suhina_model::Rgb>,
    audio: AudioData,
    eq: Option<Device>,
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
    fn separation_source(
        &self,
        params: &Value,
    ) -> Result<(suhina_model::TrackId, ClipId, &ClipContent, &AudioRegion), CommandError> {
        let p = self.project();
        let (track, lane, index) = named_arrangement_clip(p, params)?.ok_or("give an arrangement clip")?;
        freeze_lock::refuse(p, track, "clips")?;
        let clip = clip_at(p, ClipAt::Arrangement(lane, index)).ok_or("the clip is missing")?;
        let content = p.content(clip.content).ok_or("the clip's content is missing")?;
        let [ContentLane { data: LaneData::Audio(region), .. }] = content.lanes.as_slice() else {
            return Err("separation needs a single audio lane".into());
        };
        Ok((track, clip.id, content, region))
    }

    /// Decode only the selected source when a headless session opened without playback.
    /// Resolve the file under the same trust rules as project playback and offline export.
    pub fn load_separation_source(&mut self, params: &Value) -> Result<(), CommandError> {
        let (_, _, content, region) = self.separation_source(params)?;
        let key = region.pool_key();
        if self.audio().files.contains_key(key.as_ref()) {
            return Ok(());
        }
        let folder = self.audio_folder().or_else(|| self.source().and_then(Path::parent)).ok_or("no audio folder")?;
        let request = suhina_model::Project { contents: vec![content.clone()], ..Default::default() };
        let mut decoded = suhina_media::decode_project_audio_found(&request, folder, self.trusted());
        let data = decoded.pool.files.remove(key.as_ref()).ok_or("the clip's audio file is missing")?;
        let mut audio = self.audio().clone();
        audio.files.insert(key.into_owned(), data);
        self.set_audio_found(audio, decoded.found);
        Ok(())
    }

    /// [`Session::prepare_separation`] for a caller outside the dispatcher: checks the parameters
    /// `separation.separate` or `separation.splitBands` takes first, so a mistake in them is told
    /// before the work and not after it.
    pub fn prepare_separation_command(&self, id: &str, params: &Value) -> Result<SeparationJob, CommandError> {
        let expected = crate::params_of(id).ok_or_else(|| format!("unknown command {id}"))?;
        crate::commands::check_params(id, expected, params)?;
        match id {
            "separation.separate" => self.prepare_separation(params),
            "separation.splitBands" => self.prepare_separation(&band_params(params)?),
            _ => Err(format!("{id} does not separate audio").into()),
        }
    }

    /// Whether the project plays or records, when no stems may be added.
    pub fn separation_waits(&self) -> bool {
        self.is_recording() || self.player().is_some_and(|p| p.monitor().running())
    }

    /// Whether the clip `job` was made from still holds the audio it was made from. Other edits do
    /// not matter: the stems land in the project as it is now.
    pub fn check_separation(&self, job: &SeparationJob) -> Result<(), CommandError> {
        if self.identity != job.identity || self.source != job.source {
            return Err("project changed during separation; select the clip again".into());
        }
        let (_, clip, content, region) = self.separation_source(&job.params)?;
        let data = self.audio().files.get(region.pool_key().as_ref()).ok_or("the clip's audio file is missing")?;
        if clip != job.clip || *content != job.content || !Arc::ptr_eq(data, &job.data) {
            return Err("the clip changed during separation; select it again".into());
        }
        Ok(())
    }

    /// Snapshot the target before handing work to a thread.
    pub fn prepare_separation(&self, params: &Value) -> Result<SeparationJob, CommandError> {
        let session = self;
        let model = Args::new(params).text("model")?;
        Args::new(params).opt_bool("muteSource")?;

        if session.separation_waits() {
            return Err("stop playback and recording before separating audio".into());
        }
        let p = session.project();
        let (track, clip, content, region) = session.separation_source(params)?;
        let name = if content.name.trim().is_empty() { p.shown_track_name(track) } else { content.name.clone() };

        let data = session.audio().files.get(region.pool_key().as_ref()).ok_or("the clip's audio file is missing")?;

        Ok(SeparationJob {
            identity: self.identity,
            clip,
            content: content.clone(),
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

// Validate against the actual manifest before opening the backend or creating WAVs.
fn mix_inserts(params: &Value, count: usize) -> Result<Vec<Option<Device>>, CommandError> {
    let Some(mix) = Args::new(params).value("stemMix") else { return Ok(vec![None; count]) };
    let values = mix.as_array().ok_or("stemMix must be a list of dB values")?;
    let info = suhina_device_registry::info("stem-eq").ok_or("Stem EQ unavailable")?;
    if values.len() != count.saturating_mul(4) || info.params.len() != 4 {
        return Err("stemMix needs level, low, mid and high for every output in model order".into());
    }
    let mut inserts = Vec::with_capacity(count);
    for group in values.as_chunks::<4>().0 {
        let mut device = Device::new(&*info.name, DeviceKind::Builtin("stem-eq".into()));
        for (v, param) in group.iter().zip(info.params.iter()) {
            let db = v
                .as_f64()
                .filter(|x| (param.min..=param.max).contains(x))
                .ok_or_else(|| format!("stemMix {} must be {} to {} dB", param.id, param.min, param.max))?;
            device.params.push(DeviceParam::new(&*param.id, db));
        }
        inserts.push(Some(device));
    }
    Ok(inserts)
}

/// `separation.splitBands` is a separation with the built-in model.
fn band_params(params: &Value) -> Result<Value, CommandError> {
    let mut args = params.clone();
    args.as_object_mut().ok_or("expected clip parameters")?.insert("model".into(), json!(BUILTIN));
    Ok(args)
}

impl SeparationJob {
    /// [`SeparationJob::separate`], then [`SeparatedStems::write`].
    pub fn render(
        self,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<SeparationResult, CommandError> {
        self.separate(cancel, progress)?.write(cancel)
    }

    /// Validate and load the model and run inference, off the UI thread. `progress` is first
    /// called once the model is loaded.
    pub fn separate(
        self,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<SeparatedStems, CommandError> {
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
                    Ok::<_, CommandError>((stem.name.clone(), color))
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            BANDS.map(|name| (name.to_owned(), None)).to_vec()
        };
        let inserts = mix_inserts(&self.params, labels.len())?;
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
            Some(model) => model.backend_cancellable(cancel).map_err(|e| e.to_string())?,
            None => Box::new(
                BandSplitter::new(rate, channels, 16384, 8192, Weighting::Hann, &[250.0, 2500.0])
                    .map_err(|e| e.to_string())?,
            ),
        };
        if backend.shape().stems != labels.len() {
            return Err("the backend's stem count differs from its labels".into());
        }
        let source = Audio::from_interleaved(rate, channels, &data.samples).map_err(|e| e.to_string())?;
        let separated = separate(&source, backend.as_mut(), cancel, &mut |p| progress(p.done, p.total))
            .map_err(|e| e.to_string())?;
        let stems = labels
            .into_iter()
            .zip(separated.stems)
            .zip(inserts)
            .map(|(((label, color), audio), eq)| Stem { label, color, audio, eq })
            .collect();
        Ok(SeparatedStems { job: self, stems })
    }
}

impl SeparatedStems {
    pub fn job(&self) -> &SeparationJob {
        &self.job
    }

    /// Write the stems as WAV files beside the project, off the UI thread.
    pub fn write(self, cancel: &AtomicBool) -> Result<SeparationResult, CommandError> {
        let SeparatedStems { job, stems } = self;
        let (channels, rate) = (job.data.channels, job.data.sample_rate);
        let folder = job
            .source
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .unwrap_or_else(|| std::env::temp_dir().join("Suhina"))
            .join("Separated");

        std::fs::create_dir_all(&folder).map_err(|e| format!("cannot create the separation folder: {e}"))?;
        let mut result = SeparationResult { job, outputs: Vec::new() };
        let name = &result.job.name;
        for (index, Stem { label, color, audio, eq }) in stems.into_iter().enumerate() {
            let title = format!("{name} · {label}");
            let prefix = if color.is_some() { format!("{} - {}", sanitized(name), index + 1) } else { sanitized(name) };
            let path = free_path(&folder, &format!("{prefix} - {}", sanitized(&label)))?;
            let key = absolute(&path).to_str().ok_or("the stem path is not valid UTF-8")?.to_owned();

            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("separation canceled".into());
            }
            let audio = AudioData { sample_rate: rate, channels, samples: audio.interleaved() };
            write_stem(&key, &audio)?;
            result.outputs.push(Output { key, title, color, audio, eq });
        }
        Ok(result)
    }
}

pub(crate) fn split_bands(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    separate_clip(session, &band_params(params)?)
}

pub(crate) fn separate_clip(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let mut result = match session.prepared_separation.take() {
        Some(result) => result,
        None => session.prepare_separation(params)?.render(&AtomicBool::new(false), &mut |_, _| {})?,
    };
    if params != &result.job.params {
        return Err("project changed during separation; select the clip again".into());
    }
    let mute = Args::new(params).opt_bool("muteSource")?.unwrap_or(true);
    if session.separation_waits() {
        return Err("stop playback and recording before separating audio".into());
    }
    session.check_separation(&result.job)?;
    let p = session.project();
    let (track, lane, index) = named_arrangement_clip(p, params)?.ok_or("give an arrangement clip")?;
    freeze_lock::refuse(p, track, "clips")?;
    let at = ClipAt::Arrangement(lane, index);
    let clip = clip_at(p, at).cloned().ok_or("the clip is missing")?;
    let content = p.content(clip.content).ok_or("the clip's content is missing")?;
    let length = content.length;

    if result.outputs.iter().any(|out| session.audio().files.contains_key(&out.key)) {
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
        let Output { key, title, color, audio: stem, eq } = output;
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
        if let Some(insert) = eq {
            let channel = p.track(after).and_then(|t| t.channel).ok_or("new stem has no channel")?;
            p.channel_mut(channel).ok_or("new stem channel missing")?.devices.push(insert.clone());
        }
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
#[path = "separation_tests.rs"]
mod tests;
