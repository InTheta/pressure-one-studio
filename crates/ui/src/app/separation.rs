// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Local separation models and one offline clip job at a time.

use super::{
    App, Status,
    project_dialog::{CloseChoice, panel, scrolled},
};
use crate::kit::{dialog, theme, widgets};
use egui::{Id, Key, Rect, Ui, Vec2};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};
use suhina_session::{SeparationResult, Session};

enum Reply {
    List(Vec<Value>, Option<String>),
    Stems(Box<SeparationResult>),
}

type Outcome = Result<Reply, String>;

#[derive(Default)]
pub(super) struct Manager {
    pub(super) open: bool,
    target: Option<(u64, u64)>,
    models: Vec<Value>,
    index: usize,
    preferred: Option<String>,
    path: String,
    message: String,
    confirm: bool,
    downloading: bool,
    /// The setup guide downloads the model now, so the dialog does not offer it as well.
    elsewhere: bool,
    keep: bool,
    mix: Option<Vec<[f64; 4]>>,
    worker: Option<mpsc::Receiver<Outcome>>,
    cancel: Option<Arc<AtomicBool>>,
    progress: Arc<AtomicUsize>,
    warming: Option<Warmup>,
    /// The other models, one's own file and what a split does to its source.
    more: bool,
    /// The download was asked for together with the split of the clip.
    then_split: bool,
    since: Option<std::time::Instant>,
    /// What to say about the memory that was free when the dialog opened.
    memory: Option<String>,
}

struct Warmup {
    cancel: Arc<AtomicBool>,
    worker: std::thread::JoinHandle<()>,
}

impl Drop for Warmup {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

enum Choice {
    Close,
    Split,
    Download,
    Browse,
    Add,
    Remove,
    Refresh,
}

impl CloseChoice for Choice {
    fn close() -> Self {
        Self::Close
    }
}

const BANDS: &str = "band-splitter";
/// The HTDemucs weights' author on what they may be used for.
pub(in crate::app) const TERMS: &str = "https://github.com/facebookresearch/demucs/issues/327#issuecomment-1134828611";
/// The license id `crates/separation` gives those weights, whatever a re-upload says.
const DEMUCS_LICENSE: &str = "LicenseRef-Demucs-Weights-Scientific-Only";
/// The model the dialog offers to download.
pub(in crate::app) const HTDEMUCS: &str = "htdemucs-4";
pub(in crate::app) const DOWNLOAD: &str = "Accept terms and download (166 MB)";
/// The author's terms, as they are shown everywhere the model is offered.
pub(in crate::app) const TERMS_TEXT: &str =
    "Terms: its author provides the model only for scientific purposes, not under the MIT license.";
const DOWNLOAD_AND_SPLIT: &str = "Accept terms, download (166 MB) and split";
pub(in crate::app) const MEMORY: &str = "It needs up to 2 GB of memory while it works.";
/// Below this much free memory a split can push other programs out, or fail.
const ENOUGH: u64 = 2 << 30;

/// A warning when little memory is free now.
pub(in crate::app) fn low_memory() -> Option<String> {
    let ram = sysinfo::MemoryRefreshKind::nothing().with_ram();
    let system = sysinfo::System::new_with_specifics(sysinfo::RefreshKind::nothing().with_memory(ram)).ok()?;
    memory_warning(system.available_memory())
}

fn memory_warning(free: u64) -> Option<String> {
    // Zero: the system did not say.
    (free > 0 && free < ENOUGH).then(|| {
        format!(
            "Only {:.1} GB of memory is free. Close other programs first, or the split may be slow or fail.",
            free as f64 / f64::from(1 << 30)
        )
    })
}

/// [`Manager::progress`] until inference starts.
const LOADING: usize = usize::MAX;
const LICENSE_LINK: &str = "HTDemucs weights license (GitHub)";
const PATH_LABEL: &str = "Local file path • htdemucs_fp16weights.onnx or manifest.json";

fn unavailable(model: &Value) -> Option<&str> {
    model["reason"].as_str().filter(|s| !s.trim().is_empty()).or_else(|| {
        if model["installed"] != true {
            Some("Model missing. Install its local file, then refresh.")
        } else if model["usable"] != true {
            Some("Model unavailable. Check its files and refresh.")
        } else {
            None
        }
    })
}

fn line(ui: &mut Ui, label: &str) {
    let width = ui.available_width().max(1.);
    let galley =
        ui.painter().layout(label.into(), theme::ui_font(theme::TEXT_SMALL), crate::kit::element::name_ink(), width);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, galley.size().y + 6.), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
    widgets::paint_text(ui.painter(), rect.min + Vec2::new(0., 3.), galley, crate::kit::element::name_ink());
}

