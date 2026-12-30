// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Cloud copies are separate from Save. Only the worker handles credentials and files.
use super::*;
use crate::app::start_panel::CloudRow;
mod arrange;
mod mixes;

#[derive(Default)]
pub(super) struct Cloud {
    mixes: mixes::Mixes,
    projects: Option<Vec<Value>>,
    /// The storage limits, when the service gives them.
    quota: Value,
    deleting: Option<String>,
    review: Option<(ProjectId, PathBuf)>,
    downloaded: Option<PathBuf>,
    /// The last upload was refused for audio outside the project's folder.
    collect: bool,
}

/// The most a copy's file format holds, whatever an account allows.
const COPY_LIMIT: u64 = 256 * 1024 * 1024;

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

impl Cloud {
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
                "Cloud copy saved. Refresh to see it in your list."
            }
            Some("cloud_restored") => {
                self.downloaded = reply["path"].as_str().map(PathBuf::from).filter(|p| native(p));
                if self.downloaded.is_some() {
                    "Downloaded to a new local folder."
                } else {
                    "Could not locate the download."
                }
            }
            _ => match reply["error"].as_str() {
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
        self.cloud.downloaded = None;
        self.open_after = open;
        self.send(request, if open { "Downloading and checking…" } else { "Downloading a new local copy…" });
    }

    /// A cloud row of the start panel. A desktop copy opens once it is verified. A web mix is
    /// rebuilt first, and what that leaves out is shown in this window before it opens.
    pub(super) fn open_cloud(&mut self, key: &CloudKey) {
        match key {
            CloudKey::Copy(id) => self.restore(id, true),
            CloudKey::Mix(slot, revision) => self.arrange_mix(*slot, revision),
        }
    }

    pub(super) fn cloud_panel(&mut self, ui: &mut egui::Ui, source: Option<(ProjectId, &Path)>) -> Option<PathBuf> {
        ui.separator();
        ui.strong("Save to Cloud");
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
                ui.label("Uploads the saved project with its MIDI, device and plug-in settings, and the WAV, MP3 and FLAC audio in its folder.");
                match self.cloud.quota["maxProjectBytes"].as_u64() {
                    Some(max) => ui.label(format!("One project can be up to {}.", size(max.min(COPY_LIMIT)))),
                    None => ui.label("Size and storage limits apply."),
                };
                ui.label("Private to your account, without end-to-end encryption. Each upload is a new copy.");
                ui.label("Opens in full on desktop with the same plug-ins installed. The browser shows it read-only. For browser editing, send up to eight MP3 stems with Web mixes.");
                ui.horizontal_wrapped(|ui| {
                    if button(ui, "Upload new copy").clicked() {
                        self.cloud.review = None;
                        let mut request = self.cloud_request("cloud_save");
                        request["path"] = json!(path);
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
            ui.label("Only open projects you trust. They can load plug-ins.");
            if button(ui, "Open in new tab").clicked() {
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
        ui.small("Archived desktop projects. Open makes a new copy on this computer in a new tab. Only open projects you trust. They can load plug-ins.");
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
mod tests {
    use super::*;

    #[test]
    fn approval_cannot_follow_a_tab_change_or_unsaved_edit() {
        let path = std::env::temp_dir().join("fixture.suhina");
        let mut cloud = Cloud::default();
        for next in [None, Some((ProjectId(2), path.as_path()))] {
            cloud.review = Some((ProjectId(1), path.clone()));
            assert!(cloud.reviewed(Some((ProjectId(1), &path))));
            assert!(!cloud.reviewed(next));
            assert!(cloud.review.is_none());
        }
    }

    #[test]
    fn copies_are_bound_to_the_session_and_cleared_on_expiry() {
        let mut account = Account::default();
        account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
        assert_eq!(
            account.cloud_request("cloud_list"),
            json!({"op":"account","action":"cloud_list","email":"test@example.invalid"})
        );
        account.apply(&json!({"state":"cloud_list","projects":[{"id":"one"}]}));
        assert_eq!(account.cloud.projects.as_ref().unwrap().len(), 1);
        account.apply(&json!({"error":"changed_account"}));
        assert!(account.cloud.projects.is_none() && account.email.is_empty() && !account.session);
    }

    #[test]
    fn download_is_never_automatically_opened() {
        let mut app = App::new();
        for file in ["relative.suhina", "wrong.zip"] {
            app.account.apply(&json!({"state":"cloud_restored","path":file}));
            assert!(app.account.cloud.downloaded.is_none());
        }
        let path = std::env::temp_dir().join("fixture.suhina");
        app.account.apply(&json!({"state":"cloud_restored","path":path}));
        assert_eq!(app.account.cloud.downloaded, Some(path.clone()));
        assert!(app.open_request.is_none());

        use egui_kittest::{Harness, kittest::Queryable};
        for width in [360., 960.] {
            let mut app = App::new();
            app.account.open = true;
            app.account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
            app.account.apply(&json!({"state":"cloud_restored","path":path}));
            let mut h = Harness::builder().allow_missing_glyphs().with_size((width, 600.)).build_ui_state(
                |ui, app: &mut App| {
                    let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                    app.draw_account(ui.ctx());
                },
                app,
            );
            crate::kit::theme::install(&h.ctx);
            h.run();
            assert!(h.state().open_request.is_none());
            h.get_by_label("Open in new tab").click();
            h.run();
            assert!(matches!(&h.state().open_request,Some((file,OpenAs::NewTab)) if file == &path));
            assert!(!h.state().account.open);
        }
    }

    #[test]
    fn a_quota_is_optional_and_a_missing_number_is_never_called_unlimited() {
        let list = |quota: Value| {
            let mut cloud = Cloud::default();
            cloud.apply(&json!({"state":"cloud_list","projects":[{"id":"one"}],"quota":quota}), &mut "");
            cloud
        };
        assert_eq!(list(Value::Null).usage(), None);
        assert!(!list(Value::Null).full());
        for (quota, words, full) in [
            (json!({}), "1 copy", false),
            (json!({"maxCopies":1}), "1 of 1 copies", true),
            (json!({"usedBytes":2048}), "1 copy · 2 KiB used", false),
            (json!({"tier":"pro","usedBytes":1048576,"maxBytes":1048576}), "Pro · 1 copy · 1 MiB of 1 MiB used", true),
            (
                json!({"maxCopies":2,"usedBytes":0,"maxBytes":1610612736u64,"pendingCount":1,"pendingBytes":1024}),
                "1 of 2 copies · 0 KiB of 1.5 GiB used · 1 unfinished (1 KiB held)",
                true,
            ),
            (json!({"maxCopies":"many","usedBytes":-1,"tier":""}), "1 copy", false),
        ] {
            let cloud = list(quota.clone());
            assert_eq!(cloud.usage().as_deref(), Some(words), "{quota}");
            assert_eq!(cloud.full(), full, "{quota}");
        }
    }

    #[test]
    fn both_project_extensions_can_be_copied_and_restored() {
        for (name, ok) in
            [("a.p1proj", true), ("a.suhina", true), ("a.P1PROJ", true), ("a.p1copy", false), ("a", false)]
        {
            assert_eq!(native(&std::env::temp_dir().join(name)), ok, "{name}");
        }
    }

    #[test]
    fn deleting_is_separate_from_download_and_bound_to_the_signed_in_list() {
        use egui_kittest::{Harness, kittest::Queryable};
        let id = "1234567890abcdef12345678";
        let list = json!({"state":"cloud_list","quota":{"maxCopies":1},"projects":[
            {"id":id,"name":"Demo","createdAt":"2026-01-01T00:00:00Z","bytes":12,"sha256":"hash"}
        ]});
        let mut account = Account::default();
        account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
        account.apply(&list);
        assert!(account.cloud.full());
        let mut h = Harness::builder().allow_missing_glyphs().with_size((390., 850.)).build_ui_state(
            |ui, state: &mut Account| {
                let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                let _ = state.cloud_panel(ui, None);
            },
            account,
        );
        crate::kit::theme::install(&h.ctx);
        let delete = "Delete Demo from 2026-01-01 00:00:00 UTC";
        h.run();
        for action in ["Cancel", "Download first", "Delete permanently"] {
            h.get_by_label(delete).click();
            h.run();
            assert!(h.state().wire.is_none());
            h.get_by_label(action).click();
            h.run();
            if action == "Cancel" {
                assert!(h.state().wire.is_none());
                continue;
            }
            let (request, _) = h.state_mut().wire.take().unwrap();
            assert_eq!(request["email"], "test@example.invalid");
            assert_eq!(request["id"], id);
            if action == "Download first" {
                assert_eq!(request["action"], "cloud_restore");
                assert!(!h.state().open_after);
                h.state_mut().pending = None;
            } else {
                assert_eq!(request["action"], "cloud_delete");
                assert_eq!(request["confirmed"], true);
                assert!(h.state().cloud.projects.is_none());
            }
        }
        let account = h.state_mut();
        account.apply(&json!({"state":"cloud_deleted","projects":[],"quota":{"maxCopies":1}}));
        assert!(!account.cloud.full());
        account.apply(&list);
        account.cloud.deleting = Some(id.into());
        account.apply(&json!({"state":"signed_in","email":"other@example.invalid"}));
        assert!(account.cloud.deleting.is_none());
        assert!(account.cloud.projects.is_none());
    }
}
