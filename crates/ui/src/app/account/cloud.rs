// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Cloud copies are separate from Save. Only the worker handles credentials and network transfers.
use super::*;
use crate::app::start_panel::CloudRow;
mod arrange;
mod mixes;

#[derive(Default)]
pub(super) struct Cloud {
    mixes: mixes::Mixes,
    pub(super) progress: Option<std::sync::Arc<suhina_session::ExportProgress>>,
    pub(super) missing: String,
    pub(super) local_plugins: Vec<String>,
    pub(super) audio: Option<PathBuf>,
    pub(super) stop_audio: bool,
    pub(super) listen: Option<Value>,
    pub(super) rendering: bool,
    pub(super) download: Option<(u64, u64)>,
    pub(super) encoding: Option<f32>,
    pub(super) playing: Option<String>,
    projects: Option<Vec<Value>>,
    /// The storage limits, when the service gives them.
    quota: Value,
    deleting: Option<String>,
    review: Option<(ProjectId, PathBuf)>,
    estimate: Option<Estimate>,
    downloaded: Option<PathBuf>,
    /// The last upload was refused for audio outside the project's folder.
    collect: bool,
}

/// The most a copy's file format holds, whatever an account allows.
const COPY_LIMIT: u64 = 512 * 1024 * 1024;

/// A copy as the lists name it: its id, name, date and size.
fn copy(project: &Value) -> Option<(&str, &str, String, u64)> {
    let date = project["createdAt"].as_str()?;
    let date = date.split('.').next().unwrap_or(date).trim_end_matches('Z').replace('T', " ");
    Some((project["id"].as_str()?, project["name"].as_str()?, format!("{date} UTC"), project["bytes"].as_u64()?))
}

fn size(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;
    if bytes >= GIB {
        let gib = format!("{:.1}", bytes as f64 / GIB as f64);
        return format!("{} GiB", gib.strip_suffix(".0").unwrap_or(&gib));
    }
    if bytes >= MIB { format!("{} MiB", bytes.div_ceil(MIB)) } else { format!("{} KiB", bytes.div_ceil(1024)) }
}

fn native(path: &Path) -> bool {
    path.is_absolute() && suhina_session::is_project_file(path) && path.to_str().is_some()
}

pub(super) fn saved_project(id: ProjectId, session: &Session) -> Option<(ProjectId, &Path)> {
    let path = session.source()?;
    (native(path) && !session.has_unsaved_changes()).then_some((id, path))
}

struct Estimate {
    project: ProjectId,
    revision: u64,
    waiting: Receiver<Option<u64>>,
    total: Option<u64>,
}

impl Cloud {
    pub(super) fn estimate_save(&mut self, id: ProjectId, session: &Session) {
        if self.review.is_none() {
            self.estimate = None;
            return;
        }
        if self.estimate.as_ref().is_some_and(|e| e.project == id && e.revision == session.change_count()) {
            return;
        }
        let mut paths = session.loaded_audio_paths();
        if let Some(path) = session.source() {
            paths.push(path.to_owned())
        }
        let printed =
            if self.quota["playableV1"] == true { suhina_session::playable::estimate(session.project()) } else { 0 };
        let (tx, waiting) = channel();
        self.estimate = Some(Estimate { project: id, revision: session.change_count(), waiting, total: None });
        let _ = std::thread::Builder::new().name("cloud-size".into()).spawn(move || {
            let bytes = paths
                .into_iter()
                .try_fold(printed.saturating_add(32 * 1024 * 1024), |sum, p| sum.checked_add(p.metadata().ok()?.len()));
            let _ = tx.send(bytes);
        });
    }

    /// The copies and the web mixes for the start panel; none before a list was read.
    pub(super) fn rows(&self) -> Option<Vec<CloudRow>> {
        let mixes = self.mixes.rows();
        if self.projects.is_none() && mixes.is_none() {
            return None;
        }
        let copies = self.projects.iter().flatten().filter_map(copy).map(|(id, name, date, bytes)| CloudRow {
            key: CloudKey::Copy(id.to_owned()),
            name: name.to_owned(),
            // The date first: a narrow row cuts the end, and copies of one name differ in it.
            note: format!("{} · {} · desktop copy", date.get(..16).unwrap_or(&date), size(bytes)),
            label: format!("Open {name}, desktop cloud copy, {date}, {}", size(bytes)),
        });
        Some(copies.chain(mixes.into_iter().flatten()).collect())
    }

