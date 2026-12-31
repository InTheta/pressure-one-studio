// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Compare the same fields the agent saw, keeping unrelated observations out of receipts.
use super::*;

fn rows(value: &V) -> R<&[V]> {
    Ok(value.as_array().ok_or("Missing rows")?)
}
fn find<'a>(list: &'a mut V, key: &str, id: &V) -> R<&'a mut V> {
    list.as_array_mut().and_then(|a| a.iter_mut().find(|v| v[key] == *id)).ok_or_else(|| "Missing target".into())
}

impl Session {
    /// The focused track's devices, or the focused device alone. Fails when it is no longer the
    /// one the user picked.
    pub(super) fn focus_devices(&mut self) -> R<V> {
        let focus = self.scope["focus"].clone();
        if focus["track"].is_null() || focus["kind"] == "lane" && focus["device"].is_null() {
            return Ok(json!([]));
        }
        let all = self.devices(&focus["track"])?;
        if focus["device"].is_null() {
            return Ok(all);
        }
        let device = rows(&all)?.iter().find(|d| d["index"] == focus["device"]);
        match device.filter(|d| d["device_id"] == focus["device_id"]) {
            Some(d) => Ok(json!([d])),
            None => Err("Focus changed".into()),
        }
    }
    fn devices(&mut self, track: &V) -> R<V> {
        let focus = &self.scope["focus"];
        let focused = (focus["kind"] == "device" && focus["track"] == *track).then(|| focus["device_id"].clone());
        let raw = self.execute("track.devices", &json!({"track":track}))?;
        let mut devices = Vec::new();
        for d in rows(&raw)? {
            let mut params = Vec::new();
            if builtin(d) || d["kind"] == "builtin" && focused.as_ref() == Some(&d["device_id"]) {
                for p in rows(&d["params"])? {
                    params.push(json!({"id":p["id"],"name":p["name"],"value":p["value"],"unit":p["unit"],"min":p["min"],"max":p["max"]}));
                }
            }
            devices.push(json!({"device_id":d["device_id"],"kind":d["kind"],"id":d["id"],"index":d["index"],"name":d["name"],"enabled":d["enabled"],"params":params}));
        }
        Ok(V::Array(devices))
    }
    pub(super) fn snapshot(&mut self) -> R<V> {
        let tracks = self.execute("project.tracks", &json!({}))?;
        let clips = self.execute("project.clips", &json!({}))?;
        let tracks:Vec<_>=rows(&tracks)?.iter().map(|t|json!({"id":t["id"],"name":t["name"],"plays":t["plays"],"role":t["role"],"color":t["color"],"mute":t["mute"],"solo":t["solo"],"volume_db":t["volume_db"],"pan":t["pan"],"devices":t["devices"]})).collect();
        let clips:Vec<_>=rows(&clips)?.iter().map(|c|json!({"id":c["id"],"track":c["track"],"start":c["start"],"length":c["length"],"enabled":c["enabled"]})).collect();
        let main = self.devices(&json!("main"))?;
        let mut state = json!({"tracks":tracks,"clips":clips,"main":main});
        let focus = self.scope["focus"].clone();
        if focus["kind"] == "lane" {
            // Before every point edit, not only at the start: an index can come to name another device.
            self.focus_devices()?;
            let list = self.execute("automation.list", &json!({"track":focus["track"]}))?;
            state["lane"] = focus::lane(&focus, &list);
        }
        Ok(state)
    }
    pub(super) fn guard(&self, state: &V) -> R<()> {
        if self.previous.as_ref().is_some_and(|previous| previous != state) {
            fs::write(self.base.join("concurrent"), "1")?;
            return self.stop("changed", "", "Concurrent edit".into());
        }
        Ok(())
    }
    fn observe(&mut self, id: &str, p: &V, after: bool) -> R<(V, V, Vec<V>)> {
        let state = self.snapshot()?;
        if !after {
            self.guard(&state)?;
        }
        let mut masked = state.clone();
        if bridge::native_edit(id) {
            // Broad edits can change the whole arrangement. The editor attests the history
            // transition atomically and the fresh snapshot becomes the next concurrency guard.
            return Ok((state, V::Null, vec![]));
        }
        if id.starts_with("device.") && p["track"] != "main" {
            masked["chain"] = self.devices(&p["track"])?;
        }
        if id.starts_with("transport.") {
            let expected = id == "transport.play";
            for attempt in 0..6 {
                let running = self.execute("launcher.state", &json!({}))?["running"].as_bool().ok_or("No transport")?;
                masked["running"] = json!(running);
                if !after || running == expected || attempt == 5 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(35));
            }
        }
        let values = extract(&mut masked, id, p, after)?;
        Ok((state, masked, values))
    }
    pub(super) fn edit(&mut self, id: &str, p: &V) -> R<V> {
        let log = self.base.join("actions");
        let pending = self.base.join("pending");
        let mut audit = fs::OpenOptions::new().append(true).create(true).open(&log)?;
        let count = fs::read_to_string(&log)?.lines().count();
        if count >= 12 {
            return self.stop("limit", id, "Limit reached".into());
        }
        let mut item = json!({"provider":self.scope["provider"],"project":self.scope["project"],"request_id":self.scope["request_id"],"id":id,"outcome":"unreadable"});
        let Ok((state, masked, before)) = self.observe(id, p, false) else {
            if self.base.join("concurrent").exists() {
                item["outcome"] = json!("concurrent");
            }
            writeln!(audit, "{item}")?;
            return self.stop("target", id, "Cannot verify target".into());
        };
        let focus = &self.scope["focus"];
        if !focus::permits(focus, &state, id, p)
            || focus["kind"] == "device"
                && !id.starts_with("transport.")
                && before.iter().any(|row| row["device_id"] != focus["device_id"])
        {
            return self.stop("blocked", id, "Outside the focus".into());
        }
        item["before"] = V::Array(before);
        if matches!(id, "clip.trimMany" | "clip.moveMany") {
            item["timing"] = p.clone();
        }
        let mut marker = fs::OpenOptions::new().write(true).create_new(true).open(&pending)?;
        write!(marker, "{item}")?;
        marker.flush()?;
        drop(marker);
        self.progress("Editing");
        if self.job.as_ref().is_none_or(Job::cancelled) || !self.base.join("scope.json").is_file() {
            fs::remove_file(pending)?;
            return Err("Cancelled".into());
        }
        let native = bridge::native_edit(id);
        let result = if native {
            let mut target = self.target();
            target["studio_receipt"] = json!(true);
            self.peer.as_mut().ok_or("Missing peer")?.call(
                "command_run",
                json!({"expected_target":target,"project":self.scope["project"],"id":id,"params":p}),
            )
        } else {
            self.execute(id, p)
        };
        let mut response = V::Null;
        self.progress("Verifying");
        let mut outcome = "uncertain";
        if let Ok((state, other, after)) = self.observe(id, p, true) {
            item["after"] = V::Array(after);
            if masked != other {
                outcome = "concurrent";
            } else if let Ok(reply) = result {
                if native {
                    for (key, field) in [("before", "undo_before"), ("after", "undo_after")] {
                        item[key] = json!([{"name":"Project","parameter":"undo step","value":reply[field]}]);
                    }
                    response = reply["result"].clone();
                    bridge::clean(&mut response);
                }
                if verify(id, p, &item, &reply) {
                    outcome = "verified";
                    self.previous = Some(state);
                } else {
                    outcome = "mismatch";
                }
            }
        }
        item["outcome"] = json!(outcome);
        writeln!(audit, "{item}")?;
        audit.flush()?;
        fs::remove_file(pending)?;
        if outcome != "verified" {
            let cause = if outcome == "concurrent" { "changed" } else { "mismatch" };
            return self.stop(cause, id, "Edit not verified".into());
        }
        let mut answer =
            json!({"applied":true,"calls":count + 1,"id":id,"before":item["before"],"after":item["after"]});
        if native {
            answer["result"] = response;
        }
        Ok(answer)
    }
}

