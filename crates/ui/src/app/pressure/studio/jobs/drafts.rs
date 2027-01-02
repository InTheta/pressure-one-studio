// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The form of each project, kept while another tab shows and, for a saved project, between runs.
//! Words and choices only: no approval, no price and no file to upload is ever brought back.
use super::*;
use std::fs::File;
use std::io::{Read, Seek, Write};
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
    /// The settings folder generation seen when this window opened it.
    generation: Option<u64>,
    /// Original values of projects edited in this window that have not yet been written.
    pending: BTreeMap<String, Option<Value>>,
    saved: Option<serde_json::Map<String, Value>>,
    /// The project the form on screen is written under.
    project: Option<((u32, u64), String)>,
    changed: Option<f64>,
}

fn read(path: &Path) -> Option<serde_json::Map<String, Value>> {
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

/// The marker stays in place when the settings move. New folders use generation zero.
fn generation(lock: &mut File) -> Result<u64, String> {
    let mut bytes = [0; 8];
    match lock.metadata().map_err(|_| "Could not inspect the draft lock.")?.len() {
        0 => Ok(0),
        8 => {
            lock.read_exact(&mut bytes).map_err(|_| "Could not read the draft lock.")?;
            Ok(u64::from_le_bytes(bytes))
        }
        _ => Err("Could not read the draft folder generation.".into()),
    }
}

fn open_generation(path: &Path) -> Result<u64, String> {
    let mut lock = match File::open(path.with_extension("json.location")) {
        Ok(lock) => lock,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(_) => return Err("Could not open the draft lock.".into()),
    };
    lock.try_lock_shared().map_err(|_| "The draft folder is busy.")?;
    generation(&mut lock)
}

fn exclusive(path: &Path, extension: &str) -> Result<File, String> {
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension(extension))
        .map_err(|_| "Could not open the draft lock.")?;
    lock.try_lock().map_err(|_| "Could not lock the draft file. Try again.")?;
    Ok(lock)
}

fn mark(lock: &mut File, value: u64) -> Result<(), String> {
    lock.rewind()
        .and_then(|()| lock.write_all(&value.to_le_bytes()))
        .and_then(|()| lock.sync_all())
        .map_err(|_| "Could not record the draft folder generation.".into())
}

fn write(
    path: &Path,
    expected: Option<u64>,
    saved: &serde_json::Map<String, Value>,
    pending: &mut BTreeMap<String, Option<Value>>,
) -> Result<(), String> {
    // A separate lock file stays in place when the draft store is atomically replaced. The OS
    // releases the lock on close or crash. Never block the UI waiting for another window.
    let _lock = exclusive(path, "json.lock")?;
    if Some(open_generation(path)?) != expected {
        return Err("The draft folder changed. Reopen the editor to use its current location.".into());
    }
    let mut projects = read(path).ok_or("Could not read the draft file.")?;
    let mut committed = Vec::new();
    let mut blocked = None;
    // Apply removals first so another project in this batch can take a newly available place.
    let edits = pending
        .iter()
        .filter(|(name, _)| !saved.contains_key(*name))
        .chain(pending.iter().filter(|(name, _)| saved.contains_key(*name)));
    for (name, original) in edits {
        let edited = saved.get(name);
        let current = projects.get(name);
        if current != original.as_ref() && current != edited {
            let project = Path::new(name).file_name().unwrap_or_default().to_string_lossy();
            blocked.get_or_insert_with(|| format!("Another window changed the draft for {project}."));
            continue;
        }
        if let Some(value) = edited {
            if current.is_none() && projects.len() >= MOST {
                blocked.get_or_insert_with(|| format!("The draft file already holds {MOST} projects."));
                continue;
            }
            projects.insert(name.clone(), value.clone());
        } else {
            projects.remove(name);
        }
        committed.push(name.clone());
    }
    if !committed.is_empty() {
        let text = json!({"version":1,"projects":projects}).to_string();
        if text.len() as u64 >= LARGEST {
            return Err("The draft file is too large.".into());
        }
        // A full disk or a crash leaves the file that was there.
        let next = path.with_extension("json.new");
        std::fs::write(&next, text)
            .and_then(|()| std::fs::rename(&next, path))
            .map_err(|_| "Could not write the draft file.")?;
        for name in committed {
            pending.remove(&name);
        }
    }
    blocked.map_or(Ok(()), Err)
}

