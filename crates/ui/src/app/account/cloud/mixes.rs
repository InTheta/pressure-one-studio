// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[derive(Default)]
pub(super) struct Mixes {
    path: String,
    title: String,
    ready: Option<(String, u64, u64)>,
    rows: Option<Vec<Value>>,
    downloaded: Option<PathBuf>,
    arranged: Option<arrange::Arranged>,
    open: bool,
}

impl Mixes {
    pub(super) fn apply(&mut self, reply: &Value, message: &mut &'static str) -> bool {
        *message = match reply["state"].as_str() {
            Some("mix_ready") => {
                self.ready = reply["hash"]
                    .as_str()
                    .zip(reply["seconds"].as_u64())
                    .zip(reply["bytes"].as_u64())
                    .map(|((hash, seconds), bytes)| (hash.to_owned(), seconds, bytes));
                "Review the destination before uploading."
            }
            Some("mix_list") => {
                self.rows = reply["mixes"].as_array().cloned();
                ""
            }
            Some("mix_saved") => {
                self.rows = None;
                "Mix saved. Open the web studio or refresh your mixes."
            }
            Some("mix_downloaded") => {
                self.downloaded = reply["path"].as_str().map(PathBuf::from).filter(|p| p.is_absolute());
                "Original audio saved. Drag the file into your project to use it."
            }
            Some("mix_arranged") => {
                self.arranged = arrange::write(reply);
                if self.arranged.is_some() {
                    "Project created in a new local folder. Review it below, then open it."
                } else {
                    "Could not rebuild this mix. Its original audio is in Music/Pressure/Cloud mixes."
                }
            }
            _ => match reply["error"].as_str() {
                Some("mix_changed") => "Audio changed. Review the MP3 again.",
                Some("mix_quota") => "All eight web mix slots are full. Manage them in the web studio.",
                Some("mix_missing") => "Mix unavailable or changed. Refresh your mixes.",
                Some("mix_unsupported") => {
                    "This mix has content that can’t be brought into Arrange yet. Download its original tracks instead."
                }
                Some("mix_limit") => {
                    "Choose a shorter export or a lower MP3 bitrate. Limits are 10 MiB and 360 seconds."
                }
                Some("mix_invalid") => "Check the title and MP3 file. Export at 44.1 or 48 kHz.",
                Some("mix_offline") => "Could not confirm the transfer. Refresh your mixes before retrying.",
                _ => return false,
            },
        };
        true
    }
}

