// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! The song page: its sources, then lyrics, styles, options and where it is saved, one card each.
//! With room for columns the cards stand side by side.
use super::super::attach::{FORMATS, Slot};
use super::super::cards::{
    Glyph, Hit, Layout, chip, flip_term, has_term, model_picker, section, share, source, source_row, switch,
};
use super::super::panel::action;
use super::super::{insight, writing};
use super::influence::influences;
use super::settings::{
    duration, field, field_for, flag, forget, has, line, named_id, number, offered, pick, vocal_gender,
};
use super::*;
use crate::kit::{
    controls::{disclosure, note},
    element::warning_ink,
    menu,
};

/// A column needs room for a row of chips.
pub(super) const COLUMN: f32 = 310.;

/// Terms to start from, a page at a time. They describe sounds, never an artist.
const STYLES: [[&str; 6]; 4] = [
    ["deep house", "drum and bass", "indie folk", "synth-pop", "ambient", "boom bap"],
    ["warm analog synths", "live drums", "muted guitar", "string quartet", "electric piano", "sub bass"],
    ["close vocal", "stacked harmonies", "spoken verses", "breathy lead", "choir chorus", "no vocals"],
    ["sparse verses", "long intro", "half-time drums", "big final chorus", "dry mix", "tape texture"],
];

/// Everything a page reads beside the editor, and what it asks for.
pub(super) struct Form<'a> {
    pub account: &'a Value,
    pub picker: &'a Value,
    pub project: Option<&'a Context>,
    pub layout: &'a mut Layout,
    pub writing: &'a mut writing::Writing,
    pub insight: &'a mut insight::Insight,
    pub busy: bool,
    pub send: Option<(&'static str, Value)>,
    pub close_picker: bool,
    /// Show the Suno browser, where songs are chosen by name.
    pub browse: bool,
    /// Where the source buttons are, for what is dropped on them.
    pub row: Option<egui::Rect>,
    /// Ask for a local file for this slot.
    pub choose: Option<Slot>,
}

impl Form<'_> {
    pub(super) fn library(&mut self, request: Value) {
        self.send = Some(("studio.generationLibrary", request));
    }

    /// Why the settings Suno counts as advanced controls cannot be used, once the account says so.
    pub(super) fn refused(&self) -> Option<&'static str> {
        (self.account.is_object() && !has(self.account, "features", "controls.advanced"))
            .then_some("Your Suno plan does not list advanced controls.")
    }

    /// Why a list cannot be asked for now. An account that was not checked is not refused.
    pub(super) fn unlisted(&self, tool: &str) -> Option<&'static str> {
        if self.busy {
            Some("Wait for the current operation")
        } else if self.account.is_object() && !has(self.account, "tools", tool) {
            Some("Not listed for this Suno account")
        } else {
            None
        }
    }
}

/// Sections, sung lines and the first line whose bracket is left open.
fn lyric_shape(text: &str) -> (usize, usize, Option<usize>) {
    let (mut sections, mut lines, mut open) = (0, 0, None);
    for (index, line) in text.lines().map(str::trim).enumerate().filter(|(_, line)| !line.is_empty()) {
        if line.starts_with('[') && line.ends_with(']') {
            sections += 1;
        } else if line.starts_with('[') && !line.contains(']') {
            open = open.or(Some(index + 1));
        } else {
            lines += 1;
        }
    }
    (sections, lines, open)
}

/// `text` with an empty section named `name` at its end.
fn with_section(text: &str, name: &str) -> String {
    let text = text.trim_end();
    if text.is_empty() { format!("[{name}]\n") } else { format!("{text}\n\n[{name}]\n") }
}

/// Sets the field `key`, or leaves it out of the request when `text` is empty.
fn put(v: &mut Value, key: &str, text: String) {
    if text.is_empty() {
        if let Some(o) = v.as_object_mut() {
            o.remove(key);
        }
    } else {
        v[key] = json!(text);
    }
}

fn text_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn title(operation: &str) -> &'static str {
    match operation {
        "cover" => "Cover",
        "extend" => "Extend",
        "mashup" => "Mashup",
        "split" => "Split stems",
        "full_song" => "Join full song",
        _ => "Song",
    }
}

