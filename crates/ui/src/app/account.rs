// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional identity is local to the app window and never part of a project.
use super::{App, OpenAs, ProjectId, Session};
use crate::kit::{
    controls::{button, button_if},
    widgets::text_input,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

mod cloud;

impl App {
    pub(super) fn draw_account(&mut self, ctx: &egui::Context) {
        if !self.account.open {
            return;
        }
        let source = self.projects.active().and_then(|id| {
            let session = self.projects.get(id)?;
            cloud::saved_project(id, session)
        });
        if let Some(path) = self.account.draw(ctx, source) {
            self.open_as(path, OpenAs::NewTab);
        }
    }
}
#[derive(Default)]
pub(super) struct Account {
    pub(super) open: bool,
    email: String,
    code: String,
    sent: bool,
    session: bool,
    cloud: cloud::Cloud,
    last_mp3: Option<PathBuf>,
    message: &'static str,
    pending: Option<Receiver<Value>>,
}

impl Account {
    pub(super) fn note_export(&mut self, path: &str) {
        let path = Path::new(path);
        if path.is_absolute() && path.extension().is_some_and(|s| s.eq_ignore_ascii_case("mp3")) {
            self.last_mp3 = Some(path.to_owned());
        }
    }

    pub(super) fn show(&mut self) {
        if self.open {
            return;
        }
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
        self.send(request, "Connecting…");
    }

    fn send(&mut self, request: Value, message: &'static str) {
        let (tx, rx) = channel();
        self.pending = Some(rx);
        self.message = message;
        let _ = std::thread::Builder::new().name("pressure-account".into()).spawn(move || {
            let _ = tx.send(super::pressure::review(request).unwrap_or_default());
        });
    }

    fn apply(&mut self, reply: Value) {
        if self.cloud.apply(&reply, &mut self.message) {
            return;
        }
        self.message = match reply["state"].as_str() {
            Some("signed_in") => {
                self.cloud = Default::default();
                self.session = true;
                self.sent = false;
                self.email = reply["email"].as_str().unwrap_or_default().to_owned();
                "Signed in"
            }
            Some("guest" | "local_logout") => {
                self.cloud = Default::default();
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
                Some("expired" | "changed_account") => {
                    self.cloud = Default::default();
                    self.session = false;
                    self.sent = false;
                    self.email.clear();
                    "Session changed or expired. Sign in again."
                }
                Some("code") => "Invalid or expired code. Try again or request a new one.",
                Some("email") => "Enter a valid email address.",
                Some("limit") => "Too many attempts. Try again later.",
                Some("storage") => "Could not access the system credential store.",
                Some("unverified") => {
                    self.cloud = Default::default();
                    self.email.clear();
                    self.code.clear();
                    self.sent = false;
                    self.session = true;
                    "Offline. Could not check your saved session."
                }
                _ => "Account service unavailable. You can keep working offline.",
            },
        };
    }

    fn draw(&mut self, ctx: &egui::Context, source: Option<(ProjectId, &Path)>) -> Option<PathBuf> {
        let mut open_project = None;
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                result => {
                    self.pending = None;
                    let reply = result.unwrap_or_default();
                    let signed_in = reply["state"] == "signed_in";
                    self.apply(reply);
                    if signed_in && !self.email.is_empty() {
                        self.list();
                    }
                }
            }
        }
        let mut open = !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let size = ctx.content_rect().size();
        let width = (size.x - 42.).clamp(230., 390.);
        egui::Window::new("Pressure One · Cloud projects")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(width)
            .max_height((size.y - 76.).max(100.))
            .vscroll(true)
            .show(ctx, |ui| {
                ui.set_width(width);
                if !self.session {
                    ui.label("Save and export offline for free. Sign in for desktop backups and web mixes.");
                    ui.small("Set up Codex, Claude or external MCP separately in Setup guide.");
                }
                ui.separator();
                if !self.message.is_empty() {
                    ui.label(self.message);
                }
                if self.pending.is_some() {
                    ui.spinner();
                } else if self.session {
                    if self.email.is_empty() {
                        if button(ui, "Retry sign-in check").clicked() {
                            self.start("status");
                        }
                    } else {
                        ui.label(&self.email);
                        open_project = self.cloud_panel(ui, source);
                        ui.separator();
                    }
                    if self.pending.is_none() && button(ui, "Sign out").clicked() {
                        self.start("logout");
                    }
                } else if self.sent {
                    ui.label(&self.email);
                    let label = ui.label("8-digit email code");
                    let code = text_input(ui, egui::TextEdit::singleline(&mut self.code).password(true).char_limit(24))
                        .labelled_by(label.id);
                    self.code.retain(|c| !c.is_whitespace() && c != '-');
                    let valid = self.code.len() == 8 && self.code.bytes().all(|b| b.is_ascii_digit());
                    if !valid && !self.code.is_empty() {
                        ui.small("Enter all eight digits from your email.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        if button_if(ui, "Verify", valid).clicked()
                            || (valid && code.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            self.start("verify");
                        } else if button(ui, "Change email or resend").clicked() {
                            self.code.clear();
                            self.sent = false;
                            self.message = "";
                        }
                    });
                } else {
                    let label = ui.label("Email address");
                    text_input(ui, egui::TextEdit::singleline(&mut self.email).char_limit(254)).labelled_by(label.id);
                    ui.label("Verifying your email creates an account if you’re new.");
                    if button_if(ui, "Sign in or sign up by email", !self.email.trim().is_empty()).clicked() {
                        self.start("request");
                    }
                }
                if button(ui, if self.session || self.pending.is_some() { "Close" } else { "Continue offline" })
                    .clicked()
                {
                    self.open = false;
                }
            });
        self.open &= open && open_project.is_none();
        if !self.open {
            // Closing a dialog cannot cancel a running worker. Keep its receiver so
            // another operation cannot start before the first has finished.
            if self.pending.is_none() {
                *self = Self { last_mp3: self.last_mp3.take(), ..Self::default() };
            }
        }
        open_project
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
    fn retry_preserves_the_saved_sign_in_and_codes_need_eight_digits() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut account = Account { open: true, ..Default::default() };
        account.apply(json!({"state":"signed_in","email":"first@example.invalid"}));
        account.apply(json!({"error":"unverified"}));
        let mut h = Harness::builder().allow_missing_glyphs().with_size((320., 600.)).build_ui_state(
            |ui, state: &mut Account| {
                let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                let _ = state.draw(ui.ctx(), None);
            },
            account,
        );
        crate::kit::theme::install(&h.ctx);
        h.run();
        h.get_by_label("Retry sign-in check");
        h.get_by_label("Sign out");
        assert!(h.query_by_label("Web mixes…").is_none());
        h.state_mut().apply(json!({"state":"guest"}));
        h.run();
        h.get_by_label("Sign in or sign up by email").click();
        h.run();
        assert!(h.state().pending.is_none());
        h.state_mut().email = "guest@example.invalid".into();
        h.state_mut().apply(json!({"state":"sent"}));
        for invalid in ["1234", "1234567x", "123456789"] {
            h.state_mut().code = invalid.into();
            h.run();
            h.get_by_label("Verify").click();
            h.run();
            assert!(h.state().pending.is_none());
        }
        h.state_mut().code = " 0000-1234 ".into();
        h.run();
        assert_eq!(h.state().code, "00001234");
        h.get_by_label("Change email or resend").click();
        h.run();
        assert!(h.state().code.is_empty() && !h.state().sent && h.state().pending.is_none());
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
