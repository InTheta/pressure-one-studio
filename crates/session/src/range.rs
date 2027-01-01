// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Editing a time selection in the arrangement: a span of beats over some tracks, as the
//! selection rectangle makes it. The commands act on the material inside the span, not on whole
//! clips: a clip that crosses an edge is split there first, as is usual with
//! a time selection (`docs/spec/arrangement-editing.md` › Time selection). Each is one undo step.

use serde_json::{Value, json};
use suhina_model::{ArrangementLane, Clip, ClipContent, Project, TrackId};

use crate::commands::{Args, clip_list, make_room, new_content_id, track_at, track_list};
use crate::editing::{content_rate, split_with};
use crate::{CommandError, Session};

/// The span a command names: `tracks`, `start` before `end`, both at least 0, and the clips it
/// keeps to.
fn span(p: &Project, params: &Value) -> Result<(Vec<TrackId>, f64, f64, Only), CommandError> {
    let tracks = track_list(p, params)?;
    let (start, end) = (Args::new(params).f64("start")?, Args::new(params).f64("end")?);
    if !(start >= 0.0 && end > start && end.is_finite()) {
        return Err(format!("start and end must be beats with 0 ≤ start < end, got {start} and {end}").into());
    }
    Ok((tracks, start, end, Only(Args::new(params).opt_ids("clips")?)))
}

/// The clips a command acts on: those named in `clips` (one row of a stack, #701), or all.
#[derive(Debug, Clone, Default)]
struct Only(Option<Vec<u32>>);

impl Only {
    fn holds(&self, clip: &Clip) -> bool {
        self.0.as_ref().is_none_or(|ids| ids.contains(&clip.id.0))
    }

    /// Clears `from..to` of `clips` as `make_room` does, for the clips held alone: the others
    /// (another row of a stack) stay as they are.
    fn make_room(&self, p: &Project, clips: &mut Vec<Clip>, from: f64, to: f64) {
        let (mut held, others): (Vec<Clip>, Vec<Clip>) = clips.drain(..).partition(|c| self.holds(c));
        make_room(p, &mut held, from, to);
        *clips = others;
        clips.append(&mut held);
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    }

    /// A part split off a held clip is held too.
    fn add(&mut self, clip: &Clip) {
        if let Some(ids) = &mut self.0 {
            ids.push(clip.id.0);
        }
    }
}

