// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[derive(Default)]
pub(super) struct Mixes {
    pick: bool,
    path: String,
    title: String,
    ready: Option<(String, u64, u64)>,
    rows: Option<Vec<Value>>,
    originals: Option<u64>,
    downloaded: Option<PathBuf>,
    arranged: Option<arrange::Arranged>,
    open: bool,
}

impl App {
    /// The desktop shell owns the native multi-file chooser.
    pub fn take_web_mix_picker(&mut self) -> bool {
        let requested = std::mem::take(&mut self.account.cloud.mixes.pick);
        requested && self.account.open && self.account.session && self.account.cloud.mixes.open
    }

    /// Stage a local selection. Review and upload remain separate user actions.
    pub fn stage_web_mix_files(&mut self, paths: Vec<PathBuf>) {
        let account = &mut self.account;
        if account.open && account.session && account.cloud.mixes.open && account.pending.is_none() {
            account.message = account.cloud.mixes.select_files(&paths);
        }
    }
}

impl Mixes {
    pub(super) fn withdraw_approval(&mut self) {
        self.ready = None;
        self.pick = false;
    }

    /// The saved mixes for the start panel; none before the list was read.
    pub(super) fn rows(&self) -> Option<Vec<CloudRow>> {
        let row = |row: &Value| {
            let (name, tracks) = (row["name"].as_str()?, row["tracks"].as_array()?.len());
            let (slot, revision) = (row["slot"].as_u64().filter(|slot| *slot < 8)?, row["revision"].as_str()?);
            let tracks = if tracks == 1 { "1 track".to_owned() } else { format!("{tracks} tracks") };
            Some(CloudRow {
                key: CloudKey::Mix(slot, revision.to_owned()),
                name: name.to_owned(),
                note: format!("Web mix · slot {} · {tracks}", slot + 1),
                label: format!("Open {name}, web mix in slot {}, {tracks}", slot + 1),
            })
        };
        Some(self.rows.as_ref()?.iter().filter_map(row).collect())
    }

