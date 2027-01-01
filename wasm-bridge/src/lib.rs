// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The desktop engine for a browser worker.
//!
//! The page writes into the buffer `input` returns, calls a function, and reads the buffer that
//! `output` and `output_length` describe. The module has no files, no network and no threads:
//! the worker answers every system call it could make.
#[allow(dead_code)]
mod commands;
#[allow(dead_code)]
mod host;
use host::*;
#[allow(dead_code)]
#[path = "../../crates/session/src/commands/args.rs"]
mod args;
#[allow(dead_code)]
#[path = "../../crates/session/src/audio_timing.rs"]
mod audio_timing;
#[allow(dead_code)]
#[path = "../../crates/session/src/automation.rs"]
mod automation;
#[allow(dead_code)]
#[path = "../../crates/session/src/clip_color.rs"]
mod clip_color;
#[allow(dead_code)]
#[path = "../../crates/session/src/clip_edges.rs"]
mod clip_edges;
#[allow(dead_code)]
#[path = "../../crates/session/src/clip_shape.rs"]
mod clip_shape;
#[allow(dead_code)]
#[path = "../../crates/session/src/colors.rs"]
mod colors;
#[allow(dead_code)]
#[path = "../../crates/session/src/named.rs"]
mod named;
#[allow(dead_code)]
#[path = "../../crates/session/src/notes.rs"]
mod notes;
#[allow(dead_code)]
#[path = "../../crates/session/src/sends.rs"]
mod sends;
#[allow(dead_code)]
#[path = "../../crates/session/src/take_carry.rs"]
mod take_carry;
#[allow(dead_code)]
#[path = "../../crates/session/src/tempo.rs"]
mod tempo;

pub mod decode;
#[path = "../../crates/session/src/portable.rs"]
mod portable;
pub mod session;
pub mod view;

use session::{Mix, OpenError, Session as RenderSession};
use std::cell::RefCell;
use suhina_engine::LaunchCommand;

/// The most frames one `render` gives.
const MAX_FRAMES: usize = 4096;
/// The largest archive the service stores.
const MAX_INPUT: usize = 256 * 1024 * 1024;

#[derive(Default)]
struct Bridge {
    session: Option<RenderSession>,
    input: Vec<u8>,
    output: Vec<u8>,
    sound: Vec<f32>,
    levels: Vec<f32>,
}

thread_local! {
    static BRIDGE: RefCell<Bridge> = RefCell::default();
}

fn with<T>(work: impl FnOnce(&mut Bridge) -> T) -> T {
    BRIDGE.with(|bridge| work(&mut bridge.borrow_mut()))
}

fn session<T: Default>(work: impl FnOnce(&mut RenderSession) -> T) -> T {
    with(|bridge| bridge.session.as_mut().map(work).unwrap_or_default())
}

// Exporting a name is all that is unsafe here: every pointer goes out and none comes in.
#[allow(unsafe_code)]
mod exports {
    use super::*;

