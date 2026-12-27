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
    keep: bool,
    worker: Option<mpsc::Receiver<Outcome>>,
    cancel: Option<Arc<AtomicBool>>,
    progress: Arc<AtomicUsize>,
}

enum Choice {
    Close,
    Split,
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
const CARD: &str = "https://huggingface.co/StemSplitio/htdemucs-onnx";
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
        self.message.clear();
        self.confirm = false;
    }

    fn start(&mut self, work: impl FnOnce() -> Outcome + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        match std::thread::Builder::new().name("stem-separation".into()).spawn(move || {
            let _ = tx.send(work());
        }) {
            Ok(_) => self.worker = Some(rx),
            Err(e) => {
                self.message = e.to_string();
                self.cancel = None;
            }
        }
    }

    fn refresh(&mut self, command: Option<(&'static str, Value)>) {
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
            let mut list = local.execute("separation.models", &json!({})).map_err(String::from)?;
            let models = list["models"].as_array_mut().ok_or("Missing model list")?;
            Ok(Reply::List(std::mem::take(models), added))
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

    fn controls(&mut self, ui: &mut Ui) -> Option<Choice> {
        if self.worker.is_some() {
            line(ui, &self.message);
            if self.cancel.is_some() {
                line(ui, &format!("Inference: {}%", self.progress.load(Ordering::Relaxed)));
                if button(ui, "Cancel separation", false) {
                    return Some(Choice::Close);
                }
            }
            return None;
        }
        if self.models.len() > 1 {
            let (prev, next) = pair(ui, "Previous model", "Next model");
            if prev || next {
                self.index = if prev {
                    self.index.checked_sub(1).unwrap_or(self.models.len() - 1)
                } else {
                    (self.index + 1) % self.models.len()
                };
                self.message.clear();
                self.preferred = self.models.get(self.index).and_then(|m| m["id"].as_str()).map(str::to_owned);
                self.confirm = false;
            }
        }
        let model = self.models.get(self.index);
        let reason = model.and_then(unavailable);
        if let Some(model) = model {
            let id = model["id"].as_str().unwrap_or_default();
            let name = model["name"].as_str().unwrap_or(id);
            let license = model["license"]["spdx"].as_str().unwrap_or("No license");
            line(ui, &format!("Model {} of {}   {name}   ·   {license}", self.index + 1, self.models.len()));
            if id == BANDS {
                line(ui, "Built-in frequency split • Low, Mid and High bands only");
                line(ui, "For instrument stems, choose or install a separation model.");
            } else {
                let stems = model["stems"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s["name"].as_str())
                    .collect::<Vec<_>>();
                let kind = if id == "htdemucs-4" { "instrument stems" } else { "stems" };
                line(ui, &format!("{id}   ·   {} {kind}", stems.len()));
                line(ui, &stems.join(" · "));
            }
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
        if let Some(model) = model {
            let bands = model["id"] == BANDS;
            if reason.is_none() && self.target.is_some() && !self.confirm {
                if button(ui, if self.keep { "Source after split: play" } else { "Source after split: mute" }, false) {
                    self.keep = !self.keep;
                }
                if button(ui, if bands { "Split frequency bands" } else { "Separate stems" }, true) {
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
        if button(ui, "Refresh", false) {
            return Some(Choice::Refresh);
        }
        if button(ui, "HTDemucs model card (Hugging Face)", false) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(CARD));
        }
        None
    }
}

impl App {
    pub(super) fn open_separation(&mut self, clip: Option<u64>) {
        if self.separation.worker.is_some() {
            self.status = Status::Hint("Waiting for the previous separation task".into());
            return;
        }
        let target = clip.and_then(|id| self.session().map(|s| (s.studio_identity(), id)));
        self.separation =
            Manager { open: true, target, preferred: self.separation.preferred.take(), ..Default::default() };
        self.separation.refresh(None);
    }

    pub(super) fn separation_dialog(&mut self, ui: &Ui, area: Rect) {
        let state = &mut self.separation;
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
                if !state.open {
                    return;
                }
                match result {
                    Ok(Reply::List(models, added)) => state.set_models(models, added),
                    Ok(Reply::Stems(result)) => {
                        match self.projects.session_mut(None).and_then(|s| s.finish_separation(*result)) {
                            Ok(_) => {
                                state.open = false;
                                self.status = Status::Done("Separated stems".into());
                            }
                            Err(e) => state.message = e.to_string(),
                        }
                    }
                    Err(e) => state.message = e,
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
        match choice {
            Some(Choice::Close) => {
                state.open = false;
                if let Some(cancel) = &state.cancel {
                    cancel.store(true, Ordering::Relaxed);
                }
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
                match session.prepare_separation(&json!({"clip":clip, "model":model, "muteSource":!state.keep})) {
                    Ok(job) => {
                        state.message = "Separating audio locally…".into();
                        let cancel = Arc::new(AtomicBool::new(false));
                        state.cancel = Some(cancel.clone());
                        let progress = state.progress.clone();
                        progress.store(0, Ordering::Relaxed);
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
mod tests {
    use super::*;

    #[test]
    fn picking_a_model_only_fills_an_open_manager() {
        let mut app = App::new();
        let field = super::super::PickField::SeparationModel;
        assert!(!field.folder());
        assert_eq!(field.extensions(), ["onnx", "json"]);
        app.separation.open = true;
        app.set_picked(field, "htdemucs_fp16weights.onnx".into());
        assert_eq!(app.separation.path, "htdemucs_fp16weights.onnx");
        assert!(app.separation.worker.is_none());
        app.separation.open = false;
        app.set_picked(field, "manifest.json".into());
        assert_eq!(app.separation.path, "htdemucs_fp16weights.onnx");
    }

    #[test]
    fn separation_model_card_only_requests_a_browser_on_click() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut state = Manager { target: Some((1, 7)), ..Default::default() };
        state.set_models(
            vec![
                json!({"id":BANDS,"installed":true,"usable":true}),
                json!({"id":"htdemucs-4","name":"HTDemucs 4","installed":true,"usable":true,
                "stems":[{"name":"Drums"},{"name":"Bass"},{"name":"Other"},{"name":"Vocals"}]}),
            ],
            None,
        );
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(310., 480.)).build_ui_state(
            |ui, state: &mut Manager| {
                crate::kit::theme::install(ui.ctx());
                let _ = state.draw(ui, ui.max_rect());
            },
            state,
        );
        h.run();
        h.get_by_label("Drums · Bass · Other · Vocals");
        h.get_by_label("Separate stems");
        assert!(h.query_by_label("Split frequency bands").is_none());
        assert!(!h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::OpenUrl(_))));
        h.get_by_label("HTDemucs model card (Hugging Face)").click();
        let mut urls = Vec::new();
        for _ in 0..4 {
            h.step();
            for cmd in &h.output().platform_output.commands {
                if let egui::OutputCommand::OpenUrl(url) = cmd {
                    urls.push(url.url.clone());
                }
            }
        }
        assert_eq!(urls, [CARD]);
    }

    #[test]
    fn separation_prefers_usable_four_stems_then_tracks_choices_by_id() {
        let bands = json!({"id":BANDS,"installed":true,"usable":true});
        let bad = json!({"id":"bad","installed":true,"usable":false,"stems":[1,2,3,4]});
        let four = json!({"id":"htdemucs","installed":true,"usable":true,"stems":[1,2,3,4]});
        let new = json!({"id":"duo","installed":true,"usable":true,"stems":[1,2]});
        let mut state = Manager { target: Some((1, 7)), ..Default::default() };
        state.set_models(vec![bad.clone(), bands.clone()], None);
        assert_eq!(state.models[state.index], bands);
        state.set_models(vec![bands.clone(), bad, four.clone()], None);
        assert_eq!(state.models[state.index], four);
        state.set_models(vec![bands.clone(), new.clone(), four.clone()], Some("duo".into()));
        assert_eq!(state.models[state.index], new);
        state.set_models(vec![bands.clone(), four.clone(), new.clone()], None);
        assert_eq!(state.models[state.index], new);
        state.set_models(vec![bands.clone(), four.clone()], None);
        assert_eq!(state.models[state.index], four);
        state.preferred = Some(BANDS.into());
        state.set_models(vec![four, bands.clone()], None);
        assert_eq!(state.models[state.index], bands);
    }

    #[test]
    fn separation_errors_are_readable_and_unavailable_models_cannot_split() {
        use egui_kittest::{Harness, kittest::Queryable};
        let missing = "The model file weights/voice-model-large.onnx is missing. Check the local model folder.";
        let incompatible = "The model cannot run in this version: models that work on a spectrogram (onnx_stft_mask) are not supported yet";
        let state = Manager {
            target: Some((1, 7)),
            message: missing.into(),
            models: vec![
                json!({"id":"mask", "installed":true, "usable":false, "reason":incompatible}),
                json!({"id":"gone", "installed":false, "usable":false, "reason":null}),
                json!({"id":"band-splitter", "installed":true, "usable":true, "reason":null}),
            ],
            ..Default::default()
        };
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(400., 420.)).build_ui_state(
            |ui, state: &mut Manager| {
                crate::kit::theme::install(ui.ctx());
                let _ = state.draw(ui, ui.max_rect());
            },
            state,
        );
        harness.run();
        harness.get_by_label(missing);
        harness.get_by_label(incompatible);
        harness.get_by_label("Copy error details");
        assert!(harness.query_by_label("Separate stems").is_none());
        harness.get_by_label("Next model").click();
        harness.run();
        harness.get_by_label("Model missing. Install its local file, then refresh.");
        assert!(harness.query_by_label("Separate stems").is_none());
        harness.get_by_label("Next model").click();
        harness.run();
        harness.get_by_label("Split frequency bands");
        assert_eq!(harness.state().preferred.as_deref(), Some(BANDS));
        assert!(harness.query_by_label("Separate stems").is_none());
        harness.get_by_label(PATH_LABEL);
        harness.get_by_label("HTDemucs model card (Hugging Face)");
    }

    #[test]
    fn separation_menu_targets_only_one_audio_clip() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
            |ui, actions: &mut Vec<crate::kit::widgets::Action>| {
                crate::kit::theme::install(ui.ctx());
                crate::interaction::menus::reverse_item(ui, &[suhina_engine::model::ClipId(7)], actions);
            },
            Vec::new(),
        );
        harness.run();
        harness.get_by_label("Separate stems…").click();
        harness.run();
        let action = &harness.state()[0];
        assert_eq!(action.id, "menu.separateClip");
        assert_eq!(action.params, json!({"clip":7}));
    }

    #[test]
    fn separation_dialog_holds_shortcuts_and_discards_closed_jobs() {
        let mut app = App::new();
        let (tx, rx) = mpsc::channel();
        app.separation.open = true;
        app.separation.worker = Some(rx);
        assert!(app.dialog_holds_actions());
        app.separation.open = false;
        tx.send(Ok(Reply::List(vec![json!({"id":"stale"})], None))).unwrap();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            app.separation_dialog(ui, ui.max_rect());
        });
        output.textures_delta.clear();
        assert!(app.separation.models.is_empty());
        assert!(app.separation.worker.is_none());
    }
}
