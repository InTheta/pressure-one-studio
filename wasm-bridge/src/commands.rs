// SPDX-License-Identifier: GPL-3.0-or-later
//! In-memory project commands. Desktop-only requests must go back to the native host.
use crate::portable::*;
use serde_json::{Value, json};
use suhina_engine::model::*;

#[derive(Default)]
pub(crate) struct History {
    past: Vec<Project>,
    future: Vec<Project>,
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

fn edit(project: &mut Project, id: &str, p: &Value) -> ResultValue {
    match id {
        "clip.move" => {
            fields(p, &["clip", "start"])?;
            let clip_id = ClipId(number(&p["clip"])?);
            let start = p["start"].as_f64().filter(|x| *x >= 0.).ok_or("invalid-start")?;
            let lane = project
                .arrangement
                .lanes
                .iter()
                .find(|l| l.clips.iter().any(|c| c.id == clip_id))
                .ok_or("unknown-clip")?;
            let track = lane.track.ok_or("missing-track")?;
            if project
                .channel_of_track(track)
                .is_some_and(|c| !c.automation.is_empty() || c.devices.iter().any(|d| !d.automation.is_empty()))
                || !project.arrangement.takes.is_empty()
            {
                return Err("native-required");
            }
            let lane = project
                .arrangement
                .lanes
                .iter_mut()
                .find(|l| l.clips.iter().any(|c| c.id == clip_id))
                .ok_or("unknown-clip")?;
            let at = lane.clips.iter().position(|c| c.id == clip_id).ok_or("unknown-clip")?;
            let mut clip = lane.clips.remove(at);
            if lane.clips.iter().any(|c| c.start < start + clip.length && start < c.start + c.length) {
                return Err("native-required");
            }
            clip.start = start;
            let index = insert_moved(&mut lane.clips, clip);
            Ok(json!({"clip":clip_id.0,"start":start,"track":track.0,"index":index}))
        }
        "track.setVolume" => {
            fields(p, &["tracks", "db"])?;
            let db = match p["db"].as_str() {
                Some("-inf") => f64::NEG_INFINITY,
                _ => p["db"].as_f64().filter(|x| *x <= MAX_VOLUME_DB).ok_or("invalid-db")?,
            };
            let gain = gain_of_db(db);
            let mut ids = Vec::new();
            let mut off = false;
            for v in p["tracks"].as_array().filter(|t| !t.is_empty()).ok_or("missing-tracks")? {
                let tid = resolve_track(project, Some(v), "track").map_err(|_| "unknown-track")?;
                if ids.contains(&tid.0) || project.track(tid).is_some_and(|track| track.is_folder()) {
                    continue;
                }
                let channel = project.channel_of_track_mut(tid).ok_or("unknown-track")?;
                off |= set_gain(channel, gain);
                ids.push(tid.0);
            }
            Ok(with_override(json!({"tracks":ids,"volume_db":vec![to_db(gain);ids.len()]}), off))
        }
        "device.setParam" => {
            fields(p, &["track", "device", "param", "value", "normalized"])?;
            let tid = resolve_track_or_main(project, p.get("track"), "track").map_err(|_| "unknown-track")?;
            let index = number(&p["device"])? as usize;
            let param = p["param"].as_str().ok_or("missing-param")?;
            let device =
                project.channel_of_track_mut(tid).and_then(|c| c.devices.get_mut(index)).ok_or("unknown-device")?;
            let DeviceKind::Builtin(kind) = &device.kind else { return Err("native-required") };
            if kind == "sampler" || kind == "eq" && param.starts_with("audition") {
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
        _ => Err("unsupported-operation"),
    }
}

impl History {
    pub(crate) fn execute(&mut self, project: &mut Project, request: &Value) -> ResultValue {
        let id = request["id"].as_str().ok_or("missing-id")?;
        let params = &request["params"];
        if matches!(id, "edit.undo" | "edit.redo") {
            fields(params, &[])?;
            let undo = id == "edit.undo";
            let (from, to) = if undo { (&mut self.past, &mut self.future) } else { (&mut self.future, &mut self.past) };
            let restore = from.pop().ok_or(if undo { "nothing to undo" } else { "nothing to redo" })?;
            to.push(std::mem::replace(project, restore));
            return Ok(if undo { json!({"undone":true}) } else { json!({"redone":true}) });
        }
        let mut next = project.clone();
        let reply = edit(&mut next, id, params)?;
        next.validate().map_err(|_| "invalid-project")?;
        if next != *project {
            if self.past.len() >= 64 {
                self.past.remove(0);
            }
            self.past.push(std::mem::replace(project, next));
            self.future.clear();
        }
        Ok(reply)
    }
}
