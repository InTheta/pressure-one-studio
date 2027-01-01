// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The services the guide can connect: one row each, with its state and one button. The states come
//! from the setup engine beside the app, or from the worker's older checks when it has none.
use super::*;

/// One question to the sibling worker. A key goes to its standard input only.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Ask {
    /// What is installed and signed in. Changes nothing.
    Check,
    /// A provider's own sign-in, in the browser.
    SignIn(&'static str),
    Install(&'static str),
    Register(&'static str),
    Suno(&'static str),
    KeyStatus,
    KeySave(String),
    KeyRemove,
}

/// The calls themselves. Tests answer in their place.
#[cfg_attr(test, allow(dead_code))]
mod worker {
    use super::*;

    /// Runs the sibling worker with `args`, never longer than `secs`. What it wrote to its standard
    /// output and error, whatever its exit code says: the engine answers with JSON when a person is
    /// needed too.
    fn runtime(args: &[&str], input: Option<&str>, secs: u64) -> Option<(Vec<u8>, Vec<u8>)> {
        use std::{
            io::{Read, Write},
            process::Stdio,
        };
        let worker = studio_worker().ok()?;
        let mut command = if matches!(args, ["key", ..] | ["setup", "check", ..] | ["save-router-key"]) {
            suhina_child::openrouter_worker(worker)
        } else {
            suhina_child::command(worker)
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().ok()?;
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(input.unwrap_or_default().as_bytes());
        }
        fn drain(pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.take(1_000_000).read_to_end(&mut bytes);
                bytes
            })
        }
        let (out, error) = (drain(child.stdout.take()?), drain(child.stderr.take()?));
        let end = Instant::now() + Duration::from_secs(secs);
        while !matches!(child.try_wait(), Ok(Some(_))) {
            if Instant::now() > end {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Some((out.join().ok()?, error.join().ok()?))
    }

    fn reply(args: &[&str], secs: u64) -> Option<Value> {
        let (bytes, _) = runtime(args, None, secs)?;
        serde_json::from_slice::<Value>(&bytes).ok().filter(|v| v["schema"] == 1)
    }

    fn engine() -> Option<Value> {
        reply(&["setup", "check", "--json"], 60).filter(|v| v["steps"].is_array())
    }

    /// Whether the worker has the key commands. An older one takes `key` with anything after it as a
    /// request for a hidden prompt, which would wait for a terminal nobody sees.
    fn has_key_commands(known: bool) -> bool {
        known || engine().is_some()
    }

    pub(super) fn answer(ask: Ask, known: bool) -> Value {
        match ask {
            Ask::Install(client) => reply(&["setup-install", client], 315).unwrap_or_default(),
            Ask::Register(client) => {
                reply(&["setup", "apply", "--clients", client, "--yes", "--json"], 120).unwrap_or_default()
            }
            Ask::Check => match engine() {
                Some(v) => json!({"engine": true, "steps": v["steps"]}),
                None => json!({"engine": false, "status": review(json!({"op":"status"})).unwrap_or_default()}),
            },
            Ask::SignIn(op) | Ask::Suno(op) => review(json!({"op": op})).unwrap_or_default(),
            Ask::KeyStatus if has_key_commands(known) => reply(&["key", "status", "--json"], 30).unwrap_or_default(),
            Ask::KeyStatus => json!({"old": true}),
            Ask::KeySave(value) => {
                let (out, error) = runtime(&["save-router-key"], Some(&value), 60).unwrap_or_default();
                json!({"saved": out.trim_ascii() == b"saved", "refused": refused(&String::from_utf8_lossy(&error))})
            }
            Ask::KeyRemove if has_key_commands(known) => {
                let _ = runtime(&["key", "remove"], None, 60);
                // What is stored now is the proof, not what the removal said.
                reply(&["key", "status", "--json"], 30).unwrap_or_default()
            }
            Ask::KeyRemove => json!({"old": true}),
        }
    }
}

/// Why the worker did not save a key, from the codes it names. None: storing it failed.
pub(super) fn refused(text: &str) -> Option<&'static str> {
    ["management_key", "revoked_or_invalid", "limit_reached", "offline", "invalid_response"]
        .into_iter()
        .find(|code| text.contains(code))
}

/// One request at a time, off the window's thread.
#[derive(Default)]
pub(super) struct Line {
    pending: Option<(Ask, Receiver<Value>)>,
    /// Tests answer by hand: no worker, no network, no credential store.
    #[cfg(test)]
    pub(super) wire: Option<(Ask, std::sync::mpsc::Sender<Value>)>,
}

impl Line {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn asked(&self) -> Option<&Ask> {
        self.pending.as_ref().map(|(ask, _)| ask)
    }

    /// Stops waiting. A sign-in left open in the browser can still finish there.
    pub(super) fn leave(&mut self) {
        self.pending = None;
    }

    pub(super) fn send(&mut self, ask: Ask, known: bool, ctx: &Context) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        #[cfg(test)]
        {
            let _ = known;
            self.wire = Some((ask.clone(), tx));
        }
        #[cfg(not(test))]
        {
            let (ask, ctx) = (ask.clone(), ctx.clone());
            // A thread that cannot start drops its end, which reads as no answer.
            let _ = std::thread::Builder::new().name("studio-setup".into()).spawn(move || {
                let _ = tx.send(worker::answer(ask, known));
                ctx.request_repaint();
            });
        }
        // The key itself is not kept here.
        let kept = if matches!(ask, Ask::KeySave(_)) { Ask::KeySave(String::new()) } else { ask };
        self.pending = Some((kept, rx));
        ctx.request_repaint();
    }

    pub(super) fn poll(&mut self, ctx: &Context) -> Option<(Ask, Value)> {
        let (_, rx) = self.pending.as_ref()?;
        let value = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(180));
                return None;
            }
            result => result.unwrap_or_default(),
        };
        self.pending.take().map(|(ask, _)| (ask, value))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Ready,
    SignIn,
    Missing,
    /// Set up by someone for something else, and left alone.
    Changed,
    /// An older worker cannot tell a missing app from a missing sign-in.
    Unclear,
    /// It answered, and the account may not do this.
    Denied,
    Failed,
    Unchecked,
}

