// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

/// The clip `params` names: by `clip`, or an arrangement clip by `index`, or the clip in a
/// launcher slot by `scene`.
fn clip_at(p: &Project, params: &Value) -> Result<ClipAt, CommandError> {
    if let Some(named) = named_clip(p, params)? {
        return Ok(match named.at {
            crate::notes::ClipAt::Arrangement(lane, index) => ClipAt::Arrangement { lane, index },
            crate::notes::ClipAt::Slot(column, scene) => ClipAt::Slot { column, scene },
        });
    }
    match (Args::new(params).value("index"), Args::new(params).value("scene")) {
        (Some(_), Some(_)) => Err("give index or scene, not both".into()),
        (None, Some(_)) => {
            let (column, scene) = (column_index(p, params)?, scene_index(p, params)?);
            match p.launcher.columns.get(column).and_then(|c| c.slots.get(scene)) {
                Some(slot) if slot.clip.is_some() => Ok(ClipAt::Slot { column, scene }),
                _ => Err(format!("the slot of scene {} is empty", scene).into()),
            }
        }
        (Some(_), None) => lane_and_index(p, params).map(|(lane, index)| ClipAt::Arrangement { lane, index }),
        (None, None) => Err("give index (an arrangement clip) or scene (a launcher clip)".into()),
    }
}

fn set_clip_fades(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let length_of = |name: &str| -> Result<Option<f64>, CommandError> {
        match Args::new(params).value(name) {
            None => Ok(None),
            Some(_) => {
                let beats = Args::new(params).f64(name)?;
                if beats < 0.0 {
                    return Err(format!("{name} must be at least 0 beats, got {beats}").into());
                }
                Ok(Some(beats))
            }
        }
    };
    let shape_of = |name: &str| -> Result<Option<FadeShape>, CommandError> {
        match Args::new(params).value(name) {
            None => Ok(None),
            Some(Value::String(s)) => FadeShape::from_name(s).map(Some).ok_or_else(|| {
                let names: Vec<&str> = FadeShape::ALL.iter().map(|s| s.name()).collect();
                format!("{name} must be one of {}, got {s:?}", names.join(", ")).into()
            }),
            Some(_) => Err(format!("{name} must be a shape name").into()),
        }
    };
    let curve_of = |name: &str| -> Result<Option<f64>, CommandError> {
        match Args::new(params).value(name) {
            None => Ok(None),
            Some(_) => {
                let curve = Args::new(params).f64(name)?;
                if !(-1.0..=1.0).contains(&curve) {
                    return Err(format!("{name} must be from -1 to +1, got {curve}").into());
                }
                Ok(Some(curve))
            }
        }
    };
    let (fade_in, fade_out) = (length_of("in")?, length_of("out")?);
    let (in_shape, out_shape) = (shape_of("inShape")?, shape_of("outShape")?);
    let (in_curve, out_curve) = (curve_of("inCurve")?, curve_of("outCurve")?);
    if fade_in.is_none()
        && fade_out.is_none()
        && in_shape.is_none()
        && out_shape.is_none()
        && in_curve.is_none()
        && out_curve.is_none()
    {
        return Err("give in, out (beats), inShape, outShape, inCurve or outCurve".into());
    }
    let at = clip_at(&session.project, params)?;
    let p = &mut session.project;
    let clip = at.get(p).ok_or("the clip is missing")?;
    let audio = p.content(clip.content).is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))));
    if !audio {
        return Err("only an audio clip has fades".into());
    }
    let changed = Clip {
        fade_in: fade_in.unwrap_or(clip.fade_in),
        fade_out: fade_out.unwrap_or(clip.fade_out),
        fade_in_curve: FadeCurve {
            shape: in_shape.unwrap_or(clip.fade_in_curve.shape),
            curve: in_curve.unwrap_or(clip.fade_in_curve.curve),
        },
        fade_out_curve: FadeCurve {
            shape: out_shape.unwrap_or(clip.fade_out_curve.shape),
            curve: out_curve.unwrap_or(clip.fade_out_curve.curve),
        },
        ..clip.clone()
    };
    if !changed.fades_valid() {
        if !(changed.fade_in_curve.is_valid() && changed.fade_out_curve.is_valid()) {
            return Err("the clip's fade curves are outside -1 to +1; set inCurve and outCurve".into());
        }
        return Err(format!(
            "the fades ({} + {} beats) are longer than the clip ({} beats)",
            changed.fade_in, changed.fade_out, changed.length
        )
        .into());
    }
    let result = json!({
        "fade_in": changed.fade_in,
        "fade_out": changed.fade_out,
        "fade_in_shape": changed.fade_in_curve.shape.name(),
        "fade_in_curve": changed.fade_in_curve.curve,
        "fade_out_shape": changed.fade_out_curve.shape.name(),
        "fade_out_curve": changed.fade_out_curve.curve,
    });
    if let Some(target) = at.get_mut(p) {
        *target = changed;
    }
    Ok(result)
}

