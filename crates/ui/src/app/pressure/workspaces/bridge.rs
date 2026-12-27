// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Setup for agents that run outside the app and attach over MCP.
use super::*;

const FALLBACK: &str = "suhina-cli";
const COPIED_SECONDS: f64 = 2.;

/// The command line tool installed beside this app, when it is there.
pub(super) fn sibling_cli() -> Option<String> {
    let name = if cfg!(windows) { "suhina-cli.exe" } else { FALLBACK };
    let path = std::env::current_exe().ok()?.with_file_name(name);
    if path.is_file() { path.to_str().map(str::to_owned) } else { None }
}

pub(super) fn mcp_config(cli: Option<&str>) -> String {
    let config = json!({"mcpServers":{"pressure_live":{"command":cli.unwrap_or(FALLBACK),"args":["mcp","--attach"]}}});
    format!("{config:#}")
}

impl Workspace {
    pub(super) fn mode_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            section_mark(ui, "Agent");
            ui.add_space(8.);
            for (face, label, external) in [("In-app", "In-app prompt", false), ("MCP", "External MCP", true)] {
                let choice = choice_word(ui, face, label, self.external == external).on_hover_text(label);
                show_focus(ui, &choice);
                if choice.clicked() && self.external != external {
                    self.handoff.clear_approval();
                    self.external = external;
                    self.consent = false;
                }
            }
        });
    }

    pub(super) fn copy_config(&mut self, ui: &mut Ui) {
        let now = ui.input(|i| i.time);
        ui.horizontal_wrapped(|ui| {
            let copy = button(ui, "Copy MCP config")
                .on_hover_text("Copy the pressure_live server as JSON for clients that read mcpServers");
            show_focus(ui, &copy);
            if copy.clicked() {
                let cli = sibling_cli();
                ui.ctx().copy_text(mcp_config(cli.as_deref()));
                self.copied = Some((now, cli.is_some()));
            }
            if let Some((at, _)) = self.copied {
                let left = COPIED_SECONDS - (now - at);
                if left > 0. {
                    note(ui, "Copied");
                    ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
                }
            }
        });
        if self.copied.is_some_and(|(_, found)| !found) {
            ui.small("suhina-cli is not beside this app. The copied config expects it on PATH.");
        }
        ui.small("Add it to T3 Code, Codex or Claude Code, then approve the connection here.");
    }
}
