// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A single live task has one grant, one connection and one immutable receipt target.
use super::*;
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::{Sender, TryRecvError, channel, sync_channel};
use std::thread;

#[derive(Default)]
struct Approval {
    key: String,
    pending: Option<(Value, Option<bool>)>,
    spent: Vec<String>,
}
impl Approval {
    fn review(&mut self, p: &Value) -> Result<Value, String> {
        let nonce = p["nonce"].as_str().ok_or("Missing action ID")?;
        if self.key.is_empty()
            || p["key"] != self.key
            || nonce.len() != 32
            || self.spent.iter().any(|id| id == nonce)
            || p["action"].as_str().is_none_or(|s| s.is_empty() || s.len() > 160 || s.chars().any(char::is_control))
            || !p["params"].is_object()
            || p["params"].to_string().len() > 8192
        {
            return Err("Invalid or expired action".into());
        }
        let action = json!({"nonce":nonce,"action":p["action"],"params":p["params"]});
        let (shown, decision) = self.pending.get_or_insert((action.clone(), None));
        if *shown != action {
            return Err("An action is already pending".into());
        }
        if let Some(allow) = *decision {
            self.spent.push(nonce.to_owned());
            self.pending = None;
            return Ok(json!({"allow":allow}));
        }
        Ok(json!({"waiting":true}))
    }
    fn show(&mut self, ui: &Ui, provider: &str, tab: u32) {
        let Some((request, decision @ None)) = &mut self.pending else { return };
        egui::Window::new("Review agent action").collapsible(false).resizable(true).default_width(440.).show(ui.ctx(),|ui|{
            ui.strong(format!("{provider} · Tab {tab}"));
            ui.label("This action needs separate permission. Check the details before continuing.");
            let action=request["action"].as_str().unwrap_or_default();
            ui.monospace(action);
            if action=="audio_listen"{
                ui.label("Send up to four seconds of audio to this provider. Audio sharing must also be enabled.");
            }else{
                ui.label("This can change project or application state, write files or share results with the provider. Some actions cannot be undone.");
            }
            egui::ScrollArea::vertical().max_height(220.).show(ui,|ui|{
                let text=serde_json::to_string_pretty(&request["params"]).unwrap_or_default();
                ui.monospace(text.chars().flat_map(|c| if c.is_ascii(){vec![c]}else{c.escape_unicode().collect()}).collect::<String>());
            });
            ui.horizontal_wrapped(|ui|{
                if ui.button("Deny").clicked(){*decision=Some(false);}
                if ui.button("Allow this action once").clicked(){*decision=Some(true);}
            });
        });
    }
}

pub(super) struct Task {
    approval: Approval,
    target: Target,
    thread: usize,
    request: String,
    provider: String,
    settings: String,
    pub(super) connection: Option<u64>,
    cancel: Option<Sender<()>>,
    progress: Receiver<String>,
    phase: String,
    result: Receiver<Result<Value, String>>,
}

pub(super) struct Receipt {
    target: Target,
    thread: usize,
    request: String,
    title: String,
    detail: String,
    /// Folded until asked for. Any other outcome opens on its own.
    verified: bool,
}

impl Workspace {
    pub(super) fn preview_task(&mut self, target: Target, busy: bool) {
        if busy {
            self.task = Some(Task {
                target,
                thread: 0,
                request: "demo-12-stems".into(),
                approval: Approval::default(),
                provider: "Codex".into(),
                settings: "CLI default · low".into(),
                connection: None,
                cancel: Some(channel().0),
                progress: channel().1,
                phase: "Verifying".into(),
                result: channel().1,
            });
        } else {
            self.receipts.push_back(Receipt {
                target,
                thread: 0,
                request: "demo-mix".into(),
                title: "Claude Code · Failed".into(),
                verified: false,
                detail: "Connection interrupted before verification. Check Bass in the mixer before trying again."
                    .into(),
            });
        }
    }
}

