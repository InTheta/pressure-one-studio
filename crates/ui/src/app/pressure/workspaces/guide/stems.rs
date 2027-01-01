// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Stem splitting in the guide: the download beside its terms, in the background, and splitting
//! the demo once the model is there. Neither keeps anything else in the window waiting.
use super::*;
use crate::app::{
    Status,
    pressure::demo,
    separation::{DOWNLOAD, HTDEMUCS, MEMORY, TERMS, TERMS_TEXT, low_memory},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::TryRecvError,
};
use suhina_session::{ProjectId, SeparationResult};

/// The progress of a split until the model is loaded.
const LOADING: usize = usize::MAX;
const OFFLINE: &str = "No connection to the download server. Check your internet connection, then try again. Everything else works offline.";

/// A thread's work, how far it is and how to stop it.
struct Work<T> {
    rx: Receiver<T>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicUsize>,
    since: Instant,
}

impl<T: Send + 'static> Work<T> {
    fn start(ctx: &Context, first: usize, run: impl FnOnce(&AtomicBool, &AtomicUsize) -> T + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicUsize::new(first));
        let (stop, at, ctx) = (cancel.clone(), progress.clone(), ctx.clone());
        // Without a thread the sender is dropped, which reads as a stopped worker.
        let _ = std::thread::Builder::new().name("guide-stems".into()).spawn(move || {
            let _ = tx.send(run(&stop, &at));
            ctx.request_repaint();
        });
        Self { rx, cancel, progress, since: Instant::now() }
    }

    fn at(&self) -> usize {
        self.progress.load(Ordering::Relaxed)
    }

    fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn stopping(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// The demo's tab and its project's identity: a tab id alone could hold another project later.
type Tab = (ProjectId, u64);

#[derive(Default)]
enum Split {
    #[default]
    Idle,
    /// Making the stereo mix to split.
    Mixing(Work<Result<(Session, demo::Staging), String>>),
    Running(Tab, Work<Result<SeparationResult, String>>),
    /// The stems are there, and the project plays: they go in once it stops.
    Waiting(Tab, Box<SeparationResult>),
    Failed(String),
}

#[derive(Default)]
pub(super) struct Stems {
    /// The choice is on until it is taken off.
    skip: bool,
    installed: Option<bool>,
    /// The models are to be read again.
    stale: bool,
    looking: Option<Receiver<bool>>,
    load: Option<Work<Result<(), String>>>,
    error: Option<String>,
    /// The model came in since the guide's strip was last put away.
    fresh: bool,
    split: Split,
    /// What to say about the memory free when the page was opened.
    memory: Option<Option<String>>,
    /// What this computer's model folder holds, for a test.
    #[cfg(test)]
    pub(super) disk: bool,
    /// The model a split uses. Tests take the built-in one, which needs no download.
    #[cfg(test)]
    pub(super) model: Option<&'static str>,
}

/// A failed download in words a person can act on.
fn trouble(error: &str) -> String {
    // curl's own numbers, at the end of "exit code: 6" or "exit status: 6".
    let code = ["exit code: ", "exit status: "].iter().find_map(|at| {
        let rest = error.split(at).nth(1)?;
        rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok()
    });
    match code {
        Some(5 | 6 | 7 | 28 | 35 | 52 | 55 | 56) => OFFLINE.into(),
        Some(_) => "The download stopped before it was complete. Try again. Nothing was changed.".into(),
        None => error.to_owned(),
    }
}

fn percent_bar(ui: &mut Ui, percent: usize) {
    // Beside words in a row it leaves room for the button after it.
    let width = if ui.layout().is_horizontal() { 140. } else { ui.available_width() };
    ui.scope(|ui| {
        ui.set_max_width(width);
        meter(ui, percent.min(100) as f32 / 100.);
    });
}

impl Stems {
    pub(super) fn ready(&self) -> bool {
        self.installed == Some(true)
    }

    pub(super) fn loading(&self) -> bool {
        self.load.is_some()
    }

    fn splitting(&self) -> bool {
        !matches!(self.split, Split::Idle | Split::Failed(_))
    }

    #[cfg(test)]
    pub(super) fn assume(&mut self, installed: bool) {
        self.installed = Some(installed);
        self.disk = installed;
    }

    #[cfg(test)]
    pub(super) fn feed(&mut self) -> (std::sync::mpsc::Sender<Result<(), String>>, Arc<AtomicBool>, Arc<AtomicUsize>) {
        let (tx, rx) = channel();
        let work = Work { rx, cancel: Arc::default(), progress: Arc::default(), since: Instant::now() };
        let parts = (tx, work.cancel.clone(), work.progress.clone());
        self.load = Some(work);
        parts
    }

    /// A split of `id` whose worker answers when the test says.
    #[cfg(test)]
    pub(super) fn feed_split(
        &mut self,
        id: ProjectId,
        identity: u64,
    ) -> (std::sync::mpsc::Sender<Result<SeparationResult, String>>, Arc<AtomicBool>) {
        let (tx, rx) = channel();
        let work = Work { rx, cancel: Arc::default(), progress: Arc::default(), since: Instant::now() };
        let cancel = work.cancel.clone();
        self.split = Split::Running((id, identity), work);
        (tx, cancel)
    }

    #[cfg(test)]
    pub(super) fn finish_work(&mut self) {
        // Blocks on the worker's own answer, never on time.
        self.split = match std::mem::take(&mut self.split) {
            Split::Mixing(w) => {
                let (tx, rx) = channel();
                tx.send(w.rx.recv().unwrap()).ok().unwrap();
                Split::Mixing(Work { rx, ..w })
            }
            Split::Running(id, w) => {
                let (tx, rx) = channel();
                tx.send(w.rx.recv().unwrap()).ok().unwrap();
                Split::Running(id, Work { rx, ..w })
            }
            other => other,
        };
    }

    fn model(&self) -> &'static str {
        #[cfg(test)]
        if let Some(model) = self.model {
            return model;
        }
        HTDEMUCS
    }

    /// The models may have changed outside the guide: read them again, and keep the last answer
    /// until then. A download under way says itself how it ended.
    pub(super) fn recheck(&mut self) {
        self.stale = true;
        self.looking = None;
    }

    /// Reads which models are on this computer, off the window's thread.
    fn look(&mut self, ctx: &Context) {
        if !self.stale || self.looking.is_some() || self.load.is_some() {
            return;
        }
        self.stale = false;
        let (tx, rx) = channel();
        // Never the tester's own models.
        #[cfg(test)]
        {
            let _ = ctx;
            let _ = tx.send(self.disk);
        }
        #[cfg(not(test))]
        let ctx = ctx.clone();
        #[cfg(not(test))]
        let _ = std::thread::Builder::new().name("guide-models".into()).spawn(move || {
            let list = Session::new(Default::default()).execute("separation.models", &json!({}));
            let there = list.is_ok_and(|v| {
                v["models"].as_array().is_some_and(|m| m.iter().any(|m| m["id"] == HTDEMUCS && m["usable"] == true))
            });
            let _ = tx.send(there);
            ctx.request_repaint();
        });
        self.looking = Some(rx);
    }

    /// Only the button under the terms calls this.
    fn download(&mut self, ctx: &Context) {
        if self.load.is_some() {
            return;
        }
        self.error = None;
        // An answer from before the download says nothing about what it brings.
        (self.looking, self.stale) = (None, false);
        // No test reaches the network: a transfer that has not answered yet stands in.
        #[cfg(test)]
        {
            let _ = ctx;
            std::mem::forget(self.feed().0);
        }
        #[cfg(not(test))]
        {
            self.load = Some(Work::start(ctx, 0, |cancel, progress| {
                Session::new(Default::default())
                    .install_stem_model(cancel, |value| progress.store(value, Ordering::Relaxed))
                    .map(drop)
            }));
        }
    }

    fn poll(&mut self, ctx: &Context) {
        self.look(ctx);
        if let Some(rx) = &self.looking {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                result => {
                    let there = result.unwrap_or(false);
                    self.installed = Some(there);
                    self.looking = None;
                    self.fresh &= there;
                }
            }
        }
        let Some(work) = &self.load else { return };
        let result = match work.rx.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return;
            }
            result => result.unwrap_or_else(|_| Err("The download stopped. Try again.".into())),
        };
        let stopped = work.stopping();
        self.load = None;
        match result {
            Ok(()) => (self.installed, self.fresh, self.error) = (Some(true), true, None),
            Err(_) if stopped => {}
            Err(error) => self.error = Some(trouble(&error)),
        }
    }

    /// The transfer's state, its bar and its way out.
    fn transfer(&mut self, ui: &mut Ui) {
        let Some(work) = &self.load else { return };
        let percent = work.at().min(100);
        if work.stopping() {
            ui.label("Canceling the download…");
            return;
        }
        if percent >= 100 {
            ui.label("Checking the stem model…");
            return;
        }
        ui.label(format!("Downloading stem splitting · {percent}% of 166 MB"));
        percent_bar(ui, percent);
        if click(ui, "Cancel download", true) {
            work.stop();
        }
    }

    /// The guide's second step. What was asked: go on, split the demo, or the models' own window.
    pub(super) fn page(&mut self, ui: &mut Ui, main: &mut Main) -> Option<Next> {
        let mut next = None;
        const WHAT: &str = "Split a finished song into drums, bass, vocals and other sounds, on this computer.";
        // Before the choice is made, the choice and its terms come first, in sight in any window.
        if self.load.is_some() || self.ready() {
            ui.label(WHAT);
        }
        if self.load.is_some() {
            self.transfer(ui);
            ui.small("Keep making music. The download goes on when this window is closed.");
            if main.ask("Continue") {
                next = Some(Next::Connections);
            }
            return next;
        }
        if self.ready() {
            ui.label("Stem splitting is ready. Right-click any audio clip and choose Separate stems…");
            self.split_state(ui);
            if !self.splitting() {
                ui.small("Try it on seven seconds of music with a sung line. This can take a couple of minutes.");
                ui.small(MEMORY);
                if let Some(warning) = self.memory.get_or_insert_with(low_memory) {
                    ui.label(warning.as_str());
                }
            }
            if !self.splitting() && main.ask("Split the demo") {
                next = Some(Next::Split);
            }
            return next;
        }
        if self.installed.is_none() {
            ui.small("Looking for the model on this computer…");
        }
        let tick = check_box(ui, "Stem splitting · 166 MB", !self.skip);
        show_focus(ui, &tick);
        if tick.clicked() {
            self.skip = !self.skip;
        }
        // Beside the choice whether it is on or off, so taking it back shows what it means again.
        ui.label(TERMS_TEXT);
        ui.label(WHAT);
        ui.small("HTDemucs 4, downloaded once from Hugging Face. Your audio never leaves this computer.");
        link(ui, "Read the author's terms ↗", TERMS);
        if let Some(error) = &self.error {
            ui.separator();
            ui.label(error);
        }
        if self.skip {
            if main.ask("Continue without it") {
                next = Some(Next::Connections);
            }
        } else if main.ask(if self.error.is_some() { "Accept terms and try again" } else { DOWNLOAD }) {
            self.download(ui.ctx());
        }
        if click(ui, "Use a model file…", true) {
            next = Some(Next::Models);
        }
        next
    }

    fn split_state(&mut self, ui: &mut Ui) {
        let mut cancel = false;
        match &self.split {
            Split::Idle => {}
            Split::Mixing(_) => {
                ui.label("Preparing the demo mix…");
            }
            Split::Running(_, work) => {
                // First in a row, and after a bar of its own on the page: it never moves as the words do.
                let row = ui.layout().is_horizontal();
                cancel |= row && click(ui, "Cancel split", true);
                // The model works in long pieces, so the time says more than the percentage.
                let seconds = work.since.elapsed().as_secs();
                match work.at() {
                    LOADING => {
                        ui.label(format!("Loading the stem model · {seconds} s"));
                        percent_bar(ui, 0);
                    }
                    percent => {
                        ui.label(format!("Splitting the demo · {}% · {seconds} s", percent.min(100)));
                        percent_bar(ui, percent);
                    }
                }
                cancel |= !row && click(ui, "Cancel split", true);
            }
            Split::Waiting(..) => {
                ui.label("The stems are ready. Stop playback to put them on the timeline.");
            }
            Split::Failed(error) => {
                ui.label(error);
            }
        }
        if cancel {
            if let Split::Running(_, work) = &self.split {
                work.stop();
            }
            // Its worker stops by itself and takes its files with it.
            self.split = Split::Idle;
        }
    }

    /// Whether the strip has something to say while the guide is closed.
    fn speaks(&self) -> bool {
        self.load.is_some() || self.error.is_some() || self.fresh || !matches!(self.split, Split::Idle)
    }
}

