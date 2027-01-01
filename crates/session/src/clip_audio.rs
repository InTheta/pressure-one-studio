// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! An audio clip's own audio state set by commands: its gain envelope (ADR 0035) and the tempo its
//! audio is warped from (#824, `docs/spec/clip-panel.md` › Tempo). Every clip has its own; a clip
//! of the same audio elsewhere is left as it is (#742).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_model::{CLIP_TEMPO_RANGE, Clip, GAIN_POINT_RANGE, GainPoint, MAX_GAIN_POINTS, TempoSource};

use crate::commands::Args;
use crate::notes::{ClipAt, clip_mut, locate};
use crate::{CommandError, Session};

/// `clip.setEnvelope`: an audio clip's gain envelope, as pairs of a content beat and an offset in
/// dB from the clip's gain; an empty list clears it. Only this clip changes.
pub(crate) fn set_envelope(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let values = Args::new(params)
        .value("points")
        .and_then(Value::as_array)
        .ok_or("points must be a list of numbers: a beat and a dB for each point")?;
    if values.len() % 2 != 0 {
        return Err("points must come in pairs: a beat and a dB for each point".into());
    }
    if values.len() / 2 > MAX_GAIN_POINTS {
        return Err(format!("an envelope has at most {MAX_GAIN_POINTS} points").into());
    }
    let (low, high) = (*GAIN_POINT_RANGE.start(), *GAIN_POINT_RANGE.end());
    // Each point's curve to the next, as automation's: a bend from -1 to 1 or four numbers;
    // missing or null for a straight one.
    let curves = match Args::new(params).value("curves") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) if list.len() <= values.len() / 2 => list.clone(),
        Some(_) => return Err("curves must be a list with at most one curve for each point".into()),
    };
    let mut points = Vec::with_capacity(values.len() / 2);
    for (index, [beat, db]) in values.as_chunks::<2>().0.iter().enumerate() {
        let (Some(beat), Some(db)) = (beat.as_f64(), db.as_f64()) else {
            return Err("points must be numbers".into());
        };
        if !(beat.is_finite() && (0.0..=suhina_engine::MAX_START_BEAT).contains(&beat)) {
            return Err(
                format!("a point's beat must be from 0 to {}, got {beat}", suhina_engine::MAX_START_BEAT).into()
            );
        }
        if !(db.is_finite() && (low..=high).contains(&db)) {
            return Err(format!("a point's dB must be from {low} to +{high}, got {db}").into());
        }
        let curve = match curves.get(index) {
            None | Some(Value::Null) => None,
            Some(curve) => crate::automation::curve(&json!({ "curve": curve }))?,
        };
        points.push(GainPoint { beat, db, curve: curve.unwrap_or_default() });
    }
    // In beat order; points on one beat keep the order they were given in, so a step can be made.
    points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let points = merged(points);
    let (at, _, _) = audio_clip(session, params, "has a gain envelope")?;
    let clip = clip_mut(&mut session.project, at).ok_or("the clip is missing")?;
    clip.audio.gain_envelope = points;
    // Only the envelope changed: an arrangement clip's goes to the playing engine as a message.
    // An ARA clip's is applied by its host's chain, which only a new graph reaches.
    session.sync.envelope_edit = match at {
        ClipAt::Arrangement(lane, index) if clip.ara.is_none() => Some((lane, index)),
        _ => None,
    };
    let listed: Vec<f64> = clip.audio.gain_envelope.iter().flat_map(|p| [p.beat, p.db]).collect();
    let curves: Vec<[f64; 4]> = clip.audio.gain_envelope.iter().map(|p| p.curve.to_array()).collect();
    Ok(json!({ "clip": clip.id.0, "points": listed, "curves": curves }))
}

