// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! The attached editor owns the command schemas. This boundary narrows authority for one task.
use super::*;

pub(super) fn names() -> Vec<&'static str> {
    vec![
        "studio_context",
        "studio_command",
        "command_list",
        "command_run",
        "command_batch",
        "project_inspect",
        "agent_knowledge",
        "audio_listen",
        "project_render",
        "project_open",
    ]
}
pub(super) fn extend(tools: &mut V) {
    let string = json!({"type":"string"});
    let step = json!({"type":"object","properties":{"id":string,"params":{"type":"object"}},"required":["id"],"additionalProperties":false});
    let more = json!([
        {"name":"command_list","description":"Discover available native commands and exact parameter schemas. Filter by command substring. include_restricted also shows blocked editor schemas with the reason.","inputSchema":{"type":"object","properties":{"filter":string,"include_restricted":{"type":"boolean"}},"additionalProperties":false}},
        {"name":"command_run","description":"Run a discovered read, analysis or edit on this project. Read studio_context first. Additional actions require separate approval.","inputSchema":step},
        {"name":"command_batch","description":"Run ordered steps on this project. Stops on first failure. Each edit has its own receipt and undo step.","inputSchema":{"type":"object","properties":{"steps":{"type":"array","items":step,"minItems":1,"maxItems":32},"stop_on_error":{"type":"boolean","enum":[true]}},"required":["steps"],"additionalProperties":false}},
        {"name":"project_inspect","description":"Inspect this task's project without exposing file paths.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"agent_knowledge","description":"Read a native music guide by id or query.","inputSchema":{"type":"object","properties":{"id":string,"query":string},"additionalProperties":false}}
    ]);
    if let (Some(dst), Some(src)) = (tools.as_array_mut(), more.as_array()) {
        dst.extend_from_slice(src);
    }
}
fn keys(v: &V, allowed: &[&str]) -> bool {
    v.as_object().is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str())))
}
fn read(id: &str) -> bool {
    matches!(
        id,
        "project.list"
            | "project.info"
            | "project.tracks"
            | "project.clips"
            | "project.markers"
            | "project.launcher"
            | "project.selection"
            | "arrangement.audioOverlaps"
            | "clip.beatGrid"
            | "clip.findTempo"
            | "clip.warpMarkers"
            | "clip.transients"
            | "clip.scale"
            | "audio.analyze"
            | "mixer.levels"
            | "tempo.points"
            | "track.devices"
            | "launcher.state"
            | "device.list"
            | "device.read"
            | "device.pluginParams"
            | "instrument.analysis"
            | "automation.list"
            | "note.list"
            | "lfo.list"
            | "macro.list"
            | "record.state"
            | "separation.models"
            | "view.state"
            | "arrangement.versions"
            | "device.sdNodes"
            | "pad.sampleReplaceState"
    )
}
// New editor commands never gain implicit authority. Restrict additional whole-project edits
// to undoable, in-memory commands. Exclude paths, clipboard, loading code and hardware.
pub(super) fn native_edit(id: &str) -> bool {
    matches!(
        id,
        "automation.insertShape"
            | "project.setDefaultScale"
            | "clip.rename"
            | "clip.renameMany"
            | "clip.setColor"
            | "clip.setColorMany"
            | "clip.setFades"
            | "clip.shiftFades"
            | "clip.duplicate"
            | "clip.split"
            | "clip.splitAtTransients"
            | "clip.setLoop"
            | "clip.setTempo"
            | "clip.setLength"
            | "clip.setScale"
            | "clip.setSwing"
            | "clip.addWarpMarker"
            | "clip.moveWarpMarker"
            | "clip.removeWarpMarker"
            | "clip.addWarpMarkersAtTransients"
            | "clip.quantize"
            | "clip.quantizeWarpMarkers"
            | "clip.resetWarp"
            | "clip.setEnvelope"
            | "clip.create"
            | "transport.setTempo"
            | "transport.setTimeSignature"
            | "transport.setLoop"
            | "transport.setLoopEnabled"
            | "transport.setSwing"
            | "tempo.addPoint"
            | "tempo.movePoint"
            | "tempo.deletePoint"
            | "timeSignature.add"
            | "timeSignature.move"
            | "timeSignature.delete"
            | "track.add"
            | "track.renameClips"
            | "track.duplicate"
            | "track.move"
            | "track.moveTo"
            | "track.group"
            | "track.ungroup"
            | "track.folder"
            | "marker.add"
            | "marker.move"
            | "marker.rename"
            | "marker.setColor"
            | "marker.delete"
            | "note.add"
            | "note.delete"
            | "note.move"
            | "note.resize"
            | "note.setVelocity"
            | "note.setMuted"
            | "note.quantize"
            | "note.duplicate"
            | "note.split"
            | "note.join"
            | "note.fitToTime"
            | "note.humanize"
            | "note.fitToScale"
            | "note.invert"
            | "note.reverse"
            | "note.legato"
            | "note.stretch"
            | "note.setExpression"
            | "note.setReleaseVelocity"
            | "note.setVelocityRange"
            | "note.rampVelocity"
            | "note.randomizeVelocity"
            | "device.rename"
            | "device.move"
            | "device.duplicate"
            | "return.add"
            | "return.rename"
            | "clip.trim"
            | "clip.move"
            | "clip.moveSlot"
            | "clip.stretch"
            | "clip.setLegato"
            | "clip.setQuantization"
            | "clip.setStart"
            | "clip.moveWarpMarkers"
            | "clip.removeWarpMarkers"
            | "clip.setFollowAction"
            | "clip.setLaunchMode"
            | "clip.setOrigin"
            | "clip.correctBeatGrid"
            | "clip.double"
            | "clip.unlink"
            | "clip.link"
            | "track.setCrossfadeAssign"
            | "track.setGroup"
            | "track.colorGroup"
            | "range.split"
            | "range.duplicate"
            | "range.insertTime"
            | "marker.setLength"
            | "scene.insert"
            | "scene.duplicate"
            | "scene.rename"
            | "scene.setColor"
            | "device.group"
            | "device.ungroup"
            | "device.duplicateMany"
            | "device.setCollapsed"
            | "device.setSampleSlices"
            | "device.editSampleSlice"
            | "note.setLfo"
            | "note.removeLfo"
            | "note.bakeLfo"
            | "note.clearExpression"
            | "note.scaleExpression"
            | "note.lfoExpression"
            | "take.setColor"
            | "take.setCrossfade"
            | "take.moveCut"
            | "take.trimPiece"
    )
}
fn timing(id: &str, p: &V) -> bool {
    let valid = match id {
        "clip.trimMany" => {
            keys(p, &["clips", "edge", "by"])
                && matches!(p["edge"].as_str(), Some("start" | "end"))
                && p["by"].is_number()
        }
        "clip.moveMany" => keys(p, &["clips", "beats"]) && p["beats"].is_number(),
        _ => false,
    };
    valid
        && p["clips"].as_array().is_some_and(|a| {
            !a.is_empty()
                && a.len() <= 256
                && a.iter().all(|v| keys(v, &["clip"]) && v["clip"].is_u64())
                && a.iter().map(|v| v["clip"].as_u64()).collect::<std::collections::HashSet<_>>().len() == a.len()
        })
}
pub(super) fn clean(v: &mut V) {
    match v {
        V::Object(o) => {
            o.retain(|k, _| {
                !matches!(
                    k.as_str(),
                    "path"
                        | "file"
                        | "source"
                        | "audio_file"
                        | "absolute_file"
                        | "editor_instance"
                        | "project_id"
                        | "plugin_path"
                        | "audio_stream"
                        | "url"
                        | "folder"
                        | "data"
                        | "state_bytes"
                )
            });
            for x in o.values_mut() {
                clean(x);
            }
        }
        V::Array(a) => a.iter_mut().for_each(clean),
        V::String(s) if s.contains(":\\") || s.starts_with('/') || s.contains("://") || s.starts_with("\\\\") => {
            *v = V::Null
        }
        _ => (),
    }
}
fn regular(id: &str, focus: &V) -> bool {
    matches!(
        id,
        "track.adjustVolume"
            | "track.setMute"
            | "track.setSolo"
            | "track.setPan"
            | "track.rename"
            | "track.setColor"
            | "device.add"
            | "device.setParam"
            | "device.setEnabled"
            | "clip.setEnabled"
            | "transport.play"
            | "transport.stop"
            | "clip.trimMany"
            | "clip.moveMany"
    ) || focus["kind"] == "lane"
        && matches!(id, "automation.addPoint" | "automation.movePoint" | "automation.deletePoint")
}
// Predict each destination before invoking the native drag operation. A clamp or overlap
// would otherwise shorten a different clip before read-back can detect it.
fn check_timing(state: &V, p: &V) -> R<()> {
    let rows = state["clips"].as_array().ok_or("Missing clips")?;
    let selected = |c: &V| p["clips"].as_array().is_some_and(|ids| ids.iter().any(|t| t["clip"] == c["id"]));
    let delta = p["beats"].as_f64().unwrap_or(0.);
    let by = p["by"].as_f64().unwrap_or(0.);
    for c in rows.iter().filter(|c| selected(c)) {
        let start = c["start"].as_f64().ok_or("Missing start")?;
        let length = c["length"].as_f64().ok_or("Missing length")?;
        let left = start + delta + if p["edge"] == "start" { by } else { 0. };
        let right = start + length + delta + if p["edge"] == "end" { by } else { 0. };
        if left < -1e-8 || right <= left || !right.is_finite() {
            return Err("Invalid destination".into());
        }
        for other in rows.iter().filter(|x| x["track"] == c["track"] && x["id"] != c["id"]) {
            if delta != 0. && selected(other) {
                continue;
            }
            let a = other["start"].as_f64().ok_or("Missing start")?;
            let b = a + other["length"].as_f64().ok_or("Missing length")?;
            if left < b - 1e-8 && right > a + 1e-8 {
                return Err("Destination overlaps another clip".into());
            }
        }
    }
    Ok(())
}

