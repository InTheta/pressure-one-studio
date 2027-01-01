// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One opened project: read, loaded, played and mixed by the desktop's own engine.
use crate::{decode, view};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use suhina_device_registry as registry;
use suhina_engine::model::*;
use suhina_engine::{
    AudioPool, ControlError, Controller, LaunchCommand, MIXER_PAN, MIXER_VOLUME, RenderInputs, RenderOptions, Renderer,
};

/// The largest project document read.
const MAX_DOCUMENT: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    /// Saved by a version this engine does not know.
    Newer,
    Invalid,
}

/// What the page asks of one mixer strip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mix {
    Volume(f64),
    Pan(f64),
    Mute(bool),
    Solo(bool),
}

struct Player {
    renderer: Renderer,
    controller: Controller,
}

pub struct Session {
    project: Project,
    history: crate::commands::History,
    pool: AudioPool,
    player: Option<Player>,
    /// Bytes of decoded audio held, and the most allowed.
    used: usize,
    limit: usize,
    /// The bundled samples something in the project plays, by number.
    wanted: BTreeMap<usize, String>,
}

impl Session {
    pub fn clip_map(&self) -> Value {
        self.history.clip_map(&self.project)
    }

    pub(crate) fn execute(&mut self, request: &Value) -> Result<Value, &'static str> {
        self.history.execute(&mut self.project, request, &self.pool, |next, edits| {
            if let Some(player) = &mut self.player {
                // A single fader message is atomic. A multi-strip edit must either
                // land together or leave the entire playing graph untouched.
                if let [e] = edits {
                    match player.controller.set_device_param(e.track, e.device, e.param, e.value) {
                        Ok(()) => return Ok(()),
                        Err(suhina_engine::ControlError::NeedsGraph(_)) => (),
                        Err(_) => return Err("engine-busy"),
                    }
                }
                player.controller.update(next).map_err(|_| "engine-busy")?;
            }
            Ok(())
        })
    }

    pub(crate) fn unload_player(&mut self) {
        self.player = None;
    }

    pub(crate) fn document(&self) -> String {
        suhina_project_file::to_json(&self.project)
    }

    pub fn open(document: &[u8], limit: usize) -> Result<Self, OpenError> {
        if document.len() > MAX_DOCUMENT {
            return Err(OpenError::Invalid);
        }
        let raw = std::str::from_utf8(document).map_err(|_| OpenError::Invalid)?;
        let mut project = suhina_project_file::from_json(raw).map_err(|error| {
            if serde_json::from_str::<Value>(raw)
                .ok()
                .and_then(|v| v["version"].as_u64())
                .is_some_and(|v| v > suhina_project_file::VERSION)
                || error.0.contains("newer Suhina")
            {
                OpenError::Newer
            } else {
                OpenError::Invalid
            }
        })?;
        project.assign_ids().map_err(|_| OpenError::Invalid)?;
        let wanted = wanted(&project);
        Ok(Self { history: Default::default(), project, pool: AudioPool::new(), player: None, used: 0, limit, wanted })
    }

    /// The project for the page. The length is the engine's own once [`Session::start`] ran.
    pub fn view(&self) -> Value {
        let seconds = match &self.player {
            Some(player) => player.renderer.length() as f64 / f64::from(player.renderer.sample_rate()),
            None => 0.0,
        };
        let mut view = view::project(&self.project, seconds);

        view["samples"] = json!(self.wanted.keys().collect::<Vec<_>>());
        view
    }

    /// Decodes bundled sample `index` and returns its overview, or nothing when no clip or
    /// device plays it.
    pub fn load(&mut self, index: usize, extension: &str, bytes: Vec<u8>) -> Result<Vec<u8>, decode::Failure> {
        let Some(file) = self.wanted.get(&index) else { return Ok(Vec::new()) };
        if extension != "flac" && !file.ends_with(extension) {
            return Err(decode::Failure::Unreadable);
        }
        let audio = decode::decode(bytes, extension, self.limit.saturating_sub(self.used))?;
        self.used += audio.samples.len() * size_of::<f32>();
        let columns = decode::overview(&audio);
        self.pool.files.insert(file.clone(), Arc::new(audio));
        Ok(columns)
    }

    /// Builds the engine at the output's sample rate, stopped at the start.
    pub fn start(&mut self, rate: u32) -> bool {
        self.build(rate, false)
    }

    /// Export hosts must discard this many initial frames and render as many extra at the end.
    pub fn start_export(&mut self, rate: u32) -> Option<usize> {
        if !self.build(rate, true) {
            return None;
        }
        Some(self.player.as_ref()?.renderer.latency() as usize)
    }

    fn build(&mut self, rate: u32, export: bool) -> bool {
        if !(8000..=192000).contains(&rate) {
            return false;
        }
        let options = if export { RenderOptions::PLAYING } else { RenderOptions::STOPPED };
        let inputs = RenderInputs::from_audio(&self.pool, registry::factory());
        let Ok(mut renderer) = Renderer::build(&self.project, inputs, rate, options) else {
            return false;
        };
        // Nothing else fills the stretched clips here, so the renderer does it as it goes.
        renderer.set_offline(true);
        renderer.set_render_threads(1);
        renderer.set_implicit_tones(export);
        let controller = renderer.controller();
        self.player = Some(Player { renderer, controller });
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub fn register(&mut self, index: usize, frames: usize, page: usize) -> bool {
        let Some(file) = self.wanted.get(&index) else { return false };
        let Some(size) = std::num::NonZeroUsize::new(page) else { return false };
        let budget = page.saturating_mul(24);
        if self.player.is_some()
            || frames == 0
            || self.pool.files.contains_key(file)
            || budget > self.limit.saturating_sub(self.used)
        {
            return false;
        }
        self.used += budget;
        self.pool.ranges.insert(file.clone(), Arc::new(FrameCache::new(frames, size)));
        self.pool
            .files
            .insert(file.clone(), Arc::new(AudioData { channels: 2, sample_rate: 48000, samples: vec![0.; 2] }));
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub fn cache(&self, index: usize) -> Option<&FrameCache> {
        self.pool.ranges.get(self.wanted.get(&index)?).map(Arc::as_ref)
    }

    /// Renders the next block of interleaved stereo.
    pub fn render(&mut self, out: &mut [f32]) {
        match &mut self.player {
            Some(player) => player.renderer.process(out),
            None => out.fill(0.0),
        }
        // Speakers never get a value that is not a number, whatever a project asks for.
        for sample in out.iter_mut().filter(|s| !s.is_finite()) {
            *sample = 0.0;
        }
    }

    /// The playhead in beats of the arrangement.
    pub fn beat(&self) -> f64 {
        self.player.as_ref().map_or(0.0, |player| player.controller.monitor().arrangement_beat())
    }

    pub fn command(&mut self, command: LaunchCommand) {
        if let Some(player) = &mut self.player {
            player.renderer.handle(command);
        }
    }

    /// Repeats `from` to `to` in beats, or plays through.
    pub fn repeat(&mut self, range: Option<(f64, f64)>) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let Some(player) = self.player.as_mut() {
            return player.renderer.set_direct_loop(range);
        }
        let original = self.project.transport.clone();
        let transport = &mut self.project.transport;
        match range.map(|(start, end)| LoopRange { start, end }) {
            Some(range) if !range.is_valid_region() => return false,
            Some(range) => {
                transport.loop_range = Some(range);
                transport.loop_enabled = true;
            }
            None => transport.loop_enabled = false,
        }
        // A playback loop must not change the authoring document or its revision.
        let applied = self.update();
        self.project.transport = original;
        applied
    }

    /// Changes a strip as the desktop does: a move by hand holds, so it turns the strip's
    /// automation of that value off.
    pub fn mix(&mut self, track: u32, change: Mix) -> bool {
        let track = TrackId(track);
        let Some(channel) = self.project.channel_of_track_mut(track) else { return false };
        let (name, live) = match change {
            Mix::Volume(value) if (0.0..=automation::MAX_VOLUME + 1e-9).contains(&value) => {
                channel.volume = value;
                (automation::VOLUME, Some((MIXER_VOLUME, value)))
            }
            Mix::Pan(value) if (-1.0..=1.0).contains(&value) => {
                channel.pan = value;
                (automation::PAN, Some((MIXER_PAN, value)))
            }
            Mix::Mute(on) => {
                channel.mute = on;
                (automation::MUTE, None)
            }
            Mix::Solo(on) => {
                channel.solo = on;
                ("", None)
            }
            _ => return false,
        };
        let mut held = false;
        for lane in channel.automation.iter_mut().filter(|lane| lane.param == name && lane.enabled) {
            lane.enabled = false;
            held = true;
        }
        if let (Some((device, value)), false, Some(player)) = (live, held, &mut self.player)
            && player.controller.set_device_param(track, device, 0, value).is_ok()
        {
            return true;
        }
        self.update()
    }

    /// Gives the engine the project as it is now, while it plays on.
    fn update(&mut self) -> bool {
        let Some(player) = &mut self.player else { return true };
        match player.controller.update(&self.project) {
            // The earlier changes wait for the next block. While stopped nothing asks for one.
            Err(ControlError::Full(_)) => {
                player.renderer.process(&mut [0.0; 256]);
                player.controller.update(&self.project).is_ok()
            }
            result => result.is_ok(),
        }
    }

    /// The loudest recent sample of each strip in the view's order, left then right.
    pub fn levels(&self, out: &mut Vec<f32>) {
        out.clear();
        let Some(player) = &self.player else { return };
        let monitor = player.controller.meter_monitor();
        let mut returns = Vec::new();
        for track in &self.project.tracks {
            let peak = monitor.track(track.id).unwrap_or_default().peak;
            let channel = track.channel.and_then(|id| self.project.channel(id));
            let back = channel.is_some_and(|c| c.role == ChannelRole::Effect);
            if back { &mut returns } else { &mut *out }.extend(peak);
        }
        out.append(&mut returns);
        if self.project.main_channel().is_some() {
            out.extend(monitor.main().peak);
        }
    }
}

/// The bundled samples that the arrangement's clips and the devices play.
fn wanted(project: &Project) -> BTreeMap<usize, String> {
    let mut wanted = BTreeMap::new();
    let mut want = |file: &str| {
        if let Some(index) = view::sample_index(file) {
            wanted.insert(index, file.to_owned());
        }
    };
    for placed in project.arrangement.lanes.iter().flat_map(|lane| &lane.clips) {
        for lane in project.content(placed.content).into_iter().flat_map(|content| content.lanes.iter()) {
            if let LaneData::Audio(region) = &lane.data {
                want(&region.file);
            }
        }
    }
    for channel in &project.channels {
        for (_, device) in walk_devices(&channel.devices) {
            if let Some(file) = device.sample_file() {
                want(file);
            }
        }
    }
    wanted
}