impl Task {
    fn receipt(&self, result: Result<Value, String>) -> Receipt {
        let value = result.unwrap_or_default();
        let matches = value["request_id"] == self.request
            && value["project"] == self.target.0
            && value["provider"] == self.provider;
        let (status, detail) = if matches {
            let status = match value["status"].as_str() {
                Some("complete")
                    if value["ok"] == true
                        && self.cancel.is_some()
                        && value["receipts"].as_array().is_some_and(|records| {
                            !records.is_empty() && records.iter().all(|r| r["outcome"] == "verified")
                        }) =>
                {
                    if value["cause"] == "unchanged" {
                        "No change needed"
                    } else {
                        "Verified"
                    }
                }
                Some("acknowledged") => "Accepted · check results",
                Some("complete" | "partial") => "Partial · check changes",
                Some("cancelled") => "Cancelled",
                Some(status @ ("read_only" | "failed")) => ended(status, value["cause"].as_str()),
                _ => "Unknown · check changes",
            };
            let message = value["message"].as_str().unwrap_or_default();
            let actions = value["actions"].as_str().unwrap_or_default();
            (status, format!("{message}\n{actions}").chars().take(32768).collect::<String>())
        } else {
            ("Unverified", "No matching final receipt. Check changes before running another task.".into())
        };
        Receipt {
            target: self.target,
            thread: self.thread,
            request: self.request.clone(),
            title: format!("{} · {status}", self.provider),
            detail: format!(
                "Requested: {}\n{}\nTab {} · Task {}",
                self.settings,
                detail.trim_end(),
                self.target.0,
                self.request
            ),
            verified: status == "Verified",
        }
    }
}

/// The title of a task that made no edit. "Read only" would read as a permission.
fn ended(status: &str, cause: Option<&str>) -> &'static str {
    match cause {
        Some("permission" | "disconnected") => "Not permitted",
        Some("blocked") => "Edit not allowed",
        Some("refused") => "Action declined",
        Some("discovery" | "unused" | "bridge") => "Studio tools not reached",
        Some("signin") => "Sign-in needed",
        Some("changed") => "Project changed",
        Some("unchanged") => "No change needed",
        Some("unconfirmed") => "No edit confirmed",
        _ if status == "read_only" => "No edits made",
        _ => "Failed",
    }
}

fn phase(path: &Path) -> Option<String> {
    let mut value = String::new();
    std::fs::File::open(path).ok()?.take(64).read_to_string(&mut value).ok()?;
    match value.trim() {
        text @ ("Connecting" | "Awaiting approval" | "Reading" | "Editing" | "Verifying" | "Cancelling") => {
            Some(text.to_owned())
        }
        _ => None,
    }
}

// Neither filesystem access nor waiting for the specific child process belongs on the UI thread.
fn run(
    mut payload: Value,
    request: &str,
    cancel: Receiver<()>,
    progress: std::sync::mpsc::SyncSender<String>,
) -> Result<Value, String> {
    let dir = std::env::temp_dir().join(format!("pressure-task-{request}"));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if !dir.is_absolute() || builder.create(&dir).is_err() {
        return Err("Could not create task folder".into());
    }
    let result = (|| {
        if !matches!(cancel.try_recv(), Err(TryRecvError::Empty)) {
            return Err("Cancelled before launch".into());
        }
        payload["job_dir"] = json!(dir.to_str().ok_or("Unsupported task folder name")?);
        let (tx, rx) = channel();
        let worker = thread::Builder::new()
            .name("studio-controller".into())
            .spawn(move || {
                let _ = tx.send(review(payload));
            })
            .map_err(|_| "Could not launch agent")?;
        let mut signalled = false;
        let mut last = String::new();
        let result = loop {
            if !signalled && !matches!(cancel.try_recv(), Err(TryRecvError::Empty)) {
                signalled = std::fs::File::create_new(dir.join("cancel")).is_ok() || dir.join("cancel").exists();
            }
            if let Some(text) = phase(&dir.join("progress"))
                && text != last
                && progress.try_send(text.clone()).is_ok()
            {
                last = text;
            }
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(result) => break result,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break Err("Worker interrupted".into()),
            }
        };
        let _ = worker.join();
        result
    })();
    for name in ["progress", "cancel"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
    let _ = std::fs::remove_dir(dir);
    result
}

