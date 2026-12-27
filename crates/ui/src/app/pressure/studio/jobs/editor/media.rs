// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Non-song requests and the local upload source selector.
use super::super::cards::{chip, picker, switch};
use super::super::panel::action;
use super::settings::{field, flag, number};
use super::song::Form;
use super::*;

pub(super) fn options(ui: &mut Ui, v: &mut Value, key: &str, label: &str, choices: &[&str]) {
    ui.push_id(key, |ui| {
        ui.small(label);
        ui.horizontal_wrapped(|ui| {
            for &item in std::iter::once(&"Auto").chain(choices) {
                let selected = v[key].as_str().unwrap_or("Auto") == item;
                let button = chip(ui, item, &format!("{label} · {item}"), selected);
                show_focus(ui, &button);
                if button.clicked() {
                    if item == "Auto" {
                        if let Some(obj) = v.as_object_mut() {
                            obj.remove(key);
                        }
                    } else {
                        v[key] = json!(item);
                    }
                }
            }
        });
    });
}

pub(super) fn optional_flag(ui: &mut Ui, v: &mut Value, key: &str, label: &str) {
    ui.push_id(key, |ui| {
        ui.small(label);
        let current = v[key].as_bool();
        if let Some(selected) = switch(ui, label, &[("Auto", None), ("On", Some(true)), ("Off", Some(false))], current)
        {
            if let Some(value) = selected {
                v[key] = json!(value);
            } else if let Some(obj) = v.as_object_mut() {
                obj.remove(key);
            }
        }
    });
}

impl Editor {
    pub(super) fn upload(&mut self, ui: &mut Ui, takes: &BTreeMap<Take, Vec<TakeFile>>) {
        ui.small("Local WAV or MP3 · paste a full path");
        let edit = text_input(
            ui,
            egui::TextEdit::singleline(&mut self.source).desired_width(ui.available_width()).char_limit(4096),
        );
        edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Upload path"));
        if action(ui, if self.show_takes { "Hide takes" } else { "Choose local take" }, None) {
            self.show_takes = !self.show_takes;
        }
        if self.show_takes {
            let mut count = 0;
            egui::ScrollArea::vertical().id_salt("upload-takes").max_height(145.).show(ui, |ui| {
                for take in takes.values().flatten().filter(|take| take.unavailable.is_none()) {
                    let Some(path) = take.path.as_ref() else { continue };
                    let Some(ext) = path.extension().and_then(|s| s.to_str()) else { continue };
                    if !(ext.eq_ignore_ascii_case("wav") || ext.eq_ignore_ascii_case("mp3")) {
                        continue;
                    }
                    let Some(path) = path.to_str() else { continue };
                    count += 1;
                    ui.push_id(count, |ui| {
                        let (short, _) = middle_cut(
                            ui.painter(),
                            &take.name,
                            &theme::ui_font(theme::TEXT_SMALL),
                            (ui.available_width() - 20.).max(10.),
                        );
                        let pick = choice(ui, &short, self.source == path).on_hover_text(path);
                        show_focus(ui, &pick);
                        if pick.clicked() {
                            self.source = path.into();
                            self.show_takes = false;
                        }
                    });
                }
                if count == 0 {
                    ui.small("No WAV or MP3 takes loaded.");
                }
            });
        }
        field(ui, &mut self.settings, "title", "Title", 1);
        ui.small("Submit only audio you have permission to share with Suno.");
    }

    pub(super) fn speech(&mut self, ui: &mut Ui, f: &mut Form) {
        let v = &mut self.settings;
        ui.horizontal_wrapped(|ui| {
            for (label, generated) in [("Script", false), ("Prompt", true)] {
                let tab = chip(ui, label, label, self.spoken_prompt == generated);
                show_focus(ui, &tab);
                if tab.clicked() && self.spoken_prompt != generated {
                    self.spoken_prompt = generated;
                    std::mem::swap(v, &mut self.alternate_speech);
                }
            }
        });
        if self.spoken_prompt {
            field(ui, v, "prompt", "Describe what the speaker should say", 4);
        } else {
            field(ui, v, "script", "Read verbatim", 6);
            field(ui, v, "style", "Delivery and tone", 2);
            field(ui, v, "negative_style", "Excluded styles", 1);
        }
        field(ui, v, "title", "Title", 1);
        flag(ui, v, "backing_music", "Backing music");
        ui.horizontal_wrapped(|ui| {
            for (words, collection) in [("My voices", "own"), ("Loved voices", "loved")] {
                if action(ui, words, f.unlisted("voices-list")) {
                    f.library(json!({"action":"voices","collection":collection}));
                }
            }
        });
        f.close_picker |= self.chooser(ui, f, &["voices"]);
        self.workspace(ui, f);
        self.details(ui, None);
    }

    pub(super) fn sounds(&mut self, ui: &mut Ui, project: Option<&Context>) {
        let v = &mut self.settings;
        ui.small("Makes one short sound or loop from text. Needs Suno Pro or Premier.");
        ui.small("It does not hear your project and is not a stem of it. Set the tempo and key to match.");
        field(ui, v, "description", "Sound effect or loop", 3);
        field(ui, v, "title", "Title", 1);
        flag(ui, v, "loop", "Seamless loop");
        if let Some(project) = project {
            let (tempo, key) = (project.tempo(), project.key());
            let words: Vec<_> = tempo.map(|bpm| format!("{bpm} BPM")).into_iter().chain(key.clone()).collect();
            let same = tempo.is_none_or(|bpm| v["tempo"] == bpm) && key.as_ref().is_none_or(|key| v["key"] == **key);
            if !same && action(ui, &format!("Match project · {}", words.join(" · ")), None) {
                if let Some(bpm) = tempo {
                    v["tempo"] = json!(bpm);
                }
                if let Some(key) = key {
                    v["key"] = json!(key);
                }
            }
        }
        number(ui, v, "tempo", "Tempo (BPM)", 1., 300., 1.);
        let roots = suhina_engine::model::ROOT_NAMES;
        let keys: Vec<_> = roots.iter().flat_map(|root| [(*root).to_owned(), format!("{root}m")]).collect();
        let items: Vec<_> = std::iter::once("Any key").chain(keys.iter().map(String::as_str)).collect();
        let face = v["key"].as_str().unwrap_or("Any key").to_owned();
        let at = items.iter().position(|key| *key == face);
        let width = ui.available_width().min(140.);
        if let Some(index) = picker(ui, ("Key", &face, &face), width, "m marks a minor key", &items, at) {
            if let Some(key) = index.checked_sub(1).and_then(|i| keys.get(i)) {
                v["key"] = json!(key);
            } else if let Some(o) = v.as_object_mut() {
                o.remove("key");
            }
        }
    }
}