    /// What is used of the storage and its limits, in the words the service's numbers allow: a
    /// number it does not give is left out, never taken for "no limit".
    pub(super) fn usage(&self) -> Option<String> {
        let (count, quota) = (self.projects.as_ref()?.len() as u64, self.quota.as_object()?);
        let number = |key: &str| quota.get(key).and_then(Value::as_u64);
        let of = |used: String, max: Option<String>| match max {
            Some(max) => format!("{used} of {max}"),
            None => used,
        };
        let mut parts = Vec::new();
        if let Some(tier) = quota.get("tier").and_then(Value::as_str).filter(|t| (1..=24).contains(&t.len())) {
            let mut letters = tier.chars();
            parts.extend(letters.next().map(|first| format!("{}{}", first.to_uppercase(), letters.as_str())));
        }
        let max = number("maxCopies").map(|max| max.to_string());
        let copies = if count == 1 && max.is_none() { "copy" } else { "copies" };
        parts.push(format!("{} {copies}", of(count.to_string(), max)));
        if let Some(used) = number("usedBytes") {
            parts.push(format!("{} used", of(size(used), number("maxBytes").map(size))));
        }
        if let Some(pending) = number("pendingCount").filter(|n| *n > 0) {
            let held = number("pendingBytes").map(|n| format!(" ({} held)", size(n))).unwrap_or_default();
            parts.push(format!("{pending} unfinished{held}"));
        }
        Some(parts.join(" · "))
    }

    /// Whether the last list says another copy will not fit. Opening and downloading go on.
    fn full(&self) -> bool {
        let number = |key: &str| self.quota[key].as_u64();
        let pending = |key: &str| number(key).unwrap_or(0);
        let count = self.projects.as_ref().map_or(0, |p| p.len() as u64).saturating_add(pending("pendingCount"));
        number("maxCopies").is_some_and(|max| count >= max)
            || number("maxBytes")
                .zip(number("usedBytes"))
                .is_some_and(|(max, used)| used.saturating_add(pending("pendingBytes")) >= max)
    }

    pub(super) fn take_downloaded(&mut self) -> Option<PathBuf> {
        self.downloaded.take()
    }

    /// Reviews end with the window that showed them.
    pub(super) fn withdraw_approval(&mut self) {
        self.stop_audio = self.playing.is_some();
        self.review = None;
        self.deleting = None;
        self.collect = false;
        self.mixes.withdraw_approval();
    }