impl Workspace {
    pub(super) fn start_task(&mut self, s: &mut Session, tab: u32, provider: &str) -> Result<(), String> {
        let target = (tab, s.studio_identity());
        if self.preview_peak.is_some()
            || !self.draft_current(s)
            || self.current != Some(target)
            || self.task.is_some()
            || self.probe.is_some()
            || !self.access
        {
            return Err("Check the active project and agent connection.".into());
        }
        let random_id = || {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).map_err(|_| "Could not create a private task ID")?;
            Ok::<_, String>(format!("{:032x}", u128::from_le_bytes(bytes)))
        };
        let key = random_id()?;
        let request = random_id()?;
        let (payload, settings) = self.payload(s, target, provider, (&key, &request))?;
        let (send_result, result) = channel();
        let (cancel, cancelled) = channel();
        let (updates, progress) = sync_channel(8);
        let job = request.clone();
        thread::Builder::new()
            .name("studio-task".into())
            .spawn(move || {
                let _ = send_result.send(run(payload, &job, cancelled, updates));
            })
            .map_err(|_| "Could not launch task")?;
        self.grant = Some((key.clone(), Instant::now()));
        self.target = Some(target);
        self.task = Some(Task {
            approval: Approval { key, ..Default::default() },
            target,
            thread: self.threads.active(self.current),
            request,
            provider: provider.to_owned(),
            settings,
            connection: None,
            cancel: Some(cancel),
            progress,
            phase: "Connecting".into(),
            result,
        });
        self.notice.clear();
        Ok(())
    }

    /// What the worker is sent, and the settings the receipt repeats. A focus that no longer
    /// names what the user picked fails here, before anything is sent.
    pub(super) fn payload(
        &self,
        s: &mut Session,
        target: Target,
        provider: &str,
        (key, request): (&str, &str),
    ) -> Result<(Value, String), String> {
        let tab = target.0;
        let info = s.execute("project.info", &json!({})).map_err(|e| e.to_string())?;
        let main = s.project().main_channel().map(|m| m.devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>());
        let mut payload = json!({"op":"control","review_actions":matches!(provider,"Codex"|"Claude Code"),"task_key":key,"keyed":true,"request_id":request,"consent":true,"provider":provider,
            "request":self.goal,"project":tab,"editor":info["editor_instance"],"identity":target.1,"source":info["source"],"main":main});
        let mut settings = if let Some(options) = &self.cli_options {
            let model = options.model(provider)?;
            let effort = EFFORTS.get(options.effort).ok_or("Unknown reasoning effort")?;
            payload["cli_options"] = json!({"model":model,"effort":effort});
            format!("{} · {effort}", model_label(Some(model)))
        } else if provider == "OpenRouter" {
            format!("{ROUTER_DEFAULT} · default reasoning")
        } else {
            "CLI default · default reasoning".into()
        };
        if let Some(focus) = &self.focus {
            let label = focus.describe(s.project()).ok_or("The focus changed. Pick it again.")?;
            payload["focus"] = focus.payload(&label);
            settings.push_str(&format!(" · Focus {label}"));
        }
        Ok((payload, settings))
    }

    pub(super) fn review_action(&mut self, target: Target, params: &Value) -> Result<Value, String> {
        let task = self
            .task
            .as_mut()
            .filter(|t| {
                t.target == target
                    && t.cancel.is_some()
                    && params["request_id"] == t.request
                    && matches!(t.provider.as_str(), "Codex" | "Claude Code")
            })
            .ok_or("Task is not active")?;
        task.approval.review(params)
    }

    fn cancel_task(&mut self) {
        self.grant = None;
        self.consent = false;
        if let Some(task) = &mut self.task
            && let Some(cancel) = task.cancel.take()
        {
            self.disconnect = task.connection.take();
            task.phase = "Cancelling".into();
            let _ = cancel.send(());
        }
    }

    pub(super) fn receive_task(&mut self, ui: &Ui) {
        if self.preview_peak.is_some() {
            return;
        }
        let Some(task) = &mut self.task else { return };
        if task.cancel.is_some() {
            task.approval.show(ui, &task.provider, task.target.0);
        }
        if let Some(phase) = task.progress.try_iter().last()
            && task.cancel.is_some()
        {
            task.phase = phase;
        }
        let result = match task.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(120));
                return;
            }
            Err(_) => Err("Worker interrupted".into()),
        };
        if let Some(connection) = task.connection.take() {
            self.disconnect = Some(connection);
        }
        self.receipts.push_front(task.receipt(result));
        self.receipts.truncate(32);
        self.grant = None;
        self.consent = false;
        self.task = None;
    }

    /// The task running for `target`, else the newest receipt of its open thread: a title, and
    /// what happened unless it was verified.
    pub(super) fn outcome(&self, target: Option<Target>) -> Option<(String, Option<&str>)> {
        if let Some(task) = self.task.as_ref().filter(|task| Some(task.target) == target) {
            return Some((format!("{} · {}", task.provider, task.phase), None));
        }
        let thread = self.threads.active(target);
        let receipt = self.receipts.iter().find(|r| Some(r.target) == target && r.thread == thread)?;
        // What was asked for comes first in a receipt, and is known here.
        let mut lines = receipt.detail.lines().filter(|l| !l.starts_with("Requested: ") && !l.trim().is_empty());
        let detail = lines.next().filter(|_| !receipt.verified);
        Some((receipt.title.clone(), detail))
    }

    pub(super) fn task_button(&mut self, ui: &mut Ui) {
        if let Some(task) = &self.task {
            ui.label(format!("{} · Tab {}", task.phase, task.target.0));
            if Action::Cancel.draw(ui, task.cancel.is_some()).clicked() {
                self.cancel_task();
            }
        }
    }

    pub(super) fn task_panel(&mut self, ui: &mut Ui, target: Option<Target>) {
        if let Some(task) = &self.task
            && Some(task.target) == target
        {
            let (provider, tip) = (task.provider.clone(), format!("{} · Task {}", task.settings, task.request));
            ui.spacing_mut().interact_size.y = composer::ICON_ROW;
            ui.horizontal_wrapped(|ui| {
                ui.strong(provider).on_hover_text(tip);
                self.task_button(ui);
            });
        }
        // An external client works on the whole project, so its view shows every thread.
        let thread = if self.external { None } else { Some(self.threads.active(target)) };
        let shown = |r: &&Receipt| Some(r.target) == target && thread.is_none_or(|t| t == r.thread);
        if self.receipts.iter().any(|r| shown(&r)) {
            ui.add_space(6.);
            ui.strong("Task history");
            ui.small("Undo reverses the latest edit, including manual changes.");
            egui::ScrollArea::vertical().id_salt(("live-log", target, thread)).show(ui, |ui| {
                for receipt in self.receipts.iter().filter(shown) {
                    ui.push_id(&receipt.request, |ui| {
                        let key = ui.scope_id().with("open");
                        let open = ui.data(|d| d.get_temp(key)).unwrap_or(!receipt.verified);
                        let row = crate::kit::controls::disclosure(ui, &receipt.title, open);
                        show_focus(ui, &row);
                        if row.clicked() {
                            ui.data_mut(|d| d.insert_temp(key, !open));
                        }
                        if open {
                            ui.label(&receipt.detail);
                        }
                    });
                }
            });
        }
    }
}

impl Engineer {
    pub(in crate::app) fn check_task_target(&mut self, active: Option<Target>, enabled: bool) {
        let switched = self.workspace.current != active;
        if switched {
            self.open_project_threads(active);
        }
        let w = &mut self.workspace;
        if switched || !enabled {
            w.probe = None;
            w.last_read = None;
            w.grant = None;
            w.consent = false;
        }
        if w.task.as_ref().is_some_and(|task| (!enabled && w.preview_peak.is_none()) || Some(task.target) != active) {
            w.cancel_task();
        }
    }

    pub(in crate::app) fn receive_task(&mut self, ui: &Ui) {
        self.workspace.receive(ui);
    }

    pub(in crate::app) fn take_task_disconnect(&mut self) -> Option<u64> {
        self.workspace.disconnect.take()
    }
}

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;
