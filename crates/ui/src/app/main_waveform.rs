// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The worker behind Main's waveform lane and the clips' colors: one offline render at a time, begun once the project
//! has been left alone for a moment, and given up when it changes again. Nothing here runs on the
//! audio thread, and nothing runs at all while neither shows.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::Duration;

use suhina_session::{MainWaveform, MainWaveformJob, MainWaveformStamp, ProjectId};

use super::{App, View};

/// How long the project is left alone, in seconds, before Main is rendered again.
const QUIET: f64 = 0.4;
/// How often a running render is looked at.
const LOOK: Duration = Duration::from_millis(100);

/// The project, its state, and whether its tracks are wanted too.
type Target = (ProjectId, MainWaveformStamp, bool);
type Rendered = Result<Option<MainWaveform>, String>;

/// What the worker sends: what there is so far, then the whole.
enum Sent {
    Part(MainWaveform),
    Done(Rendered),
}

struct Work {
    target: Target,
    job: Arc<MainWaveformJob>,
    cancel: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    result: Receiver<Sent>,
}

impl Work {
    fn matches(&self, target: Option<Target>) -> bool {
        target.is_some_and(|(id, stamp, tracks)| {
            self.target.0 == id && self.target.1.same_arrangement(stamp) && (self.target.2 || !tracks)
        })
    }
}

// Only the offline worker waits. Dropping a project must also release a paused render.
fn stopped(cancel: &AtomicBool, paused: &AtomicBool) -> bool {
    while paused.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(25));
    }
    cancel.load(Ordering::Relaxed)
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Worker {
    /// What is waited to settle, and since when.
    waiting: Option<(Target, f64)>,
    work: Option<Work>,
}

impl Worker {
    /// How many seconds are left before `target` is rendered, waited for anew when it changed.
    fn left(&mut self, target: Target, now: f64) -> f64 {
        match self.waiting {
            Some((waited, since)) if waited == target => QUIET - (now - since),
            _ => {
                self.waiting = Some((target, now));
                QUIET
            }
        }
    }
}

impl App {
    /// What the lane should show: the shown project as it sounds now, while the lane is open.
    fn main_waveform_target(&self) -> Option<Target> {
        let tracks = self.arrangement.rgb_waveforms;
        if !(self.arrangement.main_waveform.open || tracks) || self.shown != View::Arrangement {
            return None;
        }
        // While a tab changes, the view kept is still the other project's.
        let id = self.projects.active().filter(|id| self.shown_project == Some(*id))?;
        Some((id, self.projects.get(id)?.main_waveform_stamp(), tracks))
    }

    /// Once a frame: takes a finished render in, and begins the next when one is due.
    pub(super) fn poll_main_waveform(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.step_main_waveform(ctx, now);
    }

