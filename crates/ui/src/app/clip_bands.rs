// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The worker behind waveforms colored by frequency: it splits each file of the open project, and
//! those the browser shows, into its bands once, a few at a time on a thread of its own. Nothing
//! runs while they are off, and nothing here is near the audio thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{App, Status};
use crate::kit::waveform::Peaks;
use crate::kit::waveform::bands::{self, Bands};

/// How often a running worker is looked at.
const LOOK: Duration = Duration::from_millis(100);
/// How many files it takes at once, so a file picked in the browser is not behind a whole project.
const FILES: usize = 8;

struct Work {
    cancel: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

#[derive(Default)]
pub(super) struct Worker {
    work: Option<Work>,
    /// No thread could be started: not tried again until they are turned off and on.
    failed: bool,
}

impl Worker {
    /// Begins with `files`, in order.
    fn start(&mut self, files: Vec<Arc<Peaks>>) -> std::io::Result<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let thread = std::thread::Builder::new().name("suhina-clip-bands".into()).spawn(move || {
            for peaks in files {
                let Some(data) = peaks.data() else { continue };
                let Some(bands) = Bands::of(data, &stop) else { return };
                peaks.set_bands(bands);
            }
        })?;
        self.work = Some(Work { cancel, thread });
        Ok(())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(work) = &self.work {
            work.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl App {
    /// Once a frame: has the bands that are missing worked out while waveforms show them.
    pub(super) fn poll_clip_bands(&mut self, ctx: &egui::Context) {
        let on = self.arrangement.rgb_waveforms;
        bands::show(ctx, on);
        // The other look of the Arrangement the window hands it each frame.
        self.arrangement.icons = self.settings.view.view_icons;
        if self.clip_bands.work.as_ref().is_some_and(|work| work.thread.is_finished()) {
            self.clip_bands.work = None;
        }
        if !on {
            if let Some(work) = &self.clip_bands.work {
                work.cancel.store(true, Ordering::Relaxed);
            }
            self.clip_bands.failed = false;
            return;
        }
        if self.clip_bands.work.is_none() && !self.clip_bands.failed {
            // The browser's first: it is what the user is looking at.
            let files = self.browser.waveforms().chain(self.waveforms.values());
            let missing: Vec<Arc<Peaks>> = files.filter(|peaks| peaks.lacks_bands()).take(FILES).cloned().collect();
            if !missing.is_empty()
                && let Err(e) = self.clip_bands.start(missing)
            {
                self.clip_bands.failed = true;
                self.status = Status::Error(format!("could not color the waveforms: {e}"));
            }
        }
        if self.clip_bands.work.is_some() {
            ctx.request_repaint_after(LOOK);
        }
    }

    /// Waits for the bands of every file shown, for a test that looks at them.
    pub fn finish_clip_bands(&mut self, ctx: &egui::Context) {
        self.poll_clip_bands(ctx);
        while let Some(work) = self.clip_bands.work.take() {
            // A worker that panicked leaves its files without bands.
            if work.thread.join().is_err() {
                self.clip_bands.failed = true;
            }
            self.poll_clip_bands(ctx);
        }
    }
}