    fn select_files(&mut self, paths: &[PathBuf]) -> &'static str {
        self.ready = None;
        if !(1..=8).contains(&paths.len()) {
            return "Select one MP3 or up to eight MP3 stems.";
        }
        let mut lines = Vec::new();
        for path in paths {
            let Some(line) = path.to_str() else { return "Choose files with Unicode paths." };
            if !path.is_absolute()
                || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
                || line.contains(['\n', '\r', '"'])
                || lines.contains(&line)
            {
                return "Select distinct MP3 files. The previous selection is unchanged.";
            }
            lines.push(line);
        }
        self.path = lines.join("\n");
        "Files selected locally. Enter a title and review before uploading."
    }

    /// Mix and track names can repeat. Scope actions to the saved revision and announce
    /// the slot so a keyboard or screen reader user can choose the intended copy.
    fn library(&mut self, ui: &mut egui::Ui) -> Option<(Value, &'static str)> {
        use crate::kit::controls::button_named;

        let rows = self.rows.as_ref()?;
        if rows.is_empty() {
            ui.label("No web mixes yet.");
            return None;
        }
        ui.label(
            "Arrange keeps clips and mix settings. Patterns open as audio with muted MIDI notes. Show originals downloads unedited tracks.",
        );
        let mut request = None;
        for row in rows {
            let (Some(name), Some(tracks), Some(slot @ 0..=7), Some(revision)) =
                (row["name"].as_str(), row["tracks"].as_array(), row["slot"].as_u64(), row["revision"].as_str())
            else {
                continue;
            };
            ui.push_id(("web-mix", slot, revision), |ui| {
                let title = format!("Slot {} · {name}", slot + 1);
                ui.strong(&title);
                ui.horizontal_wrapped(|ui| {
                    if button_named(ui, "Bring mix into Arrange", &format!("Bring {title} into Arrange")).clicked() {
                        self.arranged = None;
                        request = Some((
                            json!({"action":"mix_download","arrange":true,"slot":slot,"revision":revision}),
                            "Downloading the mix into a new project…",
                        ));
                    }
                    let expanded = self.originals == Some(slot);
                    let action = if expanded { "Hide originals" } else { "Show originals" };
                    if button_named(ui, &format!("{action} ({})", tracks.len()), &format!("{action} for {title}"))
                        .clicked()
                    {
                        self.originals = (!expanded).then_some(slot);
                    }
                });
                if self.originals == Some(slot) {
                    for (index, track) in tracks.iter().enumerate() {
                        let Some(source) = track["name"].as_str() else { continue };
                        let label = format!("Download {source} from {title}, track {}", index + 1);
                        ui.label(format!("{}. {source}", index + 1));
                        if button_named(ui, "Download original", &label).clicked() {
                            self.downloaded = None;
                            request = Some((
                                json!({"action":"mix_download","slot":slot,"revision":revision,"track":index}),
                                "Downloading original audio…",
                            ));
                        }
                    }
                }
            });
        }
        request
    }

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
                self.originals = None;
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
    fn mix_request(&mut self, mut request: Value, message: &'static str) {
        request["op"] = json!("account");
        request["email"] = json!(self.email);
        self.send(request, message);
    }

    pub(in crate::app::account) fn list_mixes(&mut self) {
        self.mix_request(json!({"action":"mix_list"}), "Loading web mixes…");
    }

    /// Rebuilds a mix as a local project and shows this window, where its notes come before Open.
    pub(super) fn arrange_mix(&mut self, slot: u64, revision: &str) {
        if self.pending.is_some() {
            return;
        }
        self.open = true;
        self.cloud.mixes.open = true;
        self.cloud.mixes.arranged = None;
        self.mix_request(
            json!({"action":"mix_download","arrange":true,"slot":slot,"revision":revision}),
            "Downloading the mix into a new project…",
        );
    }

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
        ui.strong("Cloud Studio");
        if button(ui, "Open Cloud Studio").on_hover_text("https://mobile.pressureone.app/").clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab("https://mobile.pressureone.app/"));
        }
        ui.small("Sign in with the same email. Refresh web mixes here to bring a saved mix into a new desktop tab.");
        ui.label(
            "Choose one MP3 or up to eight stems with the same start point. Limit 10 MiB and six minutes combined.",
        );
        let mut request = None;
        if let Some((hash, seconds, bytes)) = &mixes.ready {
            ui.label(&mixes.path);
            let count = mixes.path.lines().count();
            if count > 1 {
                ui.label(format!(
                    "{count} separate tracks, starting together. Names become Stem 1 through Stem {count}."
                ));
            }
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
            if button(ui, "Choose MP3 files…").clicked() {
                mixes.pick = true;
            }
            if let Some(last) = &self.last_mp3
                && button(ui, "Use last MP3 export").clicked()
            {
                mixes.path = last.display().to_string();
            }
            let label = ui.label("MP3 paths · one per line");
            text_input(ui, egui::TextEdit::multiline(&mut mixes.path).desired_rows(2)).labelled_by(label.id);
            let label = ui.label("Web mix title");
            text_input(ui, egui::TextEdit::singleline(&mut mixes.title).char_limit(80)).labelled_by(label.id);
            if button(ui, "Review MP3…").clicked() {
                mixes.path = mixes
                    .path
                    .lines()
                    .map(|s| s.trim().trim_matches('"'))
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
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
            if let Some(download) = mixes.library(ui) {
                request = Some(download);
            }
        }
        if let Some((request, message)) = request {
            self.mix_request(request, message);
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
    fn chooser_keeps_order_and_never_reuses_approval_or_partially_replaces_a_list() {
        let mut mixes = Mixes::default();
        let a = std::env::temp_dir().join("Vocal one.MP3");
        let b = std::env::temp_dir().join("Bass.mp3");
        mixes.select_files(&[a.clone(), b.clone()]);
        let expected = format!("{}\n{}", a.display(), b.display());
        assert_eq!(mixes.path, expected);
        for invalid in [
            vec![a.clone(), a.clone()],
            vec![b.clone(); 9],
            vec![b.clone(), a.with_extension("wav")],
            vec![PathBuf::from("relative.mp3")],
        ] {
            mixes.ready = Some(("stale".into(), 1, 2));
            mixes.select_files(&invalid);
            assert!(mixes.ready.is_none());
            assert_eq!(mixes.path, expected);
        }
    }

    #[test]
    fn exported_audio_requires_review_and_approval_is_cleared_on_cancel_or_session_change() {
        let path = std::env::temp_dir().join("fixture.mp3");
        let mut account = Account::default();
        account.note_export(path.to_str().unwrap());
        assert!(account.pending.is_none());
        account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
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
        assert!(!h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::OpenUrl(_))));
        h.get_by_label("Open Cloud Studio").click();
        h.step();
        assert!(h.output().platform_output.commands.iter().any(
            |c| matches!(c, egui::OutputCommand::OpenUrl(target) if target.url == "https://mobile.pressureone.app/" && target.new_tab)
        ));
        assert!(h.state().pending.is_none());
        h.get_by_label("Use last MP3 export").click();
        h.run();
        assert_eq!(h.state().cloud.mixes.path, path.display().to_string());
        assert!(h.state().pending.is_none());
        let preview = json!({"state":"mix_ready","hash":"fixture","seconds":8,"bytes":100});
        h.state_mut().cloud.mixes.title = "Synthetic".into();
        h.state_mut().apply(&preview);
        h.run();
        h.get_by_label("Upload as new web mix");
        h.get_by_label("Cancel upload").click();
        h.run();
        assert!(h.state().cloud.mixes.ready.is_none() && h.state().pending.is_none());
        h.state_mut().apply(&preview);
        h.state_mut().apply(&json!({"error":"changed_account"}));
        assert!(h.state().cloud.mixes.ready.is_none() && h.state().cloud.mixes.rows.is_none());
    }

    #[test]
    fn repeated_titles_and_track_names_target_the_chosen_revision() {
        for width in [320., 960.] {
            let mut mixes = Mixes::default();
            let reply = json!({"state":"mix_list","mixes":[
                {"name":"Song","slot":0,"revision":"first","tracks":[{"name":"Hit"}]},
                {"name":"Song","slot":5,"revision":"second","tracks":[{"name":"Hit"},{"name":"Hit"}]}]});
            mixes.apply(&reply, &mut "");
            let mut h = Harness::builder().allow_missing_glyphs().with_size((width, 640.)).build_ui_state(
                |ui, (mixes, request): &mut (Mixes, Option<Value>)| {
                    let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                    if let Some((value, _)) = mixes.library(ui) {
                        *request = Some(value);
                    }
                },
                (mixes, None),
            );
            crate::kit::theme::install(&h.ctx);
            h.run();
            h.get_by_label("Show originals for Slot 6 · Song").click();
            h.run();
            assert!(h.state().1.is_none());
            h.get_by_label("Download Hit from Slot 6 · Song, track 2").click();
            h.run();
            assert_eq!(
                h.state_mut().1.take(),
                Some(json!({"action":"mix_download","slot":5,"revision":"second","track":1}))
            );
            h.get_by_label("Bring Slot 1 · Song into Arrange").click();
            h.run();
            assert_eq!(
                h.state_mut().1.take(),
                Some(json!({"action":"mix_download","slot":0,"revision":"first","arrange":true}))
            );
            h.state_mut().0.apply(&reply, &mut "");
            h.run();
            assert!(h.query_by_label("Download Hit from Slot 6 · Song, track 2").is_none());
        }
    }

    #[test]
    fn a_web_mix_is_brought_in_on_request_and_opened_only_after_its_notes() {
        let path = std::env::temp_dir().join("Web mix - Song.suhina");
        for width in [360., 960.] {
            let mut app = App::new();
            app.account.open = true;
            app.account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
            app.account.cloud.mixes.open = true;
            app.account.apply(&json!({"state":"mix_list","mixes":[
                {"name":"Song","slot":0,"revision":"fixture","tracks":[{"name":"Drums"}]}]}));
            // A reply that names no usable folder opens nothing.
            app.account.apply(&json!({"state":"mix_arranged","folder":"relative","mix":{}}));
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
            h.get_by_label("Bring Slot 1 · Song into Arrange");
            h.get_by_label("Not included: master effects.");
            assert!(h.state().open_request.is_none() && h.state().account.pending.is_none());
            h.get_by_label("Open mix in new tab").click();
            h.run();
            assert!(matches!(&h.state().open_request, Some((file, OpenAs::NewTab)) if file == &path));
        }
    }
}
