// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! External prompts are deliberately separate from a scoped in-editor edit.
use super::*;
use egui::{Role, WidgetInfo};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

#[derive(Default)]
pub(super) struct Handoff {
    thread: String,
    prompt: String,
    approved: bool,
    pending: Option<Receiver<Value>>,
    checking: bool,
    selection: Option<String>,
    message: &'static str,
}

impl Handoff {
    pub(super) fn prepare(&mut self, goal: &str) {
        if self.pending.is_none() && !goal.trim().is_empty() {
            self.prompt = goal.to_owned();
            self.message = "";
        }
        self.clear_approval();
    }

    pub(super) fn reset_project(&mut self) {
        self.prompt.clear();
        self.thread.clear();
        self.selection = None;
        self.clear_approval();
        self.message = "";
    }

    fn start(&mut self, ui: &Ui, payload: Value) {
        self.checking = payload["op"] == "t3_check";
        self.approved = false;
        let (tx, rx) = channel();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new().name("pressure-t3".into()).spawn(move || {
            let _ = tx.send(review(payload).unwrap_or_default());
        });
        ui.ctx().request_repaint();
    }

    pub(super) fn clear_approval(&mut self) {
        self.approved = false;
    }

    pub(super) fn draw(&mut self, ui: &mut Ui) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    ui.spinner();
                    ui.label(if self.checking { "Checking thread…" } else { "Sending to T3 Code…" });
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                    return;
                }
                result => {
                    self.pending = None;
                    let result = result.unwrap_or_default();
                    self.message = match result["status"].as_str() {
                        Some("checked") if self.checking => {
                            self.selection = Some(format!(
                                "{} · {}",
                                result["provider"].as_str().unwrap_or_default(),
                                result["model"].as_str().unwrap_or_default()
                            ));
                            ""
                        }
                        Some("sent") => "Sent. Check the thread in T3 Code for results.",
                        Some("missing") => "Install the T3 Code command to send a prompt.",
                        Some("invalid") => "Use a plain thread ID and a nonempty prompt.",
                        _ if self.checking => "Could not verify this thread. Open T3 Code and check the ID.",
                        _ => "Delivery uncertain. Check T3 Code before trying again.",
                    };
                }
            }
        }
        ui.separator();
        section_mark(ui, "T3 Code");
        ui.small("Use an idle thread. This can answer a pending question. Its agent, tools and billing apply. Only the text below is sent. Pressure focus does not restrict external tools.");
        let thread =
            text_input(ui, egui::TextEdit::singleline(&mut self.thread).hint_text("T3 thread ID").char_limit(256));
        thread.widget_info(|| WidgetInfo::labeled(Role::TextInput, ui.is_enabled(), "T3 thread ID"));
        if thread.changed() {
            self.selection = None;
        }
        if button_if(ui, "Check T3 thread", !self.thread.trim().is_empty())
            .on_hover_text("Read its current provider and model. No prompt is sent.")
            .clicked()
        {
            self.selection = None;
            self.start(ui, json!({"op":"t3_check","thread":self.thread.trim()}));
            return;
        }
        if let Some(selection) = &self.selection {
            ui.small(selection);
        }
        let prompt = text_area(
            ui,
            egui::TextEdit::multiline(&mut self.prompt)
                .hint_text("Ask your agent for an image, video brief or production idea")
                .desired_width(ui.available_width())
                .desired_rows(3)
                .char_limit(4000),
        );
        prompt.widget_info(|| WidgetInfo::labeled(Role::TextInput, ui.is_enabled(), "T3 prompt"));
        if thread.changed() || prompt.changed() {
            self.approved = false;
            self.message = "";
        }
        let ready = !self.thread.trim().is_empty() && !self.prompt.trim().is_empty();
        if check_box(ui, "Approve this external prompt", self.approved).clicked() {
            self.approved ^= true;
        }
        if button_if(ui, "Send to T3 Code", ready && self.approved).clicked() {
            self.approved = false;
            let payload =
                json!({"op":"t3_send","thread":self.thread.trim(),"prompt":self.prompt.trim(),"confirmed":true});
            self.start(ui, payload);
        }
        if !self.message.is_empty() {
            ui.label(self.message);
        }
    }
}
