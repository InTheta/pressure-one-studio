// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

/// The clip `params` names, where it is, and the audio region it plays; fails for a clip without
/// audio, with "only an audio clip {what}"; a selector that names no clip keeps its own error.
pub(crate) fn audio_clip(
    session: &Session,
    params: &Value,
    what: &str,
) -> Result<(ClipAt, Clip, suhina_model::AudioRegion), CommandError> {
    let (at, region) = audio_place(session, params, what)?;
    let clip = crate::notes::clip_at(&session.project, at).cloned().ok_or("the clip is missing")?;
    Ok((at, clip, region))
}

/// Where the clip `params` names is and the audio region it plays, without copying the clip;
/// fails as [`audio_clip`] does.
fn audio_place(
    session: &Session,
    params: &Value,
    what: &str,
) -> Result<(ClipAt, suhina_model::AudioRegion), CommandError> {
    let (at, content, track) = locate(&session.project, params)?;
    let region = crate::audio_timing::region_on(&session.project, content, track)
        .cloned()
        .ok_or_else(|| format!("only an audio clip {what}"))?;
    Ok((at, region))
}

/// [`audio_clip`] for a command that edits the clip's warp markers: a clip holding more than
/// [`MAX_MARKERS`] (a damaged or foreign file) is refused before its list is copied, pointing to
/// Reset warp, which replaces the list without reading it.
fn warp_clip(session: &Session, params: &Value) -> Result<(ClipAt, Clip, suhina_model::AudioRegion), CommandError> {
    let (at, region) = audio_place(session, params, "has warp markers")?;
    let clip = crate::notes::clip_at(&session.project, at).ok_or("the clip is missing")?;
    if clip.audio.warp_markers.len() > MAX_MARKERS {
        return Err(too_many_markers());
    }
    Ok((at, clip.clone(), region))
}

/// The error for a clip with more warp markers than a clip keeps.
fn too_many_markers() -> CommandError {
    format!("the clip has more than {MAX_MARKERS} warp markers: reset its warp (Reset warp) to edit them again").into()
}

/// `clip.setTempo`: the tempo an audio clip's audio is warped from. The audio then fills as many
/// beats as it holds at that tempo: a higher tempo gives more beats, so it plays slower against
/// the song, and the clip's length follows while its start stays. Warp turns on. A clip whose
/// content another clip plays gets a content of its own first.
pub(crate) fn set_tempo(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let bpm = Args::new(params).f64("bpm")?;
    if !CLIP_TEMPO_RANGE.contains(&bpm) {
        let (low, high) = (CLIP_TEMPO_RANGE.start(), CLIP_TEMPO_RANGE.end());
        return Err(format!("bpm must be from {low} to {high}, got {bpm}").into());
    }
    let source = source_named(params)?;
    let (at, mut clip, region) = audio_clip(session, params, "has a tempo")?;
    let content_length = session.project.content(clip.content).map_or(0.0, |c| c.length);
    let seconds = region.duration_seconds.filter(|s| s.is_finite() && *s > 0.0);
    // A clip that is not warped plays its file at its own speed: its content beats are its seconds
    // at the song's tempo, as the engine counts them, whatever markers it kept from before. It is
    // warped from there, on two markers that map it so.
    let mut unwarped_beats = None;
    let old = if clip.audio.warped {
        match clip.audio.tempo() {
            Some(old) => old,
            None => {
                content_length / seconds.ok_or("the audio's length is not known, so its tempo cannot be set")? * 60.0
            }
        }
    } else {
        let seconds = seconds.ok_or("the audio's length is not known, so its tempo cannot be set")?;
        let tempo = session.project.transport.tempo_bpm;
        let beats = seconds * tempo / 60.0;
        clip.audio.warp_markers = vec![
            suhina_model::WarpMarker { time: 0.0, audio_time: 0.0 },
            suhina_model::WarpMarker { time: beats, audio_time: seconds },
        ];
        unwarped_beats = Some(beats);
        tempo
    };
    if !(old.is_finite() && old > 0.0) {
        return Err("the clip's tempo now is not known".into());
    }
    let factor = bpm / old;
    crate::clip_edges::scale_audio(&mut session.project, &mut clip, factor)?;
    // The content is the clip's own now (a shared one was copied); its length follows the audio.
    if let Some(beats) = unwarped_beats
        && let Some(content) = session.project.contents.iter_mut().find(|c| c.id == clip.content)
    {
        content.length = beats * factor;
    }
    clip.length *= factor;
    clip.fit_fades();
    clip.audio.tempo_source = Some(source);
    let id = clip.id;
    match at {
        // An arrangement clip made longer stops at the next clip on its lane: a tempo, dragged while
        // it plays, never removes the clips after it.
        ClipAt::Arrangement(lane, index) => {
            let clips = &mut session.project.arrangement.lanes.get_mut(lane).ok_or("the lane is missing")?.clips;
            let next = clips
                .iter()
                .enumerate()
                .filter(|(i, c)| *i != index && c.start > clip.start)
                .map(|(_, c)| c.start)
                .fold(f64::INFINITY, f64::min);
            if clip.start + clip.length > next {
                clip.length = (next - clip.start).max(1.0 / 64.0);
                clip.fit_fades();
            }
            *clips.get_mut(index).ok_or("the clip is missing")? = clip.clone();
        }
        ClipAt::Slot(..) => *clip_mut(&mut session.project, at).ok_or("the clip is missing")? = clip.clone(),
    }
    Ok(json!({
        "clip": id.0,
        "bpm": clip.audio.tempo().unwrap_or(bpm),
        "source": source.name(),
        "length": clip.length,
    }))
}

