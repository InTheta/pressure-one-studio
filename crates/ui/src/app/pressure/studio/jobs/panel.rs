// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The native generation panel sends the same staged requests as Studio MCP.
use super::*;
use crate::app::pressure::workspaces::{composer::wrap_for, page_keys};
use crate::kit::element::{accent_ink, error_ink, hint_ink, warning_ink};

/// The least width of a column beside the form, and the gap between them.
const SIDE: f32 = 290.;
const GAP: f32 = 16.;

/// How many parts stand side by side: the form, its helpers and the results. The form keeps the
/// width of its three cards before anything is put beside it.
fn page_columns(width: f32) -> usize {
    let form = 950.;
    if width >= form + 2. * (SIDE + GAP) {
        3
    } else if width >= form + SIDE + GAP {
        2
    } else {
        1
    }
}

/// Room for the local drafts beside the cost. Elsewhere they are under the form.
fn wide_header(ui: &Ui) -> bool {
    ui.available_width() >= 900.
}

pub(super) fn action(ui: &mut Ui, label: &str, disabled: Option<&str>) -> bool {
    // A button in a scope of its own does not start a new line by itself.
    if ui.layout().main_wrap() {
        wrap_for(ui, label);
    }
    let response = button_if(ui, label, disabled.is_none()).on_disabled_hover_text(disabled.unwrap_or_default());
    show_focus(ui, &response);
    response.clicked()
}

fn upload_waveform(ui: &mut Ui, peaks: &[Value]) {
    if peaks.is_empty() || peaks.len() > 512 {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(1.), 38.), egui::Sense::hover());
    let max = peaks.iter().filter_map(Value::as_f64).fold(0.0001, f64::max);
    let bars = peaks.len().min((rect.width() / 2.).max(1.) as usize);
    let painter = ui.painter_at(rect);
    for i in 0..bars {
        let bin = &peaks[i * peaks.len() / bars..(i + 1) * peaks.len() / bars];
        let peak = bin.iter().filter_map(Value::as_f64).fold(0., f64::max);
        let height = (peak / max) as f32 * rect.height() * 0.48;
        let x = rect.left() + (i as f32 + 0.5) * rect.width() / bars as f32;
        painter.vline(x, rect.center().y - height..=rect.center().y + height, egui::Stroke::new(1.4, accent_ink()));
    }
}

fn stage(job: &Value) -> &str {
    match job["state"].as_str() {
        Some("draft") => "Review draft",
        Some("confirmed") => "Confirmed",
        Some("running") => "Running",
        Some("submitted") => "Submitted",
        Some("ready") => "Ready",
        Some("unknown") => "Outcome unknown",
        Some("failed") => "Failed",
        Some("cancelled") => "Cancelled",
        Some("complete") => "Ready to preview",
        _ => "Check status",
    }
}

fn provider(job: &Value) -> &str {
    match job["provider"].as_str() {
        Some("lyria") => "Lyria 4 / OpenRouter",
        Some("suno") if job["audio_id"].is_string() && job["paid"] != true => "Suno preparation",
        Some("suno") => "Suno",
        _ => "Unknown provider",
    }
}

impl Studio {
    // Only an approval or a reviewable job can be invalidated by an edit.
    // Avoid serializing the entire editor twice per frame while composing.
    fn reviewed_request(&self) -> Option<Value> {
        let state = self.jobs.current.as_ref().and_then(|j| j["state"].as_str());
        (self.confirmed || matches!(state, Some("draft" | "confirmed"))).then(|| self.editor_request())
    }

