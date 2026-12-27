// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `marker.*` commands, and what runs them here.

use super::*;
use crate::named::find_one;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "marker.add",
        label: "Add a named marker on the arrangement's timeline",
        params: &[
            param("beat", ParamType::Number, "where, in beats from the beginning, 0 … 120000"),
            optional("name", ParamType::Text, "the marker's name (default \"Marker n\")"),
            optional(
                "length",
                ParamType::Number,
                "how many beats its region reaches from there (default 0: a position)",
            ),
            optional(
                "color",
                ParamType::Integer,
                "its color, from 0 to 35 in the color palette (default: the theme's)",
            ),
        ],
        kind: CommandKind::EDIT,
        run: add_marker,
        policy: Policy::UNHEARD,
    },
    CommandSpec {
        id: "marker.move",
        label: "Move a marker to another beat; markers stay in beat order, so its index can change",
        params: &[MARKER, param("beat", ParamType::Number, "the new beat, 0 … 120000")],
        kind: CommandKind::EDIT,
        run: move_marker,
        policy: Policy::UNHEARD,
    },
    CommandSpec {
        id: "marker.rename",
        label: "Rename a marker",
        params: &[MARKER, param("name", ParamType::Text, "the new name, not empty")],
        kind: CommandKind::EDIT,
        run: rename_marker,
        policy: Policy::UNHEARD,
    },
    CommandSpec {
        id: "marker.setColor",
        label: "Color a marker from the palette, or give it back the theme's marker color",
        params: &[
            MARKER,
            optional("color", ParamType::Integer, "from 0 to 35 in the color palette; left out or null: the theme's"),
        ],
        kind: CommandKind::EDIT,
        run: set_marker_color,
        policy: Policy::UNHEARD,
    },
    CommandSpec {
        id: "marker.setLength",
        label: "Set how far a marker's region reaches from its beat (a song section), or make it a position again",
        params: &[MARKER, param("length", ParamType::Number, "in beats; 0 makes it a position")],
        kind: CommandKind::EDIT,
        run: set_marker_length,
        policy: Policy::UNHEARD,
    },
    CommandSpec {
        id: "marker.delete",
        label: "Delete a marker",
        params: &[MARKER],
        kind: CommandKind::EDIT,
        run: delete_marker,
        policy: Policy::UNHEARD,
    },
    CommandSpec {
        id: "marker.jump",
        label: "Move the play start marker to a marker; while playing, playback jumps there at once",
        params: &[MARKER],
        kind: CommandKind::TRANSPORT,
        run: jump_to_marker,
        policy: Policy::DEFAULT,
    },
];

/// `beat`, checked to be a place in the arrangement.
fn marker_beat(args: Args) -> Result<f64, CommandError> {
    let beat = args.f64("beat")?;
    if !(0.0..=MAX_START_BEAT).contains(&beat) {
        return Err(format!("beat must be between 0 and {MAX_START_BEAT}, got {beat}").into());
    }
    Ok(beat)
}

/// `length`, checked to end inside the arrangement when it starts at `beat`; `None` when left out.
fn marker_length(args: Args, beat: f64) -> Result<Option<f64>, CommandError> {
    let Some(length) = args.opt_f64("length")? else { return Ok(None) };
    if length < 0.0 || beat + length > MAX_START_BEAT {
        return Err(format!("length must be at least 0 and end by beat {MAX_START_BEAT}, got {length}").into());
    }
    Ok(Some(length))
}

/// `color`, checked to be in the palette; `None` when left out.
fn marker_color(args: Args) -> Result<Option<u8>, CommandError> {
    let count = crate::colors::PALETTE.len();
    let Some(index) = args.opt_index("color", "in the color palette")? else { return Ok(None) };
    u8::try_from(index)
        .ok()
        .filter(|_| index < count)
        .map(Some)
        .ok_or_else(|| format!("color must be from 0 to {}, got {index}", count - 1).into())
}

/// `index`, checked to name a marker: its index, or `{"id": n}` with its id (#763 › 1).
fn marker_index(p: &Project, args: Args) -> Result<usize, CommandError> {
    if let Some(item) = args.value("index").filter(|v| v.get("id").is_some()) {
        return find_one(&p.arrangement.markers, suhina_model::MarkerId, item)
            .map_err(|_| format!("no marker has id {}", item["id"]).into());
    }
    let index = args.index("index", "from project.markers")?;
    let count = p.arrangement.markers.len();
    (index < count)
        .then_some(index)
        .ok_or_else(|| format!("marker {index} does not exist; the arrangement has {count} markers").into())
}

fn add_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let beat = marker_beat(args)?;
    let length = marker_length(args, beat)?.unwrap_or(0.0);
    let color = marker_color(args)?;
    let markers = &mut session.project.arrangement;
    let name = match args.opt_name("name")? {
        Some(name) => name,
        None => {
            // The first "Marker n" not in use, counting from how many there are.
            let mut n = markers.markers.len() + 1;
            while markers.markers.iter().any(|m| m.name == format!("Marker {n}")) {
                n += 1;
            }
            format!("Marker {n}")
        }
    };
    let index = markers.insert_marker(Marker { beat, length, name: name.clone(), color });
    // The new marker's id, for the commands that name it next.
    let id = session.project.arrangement.markers.id(index).map(|m| m.0);
    Ok(json!({ "index": index, "id": id, "beat": beat, "length": length, "name": name, "color": color }))
}

fn move_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let index = marker_index(&session.project, args)?;
    let beat = marker_beat(args)?;
    let arrangement = &mut session.project.arrangement;
    let length = arrangement.markers[index].length;
    if beat + length > MAX_START_BEAT {
        return Err(format!("the marker's region is {length} beats long and must end by beat {MAX_START_BEAT}").into());
    }
    // Taken out and put back with its id: a moved marker stays the same marker.
    let mut marker = arrangement.markers.take(index);
    marker.value.beat = beat;
    let (name, id) = (marker.value.name.clone(), marker.id().0);
    let index = arrangement.put_marker(marker);
    Ok(json!({ "index": index, "id": id, "beat": beat, "name": name }))
}

fn rename_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let name = args.name("name")?;
    let index = marker_index(&session.project, args)?;
    session.project.arrangement.markers[index].name.clone_from(&name);
    Ok(json!({ "index": index, "name": name }))
}

fn set_marker_color(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let color = marker_color(args)?;
    let index = marker_index(&session.project, args)?;
    session.project.arrangement.markers[index].color = color;
    Ok(json!({ "index": index, "color": color }))
}

fn set_marker_length(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let index = marker_index(&session.project, args)?;
    let marker = &mut session.project.arrangement.markers[index];
    let length = marker_length(args, marker.beat)?.ok_or("length must be a number")?;
    marker.length = length;
    Ok(json!({ "index": index, "beat": marker.beat, "length": length }))
}

fn delete_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let index = marker_index(&session.project, Args::new(params))?;
    let marker = session.project.arrangement.markers.remove(index);
    Ok(json!({ "deleted": index, "name": marker.name }))
}

fn jump_to_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    // Without an engine there is nothing to jump; say so before looking at the marker.
    session.player_mut()?;
    let index = marker_index(session.project(), Args::new(params))?;
    let beat = session.project().arrangement.markers[index].beat.clamp(0.0, MAX_START_BEAT);
    send(session, LaunchCommand::SetPosition { beat })?;
    Ok(json!({ "index": index, "start_beat": beat }))
}