/// The clip's warp markers as the engine plays them: finite, in beat order, one to a beat (the
/// first of those on it). Fails for a clip that is not warped, has fewer than two or more than
/// [`MAX_MARKERS`] (checked before the list is copied).
fn marker_list(clip: &Clip) -> Result<Vec<suhina_model::WarpMarker>, CommandError> {
    if !clip.audio.warped {
        return Err("warp is off: turn Warp on to edit warp markers".into());
    }
    if clip.audio.warp_markers.len() > MAX_MARKERS {
        return Err(too_many_markers());
    }
    let mut markers: Vec<suhina_model::WarpMarker> =
        clip.audio.warp_markers.iter().copied().filter(|m| m.time.is_finite() && m.audio_time.is_finite()).collect();
    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    markers.dedup_by(|a, b| (a.time - b.time).abs() <= SAME_MARKER);
    if markers.len() < 2 {
        return Err("the clip needs two warp markers: set its tempo first".into());
    }
    Ok(markers)
}

/// A marker's beat, read from `name`: finite and within the beats a clip can start at.
fn marker_beat(params: &Value, name: &str) -> Result<f64, CommandError> {
    let beat = Args::new(params).f64(name)?;
    let most = suhina_engine::MAX_START_BEAT;
    if !(beat.is_finite() && (-most..=most).contains(&beat)) {
        return Err(format!("{name} must be from -{most} to {most}, got {beat}").into());
    }
    Ok(beat)
}

/// Whether the markers rise in file seconds as well as in beats, as the engine needs.
fn rising(markers: &[suhina_model::WarpMarker]) -> bool {
    markers.windows(2).all(|w| matches!(w, [a, b] if b.time > a.time && b.audio_time > a.audio_time))
}

/// The markers as `[beat, seconds]` pairs, for a command's answer.
fn listed(markers: &[suhina_model::WarpMarker]) -> Vec<[f64; 2]> {
    markers.iter().map(|m| [m.time, m.audio_time]).collect()
}

/// Stores `markers` on the clip `at` (which was `before`, playing `region`) and answers with them.
fn store_markers(
    session: &mut Session,
    at: ClipAt,
    before: &Clip,
    region: &suhina_model::AudioRegion,
    markers: Vec<suhina_model::WarpMarker>,
) -> Result<Value, CommandError> {
    let clip = clip_mut(&mut session.project, at).ok_or("the clip is missing")?;
    clip.audio.warp_markers = markers;
    // The tempo the markers make is the user's now.
    clip.audio.tempo_source = Some(TempoSource::Manual);
    follow_audio_end(session, at, &before.audio, region)?;
    let clip = crate::notes::clip_at(&session.project, at).ok_or("the clip is missing")?;
    Ok(json!({ "clip": clip.id.0, "markers": listed(&clip.audio.warp_markers) }))
}

/// After the warp markers of the clip `at` changed from `before`'s: moves the end of its content
/// to where the end of its audio is now, so a clip whose audio was stretched longer can be drawn
/// out over all of it (and one squeezed shorter stops where it ends), its own start and length
/// left as they are (`docs/spec/ui-audio-editor.md` › Warp markers). The end is read from the
/// new mapping, not added to the length the content had, so a content held at its shortest
/// length by one edit comes back to the audio's end with the next. A content other clips play
/// too is copied first, as their warp is their own; the copy is not a linked copy, and the
/// content left behind stops being one when a single clip plays it (as `clip.unlink` leaves it).
pub(crate) fn follow_audio_end(
    session: &mut Session,
    at: ClipAt,
    before: &suhina_model::ClipAudio,
    region: &suhina_model::AudioRegion,
) -> Result<(), CommandError> {
    let Some(seconds) = region.duration_seconds.filter(|s| s.is_finite() && *s > 0.0) else { return Ok(()) };
    let p = &mut session.project;
    let tempo = p.transport.tempo_bpm;
    let now = crate::notes::clip_at(p, at).ok_or("the clip is missing")?;
    // Where the audio's end falls in content beats, as the engine plays the clip
    // (`crates/engine/src/audio.rs`): by the warp markers when warped, else at the project's
    // tempo, wherever the clip lies on the song's tempo map. Unwarped audio plays at its file's
    // speed and only its start and end follow the map; its content beats are counted at the
    // project's tempo, as an import and `clip.resetWarp` count them.
    let end_of =
        |audio: &suhina_model::ClipAudio| crate::audio_timing::Mapping::of(audio, tempo).map(|m| m.beat(seconds));
    let (Some(old), Some(new)) = (end_of(before), end_of(&now.audio)) else {
        return Ok(());
    };
    let moved = new - old;
    if !(moved.is_finite() && new.is_finite()) || moved.abs() < SAME_MARKER {
        return Ok(());
    }
    let content = now.content;
    let lanes = p.arrangement.lanes.iter().flat_map(|l| &l.clips);
    let takes = p.arrangement.takes.iter().flat_map(|t| &t.clips);
    let slots = p.launcher.columns.iter().flat_map(|c| c.slots.iter().filter_map(|s| s.clip.as_ref()));
    if lanes.chain(takes).chain(slots).filter(|c| c.content == content).count() > 1 {
        let id = crate::commands::new_content_id(p)?;
        let copy = p.content(content).cloned().ok_or("the clip's content is missing")?;
        p.contents.push(suhina_model::ClipContent { id, linked: false, ..copy });
        clip_mut(p, at).ok_or("the clip is missing")?.content = id;
        if crate::notes::placements(p, content) <= 1
            && let Some(left) = p.contents.iter_mut().find(|c| c.id == content)
        {
            left.linked = false;
        }
        return end_at(p, id, new);
    }
    end_at(p, content, new)
}

