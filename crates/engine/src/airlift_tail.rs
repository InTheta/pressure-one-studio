// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The end of AirLift's repeats in a file rendered from the whole arrangement
//! (`docs/spec/export.md` › The engine's promises).

use suhina_model::{DeviceKind, Project, walk_devices};

use crate::freeze::TAIL_SILENCE;

/// How late the last repeat of AirLift's Throw is: three dotted eighths at 40 BPM, the slowest
/// tempo it follows. Its other modes end sooner.
const AIRLIFT_TAIL_SECONDS: f64 = 3.0 * 45.0 / 40.0;

/// Frames to render past [`crate::Renderer::length`], whose two seconds end before a slow Throw
/// does. 0 without an AirLift that is on. [`cut_silent_tail`] then drops what was not needed.
pub fn airlift_tail(project: &Project, sample_rate: u32) -> usize {
    let on = project.channels.iter().any(|channel| {
        walk_devices(&channel.devices)
            .iter()
            .any(|(_, device)| device.enabled && matches!(&device.kind, DeviceKind::Builtin(id) if id == "airlift"))
    });
    if on { (AIRLIFT_TAIL_SECONDS * f64::from(sample_rate)).ceil() as usize } else { 0 }
}

/// Cuts interleaved stereo `samples` after their last sound, never shorter than `frames`.
pub fn cut_silent_tail(samples: &mut Vec<f32>, frames: usize) {
    // A sample that is not a number is not silence.
    let sound = samples.iter().rposition(|s| s.is_nan() || s.abs() >= TAIL_SILENCE).map_or(0, |at| at / 2 + 1);
    samples.truncate(sound.max(frames).saturating_mul(2));
}