    /// Makes room for `length` bytes and says where they go. 0 when there is no room.
    #[unsafe(no_mangle)]
    pub extern "C" fn input(length: usize) -> usize {
        with(|bridge| {
            bridge.input = Vec::new();
            if length > MAX_INPUT || bridge.input.try_reserve_exact(length).is_err() {
                return 0;
            }
            bridge.input.resize(length, 0);
            bridge.input.as_mut_ptr() as usize
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn output() -> usize {
        with(|bridge| bridge.output.as_ptr() as usize)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn output_length() -> usize {
        with(|bridge| bridge.output.len())
    }

    /// Opens the project document in the input, to hold at most `limit` bytes of decoded audio.
    /// 0 opened, 1 not a project, 2 saved by a newer version.
    #[unsafe(no_mangle)]
    pub extern "C" fn open_project(limit: usize) -> u32 {
        with(|bridge| {
            bridge.session = None;
            let document = std::mem::take(&mut bridge.input);
            match RenderSession::open(&document, limit) {
                Ok(session) => {
                    bridge.session = Some(session);
                    0
                }
                Err(OpenError::Invalid) => 1,
                Err(OpenError::Newer) => 2,
            }
        })
    }

    /// Puts the project as JSON in the output.
    #[unsafe(no_mangle)]
    pub extern "C" fn view_project() {
        with(|bridge| {
            let view = bridge.session.as_ref().map(|s| s.view().to_string().into_bytes());
            bridge.output = view.unwrap_or_default();
        });
    }

    #[cfg(target_arch = "wasm32")]
    #[unsafe(no_mangle)]
    pub extern "C" fn register_source(index: usize, frames: usize, page: usize) -> u32 {
        u32::from(session(|s| s.register(index, frames, page)))
    }

    #[cfg(target_arch = "wasm32")]
    #[unsafe(no_mangle)]
    pub extern "C" fn supply(index: usize, first: usize) -> u32 {
        with(|bridge| {
            let bytes = std::mem::take(&mut bridge.input);
            let Some(cache) = bridge.session.as_ref().and_then(|s| s.cache(index)) else { return 0 };
            u32::from(decode::decode(bytes, "flac", 32 << 20).is_ok_and(|data| cache.supply(first, data)))
        })
    }

    #[cfg(target_arch = "wasm32")]
    #[unsafe(no_mangle)]
    pub extern "C" fn missing(index: usize, field: u32) -> usize {
        session(|s| s.cache(index).map_or(0, |c| if field == 0 { c.misses().0 } else { c.misses().1 }))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn execute_command() -> u32 {
        with(|bridge| {
            let input = std::mem::take(&mut bridge.input);
            let result = serde_json::from_slice(&input)
                .map_err(|_| "invalid-request")
                .and_then(|request| bridge.session.as_mut().ok_or("no-session")?.execute(&request));
            let ok = result.is_ok();
            bridge.output = match result {
                Ok(value) => value.to_string(),
                Err(error) => serde_json::json!({"error":error}).to_string(),
            }
            .into_bytes();
            u32::from(ok)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn clip_map() -> u32 {
        with(|bridge| {
            bridge.output = bridge.session.as_ref().map(|s| s.clip_map().to_string().into_bytes()).unwrap_or_default();
            u32::from(!bridge.output.is_empty())
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn save_document() -> u32 {
        with(|bridge| {
            bridge.output = bridge.session.as_ref().map(|s| s.document().into_bytes()).unwrap_or_default();
            u32::from(!bridge.output.is_empty())
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn unload_player() {
        session(|s| s.unload_player());
    }

    /// Loads sample `index` from the input (kind 1 WAV, 2 MP3, 3 FLAC) and puts its overview in
    /// the output. 0 loaded or not needed, 1 unreadable, 2 past the memory allowed.
    #[unsafe(no_mangle)]
    pub extern "C" fn load_sample(index: usize, kind: u32) -> u32 {
        with(|bridge| {
            let bytes = std::mem::take(&mut bridge.input);
            bridge.output = Vec::new();
            let extension = match kind {
                1 => "wav",
                2 => "mp3",
                _ => "flac",
            };
            match bridge.session.as_mut().map(|session| session.load(index, extension, bytes)) {
                Some(Ok(overview)) => {
                    bridge.output = overview;
                    0
                }
                Some(Err(decode::Failure::Memory)) => 2,
                _ => 1,
            }
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn start_engine(rate: u32) -> u32 {
        u32::from(session(|s| s.start(rate)))
    }

    /// Export with the CLI tone policy. Returns latency in frames, or -1 on failure.
    #[unsafe(no_mangle)]
    pub extern "C" fn start_export(rate: u32) -> i32 {
        session(|s| s.start_export(rate)).and_then(|n| i32::try_from(n).ok()).unwrap_or(-1)
    }

    /// Renders `frames` frames and says where they are, as interleaved stereo floats.
    #[unsafe(no_mangle)]
    pub extern "C" fn render(frames: usize) -> usize {
        with(|bridge| {
            bridge.sound.resize(frames.min(MAX_FRAMES) * 2, 0.0);
            match &mut bridge.session {
                Some(session) => session.render(&mut bridge.sound),
                None => bridge.sound.fill(0.0),
            }
            bridge.sound.as_ptr() as usize
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn playhead() -> f64 {
        session(|s| s.beat())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn play() {
        session(|s| s.command(LaunchCommand::Play));
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn halt() {
        session(|s| s.command(LaunchCommand::StopHere));
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn seek_to(beat: f64) {
        session(|s| s.command(LaunchCommand::SetPosition { beat }));
    }

    /// Repeats `start` to `end`, or plays through when they are equal.
    #[unsafe(no_mangle)]
    pub extern "C" fn repeat(start: f64, end: f64) -> u32 {
        u32::from(session(|s| s.repeat((start != end).then_some((start, end)))))
    }

    /// Changes a strip: `what` is 0 volume, 1 pan, 2 mute, 3 solo.
    #[unsafe(no_mangle)]
    pub extern "C" fn mix(track: u32, what: u32, value: f64) -> u32 {
        let change = match what {
            0 => Mix::Volume(value),
            1 => Mix::Pan(value),
            2 => Mix::Mute(value != 0.0),
            _ => Mix::Solo(value != 0.0),
        };
        u32::from(session(|s| s.mix(track, change)))
    }

    /// Where the strips' levels are: two floats for each, in the view's order.
    #[unsafe(no_mangle)]
    pub extern "C" fn levels() -> usize {
        with(|bridge| {
            let Bridge { session, levels, .. } = bridge;
            if let Some(session) = session {
                session.levels(levels);
            }
            levels.as_ptr() as usize
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn levels_length() -> usize {
        with(|bridge| bridge.levels.len())
    }
}
#[allow(dead_code)]
#[path = "../../crates/session/src/automation_fit.rs"]
mod automation_fit;
#[allow(dead_code)]
#[path = "../../crates/session/src/automation_range.rs"]
mod automation_range;
#[cfg(feature = "probe")]
pub mod probe;
#[allow(dead_code)]
#[path = "../../crates/session/src/selection.rs"]
mod selection;
