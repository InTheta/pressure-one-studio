// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The command registry. Each command is a [`CommandSpec`] in the module of its namespace
//! (`commands/clip.rs` holds `clip.*`), next to the functions that run it; a new namespace's
//! module is added to [`NAMESPACES`]. Tests are in `crates/session/tests/`.

use serde_json::{Value, json};
use suhina_engine::{ColumnStatus, LaunchCommand, MAX_START_BEAT, Quantization, Queued};
use suhina_model::{
    ArrangementLane, Channel, ChannelId, ChannelRole, Clip, ClipContent, ClipId, ClipPlace, FadeCurve, FadeShape,
    LaneData, LoopRange, MAX_GROUP_DEPTH, Marker, MidiPort, Project, Scene, SceneId, Slot, TimeSignature, Track,
    TrackId,
};

use crate::{
    CommandError, Session, device_groups, devices, editing, files, follow, launch, meters, note_expression, note_tools,
    notes,
};

mod args;
mod automation;
mod branch;
mod clip;
mod device;
mod effect_returns;
mod history;
mod instrument;
mod instrument_profile;
mod launcher;
mod lfo;
mod macros;
mod mapping;
mod marker;
mod mixer;
mod note;
mod pad;
mod preview;
mod project;
mod range;
mod registry;
mod returns;
mod sample_replace;
mod scene;
mod selection;
mod separation;
mod slot_block;
mod surface;
pub(crate) mod take;
mod tempo;
mod time_signature;
mod track;
mod view;
pub(crate) use track::parse_input_channels;
mod transport;

pub(crate) use args::Args;

/// What a command runs on (#764 › 12): one project's session, or something of Suhina's that
/// every open project shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// One open project: its session, its undo history, its player.
    Project,
    /// The open projects, like tabs: opening, switching, closing. Runs on [`crate::Projects`].
    Projects,
    /// The plug-ins installed and where scans look (ADR 0006). Runs on [`crate::Projects`].
    Plugins,
    /// One of the project's running plug-ins: its editor, a restart.
    Plugin,
    /// The browser's library and the sample map (ADR 0012, ADR 0013). Runs on [`crate::Projects`].
    Library,
    /// The audio output and the MIDI inputs (ADR 0017). Runs on [`crate::Projects`].
    Audio,
}

/// What a command does to what it runs on (#764 › 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Reads; changes nothing.
    Read,
    /// Changes the project and records one undo step.
    Edit,
    /// Moves through the undo history.
    History,
    /// Controls playback in the attached audio engine (transport, clip launching); never changes
    /// the project or its undo history.
    Transport,
    /// Changes something outside a project's undo history: the open projects, the library, the
    /// plug-in folders, the audio device, a running plug-in.
    Change,
}

/// What a command runs on and what it does to it: two axes, where they were one list of kinds
/// (#764 › 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandKind {
    pub target: Target,
    pub effect: Effect,
}

impl CommandKind {
    /// Reads the project; never changes it.
    pub const READ: Self = Self::on(Target::Project, Effect::Read);
    /// Changes the project and records one undo step.
    pub const EDIT: Self = Self::on(Target::Project, Effect::Edit);
    /// Moves through the project's undo history.
    pub const HISTORY: Self = Self::on(Target::Project, Effect::History);
    /// Controls the project's playback.
    pub const TRANSPORT: Self = Self::on(Target::Project, Effect::Transport);

    /// A command on `target` with `effect`.
    pub const fn on(target: Target, effect: Effect) -> Self {
        Self { target, effect }
    }
}

impl ParamType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Integer => "integer",
            Self::Bool => "bool",
            Self::Track => "track",
            Self::Decibels => "decibels",
            Self::AutomationValue => "automation value",
            Self::Curve => "curve",
            Self::Curves => "curves",
            Self::Points => "points",
            Self::Text => "text",
            Self::Tracks => "tracks",
            Self::Texts => "texts",
            Self::Integers => "integers",
            Self::Notes => "notes",
            Self::Numbers => "numbers",
            Self::Clips => "clips",
            Self::Range => "range",
            Self::Clip => "clip",
            Self::DevicePath => "device path",
            Self::NameOrNumber => "name or number",
            Self::Item => "index or id",
            Self::Items => "indices or ids",
            Self::MappingTarget => "mapping target",
            Self::ModalProfile => "modal profile",
            Self::Path(PathKind::File) => "file",
            Self::Path(PathKind::Files) => "files",
            Self::Path(PathKind::Folder) => "folder",
            Self::Path(PathKind::WriteFile) => "file to write",
            Self::Path(PathKind::WriteFolder) => "folder to write",
            Self::Path(PathKind::LibraryItem) => "library item",
            Self::Path(PathKind::Place) => "place",
        }
    }
}