fn repeated(item: &V, id: &str, p: &V) -> bool {
    let Some(receipt) = item.get("timing") else { return false };
    item["id"] == id
        && receipt["edge"] == p["edge"]
        && receipt["beats"] == p["beats"]
        && receipt["by"] == p["by"]
        && receipt["clips"]
            .as_array()
            .zip(p["clips"].as_array())
            .is_some_and(|(a, b)| a.iter().any(|clip| b.contains(clip)))
}

fn scope_offers(focus: &V, id: &str) -> bool {
    focus.is_null()
        || match id {
            "marker.add" | "automation.insertShape" => focus["kind"] == "time",
            "clip.renameMany" | "clip.setColorMany" => {
                matches!(focus["kind"].as_str(), Some("track" | "clips" | "time"))
            }
            _ => false,
        }
}

impl Session {
    fn discover(&mut self, args: &V) -> R<V> {
        let mut query = args.clone();
        let audit = query.as_object_mut().and_then(|v| v.remove("include_restricted")).is_some_and(|v| v == true);
        let mut list = self.peer.as_mut().ok_or("Missing peer")?.call("command_list", query)?;
        let rows = list.as_array_mut().ok_or("Invalid catalog")?;
        let focus = &self.scope["focus"];
        let review = self.reviews_enabled();
        rows.retain_mut(|spec| {
            let Some(id) = spec["id"].as_str() else { return false };
            let regular_here = match focus["kind"].as_str() {
                Some("time" | "clips") => id.starts_with("clip.") || id.starts_with("transport."),
                Some("device") => matches!(id, "device.setEnabled" | "device.setParam") || id.starts_with("transport."),
                Some("lane") => id.starts_with("automation.") || id.starts_with("transport."),
                _ => true,
            };
            let visible = regular_here && regular(id, focus)
                || (read(id) && spec["effect"] == "read")
                || (native_edit(id) && scope_offers(focus, id) && spec["effect"] == "edit");
            if review && spec.get("attached_restriction").is_some() {
                return audit;
            }
            if review {
                if !visible {
                    spec["approval"] =
                        json!("Ask the user once for this exact action. Native editor policy still applies.");
                } else if matches!(
                    id,
                    "clip.moveMany"
                        | "clip.trimMany"
                        | "audio.analyze"
                        | "device.add"
                        | "device.setParam"
                        | "device.setEnabled"
                        | "track.adjustVolume"
                ) {
                    spec["approval"] = json!("Parameters outside the standard task grant need individual review.");
                }
                return true;
            }
            if audit && !visible {
                spec["restricted"] = json!(if native_edit(id) {
                    "Outside current focus"
                } else {
                    "Needs separate permission or a supported verification path. Do not dispatch."
                });
                return true;
            }
            if matches!(id, "clip.moveMany" | "clip.trimMany" | "audio.analyze")
                && let Some(fields) = spec["params"]["properties"].as_object_mut()
            {
                fields.retain(|k, _| {
                    !matches!(
                        k.as_str(),
                        "sample"
                            | "reference"
                            | "stack"
                            | "copy"
                            | "color"
                            | "toNewTrack"
                            | "tracksBy"
                            | "toTrack"
                            | "araEdits"
                    )
                });
            }
            visible
        });
        Ok(list)
    }
    fn step(&mut self, a: &V) -> R<V> {
        let id = a["id"].as_str().ok_or("Missing command")?;
        let empty = json!({});
        let p = a.get("params").unwrap_or(&empty);
        if read(id) {
            // project.list is editor-scoped. Our existing target check precedes this read.
            let mut out = if id == "project.list" {
                if p != &json!({}) {
                    return Err("No project list parameters".into());
                }
                self.peer.as_mut().ok_or("Missing peer")?.call("command_run", json!({"id":id,"params":{}}))?
            } else {
                self.execute(id, p)?
            };
            if id == "project.list" {
                let project = &self.scope["project"];
                if out["active"] != *project {
                    return self.stop("changed", id, "Project changed".into());
                }
                out["projects"].as_array_mut().ok_or("Missing projects")?.retain(|r| r["project"] == *project);
            }
            clean(&mut out);
            // Only the command name and numeric timing evidence stay in the local task log.
            let mut entry = json!({"id":id});
            if id == "clip.beatGrid"
                && let Some(around) = p["around"].as_f64()
            {
                entry["clip"] = out["clip"].clone();
                entry["around"] = json!(around);
                if let Some(nearest) = out["transients"].as_array().and_then(|r| {
                    r.iter()
                        .filter_map(|x| Some((x["beat"].as_f64()?, x["frame"].as_u64()?)))
                        .min_by(|a, b| (a.0 - around).abs().total_cmp(&(b.0 - around).abs()))
                }) {
                    entry["beat"] = json!(nearest.0);
                    entry["frame"] = json!(nearest.1);
                }
            }
            if let Ok(mut log) = fs::OpenOptions::new().create(true).append(true).open(self.base.join("reads")) {
                let _ = writeln!(log, "{entry}");
            }
            return Ok(out);
        }
        if native_edit(id) {
            if id == "automation.insertShape" {
                let devices = self.execute("track.devices", &json!({"track":p["track"]}))?;
                if !p["track"].is_u64()
                    || !p["device"].is_u64()
                    || p.get("point").is_some()
                    || !p["start"].as_f64().zip(p["end"].as_f64()).is_some_and(|(a, b)| a >= 0. && a < b)
                    || !devices.as_array().is_some_and(|rows| {
                        rows.iter().any(|d| {
                            d["index"] == p["device"]
                                && d["kind"] == "builtin"
                                && matches!(d["id"].as_str(), Some("airlift" | "dub-roll"))
                                && d["params"].as_array().is_some_and(|ps| ps.iter().any(|v| v["id"] == p["param"]))
                        })
                    })
                {
                    return self.stop("blocked", id, "Select a known effect parameter within the range".into());
                }
            }
            let specs = self.discover(&json!({"filter":id}))?;
            if !specs.as_array().is_some_and(|s| s.iter().any(|c| c["id"] == id && c["effect"] == "edit")) {
                return self.stop("blocked", id, "Command not available".into());
            }
            return self.edit(id, p);
        }
        if timing(id, p)
            && let Some(state) = &self.previous
        {
            check_timing(state, p)?;
            // Prevent a provider from issuing the same grouped correction again after
            // losing the reply or changing the order of its targets.
            let log = self.base.join("actions");
            if log.exists() {
                for line in fs::read_to_string(log)?.lines() {
                    let prev: V = serde_json::from_str(line)?;
                    if repeated(&prev, id, p) {
                        return self.stop("blocked", id, "Already applied this timing edit".into());
                    }
                }
            }
        }
        self.edit(id, p)
    }
    fn permitted(&self, a: &V) -> bool {
        if !keys(a, &["id", "params"]) {
            return false;
        }
        let Some(id) = a["id"].as_str() else { return false };
        let empty = json!({});
        let p = a.get("params").unwrap_or(&empty);
        let focus = &self.scope["focus"];
        if !p.is_object() {
            return false;
        }
        if read(id) {
            return id != "audio.analyze"
                || keys(p, &["clip", "track", "start", "seconds"])
                    && p["seconds"].as_f64().is_none_or(|s| s > 0. && s <= 30.);
        }
        if id == "automation.insertShape" && self.reviews_enabled() {
            return false;
        }
        if native_edit(id) {
            return scope_offers(focus, id)
                && p.get("gesture").is_none()
                && p.get("file").is_none()
                && p.get("path").is_none()
                && (focus.is_null() || self.previous.as_ref().is_some_and(|s| focus::permits(focus, s, id, p)));
        }
        if timing(id, p) {
            return self.previous.as_ref().is_some_and(|s| {
                focus::permits(focus, s, id, p)
                    && p["clips"].as_array().is_some_and(|ids| {
                        ids.iter().all(|target| {
                            s["clips"].as_array().is_some_and(|clips| clips.iter().any(|c| c["id"] == target["clip"]))
                        })
                    })
            });
        }
        allowed_in(focus, id, p) && self.previous.as_ref().is_some_and(|s| focus::permits(focus, s, id, p))
    }
    pub(super) fn dispatch(&mut self, name: &str, a: &V) -> R<V> {
        if name == "command_list" && keys(a, &["filter", "include_restricted"]) {
            return self.discover(a);
        }
        if name == "agent_knowledge" && keys(a, &["query", "id"]) {
            return self.peer.as_mut().ok_or("Missing peer")?.call(name, a.clone());
        }
        if !self.read {
            return self.stop("blocked", "", "Read studio_context first".into());
        }
        match name {
            "studio_command" | "command_run" if self.permitted(a) => self.step(a),
            "studio_command" | "command_run" if self.reviews_enabled() => {
                let permission = self.review_step(a)?;
                self.reviewed(a, permission)
            }
            "audio_listen" | "project_render" if self.reviews_enabled() => self.review_tool(name, a),
            "project_open" => Err("Attached sessions use the project opened by the user".into()),
            "command_batch"
                if keys(a, &["steps", "stop_on_error"]) && a.get("stop_on_error").is_none_or(|v| v == true) =>
            {
                let steps = a["steps"].as_array().ok_or("Missing steps")?;
                let edits = steps.iter().filter(|s| !read(s["id"].as_str().unwrap_or(""))).count();
                let done = fs::read_to_string(self.base.join("actions")).unwrap_or_default().lines().count();
                if steps.is_empty()
                    || steps.len() > 32
                    || edits + done > 12
                    || (!self.reviews_enabled() && !steps.iter().all(|s| self.permitted(s)))
                {
                    return self.stop("blocked", "", "Batch outside scope".into());
                }
                let permissions = steps
                    .iter()
                    .map(|step| if self.permitted(step) { Ok(None) } else { self.review_step(step).map(Some) })
                    .collect::<R<Vec<_>>>()?;
                let mut results = Vec::new();
                for (step, permission) in steps.iter().zip(permissions) {
                    self.check()?;
                    let value =
                        if let Some(permit) = permission { self.reviewed(step, permit)? } else { self.step(step)? };
                    results.push(json!({"id":step["id"],"ok":true,"result":value}));
                }
                let calls = fs::read_to_string(self.base.join("actions")).unwrap_or_default().lines().count();
                Ok(json!({"steps":results,"calls":calls}))
            }
            _ => self.stop("blocked", a["id"].as_str().unwrap_or(""), "Not allowed".into()),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Exercise the agent's schema filter against a standalone CLI without an editor or provider.
    #[test]
    #[ignore = "provide PRESSURE_CLI and PRESSURE_BLANK"]
    fn discovers_drum_synth_alongside_pressure_effects() -> R<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::copy(env::var("PRESSURE_BLANK")?, root.join("blank.suhina"))?;
        let mut peer = crate::checks::app(Path::new(&env::var("PRESSURE_CLI")?), root)?;
        let project = crate::checks::launch(&mut peer, "blank.suhina")?;
        let mut session = Session::new(json!({"project":project}), root)?;
        session.peer = Some(peer);
        let catalog = session.discover(&json!({"filter":"device."}))?;
        let commands = catalog.as_array().ok_or("Missing device commands")?;
        for id in ["device.list", "device.add"] {
            assert!(commands.iter().any(|row| row["id"] == id), "{id}");
        }
        // Standalone MCP has no attached-editor target. Query its native registry directly.
        let list = session
            .peer
            .as_mut()
            .ok_or("Missing peer")?
            .call("command_run", json!({"project":project,"id":"device.list","params":{}}))?;
        let devices = list.as_array().ok_or("Missing devices")?;
        for (id, role) in
            [("drum-synth", "instrument"), ("drum-enhancer", "effect"), ("airlift", "effect"), ("dub-roll", "effect")]
        {
            let matches: Vec<_> = devices.iter().filter(|row| row["id"] == id).collect();
            assert_eq!(matches.len(), 1, "{id}");
            assert_eq!(matches[0]["role"], role);
        }
        assert!(!allowed("device.add", &json!({"track":1,"id":"drum-synth"})));
        Ok(())
    }

    #[test]
    fn section_actions_stay_within_the_selected_range_and_tracks() {
        let scope = json!({"kind":"time","tracks":[12],"start":8,"end":24});
        let state = json!({"clips":[{"track":12,"id":8,"start":8,"length":16}]});
        let ok = |id, p| focus::permits(&scope, &state, id, &p);
        assert!(ok("marker.add", json!({"beat":8,"length":16})));
        assert!(!ok("marker.add", json!({"beat":8,"length":17})));
        assert!(ok("clip.setColorMany", json!({"clips":[{"clip":8}]})));
        assert!(!ok("device.add", json!({"track":12,"id":"airlift"})));
        let mut shape = json!({"track":12,"device":0,"start":20,"end":24});
        assert!(ok("automation.insertShape", shape.clone()));
        shape["track"] = json!(13);
        assert!(!ok("automation.insertShape", shape));
        for id in ["airlift", "dub-roll"] {
            assert!(allowed("device.add", &json!({"track":12,"id":id})));
        }
    }
    #[test]
    fn discovery_cannot_grant_unrelated_access() {
        for id in [
            "project.save",
            "project.export",
            "track.delete",
            "device.addPlugin",
            "library.search",
            "studio.control",
            "project.close",
            "audio.setOutput",
            "unknown",
        ] {
            assert!(!read(id) && !regular(id, &V::Null) && !native_edit(id), "{id}");
        }
        let mut v =
            json!({"audio_file":"private.wav","clip":7,"nested":[{"path":"secret","source":"project","beat":3}]});
        clean(&mut v);
        assert_eq!(v, json!({"clip":7,"nested":[{"beat":3}]}));
    }
    #[test]
    fn destination_and_focus_are_checked_for_every_clip() {
        let state = json!({"clips":[{"id":1,"track":4,"start":0,"length":3},{"id":2,"track":6,"start":0,"length":3},{"id":3,"track":4,"start":4,"length":4}]});
        let mut p = json!({"clips":[{"clip":1},{"clip":2}],"beats":1});
        let previous = json!({"id":"clip.moveMany","timing":p});
        assert!(repeated(&previous, "clip.moveMany", &json!({"clips":[{"clip":2},{"clip":1}],"beats":1})));
        assert!(!repeated(&previous, "clip.moveMany", &json!({"clips":[{"clip":1}],"beats":2})));
        let focus = json!({"kind":"track","track":4});
        assert!(!focus::permits(&focus, &state, "clip.moveMany", &p));
        assert!(timing("clip.moveMany", &p));
        assert!(check_timing(&state, &p).is_ok());
        for n in [-1, 2] {
            p["beats"] = json!(n);
            assert!(check_timing(&state, &p).is_err());
        }
        p["clips"] = json!([{"clip":1},{"clip":1}]);
        assert!(!timing("clip.moveMany", &p));
        p["clips"] = json!([{"clip":1}]);
        p["toTrack"] = json!(2);
        assert!(!timing("clip.moveMany", &p));
    }
}
