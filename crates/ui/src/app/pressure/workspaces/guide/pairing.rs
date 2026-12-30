// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Pairing {
    code: String,
    token: String,
    job: Option<Value>,
    next: Option<Instant>,
    pending: Option<Receiver<Result<Value, String>>>,
    note: String,
}
impl Pairing {
    fn send(&mut self, ui: &Ui, op: &str) {
        let payload = json!({"op":op,"ticket":self.token,"code":self.code,"job":self.job});
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ui.ctx().clone();
        self.pending = Some(rx);
        self.note = match op {
            "agentPair" => "Checking desktop sign-ins…",
            "agentRun" => "Running once on this computer…",
            _ => "Cloud Studio",
        }
        .into();
        std::thread::spawn(move || {
            let _ = tx.send(review(payload));
            ctx.request_repaint();
        });
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.strong("Cloud Studio · desktop agents");
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.label(&self.note);
                    return;
                }
                result => {
                    self.pending = None;
                    let v = result.ok().and_then(Result::ok).unwrap_or(Value::Null);
                    self.job = None;
                    if let Some(ticket) = v["ticket"].as_str() {
                        self.token = ticket.into();
                        self.code.clear();
                    }
                    if v["ok"] != true || v["left"] == true {
                        self.token.clear();
                        self.note = if v["left"] == true {
                            "Disconnected."
                        } else {
                            "Pairing unavailable. Check sign-in and request a new code."
                        }
                        .into();
                    } else {
                        self.job = v.get("job").filter(|j| j.is_object()).cloned();
                        self.note = "Paired · keep this step open to receive requests.".into();
                    }
                    self.next = Some(Instant::now() + Duration::from_secs(3));
                }
            }
        }
        ui.label(&self.note);
        if self.token.is_empty() {
            ui.small("Paste the code from your Cloud Studio agent panel. Approve each request here.");
            let label = ui.label("Pairing code");
            crate::kit::widgets::text_input(
                ui,
                egui::TextEdit::singleline(&mut self.code).password(true).char_limit(32),
            )
            .labelled_by(label.id);
            if click(ui, "Pair desktop", self.code.len() == 32) {
                self.send(ui, "agentPair");
            }
            return;
        }
        if let Some(job) = &self.job {
            ui.label(
                "Send this text to the selected agent? Account usage applies. The answer returns to Cloud Studio.",
            );
            ui.monospace(serde_json::to_string_pretty(job).unwrap_or_default());
            if click(ui, "Run once", true) {
                self.send(ui, "agentRun");
                return;
            }
            if click(ui, "Decline", true) {
                self.send(ui, "agentDecline");
                return;
            }
        }
        if click(ui, "Disconnect desktop", true) {
            self.send(ui, "agentLeave");
            return;
        }
        if self.job.is_none() {
            let wait = self.next.unwrap_or_else(Instant::now).saturating_duration_since(Instant::now());
            if wait.is_zero() {
                self.send(ui, "agentPoll");
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }
    }
}
