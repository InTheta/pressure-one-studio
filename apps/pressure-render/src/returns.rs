// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Return channels: post-fader sends into an engine return that runs one fully wet effect.
//! site/mobile/returns.mjs holds the same limits and plays the same routing in the browser.
use super::Result;
use serde::Deserialize;
use std::collections::BTreeMap;
use suhina_engine::model::*;

const LIMIT: usize = 4;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Return {
    #[serde(rename = "type")]
    kind: String,
    gain: f64,
    mute: bool,
    params: BTreeMap<String, f64>,
}

/// A saved control: its name, the device parameters it sets and its range.
type Control = (&'static str, &'static [&'static str], f64, f64);

const REVERB: [Control; 2] = [("decay", &["decay"], 0.2, 10.0), ("predelay", &["predelay"], 0.001, 0.25)];
const DELAY: [Control; 2] = [("time", &["timeLeft", "timeRight"], 0.02, 2.0), ("feedback", &["feedback"], 0.0, 0.9)];

fn device(kind: &str, params: &BTreeMap<String, f64>) -> Result<Device> {
    // A return adds only the effect. The dry sound is already in the mix. The browser's delay
    // repeats the sound unfiltered and in seconds, so this one does too.
    let (controls, fixed): (&[Control], &[(&str, f64)]) = match kind {
        "reverb" => (&REVERB, &[("mix", 1.0)]),
        "delay" => (&DELAY, &[("mix", 1.0), ("syncLeft", 0.0), ("syncRight", 0.0), ("filter", 0.0)]),
        _ => return Err("return type".into()),
    };
    if params.len() != controls.len() {
        return Err("return parameters".into());
    }
    let mut device = Device::new(kind, DeviceKind::Builtin(kind.into()));
    device.params.extend(fixed.iter().map(|&(name, value)| DeviceParam::new(name, value)));
    for (name, targets, min, max) in controls {
        let value = params.get(*name).copied().filter(|v| (*min..=*max).contains(v)).ok_or("return parameter")?;
        device.params.extend(targets.iter().map(|target| DeviceParam::new(*target, value)));
    }
    Ok(device)
}

/// Adds the returns after the channels already in `project`. `sends` holds each stem's levels in
/// saved order, one per return. Tells whether a return can sound after the last clip.
pub(super) fn apply(returns: &[Return], sends: Vec<Option<Vec<f64>>>, project: &mut Project) -> Result<bool> {
    if returns.len() > LIMIT {
        return Err("return limit".into());
    }
    let first = u32::try_from(project.channels.len() + 1)?;
    let ids: Vec<u32> = (first..).take(returns.len()).collect();
    let mut tail = false;
    for (stem, levels) in sends.into_iter().enumerate() {
        let Some(levels) = levels else { continue };
        if levels.len() != returns.len() || levels.is_empty() {
            return Err("send count".into());
        }
        let channel = project.channels.get_mut(stem).ok_or("send source")?;
        for ((level, bus), id) in levels.into_iter().zip(returns).zip(&ids) {
            if !(0.0..=1.0).contains(&level) {
                return Err("send level".into());
            }
            if level > 0.0 {
                tail |= !bus.mute && bus.gain > 0.0;
                channel.sends.push(Send { target: ChannelId(*id), level, pre_fader: false });
            }
        }
    }
    for (bus, id) in returns.iter().zip(ids) {
        if !(0.0..=1.5).contains(&bus.gain) {
            return Err("return gain".into());
        }
        project.tracks.push(Track {
            content: ContentKinds { notes: false, audio: false },
            channel: Some(ChannelId(id)),
            ..Track::new(TrackId(id), "Return")
        });
        project.channels.push(Channel {
            role: ChannelRole::Effect,
            volume: bus.gain,
            mute: bus.mute,
            devices: vec![device(&bus.kind, &bus.params)?],
            ..Channel::new(ChannelId(id), "Return")
        });
    }
    Ok(tail)
}
