// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Local separation models and one offline clip job at a time.

use super::{
    App, Status,
    project_dialog::{CloseChoice, panel},
};
use crate::kit::{dialog, theme, widgets};
use egui::{Align2, Id, Key, Rect, Ui, Vec2};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};
use suhina_session::{SeparationResult, Session};

enum Reply {
    List(Vec<Value>),
    Stems(Box<SeparationResult>),
}

type Outcome = Result<Reply, String>;

#[derive(Default)]
pub(super) struct Manager {
    pub(super) open: bool,
    target: Option<(u64, u64)>,
    models: Vec<Value>,
    index: usize,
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
    Add,
    Remove,
    Refresh,
}

impl CloseChoice for Choice {
    fn close() -> Self {
        Self::Close
    }
}

impl Manager {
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
            if let Some((id, params)) = command {
                local.execute(id, &params).map_err(String::from)?;
            }
            let mut list = local.execute("separation.models", &json!({})).map_err(String::from)?;
            let models = list["models"].as_array_mut().ok_or("Missing model list")?;
            Ok(Reply::List(std::mem::take(models)))
        });
    }

    fn draw(&mut self, ui: &mut Ui, area: Rect) -> Option<Choice> {
        let style = dialog::enter("separation");
        let mut styled = style.ui(ui);
        let ui = &mut *styled;
        ui.set_min_size(area.size());
        let mut closed: Option<Choice> = None;
        let title = if self.target.is_some() { "Separate stems" } else { "Local separation models" };
        let body = panel(ui, &style, area, Vec2::new(460.0, 292.0), title, &mut closed);
        let painter = ui.painter_at(body);
        let row =
            |i: usize| Rect::from_min_size(body.min + Vec2::new(0., i as f32 * 24.), Vec2::new(body.width(), 20.));
        let half = |r: Rect, right: bool| {
            let w = r.width() / 2.;
            Rect::from_min_size(r.min + Vec2::new(if right { w } else { 0. }, 0.), Vec2::new(w, r.height())).shrink(1.)
        };
        let text = |i, line: &str| {
            widgets::text_in(
                &painter,
                row(i),
                Align2::LEFT_CENTER,
                line,
                theme::ui_font(theme::TEXT_SMALL),
                crate::kit::element::name_ink(),
            )
        };
        let button = |ui: &Ui, rect, label: &str| widgets::button(ui, &painter, rect, label, label);
        if ui.input(|i| i.key_pressed(Key::Escape)) || closed.is_some() {
            return Some(Choice::Close);
        }
        if self.worker.is_some() {
            text(0, &self.message);
            if self.cancel.is_some() {
                text(1, &format!("Inference: {}%", self.progress.load(Ordering::Relaxed)));
            }
            if self.cancel.is_some() && button(ui, row(2), "Cancel separation") {
                return Some(Choice::Close);
            }
            return None;
        }
        if !self.models.is_empty() {
            let halves = row(0);
            if button(ui, half(halves, false), "Previous model") {
                self.index = self.index.checked_sub(1).unwrap_or(self.models.len() - 1);
                self.confirm = false;
            }
            if button(ui, half(halves, true), "Next model") {
                self.index = (self.index + 1) % self.models.len();
                self.confirm = false;
            }
        }
        let mut reason = None;
        if let Some(model) = self.models.get(self.index) {
            let name = model["name"].as_str().unwrap_or_default();
            let id = model["id"].as_str().unwrap_or_default();
            text(1, &format!("{} / {}   {name}   ({id})", self.index + 1, self.models.len()));
            let stems =
                model["stems"].as_array().into_iter().flatten().filter_map(|s| s["name"].as_str()).collect::<Vec<_>>();
            text(2, &stems.join(" · "));
            text(3, model["license"]["spdx"].as_str().unwrap_or("No license"));
            if id != "band-splitter"
                && button(ui, row(4), if self.confirm { "Confirm removal of installed files" } else { "Remove model" })
            {
                if self.confirm {
                    return Some(Choice::Remove);
                }
                self.confirm = true;
            }
            reason = model["reason"].as_str().filter(|s| !s.trim().is_empty()).or_else(|| {
                if model["installed"] != true {
                    Some("Model missing. Install its local manifest, then refresh.")
                } else if model["usable"] != true {
                    Some("Model unavailable. Check its files and refresh.")
                } else {
                    None
                }
            });
            if reason.is_none() && self.target.is_some() && !self.confirm {
                if button(
                    ui,
                    row(9),
                    if self.keep { "Source after split: keep playing" } else { "Source after split: mute" },
                ) {
                    self.keep = !self.keep;
                }
                if button(ui, row(11), "Separate stems") {
                    return Some(Choice::Split);
                }
            }
        }
        text(5, "Local manifest path (manifest.json)");
        let response = widgets::text_input_at(ui, row(6), egui::TextEdit::singleline(&mut self.path));
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Local model manifest path"));
        if button(ui, half(row(7), false), "Install model") {
            return Some(Choice::Add);
        }
        if button(ui, half(row(7), true), "Refresh") {
            return Some(Choice::Refresh);
        }
        // The fitted row can hide the file name or the reason at the end of an error.
        let mut details = Vec::new();
        for (i, line) in [(8, self.message.as_str()), (9, reason.unwrap_or_default())] {
            if line.is_empty() {
                continue;
            }
            text(i, line);
            let response = ui.interact(row(i), Id::unique(("separation-error", i)), egui::Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, line));
            response.on_hover_text(line);
            details.push(line);
        }
        if !details.is_empty() && button(ui, row(10), "Copy error details") {
            ui.ctx().copy_text(details.join("\n"));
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
        self.separation = Manager { open: true, target, ..Default::default() };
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
                    Ok(Reply::List(models)) => {
                        state.models = models;
                        state.index = state.index.min(state.models.len().saturating_sub(1));
                        state.message.clear();
                    }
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
        harness.get_by_label("Model missing. Install its local manifest, then refresh.");
        assert!(harness.query_by_label("Separate stems").is_none());
        harness.get_by_label("Next model").click();
        harness.run();
        harness.get_by_label("Separate stems");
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
        tx.send(Ok(Reply::List(vec![json!({"id":"stale"})]))).unwrap();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            app.separation_dialog(ui, ui.max_rect());
        });
        output.textures_delta.clear();
        assert!(app.separation.models.is_empty());
        assert!(app.separation.worker.is_none());
    }
}
