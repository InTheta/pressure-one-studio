// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded mobile controls only. Device names, parameter IDs and routing are worker-owned.
use super::Result;
use serde::Deserialize;
use suhina_engine::model::*;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Master {
    imager: Option<Imager>,
    maximizer: Option<Maximizer>,
    sidechain: Option<Sidechain>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Imager {
    width: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Maximizer {
    threshold: f64,
    ceiling: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidechain {
    source: usize,
    target: usize,
    threshold: f64,
}

fn builtin(id: &str, params: &[(&str, f64)]) -> Device {
    Device {
        params: params.iter().map(|&(name, value)| DeviceParam::new(name, value)).collect(),
        ..Device::new(id, DeviceKind::Builtin(id.into()))
    }
}

impl Master {
    pub(super) fn apply(self, project: &mut Project) -> Result<usize> {
        let mut latency = 0;
        // Stem channels are in saved track order, before the optional main bus.
        if let Some(key) = self.sidechain {
            if key.source == key.target || !(-48.0..=-6.0).contains(&key.threshold) {
                return Err("sidechain".into());
            }
            let source = project.channels.get(key.source).ok_or("source")?.id;
            let target = project.channels.get_mut(key.target).ok_or("target")?;
            let mut compressor =
                builtin("compressor", &[("threshold", key.threshold), ("ratio", 4.0), ("release", 0.15)]);
            compressor.inputs.push(DeviceInput::key(source, TapPoint::PostFader));
            target.devices.push(compressor);
        }
        let mut devices = Vec::new();
        if let Some(image) = self.imager {
            if !(0.0..=2.0).contains(&image.width) {
                return Err("width".into());
            }
            devices.push(builtin("imager", &[("midWidth", image.width), ("highWidth", image.width)]));
        }
        if let Some(limit) = self.maximizer {
            if !(-18.0..=-1.0).contains(&limit.threshold) || !(-3.0..=-0.1).contains(&limit.ceiling) {
                return Err("maximizer".into());
            }
            // The main insert delays the signal even when graph PDC reports zero.
            latency = usize::try_from(
                suhina_device_registry::create("maximizer", f64::from(super::RATE))
                    .ok_or("missing maximizer")?
                    .latency(),
            )?;
            devices.push(builtin("maximizer", &[("threshold", limit.threshold), ("ceiling", limit.ceiling)]));
        }
        if !devices.is_empty() {
            let id = ChannelId(u32::try_from(project.channels.len() + 1)?);
            project.channels.push(Channel { role: ChannelRole::Master, devices, ..Channel::new(id, "Main") });
        }
        Ok(latency)
    }
}
