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

fn jump_to_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    // Without an engine there is nothing to jump; say so before looking at the marker.
    session.player_mut()?;
    let index = marker_index(session.project(), Args::new(params))?;
    let beat = session.project().arrangement.markers[index].beat.clamp(0.0, MAX_START_BEAT);
    send(session, LaunchCommand::SetPosition { beat })?;
    Ok(json!({ "index": index, "start_beat": beat }))
}

include!("shared_marker.rs");