/// Splits every clip of lane `lane` that `only` holds and that crosses `at`; each second part is
/// a new clip with an id of its own (ADR 0025), held as its clip was.
fn split_lane_at(p: &mut Project, lane: usize, at: f64, only: &mut Only) -> Result<(), CommandError> {
    let clips: Vec<Clip> = p.arrangement.lanes.get(lane).map(|l| l.clips.clone()).unwrap_or_default();
    let mut out = Vec::with_capacity(clips.len() + 1);
    for clip in clips {
        if only.holds(&clip) && clip.start + 1e-6 < at && at < clip.start + clip.length - 1e-6 {
            let rate = content_rate(p, &clip);
            let (first, mut second) = split_with(&clip, at, rate, p);
            second.id = p.new_clip_id()?;
            only.add(&second);
            out.push(first);
            out.push(second);
        } else {
            out.push(clip);
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    if let Some(l) = p.arrangement.lanes.get_mut(lane) {
        l.clips = out;
    }
    Ok(())
}

/// The clips of the span that `only` holds, each cut to it, with their contents and tracks: what
/// a copy holds.
fn pieces(p: &Project, tracks: &[TrackId], start: f64, end: f64, only: &Only) -> Vec<(TrackId, Clip, ClipContent)> {
    let mut out = Vec::new();
    for &track in tracks {
        let Some(lane) = p.arrangement.lanes.iter().find(|l| l.track == Some(track)) else { continue };
        let held = lane.clips.iter().filter(|c| only.holds(c));
        out.extend(held.filter_map(|c| cut_to_span(p, c, start, end)).map(|(c, cc)| (track, c, cc)));
    }
    out
}

/// `clip` cut to the span and its content, when it has something inside the span.
fn cut_to_span(p: &Project, clip: &Clip, start: f64, end: f64) -> Option<(Clip, ClipContent)> {
    let (s, e) = (clip.start, clip.start + clip.length);
    if e <= start + 1e-9 || s >= end - 1e-9 {
        return None;
    }
    let content = p.content(clip.content).cloned()?;
    let from = s.max(start);
    let rate = content_rate(p, clip);
    let mut piece = clip.clone();
    if from > s {
        piece = split_with(&piece, from, rate, p).1;
    }
    if e > end {
        piece = split_with(&piece, end, rate, p).0;
    }
    Some((piece, content))
}

/// Places copies of `pieces` (each on its own track), moved by `offset` beats, replacing what
/// they cover unless `stack`, of the clips `row` holds alone (one row of a stack, #701; over a
/// take, all); each copy plays content of its own. Returns where they went.
fn place(
    p: &mut Project,
    pieces: Vec<(TrackId, Clip, ClipContent)>,
    offset: f64,
    stack: bool,
    row: &Only,
    ara_contents: &[ClipContent],
    ara_hosts: &[(suhina_model::DeviceId, String, suhina_model::DeviceKind)],
) -> Result<Vec<Value>, CommandError> {
    let mut placed = Vec::with_capacity(pieces.len());
    let mut spans = Vec::new();
    let mut content_map = std::collections::BTreeMap::new();
    for (track, clip, content) in pieces {
        // A part of a take in this project stays one, and takes its takes along (#1078); what came
        // from another project does not know them.
        let span = if p.content(clip.content) == Some(&content) {
            crate::take_carry::span_of_part(p, track, track, &clip, offset)
        } else {
            None
        };
        spans.extend(span);
        let id = if span.is_some() {
            clip.content
        } else {
            let id = new_content_id(p)?;
            p.contents.push(ClipContent { id, linked: false, ..content });
            id
        };
        content_map.insert(clip.content, id);
        let at = clip.start + offset;
        let mut copy = Clip { id: p.new_clip_id()?, content: id, start: at, ..clip };
        crate::ara::remap_stage_inputs(p, &mut copy, ara_contents, &mut content_map)?;
        crate::ara::remap_hosts(p, track, std::slice::from_mut(&mut copy), ara_hosts)?;
        copy.fit_fades();
        let over_takes = p.takes_cover(track, at, at + copy.length);
        let lane = lane_of(p, track)?;
        let mut clips = std::mem::take(&mut p.arrangement.lanes.get_mut(lane).ok_or("the lane is missing")?.clips);
        if over_takes {
            make_room(p, &mut clips, at, at + copy.length);
        } else if !stack {
            row.make_room(p, &mut clips, at, at + copy.length);
        }
        clips.push(copy.clone());
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        let index = clips.iter().position(|c| c.id == copy.id).unwrap_or_default();
        p.arrangement.lanes.get_mut(lane).ok_or("the lane is missing")?.clips = clips;
        placed.push(json!({ "clip": copy.id.0, "track": track.0, "index": index, "start": at }));
    }
    crate::take_carry::carry(p, &spans, true);
    Ok(placed)
}

/// The clips `only` holds lying inside the span after a split, as `{clip, track, index}`.
fn inside(p: &Project, tracks: &[TrackId], start: f64, end: f64, only: &Only) -> Vec<Value> {
    let mut out = Vec::new();
    for &track in tracks {
        let Some(lane) = p.arrangement.lanes.iter().find(|l| l.track == Some(track)) else { continue };
        for (index, clip) in lane.clips.iter().enumerate() {
            if only.holds(clip) && clip.start >= start - 1e-6 && clip.start + clip.length <= end + 1e-6 {
                out.push(json!({ "clip": clip.id.0, "track": track.0, "index": index }));
            }
        }
    }
    out
}

/// `range.split {tracks, start, end}`: the clips crossing either edge are cut there, so the span
/// is clips of its own; answers with the clips inside it.
/// `range.insertTime {start, end}` (#713): empty time as long as the span, at its start.
pub(crate) fn insert_time(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let start = Args::new(params).f64("start")?;
    let end = Args::new(params).f64("end")?;
    if start < 0.0 || end <= start + 1e-6 || end > suhina_engine::MAX_START_BEAT {
        return Err(
            format!("start and end must be from 0 to {}, end after start", suhina_engine::MAX_START_BEAT).into()
        );
    }
    let length = end - start;
    let after = |beat: f64| beat >= start - 1e-9;
    let p = &mut session.project;
    let last = p
        .arrangement
        .lanes
        .iter()
        .flat_map(|l| &l.clips)
        .map(|c| c.start)
        .chain(p.arrangement.markers.iter().map(suhina_model::Marker::end))
        .fold(0.0, f64::max);
    // The rest that moves later too: tempo changes, automation points and the loop's end, which
    // `transport.setLoop` and the automation commands also keep within the song's last beat.
    let automation: Vec<f64> = p
        .channels
        .iter()
        .flat_map(|channel| {
            let devices = suhina_model::walk_devices(&channel.devices);
            let device_lanes = devices.into_iter().flat_map(|(_, device)| &device.automation);
            channel.automation.iter().chain(device_lanes).flat_map(|lane| lane.points.iter().map(|pt| pt.beat))
        })
        .collect();
    let loop_end = p.transport.loop_range.as_ref().filter(|r| after(r.start) || r.end > start + 1e-9).map(|r| r.end);
    let last = p
        .transport
        .tempo_changes
        .iter()
        .map(|change| change.beat)
        .chain(automation)
        .filter(|beat| after(*beat))
        .chain(loop_end)
        .fold(last, f64::max);
    if last + length > suhina_engine::MAX_START_BEAT {
        return Err(format!("the song would run past beat {}", suhina_engine::MAX_START_BEAT).into());
    }
    // Clips crossing the start are split there; what starts from it on moves later.
    for lane in 0..p.arrangement.lanes.len() {
        split_lane_at(p, lane, start, &mut Only::default())?;
    }
    for clip in p.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        if after(clip.start) {
            clip.start += length;
        }
    }
    for marker in &mut p.arrangement.markers {
        if after(marker.beat) {
            marker.beat += length;
        } else if marker.end() > start + 1e-9 {
            // A region the new time is inside grows by it, as the loop does.
            marker.length += length;
        }
    }
    let mut shift = |lanes: &mut Vec<suhina_model::AutomationLane>| {
        for point in lanes.iter_mut().flat_map(|l| &mut l.points) {
            if after(point.beat) {
                point.beat += length;
            }
        }
    };
    for channel in &mut p.channels {
        shift(&mut channel.automation);
        let paths: Vec<Vec<usize>> =
            suhina_model::walk_devices(&channel.devices).into_iter().map(|(path, _)| path).collect();
        for path in paths {
            if let Some(device) = suhina_model::device_at_mut(&mut channel.devices, &path) {
                crate::rack::renew_marks_after_shift(device, &mut shift);
            }
        }
    }
    for change in &mut p.transport.tempo_changes {
        if after(change.beat) && change.beat > 0.0 {
            change.beat += length;
        }
    }
    // Time-signature changes are on bars: moved when the length is whole bars of the meter there.
    let position = p.transport.meter().position(start);
    let bars = length / position.bar_beats;
    if position.bar_beats > 0.0 && (bars - bars.round()).abs() < 1e-6 && bars >= 1.0 {
        let on_bar = (position.bar_start - start).abs() < 1e-6;
        let first = if on_bar { position.bar } else { position.bar + 1 };
        let by = bars.round() as u32;
        for change in &mut p.transport.time_signature_changes {
            if change.bar >= first {
                change.bar = change.bar.saturating_add(by);
            }
        }
    }
    if let Some(range) = p.transport.loop_range.as_mut() {
        if after(range.start) {
            range.start += length;
            range.end += length;
        } else if range.end > start + 1e-9 {
            range.end += length;
        }
    }
    Ok(json!({ "start": start, "length": length }))
}

pub(crate) fn split_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (tracks, start, end, mut only) = span(&session.project, params)?;
    let p = &mut session.project;
    for &track in &tracks {
        let Some(lane) = p.arrangement.lanes.iter().position(|l| l.track == Some(track)) else { continue };
        split_lane_at(p, lane, start, &mut only)?;
        split_lane_at(p, lane, end, &mut only)?;
    }
    Ok(json!({ "clips": inside(p, &tracks, start, end, &only) }))
}

