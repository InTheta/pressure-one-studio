// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded mobile controls only. Device names, parameter IDs and routing are worker-owned.
use super::Result;
use serde::Deserialize;
use suhina_engine::model::*;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Master {
    #[serde(default)]
    chain: Vec<Insert>,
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

use suhina_device_api::{DeviceInfo, ParamKind, Role};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Insert {
    id: String,
    params: std::collections::BTreeMap<String, f64>,
    bypass: bool,
    reference: Option<usize>,
    modulate: Option<String>,
}

fn available(info: &DeviceInfo) -> bool {
    info.role == Role::Effect
        && !suhina_device_registry::is_file_device(&info.id)
        && suhina_device_registry::listed_in_browser(&info.id)
}

pub fn catalog() -> serde_json::Value {
    use serde_json::json;
    let devices:Vec<_>=suhina_device_registry::DEVICES.iter().filter(|d|available(d)).map(|d|{
 let params:Vec<_>=d.params.iter().map(|p|{
 let choices=match &p.kind{ParamKind::Choice(labels)=>labels.iter().collect(),ParamKind::Toggle=>vec!["Off","On"],_=>vec![]};
 json!({"id":p.id,"name":p.name,"group":p.group,"min":p.min,"max":p.max,"default":p.default,"integer":!matches!(p.kind,ParamKind::Continuous(_)),"choices":choices})
 }).collect();
 json!({"id":d.id,"name":d.name,"params":params})
 }).collect();
    json!(devices)
}

/// Effects that go on sounding after their input ends.
pub const TAILS: [&str; 4] = ["reverb", "delay", "dub-roll", "airlift"];

pub struct Applied {
    /// Frames the main chain delays the mix by.
    pub latency: usize,
    /// Whether an active insert rings on after the last clip.
    pub tail: bool,
}

impl Master {
    pub fn apply(self, project: &mut Project) -> Result<Applied> {
        self.build(project, false)
    }

    pub(crate) fn build(self, project: &mut Project, keep_bypassed: bool) -> Result<Applied> {
        let mut latency = 0;
        let mut tail = false;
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
        let mut mappings = Vec::new();
        if self.chain.len() > 12 {
            return Err("insert limit".into());
        }
        for insert in self.chain {
            let info = suhina_device_registry::info(&insert.id).filter(|d| available(d)).ok_or("unavailable effect")?;
            let target = match insert.modulate.as_deref() {
                None => None,
                Some(param) if insert.id == "lfo" => Some((
                    param,
                    match param {
                        "balance" => 0.5,
                        "width" => 0.2,
                        "gain" => 0.05,
                        _ => return Err("invalid modulation target".into()),
                    },
                )),
                _ => return Err("only LFO can modulate a parameter".into()),
            };
            let mut device = builtin(&insert.id, &[]);
            if let Some(index) = insert.reference {
                if insert.id != "match-eq" {
                    return Err("reference only supported on Match EQ".into());
                }
                let source = project.channels.get(index).ok_or("reference track")?.id;
                device.inputs.push(DeviceInput::key(source, TapPoint::PostFader));
            }
            let mut processor = suhina_device_registry::create(&insert.id, f64::from(super::RATE)).ok_or("effect")?;
            for (key, value) in insert.params {
                let i = info.param_index(&key).ok_or("parameter")?;
                let p = &info.params[i];
                if !(p.min..=p.max).contains(&value)
                    || (!matches!(p.kind, ParamKind::Continuous(_)) && value.fract() != 0.0)
                {
                    return Err("parameter range".into());
                }
                processor.set_param(i, value);
                device.params.push(DeviceParam::new(&key, value));
            }
            if !insert.bypass {
                latency += usize::try_from(processor.latency())?;
                tail |= TAILS.contains(&insert.id.as_str());
                devices.push(device);
            } else if keep_bypassed {
                device.enabled = false;
                devices.push(device);
            }
            if let Some((param, span)) = target.filter(|_| !insert.bypass || keep_bypassed) {
                // Keep each LFO and its mapped Utility together when inserts move.
                mappings.push((devices.len() - 1, param.to_owned(), span));
                let mut utility = builtin("utility", &[]);
                utility.enabled = !insert.bypass;
                devices.push(utility);
            }
        }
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
            latency += usize::try_from(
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
        if !mappings.is_empty() {
            project.assign_ids()?;
            let devices = &project.channels.last().ok_or("missing Main")?.devices;
            for (index, param, max) in mappings {
                project.modulations.push(ModulationMapping {
                    source: devices[index].id,
                    target: devices[index + 1].id,
                    param,
                    slot: 1,
                    min: 0.0,
                    max,
                    bipolar: true,
                });
            }
        }
        Ok(Applied { latency, tail })
    }
}
