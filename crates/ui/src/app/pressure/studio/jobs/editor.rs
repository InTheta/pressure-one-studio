// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Editor state shared by the detail panel, Browser actions and attached clients.
use super::*;

mod influence;
mod media;
mod settings;
mod song;
mod visuals;

/// Operations on one song that is already in the account.
const SOURCED: [&str; 5] = ["cover", "extend", "split", "mashup", "full_song"];

#[derive(Default)]
pub(super) struct Editor {
    custom: bool,
    settings: Value,
    operation: String,
    source: String,
    source_name: String,
    names: BTreeMap<String, (String, String)>,
    references: String,
    visual_refs: String,
    advanced: bool,
    saved: BTreeMap<String, Editor>,
    spoken_prompt: bool,
    alternate_speech: Value,
    show_takes: bool,
}

impl Editor {
    fn switch(&mut self, operation: &str) {
        if self.operation == operation {
            return;
        }
        // Park each form locally. No hidden inputs from other operations go to review.
        let mut saved = std::mem::take(&mut self.saved);
        let mut next = saved.remove(operation).unwrap_or_else(|| {
            let mut form = Editor { operation: operation.into(), custom: !operation.is_empty(), ..Editor::default() };
            if SOURCED.contains(&operation) {
                if SOURCED.contains(&self.operation.as_str()) {
                    form.source.clone_from(&self.source);
                    form.source_name.clone_from(&self.source_name);
                } else if self.operation.is_empty() && !self.custom {
                    let mut refs = self.references.split(',').map(str::trim).filter(|s| !s.is_empty());
                    form.source = refs.next().unwrap_or_default().into();
                    form.source_name.clone_from(&self.source_name);
                    if operation == "mashup"
                        && let Some(second) = refs.next()
                    {
                        form.settings["additional_audio_id"] = json!(second);
                    }
                }
            }
            match operation {
                "extend" => form.settings["continue_at"] = json!(0.4),
                "split" => form.settings["mode"] = json!("two"),
                _ => (),
            }
            form
        });
        saved.insert(self.operation.clone(), std::mem::take(self));
        next.saved = saved;
        *self = next;
    }

    #[cfg(test)]
    pub(super) fn settings_for_test(&mut self) -> &mut Value {
        &mut self.settings
    }

    pub(super) fn set_upload_file(&mut self, path: &str) {
        self.switch("upload");
        self.source = path.into();
    }

    fn has_audio_source(&self) -> bool {
        if self.operation.is_empty() {
            // Suno compares a new song with its voice. Reference songs do not take this control.
            self.settings["voice_id"].as_str().is_some_and(|id| !id.trim().is_empty())
        } else {
            matches!(self.operation.as_str(), "extend" | "cover" | "mashup") && !self.source.trim().is_empty()
        }
    }

    /// Whether `key` stays in the form but not in the request, because the mode does not take it.
    fn parked(&self, key: &str) -> bool {
        let v = &self.settings;
        let create = self.operation.is_empty();
        let unsung = matches!(self.operation.as_str(), "" | "extend") && v["instrumental"] == true;
        match key {
            "description" | "reference_audio_ids" | "midi_upload_id" => create && self.custom,
            "style" | "title" | "negative_style" => create && !self.custom,
            "lyrics" => create && !self.custom || unsung,
            // Suno refuses Max mode for a description alone.
            "max_mode" => create && (!self.custom || !v["style"].is_string() && (unsung || !v["lyrics"].is_string())),
            "duration_guidance" | "duration_strict" => !v["duration"].is_number(),
            _ => false,
        }
    }

    fn request(&self) -> Value {
        let mut settings = if self.settings.is_object() { self.settings.clone() } else { json!({}) };
        let mut request = json!({"provider":"suno","mode":if self.custom{"custom"}else{"simple"}});
        if !self.operation.is_empty() {
            request["operation"] = json!(self.operation);
            match self.operation.as_str() {
                "upload" => request["upload_path"] = json!(self.source),
                "speech" | "image" | "video" | "sounds" => (),
                _ => request["audio_id"] = json!(self.source),
            }
        } else if !self.custom {
            let ids: Vec<_> = self.references.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            if !ids.is_empty() {
                settings["reference_audio_ids"] = json!(ids);
            }
        }
        // Project the active form without erasing values parked by a mode change.
        // Review, save and submit must agree even when the options card is folded.
        if let Some(o) = settings.as_object_mut() {
            o.retain(|key, _| !self.parked(key));
            if !self.has_audio_source()
                && let Some(controls) = o.get_mut("controls").and_then(Value::as_object_mut)
            {
                controls.remove("audio_influence");
                if controls.is_empty() {
                    o.remove("controls");
                }
            }
        }
        request["suno"] = settings;
        request
    }
}