impl ParamType {
    /// The type as an error message says what a value must be: "a whole number".
    pub fn phrase(self) -> &'static str {
        match self {
            Self::Number => "a number",
            Self::Integer => "a whole number",
            Self::Bool => "true or false",
            Self::Track => "a track id or name",
            Self::Decibels => "a number of decibels or \"-inf\"",
            Self::AutomationValue => "a number, \"-inf\", or true or false",
            Self::Curve => "four numbers from -0.5 to 1.5 or one number from -1 to 1",
            Self::Curves => "a list of curves, each like curve or null",
            Self::Points => "a list of [offset, value] or [offset, value, curvature] entries",
            Self::Text => "a text",
            Self::Tracks => "a list of track ids or names",
            Self::Texts | Self::Path(PathKind::Files) => "a list of texts",
            Self::Integers => "a list of whole numbers",
            Self::Notes => "a list of notes",
            Self::Numbers => "a list of numbers",
            Self::Clips => "a list of clips",
            Self::Range => "a range, {start, end}",
            Self::Clip => "a clip id or name",
            Self::DevicePath => "a device index or path, or {\"id\": its device_id}",
            Self::NameOrNumber => "a name or a number",
            Self::Item => "an index, from 0, or {\"id\": n}",
            Self::Items => "a list of indices, from 0, or {\"id\": n}",
            Self::MappingTarget => "a target, {\"command\", \"track\", \"scene\"}",
            Self::ModalProfile => "a profile, {referenceKey, referenceHz, modes}",
            Self::Path(_) => "a path",
        }
    }

    /// Whether `value` has this type's JSON shape: a number for a number, a list for a list. A
    /// `Clips` item may be an object or a bare clip id.
    pub fn accepts(self, value: &Value) -> bool {
        let id_or_name = |v: &Value| v.is_u64() || v.is_i64() || v.is_string();
        match self {
            Self::Number => value.is_number(),
            Self::Integer => value.is_i64() || value.is_u64() || value.as_f64().is_some_and(|n| n.fract() == 0.0),
            Self::Bool => value.is_boolean(),
            Self::Track | Self::Clip => id_or_name(value),
            // A device by its place, or by its id: `{"id": 7}` (#763 › 1).
            Self::DevicePath => id_or_name(value) || value.get("id").is_some_and(Value::is_u64),
            Self::NameOrNumber => value.is_number() || value.is_string(),
            Self::Item => value.is_u64() || value.get("id").is_some_and(Value::is_u64),
            Self::Decibels => value.is_number() || value.is_string(),
            Self::AutomationValue => value.is_number() || value.is_string() || value.is_boolean(),
            Self::Curve => {
                value.is_number() || value.as_array().is_some_and(|l| l.len() == 4 && l.iter().all(Value::is_number))
            }
            Self::Text
            | Self::Path(PathKind::File | PathKind::Folder | PathKind::WriteFile)
            | Self::Path(PathKind::WriteFolder | PathKind::LibraryItem | PathKind::Place) => value.is_string(),
            Self::Tracks | Self::Texts | Self::Integers | Self::Notes | Self::Numbers | Self::Clips => value.is_array(),
            Self::Curves => value.is_array(),
            Self::Points => value
                .as_array()
                .is_some_and(|l| l.iter().all(|p| p.as_array().is_some_and(|p| matches!(p.len(), 2 | 3)))),
            Self::Items => value.is_array(),
            Self::Path(PathKind::Files) => value.is_array(),
            Self::Range | Self::MappingTarget | Self::ModalProfile => value.is_object(),
        }
    }
}

impl Target {
    pub fn name(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Projects => "projects",
            Self::Plugins => "plugins",
            Self::Plugin => "plugin",
            Self::Library => "library",
            Self::Audio => "audio",
        }
    }
}

impl Effect {
    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::History => "history",
            Self::Transport => "transport",
            Self::Change => "change",
        }
    }
}

/// How a command runs: on one session, or (for a [`Target`] other than a project) on the open projects.
pub type Run<T> = fn(&mut T, &Value) -> Result<Value, CommandError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamType {
    Number,
    Integer,
    Bool,
    /// A track id (integer) or a track name (string).
    Track,
    /// A number, or the string "-inf".
    Decibels,
    /// A number, the string "-inf", or a bool: the value of an automation point.
    AutomationValue,
    /// A segment's curve: four numbers (two control points) or one bend.
    Curve,
    /// A list of curves, one for each point of a list (`clip.setEnvelope`), each as [`ParamType::Curve`] or null.
    Curves,
    Text,
    /// A list of tracks, each an id or a name.
    Tracks,
    /// A list of texts (file paths).
    Texts,
    /// A list of whole numbers (note indices).
    Integers,
    /// A list of new notes, each `{time, length, key, velocity?}`.
    Notes,
    /// A list of numbers.
    Numbers,
    /// A list of curve points, each `[offset, value]` (`note.setExpression`).
    Points,
    /// A list of arrangement clips, each `{ "clip": id }` or (deprecated) `{ "track": …, "index": n }`.
    Clips,
    /// A range of beats, `{start, end}` from the arrangement's start.
    Range,
    /// A clip id (integer, from `project.clips` or `project.launcher`) or a clip name (string) that
    /// only one clip has.
    Clip,
    /// A device on a track: its index (an integer), or a path through device groups as text,
    /// `"2/1/0"` (docs/spec/device-groups.md).
    DevicePath,
    /// A name, or a number standing for it: a scale's root, "C#" or 1.
    NameOrNumber,
    /// One of a list's items: its index (from 0), or `{"id": n}` with its id, which names it
    /// wherever it has moved (a marker, an automation point, a tempo change; #763 › 1).
    Item,
    /// A list of [`ParamType::Item`]s.
    Items,
    /// What a controller mapping runs: `{ "command", "track", "scene" }`, the command and the
    /// parameters it fixes (`docs/spec/midi-mapping.md`).
    MappingTarget,
    /// A bounded modal profile, `{referenceKey, referenceHz, modes}`.
    ModalProfile,
    /// A place on disk the command reads or writes, as text (a list of them for
    /// [`PathKind::Files`]). An agent's is checked against its roots before the command runs
    /// (`suhina-automation`'s `confine`), by this kind.
    Path(PathKind),
}

/// What a [`ParamType::Path`] parameter names on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// A file the command reads.
    File,
    /// A list of files the command reads.
    Files,
    /// A folder the command reads.
    Folder,
    /// A file the command writes.
    WriteFile,
    /// A folder the command writes into.
    WriteFolder,
    /// A library item: a file (`<bank>.syx#<voice>` for a voice in a bank), or `device:<id>` or
    /// `plugin:<spec>`, which are not on disk.
    LibraryItem,
    /// A place in the library: a folder, `pinned` or `recent:<group>`.
    Place,
}