fn delete_clips(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    if Args::new(params).has("slots") {
        return super::slot_block::delete(session, params);
    }
    // A list of arrangement clips goes as one; otherwise a launcher slot's clip is named by
    // `scene`, an arrangement clip by `index`, the way the note commands name the clip they edit;
    // any one clip by `clip`.
    match named_clip(&session.project, params)?.map(|named| named.at) {
        Some(crate::notes::ClipAt::Arrangement(lane, index)) => {
            if let Some(lane) = session.project.arrangement.lanes.get_mut(lane) {
                lane.clips.remove(index);
            }
            return Ok(json!({ "deleted": index }));
        }
        Some(crate::notes::ClipAt::Slot(column, scene)) => {
            let slot = session
                .project
                .launcher
                .columns
                .get_mut(column)
                .and_then(|c| c.slots.get_mut(scene))
                .ok_or("the slot is missing")?;
            slot.clip = None;
            return Ok(json!({ "deleted": scene }));
        }
        None => {}
    }
    if Args::new(params).has("clips") {
        if ["track", "index", "scene"].iter().any(|k| Args::new(params).has(k)) {
            return Err("give clips, or track with index or scene, not both".into());
        }
        let clips = clip_list(&session.project, params)?;
        let deleted = remove_clips(&mut session.project, &clips);
        return Ok(json!({ "deleted": deleted }));
    }
    let whole = |key: &str| -> Result<Option<u64>, CommandError> {
        match Args::new(params).value(key) {
            None => Ok(None),
            Some(v) => v.as_u64().map(Some).ok_or_else(|| format!("{key} must be a whole number").into()),
        }
    };
    match (whole("index")?, Args::new(params).has("scene").then_some(())) {
        (Some(_), Some(())) => Err("give index or scene, not both".into()),
        (None, None) => Err("give clips, or track with index (an arrangement clip) or scene (a launcher clip)".into()),
        (Some(_), None) => {
            let (lane, index) = lane_and_index(&session.project, params)?;
            if let Some(lane) = session.project.arrangement.lanes.get_mut(lane) {
                lane.clips.remove(index);
            }
            Ok(json!({ "deleted": index }))
        }
        (None, Some(())) => {
            let column = column_index(session.project(), params)?;
            let s = scene_index(session.project(), params)?;
            let scene = s;
            let slot = session
                .project
                .launcher
                .columns
                .get_mut(column)
                .and_then(|c| c.slots.get_mut(s))
                .ok_or("the slot is missing")?;
            if slot.clip.is_none() {
                return Err(format!("the slot of scene {scene} is empty").into());
            }
            slot.clip = None;
            Ok(json!({ "deleted": scene }))
        }
    }
}

/// `clip.rename`: the clip's name is its content's, so clips that play the same content share
/// the new name (a pasted copy has a content of its own and keeps its name). An empty name
/// clears it, and the launcher's slots then show "clip".
fn rename_clip(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = match Args::new(params).value("name") {
        Some(Value::String(name)) => name.trim().to_string(),
        _ => return Err("name must be a text (empty clears it)".into()),
    };
    let (_, content, _) = crate::notes::locate(&session.project, params)?;
    let content =
        session.project.contents.iter_mut().find(|c| c.id == content).ok_or("the clip's content is missing")?;
    content.name.clone_from(&name);
    Ok(json!({ "name": name }))
}