/// `points` (in beat order) with no two in one place: a point on the beat and dB of the one before
/// it is one point, with the later one's curve to the next. On one beat at most two are kept, the
/// first and the last, which draw a step; one between them would only sit on the step's edge.
fn merged(points: Vec<GainPoint>) -> Vec<GainPoint> {
    const SAME_BEAT: f64 = 1e-9;
    const SAME_DB: f64 = 1e-6;
    let mut out: Vec<GainPoint> = Vec::with_capacity(points.len());
    for point in points {
        let on_beat = |p: &GainPoint| (p.beat - point.beat).abs() <= SAME_BEAT;
        // Whether the two before it are on its beat already: it would be a third.
        let third = out.len() >= 2 && out.iter().rev().take(2).all(on_beat);
        match out.last_mut() {
            Some(last) if on_beat(last) && (last.db - point.db).abs() <= SAME_DB => last.curve = point.curve,
            // A third point on the beat replaces the second: the step goes from the first to it.
            Some(last) if third => *last = point,
            _ => out.push(point),
        }
    }
    out
}

/// The tempo of the file at `path` by each source: its metadata, its name, and detection in its
/// decoded audio `data`. Any of them may be missing.
pub(crate) fn tempo_candidates(path: &Path, data: Option<&suhina_engine::AudioData>) -> [Option<f64>; 3] {
    let info = suhina_media::info::sample_info(path).ok().and_then(|i| i.tempo);
    let metadata = info.filter(|t| t.source == suhina_media::info::TempoSource::Metadata).map(|t| t.bpm);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let name = suhina_media::info::tempo_from_name(stem);
    let detected = data.and_then(suhina_media::tempo::detect);
    [metadata, name, detected]
}

/// What each source says the tempo of clip `id`'s audio is (metadata, file name, detection), for
/// the clip panel's Find menu; `None` for a clip without audio or one that is not there.
pub fn clip_tempo_candidates(session: &Session, id: suhina_model::ClipId) -> Option<[Option<f64>; 3]> {
    let clip = session.project.all_clips().find(|c| c.id == id)?;
    let track = match session.project.clip_place(id)? {
        suhina_model::ClipPlace::Lane { lane, .. } => session.project.arrangement.lanes.get(lane)?.track?,
        suhina_model::ClipPlace::Slot { column, .. } => session.project.launcher.columns.get(column)?.track,
    };
    let region = crate::audio_timing::region_on(&session.project, clip.content, track)?;
    let path = PathBuf::from(region.absolute_file.as_deref().unwrap_or(&region.file));
    let data = session.audio().files.get(region.pool_key().as_ref()).cloned();
    Some(tempo_candidates(&path, data.as_deref()))
}

/// `clip.findTempo`: what each source says the clip's audio tempo is, in the order a drop reads
/// them (its metadata, its name, detection), and the tempo the clip has now with its source. A
/// source that finds nothing says null. Changes nothing.
pub(crate) fn find_tempo(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (_, clip, region) = audio_clip(session, params, "has a tempo")?;
    let path = PathBuf::from(region.absolute_file.as_deref().unwrap_or(&region.file));
    let data = session.audio().files.get(region.pool_key().as_ref()).cloned();
    let [metadata, name, detected] = tempo_candidates(&path, data.as_deref());
    let found = [metadata, name, detected].into_iter().flatten().next();
    Ok(json!({
        "clip": clip.id.0,
        "metadata": metadata,
        "name": name,
        "detected": detected,
        "found": found,
        "bpm": clip.audio.tempo().filter(|_| clip.audio.warped),
        "source": clip.audio.tempo_source.map(TempoSource::name),
    }))
}

/// Two warp markers closer than this many beats are one.
const SAME_MARKER: f64 = 1e-6;
/// Most warp markers a clip keeps, as the engine reads them.
const MAX_MARKERS: usize = 100_000;

/// Two warp markers placed at transients are at least this many seconds apart in the file, and a
/// transient this close to a marker the clip has already gets none.
const TRANSIENT_GAP_SECONDS: f64 = 0.04;

