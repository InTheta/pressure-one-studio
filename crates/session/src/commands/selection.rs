// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The selection's commands (`docs/spec/selection.md`, #1679): what the window, controllers,
//! mappings and agents point at — the selected track and the selected device of its chain.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "track.select",
        label: "Select a track — what controllers, mappings and agents point at — and its first device; the already-selected track changes nothing; or clear the selection with off",
        params: &[
            optional(
                "track",
                ParamType::Track,
                "track id or name, from project.tracks, or \"main\" for the main channel; not needed with off",
            ),
            optional("off", ParamType::Bool, "true selects nothing: no track, slot, clip or device; not with track"),
        ],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: select_track,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "track.selectNext",
        label: "Select the next track in the project's order; at the end nothing happens, and with nothing selected the first track is selected",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: select_next,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "track.selectPrevious",
        label: "Select the previous track in the project's order; at the beginning nothing happens, and with nothing selected the last track is selected",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: select_previous,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "device.select",
        label: "Select a device of the selected track's chain, or of the named track (selecting it too), and answer with it and its parameters",
        params: &[
            DEVICE,
            optional("track", ParamType::Track, "the track to select it on (id or name), when not the selected track"),
        ],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: select_device,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "device.selectNext",
        label: "Select the next device of the branch the selected device sits in; nothing at its end, nothing with no device selected",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: select_device_next,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "device.selectPrevious",
        label: "Select the previous device of the branch the selected device sits in; nothing at its beginning, nothing with no device selected",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: select_device_previous,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "clip.select",
        label: "Select a clip — what the piano roll and a surface's sequencer edit — selecting its track too, or clear the clip selection with off",
        params: &[
            CLIP_TRACK,
            CLIP,
            CLIP_INDEX,
            CLIP_SCENE,
            optional("off", ParamType::Bool, "true clears the clip selection; not with clip, index or scene"),
        ],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: select_clip,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "slot.select",
        label: "Select a clip slot in the Launcher, empty or filled (a filled slot selects its clip too), or clear the slot selection with off",
        params: &[
            optional("track", ParamType::Track, "the slot's track, id or name; not needed with off"),
            optional(
                "scene",
                ParamType::Item,
                "the slot's scene: its number from 0, or {\"id\": n}; not needed with off",
            ),
            optional("off", ParamType::Bool, "true clears the slot selection; not with track or scene"),
        ],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: select_slot,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "project.selection",
        label: "Read the selection: the selected track, the selected clip and the selected device, its parameters with name, range and unit — what a controller's rings draw",
        params: &[],
        kind: CommandKind::READ,
        run: selection,
        policy: Policy::DEFAULT,
    },
];

fn select_track(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    if args.flag("off")? {
        if args.has("track") {
            return Err("give off or track, not both".into());
        }
        session.selection.clear();
        return Ok(selected_json(session));
    }
    let track = track_or_main_id(&session.project, params)?;
    session.selection.prune(&session.project);
    session.selection.select_track(&session.project, track);
    Ok(selected_json(session))
}

fn select_next(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    session.selection.prune(&session.project);
    session.selection.step_track(&session.project, true);
    Ok(selected_json(session))
}

fn select_previous(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    session.selection.prune(&session.project);
    session.selection.step_track(&session.project, false);
    Ok(selected_json(session))
}

fn select_device(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = if Args::new(params).value("track").is_some() {
        track_or_main_id(&session.project, params)?
    } else {
        session.selection.track().ok_or("no track is selected; track.select, or name the track")?
    };
    let channel = session.project.channel_of_track(track).ok_or("the track has no mixer channel")?;
    let path = crate::device_groups::device_path(&channel.devices, params, "device")?;
    let device = suhina_model::device_at(&channel.devices, &path).ok_or("the device is missing")?;
    if !device.id.is_some() {
        return Err("the device has no id yet; a project gives its devices ids when it opens".into());
    }
    let id = device.id;
    session.selection.select_device(track, id);
    Ok(selected_json(session))
}

fn select_device_next(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    session.selection.prune(&session.project);
    session.selection.step_device(&session.project, true);
    Ok(selected_json(session))
}

fn select_device_previous(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    session.selection.prune(&session.project);
    session.selection.step_device(&session.project, false);
    Ok(selected_json(session))
}

fn select_slot(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    session.selection.prune(&session.project);
    if args.flag("off")? {
        for key in ["track", "scene"] {
            if args.has(key) {
                return Err(format!("give off or {key}, not both").into());
            }
        }
        session.selection.clear_slot();
        return Ok(selected_json(session));
    }
    let track = track_id(&session.project, params)?;
    let scene = opt_scene_at(&session.project, params, "scene")?.ok_or("scene is required")?;
    if !session.selection.select_slot(&session.project, track, scene) {
        return Err(format!("track {} has no slot {scene}", track.0).into());
    }
    Ok(selected_json(session))
}

fn selection(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    session.selection.prune(&session.project);
    Ok(selected_json(session))
}

include!("shared_selection.rs");