impl Editor {
    fn reference_count(&self) -> usize {
        if !self.operation.is_empty() || self.custom {
            return 0;
        }
        self.references.split(',').filter(|s| !s.trim().is_empty()).count()
    }

    /// The song this request already names, with its title when it is known.
    fn known_song(&self) -> Option<(String, String)> {
        let id = match self.operation.as_str() {
            "" if !self.custom => self.references.split(',').map(str::trim).find(|s| !s.is_empty())?,
            op if SOURCED.contains(&op) => self.source.trim(),
            _ => return None,
        };
        (!id.is_empty()).then(|| (id.to_owned(), self.source_name.clone()))
    }

    /// The name of the chosen `key` when it was picked from a list, its ID otherwise.
    pub(super) fn named(&self, key: &str) -> Option<String> {
        let id = self.settings[key].as_str().filter(|id| !id.is_empty())?;
        let name = self.names.get(key).filter(|(known, name)| known == id && !name.is_empty());
        Some(name.map_or_else(|| id.to_owned(), |(_, name)| name.clone()))
    }

    /// The operation picked on the page, if another one was.
    pub(super) fn song_page(&mut self, ui: &mut Ui, f: &mut Form) -> Option<&'static str> {
        let mut pick = None;
        self.heading(ui, f);
        self.sources(ui, f, &mut pick);
        f.close_picker |= self.chooser(ui, f, &["voices", "models"]);
        match self.operation.as_str() {
            "split" => self.split(ui, f),
            "full_song" => {
                ui.small("Joins an extension with the song before it into one full song in your Suno account.");
            }
            _ => self.cards(ui, f),
        }
        pick
    }

    /// A local file on its way to the account, which is an operation of its own.
    pub(super) fn upload_page(
        &mut self,
        ui: &mut Ui,
        f: &mut Form,
        takes: &BTreeMap<Take, Vec<TakeFile>>,
    ) -> Option<&'static str> {
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Upload audio");
            if action(ui, if self.source.is_empty() { "Choose file…" } else { "Replace file…" }, None) {
                f.choose = Some(Slot::Audio);
            }
            if action(ui, "New song", None) {
                pick = Some("");
            }
        });
        self.sources(ui, f, &mut pick);
        self.upload(ui, takes);
        pick
    }

    fn cards(&mut self, ui: &mut Ui, f: &mut Form) {
        let groups = if self.custom { 3 } else { 2 };
        let count = ((ui.available_width() / COLUMN) as usize).clamp(1, groups);
        f.layout.roomy = count == 3 && ui.clip_rect().height() > 560.;
        ui.columns(count, |columns| {
            // The words come first and the options last, whatever shares a column.
            let last = columns.len().saturating_sub(1);
            if let Some(ui) = columns.first_mut() {
                self.words(ui, f);
            }
            if self.custom
                && let Some(ui) = columns.get_mut(last.min(1))
            {
                self.styles(ui, f);
            }
            // The options are the tallest card, so the title stands in the column before it.
            if let Some(ui) = columns.get_mut(last) {
                self.options_card(ui, f);
            }
            let under = last.saturating_sub(1);
            if let Some(ui) = columns.get_mut(under) {
                self.save_card(ui, f);
            }
        });
    }

    /// Simple or Advanced, and the model.
    fn heading(&mut self, ui: &mut Ui, f: &mut Form) {
        if matches!(self.operation.as_str(), "split" | "full_song") {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.operation.is_empty() {
                if let Some(custom) = switch(ui, "Mode", &[("Simple", false), ("Advanced", true)], self.custom) {
                    self.custom = custom;
                    f.close_picker = true;
                }
            } else {
                ui.strong(title(&self.operation));
            }
            if action(ui, "Upload audio…", None) {
                f.choose = Some(Slot::Audio);
            }
            let narrow = ui.available_size_before_wrap().x < 144.;
            if narrow {
                ui.end_row();
            }
            let room = ui.available_size_before_wrap().x;
            let width = if narrow { room } else { room.min(240.) };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.model(ui, f, width));
        });
    }

    /// The models this account lists. None is assumed: without an account there is only the default.
    fn model(&mut self, ui: &mut Ui, f: &mut Form, width: f32) {
        self.prefer_song_model(f.account);
        let custom = self.named("custom_model_id");
        let v = &mut self.settings;
        let known = f.account.is_object();
        let models: Vec<_> =
            f.account["allowed_models"].as_array().into_iter().flatten().filter_map(Value::as_str).take(30).collect();
        let mut items = vec!["Suno default"];
        items.extend(&models);
        if !known {
            items.push("Check Suno for models…");
        } else if has(f.account, "tools", "custom-models-list") {
            items.extend(["My custom models…", "Shared custom models…"]);
        }
        let current = match (&custom, v["model"].as_str()) {
            (Some(_), _) => None,
            (None, None) => Some(0),
            (None, Some(model)) => items.iter().position(|item| *item == model),
        };
        let face = custom.or_else(|| v["model"].as_str().map(str::to_owned)).unwrap_or_else(|| "Suno default".into());
        let tip = if known {
            "Models your Suno account listed at the last check"
        } else {
            "Check Suno to list the models of your account"
        };
        let Some(index) = model_picker(ui, "Model", &face, width, tip, &items, current) else { return };
        if index > models.len() {
            let request = match index - models.len() {
                1 if !known => json!({"action":"status"}),
                1 => json!({"action":"models","collection":"own"}),
                _ => json!({"action":"models","collection":"shared"}),
            };
            if !f.busy {
                f.library(request);
            }
            return;
        }
        let model = index.checked_sub(1).and_then(|i| models.get(i)).copied().unwrap_or_default();
        self.model_chosen = true;
        put(v, "model", model.into());
        put(v, "custom_model_id", String::new());
    }

    /// Audio, voice and inspiration, then a line for each one chosen.
    fn sources(&mut self, ui: &mut Ui, f: &mut Form, pick: &mut Option<&'static str>) {
        let row = source_row(ui);
        f.row = Some(row);
        let remix = !self.operation.is_empty();
        let audio = source(ui, share(row, 0, 3), "Audio", remix, None).on_hover_text("Work from a song or a file");
        egui::Popup::menu(&audio).show(|ui| {
            let mut entry = |ui: &mut Ui, op: &'static str, words: &str| {
                let item = menu::item(ui, words, self.operation == op);
                show_focus(ui, &item);
                if item.clicked() {
                    *pick = Some(op);
                    ui.close();
                }
            };
            menu::heading(ui, "Rework a Suno song");
            for op in ["cover", "extend", "mashup"] {
                entry(ui, op, title(op));
            }
            menu::separator(ui);
            menu::heading(ui, "Finish a Suno song");
            entry(ui, "full_song", "Join full song · free");
            entry(ui, "split", "Split stems · paid");
            menu::separator(ui);
            entry(ui, "upload", "Upload a file…");
        });
        let reason = if matches!(self.operation.as_str(), "mashup" | "split" | "full_song" | "upload") {
            Some("This operation takes no voice")
        } else if f.account.is_object() && !has(f.account, "features", "voices") {
            Some("Voices are not offered to this Suno account")
        } else {
            None
        };
        let named = self.named("voice_id");
        let voice =
            source(ui, share(row, 1, 3), "Voice", named.is_some(), reason).on_hover_text(help::text("", "voice_id"));
        egui::Popup::menu(&voice).show(|ui| {
            for (words, collection) in [("My voices…", "own"), ("Loved voices…", "loved")] {
                if menu::entry(ui, words, None, f.unlisted("voices-list").is_none()).clicked() {
                    f.library(json!({"action":"voices","collection":collection}));
                    ui.close();
                }
            }
        });
        let reason = if remix {
            Some("Start a new song to use reference songs")
        } else if self.custom {
            Some("Suno takes reference songs with a Simple description")
        } else {
            None
        };
        let inspo = source(ui, share(row, 2, 3), "Inspo", self.reference_count() > 0, reason).on_hover_text(
            "Up to ten Suno songs to work from: remix, sample or restyle them, or change one. The originals stay as they are.",
        );
        egui::Popup::menu(&inspo).show(|ui| {
            if menu::entry(ui, "Choose in the Suno browser", None, true).clicked() {
                f.browse = true;
                ui.close();
            }
            if menu::entry(ui, "Upload a file for Inspo…", None, true).clicked() {
                f.choose = Some(Slot::Inspo);
                ui.close();
            }
            if menu::item(ui, "Paste song IDs", f.layout.paste_references).clicked() {
                f.layout.paste_references ^= true;
                ui.close();
            }
        });
        ui.small(format!("Drop {FORMATS}, or Suno songs here. Nothing is sent before you review it."));
        if self.operation == "upload" {
            return;
        }
        if remix {
            self.source_song(ui, f, pick);
        } else if !self.custom {
            self.reference_songs(ui, f);
        }
        if let Some(name) = named {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Voice · {name}")).on_hover_text(text_of(&self.settings, "voice_id"));
                if action(ui, "Remove voice", None) {
                    put(&mut self.settings, "voice_id", String::new());
                }
            });
        }
    }

    fn source_song(&mut self, ui: &mut Ui, f: &mut Form, pick: &mut Option<&'static str>) {
        if !self.source_name.is_empty() {
            ui.label(format!("From · {}", self.source_name)).on_hover_text(&self.source);
        }
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Choose a song", None) {
                f.browse = true;
            }
            if action(ui, "New song", None) {
                *pick = Some("");
            }
        });
        if self.source_name.is_empty() {
            ui.small("Right-click a song in the Suno browser, or a clip made from one. You can also paste its ID.");
            let response = text_input(
                ui,
                egui::TextEdit::singleline(&mut self.source)
                    .desired_width(ui.available_width())
                    .char_limit(128)
                    .hint_text("Suno song ID"),
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Source ID"));
        }
        let v = &mut self.settings;
        match self.operation.as_str() {
            "extend" => {
                number(ui, v, "continue_at", "Continue at (seconds)", 0.4, 86400., 0.1);
                ui.small("Suno makes only the continuation. Join full song puts both parts together.");
            }
            "mashup" => {
                ui.small("Right-click another song in the Suno browser and choose Use as second song.");
                named_id(ui, v, &self.names, "additional_audio_id", "Second song");
            }
            "cover" => {
                ui.small("Add lyrics or choose a voice for vocals.");
            }
            _ => (),
        }
    }

    fn reference_songs(&mut self, ui: &mut Ui, f: &mut Form) {
        let count = self.reference_count();
        if count > 0 {
            ui.horizontal_wrapped(|ui| {
                ui.label(match count {
                    _ if !self.source_name.is_empty() => format!("From · {}", self.source_name),
                    1 => "1 reference song".into(),
                    _ => format!("{count} reference songs"),
                });
                if action(ui, "Remove references", None) {
                    self.references.clear();
                    self.source_name.clear();
                }
            });
            ui.small("Describe the change you want, such as new words for the last chorus.");
        }
        if f.layout.paste_references {
            let reference = text_input(
                ui,
                egui::TextEdit::singleline(&mut self.references)
                    .desired_width(ui.available_width())
                    .char_limit(1299)
                    .hint_text("Up to 10 song IDs, separated by commas"),
            );
            reference.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Reference song IDs")
            });
            if reference.changed() {
                self.source_name.clear();
            }
        }
    }

    fn split(&mut self, ui: &mut Ui, f: &mut Form) {
        let v = &mut self.settings;
        ui.horizontal_wrapped(|ui| {
            for (label, mode) in [("Two parts", "two"), ("Twelve parts", "twelve")] {
                let part = chip(ui, label, label, v["mode"] == mode);
                show_focus(ui, &part);
                if part.clicked() {
                    v["mode"] = json!(mode);
                }
            }
        });
        ui.small(
            "A new split is a paid request. If the song was split before, load those stems. No new split is needed.",
        );
        if action(ui, "Find existing stems", None) {
            f.browse = true;
        }
        ui.small("Splitting separates a finished song. To write a new part instead, open New stem brief and copy the text to Suno Studio.");
    }

    /// What the song says: a description, or lyrics.
    fn words(&mut self, ui: &mut Ui, f: &mut Form) {
        if self.operation.is_empty() && !self.custom {
            self.description(ui, f);
        } else {
            self.lyrics(ui, f);
        }
    }

    fn description(&mut self, ui: &mut Ui, f: &mut Form) {
        let v = &mut self.settings;
        let tools = [(Glyph::Clear, "Clear description", v["description"].is_string())];
        let mut draft = None;
        let hit = section(ui, "Description", f.layout.open("description"), &tools, |ui| {
            field(ui, v, "description", "Description", 5);
            project_chips(ui, v, "description", f.project);
            flag(ui, v, "instrumental", "Instrumental");
            if v["instrumental"] != true {
                let button = chip(ui, "Write lyrics…", "Write lyrics…", false).on_hover_text(
                    "Open Advanced with a private draft brief. Choose Codex, Claude Code or OpenRouter before sending.",
                );
                show_focus(ui, &button);
                if button.clicked() {
                    self.custom = true;
                    f.close_picker = true;
                    if !f.layout.open("lyrics") {
                        f.layout.flip("lyrics");
                    }
                    f.writing.start_lyrics(text_of(v, "description"));
                }
            }
            draft = draft_row(ui, f, ("description", "description"), v);
        });
        match hit {
            Some(Hit::Fold) => f.layout.flip("description"),
            Some(Hit::Tool(_)) => put(v, "description", String::new()),
            None => (),
        }
        if let Some(text) = draft {
            put(v, "description", text);
        }
    }

    fn lyrics(&mut self, ui: &mut Ui, f: &mut Form) {
        let instrumental = matches!(self.operation.as_str(), "" | "extend");
        let v = &mut self.settings;
        let (tall, roomy) = (f.layout.tall_lyrics, f.layout.roomy);
        let tools = [
            (Glyph::Grow, if tall { "Shorter lyrics field" } else { "Taller lyrics field" }, true),
            (Glyph::Clear, "Clear lyrics", v["lyrics"].is_string()),
        ];
        let mut draft = None;
        let hit = section(ui, "Lyrics", f.layout.open("lyrics"), &tools, |ui| {
            if instrumental {
                flag(ui, v, "instrumental", "Instrumental");
            }
            if instrumental && v["instrumental"] == true {
                if v["lyrics"].is_string() {
                    ui.small("Lyrics kept locally. Turn off Instrumental to use them.");
                }
                return;
            }
            draft = draft_row(ui, f, ("lyrics", "lyrics"), v);
            let height = if tall {
                f32::INFINITY
            } else if roomy {
                300.
            } else {
                150.
            };
            egui::ScrollArea::vertical().id_salt("lyrics-text").max_height(height).show(ui, |ui| {
                field_for(ui, v, &self.operation, "lyrics", "Lyrics", if tall || roomy { 18 } else { 7 });
            });
            ui.horizontal_wrapped(|ui| {
                for name in ["Verse", "Chorus", "Bridge", "Outro"] {
                    if chip(ui, &format!("+ {name}"), &format!("Add {name} section"), false).clicked() {
                        v["lyrics"] = json!(with_section(text_of(v, "lyrics"), name));
                    }
                }
            });
            let (sections, lines, unclosed) = lyric_shape(text_of(v, "lyrics"));
            if let Some(line) = unclosed {
                ui.colored_label(warning_ink(), format!("Close the bracket on line {line}, or it may be sung."));
            } else if sections + lines > 0 {
                ui.small(format!("Sections: {sections} · Lines: {lines}"));
            }
        });
        match hit {
            Some(Hit::Fold) => f.layout.flip("lyrics"),
            Some(Hit::Tool(0)) => f.layout.tall_lyrics = !tall,
            Some(Hit::Tool(_)) => put(v, "lyrics", String::new()),
            None => (),
        }
        if let Some(text) = draft {
            self.use_lyrics(text);
        }
    }

    /// Lyrics are sung, so they take Instrumental off.
    fn use_lyrics(&mut self, text: String) {
        put(&mut self.settings, "lyrics", text);
        if let Some(o) = self.settings.as_object_mut() {
            o.remove("instrumental");
        }
    }

    fn styles(&mut self, ui: &mut Ui, f: &mut Form) {
        let song = self.known_song();
        let v = &mut self.settings;
        let tools = [(Glyph::Shuffle, "More style ideas", true), (Glyph::Clear, "Clear style", v["style"].is_string())];
        let (mut draft, mut learned) = (None, None);
        let hit = section(ui, "Styles", f.layout.open("styles"), &tools, |ui| {
            field(ui, v, "style", "Style", 3);
            project_chips(ui, v, "style", f.project);
            ui.horizontal_wrapped(|ui| {
                for term in STYLES.get(f.layout.styles).into_iter().flatten() {
                    let on = has_term(text_of(v, "style"), term);
                    if chip(ui, term, &format!("Style: {term}"), on).clicked() {
                        let next = flip_term(text_of(v, "style"), term);
                        put(v, "style", next);
                    }
                }
            });
            draft = draft_row(ui, f, ("style", "style"), v);
            let song = song.as_ref().map(|(id, name)| (id.as_str(), name.as_str()));
            learned = f.insight.panel(ui, song, text_of(v, "style"), f.account, f.busy);
        });
        match hit {
            Some(Hit::Fold) => f.layout.flip("styles"),
            Some(Hit::Tool(0)) => f.layout.styles = (f.layout.styles + 1) % STYLES.len(),
            Some(Hit::Tool(_)) => put(v, "style", String::new()),
            None => (),
        }
        if let Some(text) = draft {
            put(v, "style", text);
        }
        match learned {
            Some(insight::Ask::Send(p)) => f.library(p),
            Some(insight::Ask::Style(text)) => put(v, "style", text),
            Some(insight::Ask::Lyrics(text)) => self.use_lyrics(text),
            None => (),
        }
    }

    fn options_card(&mut self, ui: &mut Ui, f: &mut Form) {
        let source = self.has_audio_source();
        let refused = f.refused();
        const KEYS: [&str; 7] = [
            "negative_style",
            "vocal_gender",
            "duration",
            "duration_guidance",
            "duration_strict",
            "max_mode",
            "controls",
        ];
        let set = KEYS.iter().any(|key| self.settings.get(key).is_some() && !self.parked(key));
        let tools = [(Glyph::Clear, "Reset options", set)];
        let hit = section(ui, "More options", f.layout.open("options"), &tools, |ui| {
            let op = self.operation.clone();
            let (key, name) = ((op.as_str(), "negative_style"), "Excluded styles");
            if self.parked("negative_style") {
                let reason = "Suno takes these beside a style of your own. Choose Advanced.";
                help::unavailable(ui, name, help::text(key.0, key.1), reason);
            } else if offered(ui, &self.settings, key, name, refused) {
                line(ui, &mut self.settings, key.0, key.1, name);
            }
            influences(ui, &mut self.settings, &op, refused.is_none(), source);
            if op.is_empty() {
                vocal_gender(ui, &mut self.settings, &op, refused);
            }
            duration(ui, &mut self.settings, &op, f.project);
            let max = help::text(&op, "max_mode");
            if !self.custom {
                let reason = "Suno needs lyrics or a style for it. Choose Advanced.";
                help::unavailable(ui, "Max mode", max, reason);
            } else {
                let choices = [("Off", Value::Null), ("On", json!(true))];
                pick(ui, &mut self.settings, (&op, "max_mode"), "Max mode", &choices);
                if self.settings["max_mode"] == true {
                    ui.small(if self.parked("max_mode") {
                        "Add lyrics or a style first. Until then it is left out."
                    } else {
                        "Costs a multiple of the normal credits."
                    });
                }
            }
            if op.is_empty() {
                let reason = "Only on suno.com. Suno's tools for other apps do not take it.";
                help::unavailable(ui, "Personalize", help::text(&op, "personalize"), reason);
            }
            self.details(ui);
        });
        match hit {
            Some(Hit::Fold) => f.layout.flip("options"),
            Some(Hit::Tool(_)) => {
                // What another mode keeps for itself stays there.
                let keys: Vec<_> = KEYS.into_iter().filter(|key| !self.parked(key)).collect();
                forget(&mut self.settings, &keys);
            }
            None => (),
        }
    }

    /// The title, where the mode takes one, and the workspace.
    pub(super) fn save_card(&mut self, ui: &mut Ui, f: &mut Form) {
        let title = if self.custom { "Title and workspace" } else { "Workspace" };
        let hit = section(ui, title, f.layout.open("save"), &[], |ui| {
            if self.custom {
                line(ui, &mut self.settings, &self.operation, "title", "Title");
            }
            self.workspace(ui, f);
        });
        if hit.is_some() {
            f.layout.flip("save");
        }
    }

    /// Where Suno keeps the result.
    pub(super) fn workspace(&mut self, ui: &mut Ui, f: &mut Form) {
        ui.horizontal_wrapped(|ui| {
            let name = self.named("workspace_id");
            ui.label(format!("Save to · {}", name.as_deref().unwrap_or("Suno default")));
            help::info(ui, "Save to", help::text("", "workspace_id"));
            if action(ui, "Select workspace", f.unlisted("workspaces-list")) {
                f.library(json!({"action":"workspaces"}));
            }
            if name.is_some() && action(ui, "Use default workspace", None) {
                put(&mut self.settings, "workspace_id", String::new());
            }
        });
        f.close_picker |= self.chooser(ui, f, &["workspaces"]);
    }

    /// The row that shows the settings most songs leave alone.
    pub(super) fn details(&mut self, ui: &mut Ui) {
        let fold = disclosure(ui, "Model, voice and workspace IDs", self.advanced);
        show_focus(ui, &fold);
        if fold.clicked() {
            self.advanced = !self.advanced;
        }
        if self.advanced {
            self.detail_fields(ui);
        }
    }
}

