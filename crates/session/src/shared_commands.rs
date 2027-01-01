// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

/// The ids in `params.tracks`, each resolved like a track parameter.
pub(crate) fn track_list(p: &Project, params: &Value) -> Result<Vec<TrackId>, CommandError> {
    let list = Args::new(params)
        .value("tracks")
        .and_then(Value::as_array)
        .ok_or("tracks must be a list of track ids or names")?;
    let mut ids = Vec::new();
    for value in list {
        let id = track_at(p, &json!({ "track": value }), "track")?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Err("tracks must name at least one track".into());
    }
    Ok(ids)
}

fn channel_id_of(p: &Project, track: TrackId) -> Option<ChannelId> {
    p.channel_of_track(track).map(|c| c.id)
}

pub(crate) fn group_tracks(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p = &mut session.project;
    let members = track_list(p, params)?;
    let parents: Vec<Option<TrackId>> = members.iter().map(|id| p.track(*id).and_then(|t| t.parent)).collect();
    let parent = parents.first().copied().flatten();
    if parents.iter().any(|x| *x != parent) {
        return Err("the tracks to group must all be in the same group, or in none".into());
    }
    // The new group adds a level above every track it takes.
    let deepest = members.iter().map(|&m| p.group_depth(m).unwrap_or(0) + p.nesting_below(m)).max().unwrap_or(0);
    if deepest + 1 > MAX_GROUP_DEPTH {
        return Err(format!("groups nest at most {MAX_GROUP_DEPTH} deep; this grouping would go deeper").into());
    }
    let name = match Args::new(params).value("name") {
        None => "Group".to_string(),
        Some(v) => v.as_str().filter(|n| !n.trim().is_empty()).ok_or("name must be a text, not empty")?.to_string(),
    };
    let id = TrackId(p.tracks.iter().map(|t| t.id.0).max().unwrap_or(0) + 1);
    let channel_id = ChannelId(p.channels.iter().map(|c| c.id.0).max().unwrap_or(0) + 1);
    let output = parent.and_then(|t| channel_id_of(p, t));
    p.channels.push(Channel {
        id: channel_id,
        name: name.clone(),
        role: ChannelRole::Submix,
        volume: 1.0,
        pan: 0.0,
        mute: false,
        solo: false,
        cue: false,
        output,
        sends: Vec::new(),
        devices: Vec::new(),
        extensions: Default::default(),
        automation: Vec::new(),
    });
    // The group takes the place of its first track; its tracks (with theirs) follow it.
    let family: Vec<TrackId> = members.iter().flat_map(|m| p.with_descendants(*m)).collect();
    let first = p.tracks.iter().position(|t| family.contains(&t.id)).unwrap_or(p.tracks.len());
    let moved: Vec<Track> = p.tracks.iter().filter(|t| family.contains(&t.id)).cloned().collect();
    p.tracks.retain(|t| !family.contains(&t.id));
    let at = first.min(p.tracks.len());
    let group = Track {
        folder: false,
        crossfade_assign: Default::default(),
        frozen: false,
        id,
        name,
        color: None,
        content: Default::default(),
        channel: Some(channel_id),
        parent,
        midi_input: Default::default(),
        midi_output: Default::default(),
        audio_input: Default::default(),
        extensions: Default::default(),
    };
    p.tracks.splice(at..at, std::iter::once(group).chain(moved));
    for track in p.tracks.iter_mut().filter(|t| members.contains(&t.id)) {
        track.parent = Some(id);
    }
    let member_channels: Vec<ChannelId> = members.iter().filter_map(|m| channel_id_of(p, *m)).collect();
    for channel in p.channels.iter_mut().filter(|c| member_channels.contains(&c.id)) {
        channel.output = Some(channel_id);
    }
    Ok(json!({ "track": id.0 }))
}