#[derive(Debug, Clone, Copy)]
pub struct Param {
    pub name: &'static str,
    pub ty: ParamType,
    pub required: bool,
    pub doc: &'static str,
}

pub(crate) const fn param(name: &'static str, ty: ParamType, doc: &'static str) -> Param {
    Param { name, ty, required: true, doc }
}

pub(crate) const fn optional(name: &'static str, ty: ParamType, doc: &'static str) -> Param {
    Param { name, ty, required: false, doc }
}

const TRACK: Param = param("track", ParamType::Track, "track id or name, from project.tracks");
/// The track of a command on a channel's devices or lanes, which may be the main channel (#687).
const DEVICE_TRACK: Param =
    param("track", ParamType::Track, "track id or name, from project.tracks, or \"main\" for the main channel");
/// Lets the calls of one drag make one undo step (#1146): the session keeps the open gesture.
pub(crate) const GESTURE: Param = optional(
    "gesture",
    ParamType::Text,
    "an id of 1 to 128 bytes the caller picks for one drag: calls with the gesture that is open make \
     one undo step; history.endGesture, any other edit, undo, redo or another gesture ends it",
);
const TRACKS: Param = param("tracks", ParamType::Tracks, "the tracks to act on (ids or names), at least one");
const RANGE_START: Param =
    param("start", ParamType::Number, "where the time selection starts, in beats from the beginning, at least 0");
const RANGE_END: Param = param("end", ParamType::Number, "where the time selection ends, in beats, after start");
const DEVICE: Param = param(
    "device",
    ParamType::DevicePath,
    "device index on the track, from 0, or a path through device groups such as \"2/1/0\" (device 2, its branch 1, device 0 there), as in track.devices",
);
const GROUP: Param = param("device", ParamType::DevicePath, "a device group: its index or path, as in track.devices");
const BRANCH: Param = param("branch", ParamType::Integer, "branch index in the group, from 0, as in track.devices");
const PAD: Param = param("pad", ParamType::Integer, "pad index in the drum kit, from 0, as in track.devices");
const POSITION: Param = optional(
    "position",
    ParamType::DevicePath,
    "where in the chain, from 0, or inside a group as a path such as \"2/1/3\" (branch 1 of the group at 2, before its device 3); the end when left out",
);
const DEVICES: Param = param(
    "devices",
    ParamType::Integers,
    "device indices on the track, from 0, or paths through groups such as \"2/1/0\", as in track.devices; at least one",
);
const RETURN: Param = param("return", ParamType::Track, "return track id or name, from project.tracks");
const SCENE: Param = param(
    "scene",
    ParamType::Item,
    "the scene: its number, from 0, or {\"id\": n} with its scene_id, which names it wherever it has moved, as in project.launcher",
);
/// A clip command's clip by its id (ADR 0025): it stays the same when other clips move.
const CLIP: Param = optional(
    "clip",
    ParamType::Clip,
    "the clip: its id, from project.clips or project.launcher, or a name only one clip has; instead of track with index or scene",
);
/// The clip's track, for the positional forms `index` and `scene`; not needed with `clip`.
const CLIP_TRACK: Param =
    optional("track", ParamType::Track, "with index or scene: the clip's track, id or name (not needed with clip)");
/// A note command's clip: an arrangement clip by index, or a launcher clip by scene.
const CLIP_INDEX: Param = optional(
    "index",
    ParamType::Integer,
    "an arrangement clip's index on the track, from project.clips (deprecated, use clip; to be removed, ADR 0025 › 4)",
);
const CLIP_SCENE: Param = optional(
    "scene",
    ParamType::Item,
    "instead of index: the clip in the track's slot of this scene, its number from 0 or {\"id\": n} with its scene_id",
);
/// A scale's root and mode, for `clip.setScale` and `project.setDefaultScale`.
const SCALE_ROOT: Param = optional(
    "root",
    ParamType::NameOrNumber,
    "the key the scale starts on: a name such as C, F# or Bb, or 0 to 11 (default: the scale's root now, else C)",
);
const SCALE_MODE: Param = optional(
    "mode",
    ParamType::Text,
    "major, minor, harmonicMinor, melodicMinor, dorian, phrygian, lydian, mixolydian, locrian, majorPentatonic, minorPentatonic or blues (default: the scale's mode now, else major)",
);
/// The notes a `note.*` command names: each by its index or, wherever it has moved since, by its
/// id (#1182).
const NOTES: Param = param(
    "notes",
    ParamType::Items,
    "the notes, each its index, from 0, or {\"id\": n} with its id, as in note.list; at most 10000",
);
/// The notes a MIDI tool acts on: the named ones, or every note of the clip.
const NOTE_SELECTION: Param = optional(
    "notes",
    ParamType::Items,
    "the notes, each its index, from 0, or {\"id\": n} with its id, as in note.list; every note when left out",
);
const AUTOMATED: Param = param(
    "param",
    ParamType::Text,
    "the parameter: volume, pan or mute of the track's mixer (no device), or a device's parameter id, from device.list (a plug-in's from device.pluginParams)",
);
const AUTOMATED_DEVICE: Param = optional(
    "device",
    ParamType::Integer,
    "device index on the track, from 0, as in track.devices; left out for the track's mixer",
);
const POINT: Param = param(
    "point",
    ParamType::Item,
    "the point: its index on the lane, from 0 in beat order, or {\"id\": n} with its id, as in automation.list",
);
const CURVE: Param = optional(
    "curve",
    ParamType::Curve,
    "shape of the segment to the next point: [x1, y1, x2, y2], the two control points of a cubic Bezier from (0, 0) to (1, 1) in (share of the time, share of the way), each from 0 to 1 (from -0.5 to 1.5 for the halves of a split, which can lie outside); or one bend from -1 to 1 for the mirrored curve (0 straight, the default; above 0 fast first, below 0 slow first)",
);
const MARKER: Param = param(
    "index",
    ParamType::Item,
    "the marker: its index, from 0 in beat order, or {\"id\": n} with its id, as in project.markers",
);
/// `clip.delete` takes a list of arrangement clips, or one clip by `track` with `index` or `scene`.
const DELETE_CLIPS: Param = optional(
    "clips",
    ParamType::Clips,
    "arrangement clips, each { \"clip\": id } as project.clips lists them (or, deprecated, \
     { \"track\": id or name, \"index\": n }); instead of clip, or track with index or scene",
);
const DELETE_TRACK: Param =
    optional("track", ParamType::Track, "with index or scene instead of clip or clips: the clip's track, id or name");