/// Tempo and scale of the open project as chips for the field `key`.
fn project_chips(ui: &mut Ui, v: &mut Value, key: &str, project: Option<&Context>) {
    let Some(project) = project else { return };
    ui.horizontal_wrapped(|ui| {
        note(ui, "Project");
        for term in project.terms() {
            let on = has_term(text_of(v, key), &term);
            let added = chip(ui, &term, &format!("From project: {term}"), on)
                .on_hover_text("From the project file. The audio is not analyzed.");
            if added.clicked() {
                let next = flip_term(text_of(v, key), &term);
                put(v, key, next);
            }
        }
    });
}

/// The button that opens the drafting row and the row itself. The text to put in the field.
fn draft_row(ui: &mut Ui, f: &mut Form, (key, noun): (&'static str, &str), song: &Value) -> Option<String> {
    let name =
        if text_of(song, key).trim().is_empty() { format!("Write {noun}…") } else { format!("Improve {noun}…") };
    let toggle = chip(ui, &name, &name, f.writing.is_open(key))
        .on_hover_text("Codex, Claude or OpenRouter works from the fields of this form. You read the request first.");
    show_focus(ui, &toggle);
    if toggle.clicked() {
        f.writing.toggle(key);
    }
    match f.writing.panel(ui, (key, noun), song, f.project, f.busy)? {
        writing::Ask::Send(command, p) => {
            f.send = Some((command, p));
            None
        }
        writing::Ask::Use(text) => Some(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_are_counted_and_an_open_bracket_is_found() {
        assert_eq!(lyric_shape("[Verse]\nOne\nTwo\n\n[Chorus]\nThree"), (2, 3, None));
        assert_eq!(lyric_shape("[Verse\nOne"), (0, 1, Some(1)));
        assert_eq!(lyric_shape("[soft] One"), (0, 1, None));
        assert_eq!(with_section("One\n\n", "Chorus"), "One\n\n[Chorus]\n");
        assert_eq!(with_section("", "Verse"), "[Verse]\n");
    }
}