/// Removes a track, its channel, its lanes and slots, and every reference to them.
pub(crate) fn remove_track(p: &mut Project, track: TrackId, channel: ChannelId) {
    p.tracks.retain(|t| t.id != track);
    // A MIDI output to the track goes with it, so a track added later under the same id is not
    // sent notes by accident (`docs/spec/midi-output.md`); undo brings both back.
    for t in &mut p.tracks {
        if t.midi_output.target == suhina_model::MidiTarget::Track(track) {
            t.midi_output.target = suhina_model::MidiTarget::Nothing;
        }
    }
    p.channels.retain(|c| c.id != channel);
    for c in &mut p.channels {
        if c.output == Some(channel) {
            c.output = None;
        }
        c.sends.retain(|s| s.target != channel);
        // A key that read the channel goes with it (`docs/spec/sidechain.md` › Commands).
        suhina_model::visit_devices_mut(&mut c.devices, &mut |d| d.inputs.retain(|i| i.source.channel() != channel));
    }
    p.arrangement.lanes.retain(|l| l.track != Some(track));
    p.arrangement.takes.retain(|t| t.track != track);
    p.launcher.columns.retain(|c| c.track != track);
    for content in &mut p.contents {
        content.lanes.retain(|l| l.target != Some(track));
    }
}

/// The arrangement clips `params.clips` names, each `{ "clip": id }` or (deprecated)
/// `{ "track": …, "index": n }` as `project.clips` lists them: at least one, without duplicates,
/// every one of them there.
pub(crate) fn clip_list(p: &Project, params: &Value) -> Result<Vec<(TrackId, usize)>, CommandError> {
    let list =
        Args::new(params).value("clips").and_then(Value::as_array).ok_or("clips must be a list of {track, index}")?;
    let mut out: Vec<(TrackId, usize)> = Vec::new();
    for entry in list {
        if let Some(value) = entry.get("clip") {
            if entry.get("track").is_some() || entry.get("index").is_some() {
                return Err("each clip in clips is { \"clip\": id }, or { \"track\", \"index\" }, not both".into());
            }
            let id = clip_param(p, value)?;
            match clip_track(p, id)? {
                (track, ClipPlace::Lane { index, .. }) if !out.contains(&(track, index)) => out.push((track, index)),
                (_, ClipPlace::Lane { .. }) => {}
                (_, ClipPlace::Slot { .. }) => {
                    return Err(format!("clip {id} is in a clip slot; clips names arrangement clips").into());
                }
            }
            continue;
        }
        let track = track_at(p, entry, "track")?;
        let index = entry.get("index").and_then(Value::as_u64).ok_or("each clip needs an index from project.clips")?;
        let lane = p
            .arrangement
            .lanes
            .iter()
            .position(|l| l.track == Some(track))
            .ok_or("the track has no arrangement lane")?;
        let count = p.arrangement.lanes.get(lane).map_or(0, |l| l.clips.len());
        let index = usize::try_from(index)
            .ok()
            .filter(|i| *i < count)
            .ok_or_else(|| format!("clip index {index} does not exist; the track has {count} arrangement clips"))?;
        if !out.contains(&(track, index)) {
            out.push((track, index));
        }
    }
    if out.is_empty() {
        return Err("clips must name at least one clip".into());
    }
    Ok(out)
}

/// The lane and index of the arrangement clip `params` names: by `clip`, or by `track` with
/// `index`, checked.
pub(crate) fn lane_and_index(p: &Project, params: &Value) -> Result<(usize, usize), CommandError> {
    if let Some((_, lane, index)) = named_arrangement_clip(p, params)? {
        return Ok((lane, index));
    }
    let track = track_id(p, params)?;
    let index = Args::new(params)
        .value("index")
        .and_then(Value::as_u64)
        .ok_or("index must be a whole number from project.clips")?;
    let lane =
        p.arrangement.lanes.iter().position(|l| l.track == Some(track)).ok_or("the track has no arrangement lane")?;
    let count = p.arrangement.lanes.get(lane).map_or(0, |l| l.clips.len());
    let index = usize::try_from(index)
        .ok()
        .filter(|i| *i < count)
        .ok_or_else(|| format!("clip index {index} does not exist; the track has {count} arrangement clips"))?;
    Ok((lane, index))
}

/// An id no clip content of `p` has yet.
pub(crate) fn new_content_id(p: &Project) -> Result<suhina_model::ContentId, CommandError> {
    let id = p.contents.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many clips")?;
    Ok(suhina_model::ContentId(id))
}