impl State {
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::SignIn => "Needs sign-in",
            Self::Missing => "Not set up",
            Self::Changed => "Set up differently",
            Self::Unclear => "Not signed in or not installed",
            Self::Denied => "No access",
            Self::Failed => "Could not check",
            Self::Unchecked => "Not checked yet",
        }
    }
}

/// What is known of the services since the guide was opened.
#[derive(Default)]
pub(super) struct Services {
    checked: Option<Value>,
    pub(super) notice: Option<String>,
    pub(super) suno: Option<Value>,
    /// Sign-ins tried since the last good answer.
    tried: [bool; 2],
}

const WRITERS: [(&str, &str, &str, &str); 2] =
    [("Codex", "codex.cli", "codex_login", CODEX), ("Claude Code", "claude.cli", "claude_login", CLAUDE)];

impl Services {
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    pub(super) fn known(&self) -> bool {
        self.checked.is_some()
    }

    /// The setup engine answered, so its key commands are there too.
    pub(super) fn engine(&self) -> bool {
        self.checked.as_ref().is_some_and(|v| v["engine"] == true)
    }

    pub(super) fn receive(&mut self, ask: &Ask, value: Value) {
        match ask {
            Ask::Check => {
                self.suno = None;
                self.checked = Some(value);
                for (tried, (name, ..)) in self.tried.iter_mut().zip(WRITERS) {
                    *tried &= Self::state_in(self.checked.as_ref(), name) != State::Ready;
                }
            }
            Ask::SignIn(op) => {
                for (tried, (_, _, login, _)) in self.tried.iter_mut().zip(WRITERS) {
                    *tried |= login == *op;
                }
                // An older worker answers a sign-in with every writer's state.
                if !self.engine() {
                    self.checked = Some(json!({"engine": false, "status": value}));
                }
            }
            Ask::Install(_) => {
                self.notice =
                    Some(value["message"].as_str().unwrap_or("Could not confirm installation. Check again.").to_owned())
            }
            Ask::Register(client) => {
                let ready = ["pressure", "pressure_live"].iter().all(|name| {
                    Self::step(Some(&value), &format!("{client}.{name}")).is_some_and(|v| v["state"] == "ready")
                });
                self.notice = Some(
                    if ready {
                        "Connected. Start a new agent session and approve access in Pressure One."
                    } else {
                        "Could not confirm the connection. Check client settings. Custom entries are preserved."
                    }
                    .to_owned(),
                );
            }
            Ask::Suno(_) => self.suno = Some(value),
            _ => {}
        }
    }

