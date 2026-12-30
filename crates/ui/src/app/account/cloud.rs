// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Cloud copies are separate from Save. Only the worker handles credentials and files.
use super::*;
mod arrange;
mod mixes;

#[derive(Default)]
pub(super) struct Cloud {
    mixes: mixes::Mixes,
    projects: Option<Vec<Value>>,
    review: Option<(ProjectId, PathBuf)>,
    downloaded: Option<PathBuf>,
}

fn native(path: &Path) -> bool {
    path.is_absolute()
        && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("suhina"))
        && path.to_str().is_some()
}

pub(super) fn saved_project(id: ProjectId, session: &Session) -> Option<(ProjectId, &Path)> {
    let path = session.source()?;
    (native(path) && !session.has_unsaved_changes()).then_some((id, path))
}

impl Cloud {
    pub(super) fn apply(&mut self, reply: &Value, message: &mut &'static str) -> bool {
        if self.mixes.apply(reply, message) {
            return true;
        }
        *message = match reply["state"].as_str() {
            Some("cloud_list") => {
                self.projects = reply["projects"].as_array().cloned();
                if self.projects.is_some() { "" } else { "Could not read the project list." }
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
                Some("quota") => "Cloud storage is full. Local saving is still available.",
                Some("external_media") => "Choose File → Collect and save to include external audio first.",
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

    pub(super) fn cloud_panel(&mut self, ui: &mut egui::Ui, source: Option<(ProjectId, &Path)>) -> Option<PathBuf> {
        ui.separator();
        ui.strong("Current project");
        ui.small("Cloud copies back up a desktop project. Use Web mixes to edit audio in the browser.");
        let reviewed = self.cloud.reviewed(source);
        if let Some((id, path)) = source {
            ui.label(path.file_name().unwrap_or_default().to_string_lossy().as_ref())
                .on_hover_text(path.display().to_string());
            if reviewed {
                ui.label("Upload the saved project, including plug-in state and linked WAV, MP3 and FLAC audio in its folder (256 MiB total). Each upload creates a separate server copy. No end-to-end encryption or deletion from this panel. Use File → Collect and save first for external audio.");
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
            } else if button(ui, "Save a cloud copy…").clicked() {
                self.cloud.review = Some((id, path.to_owned()));
            }
        } else {
            ui.label("Save your project locally as a .suhina file before uploading a copy.");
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
        let mut selected = None;
        if let Some(projects) = &self.cloud.projects {
            if projects.is_empty() {
                ui.label("No cloud copies yet.");
            }
            for project in projects {
                let (Some(id), Some(name), Some(bytes), Some(date)) = (
                    project["id"].as_str(),
                    project["name"].as_str(),
                    project["bytes"].as_u64(),
                    project["createdAt"].as_str(),
                ) else {
                    continue;
                };
                ui.push_id(id, |ui| {
                    ui.label(name);
                    ui.horizontal_wrapped(|ui| {
                        let date = date.split('.').next().unwrap_or(date).trim_end_matches('Z').replace('T', " ");
                        ui.label(format!("{date} UTC · {} KiB", bytes.div_ceil(1024)));
                        if crate::kit::controls::button_named(
                            ui,
                            "Download",
                            &format!("Download {name} from {date} UTC"),
                        )
                        .clicked()
                        {
                            selected = Some((id.to_owned(), project["sha256"].clone(), bytes));
                        }
                    });
                });
            }
        }
        if let Some((id, hash, bytes)) = selected {
            let mut request = self.cloud_request("cloud_restore");
            request["id"] = json!(id);
            request["sha256"] = hash;
            request["bytes"] = json!(bytes);
            self.cloud.downloaded = None;
            self.send(request, "Downloading a new local copy…");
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
        account.apply(json!({"state":"signed_in","email":"test@example.invalid"}));
        assert_eq!(
            account.cloud_request("cloud_list"),
            json!({"op":"account","action":"cloud_list","email":"test@example.invalid"})
        );
        account.apply(json!({"state":"cloud_list","projects":[{"id":"one"}]}));
        assert_eq!(account.cloud.projects.as_ref().unwrap().len(), 1);
        account.apply(json!({"error":"changed_account"}));
        assert!(account.cloud.projects.is_none() && account.email.is_empty() && !account.session);
    }

    #[test]
    fn download_is_never_automatically_opened() {
        let mut app = App::new();
        for file in ["relative.suhina", "wrong.zip"] {
            app.account.apply(json!({"state":"cloud_restored","path":file}));
            assert!(app.account.cloud.downloaded.is_none());
        }
        let path = std::env::temp_dir().join("fixture.suhina");
        app.account.apply(json!({"state":"cloud_restored","path":path}));
        assert_eq!(app.account.cloud.downloaded, Some(path.clone()));
        assert!(app.open_request.is_none());

        use egui_kittest::{Harness, kittest::Queryable};
        for width in [360., 960.] {
            let mut app = App::new();
            app.account.open = true;
            app.account.apply(json!({"state":"signed_in","email":"test@example.invalid"}));
            app.account.apply(json!({"state":"cloud_restored","path":path}));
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
}
