// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional first-run invitation. Only explicit buttons can start a worker.
use super::*;
use crate::app::App;
mod pairing;

const STEPS: [&str; 5] =
    ["Choose a writer", "Use a T3 Code thread", "Connect Suno", "Add Splice samples", "Review your first draft"];
const SPLICE: usize = 3;

const CODEX: &str = "https://developers.openai.com/codex/cli";
const CLAUDE: &str = "https://code.claude.com/docs/en/setup";
const OPENROUTER: &str = "https://openrouter.ai/settings/keys";
const T3: &str = "https://t3.codes/download";
const SUNO: &str = "https://suno.com/mcp";
/// The worker asks Codex for a server of this name.
const SUNO_ADD: &str = "codex mcp add suno --url https://api.suno.com/mcp";

#[derive(Default)]
pub(super) struct Guide {
    open: bool,
    step: usize,
    pending: Option<(&'static str, Receiver<Result<Value, String>>)>,
    pairing: pairing::Pairing,
    writers: Option<Value>,
    suno: Option<Value>,
    copied: Option<bool>,
    example_copied: bool,
    /// The command copied last.
    command: Option<&'static str>,
    splice: super::super::studio::Checklist,
    open_splice: bool,
}

fn click(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let response = button_if(ui, label, enabled);
    show_focus(ui, &response);
    response.clicked()
}

/// A button that opens an official page, and only when it is pressed.
fn link(ui: &mut Ui, label: &str, url: &str) {
    let response = button_if(ui, label, true).on_hover_text(url);
    show_focus(ui, &response);
    if response.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

/// The command that asks for an OpenRouter key, for the shell people have on this system.
fn key_command() -> String {
    let name = if cfg!(windows) { "pressure-runtime.exe" } else { "pressure-runtime" };
    let worker = std::env::current_exe().map(|exe| exe.with_file_name(name));
    let worker = worker.map_or_else(|_| name.to_owned(), |path| path.display().to_string());
    if cfg!(windows) {
        format!("& '{}' key", worker.replace('\'', "''"))
    } else {
        format!("'{}' key", worker.replace('\'', r"'\''"))
    }
}

impl Guide {
    pub(super) fn launcher(&mut self, ui: &mut Ui) {
        if click(ui, "Setup guide", true) {
            self.open = true;
        }
    }

    fn start(&mut self, ui: &Ui, op: &'static str) {
        if self.pending.is_some() {
            return;
        }
        if matches!(op, "status" | "codex_login" | "claude_login") {
            self.writers = None;
        } else {
            self.suno = None;
        }
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("studio-setup".into())
            .spawn(move || {
                let _ = tx.send(review(json!({"op":op})));
            })
            .is_ok()
        {
            self.pending = Some((op, rx));
            ui.ctx().request_repaint();
        } else {
            self.receive(op, Value::Null);
        }
    }

    fn receive(&mut self, op: &str, reply: Value) {
        if matches!(op, "status" | "codex_login" | "claude_login") {
            self.writers = Some(reply);
        } else {
            self.suno = Some(reply);
        }
    }

    fn poll(&mut self, ctx: &Context) {
        let Some((op, rx)) = &self.pending else { return };
        let reply = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(180));
                return;
            }
            Ok(Ok(reply)) => reply,
            _ => Value::Null,
        };
        let op = *op;
        self.pending = None;
        self.receive(op, reply);
    }

    /// A command to paste into a terminal, with its Copy button.
    fn command(&mut self, ui: &mut Ui, label: &'static str, text: &str) {
        ui.add(egui::Label::new(egui::RichText::new(text).monospace().small()).wrap());
        if click(ui, label, true) {
            ui.ctx().copy_text(text.to_owned());
            self.command = Some(label);
        }
        if self.command == Some(label) {
            ui.small("Copied. Paste it into a terminal.");
        }
    }

    fn writers(&mut self, ui: &mut Ui) {
        ui.label("One writer is enough. Recording, editing and export work offline.");
        for (name, setup, get, url) in [
            ("Codex", "Install the Codex CLI and run codex login.", "Get Codex", CODEX),
            (
                "Claude Code",
                "Install Claude Code and run claude auth login with your Claude account.",
                "Get Claude Code",
                CLAUDE,
            ),
            (
                "OpenRouter",
                "Create a key, run the command below and paste the key only into its hidden prompt. Requests can cost credits.",
                "Get an OpenRouter key",
                OPENROUTER,
            ),
        ] {
            ui.strong(name);
            let connected = composer::connected(self.writers.as_ref(), name);
            if connected {
                ui.label(if name == "OpenRouter" {
                    "Key found locally. Balance and access unchecked."
                } else {
                    "CLI signed in at last check."
                });
            } else {
                ui.label(setup);
                link(ui, get, url);
                if name == "Codex" && click(ui, "Sign in with ChatGPT", self.pending.is_none()) {
                    self.start(ui, "codex_login");
                }
                if name == "Claude Code" && click(ui, "Sign in with Claude", self.pending.is_none()) {
                    self.start(ui, "claude_login");
                }
                if name == "OpenRouter" {
                    self.command(ui, "Copy key command", &key_command());
                }
                if self.writers.is_some() {
                    ui.small("Sign-in or configuration unverified.");
                }
            }
        }
        if self.writers.as_ref().is_some_and(|v| v["Codex"].as_str().is_none()) {
            ui.label("Check that pressure-runtime is installed beside the app.");
        }
        if click(ui, "Check writer status", self.pending.is_none()) {
            self.start(ui, "status");
        }
        self.pairing.show(ui);
    }

    fn body(&mut self, ui: &mut Ui, access: bool, splice: &[BrowserItem]) {
        match self.step {
            0 => self.writers(ui),
            1 => {
                ui.label("Optional. Install the T3 Code command and open a thread. In Generation, choose Draft from one brief, then T3 Code and enter the thread ID.");
                ui.label("Review before sending. The thread uses its own model, permissions and plan. Paste its JSON reply into the draft form and check it locally.");
                link(ui, "Get T3 Code", T3);
                ui.separator();
                ui.strong("Optional editor access");
                ui.label(if access {
                    "AI agents are enabled. Approve each new connection in the editor."
                } else {
                    "For live tools, enable AI agents edit projects in Settings. Text handoff works without it."
                });
                ui.small("Agents → External MCP has the editor configuration. Copying it does not connect a client.");
                if click(ui, "Copy MCP config", true) {
                    let cli = bridge::sibling_cli();
                    ui.ctx().copy_text(bridge::mcp_config(cli.as_deref()));
                    self.copied = Some(cli.is_some());
                }
                if let Some(found) = self.copied {
                    ui.small(if found {
                        "Copied the editor configuration."
                    } else {
                        "Copied. No sibling CLI found. Install suhina-cli on PATH."
                    });
                }
            }
            2 => {
                ui.label(
                    "Suno works through the Codex CLI and its own account, even if another writer drafts your lyrics.",
                );
                ui.label("1. Install Codex. 2. Add Suno to it. 3. Sign in to Suno.");
                ui.horizontal_wrapped(|ui| {
                    link(ui, "Get Codex", CODEX);
                    link(ui, "About Suno MCP", SUNO);
                });
                self.command(ui, "Copy Suno command", SUNO_ADD);
                ui.label("Checking reads plan and credit information. Signing in opens the browser. Neither generates music.");
                ui.horizontal_wrapped(|ui| {
                    if click(ui, "Check Suno plan", self.pending.is_none()) {
                        self.start(ui, "suno_status");
                    }
                    if click(ui, "Sign in to Suno", self.pending.is_none()) {
                        self.start(ui, "suno_login");
                    }
                });
                if let Some(v) = &self.suno {
                    ui.label(
                        v["message"].as_str().unwrap_or("Suno unavailable. Check the worker and Codex installation."),
                    );
                }
            }
            SPLICE => {
                self.splice.draw(ui, splice);
                ui.horizontal_wrapped(|ui| {
                    self.open_splice = click(ui, "Open Splice in Browser", true);
                    if click(ui, "Check Splice again", true) {
                        self.splice.again();
                    }
                });
            }
            _ => {
                ui.label("Open Generation and try this in Draft from one brief.");
                let example = "Warm piano, brushed drums and a quiet instrumental chorus at 96 BPM.";
                ui.strong(example);
                if click(ui, "Copy example brief", true) {
                    ui.ctx().copy_text(example.to_owned());
                    self.example_copied = true;
                }
                if self.example_copied {
                    ui.small("Copied. Paste into Song brief and shared notes.");
                }
                ui.label("Pick a writer. Review the text and any usage costs before sending. Apply the suggestion only if you want to replace the editable form.");
                ui.label(
                    "Review draft checks the settings. Generation requires a separate confirmation and submission.",
                );
                ui.small("Prefer local work? Use Load draft JSON and Check JSON locally. Choosing Suno can refresh your plan.");
            }
        }
        if let Some((op, _)) = &self.pending {
            ui.small(match *op {
                "codex_login" | "claude_login" => {
                    "Finish sign-in in your browser. If it does not open, use the CLI instructions above."
                }
                "status" => "Checking writer sign-ins…",
                "suno_login" => "Complete Suno sign-in in the browser…",
                _ => "Checking Suno plan…",
            });
        }
    }
}