/// How far, in seconds, a note's start found from its spectrum moves to an attack found from its
/// level: the level places an attack to the millisecond, the spectrum within a window's length.
const SNAP_SECONDS: f64 = 0.025;
/// Two transients a marker goes on are at least this far apart (as `note_onsets` keeps them).
pub(crate) const MARKER_GAP_SECONDS: f64 = 0.1;

/// The most cuts one `clip.splitAtTransients` makes.
const MAX_TRANSIENT_CUTS: usize = 1024;

/// `clip.splitAtTransients`: cuts an arrangement audio clip at every song position inside it
/// where a note start of its file plays, as `clip.split` cuts, in one undo step. No marker is
/// added. A clip none of whose note starts plays inside it is left as it is.
pub(crate) fn split_at_transients(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (at, clip, region) = audio_clip(session, params, "is split at its transients")?;
    if !matches!(at, ClipAt::Arrangement(..)) {
        return Err("only an arrangement clip is split at its transients, not a slot's clip".into());
    }
    let (mapping, rate) = timing(session, &clip)?;
    let (start, end) = (clip.start, clip.start + clip.length);
    let edge = crate::editing::MIN_PART;
    let too_many = || {
        CommandError::from(format!(
            "the clip plays more than {MAX_TRANSIENT_CUTS} note starts: split a shorter clip at its transients"
        ))
    };
    let mut ats: Vec<f64> = Vec::new();
    for seconds in note_starts(session, params, &region)? {
        for position in plays_at(&clip, rate, mapping.beat(seconds), MAX_TRANSIENT_CUTS + 1) {
            if position > start + edge && position < end - edge {
                ats.push(position);
            }
        }
        // Two note starts can play at one position only where the loop wraps, so the list is
        // near its final length here: stop before a hostile clip grows it further.
        if ats.len() > 2 * MAX_TRANSIENT_CUTS {
            return Err(too_many());
        }
    }
    ats.sort_by(f64::total_cmp);
    ats.dedup_by(|a, b| (*a - *b).abs() < edge);
    if ats.len() > MAX_TRANSIENT_CUTS {
        return Err(too_many());
    }
    if ats.is_empty() {
        return Ok(json!({ "clips": [clip.id.0], "ats": ats }));
    }
    crate::editing::split_at(session, &json!({ "clip": clip.id.0 }), ats)
}