/// `range.delete {tracks, start, end, clips?}`: what plays inside the span goes; the clips
/// crossing an edge keep their parts outside it, and the gap stays.
pub(crate) fn delete_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (tracks, start, end, only) = span(&session.project, params)?;
    let mut removed = 0usize;
    for &track in &tracks {
        let p = &mut session.project;
        if let Some(lane) = p.arrangement.lanes.iter().position(|l| l.track == Some(track)) {
            let mut clips = std::mem::take(&mut p.arrangement.lanes[lane].clips);
            let before = clips.len();
            only.make_room(p, &mut clips, start, end);
            removed += before.saturating_sub(clips.len());
            p.arrangement.lanes[lane].clips = clips;
        }
        // The track's automation inside the span goes too, clips or none; the values at its
        // edges stay, so the envelope outside it does not change (#1205). A selection of one row
        // of a stack (`clips`) leaves the automation alone, as its other rows still play over it.
        if only.0.is_none() {
            let lanes = crate::automation_range::under(session, track, start, end);
            crate::automation_range::clear_under(session, track, start, end, &lanes)?;
        }
    }
    Ok(
        json!({ "start": start, "end": end, "tracks": tracks.iter().map(|t| t.0).collect::<Vec<_>>(), "removed": removed }),
    )
}

