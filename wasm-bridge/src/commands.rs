// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! In-memory project commands. Desktop-only requests must go back to the native host.
pub(crate) use crate::args::Args;
pub(crate) use crate::portable::to_db;
use crate::portable::*;
use crate::{CommandError, Session, editing, files, notes};
#[path = "../../crates/session/src/commands/track/lifecycle.rs"]
mod lifecycle;
include!("../../crates/session/src/commands/shared_main.rs");
include!("../../crates/session/src/commands/shared_selection.rs");
include!("../../crates/session/src/commands/shared_transport.rs");
use crate::named::find_one;
use suhina_engine::{MAX_START_BEAT, Quantization};
include!("../../crates/session/src/shared_commands.rs");
include!("../../crates/session/src/commands/shared_track.rs");
include!("../../crates/session/src/commands/shared_clip.rs");
include!("../../crates/session/src/shared_move.rs");
include!("../../crates/session/src/commands/shared_marker.rs");
use serde_json::{Value, json};
use suhina_engine::model::*;

// Immutable across mixer gestures. Only edits that change clip placement need a fresh map.
type Origins = std::sync::Arc<std::collections::BTreeMap<ClipId, (ClipId, f64)>>;
type Snapshot = (Project, Origins);

#[derive(Default)]
pub(crate) struct History {
    selection: crate::selection::Selection,
    gesture: Option<String>,
    origins: Origins,
    past: Vec<Snapshot>,
    future: Vec<Snapshot>,
}

type ResultValue = Result<Value, &'static str>;

fn fields(p: &Value, allowed: &[&str]) -> Result<(), &'static str> {
    if !p.as_object().is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str()))) {
        return Err("unsupported-parameters");
    }
    Ok(())
}

fn number(v: &Value) -> Result<u32, &'static str> {
    v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("invalid-id")
}

