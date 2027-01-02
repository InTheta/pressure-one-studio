// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Suno options. Only explicit values enter the request, including numeric zero.
use super::super::cards::switch;
use super::super::panel::action;
use super::media::optional_flag;
use super::song::Form;
use super::*;
use crate::kit::{controls, element::warning_ink};

/// How many characters Suno takes for `key`, from its tool declarations.
fn limit(operation: &str, v: &Value, key: &str) -> usize {
    match (operation, key) {
        ("speech", "prompt") if v["backing_music"] == true => 2887,
        ("speech", "prompt") => 2947,
        ("sounds", "description") => 500,
        (_, "title") => 256,
        (_, "style" | "negative_style") => 1000,
        (_, "description") => 3000,
        (_, "lyrics" | "script") => 5000,
        _ => 10000,
    }
}

pub(super) fn field(ui: &mut Ui, v: &mut Value, key: &str, label: &str, rows: usize) {
    field_for(ui, v, "", key, label, rows);
}

/// [`field`] where `operation` has a limit of its own for `key`.
pub(super) fn field_for(ui: &mut Ui, v: &mut Value, operation: &str, key: &str, label: &str, rows: usize) {
    let mut text = v[key].as_str().unwrap_or_default().to_owned();
    help::label(ui, label, help::text(operation, key));
    let edit = if rows > 1 {
        egui::TextEdit::multiline(&mut text).desired_rows(rows)
    } else {
        egui::TextEdit::singleline(&mut text)
    };
    let hint = match key {
        "lyrics" => "[Verse]\nType or paste your lyrics\n\n[Chorus]\nPut section names in brackets",
        "style" => "Genre, tempo, instruments, mood…",
        "description" => "Describe the song, or a change to a reference song…",
        "title" => "Optional",
        "negative_style" => "Styles to leave out…",
        "script" => "Write or paste your speech",
        _ => "",
    };
    let limit = limit(operation, v, key);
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
    let count = v[key].as_str().map_or(0, |text| text.chars().count());
    if count > limit {
        ui.colored_label(warning_ink(), format!("{count} of {limit} characters. Shorten this text."));
    } else if count * 5 > limit * 4 {
        ui.small(format!("{count} / {limit}"));
    }
}

pub(super) fn forget(v: &mut Value, keys: &[&str]) {
    if let Some(o) = v.as_object_mut() {
        for key in keys {
            o.remove(*key);
        }
    }
}

/// [`field`] on one line with a button of its own that empties it.
pub(super) fn line(ui: &mut Ui, v: &mut Value, operation: &str, key: &str, label: &str) {
    field_for(ui, v, operation, key, label, 1);
    if v[key].is_string() {
        let clear = controls::button_named(ui, "Clear", &format!("Clear {}", label.to_lowercase()));
        show_focus(ui, &clear);
        if clear.clicked() {
            forget(v, &[key]);
        }
    }
}

/// A name with its choices at the end of the row, or under it when they do not fit.
fn choose<T: Copy + PartialEq>(
    ui: &mut Ui,
    (name, words): (&str, &str),
    options: &[(&str, T)],
    current: T,
) -> Option<T> {
    ui.horizontal_wrapped(|ui| {
        help::named(ui, name, words);
        let font = theme::ui_font(theme::TEXT_SMALL);
        let width: f32 = options.iter().map(|(text, _)| widgets::text_width(ui, text, font.clone()) + 20.).sum();
        if ui.available_size_before_wrap().x < width {
            ui.end_row();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let start = ui.next_widget_position();
            let picked = switch(ui, name, options, current);
            // The choices explain themselves too, before one is clicked.
            let rect = egui::Rect::from_center_size(
                egui::pos2(start.x - width / 2., ui.min_rect().center().y),
                egui::vec2(width, controls::HEIGHT),
            );
            let over = ui.interact(rect, ui.scope_id().with(("create-choices", name)), egui::Sense::hover());
            if !words.is_empty() {
                over.on_hover_text(words);
            }
            picked
        })
        .inner
    })
    .inner
}

/// Sets `key` to one of `options`. `Null` leaves it out of the request.
pub(super) fn pick(ui: &mut Ui, v: &mut Value, (operation, key): (&str, &str), name: &str, options: &[(&str, Value)]) {
    let off = v[key] == false && !options.iter().any(|(_, value)| *value == false);
    let current = if off { &Value::Null } else { &v[key] };
    let at = options.iter().position(|(_, value)| value == current).unwrap_or(usize::MAX);
    let names: Vec<_> = options.iter().enumerate().map(|(index, (text, _))| (*text, index)).collect();
    if let Some((_, value)) =
        choose(ui, (name, help::text(operation, key)), &names, at).and_then(|index| options.get(index))
    {
        if value.is_null() {
            forget(v, &[key]);
        } else {
            v[key] = value.clone();
        }
    }
}

/// A whole number that Suno chooses until it is set to Custom, which begins at `start`.
pub(super) fn amount(
    ui: &mut Ui,
    v: &mut Value,
    (operation, key): (&str, &str),
    (name, unit): (&str, &str),
    (min, max): (f64, f64),
    start: u64,
) {
    if let Some(custom) =
        choose(ui, (name, help::text(operation, key)), &[("Auto", false), ("Custom", true)], v[key].is_number())
    {
        if custom {
            v[key] = json!(start);
        } else {
            forget(v, &[key]);
        }
    }
    let Some(mut value) = v[key].as_f64() else { return };
    let drag = egui::DragValue::new(&mut value).speed(1.).range(min..=max).max_decimals(0).suffix(unit);
    let field = widgets::number_input(ui, None, drag);
    field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, ui.is_enabled(), format!("{name} value")));
    if field.changed() && value.is_finite() {
        v[key] = json!(value.round().clamp(min, max) as u64);
    }
}

