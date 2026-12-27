// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Suno options. Only explicit values enter the request, including numeric zero.
use super::super::panel::action;
use super::media::{optional_flag, options};
use super::song::Form;
use super::*;

pub(super) fn field(ui: &mut Ui, v: &mut Value, key: &str, label: &str, rows: usize) {
    let mut text = v[key].as_str().unwrap_or_default().to_owned();
    ui.small(label);
    let edit = if rows > 1 {
        egui::TextEdit::multiline(&mut text).desired_rows(rows)
    } else {
        egui::TextEdit::singleline(&mut text)
    };
    let hint = match key {
        "lyrics" => "[Verse]\nType or paste your lyrics\n\n[Chorus]\nPut section names in brackets",
        "style" => "Genre, tempo, instruments, mood…",
        "description" => "Describe the song, or a change to a reference song…",
        "title" => "Song title (optional)",
        _ => "",
    };
    // A prompt field ends where the provider's does. Lyrics and scripts may be longer.
    let limit = if matches!(key, "style" | "negative_style" | "description") { 4000 } else { 10000 };
    let edit = edit.desired_width(ui.available_width()).char_limit(limit).hint_text(hint);
    let response = if rows > 1 { text_area(ui, edit) } else { text_input(ui, edit) };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), label));
    if response.changed() {
        if text.is_empty() {
            if let Some(o) = v.as_object_mut() {
                o.remove(key);
            }
        } else {
            v[key] = json!(text);
        }
    }
}

fn toggle(ui: &mut Ui, v: &mut Value, key: &str, label: &str) -> Option<egui::Id> {
    let enabled = v.get(key).is_some();
    let checkbox = check_box(ui, label, enabled);
    let clicked = checkbox.clicked();
    if clicked
        && enabled
        && let Some(o) = v.as_object_mut()
    {
        o.remove(key);
    }
    (enabled != clicked).then_some(checkbox.id)
}

pub(super) fn flag(ui: &mut Ui, v: &mut Value, key: &str, label: &str) {
    let current = v[key] == true;
    if check_box(ui, label, current).clicked() {
        if current {
            if let Some(o) = v.as_object_mut() {
                o.remove(key);
            }
        } else {
            v[key] = json!(true);
        }
    }
}

pub(super) fn number(ui: &mut Ui, v: &mut Value, key: &str, label: &str, min: f64, max: f64, step: f64) {
    ui.horizontal_wrapped(|ui| {
        if let Some(label_id) = toggle(ui, v, key, label) {
            let mut val = v[key].as_f64().unwrap_or(min);
            if widgets::number_input(ui, None, egui::DragValue::new(&mut val).speed(step).range(min..=max))
                .labelled_by(label_id)
                .changed()
                || v[key].is_null()
            {
                v[key] = if step == 1. { json!(val.round() as u64) } else { json!(val) };
            }
        }
    });
}

pub(super) fn named_id(ui: &mut Ui, v: &mut Value, names: &BTreeMap<String, (String, String)>, key: &str, label: &str) {
    if let Some((id, name)) = names.get(key)
        && v[key] == id.as_str()
        && !name.is_empty()
    {
        ui.small(format!("{label} · {name}"));
        egui::CollapsingHeader::new(format!("{label} ID")).show(ui, |ui| {
            field(ui, v, key, &format!("{label} ID"), 1);
        });
    } else {
        field(ui, v, key, &format!("{label} ID"), 1);
    }
}

pub(super) fn has(account: &Value, key: &str, name: &str) -> bool {
    account[key].as_array().is_some_and(|list| list.iter().any(|s| s == name))
}