fn track_name(state: &mut V, track: &V) -> R<String> {
    if track == "main" {
        return Ok("Main".into());
    }
    Ok(find(&mut state["tracks"], "id", track)?["name"].as_str().ok_or("Missing name")?.to_owned())
}

// Remove exactly the fields the command may change. Everything left must still match.
fn extract(state: &mut V, id: &str, p: &V, after: bool) -> R<Vec<V>> {
    let mut out = vec![];
    if id.starts_with("transport.") {
        out.push(json!({"name":"Transport","parameter":"running","unit":"","value":state["running"].take()}));
    } else if id.starts_with("automation.") {
        let name = track_name(state, &p["track"])?;
        let mut row = focus::extract(state, id, p, after)?;
        row["name"] = json!(name);
        row["track"] = p["track"].clone();
        out.push(row);
    } else if matches!(id, "clip.trimMany" | "clip.moveMany") {
        for target in rows(&p["clips"])? {
            let c = find(&mut state["clips"], "id", &target["clip"])?;
            let track = c["track"].clone();
            let start = c["start"].take().as_f64().ok_or("Missing start")?;
            let length = c["length"].as_f64().ok_or("Missing length")?;
            if id == "clip.trimMany" {
                c["length"].take();
            }
            let name = track_name(state, &track)?;
            out.push(json!({"name":name,"track":track,"clip":target["clip"],"parameter":"start, length","unit":"beats","value":[start,length]}));
        }
    } else if id == "clip.setEnabled" {
        for target in rows(&p["clips"])? {
            let c = find(&mut state["clips"], "id", &target["clip"])?;
            let track = c["track"].clone();
            let value = c["enabled"].take().as_bool().ok_or("Missing clip state")?;
            let name = track_name(state, &track)?;
            out.push(
                json!({"name":name,"track":track,"clip":target["clip"],"parameter":"enabled","unit":"","value":value}),
            );
        }
    } else if id == "track.setColor" {
        for track in rows(&p["tracks"])? {
            let name = track_name(state, track)?;
            let value = match find(&mut state["tracks"], "id", track)?["color"].take() {
                V::Null => json!("default"),
                V::String(hex) => json!(hex.to_ascii_lowercase()),
                _ => return Err("Missing color".into()),
            };
            out.push(json!({"name":name,"track":track,"parameter":"color","unit":"","value":value}));
        }
    } else if id.starts_with("track.") {
        let track = if id == "track.rename" { &p["track"] } else { &p["tracks"][0] };
        let name = track_name(state, track)?;
        let (field, unit) = match id {
            "track.adjustVolume" => ("volume_db", "dB"),
            "track.setPan" => ("pan", "normalized"),
            "track.setSolo" => ("solo", ""),
            "track.setMute" => ("mute", ""),
            "track.rename" => ("name", ""),
            _ => return Err("Missing field".into()),
        };
        let value = find(&mut state["tracks"], "id", track)?[field].take();
        if !match field {
            "volume_db" | "pan" => value.is_number(),
            "name" => value.is_string(),
            _ => value.is_boolean(),
        } {
            return Err("Missing value".into());
        }
        out.push(json!({"name":name,"track":track,"parameter":field,"unit":unit,"value":value}));
    } else {
        let track = &p["track"];
        let name = track_name(state, track)?;
        let key = if track == "main" { "main" } else { "chain" };
        if id == "device.add" {
            let chain = state[key].as_array_mut().ok_or("Missing chain")?;
            let names: Vec<_> = chain.iter().map(|d| d["name"].clone()).collect();
            let added = if after { chain.pop().ok_or("No addition")? } else { V::Null };
            if after && track != "main" {
                let t = find(&mut state["tracks"], "id", track)?;
                if t["devices"].as_array_mut().and_then(Vec::pop).as_ref() != Some(&added["name"]) {
                    return Err("Unexpected chain".into());
                }
            }
            out.push(json!({"name":name,"track":track,"parameter":"chain","unit":"","value":names,"device_id":added["device_id"],"id":added["id"]}));
        } else {
            let device = find(&mut state[key], "index", &p["device"])?;
            if !device["device_id"].is_u64() {
                return Err("Missing device identity".into());
            }
            let (parameter, unit, value) = if id == "device.setParam" {
                if !after && !parameter(device, p) {
                    return Err("Invalid parameter".into());
                }
                let param = find(&mut device["params"], "id", &p["param"])?;
                (
                    p["param"].clone(),
                    param["unit"].clone(),
                    json!(param["value"].take().as_f64().ok_or("No parameter value")?),
                )
            } else {
                (json!("enabled"), json!(""), json!(device["enabled"].take().as_bool().ok_or("Missing device state")?))
            };
            out.push(json!({"name":name,"track":track,"device":device["name"],"device_id":device["device_id"],"parameter":parameter,"unit":unit,"value":value}));
        }
    }
    Ok(out)
}