/// Whether the control for `key` is drawn. Refused by the account, it is stated instead, unless
/// it holds a value that has to be removable.
pub(super) fn offered(
    ui: &mut Ui,
    v: &Value,
    (operation, key): (&str, &str),
    name: &str,
    refused: Option<&str>,
) -> bool {
    let Some(reason) = refused.filter(|_| v.get(key).is_none()) else { return true };
    help::unavailable(ui, name, help::text(operation, key), reason);
    false
}

pub(super) fn vocal_gender(ui: &mut Ui, v: &mut Value, operation: &str, refused: Option<&str>) {
    if !offered(ui, v, (operation, "vocal_gender"), "Vocal gender", refused) {
        return;
    }
    let genders = [("Auto", Value::Null), ("Male", json!("male")), ("Female", json!("female"))];
    pick(ui, v, (operation, "vocal_gender"), "Vocal gender", &genders);
    if v["vocal_gender"].is_string() && v["voice_id"].is_string() {
        ui.small("The chosen voice decides this.");
    }
}

/// How long the result should be, with the length of the project's selection on offer.
pub(super) fn duration(ui: &mut Ui, v: &mut Value, operation: &str, project: Option<&Context>) {
    let seconds = project.and_then(Context::seconds);
    amount(ui, v, (operation, "duration"), ("Duration", " s"), (15., 360.), seconds.unwrap_or(60));
    if let Some(seconds) = seconds
        && v["duration"] != seconds
        && action(ui, &format!("Use selection length · {seconds} s"), None)
    {
        v["duration"] = json!(seconds);
    }
    if !matches!(operation, "" | "speech") {
        return;
    }
    if v["duration"].is_number() {
        optional_flag(ui, v, "duration_guidance", "Fit written words to the duration");
        optional_flag(ui, v, "duration_strict", "Never run longer");
    } else {
        let words = format!("{}\n{}", help::text("", "duration_guidance"), help::text("", "duration_strict"));
        help::unavailable(ui, "Duration rules", &words, "Set a custom duration first.");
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
    let clicked = ui.horizontal(|ui| {
        let clicked = check_box(ui, label, current).on_hover_text(help::text("", key)).clicked();
        help::info(ui, label, help::text("", key));
        clicked
    });
    if clicked.inner {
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
    pub(super) fn detail_fields(&mut self, ui: &mut Ui) {
        let op = self.operation.as_str();
        let v = &mut self.settings;
        if op != "speech" {
            // An ID from elsewhere, for an account that lists none.
            field(ui, v, "model", "Model ID", 1);
            named_id(ui, v, &self.names, "custom_model_id", "Custom model");
            if v["model"].is_string() && v["custom_model_id"].is_string() {
                ui.colored_label(warning_ink(), "Keep one of the two models.");
            }
        }
        if op.is_empty() && !self.custom {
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
        if !self.jobs.suno {
            return None;
        }
        let e = &self.jobs.editor;
        let used = |key: &str| e.settings.get(key).is_some() && !e.parked(key);
        if e.settings.as_object().into_iter().flatten().any(|(key, value)| {
            value.as_str().is_some_and(|s| s.chars().count() > limit(&e.operation, &e.settings, key)) && !e.parked(key)
        }) {
            return Some("Shorten the text that is longer than Suno takes.");
        }
        if !account.is_object() {
            return None;
        }
        let (tool, feature) = match e.operation.as_str() {
            "upload" => ("audio-upload-create", "audio.upload"),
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
        let advanced = used("negative_style")
            || used("vocal_gender")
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
        if used("model") && used("custom_model_id") {
            return Some("Keep one of the two models.");
        }
        if used("midi_upload_id") && used("custom_model_id") {
            return Some("Suno plays a MIDI score on its own models only. Remove the custom model.");
        }
        for (key, feature, reason) in [
            ("midi_upload_id", "audio.midi", "MIDI input unavailable on this account."),
            ("voice_id", "voices", "Voice selection unavailable on this account."),
        ] {
            if used(key) && !has(account, "features", feature) {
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
            row: None,
            choose: None,
        };
        let mut pick = None;
        ui.push_id((editor.operation.clone(), editor.custom), |ui| match editor.operation.as_str() {
            "upload" => pick = editor.upload_page(ui, &mut f, takes),
            "sounds" => editor.sounds(ui, &mut f),
            "speech" => editor.speech(ui, &mut f),
            "image" | "video" => {
                pick = editor.visuals(ui, video_models, &mut f);
            }
            _ => pick = editor.song_page(ui, &mut f),
        });
        let (send, close, reveal, row, choose) = (f.send, f.close_picker, f.browse, f.row, f.choose);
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
        self.source_row_at(row);
        if let Some(slot) = choose {
            self.ask_file(slot);
        }
        if let Some(reason) = self.unsupported() {
            ui.colored_label(warning_ink(), reason);
        }
        if let Some((command, p)) = send {
            self.job_action(ui, command, p);
        }
    }
}
