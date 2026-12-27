// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional identity is local to the app window and never part of a project.
use crate::kit::controls::button;
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

#[derive(Default)]
pub(super) struct Account {
    pub(super) open: bool,
    email: String,
    code: String,
    sent: bool,
    session: bool,
    message: &'static str,
    pending: Option<Receiver<Value>>,
}

impl Account {
    pub(super) fn show(&mut self) {
        self.open = true;
        if self.pending.is_none() {
            self.session = false;
            self.start("status");
        }
    }

    fn start(&mut self, action: &'static str) {
        let mut request = json!({"op":"account","action":action});
        if matches!(action, "request" | "verify") {
            request["email"] = json!(self.email.trim());
        }
        if action == "verify" {
            request["code"] = json!(std::mem::take(&mut self.code));
        }
        let (tx, rx) = channel();
        self.pending = Some(rx);
        self.message = "Connecting…";
        let _ = std::thread::Builder::new().name("pressure-account".into()).spawn(move || {
            let _ = tx.send(super::pressure::review(request).unwrap_or_default());
        });
    }

    fn apply(&mut self, reply: Value) {
        self.message = match reply["state"].as_str() {
            Some("signed_in") => {
                self.session = true;
                self.sent = false;
                self.email = reply["email"].as_str().unwrap_or_default().to_owned();
                "Signed in"
            }
            Some("guest" | "local_logout") => {
                self.session = false;
                self.sent = false;
                self.email.clear();
                if reply["state"] == "local_logout" {
                    "Signed out here. Server revocation could not be confirmed."
                } else {
                    ""
                }
            }
            Some("sent") => {
                self.sent = true;
                "Check your inbox. The code expires in five minutes."
            }
            _ => match reply["error"].as_str() {
                Some("code") => "Invalid or expired code. Try again or request a new one.",
                Some("email") => "Enter a valid email address.",
                Some("limit") => "Too many attempts. Try again later.",
                Some("storage") => "Could not access the system credential store.",
                Some("unverified") => {
                    self.session = true;
                    "Offline. Could not check your saved session."
                }
                _ => "Account service unavailable. You can keep working offline.",
            },
        };
    }

    pub(super) fn draw(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                result => {
                    self.pending = None;
                    self.apply(result.unwrap_or_default());
                }
            }
        }
        let mut open = !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        egui::Window::new("Pressure One account").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.set_max_width(330.0);
            ui.label("Sign-in is optional. Save and export free, even offline.");
            ui.separator();
            if !self.message.is_empty() {
                ui.label(self.message);
            }
            if self.pending.is_some() {
                ui.spinner();
            } else if self.session {
                ui.label(&self.email);
                if button(ui, "Sign out").clicked() {
                    self.start("logout");
                }
            } else if self.sent {
                ui.label(&self.email);
                let label = ui.label("8-digit email code");
                ui.add(egui::TextEdit::singleline(&mut self.code).password(true).char_limit(8)).labelled_by(label.id);
                ui.horizontal(|ui| {
                    if button(ui, "Verify").clicked() {
                        self.start("verify");
                    } else if button(ui, "Change email or resend").clicked() {
                        self.code.clear();
                        self.sent = false;
                        self.message = "";
                    }
                });
            } else {
                let label = ui.label("Email address");
                ui.add(egui::TextEdit::singleline(&mut self.email).char_limit(254)).labelled_by(label.id);
                ui.label("Verifying your email creates an account if you’re new.");
                if button(ui, "Sign in or sign up by email").clicked() {
                    self.start("request");
                }
            }
            if button(ui, if self.session || self.pending.is_some() { "Close" } else { "Continue offline" }).clicked() {
                self.open = false;
            }
        });
        self.open &= open;
        if !self.open {
            self.code.clear();
            self.email.clear();
            self.sent = false;
            self.pending = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, ExportJob, Session};

    #[test]
    fn local_export_opens_without_identity_and_after_failure() {
        let mut app = App::new();
        app.set_session(Session::new(crate::demo::demo_project()), &[]);
        assert!(app.account.pending.is_none());
        for reply in [json!({"state":"guest"}), json!({"error":"offline"}), json!({"error":"unverified"})] {
            app.account.apply(reply);
            app.run_menu_item("menu.export", &egui::Context::default(), &mut vec![]);
            assert!(app.export_dialog.take().is_some());
            assert!(app.account.pending.is_none());
        }
    }

    #[test]
    fn a_failed_session_check_still_writes_a_wave_file() {
        let mut app = App::new();
        app.set_session(Session::new(crate::demo::demo_project()), &[]);
        app.account.apply(json!({"error":"unverified"}));
        let dir = std::env::temp_dir().join(format!("pressure-offline-export-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("offline.wav");
        app.start_export(ExportJob {
            path: path.clone(),
            format: None,
            sample_rate: 48_000,
            bit_depth: None,
            normalize: false,
            dither: None,
            mp3_rate: None,
            overwrite: false,
        });
        app.export.as_ref().unwrap().recv().unwrap().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert_eq!(&bytes[8..12], b"WAVE");
        assert!(bytes.len() > 44);
        assert!(app.account.pending.is_none());
    }
}