impl Studio {
    /// Keep drafts between runs in `file`. Only the desktop app asks for it, never a test window.
    pub(in crate::app) fn keep_drafts_in(&mut self, file: PathBuf) {
        self.drafts.generation = open_generation(&file)
            .inspect_err(|why| {
                self.status = format!("{why} Reopen the editor to save drafts in this folder.");
            })
            .ok();
        self.drafts.file = Some(file);
    }

    /// Keep writes out through the entire desktop move and prevent editors still using either
    /// old generation from later recreating a retired store or editing the moved one.
    pub(in crate::app) fn move_drafts<T>(
        &mut self,
        destination: &Path,
        moving: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let from = self.drafts.file.as_ref().ok_or("The current draft folder is unavailable.")?;
        let to = destination.join(from.file_name().ok_or("The draft filename is unavailable.")?);
        if from.parent().is_some_and(|source| destination.starts_with(source)) {
            return Err("Choose a settings folder outside the current folder.".into());
        }
        let _old_store = exclusive(from, "json.lock")?;
        let mut old_lock = exclusive(from, "json.location")?;
        let old = generation(&mut old_lock)?;
        if Some(old) != self.drafts.generation || read(from).is_none() {
            return Err("The current draft store changed or cannot be read.".into());
        }
        std::fs::create_dir_all(destination).map_err(|_| "Could not create the destination folder.")?;
        let _new_store = exclusive(&to, "json.lock")?;
        let mut new_lock = exclusive(&to, "json.location")?;
        let new = generation(&mut new_lock)?;
        let old_next = old.checked_add(1).ok_or("Draft folder generation exhausted.")?;
        let new_next = new.checked_add(1).ok_or("Draft folder generation exhausted.")?;
        mark(&mut old_lock, old_next)?;
        let result = mark(&mut new_lock, new_next).and_then(|()| moving());
        if result.is_err() {
            // The desktop kept the old folder in place. Keep both original generations usable.
            mark(&mut old_lock, old)?;
            mark(&mut new_lock, new)?;
        } else {
            self.drafts.file = Some(to);
            self.drafts.generation = Some(new_next);
        }
        result
    }

    fn blank_form(&self) -> bool {
        self.jobs.suno && self.prompt.trim().is_empty() && self.jobs.editor.blank()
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
            if self.drafts.saved.is_none() {
                self.drafts.saved = read(&file);
                if self.drafts.saved.is_none() {
                    self.drafts.saved = Some(Default::default());
                    self.status = "Could not read the draft file. Save a separate copy before restarting.".into();
                }
            }
            if first
                && self.blank_form()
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
        self.drafts.file.as_ref().is_none_or(|file| read(file).is_some())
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
            let edited = (!blank).then_some(value);
            if saved.get(&name) != edited.as_ref() {
                let original = self.drafts.pending.entry(name.clone()).or_insert_with(|| saved.get(&name).cloned());
                if *original == edited {
                    self.drafts.pending.remove(&name);
                }
                if let Some(value) = edited {
                    saved.insert(name, value);
                } else {
                    saved.remove(&name);
                }
            }
        }
        // Retry pending projects even if the visible tab is unchanged or has no saved project.
        if !self.drafts.pending.is_empty()
            && let Err(error) = write(file, self.drafts.generation, saved, &mut self.drafts.pending)
        {
            self.status = format!("{error} Save draft keeps a separate copy.");
            return false;
        }
        true
    }
}

#[cfg(test)]
#[path = "drafts_tests.rs"]
mod tests;