    pub(super) fn apply(&mut self, reply: &Value, message: &mut &'static str) -> bool {
        self.collect = reply["error"] == "external_media";
        if self.mixes.apply(reply, message) {
            return true;
        }
        *message = match reply["state"].as_str() {
            Some("cloud_list" | "cloud_deleted") => {
                self.deleting = None;
                self.projects = reply["projects"].as_array().cloned();
                self.quota = reply["quota"].clone();
                if self.projects.is_none() {
                    "Could not read the project list."
                } else if reply["state"] == "cloud_deleted" {
                    "Cloud copy deleted. Local files are unchanged."
                } else {
                    ""
                }
            }
            Some("cloud_saved") => {
                self.projects = None;
                if reply["playableError"] == "quota" {
                    "Cloud copy saved. There is no room for the stretched clips."
                } else if reply["playableError"] == "conflict" {
                    "Cloud copy saved. Another recording already exists for this version."
                } else if reply["playableError"] == "limit" {
                    "Cloud copy saved. The service was too busy to save stretched clips."
                } else if reply["preview"] == true && reply["playable"] == false {
                    "Cloud copy and MP3 saved. Stretched clips need an update on your desktop."
                } else if reply["preview"] == true && reply["playable"] == true {
                    "Cloud copy, MP3 and stretched clips saved."
                } else if reply["preview"] == true {
                    "Cloud copy and MP3 preview saved."
                } else {
                    match reply["previewError"].as_str() {
                        Some("plugin") => {
                            "Cloud copy saved. The MP3 needs a missing plug-in or one that could not start."
                        }
                        Some("audio") => {
                            "Cloud copy saved. Audio files were missing or unreadable, so no MP3 was made."
                        }
                        Some("cancelled") => "Cloud copy saved. MP3 preview cancelled.",
                        Some("long") => {
                            "Cloud copy saved. The song is too long for a 32 MiB MP3 even at 112 kbps. Shorten it to 39 min 56 s or less, including tails."
                        }
                        Some("cloud") => {
                            "Cloud copy saved. The cloud did not accept the MP3 preview. Check your connection and account."
                        }
                        _ => "Cloud copy saved. Could not render the MP3 preview on this computer.",
                    }
                }
            }
            Some("cloud_audio") => {
                self.audio = reply["path"]
                    .as_str()
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute() && p.extension().is_some_and(|e| e == "mp3"));

                "Downloaded the verified MP3 preview."
            }
            Some("cloud_restored") => {
                self.missing = reply["missingPlugins"].as_str().unwrap_or_default().to_owned();
                self.downloaded = reply["path"].as_str().map(PathBuf::from).filter(|p| native(p));
                if self.downloaded.is_some() {
                    "Downloaded to a new local folder."
                } else {
                    "Could not locate the download."
                }
            }
            _ => match reply["error"].as_str() {
                Some("stalled") => {
                    "Download stopped because no data arrived for 60 seconds. Check your connection and try again."
                }
                Some("cancelled") => "Download cancelled. No project was opened.",
                Some("missing") => "Copy unavailable. Refresh your list.",
                Some("too_large") => "This project exceeds the cloud size limit.",
                Some("digest") => "The transfer failed its integrity check. Refresh the list before retrying.",
                Some("quota" | "storage_limit") => {
                    "Cloud storage is full. You can still download copies and save or export locally."
                }
                Some("copy_count_limit") => {
                    "Cloud copy limit reached. Download a copy before deleting it to make room."
                }
                Some("file_too_large") => "This copy exceeds your account’s per-project size limit.",
                Some("upload_rate_limit") => {
                    "Upload limit reached. Try later. Downloads and local exports remain available."
                }
                Some("upload_conflict") => "Upload conflict. Refresh your list before trying again.",
                Some("forbidden") => "You cannot delete this copy. Check your account and refresh.",
                Some("delete_unknown") => "Could not confirm deletion. Refresh the list before trying again.",
                Some("external_media") => {
                    "This project uses audio outside its folder. Collect and save copies it in, then upload."
                }
                Some("unsupported_media") => "This project uses media that cloud copies don’t support yet.",
                Some("invalid_project") => "This project cannot be copied safely.",
                _ => return false,
            },
        };
        true
    }

    fn reviewed(&mut self, source: Option<(ProjectId, &Path)>) -> bool {
        if self.review.as_ref().map(|(id, path)| (*id, path.as_path())) != source {
            self.review = None;
        }
        self.review.is_some()
    }
}

impl Account {
    fn cloud_request(&self, action: &str) -> Value {
        json!({"op":"account","action":action,"email":self.email})
    }

    pub(super) fn list(&mut self) {
        self.send(self.cloud_request("cloud_list"), "Loading cloud projects…");
    }

    /// Asks for a verified copy in a new local folder; `open` also opens it, in a tab of its own.
    fn restore(&mut self, id: &str, open: bool) {
        let found = self.cloud.projects.iter().flatten().find(|project| project["id"] == id);
        let Some(project) = found.filter(|_| self.pending.is_none()) else { return };
        let mut request = self.cloud_request("cloud_restore");
        request["id"] = json!(id);
        request["name"] = project["name"].clone();
        request["sha256"] = project["sha256"].clone();
        request["bytes"] = project["bytes"].clone();
        self.cloud.stop_audio = self.cloud.playing.is_some();
        self.cloud.listen = project["mix"]
            .is_object()
            .then(|| json!({"op":"account","action":"cloud_listen","email":self.email,"id":id,"mix":project["mix"]}));
        self.cloud.missing.clear();
        self.cloud.downloaded = None;
        self.cloud.download = Some((0, project["bytes"].as_u64().unwrap_or(0)));
        self.open_after = open;
        self.send(request, if open { "Downloading and checking…" } else { "Downloading a new local copy…" });
    }

