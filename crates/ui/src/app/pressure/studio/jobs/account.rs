// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Background reads never occupy the submission queue or replace an in-progress form.
use super::*;
use std::time::Instant;

#[derive(Default)]
pub(super) struct SyncState {
    pub(super) checked: Option<Instant>,
    pub(super) pending: Option<Worker>,
    pub(super) problem: Option<String>,
    pub(super) split: Option<(Value, Instant, u8)>,
    drop_area: Option<(u64, egui::Rect)>,
}

pub(super) fn price(account: &Value, request: &Value) -> Option<String> {
    if request["provider"] != "suno" {
        return None;
    }
    let key = match request["operation"].as_str()? {
        "split" => match request["suno"]["mode"].as_str()? {
            "two" => "two_stem_split",
            "twelve" => "twelve_stem_split",
            _ => return None,
        },
        "sounds" => "sound",
        _ => return None,
    };
    let rate = &account["costs"][key];
    let mut cost = rate["default_cost"].as_u64()?;
    for item in rate["model_specific_costs"].as_array()? {
        let model = request["suno"]["model"].as_str()?;
        if item["model"].as_str()? == model {
            cost = item["cost"].as_u64()?;
            break;
        }
    }
    if key == "sound" {
        let total = cost.checked_mul(2)?;
        return Some(format!("{total} Suno credits for two sounds ({cost} each) at last check."));
    }
    Some(format!("{cost} Suno credits at last check."))
}

impl Studio {
    pub(in crate::app) fn upload_header(&mut self, ui: &mut Ui, rect: egui::Rect) -> bool {
        self.jobs.sync.drop_area = Some((ui.ctx().cumulative_frame_nr(), rect));
        let enabled = !self.upload_locked();
        button_if(ui, "Browse audio…", enabled)
            .on_hover_text("Choose or drop one WAV or MP3 on Create to review a Suno upload. Nothing is sent until you confirm and submit.")
            .on_disabled_hover_text("Finish the current operation first").clicked()
    }

    pub(in crate::app) fn upload_contains(&self, ui: &Ui, pos: egui::Pos2) -> bool {
        self.jobs
            .sync
            .drop_area
            .is_some_and(|(frame, rect)| frame == ui.ctx().cumulative_frame_nr() && rect.contains(pos))
    }

    fn upload_locked(&self) -> bool {
        self.pending.is_some()
            || self.jobs.busy()
            || self.take_preview
            || self.destination.is_none()
            || self.jobs.current.as_ref().is_some_and(|j| matches!(j["state"].as_str(), Some("running" | "unknown")))
    }

