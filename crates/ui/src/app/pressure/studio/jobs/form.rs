// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Project-local, opt-in text context and a separate preview before studio.editDraft.
use super::*;
use crate::App;
use panel::action;

const TARGETS: [(&str, &str); 4] =
    [("song", "Suno Advanced"), ("lyria", "Lyria"), ("video", "Video"), ("sounds", "Sounds")];
const AGENTS: [&str; 4] = ["Codex", "Claude Code", "OpenRouter", "T3 Code"];

#[derive(Default)]
pub(super) struct Form {
    target: usize,
    agent: usize,
    model: String,
    thread: String,
    brief: String,
    json: String,
    picker: bool,
    proposal: Option<Value>,
    pending: Option<Value>,
    reviewed: Option<Value>,
}

fn song_notes(draft: &Value) -> String {
    let mut notes = Vec::new();
    for key in ["title", "style", "negative_style", "lyrics", "description", "prompt", "key", "tempo", "instrumental"] {
        if let Some(value) = draft["suno"].get(key).or_else(|| draft.get(key)) {
            notes.push(format!("{key}: {}", value.as_str().map_or_else(|| value.to_string(), str::to_owned)));
        }
    }
    notes.join("\n")
}

impl Form {
    fn add(&mut self, notes: &str) {
        if !self.brief.is_empty() {
            self.brief.push('\n');
        }
        self.brief.push_str(notes);
    }

    fn request(&self) -> Value {
        let writer = AGENTS[self.agent];
        let mut p = json!({"op":"studio_form","target":TARGETS[self.target].0,"brief":self.brief.trim(),"provider":writer,"accept_cost":true});
        if writer == "OpenRouter" && !self.model.is_empty() {
            p["model"] = json!(self.model);
        }
        if writer == "T3 Code" {
            p["thread"] = json!(self.thread.trim());
            p["confirmed"] = json!(true);
        }
        p
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        context: Option<&Context>,
        current: &Value,
        analysis: Option<String>,
        key_known: Option<bool>,
    ) -> Option<Value> {
        let mut request = None;
        ui.small("1. Add project or form context · 2. Choose writer · 3. Review & apply draft");
        ui.horizontal_wrapped(|ui| {
            for (i, (_, name)) in TARGETS.iter().enumerate() {
                ui.selectable_value(&mut self.target, i, *name);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, name) in AGENTS.iter().enumerate() {
                ui.selectable_value(&mut self.agent, i, *name);
            }
        });
        let writer = AGENTS[self.agent];
        let mut reason = None;
        match writer {
            "OpenRouter" => {
                let label = ui.label("Writing model · default qwen/qwen3.7-flash");
                text_input(ui, egui::TextEdit::singleline(&mut self.model).char_limit(96).hint_text("vendor/model"))
                    .labelled_by(label.id);
                reason = writing::model_error(&self.model);
                if key_known == Some(false) {
                    crate::app::pressure::router_settings_button(ui);
                }
                ui.small("One paid OpenRouter text request. Actual cost shown when reported.");
            }
            "T3 Code" => {
                let label = ui.label("Existing T3 thread ID");
                text_input(ui, egui::TextEdit::singleline(&mut self.thread).char_limit(256)).labelled_by(label.id);
                ui.small("Sends the brief to this thread with its own model, history and permissions. Usage may cost credits. Paste its JSON reply below.");
                if self.thread.trim().is_empty() {
                    reason = Some("Enter the destination thread ID");
                }
            }
            _ => {
                ui.small(format!("One text request using your {writer} plan and default model. Usage limits apply."));
            }
        }
        ui.small("Only the brief below and draft instructions go to the writer. Keep notes here for later edits. No audio is attached.");
        ui.horizontal_wrapped(|ui| {
            if let Some(project) = context
                && action(ui, "Add project and selection", None)
            {
                self.add(&project.summary());
            }
            let notes = song_notes(current);
            if !notes.is_empty() && action(ui, "Add current form text", None) {
                self.add(&notes);
            }
            if let Some(notes) = analysis
                && action(ui, "Add source analysis", None)
            {
                self.add(&notes);
            }
            if !self.brief.trim().is_empty() && action(ui, "Copy notes for Agents or Mastering", None) {
                ui.ctx().copy_text(self.brief.clone());
            }
            if action(ui, "Clear brief", None) {
                self.brief.clear();
            }
        });
        let label = ui.label("Song brief and shared notes");
        text_area(
            ui,
            egui::TextEdit::multiline(&mut self.brief)
                .desired_rows(4)
                .desired_width(ui.available_width())
                .hint_text("Mood, vocals, key, timing, exclusions or revision…"),
        )
        .labelled_by(label.id);
        let len = self.brief.trim().chars().count();
        if !(1..=2000).contains(&len) {
            reason = Some("Use 1 to 2000 characters");
        }
        ui.small(format!("{len} / 2000 · {}", reason.unwrap_or("Review the text and selected writer before sending.")));
        let title = if writer == "T3 Code" {
            "Send brief to T3 Code".to_owned()
        } else {
            format!("Request text draft with {writer}")
        };
        let candidate = self.request();
        if self.reviewed.as_ref() != Some(&candidate) {
            self.reviewed = None;
        }
        if self.reviewed.is_some() {
            ui.strong(format!("{} with {writer}", TARGETS[self.target].1));
            ui.label(self.brief.trim());
            if action(ui, &title, reason) {
                request = self.reviewed.take();
            } else if action(ui, "Cancel text request", None) {
                self.reviewed = None;
            }
        } else if action(ui, "Review text request", reason) {
            self.reviewed = Some(candidate);
        }
        ui.separator();
        if action(ui, "Load draft JSON", None) {
            self.picker = true;
        }
        let label = ui.label("Paste or inspect draft JSON");
        text_area(
            ui,
            egui::TextEdit::multiline(&mut self.json)
                .desired_rows(3)
                .desired_width(ui.available_width())
                .char_limit(65536),
        )
        .labelled_by(label.id);
        if action(ui, "Check JSON locally", self.json.is_empty().then_some("Load or paste JSON first")) {
            request = Some(json!({"op":"studio_form_check","json":self.json}));
        }
        request
    }
}