impl Studio {
    pub(super) fn review_names(&self) -> Value {
        let e = &self.jobs.editor;
        let mut names = json!({});
        if self.jobs.suno {
            if !e.source_name.is_empty() && (!e.operation.is_empty() || !e.custom) {
                let field = match e.operation.as_str() {
                    "" => "reference_audio_ids",
                    "video" => "song_id",
                    _ => "audio_id",
                };
                if field != "song_id" {
                    names[field] = json!(e.source_name);
                }
            }
            for (key, (id, name)) in &e.names {
                if e.settings[key.as_str()] == id.as_str() && !name.is_empty() {
                    names[key.as_str()] = json!(name);
                }
            }
        }
        names
    }

    pub(super) fn uploading(&self) -> bool {
        self.jobs.suno && self.jobs.editor.operation == "upload"
    }

    pub(super) fn editor_request(&self) -> Value {
        if self.jobs.suno { self.jobs.editor.request() } else { json!({"provider":"lyria","prompt":self.prompt}) }
    }
    pub(super) fn matches_editor(&self, j: &Value) -> bool {
        if j["paid"] == false && !j["suno"].is_object() {
            return true;
        }
        if j["suno"].is_object() {
            let request = self.editor_request();
            return ["suno", "provider", "audio_id", "upload_path", "operation", "mode"]
                .iter()
                .all(|&key| j[key] == request[key]);
        }
        let Some(prompt) = j["prompt"].as_str().filter(|s| !s.trim().is_empty()) else { return false };
        if self.jobs.suno {
            j["provider"] == "suno" && self.jobs.editor.request()["suno"] == json!({"description":prompt})
        } else {
            j["provider"] == "lyria" && prompt == self.prompt
        }
    }

