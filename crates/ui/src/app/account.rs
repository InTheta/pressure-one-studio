// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional identity is local to the app window and never part of a project. Nothing here
//! contacts the account service until the user asks for it: at start the window only knows, from
//! one yes or no in the settings, whether this computer was signed in before.
use super::start_panel::{AccountState, CloudKey, CloudView, Extras, StartChoice};
use super::{App, OpenAs, ProjectId, Session};
use crate::kit::{
    controls::{button, button_if},
    widgets::text_input,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

mod cloud;

/// Whether this build has accounts at all: an offline build sets `PRESSURE_ACCOUNTS=0`.
pub(super) fn enabled() -> bool {
    option_env!("PRESSURE_ACCOUNTS") != Some("0")
}

/// What the account window asks the app to do once it is out of the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    Save,
    Collect,
    Connections,
    /// The user chose to work without an account.
    Offline,
}

impl App {
    pub(super) fn draw_account(&mut self, ctx: &egui::Context) {
        self.account.at_start = self.start_panel_open();
        self.account.poll(ctx);
        if let Some(signed_in) = self.account.known.take()
            && (self.settings.cloud_signed_in != signed_in || (signed_in && !self.settings.cloud_choice_made))
        {
            self.settings.cloud_signed_in = signed_in;
            self.settings.cloud_choice_made |= signed_in;
            self.settings_changed = true;
        }
        // A copy asked for with Open goes into a tab of its own, never in place of a project. It
        // waits for a dialog: a save prompt saves the active tab, which must not change under it.
        if let Some(path) = self.account.ready.take() {
            if self.account.open {
                self.account.close();
            }
            if self.open_request.is_none() && !self.dialog_holds_actions() {
                self.open_as(path, OpenAs::NewTab);
            } else {
                self.account.ready = Some(path);
            }
        }
        let active = self.projects.active();
        let source = active.and_then(|id| cloud::saved_project(id, self.projects.get(id)?));
        // Back from the local save the cloud copy waited for. A cancelled save ends it.
        if self.save_prompt.is_none()
            && let Some(id) = self.account.resume.take()
            && source.is_some_and(|(saved, _)| saved == id)
        {
            self.account.saving = true;
            self.account.show();
        }
        if !self.account.open {
            return;
        }
        self.account.project_open = active.is_some();
        self.account.guide = self.studio_enabled();
        if let Some(path) = self.account.draw(ctx, source) {
            self.open_as(path, OpenAs::NewTab);
        }
        match self.account.want.take() {
            Some(want @ (Want::Save | Want::Collect)) => {
                self.account.close();
                self.account.resume = active;
                if want == Want::Save {
                    self.save_active(false)
                } else {
                    self.collect_and_save()
                }
                ctx.request_repaint();
            }
            Some(Want::Connections) => {
                self.account.close();
                self.open_connections();
            }
            Some(Want::Offline) => self.choose_offline(),
            None => {}
        }
    }

    fn choose_offline(&mut self) {
        if !self.settings.cloud_choice_made {
            self.settings.cloud_choice_made = true;
            self.settings_changed = true;
        }
    }

    pub(super) fn account_state(&self) -> AccountState {
        self.account.state(self.settings.cloud_signed_in)
    }

    /// The account button in the application bar: its state, what is under way, and its tooltip.
    pub(super) fn account_pill(&self) -> Option<super::application_bar::Pill> {
        enabled().then(|| {
            let state = self.account_state();
            let hint = match state {
                AccountState::SignedIn => format!("Signed in as {}. {}", self.account.email, state.hint()),
                _ => state.hint().to_owned(),
            };
            super::application_bar::Pill { state, busy: self.account.busy(), hint }
        })
    }

    /// The account window, unless another dialog is waiting for an answer.
    pub(super) fn show_account(&mut self) {
        if !self.dialog_holds_actions() {
            self.account.show();
        }
    }

    /// File › Save to Cloud…: straight to the review of what would be uploaded. Nothing leaves this
    /// computer before the button there is pressed.
    pub(super) fn save_to_cloud(&mut self) {
        if self.session().is_some() && !self.dialog_holds_actions() {
            self.account.saving = true;
            self.account.show();
        }
    }

    /// What the start panel shows beside the local projects.
    pub(super) fn start_extras(&self) -> Extras {
        Extras {
            connections: self.studio_enabled(),
            cloud: enabled().then(|| {
                let state = self.account_state();
                CloudView {
                    state,
                    welcome: !self.settings.cloud_choice_made && state == AccountState::Offline,
                    busy: self.account.busy(),
                    message: self.account.message,
                    rows: self.account.cloud.rows(),
                    usage: self.account.cloud.usage(),
                }
            }),
        }
    }