fn verify(id: &str, p: &V, item: &V, reply: &V) -> bool {
    let after = &item["after"][0];
    let val = &after["value"];
    let near = |expected: f64, tol: f64| val.as_f64().is_some_and(|n| (n - expected).abs() <= tol);
    match id {
        "clip.trimMany" | "clip.moveMany" => verify_timing(id, p, item, reply),
        _ if bridge::native_edit(id) => {
            reply["undo_before"].as_u64().and_then(|n| n.checked_add(1)).is_some_and(|n| reply["undo_after"] == n)
        }
        "track.adjustVolume" => {
            item["before"][0]["value"].as_f64().zip(p["db"].as_f64()).is_some_and(|(start, delta)| {
                near((start + delta).clamp(-150., 6.), 0.0051) && *val == reply["volume_db"][0]
            })
        }
        "track.setPan" => p["pan"].as_f64().is_some_and(|expected| near(expected, 1e-6)),
        "track.setMute" => *val == p["mute"],
        "track.setSolo" => *val == p["solo"],
        "track.rename" => *val == p["name"],
        "track.setColor" => {
            let want = p["color"].as_str().map(|c| if c == "none" { "default".into() } else { c.to_ascii_lowercase() });
            want.is_some()
                && item["after"].as_array().is_some_and(|a| {
                    Some(a.len()) == p["tracks"].as_array().map(Vec::len)
                        && a.iter().all(|row| row["value"].as_str() == want.as_deref())
                })
        }
        "device.add" => {
            after["id"] == p["id"] && after["device_id"].is_u64() && after["device_id"] == reply["device_id"]
        }
        "device.setParam" => p["value"].as_f64().is_some_and(|v| near(v, 1e-6 * v.abs().max(1.))),
        "clip.setEnabled" | "device.setEnabled" => {
            item["after"].as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|v| v["value"] == p["enabled"]))
        }
        "transport.play" | "transport.stop" => *val == (id == "transport.play"),
        _ if id.starts_with("automation.") => focus::verify(id, p, &item["before"][0], after),
        _ => false,
    }
}