/// Removes the clips named by `clips`, which must exist; returns how many went. Indices are read
/// against the project as it was, so a lane loses all its clips at once.
fn remove_clips(p: &mut Project, clips: &[(TrackId, usize)]) -> usize {
    let mut deleted = 0;
    for (track, indexes) in clips_by_track(clips) {
        let Some(lane) = p.arrangement.lanes.iter_mut().find(|l| l.track == Some(track)) else { continue };
        let before = lane.clips.len();
        let mut at = 0usize;
        lane.clips.retain(|_| {
            let keep = !indexes.contains(&at);
            at += 1;
            keep
        });
        deleted += before - lane.clips.len();
    }
    deleted
}

/// The clip indexes of `clips`, gathered by the track they are on.
fn clips_by_track(clips: &[(TrackId, usize)]) -> Vec<(TrackId, Vec<usize>)> {
    let mut out: Vec<(TrackId, Vec<usize>)> = Vec::new();
    for (track, index) in clips {
        match out.iter_mut().find(|(t, _)| t == track) {
            Some((_, list)) => list.push(*index),
            None => out.push((*track, vec![*index])),
        }
    }
    out
}

fn duplicate_clips(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let stack = match Args::new(params).value("stack") {
        None => false,
        Some(v) => v.as_bool().ok_or("stack must be true or false")?,
    };
    let linked = match Args::new(params).value("linked") {
        None => false,
        Some(v) => v.as_bool().ok_or("linked must be true or false")?,
    };
    let clips = clip_list(&session.project, params)?;
    // The clips go as one block, on every track at once: each copy keeps its place among the
    // others, moved by the span from the first start to the last end, so copies never land on the
    // clips they copy (one clip: right after it).
    let spans: Vec<(f64, f64)> = clips
        .iter()
        .filter_map(|(track, index)| {
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track))?;
            lane.clips.get(*index).map(|c| (c.start, c.start + c.length))
        })
        .collect();
    let first = spans.iter().map(|s| s.0).fold(f64::INFINITY, f64::min);
    let last = spans.iter().map(|s| s.1).fold(f64::NEG_INFINITY, f64::max);
    let shift = if last > first { last - first } else { 0.0 };
    // The automation under each clip, laid under its copy once the copies are placed.
    let carried: Vec<(TrackId, f64, Vec<crate::automation_range::Under>)> = clips
        .iter()
        .filter_map(|(track, index)| {
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track))?;
            let clip = lane.clips.get(*index)?;
            let end = clip.start + clip.length;
            Some((*track, clip.start + shift, crate::automation_range::under(session, *track, clip.start, end)))
        })
        .collect();
    let p = &mut session.project;
    let mut made: Vec<Value> = Vec::new();
    for (track, indexes) in clips_by_track(&clips) {
        // The copies, worked out before the lane changes under them.
        let copies: Vec<Clip> = match p.arrangement.lanes.iter().find(|l| l.track == Some(track)) {
            Some(lane) => indexes
                .iter()
                .filter_map(|i| lane.clips.get(*i))
                .map(|c| Clip { start: c.start + shift, ..c.clone() })
                .collect(),
            None => continue,
        };
        // Each copy is a new clip with an id of its own. A linked copy plays its clip's content and
        // links it; an independent copy of a linked clip gets a content of its own, so it is not
        // one of the linked copies (`docs/spec/arrangement-editing.md` › Linked copies).
        let mut copies = copies;
        for copy in &mut copies {
            copy.id = p.new_clip_id()?;
            let old_content = copy.content;
            if linked {
                if let Some(content) = p.contents.iter_mut().find(|c| c.id == copy.content) {
                    content.linked = true;
                }
            } else if p.content(copy.content).is_some_and(|c| c.linked) {
                let id = new_content_id(p)?;
                let content = p.content(copy.content).cloned().ok_or("the clip's content is missing")?;
                p.contents.push(suhina_model::ClipContent { id, linked: false, ..content });
                copy.content = id;
                let mut map = std::collections::BTreeMap::new();
                map.insert(old_content, id);
                crate::ara::remap_stage_inputs(p, copy, &[], &mut map)?;
            }
        }
        // A part of a take takes what the takes hold under it along (#1078).
        let take_spans: Vec<_> = copies
            .iter()
            .filter_map(|c| {
                let original = Clip { start: c.start - shift, ..c.clone() };
                crate::take_carry::span_of_part(p, track, track, &original, c.length)
            })
            .collect();
        let covered: Vec<bool> = copies.iter().map(|c| p.takes_cover(track, c.start, c.start + c.length)).collect();
        let Some(lane) = p.arrangement.lanes.iter().position(|l| l.track == Some(track)) else { continue };
        let mut clips = std::mem::take(&mut p.arrangement.lanes[lane].clips);
        for (copy, covered) in copies.into_iter().zip(covered) {
            if !stack || covered {
                make_room(p, &mut clips, copy.start, copy.start + copy.length);
            }
            let (copy_id, copy_start) = (copy.id, copy.start);
            clips.push(copy);
            clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            let index = clips.iter().position(|c| c.id == copy_id).unwrap_or_default();
            made.push(json!({ "clip": copy_id.0, "track": track.0, "index": index, "start": copy_start }));
        }
        p.arrangement.lanes[lane].clips = clips;
        crate::take_carry::carry(p, &take_spans, true);
    }
    for (track, at, lanes) in &carried {
        crate::automation_range::lay_under(session, *track, *at, lanes, true)?;
    }
    Ok(json!({ "clips": made }))
}