    /// A verified copy with a preview or plug-in warning waits for review. A web mix is
    /// rebuilt first, and what that leaves out is shown in this window before it opens.
    pub(super) fn open_cloud(&mut self, key: &CloudKey) {
        match key {
            CloudKey::Copy(id) => self.restore(id, true),
            CloudKey::Mix(slot, revision) => self.arrange_mix(*slot, revision),
        }
    }

    pub(super) fn cloud_panel(&mut self, ui: &mut egui::Ui, source: Option<(ProjectId, &Path)>) -> Option<PathBuf> {
        ui.separator();
        ui.strong("Desktop copy");
        ui.small("Save writes to this computer only. A cloud copy is a separate snapshot you make by hand. Later edits are not uploaded until you save another.");
        if let Some(id) = self.cloud.deleting.take() {
            let project = self.cloud.projects.iter().flatten().find(|p| p["id"] == id).and_then(copy);
            if let Some((_, name, date, bytes)) = project.filter(|_| self.signed_in()) {
                ui.strong("Delete this cloud copy?");
                ui.label(format!("{name} · {date} · {}", size(bytes)));
                ui.label("This permanently removes this snapshot from your account. Local files and other copies stay unchanged.");
                ui.horizontal_wrapped(|ui| {
                    if button(ui, "Download first").clicked() {
                        self.restore(&id, false);
                    } else if button(ui, "Cancel").clicked() {
                        self.message = "";
                    } else if button(ui, "Delete permanently").clicked() {
                        let mut request = self.cloud_request("cloud_delete");
                        request["id"] = json!(id);
                        request["confirmed"] = json!(true);
                        self.cloud.projects = None;
                        self.send(request, "Deleting cloud copy…");
                    } else {
                        self.cloud.deleting = Some(id);
                    }
                });
                return None;
            }
        }
        if self.message == "This project exceeds the cloud size limit." {
            let limit = self.cloud.quota["maxProjectBytes"].as_u64().unwrap_or(COPY_LIMIT).min(COPY_LIMIT);
            ui.label(format!(
                "One copy can be up to {}. Remove unused media or shorten the project and save again.",
                size(limit)
            ));
        }
        if let Some(usage) = self.cloud.usage() {
            ui.small(usage);
        }
        if self.cloud.full() {
            ui.label("Your cloud storage is full, so a new copy may be refused. Your copies still open and download.");
        }
        if std::mem::take(&mut self.saving) {
            self.cloud.review = source.map(|(id, path)| (id, path.to_owned()));
        }
        let reviewed = self.cloud.reviewed(source);
        if let Some((id, path)) = source {
            ui.label(path.file_name().unwrap_or_default().to_string_lossy().as_ref())
                .on_hover_text(path.display().to_string());
            if reviewed {
                let count = self.cloud.local_plugins.len();
                if count > 0 {
                    ui.strong(if count == 1 {
                        "1 plug-in stays on this computer".into()
                    } else {
                        format!("{count} plug-ins stay on this computer")
                    });
                    for plugin in &self.cloud.local_plugins {
                        ui.label(plugin);
                    }
                    ui.label("The browser cannot run these plug-ins. The rendered mix keeps their sound if rendering succeeds. The project keeps their settings for desktop.");
                }
                ui.label("Uploads a rendered MP3 preview and the saved project with its MIDI, device and plug-in settings, and the WAV, MP3 and FLAC audio in its folder.");
                match self.cloud.quota["maxProjectBytes"].as_u64() {
                    Some(max) => ui.label(format!("One project can be up to {}.", size(max.min(COPY_LIMIT)))),
                    None => ui.label("Size and storage limits apply."),
                };
                ui.label("Private to your account, without end-to-end encryption. Each upload is a new copy.");
                let mut ready = false;
                if let Some(e) = self.cloud.estimate.as_mut().filter(|e| e.project == id) {
                    if e.total.is_none() {
                        match e.waiting.try_recv() {
                            Ok(Some(bytes)) => e.total = Some(bytes),
                            Err(std::sync::mpsc::TryRecvError::Empty) => {}
                            _ => {
                                ui.label("Could not estimate file sizes.");
                                ready = true;
                            }
                        }
                    }
                    if let Some(bytes) = e.total {
                        ready = true;
                        ui.label(format!("Estimated total {} including up to 32 MiB for the MP3.", size(bytes)));
                    }
                }
                if self.cloud.quota["playableV1"] == true {
                    ui.label(
                        "Includes stretched audio for Smooth and High Quality clips. Compression may reduce the total.",
                    );
                }
                if !ready {
                    ui.label("Checking file sizes...");
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
                ui.horizontal_wrapped(|ui| {
                    if ready && button(ui, "Save to Cloud").clicked() {
                        self.cloud.review = None;
                        let mut request = self.cloud_request("cloud_save");
                        request["path"] = json!(path);
                        request["playableV1"] = json!(self.cloud.quota["playableV1"] == true);
                        request["maxProjectBytes"] = self.cloud.quota["maxProjectBytes"].clone();
                        self.send(request, "Uploading a new copy…");
                    } else if button(ui, "Cancel").clicked() {
                        self.cloud.review = None;
                    }
                });
                return None;
            }
            if self.cloud.collect && button(ui, "Collect and save…").clicked() {
                self.want = Some(Want::Collect);
            }
            if button(ui, "Save to Cloud…").clicked() {
                self.cloud.review = Some((id, path.to_owned()));
            }
        } else if self.project_open {
            ui.label("This project has changes that are not saved on this computer. Save it here first, so the cloud copy matches.");
            if button(ui, "Save on this computer…").clicked() {
                self.want = Some(Want::Save);
            }
        } else {
            ui.label("Open a project to save it to the cloud.");
        }
        ui.separator();
        if let Some(path) = &self.cloud.downloaded {
            ui.label(path.display().to_string());
            if !self.cloud.missing.is_empty() {
                ui.strong(&self.cloud.missing);
            }
            if let Some(request) = self.cloud.listen.clone() {
                if button(ui, "Listen to rendered mix").clicked() {
                    self.cloud.stop_audio = self.cloud.playing.is_some();
                    self.send(request, "Checking MP3 preview…");
                    return None;
                }
                if self.cloud.playing.is_some() && button(ui, "Stop preview").clicked() {
                    self.cloud.stop_audio = true;
                }
            } else if !self.cloud.missing.is_empty() {
                ui.label("No rendered mix is available for this copy.");
            }
            ui.label("Only open projects you trust. They can load plug-ins.");
            if button(ui, "Open in new tab").clicked() {
                self.cloud.stop_audio = self.cloud.playing.is_some();
                return self.cloud.downloaded.take();
            }
            ui.separator();
        }
        if let Some(path) = self.web_mixes(ui) {
            return Some(path);
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Cloud copies");
            if button(ui, "Refresh").clicked() {
                self.list();
            }
        });
        ui.small("Archived desktop projects. Open downloads a fresh copy. Review available mixes and missing plug-ins before opening a new tab. Only open projects you trust. They can load plug-ins.");
        let mut selected = None;
        if let Some(projects) = &self.cloud.projects {
            if projects.is_empty() {
                ui.label("No cloud copies yet.");
            }
            for (id, name, date, bytes) in projects.iter().filter_map(copy) {
                use crate::kit::controls::button_named;
                ui.push_id(id, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(16.), egui::Sense::hover());
                        crate::kit::widgets::cloud_icon(ui.painter(), rect, ui.visuals().text_color());
                        ui.add(egui::Label::new(name).truncate());
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{date} · {}", size(bytes)));
                        if button_named(ui, "Open", &format!("Open {name} from {date} in a new tab")).clicked() {
                            selected = Some((id.to_owned(), true));
                        }
                        if button_named(ui, "Download", &format!("Download {name} from {date}")).clicked() {
                            selected = Some((id.to_owned(), false));
                        }
                        if id.len() == 24
                            && id.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                            && button_named(ui, "Delete…", &format!("Delete {name} from {date}")).clicked()
                        {
                            self.cloud.deleting = Some(id.to_owned());
                        }
                    });
                });
            }
        }
        if let Some((id, open)) = selected {
            self.restore(&id, open);
        }
        None
    }
}

#[cfg(test)]
#[path = "cloud_tests.rs"]
mod tests;