impl Engineer {
    /// The models' own window changed or read them.
    pub(in crate::app) fn stem_models_changed(&mut self) {
        self.workspace.guide.stems.recheck();
    }
}

/// Where the stem page leads.
pub(super) enum Next {
    Connections,
    Split,
    Models,
}

impl App {
    /// Whether the guide downloads the stem model now, for the split dialog to say so.
    pub(in crate::app) fn stem_model_coming(&self) -> bool {
        self.engineer.workspace.guide.stems.loading()
    }

    /// The download and the split outside the guide's window: one row over the project.
    pub(super) fn stem_strip(&mut self, ui: &mut Ui) {
        let stems = &mut self.engineer.workspace.guide.stems;
        if !stems.speaks() {
            return;
        }
        let mut split = false;
        egui::Panel::top("studio-setup-stems").show(ui, |ui| {
            crate::kit::keys::bar(ui.ctx(), ui.max_rect());
            ui.horizontal_wrapped(|ui| {
                if stems.load.is_some() {
                    stems.transfer(ui);
                } else if let Some(error) = stems.error.clone() {
                    ui.label(error);
                    if click(ui, "Try the download again", true) {
                        stems.download(ui.ctx());
                    }
                    if click(ui, "Not now", true) {
                        stems.error = None;
                    }
                } else if stems.splitting() {
                    stems.split_state(ui);
                } else {
                    if matches!(stems.split, Split::Failed(_)) {
                        stems.split_state(ui);
                    } else {
                        ui.label("Stem splitting is ready.");
                    }
                    split = click(ui, "Split the demo", true);
                    if click(ui, "Not now", true) {
                        stems.fresh = false;
                        stems.split = Split::Idle;
                    }
                }
            });
        });
        if split {
            self.split_demo(ui.ctx());
        }
    }

