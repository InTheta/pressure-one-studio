// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The form of each project, kept while another tab shows and, for a saved project, between runs.
//! Words and choices only: no approval, no price and no file to upload is ever brought back.
use super::*;
use std::path::Path;

/// Forms kept for other tabs, and for projects in the file.
const MOST: usize = 40;
/// The most the file holds, in bytes.
const LARGEST: u64 = 2_000_000;
/// How long the form rests before it is written, in seconds.
const REST: f64 = 1.;

/// What one project's form holds.
#[derive(Default)]
struct Draft {
    editor: editor::Editor,
    suno: bool,
    prompt: String,
    /// A receipt to look at again. Never a request that waits for an approval.
    receipt: Option<Value>,
}

#[derive(Default)]
pub(in crate::app::pressure::studio) struct Drafts {
    parked: BTreeMap<(u32, u64), Draft>,
    file: Option<PathBuf>,
    /// Drafts by project, including edits awaiting a successful write.
    pending_write: bool,
    unreadable: bool,
    saved: Option<serde_json::Map<String, Value>>,
    /// The project the form on screen is written under.
    project: Option<((u32, u64), String)>,
    changed: Option<f64>,
}

fn read(path: &Path) -> Option<serde_json::Map<String, Value>> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Default::default()),
        Err(_) => return None,
    };
    let mut text = String::new();
    file.take(LARGEST).read_to_string(&mut text).ok()?;
    if text.len() as u64 >= LARGEST {
        return None;
    }
    let value: Value = serde_json::from_str(&text).ok()?;
    if value.get("version").is_some_and(|v| v != 1) {
        return None;
    }
    value["projects"].as_object().cloned()
}

fn write(path: &Path, projects: &serde_json::Map<String, Value>) -> std::io::Result<()> {
    let text = json!({"version":1,"projects":projects}).to_string();
    if text.len() as u64 >= LARGEST {
        return Err(std::io::Error::other("Draft store is too large"));
    }
    // A full disk or a crash leaves the file that was there.
    let next = path.with_extension("json.new");
    std::fs::write(&next, text)?;
    std::fs::rename(&next, path)
}

impl Studio {
    /// Keep drafts between runs in `file`. Only the desktop app asks for it, never a test window.
    pub(in crate::app) fn keep_drafts_in(&mut self, file: PathBuf) {
        self.drafts.file = Some(file);
    }

    fn blank_form(&self) -> bool {
        self.prompt.trim().is_empty() && self.jobs.editor.blank()
    }

    fn form_value(&self) -> Value {
        json!({"suno":self.jobs.suno,"prompt":self.prompt,"form":self.jobs.editor.to_value()})
    }

    #[cfg(test)]
    pub(super) fn form_value_for_test(&self) -> Value {
        self.form_value()
    }

    /// Sets the form aside as another project's tab shows.
    pub(in crate::app::pressure::studio) fn park_draft(&mut self) {
        self.flush_drafts();
        self.drafts.project = None;
        let Some(key) = self.destination else { return };
        // A review is for the project it was made in, so it ends here. What may have been sent does not.
        let receipt = self.jobs.current.take().and_then(|mut job| match job["state"].as_str() {
            Some("draft" | "confirmed") | None => None,
            Some("running" | "unknown") => {
                job["state"] = json!("unknown");
                job["code"] = json!("receipt_missing");
                job["message"] = json!("Outcome unknown. Check job history and usage before another request.");
                Some(job)
            }
            _ => Some(job),
        });
        if self.blank_form() && receipt.is_none() {
            return;
        }
        if self.drafts.parked.len() >= MOST {
            self.drafts.parked.pop_first();
        }
        let draft = Draft {
            editor: std::mem::take(&mut self.jobs.editor),
            suno: self.jobs.suno,
            prompt: std::mem::take(&mut self.prompt),
            receipt,
        };
        self.drafts.parked.insert(key, draft);
    }

    /// Brings back the form of the project that shows now.
    pub(in crate::app::pressure::studio) fn take_draft(&mut self) {
        let Some(draft) = self.destination.and_then(|key| self.drafts.parked.remove(&key)) else { return };
        self.jobs.editor = draft.editor;
        self.jobs.suno = draft.suno;
        self.prompt = draft.prompt;
        self.jobs.current = draft.receipt;
    }

    /// Follows the form of the project saved at `source`: reads it once as the project opens, and
    /// writes it after it changed and rested.
    pub(in crate::app) fn follow_draft(&mut self, source: Option<&Path>, ctx: &egui::Context) {
        let (Some(file), Some(target), Some(source)) = (self.drafts.file.clone(), self.destination, source) else {
            return;
        };
        let name = source.to_string_lossy().into_owned();
        if self.drafts.project.as_ref().is_none_or(|(known, path)| *known != target || *path != name) {
            let first = self.drafts.project.as_ref().is_none_or(|(known, _)| *known != target);
            if self.drafts.saved.is_none() && !self.drafts.unreadable {
                self.drafts.saved = read(&file);
                if self.drafts.saved.is_none() {
                    self.drafts.unreadable = true;
                    self.drafts.saved = Some(Default::default());
                    self.status = "Could not read the draft file. Save a separate copy before restarting.".into();
                }
            }
            if first
                && self.prompt.trim().is_empty()
                && self.jobs.editor.blank()
                && let Some(known) = self.drafts.saved.as_ref().and_then(|saved| saved.get(&name))
            {
                self.prompt = known["prompt"].as_str().unwrap_or_default().chars().take(4000).collect();
                self.jobs.suno = known["suno"] == true;
                self.jobs.editor = editor::Editor::from_value(&known["form"]);
            }
            self.drafts.project = Some((target, name));
            self.drafts.changed = None;
            return;
        }
        // A busy form is compared once it rests, not in every frame of typing.
        let now = ctx.input(|i| i.time);
        let input = ctx.input(|i| !i.events.is_empty());
        if input {
            self.drafts.changed = Some(now);
            ctx.request_repaint_after(Duration::from_secs_f64(REST + 0.05));
        } else if self.drafts.changed.is_some_and(|at| now - at >= REST) {
            self.flush_drafts();
        }
    }

    pub(in crate::app) fn can_move_drafts(&self) -> bool {
        !self.drafts.unreadable
    }

    /// Writes the form on screen if it differs from the file.
    pub(in crate::app) fn flush_drafts(&mut self) -> bool {
        self.drafts.changed = None;
        let Some(file) = &self.drafts.file else { return true };
        let edit = self.drafts.project.as_ref().and_then(|(target, name)| {
            (self.destination == Some(*target)).then(|| (name.clone(), self.blank_form(), self.form_value()))
        });
        let Some(saved) = &mut self.drafts.saved else { return true };
        if let Some((name, blank, value)) = edit {
            if blank {
                self.drafts.pending_write |= saved.remove(&name).is_some();
            } else if saved.get(&name) != Some(&value) {
                if saved.len() >= MOST
                    && !saved.contains_key(&name)
                    && let Some(first) = saved.keys().next().cloned()
                {
                    saved.remove(&first);
                }
                saved.insert(name, value);
                self.drafts.pending_write = true;
            }
        }
        // Retry the entire store even if the visible tab is unchanged or has no saved project.
        if self.drafts.pending_write {
            if self.drafts.unreadable || write(file, saved).is_err() {
                self.status = "Could not keep this draft for the next start. Save draft keeps a copy.".into();
                return false;
            }
            self.drafts.pending_write = false;
        }
        true
    }
}

#[cfg(test)]
#[path = "drafts_tests.rs"]
mod tests;