const CLIPS: Param = param(
    "clips",
    ParamType::Clips,
    "the clips to act on, each { \"clip\": id } as project.clips lists them (or, deprecated, \
     { \"track\": id or name, \"index\": n }); at least one",
);

pub struct CommandSpec<T: 'static = Session> {
    /// Stable id in `area.verb` form; part of the public interface for agents.
    pub id: &'static str,
    /// One line saying what the command does.
    pub label: &'static str,
    pub params: &'static [Param],
    pub kind: CommandKind,
    pub run: Run<T>,
    /// What else follows from running it, and who may (#764 › 1): kept here, with the command,
    /// rather than in lists of ids elsewhere.
    pub policy: Policy,
}

/// The rules a command carries beside what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// An edit the player hears, so the playing graph is rebuilt after it. `false` for an edit
    /// that changes only what is shown (a name, a color, a marker): the graph is kept.
    pub heard: bool,
    /// Hard to undo or slow to redo, so a backup is written just before it when backups are set
    /// to critical operations (`docs/spec/backups.md`).
    pub critical: bool,
    /// Whether an agent may run it over MCP (ADR 0028).
    pub agents: Agents,
    /// What the open projects do once it has run (#764 › 1).
    pub after: After,
    /// A preview: with no project open it runs in the previews' own session, not on a project.
    pub previews: bool,
    /// The parameters a gesture's calls of this command change live (a shape's depth dragged over
    /// a lane). A call that joins an open gesture whose last change was this command on the same
    /// target (its other parameters) starts from the project as it was before that run of calls,
    /// so each call replaces the last instead of adding to it; on another target, or after
    /// another command's change, it adds to the step like any call. Empty: calls add. A command
    /// that sets values needs none: setting a value again replaces it anyway, and a gesture may
    /// set several (#1146).
    pub gesture_replaces: &'static [&'static str],
}

impl Policy {
    /// Heard, not critical, open to agents, nothing after it.
    pub const DEFAULT: Self = Self {
        heard: true,
        critical: false,
        agents: Agents::Allowed,
        after: After::Nothing,
        previews: false,
        gesture_replaces: &[],
    };
    /// A gesture's calls replace each other while `live`, the parameters they change, vary.
    pub const fn replacing(live: &'static [&'static str]) -> Self {
        Self { gesture_replaces: live, ..Self::DEFAULT }
    }
    /// An edit only seen: a name, a color, a marker.
    pub const UNHEARD: Self = Self { heard: false, ..Self::DEFAULT };
    /// Backed up before it runs.
    pub const CRITICAL: Self = Self { critical: true, ..Self::DEFAULT };
    /// A preview of a file or a device, which plays with or without a project.
    pub const PREVIEW: Self = Self { previews: true, ..Self::DEFAULT };
}

/// What [`crate::Projects`] does after a command that succeeded, besides what the command did
/// to its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    Nothing,
    /// It filled a clipboard, which every open project shares.
    Copies,
    /// It saved the project: the tab takes the file's name, its backups need no offering, and the
    /// audio it plays is trusted from then on.
    Saves,
    /// It added something the browser lists among the recent items (`docs/spec/browser.md` ›
    /// Sidebar).
    Recent(Recent),
}

/// Which recent items a command adds to, and from which of its parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recent {
    /// The files of `paths` that were placed: samples, Stems and MIDI files.
    Files,
    /// The built-in device, plug-in, `.sd` or `.dsp` file, or preset the command added (`id`,
    /// `device`, `sd`, `faust`, `preset`).
    Device,
    /// The default drum kit, which `device.addDrumKit` adds.
    Kit,
    /// The `.sd` or `.dsp` file at `path`.
    SdFile,
    /// The plug-in named by `plugin`.
    Plugin,
}

