// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What few people need, and only on request: Suno's first setup with its command, agents outside
//! the editor, and pairing with Cloud Studio.
use super::*;

/// A section that is closed until it is asked for.
fn section(ui: &mut Ui, title: &str, open: &mut Option<&'static str>, name: &'static str) -> bool {
    let on = *open == Some(name);
    let response = crate::kit::controls::disclosure(ui, title, on);
    show_focus(ui, &response);
    if response.clicked() {
        *open = (!on).then_some(name);
    }
    on
}

pub(super) const SUNO_SECTION: &str = "suno";
const AGENTS: &str = "agents";
const CLOUD: &str = "cloud";

impl Guide {
    /// A command to paste into a terminal, with its Copy button.
    fn command(&mut self, ui: &mut Ui, label: &'static str, text: &str) {
        // A real monospace font: in the other one two hyphens join into a dash.
        let font = crate::kit::theme::mono_font(crate::kit::theme::TEXT);
        ui.add(egui::Label::new(egui::RichText::new(text).font(font)).wrap());
        if click(ui, label, true) {
            ui.ctx().copy_text(text.to_owned());
            self.copied = Some(label);
        }
        if self.copied == Some(label) {
            ui.small("Copied. Paste it into a terminal.");
        }
    }

    pub(super) fn more(&mut self, ui: &mut Ui, access: bool, accounts: bool) {
        if section(ui, "Connect Suno for the first time", &mut self.section, SUNO_SECTION) {
            ui.label("Suno signs in through the Codex app, with your own Suno account.");
            ui.label("1. Install Codex and sign in to it.");
            link(ui, "Get Codex", CODEX);
            ui.label("2. Connect adds Suno to Codex if needed. Finish signing in in your browser.");
            if click(ui, "Connect Suno", !self.line.busy()) {
                let ctx = ui.ctx().clone();
                self.line.send(service::Ask::Suno("suno_login"), self.services.engine(), &ctx);
            }
            if let Some(message) = self.services.suno.as_ref().and_then(|v| v["message"].as_str()) {
                ui.label(message);
            }
            ui.small("Optional manual setup for older versions of Codex");
            self.command(ui, "Copy Suno command", SUNO_ADD);
            if accounts {
                ui.small("Without a terminal: Cloud Studio connects Suno in the browser. It keeps its own connection.");
                link(ui, "Open Cloud Studio", CLOUD_STUDIO);
            }
            link(ui, "About Suno MCP", SUNO);
        }
        if section(ui, "Let an agent outside the editor work here", &mut self.section, AGENTS) {
            ui.label(if access {
                "Agents may ask to edit projects. You approve each new connection here."
            } else {
                "First turn on “AI agents edit projects” in Settings. You then approve each connection here."
            });
            ui.label("Give your agent this configuration. Copying it grants nothing.");
            if click(ui, "Copy MCP config", true) {
                let cli = bridge::sibling_cli();
                ui.ctx().copy_text(bridge::mcp_config(cli.as_deref()));
                self.copied = Some(if cli.is_some() { "config" } else { "config without cli" });
            }
            match self.copied {
                Some("config") => {
                    ui.small("Copied the editor configuration.");
                }
                Some("config without cli") => {
                    ui.small("Copied. No sibling CLI found. Install suhina-cli on PATH.");
                }
                _ => {}
            }
            self.external |= click(ui, "Open external MCP", true);
            link(ui, "Get T3 Code", T3);
        }
        if section(ui, "Pair with Cloud Studio", &mut self.section, CLOUD) {
            self.pairing.show(ui);
        }
        self.waiting(ui);
    }
}