    pub(super) fn edit_draft(&mut self, p: &Value, preset: bool) -> Result<(), String> {
        match p["provider"].as_str() {
            Some("lyria") => {
                if !preset {
                    self.prompt = p["prompt"].as_str().ok_or("Expected a Lyria prompt")?.into();
                }
                self.jobs.suno = false;
            }
            Some("suno") => {
                let previous = &self.jobs.editor;
                let mut settings = if p["suno"].is_object() {
                    if p["prompt"].is_string() {
                        return Err("Use either a prompt or Suno settings".into());
                    }
                    p["suno"].clone()
                } else {
                    json!({"description":p["prompt"].as_str().ok_or("Expected Suno settings")?})
                };
                let operation = p["operation"].as_str().filter(|op| *op != "create").unwrap_or_default();
                if !matches!(operation, "" | "upload" | "speech" | "image" | "video" | "sounds")
                    && !SOURCED.contains(&operation)
                {
                    return Err("Unknown Suno operation".into());
                }
                if operation.is_empty() && p["audio_id"].is_string() {
                    return Err("Use reference_audio_ids for Create".into());
                }
                if !operation.is_empty() && settings.get("reference_audio_ids").is_some() {
                    return Err("References are only available in Simple mode".into());
                }
                if matches!(operation, "upload" | "speech" | "image" | "video" | "sounds") && p["audio_id"].is_string()
                {
                    return Err("Unexpected audio ID for this operation".into());
                }
                if operation != "upload" && p["upload_path"].is_string() {
                    return Err("Unexpected upload path".into());
                }
                let key = if operation == "upload" { "upload_path" } else { "audio_id" };
                let mut source = p[key].as_str().unwrap_or_default().to_owned();
                if preset {
                    if operation == previous.operation {
                        source.clone_from(&previous.source);
                        if operation == "speech"
                            && previous.spoken_prompt
                            && (settings.get("style").is_some() || settings.get("negative_style").is_some())
                        {
                            return Err("Use a script before loading a speech style preset".into());
                        }
                        for key in [
                            "description",
                            "title",
                            "lyrics",
                            "continue_at",
                            "midi_upload_id",
                            "script",
                            "prompt",
                            "additional_audio_id",
                            "song_id",
                            "song_start_s",
                            "lip_sync",
                        ] {
                            if let Some(value) = previous.settings.get(key) {
                                settings[key] = value.clone();
                            }
                        }
                    } else if !operation.is_empty() {
                        return Err("Open the matching operation on a song before loading this preset".into());
                    }
                }
                let custom = match p["mode"].as_str() {
                    Some("custom") => true,
                    Some("simple") => false,
                    _ => {
                        !operation.is_empty()
                            || ["title", "lyrics", "style", "negative_style"]
                                .iter()
                                .any(|&key| settings.get(key).is_some())
                    }
                };
                if operation.is_empty()
                    && ((custom && settings.get("description").is_some() && !preset)
                        || (!custom
                            && !preset
                            && ["lyrics", "style", "title", "negative_style"]
                                .iter()
                                .any(|&k| settings.get(k).is_some()))
                        || (custom && settings.get("reference_audio_ids").is_some()))
                {
                    return Err("Keep Simple descriptions and references separate from Custom settings".into());
                }
                let refs = settings.as_object_mut().and_then(|o| o.remove("reference_audio_ids"));
                let references = if preset {
                    previous.references.clone()
                } else if let Some(value) = refs {
                    value
                        .as_array()
                        .ok_or("Expected reference IDs")?
                        .iter()
                        .map(|v| v.as_str().filter(|s| !s.is_empty() && !s.contains(',')).ok_or("Invalid reference ID"))
                        .collect::<Result<Vec<_>, _>>()?
                        .join(", ")
                } else {
                    String::new()
                };
                // A review round trip should preserve the other local forms and the
                // inactive Simple/Custom text. An external replacement starts fresh.
                if preset || previous.request() != *p {
                    self.jobs.editor = Editor {
                        custom,
                        operation: operation.into(),
                        source,
                        spoken_prompt: operation == "speech" && settings["prompt"].is_string(),
                        visual_refs: settings["reference_asset_ids"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "),
                        settings,
                        references,
                        advanced: previous.advanced,
                        ..Editor::default()
                    };
                }
                self.jobs.picker = Value::Null;
                self.jobs.suno = true;
            }
            _ => return Err("Choose Suno or Lyria".into()),
        }
        self.invalidate_job();
        self.status = "Draft updated locally.".into();
        Ok(())
    }

    pub(in crate::app) fn create_from_browser(&mut self, id: &str, title: &str, action: &str) -> Result<(), String> {
        if self.destination.is_none()
            || self.take_preview
            || self.jobs.busy()
            || self.pending.is_some()
            || self.jobs.current.as_ref().is_some_and(|j| matches!(j["state"].as_str(), Some("running" | "unknown")))
        {
            return Err("Select a live project and finish the current operation first".into());
        }
        if id.is_empty() || id.len() > 128 || !id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err("Invalid source ID".into());
        }
        let mut request = json!({"provider":"suno","audio_id":id});
        match action {
            "download" | "wav" | "mp3" => {
                if action != "download" {
                    request["format"] = json!(action);
                }
                return self.draft_job(&request);
            }
            "create" => request = json!({"provider":"suno","suno":{"reference_audio_ids":[id]}}),
            "mashup_second" => {
                request = self.editor_request();
                if request["operation"] != "mashup" || request["audio_id"].as_str().is_none_or(str::is_empty) {
                    return Err("Choose Mash up with… on the first song first".into());
                }
                if request["audio_id"] == id {
                    return Err("Choose a different second song".into());
                }
                // Retain parked forms and first-song metadata. A replacement parent
                // must still invalidate consent before another review.
                self.invalidate_job();
                let editor = &mut self.jobs.editor;
                editor.settings["additional_audio_id"] = json!(id);
                let name = title.chars().take(160).collect::<String>();
                self.status = format!("Second song · {name}");
                editor.names.insert("additional_audio_id".into(), (id.into(), name));
                return Ok(());
            }
            "video" => request = json!({"provider":"suno","operation":"video","suno":{"song_id":id}}),
            "extend" | "cover" | "split" | "mashup" => {
                request["operation"] = json!(action);
                request["suno"] = match action {
                    "split" => json!({"mode":"two"}),
                    "extend" => json!({"continue_at":0.4}),
                    _ => json!({}),
                };
            }
            _ => return Err("Unknown song action".into()),
        }
        self.edit_draft(&request, false)?;
        self.jobs.editor.source_name = title.chars().take(160).collect();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parked_audio_and_timing_do_not_require_grants_or_make_an_empty_controls_object() {
        let mut s = Studio::default();
        s.jobs.account = json!({"features":["generate.custom","generate.simple"],"tools":["audio-create"]});
        s.edit_draft(
            &json!({"provider":"suno","mode":"custom","suno":{
                "lyrics":"One","style":"warm","negative_style":"brass","title":"First",
                "controls":{"audio_influence":0.8},"duration_strict":true,"duration_guidance":false
            }}),
            false,
        )
        .unwrap();
        assert_eq!(
            s.editor_request()["suno"],
            json!({"lyrics":"One","style":"warm","negative_style":"brass","title":"First"})
        );
        assert!(s.unsupported().is_some());
        s.jobs.editor.custom = false;
        s.jobs.editor.settings["description"] = json!("Intro");
        assert_eq!(s.editor_request()["suno"], json!({"description":"Intro"}));
        assert!(s.unsupported().is_none());
        s.jobs.editor.references = "first".into();
        assert!(s.unsupported().is_none(), "a reference song takes no Audio Influence");
        s.jobs.editor.references.clear();
        s.jobs.editor.settings["voice_id"] = json!("voice-1");
        assert!(s.unsupported().is_some());
        assert_eq!(s.editor_request()["suno"]["controls"], json!({"audio_influence":0.8}));
    }

    #[test]
    fn a_request_holds_only_what_its_mode_takes() {
        let mut s = Studio::default();
        s.edit_draft(
            &json!({"provider":"suno","mode":"custom","suno":{"max_mode":true,"instrumental":true,"lyrics":"One"}}),
            false,
        )
        .unwrap();
        assert_eq!(s.editor_request()["suno"], json!({"instrumental":true}), "no style and no sung words");
        s.jobs.editor.settings["style"] = json!("ambient");
        s.jobs.editor.settings["midi_upload_id"] = json!("score");
        assert_eq!(s.editor_request()["suno"], json!({"instrumental":true,"style":"ambient","max_mode":true}));
        s.jobs.editor.custom = false;
        assert_eq!(s.editor_request()["suno"], json!({"instrumental":true,"midi_upload_id":"score"}));
        s.edit_draft(&json!({"provider":"suno","operation":"cover","audio_id":"a","suno":{"max_mode":true}}), false)
            .unwrap();
        assert_eq!(s.editor_request()["suno"], json!({"max_mode":true}), "a cover needs no words for it");
    }

    #[test]
    fn text_longer_than_suno_takes_blocks_review_only_while_it_is_in_use() {
        let mut s = Studio::default();
        let long = "é".repeat(1001);
        s.edit_draft(&json!({"provider":"suno","mode":"custom","suno":{"lyrics":"One","style":long}}), false).unwrap();
        assert!(s.unsupported().is_some_and(|reason| reason.contains("Shorten")));
        s.jobs.editor.custom = false;
        assert!(s.unsupported().is_none());
        s.jobs.editor.custom = true;
        s.jobs.editor.settings["style"] = json!("é".repeat(1000));
        assert!(s.unsupported().is_none());
        for (operation, key, limit) in [("speech", "prompt", 2947), ("sounds", "description", 500)] {
            for (length, blocked) in [(limit, false), (limit + 1, true)] {
                let suno = json!({key:"a".repeat(length)});
                s.edit_draft(&json!({"provider":"suno","operation":operation,"suno":suno}), false).unwrap();
                assert_eq!(s.unsupported().is_some(), blocked, "{operation} {length}");
            }
        }
    }

    #[test]
    fn an_upload_needs_the_upload_feature_once_the_account_is_known() {
        let mut s = Studio::default();
        s.jobs.suno = true;
        s.jobs.editor.set_upload_file("take.wav");
        assert!(s.unsupported().is_none());
        s.jobs.account = json!({"features":[],"tools":["audio-upload-create"]});
        assert!(s.unsupported().is_some());
        s.jobs.account["features"] = json!(["audio.upload"]);
        assert!(s.unsupported().is_none());
    }

    #[test]
    fn cached_capabilities_block_unsupported_settings_without_blocking_local_edits() {
        let mut s = Studio::default();
        s.jobs.account = json!({"features":["generate.simple"],"tools":["audio-create"],"allowed_models":["default"]});
        s.edit_draft(&json!({"provider":"suno","suno":{"description":"text","controls":{"variety":0}}}), false)
            .unwrap();
        assert!(s.unsupported().is_none());
        s.jobs.editor.settings["controls"]["weirdness"] = json!(0);
        assert!(s.unsupported().is_some());
        s.jobs.account["features"] = json!(["generate.simple", "controls.advanced"]);
        assert!(s.unsupported().is_none());
        s.jobs.editor.settings["model"] = json!("invalid");
        assert!(s.unsupported().is_some());
    }
    #[test]
    fn legacy_prompt_is_bound_to_only_the_simple_description() {
        let mut s = Studio::default();
        s.draft_job(&json!({"provider":"suno","prompt":"example"})).unwrap();
        let j = s.jobs.current.clone().unwrap();
        assert!(s.matches_editor(&j));
        s.jobs.editor.settings["duration"] = json!(15);
        assert!(!s.matches_editor(&j));
    }
    #[test]
    fn preset_retains_content_and_unset_differs_from_zero() {
        let mut s = Studio::default();
        s.edit_draft(&json!({"provider":"suno","suno":{"lyrics":"text","title":"name","style":"old"}}), false).unwrap();
        s.edit_draft(&json!({"provider":"suno","mode":"custom","suno":{"style":"new","controls":{"variety":0}}}), true)
            .unwrap();
        assert_eq!(
            s.editor_request()["suno"],
            json!({"title":"name","lyrics":"text","style":"new","controls":{"variety":0}})
        );
        assert!(
            s.edit_draft(&json!({"provider":"suno","suno":{"lyrics":"text","description":"mixed"}}), false).is_err()
        );
    }

    #[test]
    fn video_presets_keep_the_song_timing_and_review_preserves_other_forms() {
        let mut s = Studio::default();
        s.edit_draft(
            &json!({"provider":"suno","operation":"video",
            "suno":{"prompt":"Forest","song_id":"first","song_start_s":0,"lip_sync":false}}),
            false,
        )
        .unwrap();
        s.edit_draft(&json!({"provider":"suno","operation":"video","suno":{"aspect":"1:1"}}), true).unwrap();
        let video = s.editor_request();
        assert_eq!(
            video["suno"],
            json!({"prompt":"Forest","song_id":"first","song_start_s":0,
            "lip_sync":false,"aspect":"1:1"})
        );
        s.jobs.editor.switch("cover");
        s.jobs.editor.source = "second".into();
        s.draft_job(&s.editor_request()).unwrap();
        s.jobs.editor.switch("video");
        assert_eq!(s.editor_request(), video);
    }

    #[test]
    fn changes_to_workspace_or_source_block_submission() {
        let mut s = Studio::default();
        s.set_destination(Some((1, 1)), "Project");
        s.create_from_browser("song-1", "One", "extend").unwrap();
        let p = s.editor_request();
        assert_eq!(p["operation"], "extend");
        assert_eq!(p["audio_id"], "song-1");
        s.draft_job(&p).unwrap();
        let mut j = s.jobs.current.clone().unwrap();
        j["accept_cost"] = json!(true);
        s.change_job("studio.generationConfirm", &j).unwrap();
        s.jobs.editor.settings["workspace_id"] = json!("workspace-2");
        assert!(s.change_job("studio.generationSubmit", &j).is_err());
        s.create_from_browser("song-2", "Two", "create").unwrap();
        assert!(s.jobs.current.is_none());
        assert_eq!(s.editor_request()["suno"]["reference_audio_ids"], json!(["song-2"]));
        assert!(!s.jobs.busy());
    }
}
