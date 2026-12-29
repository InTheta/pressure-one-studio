// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! One native effect schema for the Cloud renderer and saved desktop projects.

pub mod master;
pub mod returns;

use serde::Deserialize;
use suhina_engine::model::{Channel, ChannelRole, Project};

const RATE: u32 = 48_000;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Routing {
    master: master::Master,
    returns: Vec<returns::Return>,
    sends: Vec<Option<Vec<f64>>>,
}

/// Restore a validated web mix on a fresh project. The stem order determines
/// the sidechain indices. Keep the desktop Main identity and bypassed inserts.
pub fn restore(project: &mut Project, mut main: Channel, value: serde_json::Value) -> Result<()> {
    let routing: Routing = serde_json::from_value(value)?;
    if main.role != ChannelRole::Master
        || project.channels.len() != routing.sends.len()
        || project.channels.iter().any(|ch| ch.role != ChannelRole::Regular)
    {
        return Err("invalid stem order".into());
    }
    routing.master.build(project, true)?;
    if project.channels.last().is_some_and(|c| c.role == ChannelRole::Master) {
        main.devices = project.channels.pop().ok_or("missing Main")?.devices;
    }
    let first = project.channels.len();
    returns::apply(&routing.returns, routing.sends, project)?;
    for channel in &mut project.channels[first..] {
        channel.output = Some(main.id);
    }
    project.channels.push(main);
    Ok(())
}