    /// The provider, the account and the way to the review. It stays in view while the form scrolls.
    fn job_header(&mut self, ui: &mut Ui, locked: bool) {
        let state = self.jobs.current.as_ref().and_then(|j| j["state"].as_str());
        let reviewing = matches!(state, Some("draft" | "confirmed" | "running" | "unknown"));
        let mut review = false;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!locked, |ui| {
                let providers = [("Suno", true), ("Lyria 4", false)];
                if let Some(suno) = cards::switch(ui, "Provider", &providers, self.jobs.suno) {
                    self.invalidate_job();
                    self.jobs.suno = suno;
                }
            });
            if !reviewing && ui.available_size_before_wrap().x < 96. {
                ui.end_row();
            }
            let room = ui.available_size_before_wrap().x;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !reviewing {
                    let reason = locked
                        .then_some("Wait for the current operation")
                        .or_else(|| self.unsupported())
                        .or((!self.jobs.suno && self.prompt.trim().is_empty()).then_some("Describe the music first"));
                    let size = egui::vec2(room.min(110.), HEIGHT);
                    ui.allocate_ui(size, |ui| review = cards::main_action(ui, self.review_label(), reason));
                }
                if room > 420. {
                    self.account_line(ui);
                }
            });
            if review {
                self.confirmed = false;
                self.job_action(ui, "studio.generationDraft", self.editor_request());
            }
        });
        if ui.available_width() <= 540. {
            ui.horizontal_wrapped(|ui| self.account_line(ui));
        }
    }

    /// The plan and balances Suno gave at the last check, never a plan assumed from elsewhere.
    fn account_line(&mut self, ui: &mut Ui) {
        if !self.jobs.suno {
            return;
        }
        let known = self.jobs.account.is_object();
        if self.jobs.sync.pending.is_some() {
            ui.small("Checking Suno…");
            return;
        }
        let label = if known { "Refresh plan" } else { "Check plan" };
        if action(ui, label, self.jobs.busy().then_some("Wait for the current operation")) {
            self.job_action(ui, "studio.generationLibrary", json!({"action":"status"}));
        }
        let plan = self.jobs.account["message"]
            .as_str()
            .filter(|_| known)
            .unwrap_or(self.jobs.sync.problem.as_deref().unwrap_or("Suno plan not checked"));
        ui.small(plan).on_hover_text("As Suno reported at the last check. Checking spends no credits.");
    }

    /// What the request on screen costs, as far as Suno said it, before it is reviewed.
    fn cost_line(&self) -> String {
        if !self.jobs.suno {
            return "One paid OpenRouter request. Its cost shows once it is done.".into();
        }
        let request = self.editor_request();
        if let Some(price) = account::price(&self.jobs.account, &request) {
            return price;
        }
        match request["operation"].as_str() {
            Some("upload") => "No song is generated and no credits are asked for.",
            Some("full_song") => "Suno lists this join as free.",
            Some("image" | "video") => "The quote has the price, before you accept it.",
            _ => "Paid with Suno credits. Suno gives no price for this here.",
        }
        .into()
    }

    /// The form, its helpers and the results. A wide page has them side by side, each with a scroll
    /// of its own, so the form keeps its place. Otherwise they follow each other, the form first.
    pub(in crate::app) fn job_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(6., 5.);
        self.refresh_suno(ui);
        let busy = self.jobs.busy();
        let state = self.jobs.current.as_ref().and_then(|v| v["state"].as_str());
        let locked = busy || matches!(state, Some("running" | "unknown")) || self.pending.is_some();
        let preparing = self.jobs.current.as_ref().is_some_and(|j| j["audio_id"].is_string() && !j["suno"].is_object())
            && matches!(state, Some("draft" | "confirmed" | "running"));
        let columns = page_columns(ui.available_width());
        if columns == 1 {
            let pinned_cancel = matches!(state, Some("draft" | "confirmed"));
            self.page_header(ui, preparing, locked);
            if pinned_cancel
                && action(ui, "Cancel job", busy.then_some("A request is in progress"))
                && let Some(id) = self.jobs.current.as_ref().map(|job| job["id"].clone())
            {
                self.job_action(ui, "studio.generationCancel", json!({"id":id}));
            }
            let mut scroll = egui::ScrollArea::vertical().id_salt("generation-jobs").auto_shrink([false, true]);
            if std::mem::take(&mut self.jobs.reset_form_scroll) {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show(ui, |ui| {
                page_keys(ui);
                // What waits for a decision comes before the form it was made from.
                self.review_card(ui, pinned_cancel);
                if !preparing {
                    self.request_form(ui, locked);
                    ui.add_enabled_ui(!locked, |ui| self.helpers(ui, false));
                }
                ui.separator();
                self.recent_jobs(ui);
            });
            return;
        }
        self.jobs.reset_form_scroll = false;
        let area = ui.available_rect_before_wrap();
        let side = (area.width() * 0.2).clamp(SIDE, 360.);
        let form = area.width() - (columns - 1) as f32 * (side + GAP);
        let part = |index: usize| {
            let (left, width) =
                if index == 0 { (0., form) } else { (form + GAP + (index - 1) as f32 * (side + GAP), side) };
            egui::Rect::from_min_size(area.min + egui::vec2(left, 0.), egui::vec2(width, area.height()))
        };
        for index in 0..columns {
            let rect = part(index);
            if index > 0 {
                let line = egui::Stroke::new(1., ui.visuals().widgets.noninteractive.bg_stroke.color);
                ui.painter().vline(rect.left() - GAP / 2., rect.y_range(), line);
            }
            let layout = egui::Layout::top_down(egui::Align::Min);
            let mut child =
                ui.new_child(egui::UiBuilder::new().id_salt(("suno-part", index)).max_rect(rect).layout(layout));
            let ui = &mut child;
            ui.set_clip_rect(ui.clip_rect().intersect(rect.expand(2.)));
            if index == 0 {
                self.page_header(ui, preparing, locked);
            }
            let scroll = egui::ScrollArea::vertical().id_salt(("suno-scroll", index)).auto_shrink([false, true]);
            scroll.show(ui, |ui| {
                if index == 0 {
                    page_keys(ui);
                    if preparing {
                        ui.label("Prepare or cancel the audio beside this form first.");
                    } else {
                        self.request_form(ui, locked);
                    }
                }
                if index == 1 && columns == 3 && !preparing {
                    ui.add_enabled_ui(!locked, |ui| self.helpers(ui, true));
                }
                if index + 1 == columns {
                    self.review_card(ui, false);
                    if columns == 2 && !preparing {
                        ui.add_enabled_ui(!locked, |ui| self.helpers(ui, false));
                        ui.separator();
                    }
                    self.recent_jobs(ui);
                }
            });
        }
        ui.advance_cursor_after_rect(area);
    }

    fn page_header(&mut self, ui: &mut Ui, preparing: bool, locked: bool) {
        if !preparing {
            self.job_header(ui, locked);
            let cost = format!("Review before sending · {}", self.cost_line());
            if wide_header(ui) {
                ui.horizontal(|ui| {
                    ui.small(cost);
                    // At the right end, and still walked from left to right.
                    let font = theme::ui_font(theme::TEXT_SMALL);
                    let gap = ui.spacing().item_spacing.x;
                    let taken: f32 = self
                        .draft_actions()
                        .iter()
                        .map(|(label, _)| (widgets::text_width(ui, label, font.clone()) + 16.).ceil() + gap)
                        .sum();
                    ui.add_space((ui.available_width() - taken).max(0.));
                    ui.add_enabled_ui(!locked, |ui| self.local_drafts(ui));
                });
            } else {
                ui.small(cost);
            }
        }
        self.attach_notice(ui);
    }

    fn review_card(&mut self, ui: &mut Ui, pinned_cancel: bool) {
        let Some(job) = self.jobs.current.as_ref() else { return };
        // Older receipts only identify an early cancellation by its fixed worker message.
        if job["state"] == "cancelled"
            && (job["code"] == "cancelled_before_submission"
                || (job["code"].is_null() && job["message"] == "Cancelled before submission."))
        {
            ui.small("Cancelled before submission.");
            return;
        }
        let job = job.clone();
        cards::card(ui, egui::Id::unique("create-review"), true, |ui| self.job_details(ui, &job, pinned_cancel));
    }

    /// Ways to a draft that are not the form itself.
    fn helpers(&mut self, ui: &mut Ui, beside: bool) {
        self.form_panel(ui, beside);
        self.stem_brief(ui);
    }

    fn request_form(&mut self, ui: &mut Ui, locked: bool) {
        ui.add_enabled_ui(!locked, |ui| {
            let before = self.reviewed_request();
            if self.jobs.suno {
                self.suno_settings(ui);
            } else {
                self.source_row_at(None);
                ui.small("OpenRouter · Text to music");
                let edit = text_area(
                    ui,
                    egui::TextEdit::multiline(&mut self.prompt)
                        .desired_width(ui.available_width())
                        .desired_rows(8)
                        .char_limit(4000)
                        .hint_text("Describe tempo, instrumentation and arrangement..."),
                );
                edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Music prompt"));
                ui.horizontal_wrapped(|ui| {
                    if action(ui, "Load latest MCP draft", None) {
                        self.invalidate_job();
                        self.submit(ui, json!({"op":"studio_draft"}));
                    }
                    ui.small(format!("{} / 4000", self.prompt.chars().count()));
                });
            }
            if before.is_some_and(|request| self.editor_request() != request) {
                self.invalidate_job();
            }
            if !wide_header(ui) {
                self.local_drafts(ui);
            }
            ui.small("Review and local saves cost no credits.");
        });
        if !self.status.is_empty() && !self.jobs.current.as_ref().is_some_and(|j| j["message"] == self.status) {
            ui.small(&self.status);
        }
    }

    /// What can be saved and loaded now. A file to upload is part of neither.
    fn draft_actions(&self) -> Vec<(&'static str, &'static str)> {
        let all = [
            ("Save draft", "studio.saveDraft"),
            ("Load draft", "studio.loadDraft"),
            ("Save preset", "studio.savePreset"),
            ("Load preset", "studio.loadPreset"),
        ];
        let kept = all.into_iter().filter(|(_, command)| match *command {
            "studio.saveDraft" => !self.uploading(),
            "studio.savePreset" => self.jobs.suno && !self.uploading(),
            _ => true,
        });
        kept.collect()
    }

    /// Drafts and presets on this computer.
    fn local_drafts(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (label, command) in self.draft_actions() {
                if action(ui, label, None) {
                    self.job_action(ui, command, json!({}));
                }
            }
        });
    }

    fn recent_jobs(&mut self, ui: &mut Ui) {
        let blocked = self.jobs.busy()
            || self
                .jobs
                .current
                .as_ref()
                .is_some_and(|j| matches!(j["state"].as_str(), Some("draft" | "confirmed" | "running")));
        ui.horizontal_wrapped(|ui| {
            ui.strong("Recent jobs");
            if action(ui, "Refresh history", blocked.then_some("Finish or cancel the current job first")) {
                self.job_action(ui, "studio.generationList", json!({}));
            }
        });
        if self.jobs.history.is_empty() && self.jobs.current.is_none() {
            ui.small("Progress and results show here.");
        }
        let mut selected = None;
        for job in self.jobs.history.iter().take(24) {
            let Some(id) = job["id"].as_str() else { continue };
            let label = format!("{} · {} · {id}", provider(job), stage(job));
            ui.push_id(id, |ui| {
                ui.add_enabled_ui(!blocked, |ui| {
                    let open = choice(ui, &label, self.jobs.current.as_ref().is_some_and(|j| j["id"] == id))
                        .on_hover_text(&label)
                        .on_disabled_hover_text("Finish or cancel the current job first");
                    show_focus(ui, &open);
                    if open.clicked() {
                        selected = Some(id.to_owned());
                    }
                });
            });
        }
        if let Some(id) = selected {
            self.confirmed = false;
            self.job_action(ui, "studio.generationStatus", json!({"id":id}));
        }
        self.connection_summary(ui);
    }

    fn job_details(&mut self, ui: &mut Ui, job: &Value, pinned_cancel: bool) {
        let state = job["state"].as_str().unwrap_or_default();
        let color = match state {
            "failed" => error_ink(),
            "unknown" => warning_ink(),
            "cancelled" => hint_ink(),
            _ => accent_ink(),
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(provider(job));
            ui.colored_label(color, stage(job));
        });
        if let Some(model) = job["model"].as_str() {
            ui.small(model);
        }
        if let Some(seconds) = job["duration_seconds"].as_f64() {
            ui.small(format!("{seconds:.2} s · verified audio"));
        }
        if let Some(seconds) = job["duration_s"].as_f64() {
            ui.small(format!("{seconds} s · quoted duration"));
        }
        if let Some(audio) = job["audio_id"].as_str() {
            let name = job["names"]["audio_id"].as_str().unwrap_or(audio);
            ui.label(format!("Source · {name}")).on_hover_text(audio);
        }
        if let Some(path) = job["upload_path"].as_str() {
            if let Some(peaks) = job["waveform"].as_array() {
                upload_waveform(ui, peaks);
            }
            ui.label(format!("File · {path}"));
            if let Some(bytes) = job["upload_bytes"].as_u64() {
                ui.small(format!("{bytes} bytes"));
            }
        }
        if let Some(format) = job["format"].as_str() {
            ui.small(format!("Format · {format}"));
        }
        if let Some(operation) = job["operation"].as_str() {
            ui.label(format!("Operation · {}", operation.replace('_', " ")));
        }
        if matches!(state, "draft" | "confirmed")
            && let Some(settings) = job["suno"].as_object()
        {
            for (key, value) in settings {
                if key == "model" && visual(job) {
                    continue;
                }
                let label = key.replace('_', " ");
                if let Some(name) = job["names"][key.as_str()].as_str() {
                    ui.small(format!("{} · {name}", label.trim_end_matches(" ids").trim_end_matches(" id")))
                        .on_hover_text(value.to_string());
                } else {
                    ui.small(format!(
                        "{label} · {}",
                        value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string())
                    ));
                }
            }
        }
        if let Some(destination) = job["destination"].as_str() {
            ui.small(format!("Destination · {destination}"));
        }
        if let Some(impact) = job["credit_impact"].as_str() {
            ui.label(impact);
        } else if job["paid"] == true {
            ui.label("Paid request · exact cost unavailable");
        }
        if job["paid"] == true
            && job["provider"] == "suno"
            && let Some(credits) = self.jobs.account["credits"].as_f64()
        {
            if visual(job) {
                if let Some(left) = self.jobs.account["visuals"].as_u64() {
                    ui.small(format!("{left} visual credits left at the last check"));
                }
            } else {
                ui.small(format!("{credits} Suno credits left at the last check"));
            }
        }
        if let Some(message) = job["message"].as_str().filter(|s| !s.is_empty()) {
            ui.small(message);
        }
        let Some(id) = job["id"].as_str() else { return };
        ui.small(format!("Job · {id}"));
        let busy = self.jobs.busy();
        let wait = busy.then_some("A request is in progress");
        let paid = job["paid"].as_bool().unwrap_or(true);
        let same_request = matches!(state, "draft" | "confirmed") && self.matches_editor(job);
        let approval = wait.or_else(|| if job["suno"].is_object() { self.unsupported() } else { None });
        if !same_request && matches!(state, "draft" | "confirmed") {
            ui.colored_label(warning_ink(), "The prompt or provider changed. Cancel and review a new draft.");
        }
        match state {
            "draft" => {
                if visual(job) && !job["video_credits"].is_number() {
                    if action(
                        ui,
                        if job["operation"] == "image" { "Request image quote" } else { "Request video quote" },
                        approval.or((!same_request).then_some("Review a fresh draft first")),
                    ) {
                        self.confirmed = false;
                        self.job_action(ui, "studio.generationQuote", json!({"id":id}));
                    }
                } else if paid {
                    let accept = check_box(ui, "Accept one paid request", self.confirmed);
                    show_focus(ui, &accept);
                    if accept.clicked() {
                        self.confirmed = !self.confirmed;
                    }
                }
                let reason = approval
                    .or((visual(job) && !job["video_credits"].is_number()).then_some("Request the visual price first"))
                    .or((!same_request || !job["review"].is_string()).then_some("Review a fresh draft first"))
                    .or((paid && !self.confirmed).then_some("Accept the cost for this request first"));
                if action(ui, "Confirm draft", reason) {
                    self.confirmed = false;
                    self.job_action(
                        ui,
                        "studio.generationConfirm",
                        json!({"id":id,"review":job["review"],"accept_cost":paid}),
                    );
                }
            }
            "confirmed" => {
                let upload = job["operation"] == "upload";
                ui.small(if upload {
                    "This sends the reviewed audio file to Suno."
                } else if job["operation"] == "full_song" {
                    "Submitting asks Suno for the free join."
                } else if paid {
                    "Submitting sends the prompt and may use credits."
                } else {
                    "Prepare this unlocked file for preview."
                });
                if action(
                    ui,
                    if upload {
                        "Send file to Suno"
                    } else if job["operation"] == "full_song" {
                        "Submit free request"
                    } else if paid {
                        "Submit paid request"
                    } else {
                        "Prepare audio"
                    },
                    approval.or((!same_request).then_some("Review the new prompt first")),
                ) {
                    self.job_action(ui, "studio.generationSubmit", json!({"id":id}));
                }
            }
            "complete" => {
                let blocked = wait.or(self.pending.is_some().then_some("Wait for the local take library"));
                if let Some(path) = job["path"].as_str()
                    && action(ui, "Add to arrangement", blocked)
                {
                    match self.generation("studio.generationPreview", &json!({"id":id}), ui.ctx()) {
                        Ok(_) => self.jobs.add_result = Some((id.to_owned(), path.into())),
                        Err(message) => self.status = message,
                    }
                }
                if action(
                    ui,
                    "Preview result",
                    wait.or(self.pending.is_some().then_some("Wait for the local take library")),
                ) {
                    self.job_action(ui, "studio.generationPreview", json!({"id":id}));
                }
            }
            "submitted" | "ready" => {
                if let Some(video) = job["video_id"].as_str() {
                    let kind = if job["operation"] == "image" { "Image" } else { "Video" };
                    ui.label(format!("{kind} · {video}"));
                    if let Some(asset) = job["asset_id"].as_str() {
                        ui.label(format!("Asset · {asset}"));
                    }
                    if let Some(url) = job["suno_url"].as_str() {
                        ui.label(url);
                        if action(ui, if kind == "Image" { "Copy image link" } else { "Copy video link" }, None) {
                            ui.ctx().copy_text(url.to_owned());
                        }
                    } else {
                        ui.small("Check status for the finished visual.");
                    }
                } else if job["group_id"].is_string() && job["audio_id"].is_string() {
                    if action(ui, "Find split stems", wait) {
                        self.jobs.reveal = Some("suno");
                        self.job_action(
                            ui,
                            "studio.generationLibrary",
                            json!({"action":"stems","audio_id":job["audio_id"],"group_id":job["group_id"]}),
                        );
                    }
                } else {
                    if job["operation"] == "upload" {
                        ui.small("Upload submitted. Check status for your source, then choose how to use it.");
                    } else {
                        ui.small(
                            "Choose a download or review a stem split. Preview downloaded audio to add it to Arrange.",
                        );
                    }
                }
                for audio in job["audio_ids"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    ui.push_id(audio, |ui| {
                        ui.label(audio);
                        ui.horizontal_wrapped(|ui| {
                            if action(ui, "Copy ID", None) {
                                ui.ctx().copy_text(audio.to_owned());
                            }
                            let uploaded = job["operation"] == "upload";
                            for (label, what) in [
                                ("Use as reference", "create"),
                                ("Cover this audio", "cover"),
                                ("Extend this audio", "extend"),
                            ] {
                                if (what == "create" || uploaded)
                                    && action(ui, label, wait)
                                    && let Err(message) = self.create_from_browser(audio, "", what)
                                {
                                    self.status = message;
                                }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            for (label, what) in [("Download WAV", "wav"), ("MP3", "mp3"), ("Get stems", "split")] {
                                if action(ui, label, wait)
                                    && let Err(message) = self.create_from_browser(audio, "", what)
                                {
                                    self.status = message;
                                }
                            }
                        });
                    });
                }
            }
            "unknown" => {
                ui.colored_label(warning_ink(), "Check provider usage and status before starting another job.");
                if action(ui, "Leave in history", wait) {
                    self.jobs.history.retain(|entry| entry["id"] != id);
                    let mut receipt = job.clone();
                    if let Some(record) = receipt.as_object_mut() {
                        for field in ["prompt", "suno", "review", "path", "upload_path", "upload_sha256"] {
                            record.remove(field);
                        }
                    }
                    self.jobs.history.insert(0, receipt);
                    self.jobs.history.truncate(100);
                    self.jobs.current = None;
                    self.prompt.clear();
                    self.confirmed = false;
                    self.status = "Outcome unknown. Check the provider before making another request.".into();
                    return;
                }
            }
            "running" if paid => {
                ui.small("Cancelling cannot reverse provider charges.");
            }
            _ => {}
        }
        ui.horizontal_wrapped(|ui| {
            let submitting = self.jobs.request.as_ref().is_some_and(|(op, _)| op == "generation_submit");
            if !pinned_cancel
                && matches!(state, "draft" | "confirmed" | "running" | "unknown")
                && action(ui, "Cancel job", if state == "running" && submitting { None } else { wait })
            {
                self.confirmed = false;
                self.job_action(ui, "studio.generationCancel", json!({"id":id}));
            }
            if !matches!(state, "draft" | "confirmed") && action(ui, "Check status", wait) {
                let mut params = json!({"id":id});
                if state == "submitted" {
                    params["refresh"] = json!(true);
                }
                self.job_action(ui, "studio.generationStatus", params);
            }
        });
    }
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