fn button(ui: &mut Ui, label: &str, primary: bool) -> bool {
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), 26.));
    widgets::button_with_id(ui, ui.painter(), rect.shrink(2.), Id::unique(("separation", label)), label, label, primary)
        .clicked()
}

fn pair(ui: &mut Ui, left: &str, right: &str) -> (bool, bool) {
    if ui.available_width() < 235. {
        return (button(ui, left, false), button(ui, right, false));
    }
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), 26.));
    let half = Rect::from_min_size(rect.min, Vec2::new(rect.width() / 2., rect.height()));
    (
        widgets::button(ui, ui.painter(), half.shrink(2.), left, left),
        widgets::button(ui, ui.painter(), half.translate(Vec2::new(half.width(), 0.)).shrink(2.), right, right),
    )
}

impl Manager {
    pub(super) fn select_path(&mut self, path: String) {
        if self.open && self.worker.is_none() {
            self.path = path;
            self.message.clear();
            self.confirm = false;
        }
    }

    fn warm_selected(&mut self) {
        self.warming = None;
        if self.models.get(self.index).is_some_and(|m| m["id"] == HTDEMUCS && unavailable(m).is_none()) {
            let cancel = Arc::new(AtomicBool::new(false));
            let token = cancel.clone();
            if let Ok(worker) = std::thread::Builder::new().name("splitter-prepare".into()).spawn(move || {
                Session::new(Default::default()).prewarm_splitter(&token);
            }) {
                self.warming = Some(Warmup { cancel, worker });
            }
        }
    }

    /// Open with these models, without reading the disk.
    #[cfg(test)]
    pub(super) fn show_for_test(&mut self, models: Vec<Value>) {
        *self = Self { open: true, ..Self::default() };
        self.set_models(models, None);
    }

    fn set_models(&mut self, models: Vec<Value>, added: Option<String>) {
        if added.is_some() {
            self.preferred = added;
        }
        self.index = self
            .preferred
            .as_deref()
            .and_then(|id| models.iter().position(|m| m["id"] == id))
            .or_else(|| {
                models.iter().position(|m| {
                    m["id"] != BANDS
                        && unavailable(m).is_none()
                        && m["stems"].as_array().is_some_and(|stems| stems.len() == 4)
                })
            })
            .or_else(|| models.iter().position(|m| m["id"] == BANDS))
            .unwrap_or_default();
        self.models = models;
        self.mix = None;
        self.message.clear();
        self.confirm = false;
    }

    fn start(&mut self, work: impl FnOnce() -> Outcome + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        match std::thread::Builder::new().name("stem-separation".into()).spawn(move || {
            let _ = tx.send(work());
        }) {
            Ok(_) => {
                self.worker = Some(rx);
                self.since = Some(std::time::Instant::now());
            }
            Err(e) => {
                self.message = e.to_string();
                self.cancel = None;
                self.downloading = false;
            }
        }
    }

