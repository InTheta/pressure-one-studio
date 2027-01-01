// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Editor state shared by the detail panel, Browser actions and attached clients.
use super::*;

mod help;
mod influence;
mod media;
mod settings;
mod song;
mod visuals;

pub(super) fn sounds_available(account: &Value) -> bool {
    settings::has(account, "tools", "sounds-create")
}

/// Operations on one song that is already in the account.
const SOURCED: [&str; 5] = ["cover", "extend", "split", "mashup", "full_song"];

#[derive(Default, Clone)]
pub(super) struct Editor {
    custom: bool,
    model_chosen: bool,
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
    /// The file to upload becomes a reference song once Suno has it.
    upload_to_inspo: bool,
}

impl Editor {
    /// Whether the form reworks a song of the account.
    pub(super) fn reworks(&self) -> bool {
        SOURCED.contains(&self.operation.as_str())
    }

    /// A local file waits to be uploaded, for the source audio or for Inspo.
    pub(super) fn attach_upload(&mut self, path: &str, inspo: bool) {
        self.set_upload_file(path);
        self.upload_to_inspo = inspo;
    }

    /// Leaves the upload page with nothing waiting on it.
    pub(super) fn forget_upload(&mut self) {
        self.switch("");
        self.saved.remove("upload");
    }