/// Clears `[from, to)` on a lane for a clip placed there (docs/spec/arrangement-editing.md):
/// clips entirely inside are removed, clips reaching in are shortened, and a clip around it is
/// split in two, the second part continuing its content from where it was. A split clip's
/// first part keeps its fade-in and the second its fade-out; fades are fitted to what is left.
/// The first part keeps the clip's id; the second is a new clip and gets an id when the command
/// is done ([`Project::assign_ids`]).
pub(crate) fn make_room(p: &Project, clips: &mut Vec<Clip>, from: f64, to: f64) {
    let mut kept = Vec::with_capacity(clips.len() + 1);
    for clip in clips.drain(..) {
        let (start, end) = (clip.start, clip.start + clip.length);
        if end <= from || start >= to {
            kept.push(clip);
            continue;
        }
        let split = start < from && end > to;
        if start < from {
            let mut first = Clip { length: from - start, ..clip.clone() };
            if split {
                first.fade_out = 0.0;
            }
            first.fit_fades();
            kept.push(first);
        }
        if end > to {
            let offset = content_at(&clip, to - start, crate::editing::content_rate(p, &clip));
            let mut second = Clip { start: to, length: end - to, offset, ..clip };
            if start < from {
                second.id = suhina_model::ClipId::NONE;
            }
            if split {
                second.fade_in = 0.0;
            }
            second.fit_fades();
            kept.push(second);
        }
    }
    *clips = kept;
}

/// Where in its content a clip is `beats` after it starts, moving `rate` content beats per beat
/// and following its loop, as the engine plays it: a start marker at or past the loop end starts
/// at the loop start.
pub(crate) fn content_at(clip: &Clip, beats: f64, rate: f64) -> f64 {
    let loop_range = clip.loop_range.filter(|r| r.start.is_finite() && r.end.is_finite() && r.end > r.start);
    let from = match loop_range {
        Some(r) if clip.offset >= r.end => r.start,
        _ => clip.offset,
    };
    let at = from + beats * rate;
    match loop_range {
        Some(r) if at >= r.end => r.start + (at - r.end).rem_euclid(r.end - r.start),
        _ => at,
    }
}

/// Parses a launch quantisation: "none", "1 bar", "2 bars", "1/4", "1/8T" and so on.
pub fn parse_quantization(text: &str) -> Result<Quantization, CommandError> {
    let normal = text.trim().to_ascii_lowercase();
    match normal.as_str() {
        "none" | "off" => return Ok(Quantization::None),
        "8 bars" => return Ok(Quantization::Bars(8)),
        "4 bars" => return Ok(Quantization::Bars(4)),
        "2 bars" => return Ok(Quantization::Bars(2)),
        "1 bar" => return Ok(Quantization::Bars(1)),
        _ => {}
    }
    let (value, triplet) = match normal.strip_suffix('t') {
        Some(value) => (value, true),
        None => (normal.as_str(), false),
    };
    let beats = match (value, triplet) {
        ("1/2", _) => 2.0,
        ("1/4", _) => 1.0,
        ("1/8", _) => 0.5,
        ("1/16", _) => 0.25,
        ("1/32", false) => 0.125,
        _ => {
            return Err(format!(
                "unknown quantisation {text:?}; use none, 8 bars, 4 bars, 2 bars, 1 bar, 1/2, 1/2T, 1/4, 1/4T, 1/8, \
                 1/8T, 1/16, 1/16T or 1/32"
            )
            .into());
        }
    };
    Ok(Quantization::Beats(if triplet { beats * 2.0 / 3.0 } else { beats }))
}

/// The launcher column of `params.track`.
pub(crate) fn column_index(p: &Project, params: &Value) -> Result<usize, CommandError> {
    let track = track_id(p, params)?;
    p.launcher
        .columns
        .iter()
        .position(|c| c.track == track)
        .ok_or_else(|| format!("track {} has no clip slots", track_name(p, track)).into())
}

/// The scene index `params.scene` names, counted from 0: its number, or `{"id": n}` (#1156).
pub(crate) fn scene_index(p: &Project, params: &Value) -> Result<usize, CommandError> {
    let count = p.launcher.scenes.len();
    let index = opt_scene_at(p, params, "scene")?.ok_or("scene must be a whole number from 0, or {\"id\": n}")?;
    (index < count)
        .then_some(index)
        .ok_or_else(|| format!("scene {index} does not exist; the project has {count} scenes").into())
}

/// The scene `params[key]` names, counted from 0, or `None` when it is left out: a number, which
/// is not checked against the scenes (a command that makes scenes may take one past the end), or
/// `{"id": n}` with a scene's id, found where the scene is now (#1156), which must exist.
pub(crate) fn opt_scene_at(p: &Project, params: &Value, key: &str) -> Result<Option<usize>, CommandError> {
    let Some(value) = Args::new(params).value(key) else { return Ok(None) };
    if let Some(id) = value.get("id") {
        let id = id
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| format!("{key}'s id must be a whole number"))?;
        return p
            .launcher
            .scenes
            .iter()
            .position(|s| s.id.is_some() && s.id.0 == id)
            .map(Some)
            .ok_or_else(|| format!("no scene has id {id}").into());
    }
    value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .map(Some)
        .ok_or_else(|| format!("{key} must be a whole number from 0, or {{\"id\": n}}").into())
}

