// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Project edits shared by the desktop and portable command hosts.
use serde_json::{Value, json};
use suhina_model::{AutomationLane, Channel, Clip, Device, DeviceParam, Project, TrackId};

/// A set command's answer, saying `"automation": "off"` when the change turned the parameter's
/// lane off (#395).
pub(crate) fn with_override(mut answer: Value, off: bool) -> Value {
    if off && let Some(map) = answer.as_object_mut() {
        map.insert("automation".into(), json!("off"));
    }
    answer
}

/// The loudest a track's volume can be, in dB, and the floor `track.adjustVolume` stops at
/// (silence starts below it).
pub(crate) const MAX_VOLUME_DB: f64 = 6.0;

pub(crate) const MIN_VOLUME_DB: f64 = -150.0;

/// A volume in dB as a linear gain: silence at or below [`MIN_VOLUME_DB`].
pub(crate) fn gain_of_db(db: f64) -> f64 {
    if db < MIN_VOLUME_DB { 0.0 } else { 10f64.powf(db / 20.0) }
}

/// Linear gain to decibels, rounded to 0.01 dB; `None` (JSON null) for silence.
pub(crate) fn to_db(gain: f64) -> Option<f64> {
    (gain > 0.0).then(|| (20.0 * gain.log10() * 100.0).round() / 100.0)
}

/// A manual change to a parameter that follows a lane turns the lane off, so the value set by
/// hand holds until `automation.setEnabled` turns it on again. Returns whether it did.
pub(crate) fn override_lane(lanes: &mut [AutomationLane], matches: impl Fn(&AutomationLane) -> bool) -> bool {
    match lanes.iter_mut().find(|l| matches(l) && l.enabled && !l.points.is_empty()) {
        Some(lane) => {
            lane.enabled = false;
            true
        }
        None => false,
    }
}

pub(crate) fn set_gain(channel: &mut Channel, gain: f64) -> bool {
    channel.volume = gain;
    override_lane(&mut channel.automation, |l| l.param == suhina_model::automation::VOLUME)
}

pub(crate) fn set_value(device: &mut Device, id: &str, value: f64) -> bool {
    // Reading the project keeps the last duplicate.
    match device.params.iter_mut().rev().find(|p| p.id == id) {
        Some(stored) => stored.value = value,
        None => device.params.push(DeviceParam::new(id.to_owned(), value)),
    }
    override_lane(&mut device.automation, |l| l.param == id)
}

pub(crate) fn insert_moved(clips: &mut Vec<Clip>, clip: Clip) -> usize {
    let clip_id = clip.id;
    clips.push(clip);
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    clips.iter().position(|c| c.id == clip_id).unwrap_or_default()
}

pub(crate) fn resolve_track(p: &Project, value: Option<&Value>, key: &str) -> Result<TrackId, String> {
    match value {
        Some(Value::Number(n)) => {
            let id = n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("track id must be a whole number")?;
            p.tracks.iter().find(|t| t.id.0 == id).map(|t| t.id).ok_or_else(|| format!("track {id} does not exist"))
        }
        Some(Value::String(name)) => {
            // A name as the views show it ("2 MIDI" for "# MIDI", #946) or as it is written.
            let names: Vec<(TrackId, String, &str)> =
                p.tracks.iter().map(|t| (t.id, p.shown_track_name(t.id), t.name.as_str())).collect();
            let found = |same: &dyn Fn(&str) -> bool| -> Vec<TrackId> {
                let mut ids: Vec<TrackId> =
                    names.iter().filter(|(_, shown, written)| same(shown) || same(written)).map(|n| n.0).collect();
                ids.dedup();
                ids
            };
            let exact = found(&|n: &str| n == name.as_str());
            let matches = if exact.is_empty() { found(&|n: &str| n.eq_ignore_ascii_case(name)) } else { exact };
            match matches.as_slice() {
                [id] => Ok(*id),
                [] => Err(format!("no track named {name:?}; project.tracks lists them")),
                ids => {
                    let ids: Vec<String> = ids.iter().map(|id| id.0.to_string()).collect();
                    Err(format!("several tracks are named {name:?} (ids {}); use the track id", ids.join(", ")))
                }
            }
        }
        _ => Err(format!("{key} must be a track id or name")),
    }
}

pub(crate) fn resolve_track_or_main(p: &Project, value: Option<&Value>, key: &str) -> Result<TrackId, String> {
    let main = p.main_channel().is_some();
    match value {
        Some(Value::Number(n)) if main && n.as_u64() == Some(u64::from(TrackId::MAIN.0)) => Ok(TrackId::MAIN),
        Some(Value::String(name))
            if main
                && name.eq_ignore_ascii_case("main")
                && !p.tracks.iter().any(|t| t.name.eq_ignore_ascii_case(name)) =>
        {
            Ok(TrackId::MAIN)
        }
        _ => resolve_track(p, value, key),
    }
}

/// The `gesture` of a call: 1 to 128 bytes of text, or none.
pub(crate) fn gesture_of(params: &Value) -> Result<Option<&str>, crate::CommandError> {
    match crate::commands::Args::new(params).value("gesture") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() && s.len() <= 128 => Ok(Some(s.as_str())),
        Some(_) => Err("gesture must be 1 to 128 bytes of text".into()),
    }
}