/// Ends `content` at content beat `end`, keeping it a 64th of a beat long at least.
fn end_at(p: &mut suhina_model::Project, content: suhina_model::ContentId, end: f64) -> Result<(), CommandError> {
    let content = p.contents.iter_mut().find(|c| c.id == content).ok_or("the clip's content is missing")?;
    content.length = end.max(1.0 / 64.0);
    Ok(())
}

/// `clip.addWarpMarker`: pins the sound that plays at content beat `beat` to that beat, so nothing
/// moves yet; dragging the marker (`clip.moveWarpMarker`) then moves the sound. A beat that has a
/// marker already changes nothing.
pub(crate) fn add_warp_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let beat = marker_beat(params, "beat")?;
    let (at, clip, region) = warp_clip(session, params)?;
    let mut markers = marker_list(&clip)?;
    if markers.iter().any(|m| (m.time - beat).abs() <= SAME_MARKER) {
        return Ok(json!({ "clip": clip.id.0, "markers": listed(&markers) }));
    }
    if markers.len() >= MAX_MARKERS {
        return Err(format!("a clip has at most {MAX_MARKERS} warp markers").into());
    }
    let mapping = crate::audio_timing::Mapping::of(&clip.audio, session.project.transport.tempo_bpm);
    let Some(mapping @ crate::audio_timing::Mapping::Warp(_)) = mapping else {
        return Err("the clip's warp markers must rise in beats and in seconds".into());
    };
    let seconds = mapping.seconds(beat);
    if !(seconds.is_finite() && seconds >= 0.0) {
        return Err("that beat is before the start of the audio".into());
    }
    markers.push(suhina_model::WarpMarker { time: beat, audio_time: seconds });
    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    if !rising(&markers) {
        return Err("a warp marker must lie between the sounds of its neighbours".into());
    }
    store_markers(session, at, &clip, &region, markers)
}

/// The file seconds of `markers`, in order, for [`near_marker`].
fn audio_times(markers: &[suhina_model::WarpMarker]) -> Vec<f64> {
    let mut times: Vec<f64> = markers.iter().map(|m| m.audio_time).collect();
    times.sort_by(f64::total_cmp);
    times
}

/// Whether one of the file seconds `times` (in order) is closer than [`TRANSIENT_GAP_SECONDS`]
/// to `seconds`: only the two either side of it can be, found by a binary search rather than a
/// scan of every marker for every transient.
fn near_marker(times: &[f64], seconds: f64) -> bool {
    let at = times.partition_point(|t| *t < seconds);
    [at.checked_sub(1), Some(at)]
        .into_iter()
        .flatten()
        .filter_map(|i| times.get(i))
        .any(|t| (t - seconds).abs() < TRANSIENT_GAP_SECONDS)
}

/// The marker of `markers` (in beat order, one to a beat) within [`SAME_MARKER`] of `beat`, by a
/// binary search.
fn marker_on(markers: &[suhina_model::WarpMarker], beat: f64) -> Option<&suhina_model::WarpMarker> {
    let from = markers.partition_point(|m| m.time < beat && (m.time - beat).abs() > SAME_MARKER);
    markers.get(from).filter(|m| (m.time - beat).abs() <= SAME_MARKER)
}

/// The file seconds of `data`'s transients a warp marker goes on, in order: what
/// `clip.addWarpMarkersAtTransients` pins markers on and the audio editor suggests
/// ([`note_start_frames`]). Empty for a file with no sample rate.
pub fn transient_seconds(data: &suhina_engine::AudioData) -> Vec<f64> {
    note_start_frames(&data.samples, usize::from(data.channels), data.sample_rate)
        .into_iter()
        .map(|frame| frame as f64 / f64::from(data.sample_rate))
        .collect()
}