include!("shared_clip_audio.rs");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_named_with_its_tempo_has_that_tempo_by_name() {
        let [metadata, name, detected] = tempo_candidates(Path::new("does-not-exist/drums_96bpm.wav"), None);
        assert_eq!((metadata, name, detected), (None, Some(96.0), None));
    }

    /// Mono audio at 44.1 kHz: a quiet hiss with a decaying burst of `amplitude` at each `(second,
    /// amplitude)` and, from `swell.0` on, a held tone of `swell.1` that grows by a tenth at
    /// `swell.2`.
    fn sound(seconds: f64, bursts: &[(f64, f32)], swell: (f64, f32, f64)) -> suhina_engine::AudioData {
        let rate = 44_100u32;
        let frames = (seconds * f64::from(rate)) as usize;
        let mut seed = 1u32;
        let samples = (0..frames)
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let mut v = (f64::from(seed >> 8) / f64::from(1u32 << 24) - 0.5) as f32 * 0.002;
                for (at, amplitude) in bursts {
                    if t >= *at {
                        let age = (t - at) as f32;
                        v += amplitude * (-age * 40.0).exp() * (age * 2.0 * std::f32::consts::PI * 220.0).sin();
                    }
                }
                if t >= swell.0 {
                    let level = if t >= swell.2 { swell.1 * 1.1 } else { swell.1 };
                    v += level * (t as f32 * 2.0 * std::f32::consts::PI * 330.0).sin();
                }
                v
            })
            .collect();
        suhina_engine::AudioData { sample_rate: rate, channels: 1, samples }
    }

    /// Legato notes every 160 ms, each starting as the one before it fades to a dip (as a soft
    /// synth arpeggio does): a marker on each, though the 40 ms before a note are still loud.
    #[test]
    fn notes_that_start_out_of_the_fade_of_the_one_before_get_markers() {
        let rate = 44_100u32;
        let note = 0.16;
        let samples: Vec<f32> = (0..(rate as usize * 2))
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                let age = (t % note) / note;
                // Up in 10 ms, held, down over the last third to a fifth of the level.
                let level = if age < 0.06 {
                    0.2 + 0.8 * age / 0.06
                } else if age > 0.66 {
                    1.0 - 0.8 * (age - 0.66) / 0.34
                } else {
                    1.0
                };
                (level * 0.3 * (t * 2.0 * std::f64::consts::PI * 440.0).sin()) as f32
            })
            .collect();
        let found = transient_seconds(&suhina_engine::AudioData { sample_rate: rate, channels: 1, samples });
        let notes = (1..12).map(|k| k as f64 * note);
        let missed: Vec<f64> = notes.filter(|at| !found.iter().any(|s| (s - at).abs() < 0.02)).collect();
        assert!(missed.len() <= 1, "missed {missed:?} of {found:?}");
    }

    /// A new marker rolled back to its own beat, just past where the marker before it moved, would
    /// be saved within `SAME_MARKER` of it and merged by the next read: the quantize is refused.
    #[test]
    fn a_quantize_that_leaves_two_markers_on_one_beat_puts_back_the_one_that_moved() {
        let at = |time: f64, audio_time: f64| suhina_model::WarpMarker { time, audio_time };
        // The first moves to 1.0; the new one (1.0000005) to 1.2; the last (not in the range)
        // stays at 1.1, before 1.2, so the new one goes back to 1.0000005, where the first would
        // land on it: the first goes back to its own beat too, and nothing moves.
        let all = [(at(0.5, 0.25), true), (at(1.000_000_5, 0.5), false), (at(1.1, 0.55), true)];
        let to = |beat: f64| match beat {
            b if b < 0.6 => 1.0,
            b if b < 1.05 => 1.2,
            b => b,
        };
        let (kept, moved) = quantized(&all, to).unwrap();
        let beats: Vec<f64> = kept.iter().map(|m| m.time).collect();
        assert_eq!((beats, moved), (vec![0.5, 1.000_000_5, 1.1], 0));
        // Two the clip had, both unmoved on one beat, leave no order to find: refused.
        let all = [(at(1.0, 0.25), true), (at(1.000_000_5, 0.5), true)];
        assert!(quantized(&all, |b| b).is_err());
        // Further apart, they are kept: the first moved, the new one back at its own beat.
        let all = [(at(0.5, 0.25), true), (at(1.01, 0.5), false), (at(1.1, 0.55), true)];
        let (kept, moved) = quantized(&all, to).unwrap();
        let beats: Vec<f64> = kept.iter().map(|m| m.time).collect();
        assert_eq!((beats, moved), (vec![1.0, 1.01, 1.1], 1));
    }

    #[test]
    fn markers_go_on_clear_attacks_only_and_the_stronger_of_two_close_ones() {
        // Clear attacks at 0.5 and 1.0 s, a weaker one 30 ms after the second, and a held tone
        // from 1.6 s that swells by a tenth (under 1 dB) at 2.2 s.
        let data = sound(3.0, &[(0.5, 0.8), (1.0, 0.8), (1.03, 0.3)], (1.6, 0.4, 2.2));
        let found = transient_seconds(&data);
        let near = |at: f64| found.iter().filter(|s| (*s - at).abs() < 0.002).count();
        assert_eq!((near(0.5), near(1.0)), (1, 1), "{found:?}");
        assert!(found.iter().all(|s| (s - 1.03).abs() > 0.01 && (s - 2.2).abs() > 0.01), "{found:?}");
        assert!(found.windows(2).all(|w| w[1] - w[0] >= MARKER_GAP_SECONDS), "{found:?}");
    }
}
