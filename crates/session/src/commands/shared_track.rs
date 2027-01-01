// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

fn set_volume(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let db = Args::new(params).f64_or_neg_infinity("db")?;
    if db > MAX_VOLUME_DB {
        return Err(format!("db must be at most +{MAX_VOLUME_DB}, got {db}").into());
    }
    let channels = channel_ids(&session.project, params)?;
    let gain = gain_of_db(db);
    let mut off = false;
    for (_, id) in &channels {
        if let Some(channel) = session.project.channel_mut(*id) {
            off |= crate::portable::set_gain(channel, gain);
        }
    }
    // A fader move, nothing else: a playing engine takes it as a message where it can (a lane
    // turned off changes more than the volume). Tracks not heard (muted, outside a solo) play
    // nothing it changes.
    if !off && channels.iter().all(|(track, _)| !suhina_engine::track_heard(&session.project, *track)) {
        session.sync.unheard = true;
    } else if !off {
        session.sync.mixer_edits = channels
            .iter()
            .map(|(track, _)| crate::ParamEdit {
                track: *track,
                device: suhina_engine::MIXER_VOLUME,
                param: 0,
                value: gain,
                key: 0,
            })
            .collect();
    }
    Ok(with_override(json!({ "tracks": track_ids(&channels), "volume_db": vec![to_db(gain); channels.len()] }), off))
}

fn set_pan(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let pan = Args::new(params).f64("pan")?;
    if !(-1.0..=1.0).contains(&pan) {
        return Err(format!("pan must be between -1 and 1, got {pan}").into());
    }
    let channels = channel_ids(&session.project, params)?;
    let mut off = false;
    for (_, id) in &channels {
        if let Some(channel) = session.project.channel_mut(*id) {
            channel.pan = pan;
            off |=
                crate::automation::override_lane(&mut channel.automation, |l| l.param == suhina_model::automation::PAN);
        }
    }
    // A pan knob's turn, nothing else: a playing engine takes it as a message where it can.
    if !off && channels.iter().all(|(track, _)| !suhina_engine::track_heard(&session.project, *track)) {
        session.sync.unheard = true;
    } else if !off {
        session.sync.mixer_edits = channels
            .iter()
            .map(|(track, _)| crate::ParamEdit {
                track: *track,
                device: suhina_engine::MIXER_PAN,
                param: 0,
                value: pan,
                key: 0,
            })
            .collect();
    }
    Ok(with_override(json!({ "tracks": track_ids(&channels), "pan": vec![pan; channels.len()] }), off))
}

fn set_mute(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let mute = Args::new(params).bool("mute")?;
    let channels = channel_ids(&session.project, params)?;
    let mut off = false;
    for (_, id) in &channels {
        if let Some(channel) = session.project.channel_mut(*id) {
            channel.mute = mute;
            off |= crate::automation::override_lane(&mut channel.automation, |l| {
                l.param == suhina_model::automation::MUTE
            });
        }
    }
    Ok(with_override(json!({ "tracks": track_ids(&channels), "mute": mute }), off))
}

/// The mixer channel of every track `params.tracks` names, in that order, checked.
fn channel_ids(p: &Project, params: &Value) -> Result<Vec<(TrackId, ChannelId)>, CommandError> {
    let mut out = Vec::new();
    for track in track_list(p, params)? {
        let found = p.track(track).ok_or("the track is missing")?;
        // Presentation folders can be part of a multi-selection, but have no mixer
        // control of their own. The selected audio tracks still receive the command.
        if found.is_folder() {
            continue;
        }
        let channel = found.channel.ok_or_else(|| format!("track {:?} has no mixer channel", found.name))?;
        out.push((track, channel));
    }
    Ok(out)
}

/// The track ids of [`channel_ids`], for a command's result.
fn track_ids(channels: &[(TrackId, ChannelId)]) -> Vec<u32> {
    channels.iter().map(|(track, _)| track.0).collect()
}

fn ungroup_track(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let group = track_id(&session.project, params)?;
    let sources = source_ancestors(&session.project, &[group]);
    let mut removal = lifecycle::Removal::new(params)?;
    removal.check(&session.project, group);
    let result = ungroup(session, params)?;
    removal.cleanup(session, &sources)?;
    removal.finish()?;
    Ok(result)
}

fn ungroup(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p = &mut session.project;
    let group = track_id(p, params)?;
    if p.track(group).is_some_and(|t| t.is_folder()) {
        let parent = p.track(group).and_then(|t| t.parent);
        for track in p.tracks.iter_mut().filter(|t| t.parent == Some(group)) {
            track.parent = parent;
        }
        p.tracks.retain(|t| t.id != group);
        return Ok(json!({ "ungrouped": group.0 }));
    }
    let channel = channel_id_of(p, group).and_then(|id| p.channel(id));
    let Some(channel) = channel.filter(|c| c.role == ChannelRole::Submix) else {
        return Err("only a group track can be ungrouped".into());
    };
    let (group_channel, output) = (channel.id, channel.output);
    let parent = p.track(group).and_then(|t| t.parent);
    for track in p.tracks.iter_mut().filter(|t| t.parent == Some(group)) {
        track.parent = parent;
    }
    for c in p.channels.iter_mut().filter(|c| c.output == Some(group_channel)) {
        c.output = output;
    }
    remove_track(p, group, group_channel);
    Ok(json!({ "ungrouped": group.0 }))
}