impl App {
    pub(super) fn setup_guide(&mut self, ui: &mut Ui) {
        if !self.studio_enabled() || self.dialog_holds_actions() {
            return;
        }
        let arrangement = self.engineer.workspace.view == View::Arrangement;
        let guide = &self.engineer.workspace.guide;
        let splice = if guide.open && guide.step == SPLICE { self.splice_plugins() } else { Vec::new() };
        let g = &mut self.engineer.workspace.guide;
        let mut finish = false;
        let mut draft = false;
        if !self.settings.studio_guide_seen && !g.open && arrangement {
            egui::Panel::top("studio-setup-invite").min_size(34.).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if click(ui, "Set up agents", true) {
                        g.open = true;
                    }
                    if click(ui, "Skip guide", true) {
                        finish = true;
                    }
                    if ui.available_width() > 270. {
                        ui.small("Optional · Edit and export without signing in.");
                    }
                });
            });
        }
        if g.open {
            let ctx = ui.ctx();
            g.poll(ctx);
            let room = ctx.content_rect();
            let width = (room.width() - 48.).clamp(150., 370.);
            let mut open = true;
            egui::Window::new("Pressure One setup")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(width)
                .show(ctx, |ui| {
                    ui.set_width(width);
                    ui.horizontal_wrapped(|ui| {
                        ui.small(format!("{} / {}", g.step + 1, STEPS.len()));
                        ui.strong(STEPS[g.step]);
                    });
                    ui.add(egui::ProgressBar::new((g.step + 1) as f32 / STEPS.len() as f32).desired_height(3.));
                    egui::ScrollArea::vertical()
                        .id_salt(("setup-step", g.step))
                        // Keep navigation still while a provider check or Splice scan fills in.
                        .auto_shrink([true, false])
                        .max_height((room.height() - 185.).clamp(52., 340.))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 7.;
                            g.body(ui, self.settings.agents, &splice);
                        });
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if click(ui, "Skip guide", true) {
                            finish = true;
                        }
                        if g.step > 0 && click(ui, "Back", true) {
                            g.step -= 1;
                        }
                        if g.step + 1 < STEPS.len() {
                            if click(ui, "Next", true) {
                                g.step += 1;
                            }
                        } else if click(ui, "Open draft form", true) {
                            draft = true;
                            finish = true;
                        }
                    });
                });
            if !open
                || (!ctx.text_edit_focused()
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
            {
                finish = true;
            }
        }
        let show_splice = std::mem::take(&mut g.open_splice);
        finish |= show_splice;
        if finish {
            g.open = false;
            g.step = 0;
            g.copied = None;
            g.example_copied = false;
            g.command = None;
            g.splice.again();
            g.suno = None;
            g.writers = None;
            if !self.settings.studio_guide_seen {
                self.settings.studio_guide_seen = true;
                self.settings_changed = true;
            }
            if show_splice {
                self.engineer.workspace.view = View::Arrangement;
                self.set_browser_open(true);
                self.browser.place = Some(crate::browser::Place::Studio("splice"));
            }
            if draft {
                self.engineer.studio.reveal_brief = true;
                self.open_studio_create(ui.ctx(), None);
            }
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    fn app(width: f32) -> Harness<'static, App> {
        let mut app = App::new();
        app.engineer.studio_enabled = true;
        Harness::builder().allow_missing_glyphs().with_size(egui::vec2(width, 490.)).build_ui_state(
            |ui, a: &mut App| {
                a.studio_navigation(ui, "Example", "120 BPM");
                ui.label("Editor body");
            },
            app,
        )
    }

    #[test]
    fn invite_is_optional_persisted_and_reopenable() {
        let mut h = app(850.);
        h.run();
        assert!(h.state().engineer.workspace.guide.pending.is_none());
        assert!(!h.state().settings.studio_guide_seen);
        h.get_by_label("Skip guide").click();
        h.run();
        assert!(h.query_by_label("Set up agents").is_none());
        let settings = crate::settings::Settings::from_text(&h.state().settings.to_text()).0;
        assert!(settings.studio_guide_seen && !settings.agents);
        h.get_by_label("Setup guide").click();
        h.run();
        h.get_by_label("Check writer status");
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(!h.state().engineer.workspace.guide.open);
        assert!(h.state().engineer.workspace.guide.pending.is_none());
    }

    #[test]
    fn narrow_guide_reaches_a_draft_without_access_or_requests() {
        let mut h = app(290.);
        h.run();
        h.get_by_label("Set up agents").click();
        h.run();
        for label in ["Choose a writer", "Use a T3 Code thread", "Connect Suno", "Add Splice samples"] {
            h.get_by_label(label);
            assert!(h.get_by_label("Next").rect().right() <= 290.);
            h.get_by_label("Next").click();
            h.run();
        }
        h.get_by_label("Open draft form").click();
        h.run();
        let state = h.state();
        assert!(state.settings.studio_guide_seen && !state.settings.agents);
        assert!(state.engineer.workspace.guide.pending.is_none());
        assert!(state.engineer.workspace.view == View::Generation && state.engineer.studio.reveal_brief);
    }

    #[test]
    fn a_check_result_does_not_move_next_under_the_pointer() {
        let mut h = app(290.);
        let guide = &mut h.state_mut().engineer.workspace.guide;
        guide.open = true;
        guide.step = 2;
        h.run();
        let next = h.get_by_label("Next").rect();
        h.state_mut().engineer.workspace.guide.suno = Some(json!({"message": "Account details ".repeat(60)}));
        h.run();
        assert_eq!(h.get_by_label("Next").rect(), next);
        h.get_by_label("Next").click();
        h.run();
        h.get_by_label("Add Splice samples");
    }

    #[test]
    fn failed_check_replaces_previous_success_without_starting_a_worker() {
        let mut h = app(740.);
        let g = &mut h.state_mut().engineer.workspace.guide;
        g.open = true;
        g.step = 2;
        g.receive("suno_status", json!({"ok":true,"message":"Previous account"}));
        let (tx, rx) = channel();
        g.pending = Some(("suno_status", rx));
        tx.send(Err("worker missing".into())).unwrap();
        h.run();
        assert!(h.query_by_label("Previous account").is_none());
        h.get_by_label("Suno unavailable. Check the worker and Codex installation.");
        assert!(h.state().engineer.workspace.guide.pending.is_none());
    }

    #[test]
    fn setup_links_and_commands_act_only_when_pressed() {
        let mut h = app(740.);
        h.state_mut().engineer.workspace.guide.open = true;
        h.run();
        let sent = |h: &Harness<'_, App>| {
            let mut out = Vec::new();
            for command in &h.output().platform_output.commands {
                match command {
                    egui::OutputCommand::OpenUrl(open) => out.push(open.url.clone()),
                    egui::OutputCommand::CopyText(text) => out.push(text.clone()),
                    _ => {}
                }
            }
            out
        };
        let key = key_command();
        assert!(key.ends_with(" key") && key.contains("pressure-runtime"));
        for (step, label, wanted) in [
            (0, "Get Codex", CODEX),
            (0, "Get Claude Code", CLAUDE),
            (0, "Get an OpenRouter key", OPENROUTER),
            (0, "Copy key command", key.as_str()),
            (1, "Get T3 Code", T3),
            (2, "About Suno MCP", SUNO),
            (2, "Copy Suno command", SUNO_ADD),
        ] {
            h.state_mut().engineer.workspace.guide.step = step;
            h.run();
            assert!(sent(&h).is_empty(), "{label} waits to be pressed");
            h.get_by_label(label).scroll_to_me();
            h.run();
            h.get_by_label(label).click();
            h.step();
            assert_eq!(sent(&h), [wanted], "{label}");
        }
        assert!(h.state().engineer.workspace.guide.pending.is_none());
    }

    #[test]
    fn fixture_status_distinguishes_keys_from_account_access() {
        let mut h = app(740.);
        let g = &mut h.state_mut().engineer.workspace.guide;
        g.open = true;
        g.receive("status",json!({"Codex":"Connected · Codex","OpenRouter":"Connected · OpenRouter","Claude Code":"Check Claude login"}));
        g.receive("suno_status", json!({"ok":false,"message":"Connect Suno in Codex first."}));
        h.run();
        h.get_by_label("Key found locally. Balance and access unchecked.");
        h.get_by_label("CLI signed in at last check.");
        h.get_by_label("Sign-in or configuration unverified.");
        h.state_mut().engineer.workspace.guide.step = 2;
        h.run();
        h.get_by_label("Connect Suno in Codex first.");
        assert!(h.state().engineer.workspace.guide.pending.is_none());
    }
}
