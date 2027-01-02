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
    pub(super) fn upload_locked(&self) -> bool {
        self.pending.is_some()
            || self.jobs.busy()
            || self.take_preview
            || self.destination.is_none()
            || self.jobs.current.as_ref().is_some_and(|j| matches!(j["state"].as_str(), Some("running" | "unknown")))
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