/// Each of `tracks`' automation lanes with a point inside the span, from its start (#1205).
fn span_automation(session: &Session, tracks: &[TrackId], start: f64, end: f64) -> crate::clipboards::SpanAutomation {
    let lanes = tracks
        .iter()
        .map(|track| (*track, crate::automation_range::under(session, *track, start, end)))
        .filter(|(_, lanes)| !lanes.is_empty())
        .collect();
    crate::clipboards::SpanAutomation { start, lanes }
}

/// `range.copy {tracks, start, end}`: copies what plays inside the span, cut to it, for
/// `clip.paste`; a paste with no track puts each part back on its own track.
pub(crate) fn copy_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (tracks, start, end, only) = span(&session.project, params)?;
    let parts = pieces(&session.project, &tracks, start, end, &only);
    // The selection's automation goes with it, over the whole span, clips or none (#1205); one
    // row of a stack (`clips`) takes the automation under its clips only.
    let automation = if only.0.is_none() {
        span_automation(session, &tracks, start, end)
    } else {
        crate::clipboards::SpanAutomation { start, lanes: Vec::new() }
    };
    if parts.is_empty() && automation.lanes.is_empty() {
        return Err("nothing plays in the selection".into());
    }
    let count = copy_parts(session, parts);
    // The span's automation, laid once by a paste back on the copied tracks; a paste on a track
    // of its own choosing lays the automation under each clip instead (one row of a stack keeps
    // only that).
    if only.0.is_none() {
        session.clipboards.span = Some(automation);
    }
    Ok(json!({ "copied": count, "start": start, "end": end }))
}

/// Puts `parts` on the clip clipboard, with the automation under each, as `clip.paste` takes them.
fn copy_parts(session: &mut Session, parts: Vec<(TrackId, Clip, ClipContent)>) -> usize {
    let count = parts.len();
    session.clipboards.under = parts
        .iter()
        .map(|(track, clip, _)| crate::automation_range::under(session, *track, clip.start, clip.start + clip.length))
        .collect();
    session.clipboards.tracks = parts.iter().map(|(track, _, _)| *track).collect();
    let clips: Vec<Clip> = parts.iter().map(|(_, clip, _)| clip.clone()).collect();
    let ara_contents = crate::ara::stage_contents(&session.project, &clips);
    let ara_hosts = crate::ara::host_devices(&session.project, &clips);
    session.clipboards.clips = parts.into_iter().map(|(_, clip, content)| (clip, content)).collect();
    session.clipboards.span = None;
    session.clipboards.slots = Vec::new();
    session.clipboards.ara_contents = ara_contents;
    session.clipboards.ara_hosts = ara_hosts;
    count
}

/// What the take lanes `takes` (indices in `arrangement.takes`) of `track` hold inside the span,
/// cut to it, copied for `clip.paste` as `range.copy` copies a track's clips; answers how many.
pub(crate) fn copy_take_span(session: &mut Session, track: TrackId, takes: &[usize], start: f64, end: f64) -> usize {
    let p = &session.project;
    let parts: Vec<_> = takes
        .iter()
        .filter_map(|&index| p.arrangement.takes.get(index))
        .flat_map(|take| &take.clips)
        .filter_map(|clip| cut_to_span(p, clip, start, end))
        .map(|(clip, content)| (track, clip, content))
        .collect();
    copy_parts(session, parts)
}

/// `range.cut {tracks, start, end}`: `range.copy`, then `range.delete`, as one undo step.
pub(crate) fn cut_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let copied = copy_range(session, params)?;
    delete_range(session, params)?;
    Ok(copied)
}

