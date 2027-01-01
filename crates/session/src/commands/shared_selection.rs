// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

/// The selection as the commands answer it: nothing selected is null fields, and the device is
/// its `track.devices` entry — parameters with `name`, `min`, `max` and `unit` included, so a
/// knob can scale onto the unit and a ring draw the position. A running plug-in's entry is its
/// generated panel's parameter list, in the panel's order, so a controller's knobs turn the
/// sliders the window shows (#1679).
fn selected_json(session: &mut Session) -> Value {
    let mut value = json!({
        "track": Value::Null,
        "track_name": Value::Null,
        "main": false,
        "clip": selected_clip_json(session),
        "slot": selected_slot_json(session),
        "device": Value::Null,
    });
    let Some(track) = session.selection.track() else { return value };
    value["track"] = json!(track.0);
    value["main"] = json!(track == suhina_model::TrackId::MAIN);
    let name = session
        .project
        .track(track)
        .map(|_| session.project.shown_track_name(track))
        .unwrap_or_else(|| "Main".to_string());
    value["track_name"] = json!(name);
    let Some(path) = session.selection.device_path(&session.project) else { return value };
    // Its panel follows the parameters it lists; a selection read keeps that list fresh, as the
    // detail area does, so a controller maps the sliders the window shows.
    if let Some(entry) = crate::devices::device_entry(session, track, &path) {
        value["device"] = entry;
    }
    value
}

/// The selected clip as a surface's sequencer needs it: its id, name, kind, length and colour,
/// and where it sits in the Launcher or the Arrangement.
fn selected_clip_json(session: &Session) -> Value {
    let Some((track, id)) = session.selection.clip(&session.project) else { return Value::Null };
    let p = &session.project;
    let Some(clip) = p.clip(id) else { return Value::Null };
    let content = p.content(clip.content);
    let kind = content.map_or("none", |content| {
        if content.lanes.iter().any(|lane| matches!(lane.data, suhina_model::LaneData::Notes(_))) {
            "notes"
        } else if content.lanes.iter().any(|lane| matches!(lane.data, suhina_model::LaneData::Audio(_))) {
            "audio"
        } else {
            "none"
        }
    });
    let color = clip.color.or_else(|| p.track(track).and_then(|track| track.color));
    let (scene, index) = match p.clip_place(id) {
        Some(suhina_model::ClipPlace::Slot { slot, .. }) => (json!(slot), Value::Null),
        Some(suhina_model::ClipPlace::Lane { index, .. }) => (Value::Null, json!(index)),
        None => (Value::Null, Value::Null),
    };
    json!({
        "id": id.0,
        "track": track.0,
        "name": content.map(|content| content.name.as_str()),
        "kind": kind,
        "length": clip.length,
        "color": color.map(|color| format!("#{:02x}{:02x}{:02x}", color.0, color.1, color.2)),
        "scene": scene,
        "index": index,
    })
}

/// The selected Launcher slot, empty or filled, with the clip it holds when it has one.
fn selected_slot_json(session: &Session) -> Value {
    let Some((track, scene, clip)) = session.selection.slot(&session.project) else { return Value::Null };
    json!({ "track": track.0, "scene": scene, "clip": clip.map(|clip| clip.0) })
}

fn select_clip(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    session.selection.prune(&session.project);
    if args.flag("off")? {
        for key in ["clip", "track", "index", "scene"] {
            if args.has(key) {
                return Err(format!("give off or {key}, not both").into());
            }
        }
        session.selection.clear_clip();
        return Ok(selected_json(session));
    }
    let id = if let Some(named) = named_clip(&session.project, params)? {
        named.id
    } else {
        let (at, _, _) = crate::notes::locate(&session.project, params)?;
        crate::notes::clip_at(&session.project, at).map(|clip| clip.id).ok_or("the clip is missing")?
    };
    if !session.selection.select_clip(&session.project, id) {
        return Err(format!("clip {id} does not exist").into());
    }
    Ok(selected_json(session))
}