/// Moves a track, with everything inside it, into a group or to the top level: it becomes the
/// group's track at `index` among the group's own tracks, and its channel plays into the group.
fn set_group(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = track_id(&session.project, params)?;
    let sources = source_ancestors(&session.project, &[track]);
    let mut removal = lifecycle::Removal::new(params)?;
    let mut result = set_group_with_routing(session, params, true)?;
    removal.cleanup(session, &sources)?;
    removal.finish()?;
    result["position"] = json!(session.project.tracks.iter().position(|t| t.id == track));
    Ok(result)
}

/// Only containers that held a moving root before this edit, deepest first. An unrelated
/// empty folder is not a cleanup candidate, and a moved container keeps its own subtree.
fn source_ancestors(project: &Project, roots: &[TrackId]) -> Vec<TrackId> {
    let mut sources = Vec::new();
    for &root in roots {
        for ancestor in project.ancestors(root) {
            if !sources.contains(&ancestor) {
                sources.push(ancestor);
            }
        }
    }
    sources.sort_by_key(|&id| std::cmp::Reverse(project.group_depth(id).unwrap_or(0)));
    sources
}

fn set_group_with_routing(session: &mut Session, params: &Value, route: bool) -> Result<Value, CommandError> {
    let p = &mut session.project;
    let track = track_id(p, params)?;
    let role_of = |p: &Project, t: TrackId| channel_id_of(p, t).and_then(|id| p.channel(id)).map(|c| c.role);
    let group = match Args::new(params).value("group") {
        Some(Value::String(none)) if none.eq_ignore_ascii_case("none") => None,
        Some(_) => Some(track_at(p, params, "group")?),
        None => return Err("group must be a group track or \"none\"".into()),
    };
    let index = match Args::new(params).value("index") {
        None => None,
        Some(v) => Some(v.as_u64().ok_or("index must be a whole number from 0")?),
    };
    let family = p.with_descendants(track);
    let presentation_only = group.is_some_and(|id| p.track(id).is_some_and(|t| t.is_folder()))
        || (group.is_none()
            && p.track(track).and_then(|t| t.parent).and_then(|id| p.track(id)).is_some_and(|t| t.is_folder()));
    if role_of(p, track) == Some(ChannelRole::Master)
        || (role_of(p, track) == Some(ChannelRole::Effect) && !presentation_only)
    {
        return Err("a return track can only move into or out of a presentation folder".into());
    }
    let output = match group {
        None => None,
        Some(g) => {
            let name = p.track(g).map(|t| t.name.clone()).unwrap_or_default();
            if role_of(p, g) != Some(ChannelRole::Submix) && !p.track(g).is_some_and(|t| t.is_folder()) {
                return Err(format!("{name:?} is not a group track").into());
            }
            if family.contains(&g) {
                return Err(format!("{name:?} is inside the track being moved, or is that track").into());
            }
            let depth = p.group_depth(g).unwrap_or(0) + 1 + p.nesting_below(track);
            if depth > MAX_GROUP_DEPTH {
                return Err(format!(
                    "groups nest at most {MAX_GROUP_DEPTH} deep; moving into {name:?} would go deeper"
                )
                .into());
            }
            channel_id_of(p, g)
        }
    };

    let block: Vec<Track> = p.tracks.iter().filter(|t| family.contains(&t.id)).cloned().collect();
    p.tracks.retain(|t| !family.contains(&t.id));
    // The group's own tracks, top-level returns aside, and where the block goes among them.
    let is_return =
        |p: &Project, t: &Track| t.channel.and_then(|id| p.channel(id)).is_some_and(|c| c.role == ChannelRole::Effect);
    let siblings: Vec<TrackId> =
        p.tracks.iter().filter(|t| t.parent == group && !is_return(p, t)).map(|t| t.id).collect();
    let index = index.map_or(siblings.len(), |i| usize::try_from(i).unwrap_or(usize::MAX).min(siblings.len()));
    let position_of = |p: &Project, id: TrackId| p.tracks.iter().position(|t| t.id == id);
    let at = match (siblings.get(index), index.checked_sub(1).and_then(|i| siblings.get(i)), group) {
        (Some(&next), _, _) => position_of(p, next),
        // After the last sibling and everything inside it.
        (None, Some(&last), _) => p.with_descendants(last).last().and_then(|&t| position_of(p, t)).map(|i| i + 1),
        (None, None, Some(g)) => position_of(p, g).map(|i| i + 1),
        (None, None, None) => None,
    }
    .unwrap_or(p.tracks.len())
    .min(p.tracks.len());
    p.tracks.splice(at..at, block);
    if let Some(t) = p.track_mut(track) {
        t.parent = group;
    }
    if route
        && !presentation_only
        && let Some(channel) = channel_id_of(p, track)
        && let Some(c) = p.channel_mut(channel)
    {
        c.output = output;
    }
    Ok(json!({ "track": track.0, "group": group.map(|g| g.0), "position": at }))
}

fn set_solo(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let solo = Args::new(params).bool("solo")?;
    let exclusive = match Args::new(params).value("exclusive") {
        None => false,
        Some(v) => v.as_bool().ok_or("exclusive must be true or false")?,
    };
    let channels = channel_ids(&session.project, params)?;
    let ids: Vec<ChannelId> = channels.iter().map(|(_, id)| *id).collect();
    for channel in &mut session.project.channels {
        if ids.contains(&channel.id) {
            channel.solo = solo;
        } else if exclusive {
            channel.solo = false;
        }
    }
    Ok(json!({ "tracks": track_ids(&channels), "solo": solo }))
}