fn verify_timing(id: &str, p: &V, item: &V, reply: &V) -> bool {
    let (Some(before), Some(after)) = (item["before"].as_array(), item["after"].as_array()) else { return false };
    let trim = id == "clip.trimMany";
    if before.is_empty()
        || before.len() != after.len()
        || Some(before.len()) != p["clips"].as_array().map(Vec::len)
        || (if trim {
            reply["clips"] != before.len()
        } else {
            reply["clips"].as_array().map(Vec::len) != Some(before.len())
        })
    {
        return false;
    }
    let Some(delta) = p[if trim { "by" } else { "beats" }].as_f64() else { return false };
    let front = p["edge"] == "start";
    before.iter().zip(after).all(|(a, b)| {
        let (Some(start), Some(length)) = (a["value"][0].as_f64(), a["value"][1].as_f64()) else { return false };
        let expected = start + if trim && !front { 0. } else { delta };
        let duration = length
            + if !trim {
                0.
            } else if front {
                -delta
            } else {
                delta
            };
        a["clip"] == b["clip"]
            && a["track"] == b["track"]
            && duration > 0.
            && b["value"][0].as_f64().is_some_and(|x| (x - expected).abs() < 1e-7)
            && b["value"][1].as_f64().is_some_and(|x| (x - duration).abs() < 1e-7)
            && (trim
                || reply["clips"].as_array().is_some_and(|rows| {
                    rows.iter()
                        .any(|r| r["clip"] == a["clip"] && r["track"] == a["track"] && r["start"] == b["value"][0])
                }))
    })
}

