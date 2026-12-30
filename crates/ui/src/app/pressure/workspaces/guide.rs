// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional first-run invitation. Only explicit buttons can start a worker.
use super::*;
use crate::app::App;
mod pairing;

const STEPS: [&str; 5] =
    ["Choose a writer", "External MCP and T3 Code", "Connect Suno", "Add Splice samples", "Review your first draft"];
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
        ui.label("Already signed in? Check your writers first. You only need one.");
        if click(ui, "Check writer status", self.pending.is_none()) {
            self.start(ui, "status");
        }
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
        self.pairing.show(ui);
    }

    fn body(&mut self, ui: &mut Ui, access: bool, splice: &[BrowserItem]) {
        match self.step {
            0 => self.writers(ui),
            1 => {
                ui.label("To control this desktop from an external agent, add the pressure_live server to your client. The JSON below is for clients that read mcpServers.");
                ui.label(if access {
                    "AI agents are enabled. Approve each new connection in the editor."
                } else {
                    "Enable “AI agents edit projects” in Settings and approve the client in the editor."
                });
                ui.small("Copying the configuration does not connect a client or grant access.");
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
                ui.separator();
                ui.strong("T3 Code drafts");
                ui.label("For a text handoff, open a T3 Code thread. In Generation → Draft from one brief, choose T3 Code and enter its ID. Review costs and permissions before sending, then paste the JSON reply into the form.");
                link(ui, "Get T3 Code", T3);
            }
            2 => {
                ui.label(
                    "Suno works through the Codex CLI and its own account, even if another writer drafts your lyrics.",
                );
                ui.label("Install Codex, add Suno with the command below, then sign in. If you already connected, check your plan first.");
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
    /// Shows the setup guide, from the menu, the start panel or the account window.
    pub(in crate::app) fn open_connections(&mut self) {
        if self.studio_enabled() && !self.dialog_holds_actions() {
            self.engineer.workspace.guide.open = true;
        }
    }

    /// The guide while no project is open: only once asked for, without its invitation.
    pub(in crate::app) fn start_guide(&mut self, ui: &mut Ui) {
        if self.engineer.workspace.guide.open {
            self.setup_guide(ui);
        }
    }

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
        let mut agent_mode = None;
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
                    if let Some(step) = composer::picker(
                        ui,
                        ("Setup topics", STEPS[g.step], "Jump to a topic"),
                        width,
                        "Choose any topic. You can skip every connection.",
                        &STEPS,
                        Some(g.step),
                    ) {
                        g.step = step;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt(("setup-step", g.step))
                        // Keep navigation still while a provider check or Splice scan fills in.
                        .auto_shrink([true, false])
                        .max_height((room.height() - 185.).clamp(52., 340.))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 7.;
                            if g.step == 0 {
                                ui.label("Try an edit in Agents → In-app. Select a track and ask “Lower this track by 2 dB”. Check the target and model, then select Allow this task and send.");
                                ui.small(format!("{} opens the prompt over Arrange. Check Task history. Undo reverses the latest edit.", crate::settings::keymap::shown("Ctrl+F10")));
                                if click(ui, "Open in-app prompt", true) {
                                    agent_mode = Some(false);
                                }
                                ui.separator();
                            } else if g.step == 1 && click(ui, "Open external MCP", true) {
                                agent_mode = Some(true);
                            }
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
        finish |= show_splice || agent_mode.is_some();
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
            if let Some(external) = agent_mode {
                self.engineer.workspace.switch_mode(external, false);
                self.engineer.open_workspace(ui.ctx(), View::Agents);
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
#[path = "guide_tests.rs"]
mod tests;
