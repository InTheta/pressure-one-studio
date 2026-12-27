// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A single live task has one grant, one connection and one immutable receipt target.
use super::*;
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::{Sender, TryRecvError, channel, sync_channel};
use std::thread;

pub(super) struct Task {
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
                    "Verified"
                }
                Some("complete" | "partial") => "Partial · check changes",
                Some("cancelled") => "Cancelled",
                Some("read_only") => "Read only",
                Some("failed") => "Failed",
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
    if !dir.is_absolute() || std::fs::create_dir(&dir).is_err() {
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
        let info = s.execute("project.info", &json!({})).map_err(|e| e.to_string())?;
        let main = s.project().main_channel().map(|m| m.devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>());
        let random_id = || {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).map_err(|_| "Could not create a private task ID")?;
            Ok::<_, String>(format!("{:032x}", u128::from_le_bytes(bytes)))
        };
        let key = random_id()?;
        let request = random_id()?;
        let mut payload = json!({"op":"control","task_key":key,"request_id":request,"consent":true,"provider":provider,
            "request":self.goal,"project":tab,"editor":info["editor_instance"],"identity":target.1,"source":info["source"],"main":main});
        let settings = if let Some(options) = &self.cli_options {
            let model = options.model(provider)?;
            let effort = EFFORTS.get(options.effort).ok_or("Unknown reasoning effort")?;
            payload["cli_options"] = json!({"model":model,"effort":effort});
            format!("{} · {effort}", model_label(Some(model)))
        } else if provider == "OpenRouter" {
            format!("{ROUTER_DEFAULT} · default reasoning")
        } else {
            "CLI default · default reasoning".into()
        };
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
        self.grant = Some((key, Instant::now()));
        self.target = Some(target);
        self.task = Some(Task {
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
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    const TARGET: Target = (7, 100);
    struct Fixture {
        engineer: Engineer,
        cancel: Receiver<()>,
        result: Sender<Result<Value, String>>,
        progress: Sender<String>,
    }
    fn fixture() -> Fixture {
        let mut engineer = Engineer::default();
        let (cancel, marker) = channel();
        let (send, result) = channel();
        let (updates, progress) = channel();
        let w = &mut engineer.workspace;
        w.current = Some(TARGET);
        w.target = Some(TARGET);
        w.grant = Some(("test-key".into(), Instant::now()));
        w.task = Some(Task {
            target: TARGET,
            thread: 0,
            request: "public-id".into(),
            provider: "Codex".into(),
            settings: "CLI default · low".into(),
            connection: None,
            cancel: Some(cancel),
            progress,
            phase: "Connecting".into(),
            result,
        });
        Fixture { engineer, cancel: marker, result: send, progress: updates }
    }

    fn verified() -> Value {
        json!({"project":7,"provider":"Codex","request_id":"public-id","ok":true,"status":"complete",
            "message":"One edit", "actions":"Bass -3 dB to -4 dB", "receipts":[{"outcome":"verified"}]})
    }

    #[test]
    fn switches_close_and_access_revocation_cancel_only_the_granted_connection() {
        for (active, enabled) in [(Some((8, 100)), true), (Some((7, 101)), true), (None, true), (Some(TARGET), false)] {
            let mut f = fixture();
            assert!(f.engineer.consume_task("test-key", Some(TARGET), 81));
            f.engineer.check_task_target(active, enabled);
            assert!(f.cancel.try_recv().is_ok());
            assert_eq!(f.engineer.take_task_disconnect(), Some(81));
            f.engineer.check_task_target(active, enabled);
            assert_eq!(f.engineer.take_task_disconnect(), None);
            assert!(!f.engineer.consume_task("test-key", Some(TARGET), 82));
        }
    }

    #[test]
    fn cancel_button_revokes_unclaimed_grant_and_retains_original_project_receipt() {
        let f = fixture();
        f.progress.send("Editing".into()).unwrap();
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(520., 260.)).build_ui_state(
            |ui, f: &mut Fixture| {
                f.engineer.receive_task(ui);
                let w = &mut f.engineer.workspace;
                w.task_panel(ui, w.current);
            },
            f,
        );
        h.run();
        h.get_by_label("Editing · Tab 7");
        h.get_by_label("Cancel task").click();
        h.run();
        assert!(h.state().cancel.try_recv().is_ok());
        assert!(h.state().engineer.workspace.grant.is_none());
        h.state().result.send(Ok(verified())).unwrap();
        h.run();
        h.get_by_label("Codex · Partial · check changes");
        h.get_by_label("Requested: CLI default · low\nOne edit\nBass -3 dB to -4 dB\nTab 7 · Task public-id");
        h.state_mut().engineer.check_task_target(Some((7, 101)), true);
        h.run();
        assert!(h.query_by_label("Task history").is_none());
        h.state_mut().engineer.check_task_target(Some(TARGET), true);
        h.run();
        h.get_by_label("Task history");
    }

    #[test]
    fn partial_or_mismatched_results_cannot_claim_verified_completion() {
        let mut f = fixture();
        f.engineer.reset_capture(Some((Some(7), 42)));
        let task = f.engineer.workspace.task.as_ref().unwrap();
        let mut v = verified();
        assert!(task.receipt(Ok(v.clone())).title.contains("Verified"));
        assert!(task.receipt(Ok(v.clone())).detail.contains("CLI default · low"));
        v["receipts"][0]["outcome"] = json!("uncertain");
        assert!(task.receipt(Ok(v.clone())).title.contains("Partial"));
        for key in ["request_id", "provider", "project"] {
            let mut wrong = verified();
            wrong[key] = json!("unrelated");
            let receipt = task.receipt(Ok(wrong));
            assert!(!receipt.detail.contains("Bass"));
            assert!(receipt.title.contains("Unverified"));
        }
    }

    #[test]
    fn verified_receipts_fold_and_other_outcomes_open_on_their_own() {
        const DETAIL: &str = "Requested: CLI default · low\nOne edit\nBass -3 dB to -4 dB\nTab 7 · Task public-id";
        for (outcome, title, open) in
            [("verified", "Codex · Verified", false), ("uncertain", "Codex · Partial · check changes", true)]
        {
            let f = fixture();
            let mut value = verified();
            value["receipts"][0]["outcome"] = json!(outcome);
            f.result.send(Ok(value)).unwrap();
            let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(310., 260.)).build_ui_state(
                |ui, f: &mut Fixture| {
                    f.engineer.receive_task(ui);
                    let w = &mut f.engineer.workspace;
                    w.task_panel(ui, w.current);
                },
                f,
            );
            h.run();
            assert_eq!(h.query_by_label(DETAIL).is_some(), open, "{title}");
            h.get_by_label(title).focus();
            h.run();
            h.key_press(egui::Key::Enter);
            h.run();
            assert_eq!(h.query_by_label(DETAIL).is_some(), !open, "{title}");
        }
    }

    #[test]
    fn receipts_stay_with_the_thread_that_started_the_task() {
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(520., 260.)).build_ui_state(
            |ui, f: &mut Fixture| {
                f.engineer.receive_task(ui);
                let w = &mut f.engineer.workspace;
                w.task_panel(ui, w.current);
            },
            fixture(),
        );
        h.state_mut().engineer.new_thread();
        h.state().result.send(Ok(verified())).unwrap();
        h.run();
        assert!(h.query_by_label("Task history").is_none());
        h.state_mut().engineer.workspace.external = true;
        h.run();
        h.get_by_label("Task history");
        h.state_mut().engineer.workspace.external = false;
        h.state_mut().engineer.open_thread(0);
        h.run();
        h.get_by_label("Task history");
    }
}
