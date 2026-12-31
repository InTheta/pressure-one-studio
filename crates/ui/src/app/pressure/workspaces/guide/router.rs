// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Only the desktop worker receives the key, on its private input pipe.
use super::*;

#[derive(Default)]
pub(super) struct Router {
    value: String,
    pending: Option<Receiver<bool>>,
    saved: Option<bool>,
}

fn store(value: String) -> bool {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let Ok(exe) = studio_worker() else { return false };
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(mut child) =
        cmd.arg("save-router-key").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
    else {
        return false;
    };
    let wrote = child.stdin.take().is_some_and(|mut pipe| pipe.write_all(value.as_bytes()).is_ok());
    drop(value);
    child.wait_with_output().is_ok_and(|output| wrote && output.status.success() && output.stdout == b"saved\n")
}

impl Router {
    pub(super) fn clear(&mut self, ctx: &Context) {
        self.value = String::new();
        self.saved = None;
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(egui::Id::unique("router-private-key")));
    }

    pub(super) fn poll(&mut self, ctx: &Context) -> bool {
        let Some(rx) = &self.pending else { return false };
        let ok = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return false;
            }
            result => result.unwrap_or(false),
        };
        self.pending = None;
        self.saved = Some(ok);
        ok
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.strong("OpenRouter key");
        ui.label("Use a model for lyrics, song briefs or edits. OpenRouter bills requests separately. Codex and Claude Code can use your own subscription without this key.");
        link(ui, "Create a key on OpenRouter ↗", OPENROUTER);
        ui.small("Sign in, choose Create Key and set a small spending limit. Copy the new key here. Never paste it into a prompt.");
        let label = ui.label("API key");
        let busy = self.pending.is_some();
        let field = egui::TextEdit::singleline(&mut self.value)
            .password(true)
            .id(egui::Id::unique("router-private-key"))
            .hint_text("sk-or-…")
            .desired_width(f32::INFINITY);
        if ui.add_enabled(!busy, field).labelled_by(label.id).changed() {
            self.saved = None;
        }
        let value = self.value.trim();
        let valid = value.starts_with("sk-or-")
            && (20..=512).contains(&value.len())
            && value.bytes().all(|b| b.is_ascii_graphic());
        if !value.is_empty() && !valid {
            ui.small("Paste one OpenRouter key starting with sk-or-.");
        }
        if click(ui, if busy { "Saving…" } else { "Save key on this computer" }, valid && !busy) {
            let value = value.to_owned();
            self.clear(ui.ctx());
            let (tx, rx) = channel();
            if std::thread::Builder::new()
                .name("save-router-key".into())
                .spawn(move || {
                    let _ = tx.send(store(value));
                })
                .is_ok()
            {
                self.pending = Some(rx);
                ui.ctx().request_repaint();
            } else {
                self.saved = Some(false);
            }
        }
        match self.saved {
            Some(true) => {
                ui.label("Saved and read back locally. No paid request made. Model access is unchecked.");
            }
            Some(false) => {
                ui.label("Could not verify storage. Unlock your system keychain and check that the matching Pressure One worker is installed.");
            }
            None => {}
        }
        ui.small("Stored in your system credential manager. Saving replaces the saved key. It stays out of projects and Cloud copies.");
        #[cfg(windows)]
        if std::env::var_os("OPENROUTER_API_KEY").is_some() {
            ui.small("The OPENROUTER_API_KEY environment setting takes priority on Windows.");
        }
    }
}