    fn step<'a>(checked: Option<&'a Value>, id: &str) -> Option<&'a Value> {
        checked?["steps"].as_array()?.iter().find(|s| s["id"] == id)
    }

    fn state_in(checked: Option<&Value>, name: &str) -> State {
        let Some(v) = checked else { return State::Unchecked };
        if v["engine"] == true {
            let id = match name {
                "Codex" => "codex.cli",
                "Claude Code" => "claude.cli",
                "Suno" => "codex.suno",
                _ => "openrouter.key",
            };
            let step = Self::step(checked, id);
            // The engine answered, so a row it left out is not a fault: with no writer installed it
            // names them together as `clients.cli`, and it lists Suno only beside Codex.
            if step.is_none() {
                return if name == "Codex" || name == "Claude Code" { State::Missing } else { State::Unchecked };
            }
            // What is optional is an extra: never shown as something wrong.
            let optional = step.is_some_and(|s| s["optional"] == true);
            return match step.and_then(|s| s["state"].as_str()) {
                Some("ready") => State::Ready,
                Some("needs_person") if name == "Suno" && step.is_some_and(|s| s["indeterminate"] == true) => {
                    State::Failed
                }
                Some("needs_person") if step.is_some_and(|s| s["code"] == "access_denied") => State::Denied,
                Some("needs_person") => State::SignIn,
                Some("missing" | "skipped") => State::Missing,
                Some("changed") => State::Changed,
                _ if optional => State::Unchecked,
                _ => State::Failed,
            };
        }
        match (name, v["status"][name].as_str()) {
            ("Suno", _) => State::Unchecked,
            (_, None) => State::Failed,
            (_, Some(text)) if text.starts_with("Connected") => State::Ready,
            ("OpenRouter", _) => State::Missing,
            _ => State::Unclear,
        }
    }

    pub(super) fn state(&self, name: &str) -> State {
        if name == "Suno"
            && let Some(v) = &self.suno
        {
            return match v["code"].as_str() {
                _ if v["ok"] == true => State::Ready,
                Some("quota_exhausted") => State::Ready,
                Some("sign_in_required") => State::SignIn,
                Some("access_denied") => State::Denied,
                Some("provider_missing") => State::Missing,
                Some("connection_changed") => State::Changed,
                _ => State::Failed,
            };
        }
        Self::state_in(self.checked.as_ref(), name)
    }

    /// What the check said beside the state, when that needs saying.
    fn detail(&self, name: &str) -> &str {
        if name == "Suno"
            && let Some(v) = &self.suno
        {
            return v["message"].as_str().unwrap_or("Suno did not answer. Everything else keeps working.");
        }
        let id = match name {
            "Suno" => "codex.suno",
            "OpenRouter" => "openrouter.key",
            _ => WRITERS.iter().find(|w| w.0 == name).map_or("", |w| w.1),
        };
        // The state says the rest.
        let state = self.state(name);
        if !matches!(state, State::Failed | State::Changed | State::Denied) {
            return "";
        }
        Self::step(self.checked.as_ref(), id).and_then(|s| s["detail"].as_str()).unwrap_or(match state {
            State::Failed => "The worker beside the app did not answer. Reinstall Pressure One if this stays.",
            _ => "",
        })
    }

    /// Suno gave no answer, which a lost connection and a refused sign-in both look like.
    fn suno_silent(&self) -> bool {
        match &self.suno {
            Some(v) => v["ok"] != true && v["code"] == "unreachable",
            None => Self::step(self.checked.as_ref(), "codex.suno").is_some_and(|s| s["indeterminate"] == true),
        }
    }

    fn tried(&self, name: &str) -> bool {
        WRITERS.iter().zip(self.tried).any(|(w, tried)| w.0 == name && tried)
    }
}

/// What a row's button asks of the guide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Want {
    Prompt(&'static str),
    Key,
    SunoSongs,
    SunoSteps,
    Splice,
}

/// Filled while the service is ready, a quiet ring otherwise: none of them is needed.
fn dot(ui: &mut Ui, ready: bool, label: &str) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(12., 16.), egui::Sense::hover());
    if ready {
        ui.painter().circle_filled(rect.center(), 3.5, crate::kit::element::accent_ink());
    } else {
        ui.painter().circle_stroke(rect.center(), 3.5, egui::Stroke::new(1.5, crate::kit::element::caption_ink()));
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
}

/// A service's name and button on one line, its state and purpose under them.
fn row(ui: &mut Ui, name: &str, words: &str, ready: bool, button: (&str, &str), on: bool) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        dot(ui, ready, &format!("{name}: {words}"));
        ui.strong(name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(on, |ui| {
                let response = crate::kit::controls::button_named(ui, button.0, button.1);
                show_focus(ui, &response);
                clicked = response.clicked();
            });
        });
    });
    clicked
}

