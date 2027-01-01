// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Observed on the control thread. The renderer can run ahead of a stuck device,
//! and looping or quiet audio says nothing about device progress. Count reads
//! from the output ring, including silent reads, on every host.

use super::*;
use suhina_session::audio::OutputRecovery;

#[derive(Default)]
pub(super) struct Watchdog {
    observed: Option<(Instant, Instant, u64)>,
    pub(super) closing: bool,
    pub(super) returned: Option<(u32, Plugins)>,
}

impl Watchdog {
    fn stalled(&mut self, now: Instant, running: bool, info: &OutputInfo) -> bool {
        if !running || info.failed || info.sample_rate == 0 {
            self.observed = None;
            return false;
        }
        let cycle = info.render_diagnostics[0];
        let (last, changed, previous) = self.observed.get_or_insert((now, now, cycle));
        // A gap in observation (sleep, debugger, slow UI or project change) is
        // not evidence that the device stalled. Start a fresh observation.
        if *previous != cycle || now.saturating_duration_since(*last) > Duration::from_millis(750) {
            *changed = now;
            *previous = cycle;
        }
        *last = now;
        // Two seconds tolerates brief scheduling stalls. For large buffers
        // require four whole device periods, including the initial request.
        let frames = info.buffer_frames.max(info.requested_buffer_frames.unwrap_or(0));
        let periods = Duration::from_secs_f64(4. * f64::from(frames) / f64::from(info.sample_rate));
        now.saturating_duration_since(*changed) >= Duration::from_secs(2).max(periods)
    }
}

impl Owner {
    pub(super) fn poll_output(&mut self, now: Instant, running: bool, info: &OutputInfo) -> OutputRecovery {
        if !self.watchdog.closing {
            if !self.watchdog.stalled(now, running, info) {
                return OutputRecovery::Healthy;
            }
            self.watchdog.closing = true;
            let _ = self.close.send(OwnerRequest::Close { keep_plugins: true });
            return OutputRecovery::Started;
        }
        // The existing joiner releases the single-device reservation *before*
        // returning plug-ins. A blocked driver cannot freeze the UI or cause
        // another open over a device still being destroyed.
        if let Some(back) = &self.back {
            match back.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return OutputRecovery::Closing,
                Ok(previous) => self.watchdog.returned = previous,
                Err(mpsc::TryRecvError::Disconnected) => {}
            }
            self.back = None;
        }
        OutputRecovery::Closed
    }
}

#[cfg(test)]
#[path = "watchdog_tests.rs"]
mod tests;
