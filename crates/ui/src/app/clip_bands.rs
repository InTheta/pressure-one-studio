// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The worker behind RGB waveforms on the Arrangement's audio clips: it splits each file of the
//! open project into its frequency bands once, one after another on a thread of its own. Nothing
//! runs while they are off, and nothing here is near the audio thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use suhina_engine::AudioData;

use super::{App, Status, View};
use crate::kit::waveform::bands::{BandCache, Bands};

/// How often a running worker is looked at.
const LOOK: Duration = Duration::from_millis(100);

type Done = (Arc<AudioData>, Bands);

struct Work {
    cancel: Arc<AtomicBool>,
    results: Receiver<Done>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Worker {
    cache: Arc<BandCache>,
    work: Option<Work>,
    /// No thread could be started: not tried again until they are turned off and on.
    failed: bool,
}

impl Worker {
    fn keep(&mut self, (data, bands): Done) {
        Arc::make_mut(&mut self.cache).insert(&data, bands);
    }

    /// Begins with `files`, in order.
    fn start(&mut self, files: Vec<Arc<AudioData>>) -> std::io::Result<()> {
        let (send, results) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::Builder::new().name("suhina-clip-bands".into()).spawn(move || {
            for data in files {
                let Some(bands) = Bands::of(&data, &stop) else { return };
                if send.send((data, bands)).is_err() {
                    return;
                }
            }
        })?;
        self.work = Some(Work { cancel, results });
        Ok(())
    }
}

impl App {
    /// Once a frame: hands the view the bands known so far, and has the missing ones worked out
    /// while the Arrangement shows them.
    pub(super) fn poll_clip_bands(&mut self, ctx: &egui::Context) {
        if !self.arrangement.rgb_waveforms || self.shown != View::Arrangement {
            self.clip_bands.work = None;
            self.clip_bands.failed = false;
            return;
        }
        // Everything that is ready, then whether there is more to come.
        while let Some(work) = &self.clip_bands.work {
            match work.results.try_recv() {
                Ok(done) => self.clip_bands.keep(done),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.clip_bands.work = None,
            }
        }
        if self.clip_bands.work.is_none() && !self.clip_bands.failed {
            let cache = &self.clip_bands.cache;
            let missing: Vec<Arc<AudioData>> =
                self.waveforms.values().filter_map(|peaks| peaks.data()).filter(|d| !cache.holds(d)).cloned().collect();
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
        self.arrangement.waveform_bands = self.clip_bands.cache.clone();
    }

    /// Waits for the bands of every file of the open project, for a test that looks at them.
    pub fn finish_clip_bands(&mut self, ctx: &egui::Context) {
        self.poll_clip_bands(ctx);
        while let Some(work) = &self.clip_bands.work {
            match work.results.recv() {
                Ok(done) => self.clip_bands.keep(done),
                Err(_) => self.clip_bands.work = None,
            }
        }
        self.poll_clip_bands(ctx);
    }
}