    pub(in crate::app) fn stage_upload(&mut self, files: &[PathBuf]) {
        if self.upload_locked() {
            self.status = "Select a project and finish the current operation before choosing audio.".into();
            return;
        }
        let [file] = files else {
            self.status = "Drop one local WAV or MP3 file.".into();
            return;
        };
        let Some(path) = file.to_str().filter(|_| {
            file.is_absolute()
                && file
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("wav") || ext.eq_ignore_ascii_case("mp3"))
        }) else {
            self.status = "Choose a local WAV or MP3 file.".into();
            return;
        };
        self.invalidate_job();
        self.jobs.suno = true;
        self.jobs.editor.set_upload_file(path);
        self.status = "Audio selected locally. Review the file before uploading.".into();
    }

    pub(super) fn poll_account(&mut self, ctx: &egui::Context) {
        let Some((_, rx)) = &self.jobs.sync.pending else { return };
        let result = match rx.try_recv() {
            Ok(Ok(v)) => v,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(180));
                return;
            }
            _ => json!({"ok":false,"code":"worker_interrupted"}),
        };
        self.jobs.sync.pending = None;
        self.jobs.sync.checked = Some(Instant::now());
        self.observe_connection("suno_status", &result);
        if result["ok"] == true {
            self.jobs.account = result;
            self.jobs.sync.problem = None;
        } else {
            self.jobs.sync.problem =
                Some(result["message"].as_str().unwrap_or("Suno unavailable. Check connection.").into());
        }
    }

    pub(super) fn refresh_suno(&mut self, ui: &Ui) {
        if !self.jobs.suno || self.destination.is_none() || self.take_preview {
            return;
        }
        if self.jobs.sync.pending.is_none()
            && !self.jobs.busy()
            && self.jobs.sync.checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(300))
            && !cfg!(test)
        {
            self.jobs.sync.checked = Some(Instant::now());
            match Jobs::worker(json!({"op":"suno_status"})) {
                Ok(worker) => {
                    self.jobs.sync.pending = Some(worker);
                    ui.ctx().request_repaint();
                }
                Err(e) => self.jobs.sync.problem = Some(e),
            }
        }
        let Some((id, due, attempt)) = self.jobs.sync.split.take() else { return };
        let Some(j) = self.jobs.current.as_ref().filter(|j| j["id"] == id) else { return };
        if self.jobs.browse.is_some() || Instant::now() < due {
            ui.ctx()
                .request_repaint_after(due.saturating_duration_since(Instant::now()).max(Duration::from_millis(250)));
            self.jobs.sync.split = Some((id, due, attempt));
            return;
        }
        let request = json!({"action":"stems","audio_id":j["audio_id"],"group_id":j["group_id"]});
        if attempt > 0 && self.jobs.result["status"] != "pending" {
            return;
        }
        self.jobs.reveal = Some("suno");
        self.job_action(ui, "studio.generationLibrary", request);
        if attempt < 5 {
            ui.ctx().request_repaint_after(Duration::from_secs(10));
            self.jobs.sync.split = Some((id, Instant::now() + Duration::from_secs(10), attempt + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_use_only_the_matching_operation_and_model() {
        let account = json!({"costs":{
            "two_stem_split":{"default_cost":10,"model_specific_costs":[]},
            "twelve_stem_split":{"default_cost":50,"model_specific_costs":[]},
            "sound":{"default_cost":1,"model_specific_costs":[{"model":"test","cost":3}]}
        }});
        let mut p = json!({"provider":"suno","operation":"split","suno":{"mode":"two"}});
        assert_eq!(price(&account, &p).unwrap(), "10 Suno credits at last check.");
        p["suno"]["mode"] = json!("twelve");
        assert_eq!(price(&account, &p).unwrap(), "50 Suno credits at last check.");
        p["operation"] = json!("sounds");
        p["suno"]["model"] = json!("test");
        assert_eq!(price(&account, &p).unwrap(), "6 Suno credits for two sounds (3 each) at last check.");
        p["operation"] = json!("create");
        assert!(price(&account, &p).is_none());
        assert!(price(&Value::Null, &p).is_none());
    }

    #[test]
    fn choosing_audio_stages_only_one_file_and_revokes_review() {
        let mut studio = Studio::default();
        studio.set_destination(Some((1, 1)), "Test");
        let file = std::env::temp_dir().join("input.WAV");
        studio.jobs.current = Some(json!({"state":"confirmed"}));
        studio.confirmed = true;
        studio.stage_upload(&[file.clone(), file.clone()]);
        assert!(studio.confirmed);
        studio.stage_upload(&[file.with_extension("exe")]);
        assert!(studio.confirmed);
        studio.stage_upload(std::slice::from_ref(&file));
        let request = studio.editor_request();
        assert_eq!(request["operation"], "upload");
        assert_eq!(request["upload_path"], json!(file));
        assert!(!studio.confirmed && studio.jobs.current.is_none() && !studio.jobs.busy());
        studio.jobs.current = Some(json!({"state":"running"}));
        studio.stage_upload(&[file.with_extension("mp3")]);
        assert_eq!(request, studio.editor_request());
    }

    #[test]
    fn account_read_does_not_replace_a_draft_and_failed_refresh_clears_balances() {
        let mut studio = Studio::default();
        let ctx = egui::Context::default();
        let draft = json!({"state":"draft","provider":"suno"});
        studio.jobs.current = Some(draft.clone());
        for ok in [true, false] {
            let (tx, rx) = channel();
            studio.jobs.sync.pending = Some(("suno_status".into(), rx));
            tx.send(Ok(json!({"ok":ok,"credits":3}))).unwrap();
            studio.poll_account(&ctx);
            assert_eq!(studio.jobs.account.is_object(), ok);
            assert_eq!(studio.jobs.current.as_ref(), Some(&draft));
            assert!(studio.jobs.sync.pending.is_none());
        }
    }

    #[test]
    fn split_receipt_only_schedules_a_read_and_pending_is_not_a_submission_error() {
        let mut s = Studio::default();
        s.jobs.current = Some(json!({"id":"test","state":"running","audio_id":"source"}));
        s.finish_job(
            "generation_submit",
            json!({"ok":true,"provider":"suno","state":"submitted","group_id":"group","id":"test"}),
        )
        .unwrap();
        assert!(s.jobs.sync.split.is_some());
        s.finish_job("suno_stems", json!({"ok":false,"status":"pending","songs":[]})).unwrap();
        assert_eq!(s.jobs.result["status"], "pending");
        s.finish_job("suno_stems", json!({"ok":true,"status":"complete","songs":[]})).unwrap();
        assert!(s.jobs.sync.split.is_none());
        assert!(!s.jobs.busy());
    }
}