    /// The start panel's account, cloud and connections choices.
    pub(super) fn account_choice(&mut self, choice: StartChoice) {
        match choice {
            StartChoice::SignIn => self.show_account(),
            StartChoice::WorkOffline => self.choose_offline(),
            StartChoice::Connections => self.open_connections(),
            StartChoice::CheckCloud => self.account.check(),
            StartChoice::OpenCloud(key) => self.account.open_cloud(&key),
            _ => {}
        }
    }
}
#[derive(Default)]
pub(super) struct Account {
    pub(super) open: bool,
    /// Whether the last definite answer said signed in, for the settings to remember.
    known: Option<bool>,
    /// File › Save to Cloud… is under way: go to the review once signed in and saved.
    saving: bool,
    /// The project whose local save the cloud copy waits for.
    resume: Option<ProjectId>,
    want: Option<Want>,
    project_open: bool,
    /// The setup guide is there to open.
    guide: bool,
    /// The start panel shows, which lists the web mixes too.
    at_start: bool,
    /// The download under way was asked for with Open.
    open_after: bool,
    /// A verified copy to open in a new tab.
    ready: Option<PathBuf>,
    email: String,
    code: String,
    sent: bool,
    session: bool,
    cloud: cloud::Cloud,
    last_mp3: Option<PathBuf>,
    message: &'static str,
    pending: Option<Receiver<Value>>,
    #[cfg(test)]
    wire: Option<(Value, std::sync::mpsc::Sender<Value>)>,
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
        self.check();
    }

    fn signed_in(&self) -> bool {
        self.session && !self.email.is_empty()
    }

    /// Checks the saved sign-in, or lists again what a known one holds. The worker verifies the
    /// session before every transfer, so a known sign-in is not checked apart from it.
    fn check(&mut self) {
        if self.pending.is_some() {
            return;
        }
        if !self.signed_in() {
            self.session = false;
            self.start("status");
        } else if !self.saving || self.cloud.rows().is_none() {
            self.list();
        }
    }

    fn state(&self, remembered: bool) -> AccountState {
        match (self.session, self.email.is_empty()) {
            (true, false) => AccountState::SignedIn,
            (true, true) => AccountState::Unverified,
            _ if remembered => AccountState::Saved,
            _ => AccountState::Offline,
        }
    }

    fn busy(&self) -> Option<&'static str> {
        self.pending.is_some().then_some(self.message)
    }

    /// Closes the window. The sign-in and its list stay for the start panel; a typed code and an
    /// approval to upload do not. A running worker cannot be cancelled: its receiver stays, so
    /// another operation cannot start before it has finished.
    fn close(&mut self) {
        self.open = false;
        self.saving = false;
        self.code.clear();
        self.cloud.withdraw_approval();
        if self.pending.is_none() {
            self.sent = false;
            self.message = "";
            if !self.session {
                self.email.clear();
            }
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.pending else { return };
        let reply = match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            result => result.unwrap_or_default(),
        };
        self.pending = None;
        self.receive(reply);
        ctx.request_repaint();
    }

    /// A worker's answer, and what follows from it: the lists after a sign-in, the open tab after
    /// a copy asked for with Open.
    fn receive(&mut self, reply: Value) {
        let open = std::mem::take(&mut self.open_after);
        self.apply(&reply);
        match reply["state"].as_str() {
            Some("signed_in") if self.signed_in() => self.list(),
            Some("cloud_list") if self.at_start && self.signed_in() => self.list_mixes(),
            Some("cloud_restored") if open => self.ready = self.cloud.take_downloaded(),
            _ => {}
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
        // Unit tests answer by hand: no worker, no network, no credential store.
        #[cfg(test)]
        {
            self.wire = Some((request, tx));
        }
        #[cfg(not(test))]
        let _ = std::thread::Builder::new().name("pressure-account".into()).spawn(move || {
            let _ = tx.send(super::pressure::review(request).unwrap_or_default());
        });
    }

    fn apply(&mut self, reply: &Value) {
        if self.cloud.apply(reply, &mut self.message) {
            return;
        }
        self.message = match reply["state"].as_str() {
            Some("signed_in") => {
                let email = reply["email"].as_str().unwrap_or_default();
                if !self.session || !self.email.eq_ignore_ascii_case(email) {
                    self.cloud = Default::default();
                }
                self.session = true;
                self.sent = false;
                self.known = Some(true);
                self.email = email.to_owned();
                "Signed in"
            }
            Some("guest" | "local_logout") => {
                self.known = Some(false);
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
                Some(error @ ("expired" | "changed_account")) => {
                    if error == "expired" {
                        self.known = Some(false);
                    }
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
        let mut open = !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let size = ctx.content_rect().size();
        let width = (size.x - 42.).clamp(230., 390.);
        let mut shown = true;
        egui::Window::new("Pressure One · Cloud projects")
            .open(&mut shown)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(egui::pos2(size.x / 2., 56.0_f32.min(size.y / 8.)))
            .collapsible(false)
            .resizable(false)
            .default_width(width)
            .max_height((size.y - 76.).max(100.))
            .vscroll(true)
            .show(ctx, |ui| {
                ui.set_width(width);
                if !self.session {
                    ui.label(if self.saving {
                        "Sign in to save this project to the cloud. It stays open, and its file stays on this computer."
                    } else {
                        "Work offline for free: save, edit and export with no account. Sign in to keep cloud copies and open them on your other computers."
                    });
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
                let offline = !self.session && self.pending.is_none();
                if button(ui, if offline { "Continue offline" } else { "Close" }).clicked() {
                    open = false;
                    if offline {
                        self.want = Some(Want::Offline);
                    }
                }
                if self.guide {
                    ui.separator();
                    ui.small("Codex, Claude, external MCP, Suno and Splice connect separately. None needs this account.");
                    if button(ui, "Agents and services…").clicked() {
                        self.want = Some(Want::Connections);
                    }
                }
            });
        if !open || !shown || open_project.is_some() {
            self.close();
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
            app.account.apply(&reply);
            app.run_menu_item("menu.export", &egui::Context::default(), &mut vec![]);
            assert!(app.export_dialog.take().is_some());
            assert!(app.account.pending.is_none());
        }
    }

    #[test]
    fn retry_preserves_the_saved_sign_in_and_codes_need_eight_digits() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut account = Account { open: true, ..Default::default() };
        account.apply(&json!({"state":"signed_in","email":"first@example.invalid"}));
        account.apply(&json!({"error":"unverified"}));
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
        h.state_mut().apply(&json!({"state":"guest"}));
        h.run();
        h.get_by_label("Sign in or sign up by email").click();
        h.run();
        assert!(h.state().pending.is_none());
        h.state_mut().email = "guest@example.invalid".into();
        h.state_mut().apply(&json!({"state":"sent"}));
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
        app.account.apply(&json!({"error":"unverified"}));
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

    use egui_kittest::{Harness, kittest::Queryable};

    fn window(app: App, size: (f32, f32)) -> Harness<'static, App> {
        let mut h = Harness::builder().allow_missing_glyphs().with_size(size).build_ui_state(
            |ui, app: &mut App| {
                let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                app.draw_account(ui.ctx());
                if app.start_panel_open() && !app.account.open {
                    app.start_panel(ui);
                }
            },
            app,
        );
        crate::kit::theme::install(&h.ctx);
        // A request under way repaints until it is answered.
        h.run_steps(3);
        h
    }

    /// What the last request asked of the worker, answered with `reply`.
    fn answer(h: &mut Harness<'static, App>, reply: Value) -> Value {
        let (request, tx) = h.state_mut().account.wire.take().expect("a request");
        tx.send(reply).unwrap();
        h.run_steps(4);
        request
    }

    fn press(h: &mut Harness<'static, App>, label: &str) {
        h.get_by_label(label).click();
        h.run_steps(4);
    }

    fn copies() -> Value {
        json!({"state":"cloud_list","projects":[
            {"id":"a","name":"Switch It","bytes":44040192,"createdAt":"2026-12-29T10:00:00.000Z","sha256":"aa"},
            {"id":"b","name":"Switch It","bytes":2048,"createdAt":"2026-12-28T09:30:00Z","sha256":"bb"}],
            "quota":{"tier":"free","maxCopies":5,"maxBytes":1073741824u64,"maxProjectBytes":104857600,
                "usedBytes":44042240,"pendingBytes":0,"pendingCount":0}})
    }

    #[test]
    fn a_first_start_offers_both_ways_and_contacts_nothing() {
        for width in [420., 960.] {
            let mut h = window(App::new(), (width, 640.));
            assert!(h.state().account.wire.is_none(), "no check before the user asks");
            assert_eq!(h.state().account_state(), AccountState::Offline);
            let (sign_in, offline) =
                (h.get_by_label("Sign in or create account").rect(), h.get_by_label("Continue offline").rect());
            assert_eq!(sign_in.size(), offline.size(), "two equal ways");
            assert!(offline.right() <= width);
            press(&mut h, "Continue offline");
            assert!(h.query_by_label("Continue offline").is_none());
            assert!(h.state().account.wire.is_none());
            let kept = crate::settings::Settings::from_text(&h.state().settings.to_text()).0;
            assert!(kept.cloud_choice_made && !kept.cloud_signed_in, "it is not asked again");
            // The way back stays in sight.
            press(&mut h, "Cloud projects");
            press(&mut h, "Sign in or create account");
            assert!(h.state().account.open);
            assert_eq!(answer(&mut h, json!({"state":"guest"})), json!({"op":"account","action":"status"}));
            h.get_by_label("Sign in or sign up by email");
        }
    }

    #[test]
    fn a_remembered_sign_in_is_checked_only_on_request_then_lists_and_opens_a_copy_in_a_new_tab() {
        let mut app = App::new();
        app.settings.cloud_signed_in = true;
        app.settings.cloud_choice_made = true;
        let mut h = window(app, (960., 640.));
        assert_eq!(h.state().account_state(), AccountState::Saved);
        assert!(h.state().account.wire.is_none());
        press(&mut h, "Cloud projects");
        let who = json!({"state":"signed_in","email":"test@example.invalid"});
        assert_eq!(answer(&mut h, who)["action"], "status");
        assert_eq!(answer(&mut h, copies())["action"], "cloud_list");
        let mixes =
            json!({"state":"mix_list","mixes":[{"name":"Phone","slot":2,"revision":"r","tracks":[{"name":"x"}]}]});
        assert_eq!(answer(&mut h, mixes)["action"], "mix_list");
        assert_eq!(h.state().account_state(), AccountState::SignedIn);
        h.get_by_label("Open Phone, web mix in slot 3, 1 track");
        // Copies of one name are told apart by their date.
        press(&mut h, "Open Switch It, desktop cloud copy, 2026-12-28 09:30:00 UTC, 2 KiB");
        assert!(h.state().open_request.is_none(), "not before it is verified");
        h.get_by_label("Free · 2 of 5 copies · 43 MiB of 1 GiB used");
        let path = std::env::temp_dir().join("Restored.p1proj");
        let request = answer(&mut h, json!({"state":"cloud_restored","path":path}));
        assert_eq!((&request["action"], &request["id"]), (&json!("cloud_restore"), &json!("b")));
        assert_eq!((&request["sha256"], &request["bytes"]), (&json!("bb"), &json!(2048)));
        assert!(matches!(&h.state().open_request, Some((file, OpenAs::NewTab)) if *file == path));
    }

    #[test]
    fn a_failed_copy_opens_nothing_and_a_later_download_is_not_opened_for_it() {
        let mut h = window(App::new(), (960., 640.));
        let account = &mut h.state_mut().account;
        account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
        account.apply(&copies());
        account.open_cloud(&CloudKey::Copy("a".into()));
        assert_eq!(answer(&mut h, json!({"error":"digest"}))["id"], "a");
        assert!(h.state().open_request.is_none() && h.state().account.ready.is_none());
        let path = std::env::temp_dir().join("Restored.suhina");
        h.state_mut().account.receive(json!({"state":"cloud_restored","path":path}));
        assert!(h.state().account.ready.is_none());
        // A key the list no longer has asks for nothing.
        h.state_mut().account.open_cloud(&CloudKey::Copy("gone".into()));
        assert!(h.state().account.wire.is_none());
    }

    #[test]
    fn an_opened_copy_waits_for_the_dialog_over_the_active_project() {
        let mut app = App::new();
        app.about_open = true;
        let path = std::env::temp_dir().join("Restored.suhina");
        app.account.ready = Some(path.clone());
        let mut h = window(app, (960., 640.));
        assert!(h.state().open_request.is_none());
        h.state_mut().about_open = false;
        h.run_steps(2);
        assert!(matches!(&h.state().open_request, Some((file, OpenAs::NewTab)) if *file == path));
    }

    #[test]
    fn save_to_cloud_signs_in_saves_here_and_uploads_only_after_review() {
        let dir = std::env::temp_dir().join(format!("pressure-save-cloud-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Song.suhina");
        let mut session = Session::new(crate::demo::demo_project());
        session.save(&file, false).unwrap();
        let mut app = App::new();
        app.set_session(session, &[]);
        app.projects.execute("transport.setTempo", &json!({"bpm":97})).unwrap();
        app.run_menu_item("menu.saveCloud", &egui::Context::default(), &mut vec![]);
        let mut h = window(app, (420., 700.));
        assert!(h.state().account.open);
        assert_eq!(answer(&mut h, json!({"state":"guest"}))["action"], "status");
        h.get_by_label("Sign in or sign up by email");
        h.state_mut().account.start("verify");
        answer(&mut h, json!({"state":"signed_in","email":"test@example.invalid"}));
        assert_eq!(answer(&mut h, copies())["action"], "cloud_list");
        h.get_by_label("Free · 2 of 5 copies · 43 MiB of 1 GiB used");
        // Unsaved edits: nothing to upload until this computer has them.
        assert!(h.query_by_label("Upload new copy").is_none());
        press(&mut h, "Save on this computer…");
        assert!(!h.state().projects.get(h.state().projects.active().unwrap()).unwrap().has_unsaved_changes());
        assert!(h.state().account.wire.is_none(), "saving here uploads nothing");
        h.get_by_label("One project can be up to 100 MiB.");
        press(&mut h, "Upload new copy");
        let request = answer(&mut h, json!({"error":"external_media"}));
        assert_eq!((&request["action"], &request["path"]), (&json!("cloud_save"), &json!(file)));
        h.get_by_label("Collect and save…");
        assert!(h.query_by_label("Upload new copy").is_none(), "an approval is good for one upload");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_cancelled_local_save_does_not_come_back_to_the_cloud() {
        let mut app = App::new();
        app.set_session(Session::new(crate::demo::demo_project()), &[]);
        app.account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
        app.save_to_cloud();
        let mut h = window(app, (420., 700.));
        answer(&mut h, json!({"state":"cloud_list","projects":[]}));
        press(&mut h, "Save on this computer…");
        assert!(h.state().save_prompt.is_some() && !h.state().account.open, "the save prompt has the window");
        h.state_mut().save_prompt = None;
        h.run_steps(2);
        assert!(!h.state().account.open && h.state().account.resume.is_none());
        assert!(h.state().account.wire.is_none());
    }

    #[test]
    fn closing_keeps_the_sign_in_and_drops_codes_and_approvals() {
        let mut account = Account { open: true, saving: true, ..Default::default() };
        account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
        account.apply(&copies());
        account.code = "12345678".into();
        account.close();
        assert_eq!(account.state(false), AccountState::SignedIn);
        assert!(account.cloud.rows().is_some_and(|rows| rows.len() == 2));
        assert!(account.code.is_empty() && !account.saving && !account.open);
        account.apply(&json!({"error":"expired"}));
        assert_eq!((account.state(false), account.known), (AccountState::Offline, Some(false)));
        assert!(account.cloud.rows().is_none());
        account.apply(&json!({"error":"unverified"}));
        assert_eq!(account.state(true), AccountState::Unverified);
    }

    /// Renders the start panel and the account window to `target/ui-snapshots`, with made-up
    /// projects and a reserved address.
    #[test]
    #[ignore = "needs a GPU adapter; run with --ignored"]
    fn render_the_account_views() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
        std::fs::create_dir_all(&folder).unwrap();
        let song = std::env::temp_dir().join(format!("pressure-render-{}.p1proj", std::process::id()));
        for (width, height) in [(600., 640.), (1280., 800.)] {
            for view in ["welcome", "recent", "cloud", "save", "sign-in"] {
                let mut app = App::new();
                app.engineer.studio_enabled = true;
                app.set_project_lists(vec!["C:/Music/Projects/Night drive.p1proj".into()], Vec::new());
                if matches!(view, "recent" | "cloud" | "save") {
                    app.account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
                    app.account.apply(&copies());
                    app.account.apply(&json!({"state":"mix_list","mixes":[
                        {"name":"Phone sketch","slot":2,"revision":"r","tracks":[{"name":"x"},{"name":"y"}]}]}));
                }
                match view {
                    "cloud" => app.start.tab = crate::app::start_panel::Tab::Cloud,
                    "save" => {
                        let mut session = Session::new(crate::demo::demo_project());
                        session.save(&song, false).unwrap();
                        app.set_session(session, &[]);
                        app.save_to_cloud();
                    }
                    "sign-in" => {
                        app.account.open = true;
                        app.account.known = Some(false);
                    }
                    _ => {}
                }
                let mut h = Harness::builder()
                    .allow_missing_glyphs()
                    .with_size((width, height))
                    .with_pixels_per_point(1.25)
                    .wgpu()
                    .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
                crate::kit::theme::install(&h.ctx);
                h.run_steps(12);
                h.render().unwrap().save(folder.join(format!("account-{view}-{width}.png"))).unwrap();
            }
        }
        std::fs::remove_file(song).unwrap();
    }
}
