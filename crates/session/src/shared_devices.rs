// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) fn is_plugin(kind: &DeviceKind) -> bool {
    matches!(
        kind,
        DeviceKind::Clap { .. }
            | DeviceKind::Vst3 { .. }
            | DeviceKind::Vst2 { .. }
            | DeviceKind::Au { .. }
            | DeviceKind::Au3 { .. }
            | DeviceKind::Faust { .. }
    )
}

/// The `device` index parameter, checked against the track's devices.
pub(crate) fn device_index(len: usize, params: &Value) -> Result<usize, CommandError> {
    let index = params
        .get("device")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("device must be a device index, from 0, as in track.devices")?;
    if index >= len {
        return Err(format!("the track has no device {index}; it has {len}").into());
    }
    Ok(index)
}

/// Names each track after its instrument when that changed (#946): a track whose name is the
/// one new tracks take ("# MIDI", "# Audio") or its previous instrument's takes the new
/// instrument's name with the track's number ("# FM Synth", shown "3 FM Synth"), and the new
/// tracks' name again when it has none left. A name the user chose stays. Runs after every
/// device command, in the same undo step.
pub(crate) fn follow_instruments(session: &mut Session, before: &suhina_model::Project) {
    use crate::device_groups::{Kind, kind_of};
    let instrument = |session: &Session, devices: &[Device]| {
        devices.iter().find(|d| kind_of(session, d) == Kind::Instrument).map(|d| d.name.clone())
    };
    let mut renames = Vec::new();
    for track in &session.project.tracks {
        let now = session.project.channel_of_track(track.id).map(|c| c.devices.as_slice()).unwrap_or_default();
        let was = before.channel_of_track(track.id).map(|c| c.devices.as_slice()).unwrap_or_default();
        let (now, was) = (instrument(session, now), instrument(session, was));
        if now == was {
            continue;
        }
        let kind = if track.content.audio { "Audio" } else { "MIDI" };
        let default = suhina_model::names::new_track_name(kind);
        // The previous instrument's name, numbered or as an earlier build wrote it.
        let was_named =
            was.as_ref().is_some_and(|w| track.name == suhina_model::names::new_track_name(w) || *w == track.name);
        if track.name == default || was_named {
            renames.push((track.id, now.map_or(default, |n| suhina_model::names::new_track_name(&n))));
        }
    }
    for (track, name) in renames {
        if let Some(t) = session.project.tracks.iter_mut().find(|t| t.id == track) {
            t.name.clone_from(&name);
        }
        if let Some(channel) = session.project.channel_of_track_mut(track) {
            channel.name = name;
        }
    }
}

/// An instrument added with a preset names its track after the preset, not the device: a track
/// [`follow_instruments`] just named after the instrument ("# FM Synth") takes the preset's
/// name ("# Bass"). Runs after `device.add`, in the same undo step; a name the user chose stays.
pub(crate) fn follow_preset(session: &mut Session, params: &Value, result: &Value) {
    let (Some(preset), Some(id)) = (result["preset"].as_str(), result["id"].as_str()) else { return };
    let device_name = if id == "drum-kit" {
        let Some(name) = result["name"].as_str() else { return };
        name.to_owned()
    } else {
        let Some(info) = suhina_device_registry::info(id).filter(|i| i.role == Role::Instrument) else { return };
        info.name.to_string()
    };
    let Ok(track) = crate::commands::track_id(&session.project, params) else { return };
    let (from, to) = (suhina_model::names::new_track_name(&device_name), suhina_model::names::new_track_name(preset));
    if preset.trim().is_empty() || !session.project.track(track).is_some_and(|t| t.name == from) {
        return;
    }
    if let Some(t) = session.project.tracks.iter_mut().find(|t| t.id == track) {
        t.name.clone_from(&to);
    }
    if let Some(channel) = session.project.channel_of_track_mut(track) {
        channel.name = to;
    }
}

/// The shown name of a device added from a preset: the preset's own name, clipped to
/// [`MAX_DEVICE_NAME`] characters, or `fallback` when the preset names none. A plain device,
/// without a preset, keeps its own name.
pub(crate) fn preset_device_name(preset: &str, fallback: &str) -> String {
    let preset = preset.trim();
    if preset.is_empty() { fallback.to_owned() } else { preset.chars().take(MAX_DEVICE_NAME).collect() }
}

/// Why a built-in parameter cannot be automated, if it cannot: passing state, or a parameter
/// that decides the device's delay when the graph is built. The parameter's
/// [`suhina_device_api::ParamInfo`] says whether it is automatable; this names the reason for
/// the ones that are not.
pub(crate) fn automation_refusal(id: &str, param: &str) -> Option<&'static str> {
    let info = suhina_device_registry::info(id)?;
    let parameter = info.params.iter().find(|p| p.id == param)?;
    if parameter.automatable {
        return None;
    }
    Some(match (id, param) {
        ("eq", "audition" | "auditionLevel" | "auditionKind") => {
            "the EQ's audition cannot be automated: device.audition sets it while a band is held"
        }
        ("eq", "spectralWay" | "spectralResolution") => {
            "the EQ's spectral way and resolution set its delay and cannot be automated"
        }
        ("bus-compressor", "oversample") => "the Bus Compressor's oversampling sets its delay and cannot be automated",
        _ => "this parameter cannot be automated",
    })
}