/// The frames of `samples` (interleaved) where notes start, in order
/// (`suhina_stretch::note_onsets`: where the spectrum rises and the pitches sounding change or the
/// level jumps, so a legato arpeggio's notes count and a held chord's wobble does not), each moved
/// onto the attack the level finds within 25 ms of it (`suhina_stretch::transients`, the Rhythmic
/// mode's), at least [`MARKER_GAP_SECONDS`] apart. Empty with no sample rate.
pub(crate) fn note_start_frames(samples: &[f32], channels: usize, sample_rate: u32) -> Vec<usize> {
    let rate = f64::from(sample_rate);
    let channels = channels.max(1);
    if rate <= 0.0 {
        return Vec::new();
    }
    let attacks = suhina_stretch::transients(samples, channels, sample_rate as f32);
    let snap = (SNAP_SECONDS * rate) as usize;
    let mut found: Vec<usize> = Vec::new();
    for onset in suhina_stretch::note_onsets(samples, channels, sample_rate as f32) {
        // The attacks are in order: the nearest is one of the two either side of the onset.
        let at = attacks.partition_point(|a| *a < onset);
        let nearest = [at.checked_sub(1), Some(at)]
            .into_iter()
            .flatten()
            .filter_map(|i| attacks.get(i).copied())
            .filter(|a| a.abs_diff(onset) <= snap)
            .min_by_key(|a| a.abs_diff(onset));
        let frame = nearest.unwrap_or(onset);
        if found.last().is_none_or(|last| frame as f64 / rate - *last as f64 / rate >= MARKER_GAP_SECONDS) {
            found.push(frame);
        }
    }
    found
}

/// The note starts a warp marker command places markers on: the `transients` it was given (the
/// window finds them on a thread of its own, so a long file is not analysed on the window's
/// thread), else [`transient_seconds`] of the clip's file. A given list is hostile input: at most
/// [`MAX_MARKERS`] numbers, each finite and 0 or more, sorted and each kept once; seconds past
/// the end of the audio (when its length is known) are left out.
fn note_starts(
    session: &Session,
    params: &Value,
    region: &suhina_model::AudioRegion,
) -> Result<Vec<f64>, CommandError> {
    if let Some(mut given) = given_transients(params)? {
        if let Some(end) = region.duration_seconds.filter(|s| s.is_finite() && *s > 0.0) {
            given.retain(|s| *s <= end);
        }
        return Ok(given);
    }
    let data = session
        .audio()
        .files
        .get(region.pool_key().as_ref())
        .ok_or("the clip's audio is not loaded, so its transients cannot be found")?;
    if data.sample_rate == 0 {
        return Err("the clip's audio has no sample rate".into());
    }
    Ok(transient_seconds(data))
}

/// The `transients` parameter checked, sorted and each value once; `None` when it is left out.
fn given_transients(params: &Value) -> Result<Option<Vec<f64>>, CommandError> {
    let args = Args::new(params);
    if !args.has("transients") {
        return Ok(None);
    }
    let mut list = args.numbers("transients", MAX_MARKERS)?;
    if let Some(bad) = list.iter().find(|s| **s < 0.0) {
        return Err(format!("transients must be seconds from 0 on, got {bad}").into());
    }
    list.sort_by(f64::total_cmp);
    list.dedup();
    Ok(Some(list))
}

/// `clip.addWarpMarkersAtTransients`: pins a warp marker on every note start of the clip's file
/// ([`transient_seconds`]), each at the beat where that sound plays now, so nothing moves yet;
/// dragging one then puts its hit on a beat. A transient near a marker the clip has keeps that
/// marker. One undo step (#1185).
pub(crate) fn add_warp_markers_at_transients(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (at, clip, region) = warp_clip(session, params)?;
    let mut markers = marker_list(&clip)?;
    let mapping = crate::audio_timing::Mapping::of(&clip.audio, session.project.transport.tempo_bpm);
    let Some(mapping @ crate::audio_timing::Mapping::Warp(_)) = mapping else {
        return Err("the clip's warp markers must rise in beats and in seconds".into());
    };
    let transients = note_starts(session, params, &region)?;
    let mut added = 0usize;
    let existing = markers.clone();
    let times = audio_times(&existing);
    for seconds in transients {
        if near_marker(&times, seconds) {
            continue;
        }
        if markers.len() >= MAX_MARKERS {
            break;
        }
        let beat = mapping.beat(seconds);
        if !beat.is_finite() {
            continue;
        }
        // A pin the clip has keeps its place: a transient too close to one in beats (closer than
        // a marker may be to its neighbour) gets none, rather than the merge below dropping the
        // existing pin for it.
        if marker_on(&existing, beat).is_some() {
            continue;
        }
        markers.push(suhina_model::WarpMarker { time: beat, audio_time: seconds });
        added += 1;
    }
    if added == 0 {
        return Ok(json!({ "clip": clip.id.0, "added": 0, "markers": listed(&markers) }));
    }
    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    // Read back through the markers' own mapping, so they rise; one closer than a marker can be
    // to its neighbour in beats is left out rather than refusing the rest.
    let mut kept: Vec<suhina_model::WarpMarker> = Vec::with_capacity(markers.len());
    let was_there = |m: &suhina_model::WarpMarker| {
        let i = existing.partition_point(|e| e.time < m.time);
        existing.get(i).is_some_and(|e| e.time == m.time && e.audio_time == m.audio_time)
    };
    for m in markers {
        match kept.last() {
            Some(last) if m.time - last.time <= SAME_MARKER || m.audio_time <= last.audio_time => {
                // Of the two, the clip's own pin stays; the new one is left out.
                if was_there(&m) && !was_there(last) {
                    kept.pop();
                    kept.push(m);
                }
                added = added.saturating_sub(1)
            }
            _ => kept.push(m),
        }
    }
    if !rising(&kept) {
        return Err("the transients could not be placed between the clip's markers".into());
    }
    let mut answer = store_markers(session, at, &clip, &region, kept)?;
    if let Some(map) = answer.as_object_mut() {
        map.insert("added".into(), json!(added));
    }
    Ok(answer)
}