/// Who may run a command over MCP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agents {
    Allowed,
    /// Never: what it changes is the person's choice, said in the reason.
    Denied(&'static str),
    /// Not by an agent attached to the app's open tabs, which works on projects; the reason
    /// says why, usually [`Agents::SETTINGS`].
    NotWhenAttached(&'static str),
}

impl Agents {
    /// Why most commands an attached agent may not run are closed to it.
    pub const SETTINGS: &'static str =
        "changes the app's settings or the person's library; agents attached to the app work on projects";
}

// By hand: a derive would ask `T: Copy` of the session the command runs on.
impl<T> Clone for CommandSpec<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for CommandSpec<T> {}

impl<T> CommandSpec<T> {
    /// The parameters as a JSON Schema object, for MCP tool listings.
    pub fn input_schema(&self) -> Value {
        let mut properties = serde_json::Map::new();
        for p in self.params {
            if matches!(
                p.ty,
                ParamType::Tracks
                    | ParamType::Texts
                    | ParamType::Integers
                    | ParamType::Notes
                    | ParamType::Numbers
                    | ParamType::Points
                    | ParamType::Clips
                    | ParamType::Path(PathKind::Files)
            ) {
                let items = match p.ty {
                    ParamType::Tracks => json!({ "type": ["integer", "string"] }),
                    ParamType::Integers => json!({ "type": "integer", "minimum": 0 }),
                    ParamType::Notes => json!({
                        "type": "object",
                        "properties": {
                            "time": { "type": "number", "description": "start in beats from the clip's start" },
                            "length": { "type": "number", "description": "length in beats, above 0" },
                            "key": { "type": "integer", "description": "MIDI key 0 to 127; 60 is C3" },
                            "velocity": { "type": "number", "description": "1 to 127 (default 100)" },
                        },
                        "required": ["time", "length", "key"],
                        "additionalProperties": false,
                    }),
                    ParamType::Numbers => json!({ "type": "number" }),
                    ParamType::Points => json!({
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 2,
                        "maxItems": 3,
                    }),
                    ParamType::Clips => json!({
                        "type": "object",
                        "properties": {
                            "clip": { "type": ["integer", "string"], "description": "the clip's id, or a name only one clip has" },
                            "track": { "type": ["integer", "string"], "description": "deprecated, with index: the clip's track" },
                            "index": { "type": "integer", "description": "deprecated, with track: the clip's index on it" },
                        },
                        "additionalProperties": false,
                    }),
                    _ => json!({ "type": "string" }),
                };
                properties.insert(p.name.to_string(), json!({ "type": "array", "items": items, "description": p.doc }));
                continue;
            }
            let ty = match p.ty {
                ParamType::Tracks
                | ParamType::Texts
                | ParamType::Integers
                | ParamType::Notes
                | ParamType::Numbers
                | ParamType::Points
                | ParamType::Clips
                | ParamType::Items
                | ParamType::Curves
                | ParamType::Path(PathKind::Files) => json!("array"),
                ParamType::Number => json!("number"),
                ParamType::Integer => json!("integer"),
                ParamType::Bool => json!("boolean"),
                ParamType::AutomationValue => json!(["number", "string", "boolean"]),
                ParamType::Curve => json!(["number", "array"]),
                ParamType::Track | ParamType::Clip => json!(["integer", "string"]),
                // A device or an item by its place, or by its id as `{"id": n}` (#763 › 1).
                ParamType::DevicePath => json!(["integer", "string", "object"]),
                ParamType::Item => json!(["integer", "object"]),
                ParamType::Decibels | ParamType::NameOrNumber => json!(["number", "string"]),
                ParamType::Range | ParamType::MappingTarget | ParamType::ModalProfile => json!("object"),
                ParamType::Text | ParamType::Path(_) => json!("string"),
            };
            properties.insert(p.name.to_string(), json!({ "type": ty, "description": p.doc }));
        }
        let required: Vec<&str> = self.params.iter().filter(|p| p.required).map(|p| p.name).collect();
        json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
    }

    /// The command as one row of the table in `docs/commands.md`.
    pub fn markdown_row(&self) -> String {
        let cell = |text: &str| text.replace('|', r"\|");
        let params: Vec<String> = self
            .params
            .iter()
            .map(|p| {
                let optional = if p.required { "" } else { ", optional" };
                format!("`{}` ({}{optional}): {}", p.name, p.ty.name(), cell(p.doc))
            })
            .collect();
        let params = if params.is_empty() { "none".to_string() } else { params.join("; ") };
        format!(
            "| `{}` | {} {} | {} | {params} |",
            self.id,
            self.kind.target.name(),
            self.kind.effect.name(),
            cell(self.label)
        )
    }

    /// The command as `command.list` and the MCP server's `command_list` show it.
    pub fn describe(&self) -> Value {
        json!({
            "id": self.id, "label": self.label, "target": self.kind.target.name(),
            "effect": self.kind.effect.name(), "params": self.input_schema(),
        })
    }
}

/// The one check every command's parameters pass before it runs, on a session or on the open
/// projects: an object (or nothing), no key the command does not take, every required one there,
/// and each of the type its [`Param`] says. A `null` stands for an optional parameter left out.
/// What a value means (a track that exists, a range in order) is the command's to check.
pub(crate) fn check_params(id: &str, expected: &[Param], params: &Value) -> Result<(), CommandError> {
    if !(params.is_object() || params.is_null()) {
        return Err(format!("{id}: parameters must be a JSON object").into());
    }
    let empty = serde_json::Map::new();
    let object = params.as_object().unwrap_or(&empty);
    if let Some(unknown) = object.keys().find(|key| !expected.iter().any(|p| p.name == key.as_str())) {
        let known: Vec<&str> = expected.iter().map(|p| p.name).collect();
        return Err(format!("{id}: unknown parameter {unknown:?}; expected {known:?}").into());
    }
    for param in expected {
        match object.get(param.name) {
            None | Some(Value::Null) if param.required => {
                return Err(format!("{id}: {} must be given: {}", param.name, param.doc).into());
            }
            None | Some(Value::Null) => {}
            Some(value) if !param.ty.accepts(value) => {
                return Err(format!("{id}: {} must be {}, not {value}", param.name, param.ty.phrase()).into());
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Every command, in the order `command.list` shows them.
pub fn commands() -> &'static [CommandSpec] {
    static ALL: std::sync::OnceLock<Vec<CommandSpec>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| NAMESPACES.iter().flat_map(|commands| commands.iter().copied()).collect())
}

/// Every command on one project, namespace by namespace: each module registers its own.
static NAMESPACES: &[&[CommandSpec]] = &[
    registry::COMMANDS,
    project::COMMANDS,
    clip::COMMANDS,
    transport::COMMANDS,
    tempo::COMMANDS,
    time_signature::COMMANDS,
    track::COMMANDS,
    mixer::COMMANDS,
    crate::excerpt::COMMANDS,
    range::COMMANDS,
    marker::COMMANDS,
    launcher::COMMANDS,
    mapping::COMMANDS,
    scene::COMMANDS,
    selection::COMMANDS,
    separation::COMMANDS,
    surface::COMMANDS,
    view::COMMANDS,
    device::COMMANDS,
    instrument::COMMANDS,
    lfo::COMMANDS,
    preview::COMMANDS,
    branch::COMMANDS,
    macros::COMMANDS,
    pad::COMMANDS,
    automation::COMMANDS,
    returns::COMMANDS,
    effect_returns::COMMANDS,
    sample_replace::COMMANDS,
    note::COMMANDS,
    take::COMMANDS,
    history::COMMANDS,
    instrument_profile::COMMANDS,
];

fn list(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
    Ok(Value::Array(
        commands()
            .iter()
            .map(|c| {
                json!({
                    "id": c.id, "label": c.label, "params": c.input_schema()["properties"],
                    "target": c.kind.target.name(), "effect": c.kind.effect.name(),
                })
            })
            .collect(),
    ))
}

/// A lifetime discriminator, never an authorization credential or project data.
fn editor_instance() -> &'static str {
    static INSTANCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    INSTANCE.get_or_init(|| {
        let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        format!("{}-{}", std::process::id(), start.as_nanos())
    })
}

fn info(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let p = session.project();
    let arrangement_clips: usize = p.arrangement.lanes.iter().map(|l| l.clips.len()).sum();
    let launcher_clips = p.launcher.columns.iter().flat_map(|c| &c.slots).filter(|s| s.clip.is_some()).count();
    let last = session.capture.last();
    let last_keys = last.as_ref().map(|(keys, _)| keys.clone()).unwrap_or_default();
    Ok(json!({
        "project_id": session.identity,
        "editor_instance": editor_instance(),
        "source": session.source().map(|s| s.display().to_string()),
        "unsaved_changes": session.has_unsaved_changes(),
        "tempo_bpm": p.transport.tempo_bpm,
        "time_signature": format!("{}/{}", p.transport.time_signature.numerator, p.transport.time_signature.denominator),
        "tracks": p.tracks.len(),
        "scenes": p.launcher.scenes.len(),
        "arrangement_clips": arrangement_clips,
        "launcher_clips": launcher_clips,
        "markers": p.arrangement.markers.len(),
        "loop": loop_value(p),
        "default_scale": crate::scales::scale_value(p.default_scale),
        "crossfader": p.crossfader.0,
        "can_undo": session.can_undo(),
        "can_redo": session.can_redo(),
        "capture_notes": session.capture.notes(),
        "last_keys": last_keys,
        "last_key_at": last.as_ref().map(|(_, at)| *at).unwrap_or(0),
        "view": if session.arrangement_shown { "arrangement" } else { "session" },
        "zoom_h": session.arrangement_zoom.0,
        "zoom_v": session.arrangement_zoom.1,
    }))
}

/// A frozen track's render in `project.tracks`.
fn freeze_json(state: &crate::FreezeState) -> Value {
    use crate::FreezeState;
    match state {
        FreezeState::Waiting => json!({ "state": "waiting" }),
        FreezeState::Rendering(progress) => json!({ "state": "rendering", "progress": progress }),
        FreezeState::Ready => json!({ "state": "ready" }),
        FreezeState::Failed(why) => json!({ "state": "failed", "error": why }),
    }
}

fn tracks(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let p = session.project();
    Ok(Value::Array(
        p.tracks
            .iter()
            .map(|t| {
                let channel = channel_of(p, t);
                let clips =
                    p.arrangement.lanes.iter().filter(|l| l.track == Some(t.id)).map(|l| l.clips.len()).sum::<usize>();
                json!({
                    "id": t.id.0,
                    "name": p.shown_track_name(t.id),
                    "written_name": t.name,
                    "color": t.color.map(|c| format!("#{:02X}{:02X}{:02X}", c.0, c.1, c.2)),
                    "plays": if t.content.notes { "notes" } else if t.content.audio { "audio" } else { "none" },
                    "role": channel.map(|c| match c.role {
                        ChannelRole::Regular => "regular",
                        ChannelRole::Master => "master",
                        ChannelRole::Effect => "return",
                        ChannelRole::Submix => "group",
                    }),
                    "volume_db": channel.map(|c| to_db(c.volume)),
                    "pan": channel.map(|c| c.pan),
                    "mute": channel.map(|c| c.mute),
                    "solo": channel.map(|c| c.solo),
                    "crossfade_assign": match t.crossfade_assign {
                        suhina_model::CrossfadeAssign::A => "a",
                        suhina_model::CrossfadeAssign::B => "b",
                        suhina_model::CrossfadeAssign::Off => "off",
                    },
                    "armed": session.is_armed(t.id),
                    "frozen": t.frozen,
                    "freeze": session.freeze_state(t.id).map(|state| freeze_json(&state)),
                    "midi_input": midi_input_json(&t.midi_input),
                    "midi_output": midi_output_json(&t.midi_output),
                    "audio_input": audio_input_json(&t.audio_input),
                    "devices": channel.map(|c| c.devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>()),
                    "sends": channel.map(|c| crate::sends::sends_json(p, c)),
                    "arrangement_clips": clips,
                })
            })
            .collect(),
    ))
}

fn clips(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p = session.project();
    let only = match Args::new(params).value("track") {
        Some(_) => Some(track_id(p, params)?),
        None => None,
    };
    let mut out = Vec::new();
    for lane in &p.arrangement.lanes {
        let Some(track) = lane.track else { continue };
        if only.is_some_and(|t| t != track) {
            continue;
        }
        let name = p.track(track).map(|t| t.name.as_str()).unwrap_or_default();
        for (index, clip) in lane.clips.iter().enumerate() {
            out.push(clip_json(p, name, track, index, clip));
        }
    }
    Ok(Value::Array(out))
}

fn clip_json(p: &Project, track_name: &str, track: TrackId, index: usize, clip: &Clip) -> Value {
    let content = p.content(clip.content);
    let (notes, audio) = content.map_or((0, None), |c| {
        c.lanes.iter().fold((0, None), |(n, a), lane| match &lane.data {
            LaneData::Notes(notes) => (n + notes.len(), a),
            LaneData::Audio(region) => (n, Some(region)),
        })
    });
    json!({
        "id": clip.id.0,
        "track": track.0,
        "track_name": track_name,
        "index": index,
        "name": content.map(|c| c.name.as_str()),
        "start": clip.start,
        "length": clip.length,
        "enabled": clip.enabled,
        "fade_in": clip.fade_in,
        "fade_out": clip.fade_out,
        "fade_in_shape": clip.fade_in_curve.shape.name(),
        "fade_in_curve": clip.fade_in_curve.curve,
        "fade_out_shape": clip.fade_out_curve.shape.name(),
        "fade_out_curve": clip.fade_out_curve.curve,
        "notes": notes,
        "audio_file": audio.map(|r| r.file.as_str()),
        "audio_stream": audio.and_then(|r| r.stream),
    })
}

/// The loop region and whether it is on, as `transport.setLoop` and `project.info` report it.
fn loop_value(p: &Project) -> Value {
    match p.transport.loop_range {
        Some(range) => json!({ "start": range.start, "end": range.end, "enabled": p.transport.loop_enabled }),
        None => Value::Null,
    }
}

/// `params.enabled`: true or false, or `None` when left out.
fn optional_enabled(params: &Value) -> Result<Option<bool>, CommandError> {
    match Args::new(params).value("enabled") {
        None => Ok(None),
        Some(v) => v.as_bool().map(Some).ok_or_else(|| "enabled must be true or false".into()),
    }
}

fn set_loop(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (start, end) = (Args::new(params).f64("start")?, Args::new(params).f64("end")?);
    if !(0.0..MAX_START_BEAT).contains(&start) {
        return Err(format!("start must be from 0 and before {MAX_START_BEAT}, got {start}").into());
    }
    if !(end > start && end <= MAX_START_BEAT) {
        return Err(format!("end must be after start ({start}) and at most {MAX_START_BEAT}, got {end}").into());
    }
    let enabled = optional_enabled(params)?;
    let transport = &mut session.project.transport;
    transport.loop_range = Some(LoopRange { start, end });
    if let Some(enabled) = enabled {
        transport.loop_enabled = enabled;
    }
    Ok(loop_value(&session.project))
}

pub(crate) use crate::portable::{MAX_VOLUME_DB, MIN_VOLUME_DB, gain_of_db, with_override};

/// `track.folder`: a presentation folder (#1416) in the place of the first of `tracks`, holding
/// them (with theirs). Unlike a group it has no channel: what the tracks play and where they play
/// it stays as it was.
pub(crate) fn folder_tracks(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p = &mut session.project;
    let members = track_list(p, params)?;
    let parents: Vec<Option<TrackId>> = members.iter().map(|id| p.track(*id).and_then(|t| t.parent)).collect();
    let parent = parents.first().copied().flatten();
    if parents.iter().any(|x| *x != parent) {
        return Err("the tracks to put in a folder must all be in the same group, or in none".into());
    }
    // The folder adds a level above every track it takes, as a group does.
    let deepest = members.iter().map(|&m| p.group_depth(m).unwrap_or(0) + p.nesting_below(m)).max().unwrap_or(0);
    if deepest + 1 > MAX_GROUP_DEPTH {
        return Err(format!("groups and folders nest at most {MAX_GROUP_DEPTH} deep; this would go deeper").into());
    }
    let name = match Args::new(params).value("name") {
        None => "Folder".to_string(),
        Some(v) => v.as_str().filter(|n| !n.trim().is_empty()).ok_or("name must be a text, not empty")?.to_string(),
    };
    let id = TrackId(p.tracks.iter().map(|t| t.id.0).max().unwrap_or(0) + 1);
    // The folder takes the place of its first track; its tracks (with theirs) follow it.
    let family: Vec<TrackId> = members.iter().flat_map(|m| p.with_descendants(*m)).collect();
    let first = p.tracks.iter().position(|t| family.contains(&t.id)).unwrap_or(p.tracks.len());
    let moved: Vec<Track> = p.tracks.iter().filter(|t| family.contains(&t.id)).cloned().collect();
    p.tracks.retain(|t| !family.contains(&t.id));
    let at = first.min(p.tracks.len());
    let folder = Track { parent, folder: true, ..Track::new(id, name) };
    p.tracks.splice(at..at, std::iter::once(folder).chain(moved));
    for track in p.tracks.iter_mut().filter(|t| members.contains(&t.id)) {
        track.parent = Some(id);
    }
    Ok(json!({ "track": id.0 }))
}

/// Where a clip an edit command names is: on the arrangement (`index`) or in a launcher slot
/// (`scene`).

/// `clip.renameMany {clips, name}` (#693).
fn rename_clips(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = match Args::new(params).value("name") {
        Some(Value::String(name)) => name.trim().to_string(),
        _ => return Err("name must be a text (empty clears it)".into()),
    };
    let p = &mut session.project;
    let mut contents = Vec::new();
    for (track, index) in clip_list(p, params)? {
        let clip = p
            .arrangement
            .lanes
            .iter()
            .find(|l| l.track == Some(track))
            .and_then(|l| l.clips.get(index))
            .ok_or("the clip is missing")?;
        contents.push(clip.content);
    }
    for content in p.contents.iter_mut().filter(|c| contents.contains(&c.id)) {
        content.name.clone_from(&name);
    }
    Ok(json!({ "name": name, "clips": contents.len() }))
}

/// Input channels as commands show and take them: "none", "3" or "1/2".
pub(crate) fn input_channels_text(channels: suhina_model::InputChannels) -> String {
    use suhina_model::InputChannels;
    match channels {
        InputChannels::None => "none".to_string(),
        InputChannels::Mono(c) => c.to_string(),
        InputChannels::Stereo(c) => format!("{c}/{}", c.saturating_add(1)),
    }
}

/// A track's audio input as commands show it: `input` "none", "3" or "1/2", and `monitor`.
pub(crate) fn audio_input_json(input: &suhina_model::AudioInput) -> Value {
    use suhina_model::Monitor;
    let channels = input_channels_text(input.channels);
    let monitor = match input.monitor {
        Monitor::Auto => "auto",
        Monitor::In => "in",
        Monitor::Off => "off",
    };
    json!({ "input": channels, "monitor": monitor })
}

/// A track's MIDI input as commands show it: `port` "all", "none" or the port's name, and
/// `channel` 1 to 16 or null for every one.
pub(crate) fn midi_input_json(input: &suhina_model::MidiInput) -> Value {
    let port = match &input.port {
        MidiPort::All => "all",
        MidiPort::Nothing => "none",
        MidiPort::Named(name) => name.as_str(),
    };
    let monitor = match input.monitor {
        suhina_model::Monitor::Auto => "auto",
        suhina_model::Monitor::In => "in",
        suhina_model::Monitor::Off => "off",
    };
    json!({ "port": port, "channel": input.channel, "monitor": monitor })
}

/// A track's MIDI output as commands show it (`docs/spec/midi-output.md`): `to` "none", a
/// port's name, or `{ "track": id }`, and `channel` 1 to 16 or null for every one.
pub(crate) fn midi_output_json(output: &suhina_model::MidiOutput) -> Value {
    let to = match &output.target {
        suhina_model::MidiTarget::Nothing => json!("none"),
        suhina_model::MidiTarget::Port(name) => json!(name),
        suhina_model::MidiTarget::Track(id) => json!({ "track": id.0 }),
    };
    json!({ "to": to, "channel": output.channel })
}

fn markers(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let markers = &session.project().arrangement.markers;
    Ok(Value::Array(
        markers
            .entries()
            .enumerate()
            .map(|(index, (id, m))| {
                json!({
                    "index": index, "id": id.0, "beat": m.beat, "length": m.length, "name": m.name, "color": m.color,
                })
            })
            .collect(),
    ))
}

fn send(session: &mut Session, command: LaunchCommand) -> Result<(), CommandError> {
    session.player_mut()?.send(command)
}

fn play(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.player_mut()?;
    let start = match Args::new(params).value("from") {
        None => None,
        Some(Value::String(s)) if s == "marker" => None,
        Some(Value::String(s)) if s == "clip" => Some(clip_start(&session.project, params)?),
        Some(other) => return Err(format!("from must be \"marker\" or \"clip\", got {other}").into()),
    };
    let args = Args::new(params);
    if start.is_none() && (args.has("clip") || args.has("track") || args.has("index")) {
        return Err("clip, track and index go with from: \"clip\"".into());
    }
    // The marker moves first, so playback starts there; while playing, that is a jump.
    if let Some(beat) = start {
        send(session, LaunchCommand::SetPosition { beat })?;
    }
    send(session, LaunchCommand::Play)?;
    Ok(match start {
        Some(beat) => json!({ "transport": "playing", "start_beat": beat }),
        None => json!({ "transport": "playing" }),
    })
}

/// Where the arrangement clip `clip`, or `track` and `index`, names starts, in beats, as a play start marker.
fn clip_start(p: &Project, params: &Value) -> Result<f64, CommandError> {
    let (lane, index) = lane_and_index(p, params)?;
    let start = p.arrangement.lanes.get(lane).and_then(|l| l.clips.get(index)).ok_or("the clip is missing")?.start;
    if !(0.0..=MAX_START_BEAT).contains(&start) {
        return Err(format!("the clip starts at beat {start}, outside 0 … {MAX_START_BEAT}").into());
    }
    Ok(start)
}

fn stop(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let command = match Args::new(params).value("return") {
        None => LaunchCommand::Stop,
        Some(Value::String(s)) if s == "marker" => LaunchCommand::Stop,
        Some(Value::String(s)) if s == "here" => LaunchCommand::StopHere,
        Some(other) => return Err(format!("return must be \"marker\" or \"here\", got {other}").into()),
    };
    // Takes end where the transport stops (docs/spec/recording.md).
    session.end_takes_now();
    send(session, command)?;
    Ok(json!({ "transport": "stopped" }))
}

fn signature_text(ts: TimeSignature) -> String {
    format!("{}/{}", ts.numerator, ts.denominator)
}

fn set_quantization(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let text = Args::new(params).raw_str("value").ok_or("value must be a string such as \"1 bar\"")?;
    let quantization = parse_quantization(text)?;
    session.set_quantization(quantization)?;
    Ok(json!({ "quantization": text.trim() }))
}

fn undo(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    if session.undo()? { Ok(json!({ "undone": true })) } else { Err("nothing to undo".into()) }
}

pub(crate) use crate::portable::to_db;

include!("shared_commands.rs");