fn move_clip(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (track, index) = match named_arrangement_clip(&session.project, params)? {
        Some((track, _, index)) => (track, u64::try_from(index).map_err(|_| "the clip index is too large")?),
        None => (
            track_id(&session.project, params)?,
            Args::new(params)
                .value("index")
                .and_then(Value::as_u64)
                .ok_or("index must be a whole number from project.clips")?,
        ),
    };
    let start = Args::new(params).f64("start")?;
    if start < 0.0 {
        return Err(format!("start must be at least 0, got {start}").into());
    }
    let stack = match Args::new(params).value("stack") {
        None => false,
        Some(v) => v.as_bool().ok_or("stack must be true or false")?,
    };
    let to = match Args::new(params).value("toTrack") {
        Some(_) => track_at(&session.project, params, "toTrack")?,
        None => track,
    };
    let keep_edits = match Args::new(params).value("araEdits") {
        None => false,
        Some(v) => match v.as_str() {
            Some("keep") => true,
            Some("new") => false,
            _ => return Err("araEdits must be keep or new".into()),
        },
    };
    // The color the clip shows on its track, kept when it goes to another (`color`).
    let keep = match Args::new(params).value("color") {
        None => None,
        Some(_) => crate::clip_color::parse_color(params, "color")?,
    };
    // An empty track of the other kind takes the clip's (#945).
    if to != track
        && let Some(content) = session
            .project
            .arrangement
            .lanes
            .iter()
            .find(|l| l.track == Some(track))
            .and_then(|l| usize::try_from(index).ok().and_then(|i| l.clips.get(i)))
            .map(|c| c.content)
    {
        crate::track_kind::fit_empty_for(session, to, content)?;
    }
    // The automation under the clip, taken along (#916).
    let carried = session
        .project
        .arrangement
        .lanes
        .iter()
        .find(|l| l.track == Some(track))
        .and_then(|l| usize::try_from(index).ok().and_then(|i| l.clips.get(i)))
        .map(|c| (c.start, c.start + c.length))
        .map(|(from, end)| (from, end, crate::automation_range::under(session, track, from, end)));
    let from_lane = session
        .project
        .arrangement
        .lanes
        .iter()
        .position(|l| l.track == Some(track))
        .ok_or("the track has no arrangement lane")?;
    let count = session.project.arrangement.lanes.get(from_lane).map_or(0, |l| l.clips.len());
    let index = usize::try_from(index)
        .ok()
        .filter(|i| *i < count)
        .ok_or_else(|| format!("clip index {index} does not exist; the track has {count} arrangement clips"))?;
    if to != track {
        let clip = session
            .project
            .arrangement
            .lanes
            .get(from_lane)
            .and_then(|l| l.clips.get(index))
            .ok_or("the clip is missing")?;
        let kinds = session.project.content(clip.content).map_or((false, false), |c| {
            (
                c.lanes.iter().any(|l| matches!(l.data, LaneData::Notes(_))),
                c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))),
            )
        });
        let target = session.project.track(to).ok_or("the target track is missing")?;
        let fits = (!kinds.0 || target.content.notes) && (!kinds.1 || target.content.audio) && (kinds.0 || kinds.1);
        if !fits {
            let what = if kinds.1 { "an audio clip" } else { "a MIDI clip" };
            return Err(format!("track {:?} cannot hold {what}", target.name).into());
        }
    }
    let moving = to != track;
    let host_sets = if moving {
        session
            .project
            .arrangement
            .lanes
            .get(from_lane)
            .and_then(|l| l.clips.get(index))
            .map(|clip| crate::ara::host_devices(&session.project, std::slice::from_ref(clip)))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let live = if moving && keep_edits {
        session.project.arrangement.lanes.get(from_lane).and_then(|l| l.clips.get(index)).and_then(|clip| {
            let device = session.project.clip_host_of(track, clip)?;
            let key = crate::plugin_key_at(&session.project, track, device)?;
            let content = session.project.content(clip.content)?;
            let source = content.lanes.iter().find_map(|l| match &l.data {
                suhina_model::LaneData::Audio(region) => Some(region.pool_key().into_owned()),
                suhina_model::LaneData::Notes(_) => None,
            })?;
            Some((key, clip.content, source))
        })
    } else {
        None
    };
    let p = &mut session.project;
    let to_lane = match p.arrangement.lanes.iter().position(|l| l.track == Some(to)) {
        Some(lane) => lane,
        None => {
            let name = p.track(to).map(|t| t.name.clone()).unwrap_or_default();
            let id = p.new_lane_id()?;
            p.arrangement.lanes.push(ArrangementLane { id, name, track: Some(to), clips: Vec::new() });
            p.arrangement.lanes.len() - 1
        }
    };
    let mut clip = p.arrangement.lanes.get_mut(from_lane).ok_or("the lane is missing")?.clips.remove(index);
    // A part of a comp takes what its takes hold under it along (#1078).
    let spans: Vec<_> = crate::take_carry::span_of_part(p, track, to, &clip, start - clip.start).into_iter().collect();
    clip.start = start;
    if to != track && clip.color.is_none() {
        clip.color = keep;
    }
    if moving {
        if keep_edits {
            crate::ara::remap_hosts(p, to, std::slice::from_mut(&mut clip), &host_sets)?;
        } else {
            crate::ara::strip_edits(&mut clip);
        }
    }
    let moved_content = clip.content;
    let stack = stack && !p.takes_cover(to, start, start + clip.length);
    let mut clips = std::mem::take(&mut p.arrangement.lanes.get_mut(to_lane).ok_or("the lane is missing")?.clips);
    if !stack {
        make_room(p, &mut clips, start, start + clip.length);
    }
    // A moved clip is the same clip: it keeps its id, on whichever track it lands.
    let clip_id = clip.id;
    let new_index = crate::portable::insert_moved(&mut clips, clip);
    p.arrangement.lanes.get_mut(to_lane).ok_or("the lane is missing")?.clips = clips;
    crate::take_carry::carry(p, &spans, false);
    if let Some((from, end, lanes)) = carried {
        crate::automation_range::clear_under(session, track, from, end, &lanes)?;
        crate::automation_range::lay_under(session, to, start, &lanes, to == track)?;
    }
    if moving && let Some((key, content, source)) = live {
        session.plugins.carry(
            key,
            to,
            (format!("content-{}", content.0), format!("content-{}", moved_content.0)),
            source,
            format!("clip-{}", clip_id.0),
        );
    }
    Ok(json!({ "clip": clip_id.0, "start": start, "track": to.0, "index": new_index }))
}

fn set_clip_enabled(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let enabled = Args::new(params).bool("enabled")?;
    let clips = clip_list(&session.project, params)?;
    let p = &mut session.project;
    let mut changed = 0;
    for (track, indexes) in clips_by_track(&clips) {
        let Some(lane) = p.arrangement.lanes.iter_mut().find(|l| l.track == Some(track)) else { continue };
        for index in indexes {
            if let Some(clip) = lane.clips.get_mut(index) {
                clip.enabled = enabled;
                changed += 1;
            }
        }
    }
    Ok(json!({ "enabled": enabled, "clips": changed }))
}