impl Guide {
    fn ask(&mut self, ask: Ask, ctx: &Context) {
        self.line.send(ask, self.services.engine(), ctx);
    }

    /// Every connection, none of them needed. Opening this page looks at what is on this computer.
    pub(super) fn connections(&mut self, ui: &mut Ui, splice: bool) -> Option<Want> {
        let ctx = ui.ctx().clone();
        let mut want = None;
        if !self.services.known() && !self.line.busy() {
            self.ask(Ask::Check, &ctx);
        }
        ui.label("All optional. Pressure One edits, saves and exports without any of these.");
        let free = !self.line.busy();
        if let Some(message) = &self.services.notice {
            ui.label(message);
        }
        for ((name, _, login, get), plan) in WRITERS
            .into_iter()
            .zip(["Edits by request, on your ChatGPT plan.", "Edits by request, on your Claude plan."])
        {
            ui.separator();
            let state = self.services.state(name);
            // After a sign-in that changed nothing, the app itself is probably missing.
            let get_it = matches!(state, State::Missing | State::Changed)
                || (state == State::Unclear && self.services.tried(name));
            let label = match state {
                State::Ready => ("Use", format!("Use {name}")),
                State::Failed | State::Unchecked => ("Check again", format!("Check {name} again")),
                _ if get_it => ("Get it", format!("Get {name}")),
                _ => ("Sign in", format!("Sign in to {name}")),
            };
            let opens = get_it && state != State::Ready;
            if row(ui, name, state.words(), state == State::Ready, (label.0, &label.1), free || opens) {
                match state {
                    State::Ready => want = Some(Want::Prompt(name)),
                    State::Failed | State::Unchecked => self.ask(Ask::Check, &ctx),
                    _ if get_it => {
                        ctx.open_url(egui::OpenUrl::new_tab(get));
                        // The next press signs in, once it is installed.
                        self.services.forget_tried(name);
                    }
                    _ => self.ask(Ask::SignIn(login), &ctx),
                }
            }
            self.words(ui, name, state, plan);
            let client = if name == "Codex" { "codex" } else { "claude" };
            if cfg!(windows)
                && state == State::Missing
                && self.services.engine()
                && click(ui, &format!("Install {name} with WinGet"), free)
            {
                self.ask(Ask::Install(client), &ctx);
            }
            if cfg!(target_os = "macos") && get_it && self.services.engine() {
                let install =
                    if client == "codex" { "Install Codex with Homebrew" } else { "Install Claude Code with Homebrew" };
                if click(ui, install, free) {
                    self.ask(Ask::Install(client), &ctx);
                }
            }
            if state == State::Ready
                && self.services.engine()
                && ["pressure", "pressure_live"].iter().any(|tool| {
                    Services::step(self.services.checked.as_ref(), &format!("{client}.{tool}"))
                        .is_some_and(|s| s["state"] == "missing")
                })
            {
                let label = if client == "codex" {
                    "Connect Codex to Pressure One"
                } else {
                    "Connect Claude Code to Pressure One"
                };
                if click(ui, label, free) {
                    self.ask(Ask::Register(client), &ctx);
                }
            }
        }
        ui.separator();
        let state = if self.services.state("Codex") == State::Missing && self.services.engine() {
            State::Missing
        } else {
            self.services.state("Suno")
        };
        let label = match state {
            State::Ready => ("Browse songs", "Browse Suno songs"),
            State::SignIn => ("Sign in", "Sign in to Suno"),
            State::Missing if cfg!(windows) && self.services.state("Codex") == State::Missing => {
                ("Install Codex", "Install Codex for Suno with WinGet")
            }
            State::Missing if self.services.state("Codex") == State::Missing => ("Get Codex", "Get Codex for Suno"),
            State::Missing => ("Connect", "Connect Suno"),
            State::Changed => ("Show steps", "Show Suno steps"),
            _ => ("Check", "Check Suno"),
        };
        if row(ui, "Suno", state.words(), state == State::Ready, label, free || state == State::Changed) {
            match state {
                State::Ready => want = Some(Want::SunoSongs),
                State::SignIn => self.ask(Ask::Suno("suno_login"), &ctx),
                State::Missing if self.services.state("Codex") == State::Missing => {
                    if cfg!(windows) {
                        self.ask(Ask::Install("codex"), &ctx);
                    } else {
                        ctx.open_url(egui::OpenUrl::new_tab(CODEX));
                    }
                }
                State::Missing => self.ask(Ask::Suno("suno_login"), &ctx),
                State::Changed => want = Some(Want::SunoSteps),
                _ => self.ask(Ask::Suno("suno_status"), &ctx),
            }
        }
        self.words(ui, "Suno", state, "Your Suno songs. Looking spends no credits.");
        if state == State::Failed && self.services.suno_silent() && click(ui, "Sign in to Suno again", free) {
            self.ask(Ask::Suno("suno_login"), &ctx);
        }
        if state == State::Missing {
            ui.small(if self.services.state("Codex") == State::Missing {
                "Install Codex above, then check connections again. Suno needs Codex even if you use Claude."
            } else {
                "Connect adds Suno to Codex and opens your browser. No credits used."
            });
        }
        if click(ui, "Check connections again", free) {
            self.ask(Ask::Check, &ctx);
        }
        ui.separator();
        ui.label("Optional connections");
        let state = self.services.state("OpenRouter");
        let label = if state == State::Ready {
            ("Key settings", "OpenRouter key settings")
        } else {
            ("Add key", "Add an OpenRouter key")
        };
        if row(ui, "OpenRouter", state.words(), state == State::Ready, label, true) {
            want = Some(Want::Key);
        }
        self.words(ui, "OpenRouter", state, "Other models, billed by use.");
        if cfg!(target_os = "macos") && self.services.engine() && click(ui, "Install T3 Code with Homebrew", free) {
            self.ask(Ask::Install("t3"), &ctx);
        }
        link(ui, "Download T3 Code", T3);
        ui.separator();
        let words = if splice { "Ready" } else { "Not set up" };
        if row(ui, "Splice", words, splice, ("Open", "Open Splice samples"), true) {
            want = Some(Want::Splice);
        }
        ui.small(format!("{words}. Samples already on this computer, no key needed."));
        self.waiting(ui);
        want
    }