    /// Makes the demo's stereo mix, then splits it in a project of its own.
    pub(super) fn split_demo(&mut self, ctx: &Context) {
        let root = self.demo_root();
        let stems = &mut self.engineer.workspace.guide.stems;
        if stems.splitting() {
            return;
        }
        stems.fresh = false;
        stems.split = match root {
            Ok(root) => Split::Mixing(Work::start(ctx, 0, move |_, _| demo::prepare_mix(&root))),
            Err(error) => Split::Failed(error),
        };
    }

    pub(super) fn poll_stems(&mut self, ctx: &Context) {
        self.engineer.workspace.guide.stems.poll(ctx);
        let split = std::mem::take(&mut self.engineer.workspace.guide.stems.split);
        let next = match self.advance_split(split, ctx) {
            Ok(split) => split,
            Err(error) => Split::Failed(error),
        };
        if matches!(next, Split::Mixing(_) | Split::Running(..) | Split::Waiting(..)) {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.engineer.workspace.guide.stems.split = next;
    }

    fn advance_split(&mut self, split: Split, ctx: &Context) -> Result<Split, String> {
        const STOPPED: &str = "The split stopped. Try again.";
        const CLOSED: &str = "The demo's tab was closed. Nothing was added.";
        match split {
            Split::Mixing(work) => {
                let (session, mut staging) = match work.rx.try_recv() {
                    Err(TryRecvError::Empty) => return Ok(Split::Mixing(work)),
                    result => result.map_err(|_| STOPPED)??,
                };
                let clip = session.project().arrangement.lanes.iter().flat_map(|l| &l.clips).next().map(|c| c.id.0);
                let clip = clip.ok_or("The demo mix has no clip")?;
                let model = self.engineer.workspace.guide.stems.model();
                let params = json!({"clip":clip,"model":model,"muteSource":true});
                // Before the tab opens, so a refusal leaves nothing behind.
                let job = session.prepare_separation(&params).map_err(|e| e.to_string())?;
                let identity = session.studio_identity();
                let id = self.open_demo_tab(session)?;
                staging.keep();
                self.show_only_the_tracks();
                let work = Work::start(ctx, LOADING, move |cancel, progress| {
                    job.render(cancel, &mut |done, total| {
                        progress.store(done.saturating_mul(100) / total.max(1), Ordering::Relaxed);
                    })
                    .map_err(String::from)
                });
                Ok(Split::Running((id, identity), work))
            }
            // Its tab was closed: nobody waits for the stems, so the model stops working on them.
            Split::Running(tab, work) if !self.tab_open(tab) => {
                work.stop();
                Err(CLOSED.into())
            }
            Split::Waiting(tab, _) if !self.tab_open(tab) => Err(CLOSED.into()),
            Split::Running(id, work) => match work.rx.try_recv() {
                Err(TryRecvError::Empty) => Ok(Split::Running(id, work)),
                Ok(Ok(result)) => self.place_stems(id, Box::new(result)),
                Ok(Err(error)) => Err(error),
                Err(_) => Err(STOPPED.into()),
            },
            Split::Waiting(id, result) => self.place_stems(id, result),
            other => Ok(other),
        }
    }

    fn tab_open(&self, (id, identity): Tab) -> bool {
        self.projects.get(id).is_some_and(|s| s.studio_identity() == identity)
    }

    /// Puts the stems on the timeline as one edit, once its project is stopped.
    fn place_stems(&mut self, tab: Tab, result: Box<SeparationResult>) -> Result<Split, String> {
        let (id, identity) = tab;
        let session = self.projects.session_mut(Some(id)).map_err(|e| e.to_string())?;
        if session.separation_waits() {
            return Ok(Split::Waiting(tab, result));
        }
        session.finish_separation(*result).map_err(|e| e.to_string())?;
        let target = (id.0, identity);
        // Not run as an action, so the views are told that the project changed.
        self.revision += 1;
        self.engineer.workspace.guide.tour.after_split(target);
        self.status = Status::Done("Split the demo into stems".into());
        Ok(Split::Idle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_download_says_what_to_do() {
        for text in ["exit code: 6", "exit status: 28", "exit code: 56"] {
            assert_eq!(trouble(&format!("Model download failed ({text}). Retry or use Browse.")), OFFLINE);
        }
        assert!(
            trouble("Model download failed (exit code: 22). Retry or use Browse.").starts_with("The download stopped")
        );
        assert_eq!(trouble("No space left on device"), "No space left on device");
    }
}
