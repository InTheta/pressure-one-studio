// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

/// The arrangement lane of `track`, made (with an id of its own) when it has none.
fn lane_of(p: &mut Project, track: TrackId) -> Result<usize, CommandError> {
    if let Some(lane) = p.arrangement.lanes.iter().position(|l| l.track == Some(track)) {
        return Ok(lane);
    }
    let name = p.shown_track_name(track);
    let id = p.new_lane_id()?;
    p.arrangement.lanes.push(ArrangementLane { id, name, track: Some(track), clips: Vec::new() });
    Ok(p.arrangement.lanes.len() - 1)
}

/// What edits a clip about to move (ADR 0033 step 6): the key and device of the plug-in on its
/// track, its content and its audio (the pool key); `None` for a clip no plug-in edits.
type Edited = Option<(u64, usize, suhina_model::ContentId, String)>;

/// `clip.moveMany {clips, beats, toTrack?, tracksBy?, toNewTrack?, stack?}`: moves several
/// arrangement clips by the same number of beats at once, so none replaces another on the way;
/// `toTrack` takes them to another track when they are all on one, `tracksBy` takes each that
/// many tracks down (up when negative) from its own, and `toNewTrack` to a new track after the
/// last, of the clips' kind, made in the same step.
pub(crate) fn move_clips(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let chosen = clip_list(&session.project, params)?;
    let beats = Args::new(params).f64("beats")?;
    let stack = Args::new(params).flag("stack")?;
    let copy = Args::new(params).flag("copy")?;
    let by = match Args::new(params).value("tracksBy") {
        None => None,
        Some(v) => Some(v.as_i64().ok_or("tracksBy must be a whole number of tracks")?),
    };
    let new_track = Args::new(params).flag("toNewTrack")?;
    // A clip a plug-in edits (ADR 0033), going to another track: its edits go along, the
    // plug-in added there when it has none (`keep`), or it starts there without them (`new`).
    let keep_edits = match Args::new(params).value("araEdits") {
        None => false,
        Some(v) => match v.as_str() {
            Some("keep") => true,
            Some("new") => false,
            _ => return Err("araEdits must be keep or new".into()),
        },
    };
    // Each chosen clip's plug-in that edits it (its key and device), content and audio (the
    // pool key), before it moves.
    let edited: Vec<Edited> = chosen
        .iter()
        .map(|(track, index)| {
            if !keep_edits {
                return None;
            }
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track))?;
            let clip = lane.clips.get(*index)?;
            let device = session.project.clip_host_of(*track, clip)?;
            let key = crate::plugin_key_at(&session.project, *track, device)?;
            let content = session.project.content(clip.content)?;
            let source = content.lanes.iter().find_map(|l| match &l.data {
                suhina_model::LaneData::Audio(region) => Some(region.pool_key().into_owned()),
                suhina_model::LaneData::Notes(_) => None,
            })?;
            Some((key, device, clip.content, source))
        })
        .collect();
    if [Args::new(params).has("toTrack"), by.is_some(), new_track].iter().filter(|b| **b).count() > 1 {
        return Err("give one of toTrack, tracksBy and toNewTrack".into());
    }
    // Each clip's track after the move, by its own: the tracks that hold clips, in the order the
    // tracks are shown (a track added after another has its lane at the end of the lanes).
    let holders: Vec<TrackId> = session
        .project
        .tracks
        .iter()
        .filter(|t| t.content.notes || t.content.audio)
        .filter(|t| session.project.arrangement.lanes.iter().any(|l| l.track == Some(t.id)))
        .map(|t| t.id)
        .collect();
    let moved_by = |track: TrackId| -> Result<TrackId, CommandError> {
        let Some(by) = by else { return Ok(track) };
        let at = holders.iter().position(|t| *t == track).ok_or("the clip's track holds no clips")?;
        let to = i64::try_from(at).unwrap_or(i64::MAX).saturating_add(by);
        usize::try_from(to)
            .ok()
            .and_then(|to| holders.get(to).copied())
            .ok_or_else(|| "there is no track that far".into())
    };
    for (track, _) in &chosen {
        moved_by(*track)?;
    }
    let to = if new_track {
        // The clips' kind: audio clips make an audio track, MIDI clips a MIDI track.
        let audio = chosen.iter().any(|(track, index)| {
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track));
            let clip = lane.and_then(|l| l.clips.get(*index));
            clip.and_then(|c| session.project.content(c.content))
                .is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, suhina_model::LaneData::Audio(_))))
        });
        let added = crate::files::add_track(session, &json!({ "kind": if audio { "audio" } else { "midi" } }))?;
        let id = added["track"].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("the new track has no id")?;
        Some(TrackId(id))
    } else {
        match Args::new(params).value("toTrack") {
            Some(v) if !v.is_null() => Some(track_at(&session.project, params, "toTrack")?),
            _ => None,
        }
    };
    let keep = match Args::new(params).value("color") {
        None => None,
        Some(_) => crate::clip_color::parse_color(params, "color")?,
    };
    if to.is_some() && !new_track && chosen.iter().any(|(track, _)| *track != chosen[0].0) {
        return Err("toTrack moves clips of one track; these are on several".into());
    }
    // An empty track of the other kind takes the clips' kind (#945).
    if let Some(target) = to.filter(|t| !new_track && chosen.iter().all(|(track, _)| track != t))
        && let Some(content) = chosen.first().and_then(|(track, index)| {
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track));
            lane.and_then(|l| l.clips.get(*index)).map(|c| c.content)
        })
    {
        crate::track_kind::fit_empty_for(session, target, content)?;
    }
    // The automation under each clip, taken along (#916): from where it was (left there for a
    // copy) to where the clip lands.
    let carried: Vec<(TrackId, f64, f64, Vec<crate::automation_range::Under>)> = chosen
        .iter()
        .filter_map(|(track, index)| {
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track))?;
            let clip = lane.clips.get(*index)?;
            let end = clip.start + clip.length;
            Some((*track, clip.start, end, crate::automation_range::under(session, *track, clip.start, end)))
        })
        .collect();
    // The hosts each chosen clip reads (its live owner and its printed stages), with their kinds,
    // so a clip moved with its edits names the destination track's hosts.
    let host_sets: Vec<Vec<(suhina_model::DeviceId, String, suhina_model::DeviceKind)>> = chosen
        .iter()
        .map(|(track, index)| {
            let p = &session.project;
            let clip =
                p.arrangement.lanes.iter().find(|l| l.track == Some(*track)).and_then(|l| l.clips.get(*index)).cloned();
            clip.map_or_else(Vec::new, |clip| crate::ara::host_devices(p, &[clip]))
        })
        .collect();
    let p = &mut session.project;
    // Taken out first, the highest index of each lane first so the others keep theirs.
    let mut taken: Vec<(TrackId, Clip)> = Vec::with_capacity(chosen.len());
    // Where each taken clip came from and what edited it there, in the same order, and the plug-in
    // it played through.
    let mut came: Vec<(TrackId, Edited)> = Vec::new();
    let mut kinds: Vec<Vec<(suhina_model::DeviceId, String, suhina_model::DeviceKind)>> = Vec::new();
    let mut order = chosen.clone();
    order.sort_by_key(|c| std::cmp::Reverse(c.1));
    for (track, index) in order {
        let at = chosen.iter().position(|c| *c == (track, index));
        came.push((track, at.and_then(|at| edited.get(at).cloned().flatten())));
        kinds.push(at.and_then(|at| host_sets.get(at).cloned()).unwrap_or_default());
        let lane = p.arrangement.lanes.iter_mut().find(|l| l.track == Some(track)).ok_or("the track has no lane")?;
        // Copied, the clip stays where it is; its copy plays a content of its own.
        let clip =
            if copy { lane.clips.get(index).cloned().ok_or("the clip is missing")? } else { lane.clips.remove(index) };
        if clip.start + beats < -1e-9 {
            return Err(format!("a clip would start at beat {}, before the start", clip.start + beats).into());
        }
        let mut clip = clip;
        let goes = to.unwrap_or(moved_by(track)?);
        if goes != track && clip.color.is_none() {
            clip.color = keep;
        }
        if goes != track && !keep_edits {
            crate::ara::strip_edits(&mut clip);
        }
        taken.push((goes, clip));
    }
    for (goes, clip) in &taken {
        {
            let target = p.track(*goes).ok_or("the target track is missing")?;
            let kinds = p.content(clip.content).map_or((false, false), |c| {
                (
                    c.lanes.iter().any(|l| matches!(l.data, suhina_model::LaneData::Notes(_))),
                    c.lanes.iter().any(|l| matches!(l.data, suhina_model::LaneData::Audio(_))),
                )
            });
            if (kinds.0 && !target.content.notes) || (kinds.1 && !target.content.audio) {
                return Err(format!("track {:?} cannot hold these clips", target.name).into());
            }
        }
    }
    // Parts of a comp take what their takes hold under them along (#1078).
    let mut take_spans: Vec<crate::take_carry::Span> = Vec::new();
    for ((goes, clip), (from, _)) in taken.iter().zip(&came) {
        take_spans.extend(crate::take_carry::span_of_part(p, *from, *goes, clip, beats));
    }
    if copy {
        for (_, clip) in &mut taken {
            // A part keeps playing its take's content, so it stays a part of that take; editing it
            // gives it a content of its own then (copy on write, ADR 0001).
            let mut map = std::collections::BTreeMap::new();
            let old_content = clip.content;
            if !take_spans.iter().any(|s| s.is_of(clip)) {
                let id = new_content_id(p)?;
                let content = p.content(clip.content).cloned().ok_or("the clip's content is missing")?;
                p.contents.push(ClipContent { id, linked: false, ..content });
                clip.content = id;
            }
            map.insert(old_content, clip.content);
            crate::ara::remap_stage_inputs(p, clip, &[], &mut map)?;
            // A copy is a new clip (ADR 0025); a moved clip keeps its id.
            clip.id = p.new_clip_id()?;
        }
    }
    let mut placed = Vec::with_capacity(taken.len());
    came.reverse();
    kinds.reverse();
    for (index, ((track, mut clip), hosts)) in taken.into_iter().rev().zip(kinds.iter()).enumerate() {
        clip.start = (clip.start + beats).max(0.0);
        if keep_edits && came.get(index).is_some_and(|(from_track, _)| *from_track != track) {
            crate::ara::remap_hosts(p, track, std::slice::from_mut(&mut clip), hosts)?;
        }
        let stack = stack && !p.takes_cover(track, clip.start, clip.start + clip.length);
        let lane = lane_of(p, track)?;
        let mut clips = std::mem::take(&mut p.arrangement.lanes[lane].clips);
        if !stack {
            make_room(p, &mut clips, clip.start, clip.start + clip.length);
        }
        clips.push(clip.clone());
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        p.arrangement.lanes[lane].clips = clips;
        placed.push((track, clip));
    }
    crate::take_carry::carry(p, &take_spans, copy);
    if !copy {
        for (track, start, end, lanes) in &carried {
            crate::automation_range::clear_under(session, *track, *start, *end, lanes)?;
        }
    }
    for (track, start, _, lanes) in &carried {
        let goes = to.unwrap_or(moved_by(*track)?);
        crate::automation_range::lay_under(session, goes, (start + beats).max(0.0), lanes, goes == *track)?;
    }
    // The edits of clips that left their plug-in's track go along (ADR 0033 step 6).
    let mut carried = 0;
    for ((track, clip), (from_track, origin)) in placed.iter().zip(&came) {
        let Some((key, device, content, source)) = origin else { continue };
        if *track == *from_track {
            continue;
        }
        add_editor_like(&mut session.project, *from_track, *device, *track)?;
        session.plugins.carry(
            *key,
            *track,
            (format!("content-{}", content.0), format!("content-{}", clip.content.0)),
            source.clone(),
            format!("clip-{}", clip.id.0),
        );
        carried += 1;
    }
    session.project.assign_ids()?;
    let p = &session.project;
    let clips: Vec<Value> = placed
        .iter()
        .filter_map(|(track, clip)| {
            let lane = p.arrangement.lanes.iter().find(|l| l.track == Some(*track))?;
            let index = lane.clips.iter().position(|c| c.id == clip.id)?;
            Some(json!({ "clip": clip.id.0, "track": track.0, "index": index, "start": clip.start }))
        })
        .collect();
    Ok(json!({ "clips": clips, "edits_carried": carried }))
}