pub(super) fn line(item: &V) -> String {
    let outcome = item["outcome"].as_str().unwrap_or("uncertain");
    let id = item["id"].as_str().unwrap_or("Command");
    let mut text = format!("{outcome} · {id}");
    for (i, row) in item["before"].as_array().into_iter().flatten().enumerate() {
        let device = row["device"].as_str().map(|d| format!(" {d:?}")).unwrap_or_default();
        let clip = row["clip"].as_u64().map(|c| format!(" clip {c}")).unwrap_or_default();
        let unit = row["unit"].as_str().unwrap_or("");
        let field = row["parameter"].as_str().unwrap_or("");
        let value = |v: &V| if v.is_null() { "unknown".into() } else { format!("{v} {unit}").trim().to_string() };
        text.push_str(&format!(
            "\n{}{}{} · {}  {} → {}",
            row["name"],
            device,
            clip,
            field,
            value(&row["value"]),
            value(&item["after"][i]["value"])
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_timing_checks_each_target_and_unchanged_neighbors() -> R<()> {
        let mut state = json!({"tracks":[{"id":1,"name":"Kit"}],"clips":[{"id":2,"track":1,"start":0.0,"length":8.0},{"id":3,"track":1,"start":10.0,"length":8.0}]});
        let mut after = state.clone();
        let p = json!({"clips":[{"clip":2}],"edge":"start","by":0.25});
        after["clips"][0]["start"] = json!(0.25);
        after["clips"][0]["length"] = json!(7.75);
        let mut r = json!({"before":extract(&mut state,"clip.trimMany",&p,false)?,"after":extract(&mut after,"clip.trimMany",&p,true)?});
        assert_eq!(state, after);
        assert!(verify("clip.trimMany", &p, &r, &json!({"clips":1})));
        r["after"][0]["value"][1] = json!(8.0);
        assert!(!verify("clip.trimMany", &p, &r, &json!({"clips":1})));
        assert!(!verify("marker.add", &json!({}), &V::Null, &json!({"undo_before":5,"undo_after":5})));
        assert!(verify("marker.add", &json!({}), &V::Null, &json!({"undo_before":5,"undo_after":6})));
        Ok(())
    }

    #[test]
    fn fader_readback_verifies_result_and_preserves_other_edits() -> R<()> {
        let p = json!({"tracks":[3],"db":-1});
        let mut before = json!({"tracks":[{"id":3,"name":"Bass","volume_db":-6.0},{"id":4,"mute":false}]});
        let mut after = before.clone();
        after["tracks"][0]["volume_db"] = json!(-7.0);
        let id = "track.adjustVolume";
        let old = extract(&mut before, id, &p, false)?;
        let new = extract(&mut after, id, &p, true)?;
        let item = json!({"id":id,"before":old,"after":new,"outcome":"verified"});
        assert_eq!(before, after);
        assert!(verify(id, &p, &item, &json!({"volume_db":[-7.0]})));
        assert!(!verify(id, &p, &item, &json!({"volume_db":[-6.0]})));
        let summary = line(&item);
        assert!(summary.contains("Bass") && summary.contains("-6.0 dB → -7.0 dB"));
        after["tracks"][1]["mute"] = json!(true);
        assert_ne!(before, after);
        assert!(extract(&mut after, id, &p, true).is_err());
        Ok(())
    }

    #[test]
    fn colors_verify_on_every_track_and_leave_the_rest_alone() -> R<()> {
        let id = "track.setColor";
        let p = json!({"tracks":[1,2],"color":"#AA3300"});
        let mut before = json!({"tracks":[{"id":1,"name":"Kick","color":null},{"id":2,"name":"Snare","color":"#112233"},
            {"id":3,"name":"Bass","color":"#445566"}]});
        let mut after = before.clone();
        after["tracks"][0]["color"] = json!("#AA3300");
        let old = extract(&mut before.clone(), id, &p, false)?;
        let half = extract(&mut after.clone(), id, &p, true)?;
        assert!(!verify(id, &p, &json!({"after":half}), &V::Null), "one track kept its color");
        after["tracks"][1]["color"] = json!("#aa3300");
        let mut other = after.clone();
        other["tracks"][2]["color"] = json!("#000000");
        let new = extract(&mut after, id, &p, true)?;
        extract(&mut before, id, &p, false)?;
        extract(&mut other, id, &p, true)?;
        assert_eq!(before, after);
        assert_ne!(before, other, "a third track changed");
        let item = json!({"id":id,"before":old,"after":new,"outcome":"verified"});
        assert!(verify(id, &p, &item, &V::Null));
        let text = line(&item);
        assert!(text.contains(r##""Kick" · color  "default" → "#aa3300""##), "{text}");
        let reset = json!({"tracks":[3],"color":"none"});
        let mut plain = json!({"tracks":[{"id":3,"name":"Bass","color":null}]});
        let rows = extract(&mut plain, id, &reset, true)?;
        assert!(verify(id, &reset, &json!({"after":rows}), &V::Null));
        assert!(extract(&mut plain, id, &json!({"tracks":[9],"color":"none"}), false).is_err());
        Ok(())
    }

    #[test]
    fn device_identity_survives_masking_and_every_clip_is_checked() -> R<()> {
        let mut state = json!({"main":[{"device_id":78,"index":0,"kind":"builtin","id":"utility","name":"Utility",
            "params":[{"id":"width","value":1.0,"min":0,"max":2,"unit":"ratio"}]}]});
        let p = json!({"track":"main","device":0,"param":"width","value":1.1});
        let rows = extract(&mut state, "device.setParam", &p, false)?;
        assert_eq!(rows.first().map(|r| r["unit"].as_str()), Some(Some("ratio")));
        assert_eq!(state["main"][0]["device_id"], 78);
        let mut clips = json!({"tracks":[{"id":1,"name":"Bass"}],"clips":[{"id":2,"track":1,"enabled":false},{"id":3,"track":1,"enabled":true}]});
        let p = json!({"clips":[{"clip":2},{"clip":3}],"enabled":false});
        let after = extract(&mut clips, "clip.setEnabled", &p, true)?;
        assert!(!verify("clip.setEnabled", &p, &json!({"after":after}), &V::Null));
        Ok(())
    }
}