impl Studio {
    pub(super) fn receive_form(&mut self, reply: Value) -> Result<(), String> {
        let f = &mut self.jobs.form;
        if reply["sent"] == true {
            self.status = "Check T3 Code and paste the JSON reply here.".into();
            return Ok(());
        }
        if !reply["draft"].is_object() {
            return Err("No editable draft returned".into());
        }
        f.proposal = Some(reply);
        self.status = "Draft ready for review. The current form is unchanged.".into();
        Ok(())
    }

    pub(in crate::app::pressure) fn example_brief(&mut self, example: &str) {
        let form = &mut self.jobs.form;
        if form.brief.trim().is_empty() {
            form.brief = example.into();
        }
    }

    pub(super) fn form_panel(&mut self, ui: &mut Ui) {
        let open = std::mem::take(&mut self.reveal_brief).then_some(true);
        // Keep the editor in view until the user opens the brief or an action requests it.
        let header = egui::CollapsingHeader::new("Draft from one brief").open(open);
        header.show(ui, |ui| {
            let current = self.editor_request();
            let key_known = self.jobs.connections.key_status();
            let f = &mut self.jobs.form;
            if let Some(reply) = &f.proposal {
                ui.strong("Review replacement draft");
                ui.label(format!(
                    "{} {}",
                    reply["provider"].as_str().unwrap_or_default(),
                    reply["model"].as_str().unwrap_or_default()
                ));
                if let Some(cost) = reply["cost_usd"].as_f64() {
                    ui.label(format!("Writing cost · USD {cost}"));
                }
                ui.label(serde_json::to_string_pretty(&reply["draft"]).unwrap_or_default());
                let changed = f.pending.as_ref() != Some(&current);
                if changed {
                    ui.label("The current form changed. Discard this suggestion and review again.");
                }
                if action(ui, "Apply to editable form", changed.then_some("Form changed")) {
                    let draft = reply["draft"].clone();
                    f.proposal = None;
                    self.job_action(ui, "studio.editDraft", draft);
                } else if action(ui, "Discard draft suggestion", None) {
                    f.proposal = None;
                }
                return;
            }
            if let Some(request) =
                f.controls(ui, self.context.as_ref(), &current, self.jobs.insight.brief_notes(&current), key_known)
            {
                f.reviewed = None;
                f.pending = Some(current);
                self.status = "Preparing a text draft…".into();
                if let Err(error) = self.jobs.send(request) {
                    self.status = error;
                }
            }
        });
    }
}

