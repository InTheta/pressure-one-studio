// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

/// `clip.split {track, index, at}`: cuts a clip in two at song position `at`; with `ats` instead,
/// at each of several positions, into as many parts plus one, in one undo step (the piano roll
/// splits at a time selection's two edges).
pub(crate) fn split_clip(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let Some(list) = Args::new(params).value("ats") else { return split_once(session, params) };
    if Args::new(params).has("at") {
        return Err("give at or ats, not both".into());
    }
    let list = list.as_array().ok_or("ats must be a list of song positions in beats")?;
    if list.is_empty() || list.len() > MAX_CUTS {
        return Err(format!("ats must hold 1 to {MAX_CUTS} positions").into());
    }
    let mut ats = Vec::with_capacity(list.len());
    for value in list {
        ats.push(value.as_f64().filter(|a| a.is_finite()).ok_or("each of ats must be a number of beats")?);
    }
    split_at(session, params, ats)
}

/// The clip `params` names cut at each of the song positions `ats` (any order, each once), in one
/// undo step: what `clip.split` with `ats` and `clip.splitAtTransients` both do. The caller caps
/// how many there are.
pub(crate) fn split_at(session: &mut Session, params: &Value, mut ats: Vec<f64>) -> Result<Value, CommandError> {
    ats.sort_by(|a, b| a.total_cmp(b));
    ats.dedup_by(|a, b| (*a - *b).abs() < MIN_PART);
    // Every cut must fall inside the clip as it is now, or none is made.
    let (lane, index) = crate::commands::lane_and_index(&session.project, params)?;
    let clip =
        session.project.arrangement.lanes.get(lane).and_then(|l| l.clips.get(index)).ok_or("the clip is missing")?;
    let (start, end) = (clip.start, clip.start + clip.length);
    if let Some(at) = ats.iter().find(|at| !(**at > start + MIN_PART && **at < end - MIN_PART)) {
        return Err(format!("each cut must be inside the clip, between beats {start} and {end}, got {at}").into());
    }
    let id = clip.id;
    // From the last cut back: the first part keeps the clip's id, so each cut finds it again.
    let mut parts = Vec::with_capacity(ats.len() + 1);
    for at in ats.iter().rev() {
        let mut one = params.clone();
        if let Some(map) = one.as_object_mut() {
            map.remove("ats");
            map.remove("index");
            map.insert("clip".into(), json!(id.0));
            map.insert("at".into(), json!(at));
        }
        let result = split_once(session, &one)?;
        parts.push(result["second_clip"].clone());
    }
    parts.push(json!(id.0));
    parts.reverse();
    Ok(json!({ "clips": parts, "ats": ats }))
}

/// One cut of `clip.split`, at `at`.
fn split_once(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let at = Args::new(params).f64("at")?;
    let (lane, index) = crate::commands::lane_and_index(&session.project, params)?;
    let p = &mut session.project;
    let clip = p.arrangement.lanes.get(lane).and_then(|l| l.clips.get(index)).cloned().ok_or("the clip is missing")?;
    let end = clip.start + clip.length;
    if !(at > clip.start + MIN_PART && at < end - MIN_PART) {
        return Err(format!("at must be inside the clip, between beats {} and {end}, got {at}", clip.start).into());
    }
    let rate = content_rate(p, &clip);
    let (first, mut second) = split_with(&clip, at, rate, p);
    // The first part is the clip, shortened; the second is a new clip.
    second.id = p.new_clip_id()?;
    let lane = p.arrangement.lanes.get_mut(lane).ok_or("the lane is missing")?;
    if let Some(slot) = lane.clips.get_mut(index) {
        *slot = first.clone();
    }
    lane.clips.push(second.clone());
    lane.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    let (first_id, second_id) = (first.id, second.id);
    let first = lane.clips.iter().position(|c| c.id == first_id).unwrap_or_default();
    let track = lane.track;
    // The track's take lanes are cut at the same beat, so they stay cut where the comp is (#989).
    let tempo = p.transport.tempo_map(1.0);
    for take in p.arrangement.takes.iter_mut().filter(|t| Some(t.track) == track) {
        if let Some(i) = take.clips.iter().position(|c| at > c.start + MIN_PART && at < c.start + c.length - MIN_PART)
            && let Some(clip) = take.clips.get(i).cloned()
        {
            let (head, tail) = split_with_map(&clip, at, 1.0, &tempo);
            if let Some(slot) = take.clips.get_mut(i) {
                *slot = head;
            }
            take.clips.insert(i + 1, tail);
        }
    }
    let lane = p.arrangement.lanes.iter().find(|l| l.track == track && l.clips.iter().any(|c| c.id == first_id));
    let first = lane.and_then(|l| l.clips.iter().position(|c| c.id == first_id)).unwrap_or(first);
    let second = lane.and_then(|l| l.clips.iter().position(|c| c.id == second_id)).unwrap_or_default();
    Ok(json!({ "first": first, "second": second, "first_clip": first_id.0, "second_clip": second_id.0, "at": at }))
}

/// The two parts of `clip` cut at song position `at` (inside it). The second part plays the
/// content from where the clip was at the cut; the first keeps the fade-in, the second the
/// fade-out, and the fades at the cut are none. Printed ARA stages keep their input contents and
/// each pass is cut to the part and its offset moved to where that part begins.
pub(crate) fn split_with(clip: &Clip, at: f64, rate: f64, project: &Project) -> (Clip, Clip) {
    let map = project.transport.tempo_map(1.0);
    split_with_map(clip, at, rate, &map)
}

fn split_with_map(clip: &Clip, at: f64, rate: f64, map: &suhina_model::TempoMap) -> (Clip, Clip) {
    let before = at - clip.start;
    let mut first = Clip { length: before, fade_out: 0.0, fade_out_curve: Default::default(), ..clip.clone() };
    let mut second = Clip {
        start: at,
        length: clip.length - before,
        offset: content_at(clip, before, rate),
        fade_in: 0.0,
        fade_in_curve: Default::default(),
        ..clip.clone()
    };
    if !clip.audio.ara_stages.is_empty() {
        let cut = |stage: &suhina_model::AraStage, from: f64, to: f64, shift: f64| {
            let passes: Vec<[f64; 3]> = stage
                .passes
                .iter()
                .filter_map(|&[start, length, offset]| {
                    let end = start + length;
                    let lo = start.max(from);
                    let hi = end.min(to);
                    if hi <= lo + 1e-9 {
                        return None;
                    }
                    let skipped = map.time_at(clip.start + lo) - map.time_at(clip.start + start);
                    Some([lo - shift, hi - lo, offset + skipped.max(0.0)])
                })
                .collect();
            (!passes.is_empty()).then(|| suhina_model::AraStage { passes, ..stage.clone() })
        };
        first.audio.ara_stages =
            clip.audio.ara_stages.iter().filter_map(|stage| cut(stage, 0.0, before, 0.0)).collect();
        second.audio.ara_stages =
            clip.audio.ara_stages.iter().filter_map(|stage| cut(stage, before, clip.length, before)).collect();
    }
    first.fit_fades();
    second.fit_fades();
    (first, second)
}

/// Content beats a clip moves through per song beat: a transposed audio clip that is not warped
/// plays faster or slower, as the engine plays it; everything else 1.
pub(crate) fn content_rate(p: &Project, clip: &Clip) -> f64 {
    let audio = p.content(clip.content).is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))));
    match &clip.audio {
        a if audio && !a.warped => {
            let rate = 2f64.powf(a.transpose / 12.0);
            if rate.is_finite() && rate > 0.0 { rate } else { 1.0 }
        }
        _ => 1.0,
    }
}