    fn refresh(&mut self, command: Option<(&'static str, Value)>) {
        self.warming = None;
        self.message = "Checking local models…".into();
        self.confirm = false;
        self.start(move || {
            let mut local = Session::new(Default::default());
            let mut added = None;
            if let Some((id, params)) = command {
                let reply = local.execute(id, &params).map_err(String::from)?;
                if id == "separation.addModel" {
                    added = reply["model"].as_str().map(str::to_owned);
                }
            }
            Self::listed(&mut local, added)
        });
    }

    fn listed(local: &mut Session, added: Option<String>) -> Outcome {
        let mut list = local.execute("separation.models", &json!({})).map_err(String::from)?;
        let models = list["models"].as_array_mut().ok_or("Missing model list")?;
        Ok(Reply::List(std::mem::take(models), added))
    }

    /// Only [`Choice::Download`] calls this: the button under the weights' terms.
    fn download(&mut self) {
        self.message = "Downloading HTDemucs 4 from Hugging Face…".into();
        self.confirm = false;
        self.downloading = true;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        let progress = self.progress.clone();
        progress.store(0, Ordering::Relaxed);
        self.start(move || {
            let mut local = Session::new(Default::default());
            let id = local.install_stem_model(&cancel, |value| progress.store(value, Ordering::Relaxed))?;
            Self::listed(&mut local, Some(id))
        });
    }

    fn draw(&mut self, ui: &mut Ui, area: Rect) -> Option<Choice> {
        let style = dialog::enter("separation");
        let mut styled = style.ui(ui);
        let ui = &mut *styled;
        ui.set_min_size(area.size());
        let mut closed: Option<Choice> = None;
        let title = if self.target.is_some() { "Separate stems" } else { "Local separation models" };
        let body = panel(ui, &style, area, Vec2::new(460.0, 378.0), title, &mut closed);
        if ui.input(|i| i.key_pressed(Key::Escape)) || closed.is_some() {
            return Some(Choice::Close);
        }
        let mut choice = None;
        scrolled(ui, body, "separation-controls", |ui| {
            choice = self.controls(ui);
        });
        choice
    }

    fn split_params(&self, clip: u64, model: Value) -> Value {
        let mut params = json!({"clip":clip,"model":model,"muteSource":!self.keep});
        if let Some(rows) = &self.mix {
            params["stemMix"] = json!(rows.iter().flatten().collect::<Vec<_>>());
        }
        params
    }

    fn controls(&mut self, ui: &mut Ui) -> Option<Choice> {
        if self.worker.is_some() {
            let progress = self.progress.load(Ordering::Relaxed);
            if self.cancel.is_none() || self.downloading || progress != LOADING {
                line(ui, &self.message);
            }
            if self.cancel.is_some() {
                match progress {
                    100 if self.downloading => {
                        line(ui, "Checking the model and saving it on this computer…");
                        return None;
                    }
                    percent if self.downloading => line(ui, &format!("Download: {percent}%")),
                    LOADING => line(ui, "Getting the splitter ready…"),
                    percent => line(ui, &format!("Inference: {percent}%")),
                }
                // The model works in long pieces, so the time says more than the percentage.
                if !self.downloading
                    && let Some(since) = self.since
                {
                    let seconds = since.elapsed().as_secs();
                    line(ui, &format!("{seconds} s so far. A short clip takes under a minute, a whole song several."));
                }
                if button(ui, if self.downloading { "Cancel download" } else { "Cancel separation" }, false) {
                    return Some(Choice::Close);
                }
            }
            return None;
        }
        if let Some(warmup) = &self.warming {
            if warmup.worker.is_finished() {
                self.warming = None;
            } else {
                line(ui, "Getting the splitter ready…");
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let offer = !self.models.iter().any(|model| model["id"] == HTDEMUCS);
        let mut choice = None;
        if self.target.is_some() {
            line(ui, "Split into drums, bass, vocals and other");
        }
        if offer && self.elsewhere {
            line(ui, "HTDemucs 4 is downloading in the background. It appears here when it is ready.");
        } else if offer {
            line(ui, "Uses HTDemucs 4 by Meta, downloaded once from Hugging Face. It is not part of Pressure One.");
            line(ui, TERMS_TEXT);
            line(ui, "Runs on this computer. Your audio is not uploaded.");
            line(ui, MEMORY);
            if button(ui, LICENSE_LINK, false) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(TERMS));
            }
            if button(ui, if self.target.is_some() { DOWNLOAD_AND_SPLIT } else { DOWNLOAD }, true) {
                return Some(Choice::Download);
            }
        }
        let model = self.models.get(self.index).cloned();
        let reason = model.as_ref().and_then(unavailable);
        let bands = model.as_ref().is_some_and(|m| m["id"] == BANDS);
        // The built-in splitter is no stem model: it stays with the other options.
        if let Some(model) = model.as_ref().filter(|_| !bands || self.more) {
            self.describe(ui, model);
        }
        let mut details = Vec::new();
        for error in [self.message.as_str(), reason.unwrap_or_default()] {
            if !error.is_empty() {
                line(ui, error);
                details.push(error);
            }
        }
        if !details.is_empty() && button(ui, "Copy error details", false) {
            ui.ctx().copy_text(details.join("\n"));
        }
        let splits = model.is_some() && reason.is_none() && self.target.is_some() && !self.confirm;
        if splits && !bands {
            if !offer {
                line(ui, MEMORY);
            }
            if button(ui, "Separate stems", true) {
                choice = Some(Choice::Split);
            }
        }
        if let Some(warning) = self.memory.as_deref().filter(|_| !bands || offer) {
            line(ui, warning);
        }
        let more = crate::kit::controls::disclosure(ui, "More options", self.more);
        if more.clicked() {
            self.more = !self.more;
        }
        if self.more {
            choice = self.options(ui, model.as_ref(), splits).or(choice);
        }
        if !offer && button(ui, LICENSE_LINK, false) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(TERMS));
        }
        choice
    }

    fn describe(&self, ui: &mut Ui, model: &Value) {
        let id = model["id"].as_str().unwrap_or_default();
        let name = model["name"].as_str().unwrap_or(id);
        let license = match model["license"]["spdx"].as_str() {
            Some(DEMUCS_LICENSE) => "Scientific use only",
            license => license.unwrap_or("No license"),
        };
        line(ui, &format!("Model {} of {}   {name}   ·   {license}", self.index + 1, self.models.len()));
        if id == BANDS {
            line(ui, "Built-in frequency split • Low, Mid and High bands only");
            line(ui, "For instrument stems, choose or install a separation model.");
            return;
        }
        let stems =
            model["stems"].as_array().into_iter().flatten().filter_map(|s| s["name"].as_str()).collect::<Vec<_>>();
        let kind = if id == HTDEMUCS { "instrument stems" } else { "stems" };
        line(ui, &format!("{id}   ·   {} {kind}", stems.len()));
        line(ui, &stems.join(" · "));
        if model["license"]["spdx"] == DEMUCS_LICENSE {
            line(ui, "The author provides these weights only for scientific purposes, not under the MIT license.");
        }
    }

    /// What few splits need: the other models, what happens to the source, a starting mix and a
    /// model file of one's own.
    fn options(&mut self, ui: &mut Ui, model: Option<&Value>, splits: bool) -> Option<Choice> {
        if self.models.len() > 1 {
            let (prev, next) = pair(ui, "Previous model", "Next model");
            if prev || next {
                self.index = if prev {
                    self.index.checked_sub(1).unwrap_or(self.models.len() - 1)
                } else {
                    (self.index + 1) % self.models.len()
                };
                self.message.clear();
                self.mix = None;
                self.warm_selected();
                self.preferred = self.models.get(self.index).and_then(|m| m["id"].as_str()).map(str::to_owned);
                self.confirm = false;
            }
        }
        if let Some(model) = model {
            let bands = model["id"] == BANDS;
            if splits {
                if button(ui, if self.keep { "Source after split: play" } else { "Source after split: mute" }, false) {
                    self.keep = !self.keep;
                }
                if let Some(stems) = model["stems"].as_array().filter(|s| !s.is_empty()) {
                    self.stem_mix(ui, stems);
                }
                if bands && button(ui, "Split frequency bands", false) {
                    return Some(Choice::Split);
                }
            }
            if !bands {
                if self.confirm {
                    let (remove, cancel) = pair(ui, "Confirm removal", "Cancel");
                    if remove {
                        return Some(Choice::Remove);
                    }
                    if cancel {
                        self.confirm = false;
                    }
                } else if button(ui, "Remove model", false) {
                    self.confirm = true;
                }
            }
        }
        line(ui, PATH_LABEL);
        let width = ui.available_width();
        let response =
            widgets::text_input(ui, egui::TextEdit::singleline(&mut self.path).desired_width((width - 12.).max(1.)));
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Local model file path"));
        let (browse, add) = pair(ui, "Browse…", "Install model");
        if browse {
            return Some(Choice::Browse);
        }
        if add {
            return Some(Choice::Add);
        }
        button(ui, "Refresh", false).then_some(Choice::Refresh)
    }

    fn stem_mix(&mut self, ui: &mut Ui, stems: &[Value]) {
        let enabled = self.mix.is_some();
        if button(ui, if enabled { "Stem EQ & Rebalance: on" } else { "Stem EQ & Rebalance: off" }, enabled) {
            self.mix = (!enabled).then(|| vec![[0.0; 4]; stems.len()]);
        }
        let Some(rows) = &mut self.mix else { return };
        line(ui, "Set a starting mix in dB. Each track keeps its own editable Stem EQ.");
        for (i, (stem, row)) in stems.iter().zip(rows.iter_mut()).enumerate() {
            let name = stem["name"].as_str().unwrap_or("Stem");
            ui.push_id(("stem-mix", i), |ui| {
                egui::CollapsingHeader::new(format!("{} · {name}", i + 1)).default_open(i == 0).show(ui, |ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() - 145.0).clamp(45.0, 190.0);
                    for (value, (label, min)) in
                        row.iter_mut().zip([("Level", -24.0), ("Low", -12.0), ("Mid", -12.0), ("High", -12.0)])
                    {
                        ui.add(egui::Slider::new(value, min..=12.0).text(label).suffix(" dB").step_by(0.1));
                    }
                });
            });
        }
        if button(ui, "Reset stem mix", false) {
            rows.fill([0.0; 4]);
        }
    }
}