/// `range.duplicate {tracks, start, end, clips?, stack?}`: a copy of the span goes right after
/// it, on the same tracks; with `clips`, of those clips, replacing only them (one row of a stack,
/// #701); answers with the copies.
pub(crate) fn duplicate_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (tracks, start, end, only) = span(&session.project, params)?;
    let stack = Args::new(params).flag("stack")?;
    let parts = pieces(&session.project, &tracks, start, end, &only);
    // The selection's automation goes right after it too, over the whole span, clips or none:
    // under each clip's copy and wherever else it has points (#916, #1205). One row of a stack
    // (`clips`) carries the automation under its clips only.
    let automation = if only.0.is_none() {
        span_automation(session, &tracks, start, end)
    } else {
        crate::clipboards::SpanAutomation { start, lanes: Vec::new() }
    };
    if parts.is_empty() && automation.lanes.is_empty() {
        return Err("nothing plays in the selection".into());
    }
    let carried: Vec<_> = if only.0.is_none() {
        Vec::new()
    } else {
        parts
            .iter()
            .map(|(track, clip, _)| {
                let lanes = crate::automation_range::under(session, *track, clip.start, clip.start + clip.length);
                (*track, clip.start + (end - start), lanes)
            })
            .collect()
    };
    let clips: Vec<Clip> = parts.iter().map(|(_, clip, _)| clip.clone()).collect();
    let ara_contents = crate::ara::stage_contents(&session.project, &clips);
    let ara_hosts = crate::ara::host_devices(&session.project, &clips);
    let placed = if parts.is_empty() {
        Vec::new()
    } else {
        place(&mut session.project, parts, end - start, stack, &only, &ara_contents, &ara_hosts)?
    };
    for (track, lanes) in &automation.lanes {
        crate::automation_range::lay_under(session, *track, end, lanes, true)?;
    }
    for (track, at, lanes) in &carried {
        crate::automation_range::lay_under(session, *track, *at, lanes, true)?;
    }
    Ok(json!({ "clips": placed, "start": end, "end": end + (end - start) }))
}

/// `clip.paste {start, stack?}` with no track, after a copy that knows its tracks: each copied
/// clip goes back to the track it came from, the earliest at `start`.
pub(crate) fn paste_to_sources(session: &mut Session, start: f64, stack: bool) -> Result<Value, CommandError> {
    let span = session.clipboards.span.clone();
    if session.clipboards.tracks.len() != session.clipboards.clips.len()
        || (session.clipboards.clips.is_empty() && span.is_none())
    {
        return Err("give a track: the copied clips do not know their tracks".into());
    }
    // A copied time selection's start lands where the paste starts; else the earliest clip's.
    let earliest = match &span {
        Some(span) => span.start,
        None => session.clipboards.clips.iter().map(|(clip, _)| clip.start).fold(f64::INFINITY, f64::min),
    };
    let offset = if earliest.is_finite() { start - earliest } else { 0.0 };
    let parts: Vec<(TrackId, Clip, ClipContent)> = session
        .clipboards
        .tracks
        .iter()
        .zip(session.clipboards.clips.iter())
        .map(|(track, (clip, content))| (*track, clip.clone(), content.clone()))
        .collect();
    let starts: Vec<(TrackId, f64)> = parts.iter().map(|(track, clip, _)| (*track, clip.start + offset)).collect();
    let ara_contents = session.clipboards.ara_contents.clone();
    let ara_hosts = session.clipboards.ara_hosts.clone();
    let placed = if parts.is_empty() {
        Vec::new()
    } else {
        place(&mut session.project, parts, offset, stack, &Only::default(), &ara_contents, &ara_hosts)?
    };
    // A copied time selection's automation, on its own tracks from where the paste starts.
    if let Some(span) = &span {
        for (track, lanes) in &span.lanes {
            crate::automation_range::lay_under(session, *track, span.start + offset, lanes, true)?;
        }
    }
    // The automation that was under each clip, under its copy on the same track: the span's
    // automation holds it already when a time selection was copied.
    let under = if span.is_some() { Vec::new() } else { session.clipboards.under.clone() };
    for ((track, at), lanes) in starts.iter().zip(&under) {
        crate::automation_range::lay_under(session, *track, *at, lanes, true)?;
    }
    Ok(json!({ "clips": placed }))
}

include!("shared_move.rs");

#[cfg(test)]
#[path = "range_tests.rs"]
mod tests;