/// The id of the scene at `index`, for results that report a scene beside its number (#1156);
/// `null` past the end, and for a scene with no id (a project whose ids ran out), since `{"id": 0}`
/// names no scene.
pub(crate) fn scene_id(p: &Project, index: usize) -> Value {
    p.launcher.scenes.get(index).map_or(Value::Null, |s| scene_id_value(s.id))
}

/// A scene's id as a result reports it: `null` when it has none.
pub(crate) fn scene_id_value(id: SceneId) -> Value {
    if id.is_some() { json!(id.0) } else { Value::Null }
}

/// Resolves `params.track`: a track id (number) or a name. Names match exactly first, then
/// ignoring case, and must be unambiguous.
pub(crate) fn track_id(p: &Project, params: &Value) -> Result<TrackId, CommandError> {
    track_at(p, params, "track")
}

/// Like [`track_id`], for the commands that act on a channel's devices and lanes: `"main"` (where
/// no track is named so) or [`TrackId::MAIN`]'s number names the main channel, which has no
/// track of its own (#687). Commands that change tracks themselves use [`track_id`], which never
/// gives it.
pub(crate) fn track_or_main_id(p: &Project, params: &Value) -> Result<TrackId, CommandError> {
    track_or_main_at(p, params, "track")
}

/// [`track_or_main_id`] for `params[key]`.
pub(crate) fn track_or_main_at(p: &Project, params: &Value, key: &str) -> Result<TrackId, CommandError> {
    crate::portable::resolve_track_or_main(p, Args::new(params).value(key), key).map_err(Into::into)
}

/// Resolves the track id or name in `params[key]`.
pub(crate) fn track_at(p: &Project, params: &Value, key: &str) -> Result<TrackId, CommandError> {
    crate::portable::resolve_track(p, Args::new(params).value(key), key).map_err(Into::into)
}

pub(crate) fn channel_param<'a>(session: &'a mut Session, params: &Value) -> Result<&'a mut Channel, CommandError> {
    let track = track_id(&session.project, params)?;
    session.project.channel_of_track_mut(track).ok_or_else(|| "the track has no mixer channel".into())
}

/// [`channel_param`] for the commands on a channel's devices and lanes, which reach the main
/// channel too ([`track_or_main_id`], #687).
pub(crate) fn device_channel<'a>(session: &'a mut Session, params: &Value) -> Result<&'a mut Channel, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    session.project.channel_of_track_mut(track).ok_or_else(|| "the track has no mixer channel".into())
}

/// The read-only form of [`device_channel`], for the `Read` commands that do not edit.
pub(crate) fn device_channel_read<'a>(session: &'a Session, params: &Value) -> Result<&'a Channel, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    session.project.channel_of_track(track).ok_or_else(|| "the track has no mixer channel".into())
}

fn channel_of<'a>(p: &'a Project, track: &Track) -> Option<&'a Channel> {
    let id = track.channel?;
    p.channel(id)
}

/// The clip id or name in `value`: an id from `project.clips` or `project.launcher`, or a name
/// (its content's) that only one clip has.
pub(crate) fn clip_param(p: &Project, value: &Value) -> Result<ClipId, CommandError> {
    match value {
        Value::Number(n) => {
            let id = n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("a clip id is a whole number")?;
            let id = ClipId(id);
            p.clip_place(id)
                .map(|_| id)
                .ok_or_else(|| format!("clip {id} does not exist; project.clips lists them").into())
        }
        Value::String(name) => {
            let named = |exact: bool| -> Vec<ClipId> {
                let content_named = |c: &Clip| {
                    p.content(c.content)
                        .is_some_and(|c| if exact { c.name == *name } else { c.name.eq_ignore_ascii_case(name) })
                };
                p.all_clips().filter(|c| content_named(c)).map(|c| c.id).collect()
            };
            let exact = named(true);
            let matches = if exact.is_empty() { named(false) } else { exact };
            match matches.as_slice() {
                [id] => Ok(*id),
                [] => Err(format!("no clip is named {name:?}; project.clips lists them").into()),
                ids => {
                    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
                    Err(format!("several clips are named {name:?} (ids {}); use the clip id", ids.join(", ")).into())
                }
            }
        }
        _ => Err("clip must be a clip id or name".into()),
    }
}