fn edit(ctx: &mut Session, id: &str, p: &Value) -> ResultValue {
    let project = &mut ctx.project;
    match id {
        "device.add" | "device.move" | "device.remove" | "device.setEnabled" => chain(project, id, p),
        "device.setParam" => {
            fields(p, &["track", "device", "param", "value", "normalized"])?;
            let tid = resolve_track_or_main(project, p.get("track"), "track").map_err(|_| "unknown-track")?;
            let index = number(&p["device"])? as usize;
            let param = p["param"].as_str().ok_or("missing-param")?;
            let device =
                project.channel_of_track_mut(tid).and_then(|c| c.devices.get_mut(index)).ok_or("unknown-device")?;
            let DeviceKind::Builtin(kind) = &device.kind else { return Err("native-required") };
            // Source tempo detection reads a file and mode can rewrite playback.
            if kind == "sampler" && matches!(param, "warp" | "warp_beats" | "source_bpm" | "mode")
                || kind == "eq" && param.starts_with("audition")
            {
                return Err("native-required");
            }
            let info = suhina_device_registry::info(kind).ok_or("unknown-device")?;
            let spec = info.param_index(param).and_then(|i| info.params.get(i)).ok_or("unknown-param")?;
            let value = match (p.get("value"), p.get("normalized")) {
                (Some(v), None) => spec.clamp(v.as_f64().ok_or("invalid-value")?),
                (None, Some(v)) => spec.from_normalized(v.as_f64().ok_or("invalid-value")?),
                _ => return Err("invalid-value"),
            };
            let off = set_value(device, param, value);
            Ok(with_override(json!({"device":index,"param":param,"value":value}), off))
        }
        op => {
            type Handler = fn(&mut Session, &Value) -> Result<Value, CommandError>;
            let (run, allowed): (Handler, &[&str]) = match op {
                "clip.select" => (select_clip, &["track", "clip", "index", "scene", "off"]),
                "clip.moveMany" => (move_clips, &["clips", "beats", "toTrack", "tracksBy", "stack", "color"]),
                "clip.move" => (move_clip, &["track", "clip", "index", "start", "toTrack", "stack", "color"]),
                "clip.rename" => (rename_clip, &["track", "clip", "index", "scene", "name"]),
                "clip.delete" => (delete_clips, &["clip", "clips", "track", "index", "scene"]),
                "clip.setEnabled" => (set_clip_enabled, &["clips", "enabled"]),
                "clip.trimMany" => (crate::clip_edges::trim_clips, &["clips", "edge", "by", "stack"]),
                "clip.trim" => {
                    (crate::clip_edges::trim_clip, &["clip", "track", "index", "start", "end", "loop", "stack"])
                }
                "clip.split" => (editing::split_clip, &["track", "clip", "index", "at", "ats"]),
                "clip.duplicate" => (duplicate_clips, &["clips", "stack", "linked"]),
                "clip.setFades" => (
                    set_clip_fades,
                    &["track", "clip", "index", "scene", "in", "out", "inShape", "outShape", "inCurve", "outCurve"],
                ),
                "clip.setLoop" => {
                    (crate::clip_shape::set_loop, &["track", "clip", "index", "scene", "loop", "start", "end"])
                }
                "clip.setColor" => (crate::clip_color::set_clip_color, &["track", "color", "clip", "index"]),
                "clip.setAudio" => (
                    crate::clip_shape::set_audio,
                    &[
                        "track",
                        "clip",
                        "index",
                        "scene",
                        "warp",
                        "mode",
                        "transpose",
                        "slice",
                        "tail",
                        "envelope",
                        "grain",
                        "scatter",
                        "formants",
                    ],
                ),
                "clip.setTempo" => {
                    (crate::clip_audio::set_tempo, &["track", "clip", "index", "scene", "bpm", "source"])
                }
                "clip.addWarpMarker" => {
                    (crate::clip_audio::add_warp_marker, &["track", "clip", "index", "scene", "beat"])
                }
                "clip.addWarpMarkersAtTransients" => (
                    crate::clip_audio::add_warp_markers_at_transients,
                    &["track", "clip", "index", "scene", "transients"],
                ),
                "clip.moveWarpMarker" => {
                    (crate::clip_audio::move_warp_marker, &["track", "clip", "index", "scene", "from", "beat"])
                }
                "clip.removeWarpMarker" => {
                    (crate::clip_audio::remove_warp_marker, &["track", "clip", "index", "scene", "beat"])
                }
                "clip.quantizeWarpMarkers" => (
                    crate::clip_audio::quantize_warp_markers,
                    &["track", "clip", "index", "scene", "grid", "amount", "start", "end", "transients"],
                ),
                "clip.transients" => {
                    (crate::clip_audio::transients, &["track", "clip", "index", "scene", "transients"])
                }
                "mixer.setMainVolume" => (set_main_volume, &["db", "gesture"]),
                "track.setVolume" => (set_volume, &["tracks", "db", "gesture"]),
                "track.setPan" => (set_pan, &["tracks", "pan", "gesture"]),
                "track.setMute" => (set_mute, &["tracks", "mute"]),
                "track.setSolo" => (set_solo, &["tracks", "solo", "exclusive"]),
                "track.setSend" => (crate::sends::set_send, &["track", "return", "level", "gesture"]),
                "track.setSendMode" => (crate::sends::set_send_mode, &["track", "return", "mode"]),
                "track.group" => (group_tracks, &["tracks", "name"]),
                "track.setGroup" => (set_group, &["track", "group", "index", "removeGroupProcessing"]),
                "track.ungroup" => (ungroup_track, &["track", "removeGroupProcessing"]),
                "return.add" => (crate::sends::add_return, &["name"]),
                "return.remove" => (crate::sends::remove_return, &["return"]),
                "return.rename" => (crate::sends::rename_return, &["return", "name"]),
                "automation.addPoint" => {
                    (crate::automation::add_point, &["track", "device", "param", "beat", "value", "curve", "shape"])
                }
                "automation.movePoint" => {
                    (crate::automation::move_point, &["track", "device", "param", "point", "beat", "value", "curve"])
                }
                "automation.deletePoint" => (crate::automation::delete_point, &["track", "device", "param", "point"]),
                "marker.add" => (add_marker, &["beat", "name", "length", "color"]),
                "marker.move" => (move_marker, &["index", "beat"]),
                "marker.delete" => (delete_marker, &["index"]),
                "marker.rename" => (rename_marker, &["index", "name"]),
                "marker.setColor" => (set_marker_color, &["index", "color"]),
                "transport.setTempo" => (set_tempo, &["bpm"]),
                "transport.setTimeSignature" => (crate::tempo::set_start_signature, &["numerator", "denominator"]),
                "tempo.addPoint" => (crate::tempo::add_point, &["beat", "bpm", "ramp"]),
                "tempo.movePoint" => (crate::tempo::move_point, &["point", "beat", "bpm", "ramp"]),
                "tempo.deletePoint" => (crate::tempo::delete_point, &["point"]),
                "timeSignature.add" => (crate::tempo::add_signature, &["bar", "numerator", "denominator"]),
                "timeSignature.move" => (crate::tempo::move_signature, &["bar", "to", "numerator", "denominator"]),
                "timeSignature.delete" => (crate::tempo::delete_signature, &["bar"]),
                "note.add" => (notes::add, &["track", "clip", "index", "scene", "notes", "replace", "covered"]),
                "note.move" => (
                    notes::move_notes,
                    &["track", "clip", "index", "scene", "notes", "beats", "semitones", "keys", "replace", "covered"],
                ),
                "note.resize" => (
                    notes::resize,
                    &[
                        "track", "clip", "index", "scene", "notes", "length", "by", "startBy", "lengths", "replace",
                        "covered",
                    ],
                ),
                "note.delete" => (notes::delete, &["track", "clip", "index", "scene", "notes"]),
                "note.setVelocity" => {
                    (notes::set_velocity, &["track", "clip", "index", "scene", "notes", "velocity", "by", "velocities"])
                }
                _ => return Err("unsupported-operation"),
            };
            fields(p, allowed)?;
            run(ctx, p)
                .map_err(|e| if e.to_string() == "native-required" { "native-required" } else { "invalid-parameters" })
        }
    }
}