impl Account {
    /// Returns a project to open once the user has seen what it leaves out and asks for it.
    pub(super) fn web_mixes(&mut self, ui: &mut egui::Ui) -> Option<PathBuf> {
        let mixes = &mut self.cloud.mixes;
        if button(ui, if mixes.open { "Hide web mixes" } else { "Web mixes…" }).clicked() {
            mixes.open = !mixes.open;
            mixes.ready = None;
        }
        if !mixes.open {
            return None;
        }
        let mut open = None;
        ui.label("Use File → Export to make an MP3. We suggest 192 kbps. Up to 10 MiB and 360 seconds including encoder padding.");
        let mut request = None;
        if let Some((hash, seconds, bytes)) = &mixes.ready {
            ui.label(&mixes.path);
            ui.label(format!("{} · {seconds} s · {} KiB", mixes.title, bytes.div_ceil(1024)));
            ui.label(format!("Create a private web mix for {} at mobile.pressureone.app. Only this title and the MP3 audio are uploaded. No end-to-end encryption.", self.email));
            if button(ui, "Upload as new web mix").clicked() {
                request = Some((
                    json!({"action":"mix_save","name":mixes.title,"path":mixes.path,"hash":hash}),
                    "Uploading MP3…",
                ));
            }
            if button(ui, "Cancel upload").clicked() || request.is_some() {
                mixes.ready = None;
            }
        } else {
            if let Some(last) = &self.last_mp3
                && button(ui, "Use last MP3 export").clicked()
            {
                mixes.path = last.display().to_string();
            }
            let label = ui.label("Exported MP3 path");
            text_input(ui, egui::TextEdit::singleline(&mut mixes.path)).labelled_by(label.id);
            let label = ui.label("Web mix title");
            text_input(ui, egui::TextEdit::singleline(&mut mixes.title).char_limit(80)).labelled_by(label.id);
            if button(ui, "Review MP3…").clicked() {
                mixes.path = mixes.path.trim().trim_matches('"').to_string();
                mixes.title = mixes.title.trim().to_string();
                if mixes.title.is_empty()
                    || mixes.title.contains(['/', '\\'])
                    || mixes.title.encode_utf16().count() > 80
                {
                    self.message = "Enter a title of up to 80 characters without path separators.";
                } else {
                    request = Some((json!({"action":"mix_preview","path":mixes.path}), "Checking MP3 locally…"));
                }
            }
            if button(ui, "Refresh web mixes").clicked() {
                request = Some((json!({"action":"mix_list"}), "Loading web mixes…"));
            }
            if let Some(rows) = &mixes.rows {
                ui.label(if rows.is_empty() {
                    "No web mixes yet."
                } else {
                    "Bring a mix into Arrange as a new project with its clips, levels, mutes and solos, but no effects. Download original gives one track without web edits."
                });
                for row in rows {
                    let (Some(name), Some(tracks)) = (row["name"].as_str(), row["tracks"].as_array()) else { continue };
                    ui.label(name);
                    let label = format!("Bring {name} into Arrange");
                    if crate::kit::controls::button_named(ui, "Bring mix into Arrange", &label).clicked() {
                        mixes.arranged = None;
                        request = Some((
                            json!({"action":"mix_download","arrange":true,"slot":row["slot"],"revision":row["revision"]}),
                            "Downloading the mix into a new project…",
                        ));
                    }
                    for (index, track) in tracks.iter().enumerate() {
                        let Some(title) = track["name"].as_str() else { continue };
                        let label = format!("Download {title} from {name}, track {}", index + 1);
                        ui.label(title);
                        if crate::kit::controls::button_named(ui, "Download original", &label).clicked() {
                            request = Some((
                                json!({"action":"mix_download","slot":row["slot"],"revision":row["revision"],"track":index}),
                                "Downloading original audio…",
                            ));
                        }
                    }
                }
            }
            if let Some(arranged) = &mixes.arranged {
                ui.label(arranged.path.display().to_string());
                for note in &arranged.notes {
                    ui.label(*note);
                }
                if button(ui, "Open mix in new tab").clicked() {
                    open = mixes.arranged.take().map(|a| a.path);
                }
            }
            if let Some(path) = &mixes.downloaded {
                ui.label(path.display().to_string());
                if button(ui, "Copy audio path").clicked() {
                    ui.ctx().copy_text(path.display().to_string());
                }
            }
        }
        if let Some((mut request, message)) = request {
            request["op"] = json!("account");
            request["email"] = json!(self.email);
            self.send(request, message);
        }
        ui.separator();
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn exported_audio_requires_review_and_approval_is_cleared_on_cancel_or_session_change() {
        let path = std::env::temp_dir().join("fixture.mp3");
        let mut account = Account::default();
        account.note_export(path.to_str().unwrap());
        assert!(account.pending.is_none());
        account.apply(json!({"state":"signed_in","email":"test@example.invalid"}));
        let mut h = Harness::builder().allow_missing_glyphs().with_size((360., 640.)).build_ui_state(
            |ui, account: &mut Account| {
                let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                let _ = account.web_mixes(ui);
            },
            account,
        );
        crate::kit::theme::install(&h.ctx);
        h.run();
        h.get_by_label("Web mixes…").click();
        h.run();
        h.get_by_label("Use last MP3 export").click();
        h.run();
        assert_eq!(h.state().cloud.mixes.path, path.display().to_string());
        assert!(h.state().pending.is_none());
        let preview = json!({"state":"mix_ready","hash":"fixture","seconds":8,"bytes":100});
        h.state_mut().cloud.mixes.title = "Synthetic".into();
        h.state_mut().apply(preview.clone());
        h.run();
        h.get_by_label("Upload as new web mix");
        h.get_by_label("Cancel upload").click();
        h.run();
        assert!(h.state().cloud.mixes.ready.is_none() && h.state().pending.is_none());
        h.state_mut().apply(preview);
        h.state_mut().apply(json!({"error":"changed_account"}));
        assert!(h.state().cloud.mixes.ready.is_none() && h.state().cloud.mixes.rows.is_none());
    }

    #[test]
    fn a_web_mix_is_brought_in_on_request_and_opened_only_after_its_notes() {
        let path = std::env::temp_dir().join("Web mix - Song.suhina");
        for width in [360., 960.] {
            let mut app = App::new();
            app.account.open = true;
            app.account.apply(json!({"state":"signed_in","email":"test@example.invalid"}));
            app.account.cloud.mixes.open = true;
            app.account.apply(json!({"state":"mix_list","mixes":[
                {"name":"Song","slot":0,"revision":"fixture","tracks":[{"name":"Drums"}]}]}));
            // A reply that names no usable folder opens nothing.
            app.account.apply(json!({"state":"mix_arranged","folder":"relative","mix":{}}));
            assert!(app.account.cloud.mixes.arranged.is_none());
            app.account.cloud.mixes.arranged =
                Some(arrange::Arranged { path: path.clone(), notes: vec!["Not included: master effects."] });
            let mut h = Harness::builder().allow_missing_glyphs().with_size((width, 900.)).build_ui_state(
                |ui, app: &mut App| {
                    let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                    app.draw_account(ui.ctx());
                },
                app,
            );
            crate::kit::theme::install(&h.ctx);
            h.run();
            h.get_by_label("Bring Song into Arrange");
            h.get_by_label("Not included: master effects.");
            assert!(h.state().open_request.is_none() && h.state().account.pending.is_none());
            h.get_by_label("Open mix in new tab").click();
            h.run();
            assert!(matches!(&h.state().open_request, Some((file, OpenAs::NewTab)) if file == &path));
        }
    }
}
