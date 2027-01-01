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

mod browser_login;
mod cloud;
mod import;
mod preview;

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
        self.poll_cloud_audio(ctx);
        self.account.draw_import(ctx);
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
        if let Some((id, _)) = source
            && let Some(session) = self.projects.get(id)
        {
            self.account.cloud.estimate_save(id, session);
        }
        self.account.cloud.local_plugins =
            source.and_then(|(id, _)| self.projects.get(id)).map(preview::plugin_list).unwrap_or_default();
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
            first_run: self.first_run(),
            cloud: enabled().then(|| {
                let state = self.account_state();
                CloudView {
                    state,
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
            StartChoice::Demo => self.first_choice(true),
            StartChoice::FirstSong => self.first_choice(false),
            StartChoice::Connections => self.open_setup_guide(),
            StartChoice::StemModels => self.open_stem_setup(),
            StartChoice::CheckCloud => self.account.check(),
            StartChoice::OpenCloud(key) => self.account.open_cloud(&key),
            _ => {}
        }
    }
}
#[derive(Default)]
pub(super) struct Account {
    pub(super) open: bool,
    import: Option<import::Import>,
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
    browser: Option<browser_login::Login>,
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
        self.cancel_browser();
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
        self.poll_browser(ctx);
        let Some(rx) = &self.pending else { return };
        let reply = match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            result => result.unwrap_or_default(),
        };
        if let Some(bytes) = reply["receivedBytes"].as_u64()
            && let Some((received, total)) = &mut self.cloud.download
        {
            *received = bytes.min(*total);
            ctx.request_repaint();
            return;
        }
        if let Some(stage) = reply["previewStage"].as_str() {
            self.cloud.encoding = (stage == "encode").then(|| reply["fraction"].as_f64().unwrap_or(0.) as f32);
            self.cloud.rendering = stage == "render";
            self.message = if stage == "placements" {
                "Cloud copy saved. Preparing stretched clips..."
            } else if stage == "pages" {
                "Cloud copy saved. Uploading stretched clips..."
            } else if self.cloud.encoding.is_some() {
                "Cloud copy saved. Encoding MP3..."
            } else if self.cloud.rendering {
                "Cloud copy saved. Rendering MP3…"
            } else {
                "Cloud copy saved. Uploading MP3…"
            };
            ctx.request_repaint();
            return;
        }
        self.cloud.download = None;
        self.cloud.encoding = None;
        self.cloud.progress = None;
        self.cloud.rendering = false;
        self.pending = None;
        if reply["state"] == "browser_pending" {
            self.browser_pending(ctx, &reply);
        } else {
            self.browser = None;
            self.receive(reply);
        }
        ctx.request_repaint();
    }

    /// A worker's answer, and what follows from it: the lists after a sign-in, the open tab after
    /// a copy asked for with Open.
    fn receive(&mut self, reply: Value) {
        let open = std::mem::take(&mut self.open_after);
        if reply["ownerChanged"] == true {
            self.apply(&json!({"error":"changed_account"}));
        }
        self.apply(&reply);
        match reply["state"].as_str() {
            Some("signed_in") if self.signed_in() => self.list(),
            Some("cloud_list") if self.at_start && self.signed_in() => self.list_mixes(),
            Some("cloud_restored") if open && self.cloud.missing.is_empty() && self.cloud.listen.is_none() => {
                self.ready = self.cloud.take_downloaded()
            }
            Some("cloud_restored") if open => self.open = true,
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
        self.pending = Some(self.worker(request));
        self.message = message;
    }

    fn worker(&mut self, request: Value) -> Receiver<Value> {
        let (tx, rx) = channel();
        // Unit tests answer by hand: no worker, no network, no credential store.
        #[cfg(test)]
        {
            self.wire = Some((request, tx));
        }
        #[cfg(not(test))]
        let progress = if matches!(request["action"].as_str(), Some("cloud_save" | "cloud_restore")) {
            self.cloud.progress = Some(Default::default());
            self.cloud.progress.clone()
        } else {
            None
        };
        #[cfg(not(test))]
        let _ = std::thread::Builder::new().name("pressure-account".into()).spawn(move || {
            let reply = preview::process(request, progress, &tx, super::pressure::review);
            let _ = tx.send(reply);
        });
        rx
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
                Some("browser_expired") => "Browser sign-in ended. Start again to connect.",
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
            .id(egui::Id::unique(("pressure-account", self.session, self.sent, self.browser.is_some())))
            .max_height((size.y - 76.).max(100.))
            .vscroll(self.session || size.y < 520.)
            .show(ctx, |ui| {
                ui.set_width(width);
                if !self.session {
                    ui.spacing_mut().item_spacing.y = 7.;
                    ui.add_space(6.);
                    ui.heading(if self.saving {
                        "Save to Cloud"
                    } else if self.sent {
                        "Check your email"
                    } else {
                        "Open your studio"
                    });
                    ui.label(if self.saving {
                        "Sign in to keep a cloud copy. Your local file stays here."
                    } else {
                        "Use your Cloud Studio account to open projects on any computer."
                    });
                    ui.add_space(8.);
                }
                if !self.message.is_empty() {
                    ui.label(self.message);
                }
                if self.browser.is_some() {
                    self.draw_browser(ui);
                } else if self.pending.is_some() {
                    ui.spinner();
                    if let Some(progress) = &self.cloud.progress {
                        if let Some((received, total)) = self.cloud.download {
                            let fraction = received as f32 / total.max(1) as f32;
                            ui.add(egui::ProgressBar::new(fraction).show_percentage());
                            if received == total && total > 0 {
                                ui.label("Verifying and unpacking...");
                            }
                            if button(ui, "Cancel download").clicked() {
                                progress.cancel();
                            }
                        } else if self.cloud.rendering || self.cloud.encoding.is_some() {
                            let fraction = self.cloud.encoding.unwrap_or_else(|| progress.snapshot().fraction());
                            ui.add(egui::ProgressBar::new(fraction).show_percentage());
                            if button(ui, "Cancel preview").clicked() {
                                progress.cancel();
                            }
                        }
                        if progress.cancelled() {
                            ui.label("Cancelling...");
                        }
                    }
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
                    self.login_options(ui);
                }
                ui.add_space(5.);
                let offline = !self.session && self.pending.is_none();
                if ui
                    .add_sized(
                        [ui.available_width(), 30.],
                        egui::Button::new(if offline { "Continue offline" } else { "Close" }),
                    )
                    .clicked()
                {
                    open = false;
                    if offline {
                        self.want = Some(Want::Offline);
                    }
                }
                if self.guide && self.session {
                    ui.separator();
                    ui.small(
                        "Codex, Claude, external MCP, Suno and Splice connect separately. None needs this account.",
                    );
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
#[path = "account_tests.rs"]
mod tests;