// On the disposable edit clone only, carry the source id through every clone the
// desktop command makes. This includes the unnamed right half left when another
// clip lands in the middle. Restore opaque importer data before validation,
// comparison, graph construction or saving. Equal-looking stacked clips can
// belong to different recordings, so matching by position or content is unsafe.
fn mark_sources(project: &mut Project) {
    for c in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        c.extensions.0.push(Extension {
            format: String::new(),
            key: String::new(),
            data: c.id.0.to_le_bytes().to_vec(),
        });
    }
}

impl History {
    pub(crate) fn clip_map(&self, project: &Project) -> Value {
        Value::Array(
            project
                .arrangement
                .lanes
                .iter()
                .flat_map(|l| &l.clips)
                .map(|c| {
                    let (original, cut) = self.origins.get(&c.id).copied().unwrap_or((c.id, 0.));
                    json!({"clip":c.id.0,"originalClip":original.0,"cutBeats":cut})
                })
                .collect(),
        )
    }

    fn inherit(
        &self,
        old: &Project,
        new: &mut Project,
        op: &str,
        params: &Value,
        reply: &Value,
    ) -> Result<Origins, &'static str> {
        use std::collections::BTreeMap;
        let before: BTreeMap<_, _> =
            old.arrangement.lanes.iter().flat_map(|l| &l.clips).map(|c| (c.id, c.start)).collect();
        let mut placed = BTreeMap::new();
        match op {
            "clip.move" => {
                placed.insert(ClipId(number(&reply["clip"])?), reply["start"].as_f64().ok_or("invalid-placement")?);
            }
            "clip.duplicate" => {
                for entry in reply["clips"].as_array().ok_or("invalid-placement")? {
                    placed.insert(ClipId(number(&entry["clip"])?), entry["start"].as_f64().ok_or("invalid-placement")?);
                }
            }
            "clip.moveMany" => {
                let by = params["beats"].as_f64().ok_or("invalid-placement")?;
                for (track, index) in clip_list(old, params).map_err(|_| "invalid-placement")? {
                    let c = old
                        .arrangement
                        .lanes
                        .iter()
                        .find(|l| l.track == Some(track))
                        .and_then(|l| l.clips.get(index))
                        .ok_or("invalid-placement")?;
                    placed.insert(c.id, (c.start + by).max(0.));
                }
            }
            _ => {}
        }
        let mut origins = BTreeMap::new();
        for c in new.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
            let marker = c.extensions.0.pop().ok_or("missing-source")?;
            let source = ClipId(u32::from_le_bytes(marker.data.try_into().map_err(|_| "missing-source")?));
            let (original, cut) = self.origins.get(&source).copied().unwrap_or((source, 0.));
            let base = placed
                .get(&c.id)
                .or_else(|| placed.get(&source))
                .or_else(|| before.get(&source))
                .ok_or("missing-source")?;
            let cut = cut + (c.start - base);
            if original != c.id || cut != 0. {
                origins.insert(c.id, (original, cut));
            }
        }
        Ok(origins.into())
    }

    pub(crate) fn execute(
        &mut self,
        project: &mut Project,
        request: &Value,
        audio: &suhina_engine::AudioPool,
        apply: impl FnOnce(&Project, &[crate::ParamEdit]) -> Result<(), &'static str>,
    ) -> ResultValue {
        let id = request["id"].as_str().ok_or("missing-id")?;
        let params = &request["params"];
        if matches!(id, "edit.undo" | "edit.redo") {
            fields(params, &[])?;
            self.gesture = None;
            let undo = id == "edit.undo";
            let (from, to) = if undo { (&mut self.past, &mut self.future) } else { (&mut self.future, &mut self.past) };
            apply(&from.last().ok_or(if undo { "nothing to undo" } else { "nothing to redo" })?.0, &[])?;
            let (mut restore, origins) = from.pop().ok_or(if undo { "nothing to undo" } else { "nothing to redo" })?;
            // Never reissue a stable id after undo. See Session::undo.
            restore.next_id = restore.next_id.max(project.next_id);
            to.push((std::mem::replace(project, restore), std::mem::replace(&mut self.origins, origins)));
            return Ok(if undo { json!({"undone":true}) } else { json!({"redone":true}) });
        }
        let gesture = gesture_of(params).map_err(|_| "invalid-parameters")?;
        if id == "history.endGesture" {
            fields(params, &["gesture"])?;
            let name = gesture.ok_or("invalid-parameters")?;
            let ended = self.gesture.as_deref() == Some(name);
            if ended {
                self.gesture = None;
            }
            return Ok(json!({"ended":ended}));
        }
        if !params.is_object()
            || (params.get("gesture").is_some()
                && !matches!(id, "track.setVolume" | "track.setPan" | "mixer.setMainVolume" | "track.setSend"))
        {
            return Err("unsupported-parameters");
        }
        let mut ctx = Session {
            project: project.clone(),
            sync: Default::default(),
            selection: self.selection,
            plugins: crate::NoPlugins,
            clipboards: Default::default(),
            audio: audio.clone(),
        };
        let trace = matches!(
            id,
            "clip.move"
                | "clip.moveMany"
                | "clip.duplicate"
                | "clip.trim"
                | "clip.trimMany"
                | "clip.split"
                | "clip.delete"
        );
        if trace {
            mark_sources(&mut ctx.project);
        }
        let mut reply = edit(&mut ctx, id, params)?;
        ctx.project.order_launcher_columns();
        if id.starts_with("device.") {
            crate::devices::follow_instruments(&mut ctx, project);
            if id == "device.add" {
                crate::devices::follow_preset(&mut ctx, params, &reply);
            }
        }
        let mut next = ctx.project;
        next.assign_ids().map_err(|_| "ids-exhausted")?;
        let origins = if trace { self.inherit(project, &mut next, id, params, &reply)? } else { self.origins.clone() };
        next.drop_lost_mappings();
        if id == "device.add" {
            let track = track_or_main_id(&next, params).map_err(|_| "unknown-track")?;
            let i = number(&reply["device"])? as usize;
            reply["device_id"] =
                json!(next.channel_of_track(track).and_then(|c| c.devices.get(i)).ok_or("unknown-device")?.id.0);
        }
        if !project.tracks.iter().map(|t| t.id).eq(next.tracks.iter().map(|t| t.id)) {
            for t in &mut next.tracks {
                if t.color.is_none() {
                    t.color = Some(match project.tracks.iter().position(|old| old.id == t.id) {
                        Some(place) => crate::colors::track_color(None, place),
                        None => crate::colors::MIDI,
                    });
                }
            }
        }
        next.validate().map_err(|_| "invalid-project")?;
        let joins = gesture.is_some() && self.gesture.as_deref() == gesture;
        if next != *project {
            apply(&next, &ctx.sync.mixer_edits)?;
            let before = std::mem::replace(project, next);
            if !joins {
                if self.past.len() >= 256 {
                    self.past.remove(0);
                }
                self.past.push((before, std::mem::replace(&mut self.origins, origins)));
                self.gesture = gesture.map(str::to_owned);
            }
            self.future.clear();
        } else if !joins && !matches!(id, "clip.select" | "clip.transients") {
            self.gesture = None;
        }
        self.selection = ctx.selection;
        Ok(reply)
    }
}

