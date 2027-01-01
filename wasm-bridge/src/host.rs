// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! In-memory context for the desktop's document commands.
use crate::args::Args;
use crate::commands::content_at;
use crate::notes;
use crate::notes::{ClipAt, clip_mut, locate};
use serde_json::{Value, json};
use suhina_model::*;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CommandError(String);
impl CommandError {
    pub fn removing_group_processing(_: Vec<TrackId>) -> Self {
        Self("group-processing".into())
    }
    pub fn new(s: String) -> Self {
        Self(s)
    }
}
impl From<String> for CommandError {
    fn from(s: String) -> Self {
        Self(s)
    }
}
impl From<&str> for CommandError {
    fn from(s: &str) -> Self {
        Self(s.into())
    }
}
impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
#[derive(Default)]
pub(crate) struct SyncState {
    pub unheard: bool,
    pub mixer_edits: Vec<ParamEdit>,
}
pub(crate) struct ParamEdit {
    pub track: TrackId,
    pub device: usize,
    pub param: usize,
    pub value: f64,
    pub key: u64,
}
#[derive(Default)]
pub(crate) struct Boards {
    pub automation: Option<crate::automation_range::AutomationClip>,
    pub automation_lanes: Vec<crate::automation_range::CopiedLane>,
    pub notes: Option<notes::NoteClipboard>,
}
pub(crate) struct Session {
    pub selection: crate::selection::Selection,
    pub project: Project,
    pub sync: SyncState,
    pub clipboards: Boards,
    pub plugins: NoPlugins,
    pub audio: suhina_engine::AudioPool,
}
impl Session {
    pub fn project(&self) -> &Project {
        &self.project
    }
    pub fn audio(&self) -> &suhina_engine::AudioPool {
        &self.audio
    }
    pub fn loaded_path(&self, _: &str, _: Option<&str>) -> Option<std::path::PathBuf> {
        None
    }
}
pub(crate) mod files {
    use super::*;
    // The moveMany allowlist excludes toNewTrack until the shared track
    // creation command can run without the native host.
    pub fn add_track(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
        Err("native-required".into())
    }
    pub const MAX_TRACKS: usize = 1024;
    pub struct Tempo {
        pub bpm: f64,
        pub source: TempoSource,
    }
    pub fn file_tempo(_: &std::path::Path, _: &suhina_engine::AudioData) -> Option<Tempo> {
        None
    }
    pub fn clip_tempo_source(s: TempoSource) -> TempoSource {
        s
    }
}
pub(crate) mod ara {
    use super::*;
    pub fn remap_hosts(
        _: &mut Project,
        _: TrackId,
        _: &mut [Clip],
        hosts: &[(DeviceId, String, DeviceKind)],
    ) -> Result<(), CommandError> {
        if hosts.is_empty() { Ok(()) } else { Err("native-required".into()) }
    }
    include!("../../crates/session/src/shared_ara.rs");
}
pub(crate) mod editing {
    use super::*;
    pub const MIN_PART: f64 = 1e-6;
    const MAX_CUTS: usize = 64;
    include!("../../crates/session/src/shared_editing.rs");
}
pub(crate) mod clip_audio {
    use super::*;
    use std::path::PathBuf;
    fn tempo_candidates(_: &std::path::Path, _: Option<&suhina_engine::AudioData>) -> [Option<f64>; 3] {
        [None; 3]
    }
    const MAX_MARKERS: usize = 100000;
    const SAME_MARKER: f64 = 1e-6;
    const TRANSIENT_GAP_SECONDS: f64 = 0.04;
    const SNAP_SECONDS: f64 = 0.025;
    const MARKER_GAP_SECONDS: f64 = 0.1;
    include!("../../crates/session/src/shared_clip_audio.rs");
}
pub(crate) struct NoPlugins;
impl NoPlugins {
    pub fn param_range(&self, _: u64, _: u32) -> Option<Option<(f64, f64)>> {
        None
    }
}
pub(crate) fn plugin_key_at_path(_: &Project, _: TrackId, _: &[usize]) -> Option<u64> {
    None
}
pub(crate) mod devices {
    use super::*;
    use suhina_device_api::Role;
    const MAX_DEVICE_NAME: usize = 200;
    pub fn device_entry(_: &mut Session, _: TrackId, _: &[usize]) -> Option<Value> {
        None
    }
    include!("../../crates/session/src/shared_devices.rs");
    pub fn plugin_param_id(_: &str) -> Result<u32, CommandError> {
        Err("native-required".into())
    }
    pub fn plugin_value(_: &Session, _: TrackId, _: &[usize], _: u32, _: f64) -> Result<f64, CommandError> {
        Err("native-required".into())
    }
    pub fn sd_graph(_: &Device) -> Result<suhina_device_sdk::DeviceGraph, CommandError> {
        Err("native-required".into())
    }
}
impl From<IdsExhausted> for CommandError {
    fn from(e: IdsExhausted) -> Self {
        Self(e.to_string())
    }
}
pub(crate) mod slot_block {
    use super::*;
    pub fn delete(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
        Err("native-required".into())
    }
}

pub(crate) mod track_kind {
    use super::*;
    pub fn fit_empty_for(session: &mut Session, track: TrackId, content: ContentId) -> Result<bool, CommandError> {
        let target = session.project.track(track).ok_or("unknown-track")?;
        let material = session.project.content(content).ok_or("missing-content")?;
        if material.lanes.iter().all(|l| match l.data {
            LaneData::Notes(_) => target.content.notes,
            LaneData::Audio(_) => target.content.audio,
        }) {
            Ok(false)
        } else {
            Err("native-required".into())
        }
    }
}
pub(crate) fn plugin_key_at(_: &Project, _: TrackId, _: usize) -> Option<u64> {
    None
}
impl NoPlugins {
    pub fn carry(&self, _: u64, _: TrackId, _: (String, String), _: String, _: String) {}
}

pub(crate) mod device_groups {
    use super::*;
    pub use suhina_device_api::Role as Kind;
    pub fn kind_of(_: &Session, d: &Device) -> Kind {
        if let DeviceKind::Builtin(id) = &d.kind
            && let Some(info) = suhina_device_registry::info(id)
        {
            return info.role;
        }
        Kind::Effect
    }
}