impl App {
    pub(super) fn open_separation(&mut self, clip: Option<u64>) {
        if self.separation.worker.is_some() {
            let canceling = self.separation.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed));
            let hint = if self.separation.downloading {
                "Canceling the model download. Try again in a moment."
            } else if canceling {
                "Canceling the previous separation. Try again when it has stopped."
            } else {
                "Waiting for the previous separation task"
            };
            self.status = Status::Hint(hint.into());
            return;
        }
        let target = clip.and_then(|id| self.session().map(|s| (s.studio_identity(), id)));
        let memory = if cfg!(test) { None } else { low_memory() };
        self.separation =
            Manager { open: true, target, memory, preferred: self.separation.preferred.take(), ..Default::default() };
        self.separation.refresh(None);
    }

    pub(super) fn separation_dialog(&mut self, ui: &Ui, area: Rect) {
        let elsewhere = self.stem_model_coming();
        let state = &mut self.separation;
        // It came in, or did not: read what is there now.
        if std::mem::replace(&mut state.elsewhere, elsewhere) && !elsewhere && state.open && state.worker.is_none() {
            state.refresh(None);
        }
        let mut split_now = false;
        if let Some(rx) = &state.worker {
            let outcome = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("Separation worker stopped".into())),
            };
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            if let Some(result) = outcome {
                state.worker = None;
                state.cancel = None;
                state.downloading = false;
                // The guide shows what is installed too, and this may have changed it, even closed.
                self.engineer.stem_models_changed();
                if !state.open {
                    return;
                }
                match result {
                    Ok(Reply::List(models, added)) => {
                        let prepare = state.target.is_some() || added.is_some();
                        state.set_models(models, added);
                        // Asked for in one press with the download.
                        split_now = std::mem::take(&mut state.then_split)
                            && state
                                .models
                                .get(state.index)
                                .is_some_and(|m| m["id"] == HTDEMUCS && unavailable(m).is_none());
                        // A split loads the model itself.
                        if prepare && !split_now {
                            state.warm_selected();
                        }
                    }
                    Ok(Reply::Stems(result)) => {
                        match self.projects.session_mut(None).and_then(|s| s.finish_separation(*result)) {
                            Ok(_) => {
                                state.open = false;
                                // Not run as an action, so the views are told of the new tracks.
                                self.revision += 1;
                                self.status = Status::Done("Separated stems".into());
                            }
                            Err(e) => state.message = e.to_string(),
                        }
                    }
                    Err(e) => {
                        state.then_split = false;
                        state.message = e;
                    }
                }
            }
        }
        if !state.open {
            return;
        }
        let choice =
            crate::kit::floating::area(ui.ctx(), Id::unique("separation-dialog"), crate::kit::floating::Kind::Own)
                .order(egui::Order::Foreground)
                .fixed_pos(area.min)
                .show(ui.ctx(), |ui| state.draw(ui, area))
                .inner;
        let model = state.models.get(state.index).map(|m| m["id"].clone()).unwrap_or_default();
        let choice = if split_now && choice.is_none() { Some(Choice::Split) } else { choice };
        match choice {
            Some(Choice::Close) => {
                state.warming = None;
                state.open = false;
                if let Some(cancel) = &state.cancel {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
            Some(Choice::Download) => {
                state.then_split = state.target.is_some();
                state.download();
            }
            Some(Choice::Browse) => self.ask_pick(super::PickField::SeparationModel),
            Some(Choice::Add) => state.refresh(Some(("separation.addModel", json!({"path":state.path.trim()})))),
            Some(Choice::Remove) => state.refresh(Some(("separation.removeModel", json!({"model":model})))),
            Some(Choice::Refresh) => state.refresh(None),
            Some(Choice::Split) => {
                let Some((identity, clip)) = state.target else { return };
                let Ok(session) = self.projects.session_mut(None) else {
                    state.open = false;
                    return;
                };
                if session.studio_identity() != identity {
                    state.message = "Project changed. Select the clip again.".into();
                    return;
                }
                match session.prepare_separation(&state.split_params(clip, model)) {
                    Ok(job) => {
                        state.message = "Separating audio locally…".into();
                        let cancel = Arc::new(AtomicBool::new(false));
                        state.cancel = Some(cancel.clone());
                        let progress = state.progress.clone();
                        progress.store(LOADING, Ordering::Relaxed);
                        state.start(move || {
                            job.render(&cancel, &mut |done, total| {
                                progress.store(done.saturating_mul(100) / total.max(1), Ordering::Relaxed);
                            })
                            .map(|r| Reply::Stems(Box::new(r)))
                            .map_err(String::from)
                        });
                    }
                    Err(e) => state.message = e.to_string(),
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
#[path = "separation_tests.rs"]
mod tests;