/// The track a clip plays on and where the clip is.
fn clip_track(p: &Project, id: ClipId) -> Result<(TrackId, ClipPlace), CommandError> {
    let place = p.clip_place(id).ok_or_else(|| format!("clip {id} does not exist"))?;
    let track = match place {
        ClipPlace::Lane { lane, .. } => p.arrangement.lanes.get(lane).and_then(|l| l.track),
        ClipPlace::Slot { column, .. } => p.launcher.columns.get(column).map(|c| c.track),
    };
    let track = track.ok_or_else(|| format!("clip {id} is on a lane that belongs to no track"))?;
    Ok((track, place))
}

/// The clip `params.clip` names (its id, or a name only one clip has), found where it is now,
/// so it is the same clip whatever earlier edits moved (ADR 0025). `None` when `params` gives no
/// `clip`: the command then reads the positional form, `track` with `scene` (a clip slot, a place
/// in the launcher's grid that stays) or `track` with `index` (an arrangement clip, deprecated:
/// ADR 0025 › 4).
///
/// Every reader of a command's clip starts here ([`lane_and_index`], [`clip_list`],
/// `notes::locate` and the commands that read their clip themselves), so a clip named by id is
/// read once, where the command reads its parameters (#1157).
pub(crate) fn named_clip(p: &Project, params: &Value) -> Result<Option<NamedClip>, CommandError> {
    let args = Args::new(params);
    let Some(value) = args.value("clip") else { return Ok(None) };
    for key in ["index", "scene", "clips"] {
        if args.has(key) {
            return Err(format!("give clip or {key}, not both").into());
        }
    }
    let id = clip_param(p, value)?;
    let (track, place) = clip_track(p, id)?;
    if args.has("track") && track_id(p, params)? != track {
        return Err(format!("clip {id} is not on that track").into());
    }
    let at = match place {
        ClipPlace::Lane { lane, index } => crate::notes::ClipAt::Arrangement(lane, index),
        ClipPlace::Slot { column, slot } => crate::notes::ClipAt::Slot(column, slot),
    };
    Ok(Some(NamedClip { id, track, at }))
}

/// The arrangement clip `params.clip` names: its track, lane and index. `None` when `params`
/// gives no `clip`; an error when the clip is in a clip slot.
pub(crate) fn named_arrangement_clip(
    p: &Project,
    params: &Value,
) -> Result<Option<(TrackId, usize, usize)>, CommandError> {
    match named_clip(p, params)? {
        None => Ok(None),
        Some(NamedClip { track, at: crate::notes::ClipAt::Arrangement(lane, index), .. }) => {
            Ok(Some((track, lane, index)))
        }
        Some(NamedClip { id, .. }) => {
            Err(format!("clip {id} is in a clip slot; this command takes arrangement clips").into())
        }
    }
}

fn track_name(p: &Project, track: TrackId) -> String {
    p.track(track).map_or_else(|| track.0.to_string(), |_| p.shown_track_name(track))
}

/// Where a clip an edit command names is: on the arrangement (`index`) or in a launcher slot
/// (`scene`).
#[derive(Debug, Clone, Copy)]
enum ClipAt {
    Arrangement { lane: usize, index: usize },
    Slot { column: usize, scene: usize },
}

impl ClipAt {
    fn get(self, p: &Project) -> Option<&Clip> {
        match self {
            Self::Arrangement { lane, index } => p.arrangement.lanes.get(lane)?.clips.get(index),
            Self::Slot { column, scene } => p.launcher.columns.get(column)?.slots.get(scene)?.clip.as_ref(),
        }
    }

    fn get_mut(self, p: &mut Project) -> Option<&mut Clip> {
        match self {
            Self::Arrangement { lane, index } => p.arrangement.lanes.get_mut(lane)?.clips.get_mut(index),
            Self::Slot { column, scene } => p.launcher.columns.get_mut(column)?.slots.get_mut(scene)?.clip.as_mut(),
        }
    }
}

/// A clip a command names by its id, and where it is now: its track, and its place as the
/// positional form gives it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NamedClip {
    pub(crate) id: ClipId,
    pub(crate) track: TrackId,
    pub(crate) at: crate::notes::ClipAt,
}