/// Puts on `to`'s channel, after its existing clip hosts, the plug-in that edits clips on `from` (device `device`) as its
/// clip host, when `to` has no clip host of that plug-in yet: a clip moved there with its edits
/// kept is edited there by the same plug-in (ADR 0033 step 6). An insert of the same plug-in on
/// `to` is not one: a plug-in in a chain is an insert and edits no clip (ADR 0033, amendment). It
/// starts without the other's state; the edits come by the carry.
fn add_editor_like(
    p: &mut suhina_model::Project,
    from: TrackId,
    device: usize,
    to: TrackId,
) -> Result<(), CommandError> {
    let channel_of = |p: &suhina_model::Project, track: TrackId| p.track(track)?.channel;
    let source = channel_of(p, from)
        .and_then(|c| p.channel(c))
        .and_then(|c| c.devices.get(device))
        .map(|d| (d.name.clone(), d.kind.clone()))
        .ok_or("the plug-in that edits the clip is missing")?;
    let target = channel_of(p, to).ok_or("the track has no channel")?;
    let channel = p.channel_mut(target).ok_or("the track has no channel")?;
    if channel.devices.iter().any(|d| d.clip_host && d.kind == source.1) {
        return Ok(());
    }
    let mut host = suhina_model::Device::new(source.0, source.1);
    host.clip_host = true;
    let at = channel.devices.iter().take_while(|d| d.clip_host).count();
    channel.devices.insert(at, host);
    Ok(())
}