impl Editor {
    /// The list Suno sent for one of `kinds`. True once the list can close.
    pub(super) fn chooser(&mut self, ui: &mut Ui, f: &mut Form, kinds: &[&str]) -> bool {
        let picker = f.picker;
        let Some(kind) = picker["request"]["action"].as_str().filter(|kind| kinds.contains(kind)) else {
            return false;
        };
        let (key, heading) = match kind {
            "workspaces" => ("workspace_id", "Choose a workspace"),
            "voices" => ("voice_id", "Choose a voice"),
            _ => ("custom_model_id", "Choose a custom model"),
        };
        let rows = picker["songs"].as_array().map_or(&[][..], Vec::as_slice);
        let mut close = false;
        ui.strong(heading);
        if rows.is_empty() {
            ui.small("Suno listed none here.");
        }
        egui::ScrollArea::vertical().id_salt(("suno-list", kind)).max_height(170.).show(ui, |ui| {
            for row in rows.iter().take(512) {
                let Some(id) = row["id"].as_str() else { continue };
                let title = row["title"].as_str().unwrap_or("Untitled");
                ui.push_id(id, |ui| {
                    let width = ui.available_width().max(30.);
                    let (short, _) = middle_cut(ui.painter(), title, &theme::ui_font(theme::TEXT_SMALL), width - 20.);
                    ui.add_enabled_ui(row["can_use"] != false, |ui| {
                        let pick = choice(ui, &short, self.settings[key] == id)
                            .on_hover_text(format!("{title}\n{id}"))
                            .on_disabled_hover_text("Unavailable for this account");
                        show_focus(ui, &pick);
                        if pick.clicked() {
                            self.settings[key] = json!(id);
                            // A request names one model.
                            if key == "custom_model_id"
                                && let Some(o) = self.settings.as_object_mut()
                            {
                                o.remove("model");
                            }
                            self.names.insert(key.into(), (id.into(), title.chars().take(160).collect()));
                            close = true;
                        }
                    });
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            close |= action(ui, "Close list", None);
            if let Some(cursor) = picker["next_cursor"].as_str().filter(|c| !c.is_empty())
                && action(ui, "Next page", f.busy.then_some("Wait for the current operation"))
            {
                let mut request = picker["request"].clone();
                request["cursor"] = json!(cursor);
                f.library(request);
            }
        });
        close
    }

    /// The settings most songs leave alone, IDs from elsewhere among them.
    pub(super) fn detail_fields(&mut self, ui: &mut Ui, project: Option<&Context>) {
        let op = self.operation.as_str();
        let v = &mut self.settings;
        number(ui, v, "duration", "Duration (15–360 s)", 15., 360., 1.);
        if let Some(seconds) = project.and_then(Context::seconds)
            && v["duration"] != seconds
            && action(ui, &format!("Use selection length · {seconds} s"), None)
        {
            v["duration"] = json!(seconds);
        }
        if op.is_empty() || op == "speech" {
            if v["duration"].is_number() {
                optional_flag(ui, v, "duration_guidance", "Duration guidance");
                optional_flag(ui, v, "duration_strict", "Strict duration");
            } else if let Some(obj) = v.as_object_mut() {
                obj.remove("duration_guidance");
                obj.remove("duration_strict");
            }
            options(ui, v, "vocal_gender", "Vocal gender", &["male", "female"]);
        }
        if op != "speech" {
            flag(ui, v, "max_mode", "Max mode · extra credits");
            // An ID from elsewhere, for an account that lists none.
            field(ui, v, "model", "Model ID", 1);
            named_id(ui, v, &self.names, "custom_model_id", "Custom model");
            if v["model"].is_string() && v["custom_model_id"].is_string() {
                ui.colored_label(crate::kit::element::warning_ink(), "Keep one of the two models.");
            }
        }
        if op.is_empty() {
            field(ui, v, "midi_upload_id", "MIDI upload ID", 1);
        }
        if op != "mashup" {
            named_id(ui, v, &self.names, "voice_id", "Voice");
        }
        named_id(ui, v, &self.names, "workspace_id", "Workspace");
    }
}

impl Studio {
    pub(in crate::app::pressure::studio::jobs) fn unsupported(&self) -> Option<&'static str> {
        let account = &self.jobs.account;
        if !self.jobs.suno || !account.is_object() {
            return None;
        }
        let e = &self.jobs.editor;
        let (tool, feature) = match e.operation.as_str() {
            "upload" => ("audio-upload-create", ""),
            "full_song" => ("audio-full-song", "generate.extend"),
            "image" => ("image-create", ""),
            "video" => ("video-create", ""),
            "speech" => ("speech-create", ""),
            "sounds" => ("sounds-create", ""),
            "mashup" => ("audio-mashups-create", ""),
            "cover" => ("audio-covers-create", "generate.cover"),
            "extend" => ("audio-extensions-create", "generate.extend"),
            "split" => ("audio-stems-create", "generate.stems"),
            _ if e.custom => ("audio-create", "generate.custom"),
            _ => ("audio-create", "generate.simple"),
        };
        if !has(account, "tools", tool) || (!feature.is_empty() && !has(account, "features", feature)) {
            return Some(if e.operation == "sounds" {
                "Sounds needs Suno Pro or Premier. This account does not list it."
            } else {
                "This Suno account does not offer this operation."
            });
        }
        let advanced = (e.custom && e.settings.get("negative_style").is_some())
            || e.settings["controls"].as_object().is_some_and(|o| {
                o.keys().any(|name| match name.as_str() {
                    "variety" => false,
                    "audio_influence" => e.has_audio_source(),
                    _ => true,
                })
            });
        if advanced && !has(account, "features", "controls.advanced") {
            return Some("Advanced controls unavailable on this account.");
        }
        if !matches!(e.operation.as_str(), "video" | "image")
            && let Some(model) = e.settings["model"].as_str()
            && account["allowed_models"].is_array()
            && !has(account, "allowed_models", model)
        {
            return Some("Choose a model available on this account.");
        }
        for (key, feature, reason) in [
            ("midi_upload_id", "audio.midi", "MIDI input unavailable on this account."),
            ("voice_id", "voices", "Voice selection unavailable on this account."),
        ] {
            if e.settings.get(key).is_some() && !has(account, "features", feature) {
                return Some(reason);
            }
        }
        None
    }

    pub(in crate::app::pressure::studio::jobs) fn suno_settings(&mut self, ui: &mut Ui) {
        let (takes, project) = (&self.takes, self.context.as_ref());
        let Jobs { editor, account, picker, layout, writing, insight, request, browse, video_models, .. } =
            &mut self.jobs;
        let page = match editor.operation.as_str() {
            "image" => "video",
            page @ ("speech" | "sounds" | "video") => page,
            _ => "",
        };
        let pages = [("Songs", ""), ("Speech", "speech"), ("Sounds", "sounds"), ("Visuals", "video")];
        let tab = cards::tabs(ui, &pages, page);
        let mut f = Form {
            account,
            picker,
            project,
            layout,
            writing,
            insight,
            busy: request.is_some() || browse.is_some(),
            send: None,
            close_picker: false,
            browse: false,
        };
        let mut pick = None;
        ui.push_id((editor.operation.clone(), editor.custom), |ui| match editor.operation.as_str() {
            "upload" => {
                ui.strong("Upload audio");
                editor.upload(ui, takes);
                if action(ui, "New song", None) {
                    pick = Some("");
                }
            }
            "sounds" => editor.sounds(ui, project),
            "speech" => editor.speech(ui, &mut f),
            "image" | "video" => {
                pick = editor.visuals(ui, video_models, &mut f);
            }
            _ => pick = editor.song_page(ui, &mut f),
        });
        let (send, close, reveal) = (f.send, f.close_picker, f.browse);
        let pick = tab.or(pick);
        if let Some(op) = pick {
            editor.switch(op);
        }
        if close || pick.is_some() {
            self.jobs.picker = Value::Null;
        }
        if reveal {
            self.jobs.reveal = Some("suno");
        }
        if let Some(reason) = self.unsupported() {
            ui.colored_label(crate::kit::element::warning_ink(), reason);
        }
        if let Some((command, p)) = send {
            self.job_action(ui, command, p);
        }
    }
}