/// `clip.warpMarkers`: the clip's warp markers as `[content beat, seconds]` pairs in beat order,
/// and whether its warp is on. Changes nothing; a clip whose warp is off answers with the markers
/// it keeps.
pub(crate) fn warp_markers(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (at, _) = audio_place(session, params, "has warp markers")?;
    let clip = crate::notes::clip_at(&session.project, at).ok_or("the clip is missing")?;
    if clip.audio.warp_markers.len() > MAX_MARKERS {
        return Err(too_many_markers());
    }
    let mut markers: Vec<suhina_model::WarpMarker> =
        clip.audio.warp_markers.iter().copied().filter(|m| m.time.is_finite() && m.audio_time.is_finite()).collect();
    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    Ok(json!({ "clip": clip.id.0, "warped": clip.audio.warped, "markers": listed(&markers) }))
}

/// How `clip` moves through its file: its mapping from content beats to file seconds, and the
/// content beats it plays per song beat.
fn timing(session: &Session, clip: &Clip) -> Result<(crate::audio_timing::Mapping, f64), CommandError> {
    let mapping = crate::audio_timing::mapping(&session.project, clip)
        .ok_or("the clip's warp markers must rise in beats and in seconds")?;
    Ok((mapping, crate::editing::content_rate(&session.project, clip)))
}

/// The song positions inside the arrangement clip `clip` (moving `rate` content beats per beat)
/// at which it plays content beat `beat`, in order, the loop followed as
/// [`crate::commands::content_at`] follows it: once for a clip that does not loop, and each time
/// the loop comes round for one that does. At most `most` of them.
fn plays_at(clip: &Clip, rate: f64, beat: f64, most: usize) -> Vec<f64> {
    let mut found = Vec::new();
    let usable = rate.is_finite() && rate > 0.0 && beat.is_finite() && clip.length.is_finite() && clip.length > 0.0;
    if !usable || !clip.start.is_finite() || !clip.offset.is_finite() {
        return found;
    }
    let inside = |elapsed: f64| elapsed >= 0.0 && elapsed < clip.length;
    let looped = clip.loop_range.filter(|r| r.start.is_finite() && r.end.is_finite() && r.end > r.start);
    let Some(range) = looped else {
        let elapsed = (beat - clip.offset) / rate;
        if inside(elapsed) && most > 0 {
            found.push(clip.start + elapsed);
        }
        return found;
    };
    // A start marker at or past the loop's end starts at the loop's start.
    let from = if clip.offset >= range.end { range.start } else { clip.offset };
    // The first pass, from the start marker to the loop's end.
    if beat >= from && beat < range.end {
        let elapsed = (beat - from) / rate;
        if inside(elapsed) && found.len() < most {
            found.push(clip.start + elapsed);
        }
    }
    // Every pass of the loop after it.
    if beat >= range.start && beat < range.end {
        let (first, span) = ((range.end - from) + (beat - range.start), range.end - range.start);
        for pass in 0..most {
            let elapsed = (first + pass as f64 * span) / rate;
            if !inside(elapsed) || found.len() >= most {
                break;
            }
            found.push(clip.start + elapsed);
        }
    }
    found
}

/// `clip.transients`: the note starts of the clip's file ([`transient_seconds`], or the list
/// given), each with the content beat its sound is on as the clip plays now and the song position
/// where an arrangement clip first plays it. Changes nothing, and adds no marker.
pub(crate) fn transients(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (at, clip, region) = audio_clip(session, params, "has transients")?;
    let (mapping, rate) = timing(session, &clip)?;
    let arranged = matches!(at, ClipAt::Arrangement(..));
    let list: Vec<Value> = note_starts(session, params, &region)?
        .into_iter()
        .map(|seconds| {
            let beat = mapping.beat(seconds);
            let first = arranged.then(|| plays_at(&clip, rate, beat, 1).first().copied()).flatten();
            json!({ "seconds": seconds, "beat": beat.is_finite().then_some(beat), "at": first })
        })
        .collect();
    Ok(json!({ "clip": clip.id.0, "transients": list }))
}