impl App {
    pub fn take_create_json_picker(&mut self) -> bool {
        std::mem::take(&mut self.engineer.studio.jobs.form.picker)
    }
    pub fn stage_create_json(&mut self, path: &std::path::Path) {
        use std::io::Read;
        let studio = &mut self.engineer.studio;
        let mut text = String::new();
        if !path.is_file()
            || std::fs::File::open(path).and_then(|file| file.take(65537).read_to_string(&mut text)).is_err()
            || text.len() > 65536
        {
            studio.status = "Choose a UTF-8 JSON draft up to 64 KiB.".into();
            return;
        }
        studio.jobs.form.json = text;
        studio.status = "Loaded locally. Check JSON to preview the draft.".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_is_opt_in_and_targets_share_the_reviewed_brief() {
        let mut f = Form::default();
        let notes = song_notes(
            &json!({"provider":"suno","suno":{"lyrics":"line","style":"warm","voice_id":"private"},"upload_path":"private"}),
        );
        assert_eq!(notes, "style: warm\nlyrics: line");
        assert_eq!(f.request()["brief"], "");
        f.add(&notes);
        f.model = "vendor/custom".into();
        f.agent = 2;
        assert_eq!(f.request()["model"], "vendor/custom");
        f.agent = 3;
        f.target = 2;
        let req = f.request();
        assert_eq!(req["target"], "video");
        assert_eq!(req["brief"], notes);
        assert!(req.get("model").is_none());
    }

    #[test]
    fn brief_starts_compact_and_the_guide_can_open_it() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(296., 960.))
            .build_ui_state(|ui, studio: &mut Studio| studio.form_panel(ui), Studio::default());
        h.run();
        h.get_by_label("Draft from one brief");
        assert!(h.query_by_label("Review text request").is_none());
        h.state_mut().reveal_brief = true;
        h.run();
        h.get_by_label("Review text request");
        assert!(!h.state().reveal_brief);
    }

    #[test]
    fn changing_writer_invalidates_review_and_t3_is_never_automatic() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(296., 960.)).build_ui_state(
            |ui, f: &mut Form| {
                assert!(f.controls(ui, None, &Value::Null, None, None).is_none());
            },
            Form { brief: "quiet piano".into(), ..Form::default() },
        );
        h.run();
        h.get_by_label("Review text request").click();
        h.run();
        h.get_by_label("Request text draft with Codex");
        h.get_by_label("T3 Code").click();
        h.run();
        assert!(h.state().reviewed.is_none());
        assert!(h.query_by_label("Send brief to T3 Code").is_none());
        h.get_by_label("Load draft JSON").click();
        h.run();
        assert!(h.state().picker);
    }

    #[test]
    fn only_matching_source_analysis_is_available() {
        let mut insight = insight::Insight::default();
        insight.begin("analysis", &json!({"audio_id":"song"}));
        insight.finish("suno_analysis", &json!({"data":{"key":"Am","bpm":110,"labels":["ambient"],"url":"private"}}));
        assert!(insight.brief_notes(&json!({"audio_id":"other"})).is_none());
        let notes = insight.brief_notes(&json!({"suno":{"song_id":"song"}})).unwrap();
        assert!(notes.contains("Am") && notes.contains("ambient") && !notes.contains("private"));
    }

    #[test]
    fn mock_review_then_apply_never_submits() {
        let mut studio = Studio::default();
        studio.set_destination(Some((1, 1)), "Fixture");
        let before = studio.editor_request();
        let draft = json!({"provider":"suno","mode":"custom","suno":{"title":"Example","style":"warm","negative_style":"thin","lyrics":"line","controls":{"weirdness":0.2,"style_influence":0.7,"variety":1}}});
        studio.jobs.form.pending = Some(before.clone());
        studio.finish_job("studio_form", json!({"ok":true,"draft":draft})).unwrap();
        assert_eq!(before, studio.editor_request());
        let accepted = studio.jobs.form.proposal.take().unwrap();
        studio.generation("studio.editDraft", &accepted["draft"], &egui::Context::default()).unwrap();
        assert_eq!(studio.editor_request(), draft);
        assert!(!studio.jobs.busy() && studio.jobs.current.is_none() && !studio.confirmed);
        studio.set_destination(Some((2, 1)), "Other");
        assert!(studio.jobs.form.pending.is_none());
    }
}