    /// A song of the account to rework. The name of what is done with it.
    pub(super) fn attach_source(&mut self, id: &str, title: &str) -> Result<&'static str, String> {
        let title: String = title.chars().take(160).collect();
        if self.operation == "mashup" && !self.source.is_empty() && !self.settings["additional_audio_id"].is_string() {
            if self.source == id {
                return Err("Choose a different second song.".into());
            }
            self.settings["additional_audio_id"] = json!(id);
            self.names.insert("additional_audio_id".into(), (id.into(), title));
            return Ok("the second song of a Mashup");
        }
        if !self.reworks() {
            self.switch("cover");
        }
        if self.settings["additional_audio_id"] == id {
            return Err("It is the second song of this Mashup already.".into());
        }
        self.source = id.into();
        self.source_name = title;
        Ok(match self.operation.as_str() {
            "extend" => "the song to Extend",
            "mashup" => "the first song of a Mashup",
            "split" => "the song to split",
            "full_song" => "the extension to join",
            _ => "a Cover",
        })
    }

    /// Adds songs of the account to the references of a new song. True when that took the form to
    /// Simple, where Suno takes them. What Advanced holds stays there.
    pub(super) fn attach_references(&mut self, songs: &[(String, String)]) -> Result<bool, String> {
        let form = if self.operation.is_empty() { Some(&*self) } else { self.saved.get("") };
        let (known, named) =
            form.map_or((String::new(), String::new()), |f| (f.references.clone(), f.source_name.clone()));
        let mut ids: Vec<&str> = known.split(',').map(str::trim).filter(|id| !id.is_empty()).collect();
        let unnamed = !ids.is_empty() && named.is_empty();
        let mut names: Vec<&str> = if named.is_empty() { Vec::new() } else { vec![&named] };
        for (id, title) in songs {
            if !ids.contains(&id.as_str()) {
                ids.push(id);
                names.push(title);
            }
        }
        if ids.len() > 10 {
            return Err("Inspo takes at most ten songs.".into());
        }
        let (references, name) = (ids.join(", "), names.join(", ").chars().take(160).collect());
        self.switch("");
        self.references = references;
        self.source_name = if unnamed { String::new() } else { name };
        Ok(std::mem::take(&mut self.custom))
    }

    /// Nothing was written or chosen here, in any of its forms.
    pub(super) fn blank(&self) -> bool {
        let own = self.settings.as_object().into_iter().flatten().all(|(key, _)| key == "model" && !self.model_chosen);
        own && !self.custom
            && !self.model_chosen
            && self.source.is_empty()
            && self.references.trim().is_empty()
            && self.operation.is_empty()
            && self.alternate_speech.as_object().is_none_or(serde_json::Map::is_empty)
            && self.saved.iter().all(|(operation, form)| {
                form.source.is_empty() && Self { operation: String::new(), ..form.clone() }.blank()
                    || operation == "upload" && form.settings.as_object().is_none_or(serde_json::Map::is_empty)
            })
    }

    /// The form to keep between runs. The path of a file to upload stays out of it.
    pub(super) fn to_value(&self) -> Value {
        let upload = self.operation == "upload";
        let saved: serde_json::Map<_, _> =
            self.saved.iter().map(|(operation, form)| (format!("form:{operation}"), form.to_value())).collect();
        json!({"operation":self.operation,"custom":self.custom,"model_chosen":self.model_chosen,
            "settings":self.settings,"source":if upload {""} else {self.source.as_str()},
            "source_name":if upload {""} else {self.source_name.as_str()},"names":self.names,
            "references":self.references,"visual_refs":self.visual_refs,"advanced":self.advanced,
            "spoken_prompt":self.spoken_prompt,"alternate_speech":self.alternate_speech,"saved":saved})
    }

    /// A form [`Self::to_value`] kept. What is not one of its kind is left out.
    pub(super) fn from_value(v: &Value) -> Self {
        let mut form = Self::one(v).unwrap_or_default();
        for (key, other) in v["saved"].as_object().into_iter().flatten().take(16) {
            if let Some(operation) = key.strip_prefix("form:")
                && let Some(other) = Self::one(other)
                && other.operation == operation
                && operation != form.operation
            {
                form.saved.insert(operation.into(), other);
            }
        }
        form
    }

    fn one(v: &Value) -> Option<Self> {
        let operation = v["operation"].as_str()?;
        if !matches!(operation, "" | "upload" | "speech" | "image" | "video" | "sounds")
            && !SOURCED.contains(&operation)
        {
            return None;
        }
        let text = |key: &str, most: usize| v[key].as_str().unwrap_or_default().chars().take(most).collect::<String>();
        let object = |key: &str| if v[key].is_object() { v[key].clone() } else { Value::Null };
        Some(Self {
            operation: operation.into(),
            custom: v["custom"] == true,
            model_chosen: v["model_chosen"] == true,
            settings: object("settings"),
            source: text("source", 128),
            source_name: text("source_name", 160),
            names: serde_json::from_value(v["names"].clone()).unwrap_or_default(),
            references: text("references", 1299),
            visual_refs: text("visual_refs", 4096),
            advanced: v["advanced"] == true,
            spoken_prompt: v["spoken_prompt"] == true,
            alternate_speech: object("alternate_speech"),
            ..Self::default()
        })
    }

    pub(super) fn stage_loop(&mut self, description: &str, context: &Context) {
        self.switch("sounds");
        self.settings = json!({"description":description,"loop":true});
        if let Some(tempo) = context.tempo() {
            self.settings["tempo"] = json!(tempo);
        }
        if let Some(key) = context.key() {
            self.settings["key"] = json!(key);
        }
    }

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
        self.upload_to_inspo = false;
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

    fn prefer_song_model(&mut self, account: &Value) {
        if self.model_chosen
            || !self.operation.is_empty()
            || self.settings["model"].is_string()
            || self.settings["custom_model_id"].is_string()
        {
            return;
        }
        if account["allowed_models"].as_array().is_some_and(|models| models.iter().any(|m| m == "v6.1")) {
            self.settings["model"] = json!("v6.1");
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

    /// Where the upload under review goes once Suno has it: the slot and the file's name.
    pub(super) fn upload_for(&self) -> Option<(&'static str, String)> {
        let e = &self.jobs.editor;
        (self.uploading() && e.upload_to_inspo).then(|| {
            let name =
                std::path::Path::new(&e.source).file_stem().map(|n| n.to_string_lossy().chars().take(160).collect());
            ("inspo", name.unwrap_or_default())
        })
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
                        model_chosen: true,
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

    pub(super) fn review_label(&self) -> &'static str {
        if !self.jobs.suno {
            return "Create music";
        }
        match self.jobs.editor.operation.as_str() {
            "upload" => "Review upload",
            "split" => "Review stems",
            "video" | "image" => "Review visual",
            "sounds" => "Create sound",
            "speech" => "Create speech",
            "full_song" => "Review join",
            _ => "Create song",
        }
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
#[path = "editor_tests.rs"]
mod tests;
