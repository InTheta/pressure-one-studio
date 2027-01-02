// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Non-song requests and the local upload source selector.
use super::super::cards::{Glyph, Hit, chip, picker, section, switch};
use super::super::panel::action;
use super::settings::{amount, duration, field_for, forget, line, offered, pick, vocal_gender};
use super::song::Form;
use super::*;

pub(super) fn options(ui: &mut Ui, v: &mut Value, key: &str, label: &str, choices: &[&str], words: &str) {
    ui.push_id(key, |ui| {
        help::label(ui, label, words);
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

/// Two columns where the words and their options each have room.
pub(super) fn halves(ui: &Ui) -> usize {
    if ui.available_width() >= 2. * super::song::COLUMN { 2 } else { 1 }
}

pub(super) fn optional_flag(ui: &mut Ui, v: &mut Value, key: &str, label: &str) {
    ui.push_id(key, |ui| {
        help::label(ui, label, help::text("", key));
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
        let path = std::path::Path::new(self.source.trim());
        if let Some(name) = path.file_name().map(|name| name.to_string_lossy().into_owned()) {
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                if action(ui, "Remove file", None) {
                    self.source.clear();
                }
            });
        } else {
            ui.label("No file yet. Drop one here, choose it above, or paste its path.");
        }
        ui.small("File path");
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
        line(ui, &mut self.settings, "upload", "title", "Title");
        let words = "Inspo starts a new song from it. Either way the song stays in your Suno account.";
        help::label(ui, "After the upload", words);
        let after = [("Keep as a song", false), ("Use in Inspo", true)];
        if let Some(inspo) = switch(ui, "After the upload", &after, self.upload_to_inspo) {
            self.upload_to_inspo = inspo;
        }
        ui.small("The upload is its own request. Your song form waits under New song.");
        ui.small("Submit only audio you have permission to share with Suno.");
    }

    /// Simple lets Suno write the words. Advanced speaks a script in a described tone.
    pub(super) fn speech(&mut self, ui: &mut Ui, f: &mut Form) {
        let modes = [("Simple", true), ("Advanced", false)];
        if let Some(generated) = switch(ui, "Speech", &modes, self.spoken_prompt) {
            self.spoken_prompt = generated;
            std::mem::swap(&mut self.settings, &mut self.alternate_speech);
        }
        help::stated(ui, "Model", "Suno default", help::text("speech", "model"));
        let count = halves(ui);
        ui.columns(count, |columns| {
            if let Some(ui) = columns.first_mut() {
                if self.spoken_prompt {
                    self.words_card(ui, f, ("speech", "prompt", "Prompt", "Describe what the speaker should say"), 4);
                } else {
                    self.words_card(ui, f, ("speech", "script", "Script", "Read word for word"), 6);
                    self.words_card(ui, f, ("speech", "style", "Tone", "Tone, pacing, mood and setting"), 3);
                }
            }
            if let Some(ui) = columns.last_mut() {
                self.speech_options(ui, f);
            }
        });
    }

    fn speech_options(&mut self, ui: &mut Ui, f: &mut Form) {
        let refused = f.refused();
        let v = &mut self.settings;
        const KEYS: [&str; 6] =
            ["negative_style", "vocal_gender", "backing_music", "duration", "duration_guidance", "duration_strict"];
        let tools = [(Glyph::Clear, "Reset options", KEYS.iter().any(|key| v.get(key).is_some()))];
        let hit = section(ui, "Advanced", f.layout.open("speech-options"), &tools, |ui| {
            let (key, name) = (("speech", "negative_style"), "Excluded styles");
            if self.spoken_prompt {
                help::unavailable(ui, name, help::text(key.0, key.1), "Suno takes these with a script only.");
            } else if offered(ui, &self.settings, key, name, refused) {
                line(ui, &mut self.settings, key.0, key.1, name);
            }
            vocal_gender(ui, &mut self.settings, "speech", refused);
            let music = [("Off", Value::Null), ("On", json!(true))];
            pick(ui, &mut self.settings, ("speech", "backing_music"), "Background music", &music);
            duration(ui, &mut self.settings, "speech", None);
            let variety = help::text("speech", "variety");
            help::unavailable(
                ui,
                "Variety",
                variety,
                "Only on suno.com. Suno's speech tool for other apps does not take it.",
            );
            self.details(ui);
        });
        match hit {
            Some(Hit::Fold) => f.layout.flip("speech-options"),
            Some(Hit::Tool(_)) => forget(&mut self.settings, &KEYS),
            None => (),
        }
        let voice = self.named("voice_id");
        ui.horizontal_wrapped(|ui| {
            if let Some(name) = voice {
                ui.label(format!("Voice · {name}"));
                if action(ui, "Remove voice", None) {
                    forget(&mut self.settings, &["voice_id"]);
                }
            }
            for (words, collection) in [("My voices", "own"), ("Loved voices", "loved")] {
                if action(ui, words, f.unlisted("voices-list")) {
                    f.library(json!({"action":"voices","collection":collection}));
                }
            }
            help::info(ui, "Voice", help::text("speech", "voice_id"));
        });
        f.close_picker |= self.chooser(ui, f, &["voices"]);
        self.save_card(ui, f);
    }

    /// A card with one text field and the button that empties it.
    pub(super) fn words_card(
        &mut self,
        ui: &mut Ui,
        f: &mut Form,
        (operation, key, title, label): (&str, &'static str, &str, &str),
        rows: usize,
    ) {
        let v = &mut self.settings;
        let clear = format!("Clear {}", title.to_lowercase());
        let tools = [(Glyph::Clear, clear.as_str(), v[key].is_string())];
        match section(ui, title, f.layout.open(key), &tools, |ui| field_for(ui, v, operation, key, label, rows)) {
            Some(Hit::Fold) => f.layout.flip(key),
            Some(Hit::Tool(_)) => forget(v, &[key]),
            None => (),
        }
    }

    pub(super) fn sounds(&mut self, ui: &mut Ui, f: &mut Form) {
        ui.small("Makes two short sounds or loops from text, each for credits. Needs Suno Pro or Premier.");
        ui.small("They do not hear your project and are not stems of it. Set the tempo and key to match.");
        help::stated(ui, "Model", "Chosen by Suno", help::text("sounds", "model"));
        let count = halves(ui);
        ui.columns(count, |columns| {
            if let Some(ui) = columns.first_mut() {
                self.words_card(ui, f, ("sounds", "description", "Sound", "Describe the sound you want"), 3);
            }
            let Some(ui) = columns.last_mut() else { return };
            let v = &mut self.settings;
            const KEYS: [&str; 3] = ["loop", "tempo", "key"];
            let tools = [(Glyph::Clear, "Reset options", KEYS.iter().any(|key| v.get(key).is_some()))];
            let project = f.project;
            let hit = section(ui, "Advanced options", f.layout.open("sound-options"), &tools, |ui| {
                sound_options(ui, v, project);
            });
            match hit {
                Some(Hit::Fold) => f.layout.flip("sound-options"),
                Some(Hit::Tool(_)) => forget(v, &KEYS),
                None => (),
            }
            line(ui, v, "sounds", "title", "Title");
        });
    }
}

fn sound_options(ui: &mut Ui, v: &mut Value, project: Option<&Context>) {
    pick(ui, v, ("sounds", "loop"), "Type", &[("One-shot", Value::Null), ("Loop", json!(true))]);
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
    amount(ui, v, ("sounds", "tempo"), ("BPM", ""), (1., 300.), project.and_then(Context::tempo).unwrap_or(120));
    help::label(ui, "Key", help::text("sounds", "key"));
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