    fn step_main_waveform(&mut self, ctx: &egui::Context, now: f64) {
        let target = self.main_waveform_target();
        // An export has the machine to itself, and a take is not disturbed.
        let busy = self.export.is_some() || self.session().is_some_and(|s| s.is_recording() || s.records_arrangement());
        let playing = self
            .session()
            .and_then(|s| s.player())
            .is_some_and(|p| p.monitor().running() || p.preview_monitor().playing());
        self.arrangement.main_waveform.paused = playing;
        if let Some(work) = self.main_waveform.work.take() {
            work.paused.store(playing, Ordering::Relaxed);
            let mut sent = work.result.try_recv();
            while let Ok(Sent::Part(part)) = sent {
                self.take_part(&work, part);
                sent = work.result.try_recv();
            }
            match sent {
                Err(TryRecvError::Empty) => {
                    if busy || !work.matches(target) {
                        work.cancel.store(true, Ordering::Relaxed);
                    }
                    self.main_waveform.work = Some(work);
                }
                Err(TryRecvError::Disconnected) => {
                    self.take_main_waveform(&work, Err("the render stopped without a result".into()));
                }
                Ok(Sent::Done(result)) => self.take_main_waveform(&work, result),
                // Taken above.
                Ok(Sent::Part(_)) => self.main_waveform.work = Some(work),
            }
        }
        let lane = &mut self.arrangement.main_waveform;
        lane.current =
            target.is_some_and(|(_, stamp, tracks)| lane.stamp == Some(stamp) && (lane.has_tracks || !tracks));
        let current = lane.current;
        if self.main_waveform.work.is_some() {
            ctx.request_repaint_after(LOOK);
            return;
        }
        let Some(target) = target.filter(|_| !current) else {
            self.main_waveform.waiting = None;
            return;
        };
        if busy || playing {
            self.main_waveform.waiting = None;
            ctx.request_repaint_after(LOOK);
            return;
        }
        let left = self.main_waveform.left(target, now);
        if left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
            return;
        }
        self.main_waveform.waiting = None;
        self.start_main_waveform(target);
        ctx.request_repaint_after(LOOK);
    }

    fn start_main_waveform(&mut self, (id, _, tracks): Target) {
        let Some(session) = self.projects.get_mut(id) else { return };
        let job = Arc::new(session.main_waveform_job(tracks));
        // Read after the snapshot, which may have loaded a device's file.
        let stamp = session.main_waveform_stamp();
        let lane = &mut self.arrangement.main_waveform;
        if let Some(last) = lane.source.as_ref().filter(|last| job.sounds_like(last)) {
            // Only what is not heard changed: a marker, say.
            lane.has_tracks = last.has_tracks();
            lane.stamp = Some(stamp);
            lane.current = true;
            return;
        }
        // A stalled window should retain at most one full-size preview. The final
        // result waits for delivery and the audio callback never touches this channel.
        let (send, result) = sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let work = Work {
            target: (id, stamp, tracks),
            job: job.clone(),
            cancel: cancel.clone(),
            paused: paused.clone(),
            result,
        };
        let started = std::thread::Builder::new().name("suhina-main-waveform".into()).spawn(move || {
            // The window may be gone by the time it is done.
            let done = job.render_interactive(
                || stopped(&cancel, &paused),
                |part| {
                    let _unheard = send.try_send(Sent::Part(part));
                },
            );
            let _unheard = send.send(Sent::Done(done.map_err(String::from)));
        });
        match started {
            Ok(_) => self.main_waveform.work = Some(work),
            Err(e) => self.take_main_waveform(&work, Err(format!("could not start the render: {e}"))),
        }
    }

    /// Shows the first part of a render while there is nothing to show: once there is, the last
    /// whole one stays until the next is whole, so no clip loses its color to an edit.
    fn take_part(&mut self, work: &Work, part: MainWaveform) {
        let lane = &mut self.arrangement.main_waveform;
        let whole = lane.stamp.is_some() && (lane.has_tracks || !work.job.has_tracks());
        if !whole && work.matches(self.main_waveform_target()) {
            self.arrangement.main_waveform.shown = Some(Arc::new(part));
        }
    }

    /// Shows what `work` rendered, unless the project it was for has changed or gone since.
    fn take_main_waveform(&mut self, work: &Work, result: Rendered) {
        if !work.matches(self.main_waveform_target()) {
            return;
        }
        let current = self.main_waveform_target() == Some(work.target);
        let lane = &mut self.arrangement.main_waveform;
        match result {
            // Given up for an export or a take: rendered again after it.
            Ok(None) => return,
            Ok(Some(waveform)) => {
                lane.shown = Some(Arc::new(waveform));
                lane.source = Some(work.job.clone());
                lane.error = None;
            }
            Err(error) => {
                // Not tried again until the project changes.
                lane.shown = None;
                lane.source = None;
                lane.error = Some(error);
            }
        }
        lane.stamp = Some(work.target.1);
        lane.has_tracks = work.job.has_tracks();
        lane.current = current;
    }

    /// Renders Main's waveform now and waits for it, for a test that looks at the open lane.
    pub fn finish_main_waveform(&mut self, ctx: &egui::Context) {
        // Twice at most: a render under way may be of the project before its last change.
        for _ in 0..2 {
            // No pause to wait out.
            self.main_waveform.waiting = self.main_waveform_target().map(|target| (target, f64::NEG_INFINITY));
            self.step_main_waveform(ctx, 0.0);
            if let Some(work) = self.main_waveform.work.take() {
                work.paused.store(false, Ordering::Relaxed);
                let result = loop {
                    match work.result.recv() {
                        Ok(Sent::Part(_)) => {}
                        Ok(Sent::Done(result)) => break result,
                        Err(e) => break Err(e.to_string()),
                    }
                };
                self.take_main_waveform(&work, result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> suhina_session::Session {
        suhina_session::Session::new(suhina_session::demo_project())
    }

    #[test]
    fn a_render_waits_for_the_project_to_be_left_alone() {
        let mut session = session();
        let mut worker = Worker::default();
        let first = (ProjectId(1), session.main_waveform_stamp(), false);
        assert_eq!(worker.left(first, 10.0), QUIET);
        assert!(worker.left(first, 10.3) > 0.0);
        // An edit starts the wait again.
        session.execute("track.setSolo", &serde_json::json!({ "tracks": ["Bass"], "solo": true })).unwrap();
        let second = (ProjectId(1), session.main_waveform_stamp(), false);
        assert_ne!(first, second);
        assert_eq!(worker.left(second, 10.4), QUIET);
        assert!(worker.left(second, 10.7) > 0.0);
        assert!(worker.left(second, 10.9) <= 0.0);
    }

    #[test]
    fn a_paused_pass_resumes_or_cancels_without_waiting_for_playback_to_end() {
        let cancel = AtomicBool::new(false);
        let paused = AtomicBool::new(true);
        std::thread::scope(|scope| {
            let pass = scope.spawn(|| stopped(&cancel, &paused));
            std::thread::sleep(Duration::from_millis(40));
            assert!(!pass.is_finished());
            paused.store(false, Ordering::Relaxed);
            assert!(!pass.join().unwrap());
        });
        paused.store(true, Ordering::Relaxed);
        cancel.store(true, Ordering::Relaxed);
        assert!(stopped(&cancel, &paused));
    }

    #[test]
    fn a_render_no_longer_wanted_is_told_to_stop() {
        let mut session = session();
        let (_send, result) = sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let work = Work {
            target: (ProjectId(1), session.main_waveform_stamp(), false),
            job: Arc::new(session.main_waveform_job(false)),
            cancel: cancel.clone(),
            paused: Arc::default(),
            result,
        };
        drop(work);
        assert!(cancel.load(Ordering::Relaxed));
    }
}