    fn words(&self, ui: &mut Ui, name: &str, state: State, purpose: &str) {
        let looking = matches!(self.line.asked(), Some(Ask::Check)) && state == State::Unchecked;
        ui.small(format!("{}. {purpose}", if looking { "Checking…" } else { state.words() }));
        let detail = self.services.detail(name);
        if !detail.is_empty() {
            ui.small(detail);
        }
    }

    /// What is under way, and the way out of a sign-in that never came back.
    pub(super) fn waiting(&mut self, ui: &mut Ui) {
        let text = match self.line.asked() {
            Some(Ask::Install(_)) if cfg!(windows) => "Installing with WinGet. This can take a few minutes.",
            Some(Ask::Install(_)) => "Installing with Homebrew. This can take a few minutes.",
            Some(Ask::Register(_)) => "Connecting Pressure One to your agent…",
            Some(Ask::SignIn(_)) => "Finish signing in on the page that opened in your browser.",
            Some(Ask::Suno("suno_login")) => "Finish signing in to Suno in your browser.",
            Some(Ask::Suno(_)) => "Checking Suno…",
            _ => return,
        };
        ui.separator();
        ui.label(text);
        if !matches!(self.line.asked(), Some(Ask::Install(_) | Ask::Register(_))) && click(ui, "Stop waiting", true) {
            self.line.leave();
        }
    }
}

impl Services {
    fn forget_tried(&mut self, name: &str) {
        for (tried, writer) in self.tried.iter_mut().zip(WRITERS) {
            *tried &= writer.0 != name;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine's own reply on a computer with neither Codex nor Claude Code.
    #[test]
    fn a_computer_without_writers_is_not_told_to_reinstall() {
        let mut services = Services::default();
        let steps = json!([
            {"id": "app.files", "state": "ready"},
            {"id": "clients.cli", "state": "missing", "detail": "Install Claude Code or Codex to use agents."},
            {"id": "openrouter.key", "state": "missing", "optional": true},
        ]);
        services.receive(&Ask::Check, json!({"engine": true, "steps": steps}));
        for name in ["Codex", "Claude Code", "OpenRouter"] {
            assert_eq!(services.state(name), State::Missing, "{name}");
        }
        assert_eq!(services.state("Suno"), State::Unchecked);
        for name in ["Codex", "Claude Code", "Suno", "OpenRouter"] {
            assert_eq!(services.detail(name), "", "{name}");
        }
        // No answer at all is still a fault, and says so.
        services.receive(&Ask::Check, json!({"engine": false, "status": {}}));
        assert_eq!(services.state("Codex"), State::Failed);
        assert!(services.detail("Codex").contains("did not answer"));
    }
}