fn chain(project: &mut Project, id: &str, p: &Value) -> ResultValue {
    use suhina_device_api::Role;
    let track = track_or_main_id(project, p).map_err(|_| "unknown-track")?;
    let midi = project.track(track).is_some_and(|t| t.content.notes);
    let devices = &mut project.channel_of_track_mut(track).ok_or("unknown-track")?.devices;
    let role = |d: &Device| match &d.kind {
        DeviceKind::Builtin(k) => suhina_device_registry::info(k).map(|v| v.role),
        _ => None,
    };
    if devices.iter().any(|d| role(d).is_none()) {
        return Err("native-required");
    }
    let i = if id == "device.add" { 0 } else { number(&p["device"])? as usize };
    if id != "device.add" && i >= devices.len() {
        return Err("unknown-device");
    }
    let result = match id {
        "device.setEnabled" => {
            fields(p, &["track", "device", "enabled"])?;
            let enabled = p["enabled"].as_bool().ok_or("invalid-enabled")?;
            devices[i].enabled = enabled;
            json!({"device":i,"enabled":enabled})
        }
        "device.remove" => {
            fields(p, &["track", "device"])?;
            let name = devices.remove(i).name;
            json!({"removed":name,"devices":devices.len()})
        }
        "device.move" => {
            fields(p, &["track", "device", "to"])?;
            let to = number(&p["to"])? as usize;
            if to > devices.len() {
                return Err("invalid-position");
            }
            let to = to - usize::from(to > i);
            let device = devices.remove(i);
            devices.insert(to, device);
            json!({"device":to})
        }
        _ => {
            fields(p, &["track", "id", "stock", "position"])?;
            let preset = if let Some(stock) = p.get("stock") {
                let preset = &suhina_device_registry::stock_preset(stock.as_str().ok_or("invalid-stock")?)
                    .ok_or("unknown-stock")?
                    .preset;
                if preset.file.is_some() || preset.instrument.is_some() {
                    return Err("native-required");
                }
                Some(preset.clone())
            } else {
                None
            };
            let key = p["id"].as_str().or_else(|| preset.as_ref().map(|v| v.device)).ok_or("missing-device")?;
            if preset.as_ref().is_some_and(|v| v.device != key) {
                return Err("invalid-stock");
            }
            let info = suhina_device_registry::info(key).ok_or("unknown-device")?;
            if info.role != Role::Effect && !midi {
                return Err("midi-track-required");
            }
            let prefix = devices.iter().take_while(|d| role(d) == Some(Role::MidiEffect)).count();
            let default = if info.role == Role::Effect { devices.len() } else { prefix };
            let mut position = p.get("position").map(number).transpose()?.map_or(default, |x| x as usize);
            if position > devices.len() || info.role == Role::Instrument && position != prefix {
                return Err("invalid-position");
            }
            let replaced = if info.role == Role::Instrument {
                devices.iter().position(|d| role(d) == Some(Role::Instrument)).map(|i| {
                    position = i;
                    devices.remove(i).name
                })
            } else {
                None
            };
            if devices.len() >= MAX_DEVICES {
                return Err("device-limit");
            }
            let name = preset
                .as_ref()
                .map_or_else(|| info.name.to_string(), |v| crate::devices::preset_device_name(&v.name, &info.name));
            let mut device = Device::new(name.clone(), DeviceKind::Builtin(key.into()));
            device.params = if let Some(v) = &preset {
                device.set_preset_of(&info.name);
                v.params.iter().map(|(id, v)| DeviceParam::new(*id, *v)).collect()
            } else {
                suhina_device_registry::new_device_params(key).iter().map(|(id, v)| DeviceParam::new(*id, *v)).collect()
            };
            devices.insert(position, device);
            json!({"device":position,"id":key,"name":name,"preset":preset.map(|v|v.name),"file":null,"replaced":replaced})
        }
    };
    if !devices
        .iter()
        .map(|d| match role(d) {
            Some(Role::MidiEffect) => 0,
            Some(Role::Instrument) => 1,
            _ => 2,
        })
        .is_sorted()
    {
        return Err("invalid-position");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_groups_until_matching_end_and_commits_every_move() {
        let mut history = History::default();
        let mut project = Project::default();
        let audio = suhina_engine::AudioPool::new();
        let mut run = |id: &str, params: Value| {
            history.execute(&mut project, &json!({"id":id,"params":params}), &audio, |_, _| Ok(()))
        };
        assert!(run("return.add", json!({"name":"Room"})).is_ok());
        for db in [-7, -9] {
            assert!(run("track.setVolume", json!({"tracks":["Room"],"gesture":"drag","db":db})).is_ok());
        }
        assert_eq!(run("history.endGesture", json!({"gesture":"other"})), Ok(json!({"ended":false})));
        assert_eq!(run("history.endGesture", json!({"gesture":"drag"})), Ok(json!({"ended":true})));
        assert!(run("track.setPan", json!({"tracks":["Room"],"pan":0.5,"gesture":"drag"})).is_ok());
        assert!(run("edit.undo", json!({})).is_ok());
        assert_eq!(run("history.endGesture", json!({"gesture":"drag"})), Ok(json!({"ended":false})));
        assert!(run("edit.undo", json!({})).is_ok());
        assert_eq!(history.past.len(), 1);
        assert_eq!(history.future.len(), 2);
        assert_eq!(project.channels[0].volume, 1.);
        assert_eq!(history.future[1].0.channels[0].volume, gain_of_db(-9.));
    }

    #[test]
    fn live_decline_does_not_consume_an_edit_or_undo() {
        let mut history = History::default();
        let mut project = Project::default();
        let initial = project.clone();
        let audio = suhina_engine::AudioPool::new();
        let edit = json!({"id":"transport.setTempo","params":{"bpm":147.0}});
        let undo = json!({"id":"edit.undo","params":{}});
        assert_eq!(history.execute(&mut project, &edit, &audio, |_, _| Err("engine-busy")), Err("engine-busy"));
        assert_eq!(initial, project);
        assert!(history.execute(&mut project, &edit, &audio, |_, _| Ok(())).is_ok());
        assert_eq!(history.execute(&mut project, &undo, &audio, |_, _| Err("engine-busy")), Err("engine-busy"));
        assert_eq!(project.transport.tempo_bpm, 147.);
        assert!(history.execute(&mut project, &undo, &audio, |_, _| Ok(())).is_ok());
        assert_eq!(initial, project);
    }

    #[test]
    fn unknown_parameters_and_native_commands_fail_closed() {
        let mut history = History::default();
        let mut project = Project::default();
        let audio = suhina_engine::AudioPool::new();
        for (id, reason) in
            [("transport.setTempo", "unsupported-parameters"), ("device.loadPreset", "unsupported-operation")]
        {
            let request = json!({"id":id,"params":{"bpm":146,"extra":true}});
            assert_eq!(history.execute(&mut project, &request, &audio, |_, _| Ok(())), Err(reason));
        }
        assert!(history.past.is_empty());
        assert_eq!(project, Project::default());
    }
}