/// `clip.moveWarpMarker`: moves the marker at content beat `from` to beat `beat`; the sound it is
/// pinned to goes with it. It stays between its neighbours.
pub(crate) fn move_warp_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (from, to) = (marker_beat(params, "from")?, marker_beat(params, "beat")?);
    let (at, clip, region) = warp_clip(session, params)?;
    let mut markers = marker_list(&clip)?;
    let index = markers
        .iter()
        .position(|m| (m.time - from).abs() <= SAME_MARKER)
        .ok_or_else(|| format!("there is no warp marker at beat {from}"))?;
    let below = index.checked_sub(1).and_then(|i| markers.get(i)).map(|m| m.time);
    let above = markers.get(index + 1).map(|m| m.time);
    if below.is_some_and(|b| to <= b + SAME_MARKER) || above.is_some_and(|a| to >= a - SAME_MARKER) {
        return Err("a warp marker stays between its neighbours".into());
    }
    if let Some(marker) = markers.get_mut(index) {
        marker.time = to;
    }
    store_markers(session, at, &clip, &region, markers)
}

/// The indices in `markers` of the markers at the content beats `params[name]` names: at least one,
/// each once (a beat named twice is one marker).
fn marker_indices(
    markers: &[suhina_model::WarpMarker],
    params: &Value,
    name: &str,
) -> Result<Vec<usize>, CommandError> {
    let beats = Args::new(params).numbers(name, MAX_MARKERS)?;
    if beats.is_empty() {
        return Err(format!("{name} names no warp marker").into());
    }
    // The markers are in beat order (`marker_list`): each beat's first match is found by a binary
    // search, not a scan from the start (a selection of every one of a long clip's markers).
    let mut indices = beats
        .iter()
        .map(|beat| {
            let from = markers.partition_point(|m| m.time < *beat && (m.time - beat).abs() > SAME_MARKER);
            markers
                .get(from)
                .filter(|m| (m.time - beat).abs() <= SAME_MARKER)
                .map(|_| from)
                .ok_or_else(|| CommandError::from(format!("there is no warp marker at beat {beat}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    indices.sort_unstable();
    indices.dedup();
    Ok(indices)
}

/// `clip.moveWarpMarkers`: moves the markers at the content beats `beats` by `by` beats together,
/// each with the sound it is pinned to. The markers between them keep their order; the ones not
/// moved stay where they are, and a moved one stays between them.
pub(crate) fn move_warp_markers(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let by = Args::new(params).f64("by")?;
    let (at, clip, region) = warp_clip(session, params)?;
    let mut markers = marker_list(&clip)?;
    let indices = marker_indices(&markers, params, "beats")?;
    let most = suhina_engine::MAX_START_BEAT;
    for &index in &indices {
        if let Some(marker) = markers.get_mut(index) {
            marker.time += by;
            if !(-most..=most).contains(&marker.time) {
                return Err(format!("a warp marker moved by {by} would leave -{most} to {most}").into());
            }
        }
    }
    if markers.windows(2).any(|pair| pair[1].time <= pair[0].time + SAME_MARKER) {
        return Err("a warp marker stays between its neighbours".into());
    }
    store_markers(session, at, &clip, &region, markers)
}

/// `clip.removeWarpMarkers`: takes away the markers at the content beats `beats` in one step. A
/// warped clip keeps two.
pub(crate) fn remove_warp_markers(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (at, clip, region) = warp_clip(session, params)?;
    let markers = marker_list(&clip)?;
    let indices = marker_indices(&markers, params, "beats")?;
    if markers.len().saturating_sub(indices.len()) < 2 {
        return Err("a warped clip keeps at least two warp markers".into());
    }
    let kept =
        markers.into_iter().enumerate().filter(|(i, _)| indices.binary_search(i).is_err()).map(|(_, m)| m).collect();
    store_markers(session, at, &clip, &region, kept)
}

/// `clip.quantizeWarpMarkers`: moves the audio's transients towards the nearest line of `grid`
/// (as `note.quantize` takes it) by `amount` percent (default 100: onto it), in the content beats
/// from `start` to `end`. Left out, they are the part of the content the clip plays, as the audio
/// editor shows it: from its start marker (its offset, or its loop's start when that is earlier)
/// to its end (offset plus length) or, looping, its loop's end. Each transient there without a
/// marker near it gets one first, pinned where its sound plays now; then every marker in the
/// range moves with its sound. A marker that would land on or past its neighbour stays (a new one
/// is left out). One undo step.
pub(crate) fn quantize_warp_markers(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let step = crate::notes::quantize_step(&session.project, params)?;
    let args = Args::new(params);
    let amount = args.opt_f64("amount")?.unwrap_or(100.0);
    if !(0.0..=100.0).contains(&amount) {
        return Err(format!("amount must be 0 to 100 percent, got {amount}").into());
    }
    let amount = amount / 100.0;
    let (start, end) = (args.opt_f64("start")?, args.opt_f64("end")?);
    let (at, clip, region) = warp_clip(session, params)?;
    let (start, end) = (start.unwrap_or_else(|| played(&clip).0), end.unwrap_or_else(|| played(&clip).1));
    if !(start.is_finite() && end.is_finite() && start < end) {
        return Err(format!("start ({start}) must be before end ({end})").into());
    }
    let inside = |beat: f64| beat >= start - SAME_MARKER && beat <= end + SAME_MARKER;
    let markers = marker_list(&clip)?;
    let mapping = crate::audio_timing::Mapping::of(&clip.audio, session.project.transport.tempo_bpm);
    let Some(mapping @ crate::audio_timing::Mapping::Warp(_)) = mapping else {
        return Err("the clip's warp markers must rise in beats and in seconds".into());
    };
    let transients = note_starts(session, params, &region)?;
    // (marker, whether it was there before)
    let mut all: Vec<(suhina_model::WarpMarker, bool)> = markers.iter().map(|m| (*m, true)).collect();
    let times = audio_times(&markers);
    for seconds in transients {
        if all.len() >= MAX_MARKERS {
            break;
        }
        if near_marker(&times, seconds) {
            continue;
        }
        let beat = mapping.beat(seconds);
        if beat.is_finite() && inside(beat) {
            all.push((suhina_model::WarpMarker { time: beat, audio_time: seconds }, false));
        }
    }
    all.sort_by(|a, b| a.0.time.total_cmp(&b.0.time));
    let to = |beat: f64| {
        if !inside(beat) {
            return beat;
        }
        let nearest = (beat / step).round() * step;
        beat + (nearest - beat) * amount
    };
    let (kept, moved) = quantized(&all, to)?;
    let mut answer = store_markers(session, at, &clip, &region, kept)?;
    if let Some(map) = answer.as_object_mut() {
        map.insert("moved".into(), json!(moved));
    }
    Ok(answer)
}

/// The content beats from where `clip` starts playing its content to where it stops: its offset
/// (or its loop's start, when earlier) to its offset plus length (or its loop's end, looping).
fn played(clip: &Clip) -> (f64, f64) {
    match clip.loop_range.filter(|r| r.end > r.start) {
        Some(range) => (clip.offset.min(range.start), range.end),
        None => (clip.offset, clip.offset + clip.length),
    }
}

/// The markers `all` (in beat order, each with whether the clip had it) moved to the beats `to`
/// gives them, and how many moved. Two that land on one line: a new marker is left out; one the
/// clip had stays where it was, and every marker before it that moved onto or over it goes back
/// to its own place ([`make_room`]). Fails, rather than saving markers the next read would merge,
/// when two end up no further apart than [`SAME_MARKER`] or out of order in seconds.
fn quantized(
    all: &[(suhina_model::WarpMarker, bool)],
    to: impl Fn(f64) -> f64,
) -> Result<(Vec<suhina_model::WarpMarker>, usize), CommandError> {
    // Each kept marker with the beat it had before the move and whether the clip had it.
    let mut kept: Vec<(suhina_model::WarpMarker, f64, bool)> = Vec::with_capacity(all.len());
    for &(marker, was_there) in all {
        let target = to(marker.time);
        let after = |kept: &[(suhina_model::WarpMarker, f64, bool)], time: f64| {
            kept.last().is_none_or(|(last, _, _)| time > last.time + SAME_MARKER && marker.audio_time > last.audio_time)
        };
        if after(&kept, target) {
            kept.push((
                suhina_model::WarpMarker { time: target, audio_time: marker.audio_time },
                marker.time,
                was_there,
            ));
            continue;
        }
        if !was_there {
            continue;
        }
        kept.push((marker, marker.time, true));
        make_room(&mut kept);
    }
    let moved = kept.iter().filter(|(m, from, _)| (m.time - from).abs() > SAME_MARKER).count();
    let kept: Vec<suhina_model::WarpMarker> = kept.into_iter().map(|(m, _, _)| m).collect();
    let apart = kept.windows(2).all(|w| matches!(w, [a, b] if b.time - a.time > SAME_MARKER));
    if !rising(&kept) || !apart || kept.len() < 2 {
        return Err("the markers could not be quantized without passing or meeting each other".into());
    }
    Ok((kept, moved))
}

/// Makes room before the last of `kept` (each a marker, the beat it had before the move and
/// whether the clip had it), a marker that stays at its own beat: walking back from it, each moved
/// marker it or a marker put back would meet or pass goes back to its own beat, however many of
/// them crowd there, and a new marker that still meets its neighbour at its own beat is left out.
/// Moves that still fit are kept. Where no order is left to find (two the clip had, unmoved and
/// meeting), it stops and [`quantized`] refuses.
fn make_room(kept: &mut Vec<(suhina_model::WarpMarker, f64, bool)>) {
    let before = |a: &suhina_model::WarpMarker, b: &suhina_model::WarpMarker| {
        b.time > a.time + SAME_MARKER && b.audio_time > a.audio_time
    };
    let mut i = kept.len().saturating_sub(1);
    // Whether `kept[i - 1]` went back to its own beat since it was checked against the one
    // before it.
    let mut put_back = false;
    while i > 0 {
        let (Some(&(a, a_from, a_had)), Some(&(b, _, b_had))) = (kept.get(i - 1), kept.get(i)) else {
            break;
        };
        if before(&a, &b) {
            if put_back {
                put_back = false;
                i -= 1;
                continue;
            }
            break;
        }
        if a.time.total_cmp(&a_from).is_ne() {
            if let Some(entry) = kept.get_mut(i - 1) {
                entry.0.time = a_from;
            }
            put_back = true;
        } else if !a_had {
            kept.remove(i - 1);
            put_back = false;
            i -= 1;
        } else if !b_had {
            kept.remove(i);
        } else {
            break;
        }
    }
}

/// `clip.removeWarpMarker`: takes away the marker at content beat `beat`. A warped clip keeps two.
pub(crate) fn remove_warp_marker(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let beat = marker_beat(params, "beat")?;
    let (at, clip, region) = warp_clip(session, params)?;
    let mut markers = marker_list(&clip)?;
    let index = markers
        .iter()
        .position(|m| (m.time - beat).abs() <= SAME_MARKER)
        .ok_or_else(|| format!("there is no warp marker at beat {beat}"))?;
    if markers.len() <= 2 {
        return Err("a warped clip keeps at least two warp markers".into());
    }
    markers.remove(index);
    store_markers(session, at, &clip, &region, markers)
}

/// `clip.resetWarp`: puts the clip's warp back to two markers, one at each end of the audio, so
/// the audio runs evenly. By default at the tempo the clip has, keeping where it came from (or the
/// project's, for a clip that is not warped, then a manual tempo); with `detect` at the tempo
/// found in the file's metadata, its name or its sound, as `clip.findTempo` reads them. The clip's start, length and loop stay where they are. The
/// list it replaces is never copied, so it also clears a list too long for the other warp marker
/// commands.
pub(crate) fn reset_warp(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let detect = Args::new(params).opt_bool("detect")?.unwrap_or(false);
    // Taken as the other warp marker commands take it, so one list can go to each of them, and
    // checked as they check it; the tempo is detected from the sound's beat (an autocorrelation of
    // its level's rises, `suhina_media::tempo::detect`), not from where its notes start.
    given_transients(params)?;
    let (at, region) = audio_place(session, params, "has warp markers")?;
    let clip = crate::notes::clip_at(&session.project, at).ok_or("the clip is missing")?;
    let (own, own_source) = (clip.audio.tempo().filter(|_| clip.audio.warped), clip.audio.tempo_source);
    let seconds = region
        .duration_seconds
        .filter(|s| s.is_finite() && *s > 0.0)
        .ok_or("the audio's length is not known, so its warp cannot be reset")?;
    let (bpm, source) = if detect {
        let path = PathBuf::from(region.absolute_file.as_deref().unwrap_or(&region.file));
        let data = session.audio().files.get(region.pool_key().as_ref()).cloned();
        let [metadata, name, detected] = tempo_candidates(&path, data.as_deref());
        [(metadata, TempoSource::Metadata), (name, TempoSource::Name), (detected, TempoSource::Detected)]
            .into_iter()
            .find_map(|(bpm, source)| bpm.map(|b| (b, source)))
            .ok_or("no tempo was found in the file's metadata, its name or its sound")?
    } else {
        match own {
            Some(bpm) => (bpm, own_source.unwrap_or(TempoSource::Manual)),
            // The project's tempo is no tempo of the file's: it is the user's, as a typed one.
            None => (session.project.transport.tempo_bpm, TempoSource::Manual),
        }
    };
    if !(bpm.is_finite() && CLIP_TEMPO_RANGE.contains(&bpm)) {
        return Err(format!("the tempo {bpm} is outside {CLIP_TEMPO_RANGE:?}").into());
    }
    let markers = vec![
        suhina_model::WarpMarker { time: 0.0, audio_time: 0.0 },
        suhina_model::WarpMarker { time: seconds * bpm / 60.0, audio_time: seconds },
    ];
    let clip = clip_mut(&mut session.project, at).ok_or("the clip is missing")?;
    // The old list is moved out, not copied: `before` is the audio as it was, for its end.
    let old = std::mem::replace(&mut clip.audio.warp_markers, markers);
    let mut before = clip.audio.clone();
    before.warp_markers = old;
    clip.audio.warped = true;
    clip.audio.tempo_source = Some(source);
    follow_audio_end(session, at, &before, &region)?;
    let clip = crate::notes::clip_at(&session.project, at).ok_or("the clip is missing")?;
    Ok(json!({ "clip": clip.id.0, "bpm": bpm, "source": source.name(), "markers": listed(&clip.audio.warp_markers) }))
}

/// A tempo source by the name the commands use.
fn source_named(params: &Value) -> Result<TempoSource, CommandError> {
    match Args::new(params).value("source") {
        None | Some(Value::Null) => Ok(TempoSource::Manual),
        Some(Value::String(name)) => TempoSource::from_name(name)
            .ok_or_else(|| format!("source must be one of metadata, name, detected or manual, got {name:?}").into()),
        Some(_) => Err("source must be a name: metadata, name, detected or manual".into()),
    }
}
