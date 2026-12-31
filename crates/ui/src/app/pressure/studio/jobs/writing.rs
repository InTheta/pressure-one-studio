// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Text suggestions stay separate from the reviewed song until applied. A request holds the
//! brief on screen and nothing else: project facts join it only when the musician adds them.
use super::cards::{chip, picker};
use super::*;
use panel::action;

const BRIEF: usize = 2000;
const ROUTER: &str = "OpenRouter";
/// The writers the worker may offer, and who pays for a draft.
const WRITERS: [(&str, &str); 3] = [
    ("Codex", "Sends only this brief to Codex. Uses your Codex plan and its default model."),
    ("Claude Code", "Sends only this brief to Claude Code. Uses your Claude plan and its default model."),
    (ROUTER, "Sends only this brief to OpenRouter. Each draft costs credits."),
];

#[derive(Default)]
pub(super) struct Writing {
    /// The card whose drafting row is open.
    open: Option<&'static str>,
    /// The card `brief` is for. The briefs of the other cards wait in `parked`.
    card: &'static str,
    brief: String,
    /// The brief as the form filled it in. It follows the form until the musician edits it.
    filled: String,
    parked: BTreeMap<&'static str, (String, String)>,
    field: String,
    suggestion: String,
    /// What the worker says it can write with. `Null` until it has been asked.
    offers: Value,
    writer: Option<&'static str>,
    model: String,
}

/// A model ID as OpenRouter writes them ("vendor/model"), a fine-tuned one included.
pub(super) fn model_error(model: &str) -> Option<&'static str> {
    if model.is_empty() {
        return None;
    }
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b':');
    let valid = model.len() <= 96
        && !model.starts_with('-')
        && model.bytes().all(plain)
        && model.split_once('/').is_some_and(|(vendor, name)| !vendor.is_empty() && !name.is_empty());
    (!valid).then_some("Enter an OpenRouter model ID such as vendor/model")
}

/// The start of `text`, at most `limit` characters, and whether some was left out.
fn start(text: &str, limit: usize) -> (&str, bool) {
    match text.char_indices().nth(limit) {
        Some((end, _)) => (text.get(..end).unwrap_or_default().trim_end(), true),
        None => (text, false),
    }
}

/// A brief for `field` from what the same form says, and whether its text is there in full.
/// Fields the other mode keeps are not read. Empty when the form says nothing yet.
fn compose(field: &str, noun: &str, song: &Value) -> (String, bool) {
    let text = |key: &str| song[key].as_str().map(str::trim).filter(|text| !text.is_empty());
    let instrumental = field != "lyrics" && song["instrumental"] == true;
    let (facts, limit): (&[(&str, &str, usize)], _) = match field {
        "lyrics" => (&[("title", "Title", 120), ("style", "Style", 400), ("negative_style", "Avoid", 200)], 5000),
        "style" => (&[("title", "Title", 120), ("negative_style", "Avoid", 200), ("lyrics", "Lyrics", 600)], 1000),
        _ => (&[], 3000),
    };
    let mut lines: Vec<_> = facts
        .iter()
        .filter(|(key, ..)| !(instrumental && *key == "lyrics"))
        .filter_map(|(key, name, most)| text(key).map(|text| format!("{name}: {}", start(text, *most).0)))
        .collect();
    if instrumental {
        lines.push("Instrumental, no vocals.".into());
    }
    let current = text(field);
    if lines.is_empty() && current.is_none() {
        return (String::new(), true);
    }
    let task = if current.is_some() { "Improve the" } else { "Write the" };
    lines.insert(0, format!("{task} {noun} of this song in at most {limit} characters."));
    let mut brief = lines.join("\n");
    let Some(current) = current else { return (brief, true) };
    brief.push_str("\nCurrent text:\n");
    let (kept, cut) = start(current, BRIEF.saturating_sub(brief.chars().count()));
    brief.push_str(kept);
    (brief, !cut)
}

/// What the drafting row asks its card to do.
pub(super) enum Ask {
    /// Run a command of the generation surface.
    Send(&'static str, Value),
    /// Put the suggestion into the field, in place of its words.
    Use(String),
}

impl Writing {
    /// Takes the writers named in a worker's `status` or key check. Asking starts no provider.
    pub(super) fn observe(&mut self, status: &Value) {
        if status["writing"].is_object() && self.offers != status["writing"] {
            self.offers = status["writing"].clone();
        }
    }

    /// The reply to a key check. One that names no writers settles that there is OpenRouter alone.
    pub(super) fn observe_check(&mut self, reply: &Value) {
        self.observe(reply);
        if reply["ok"] == true && self.offers.is_null() {
            self.offers = json!({});
        }
    }

    fn offered(&self, name: &str) -> bool {
        // A worker that names no writers has OpenRouter alone.
        self.offers["providers"].as_array().map_or(name == ROUTER, |list| list.iter().any(|p| p == name))
    }

    fn writer(&self) -> &'static str {
        self.writer.filter(|name| self.offered(name)).unwrap_or(ROUTER)
    }

    pub(super) fn toggle(&mut self, field: &'static str) {
        if self.open == Some(field) {
            self.open = None;
        } else {
            self.show(field);
        }
    }

    /// Opens the row of `field` with the brief that belongs to it.
    fn show(&mut self, field: &'static str) {
        self.open = Some(field);
        if self.card != field {
            let next = self.parked.remove(field).unwrap_or_default();
            let last = (std::mem::replace(&mut self.brief, next.0), std::mem::replace(&mut self.filled, next.1));
            self.parked.insert(std::mem::replace(&mut self.card, field), last);
        }
    }

    pub(super) fn start_lyrics(&mut self, description: &str) {
        self.show("lyrics");
        // A brief the user has edited takes precedence over the Simple form.
        if (self.brief.trim().is_empty() || self.brief == self.filled) && !description.trim().is_empty() {
            self.brief = description.trim().chars().take(BRIEF).collect();
            self.filled.clear();
        }
    }

    pub(super) fn is_open(&self, field: &str) -> bool {
        self.open == Some(field)
    }

    fn add(&mut self, text: &str) {
        if !self.brief.trim().is_empty() {
            self.brief.push('\n');
        }
        self.brief.push_str(text);
        self.brief = self.brief.chars().take(BRIEF).collect();
    }

    #[cfg(test)]
    pub(super) fn receive_for_test(&mut self, field: &str, text: &str) {
        self.field = field.into();
        self.suggestion = text.into();
    }

    fn request(&self, field: &str) -> Value {
        let writer = self.writer();
        let mut p = json!({"brief":self.brief.trim(),"field":field,"accept_cost":true,"provider":writer});
        if writer == ROUTER && !self.model.is_empty() && self.offers["models"] == true {
            p["model"] = json!(self.model);
        }
        p
    }

    /// The drafting row of the card for `field` (`noun` in words) in the form `song`.
    pub(super) fn panel(
        &mut self,
        ui: &mut Ui,
        (field, noun): (&'static str, &str),
        song: &Value,
        project: Option<&Context>,
        busy: bool,
    ) -> Option<Ask> {
        if !self.is_open(field) {
            return None;
        }
        ui.separator();
        let mut ask = None;
        let current = song[field].as_str().unwrap_or_default();
        let (form, whole) = compose(field, noun, song);
        if self.brief == self.filled && self.filled != form {
            self.brief.clone_from(&form);
            self.filled.clone_from(&form);
        }
        ui.horizontal_wrapped(|ui| {
            let names: Vec<_> = WRITERS.iter().map(|w| w.0).filter(|name| self.offered(name)).collect();
            let writer = self.writer();
            let at = names.iter().position(|name| *name == writer);
            if let Some(index) = picker(ui, ("Draft with", writer, writer), 118., "Who writes the draft", &names, at) {
                self.writer = names.get(index).copied();
            }
            if self.offers.is_null()
                && action(ui, "Find Codex and Claude", busy.then_some("Wait for the current operation"))
            {
                // Asks the local worker. No provider is contacted.
                ask = Some(Ask::Send("studio.generationLibrary", json!({"action":"lyria_key"})));
            }
        });
        let writer = self.writer();
        if writer == ROUTER {
            crate::app::pressure::router_settings_button(ui);
        }
        if writer == ROUTER && self.offers["models"] == true {
            let hint = self.offers["default_model"]
                .as_str()
                .map_or_else(|| "Default or vendor/model".to_owned(), |name| format!("Default: {name}"));
            let field = text_input(
                ui,
                egui::TextEdit::singleline(&mut self.model)
                    .desired_width(ui.available_width())
                    .char_limit(96)
                    .hint_text(hint),
            );
            field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Writing model ID"));
        }
        let brief = text_area(
            ui,
            egui::TextEdit::multiline(&mut self.brief)
                .desired_width(ui.available_width())
                .desired_rows(3)
                .char_limit(BRIEF)
                .hint_text("Theme, mood, language or instruments…"),
        );
        brief.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Writing brief"));
        if self.brief == form && !whole {
            ui.colored_label(
                crate::kit::element::warning_ink(),
                format!("Only the start of the {noun} fits in the request. Replace takes the place of all of it."),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if self.brief != form && !form.is_empty() && action(ui, "Fill from the form", None) {
                self.brief.clone_from(&form);
                self.filled.clone_from(&form);
            }
            if let Some(project) = project {
                let summary = project.summary();
                let there = self.brief.contains(&summary);
                if chip(ui, "+ Project details", "Add project details to the brief", there)
                    .on_hover_text(format!("{summary}\nFrom the project file. The audio is not analyzed."))
                    .clicked()
                    && !there
                {
                    self.add(&summary);
                }
            }
            let current = current.trim();
            let there = !current.is_empty() && self.brief.contains(current);
            if !current.is_empty()
                && chip(ui, "+ Current text", "Add the current text to the brief", there)
                    .on_hover_text("Ask for a revision of what is in the field")
                    .clicked()
                && !there
            {
                self.add(&format!("Revise this:\n{current}"));
            }
        });
        if let Some((_, terms)) = WRITERS.iter().find(|w| w.0 == writer) {
            ui.small(*terms);
        }
        let model = model_error(&self.model).filter(|_| writer == ROUTER && self.offers["models"] == true);
        let reason = busy
            .then_some("Wait for the current operation")
            .or(self.brief.trim().is_empty().then_some("Enter a brief first"))
            .or(model);
        if let Some(model) = model {
            ui.colored_label(crate::kit::element::warning_ink(), model);
        }
        if action(ui, &format!("Draft {noun} with {writer}"), reason) {
            ask = Some(Ask::Send("studio.generationWrite", self.request(field)));
        }
        if self.field != field || self.suggestion.is_empty() {
            return ask;
        }
        ui.separator();
        ui.strong("Suggestion");
        ui.label(&self.suggestion);
        ui.horizontal_wrapped(|ui| {
            if action(ui, &format!("Replace {noun}"), None) {
                ask = Some(Ask::Use(std::mem::take(&mut self.suggestion)));
            }
            if action(ui, "Discard suggestion", None) {
                self.suggestion.clear();
            }
        });
        ask
    }
}

impl Studio {
    /// The writers in the status that Agents keeps, so Create need not ask again.
    pub(in crate::app::pressure) fn observe_writers(&mut self, status: Option<&Value>) {
        if let Some(status) = status {
            self.jobs.writing.observe(status);
        }
    }

    pub(super) fn request_writing(&mut self, p: &Value) -> Result<(), String> {
        let brief = p["brief"].as_str().unwrap_or("").trim();
        let field = match p["field"].as_str() {
            Some("lyrics") => "lyrics",
            Some("style") => "style",
            Some("description") => "description",
            _ => "",
        };
        if p["accept_cost"] != true || field.is_empty() || brief.is_empty() || brief.chars().count() > BRIEF {
            return Err("Enter a brief and authorize one text request".into());
        }
        let mut request = json!({"op":"studio_writing","field":field,"brief":brief,"accept_cost":true});
        let writer = p["provider"].as_str().unwrap_or(ROUTER);
        if !self.jobs.writing.offered(writer) {
            return Err(format!("This worker cannot draft with {writer}"));
        }
        if p["provider"].is_string() {
            request["provider"] = json!(writer);
        }
        if let Some(model) = p["model"].as_str() {
            if writer != ROUTER {
                return Err("Only OpenRouter takes a model ID".into());
            }
            if let Some(error) = model_error(model) {
                return Err(error.into());
            }
            request["model"] = json!(model);
        }
        self.jobs.send(request)?;
        let w = &mut self.jobs.writing;
        w.show(field);
        w.brief = brief.into();
        w.field = field.into();
        w.suggestion.clear();
        self.status = "Drafting a suggestion…".into();
        Ok(())
    }

    pub(super) fn finish_writing(&mut self, v: &Value) -> Result<(), String> {
        let w = &mut self.jobs.writing;
        let text = v["text"].as_str().filter(|s| !s.trim().is_empty()).ok_or("No suggestion returned")?;
        w.suggestion = text.into();
        self.jobs.result = json!({"field":w.field,"text":text});
        for key in ["provider", "model"] {
            if v[key].is_string() {
                self.jobs.result[key] = v[key].clone();
            }
        }
        self.status = "Suggestion ready. Your song is unchanged.".into();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestions_do_not_change_a_reviewed_song() {
        let mut studio = Studio::default();
        studio.set_destination(Some((1, 1)), "Song");
        studio.draft_job(&json!({"provider":"suno","mode":"custom","suno":{"style":"folk"}})).unwrap();
        let before = studio.editor_request();
        assert!(studio.request_writing(&json!({"brief":"summer","field":"style"})).is_err());
        studio.jobs.writing.field = "style".into();
        studio.finish_job("studio_writing", json!({"ok":true,"text":"piano"})).unwrap();
        assert_eq!(studio.editor_request(), before);
        assert_eq!(studio.generation_snapshot()["result"]["text"], "piano");
        assert_eq!(studio.jobs.current.unwrap()["state"], "draft");
    }

    #[test]
    fn only_writers_the_worker_names_are_offered_and_models_go_to_openrouter() {
        let mut studio = Studio::default();
        let mut p = json!({"brief":"rain","field":"lyrics","accept_cost":true,"provider":"Codex"});
        assert!(studio.request_writing(&p).is_err(), "nothing has said Codex can write");
        let w = &mut studio.jobs.writing;
        w.writer = Some("Codex");
        assert_eq!(w.writer(), ROUTER);
        w.observe(&json!({"writing":{"providers":["Codex","Claude Code","OpenRouter"],"models":true}}));
        assert_eq!(w.writer(), "Codex");
        w.brief = " rain ".into();
        w.model = "me/tuned:v2".into();
        assert_eq!(w.request("lyrics"), p);
        w.writer = Some(ROUTER);
        assert_eq!(w.request("lyrics")["model"], "me/tuned:v2");
        p["model"] = json!("me/tuned:v2");
        assert!(studio.request_writing(&p).is_err(), "a CLI writer takes no model");
        assert!(!studio.jobs.busy());
    }

    #[test]
    fn opening_lyrics_again_preserves_an_edited_brief() {
        let mut w = Writing::default();
        w.start_lyrics("Rain on glass");
        assert_eq!(w.brief, "Rain on glass");
        w.brief = "Only the chorus".into();
        w.toggle("description");
        w.start_lyrics("New idea");
        assert_eq!(w.brief, "Only the chorus");
        assert!(w.is_open("lyrics"));
    }

    #[test]
    fn a_brief_is_filled_from_the_fields_its_mode_uses() {
        let song = json!({"title":"Harbor","style":"slow folk","negative_style":"brass","lyrics":"[Verse]\nRain",
            "description":"private"});
        let (lyrics, whole) = compose("lyrics", "lyrics", &song);
        assert!(whole);
        assert_eq!(
            lyrics,
            "Improve the lyrics of this song in at most 5000 characters.\nTitle: Harbor\nStyle: slow folk\n\
             Avoid: brass\nCurrent text:\n[Verse]\nRain"
        );
        let (style, _) = compose("style", "style", &json!({"instrumental":true,"lyrics":"Kept","title":"Harbor"}));
        assert!(style.starts_with("Write the style") && style.contains("no vocals") && !style.contains("Kept"));
        let (description, _) = compose("description", "description", &song);
        assert!(!description.contains("Harbor"), "Advanced fields stay out of Simple");
        assert_eq!(compose("lyrics", "lyrics", &json!({"description":"private"})), (String::new(), true));
        let (long, whole) = compose("lyrics", "lyrics", &json!({"lyrics":"é".repeat(3000)}));
        assert!(!whole);
        assert_eq!(long.chars().count(), BRIEF);
    }

    #[test]
    fn each_card_keeps_a_brief_of_its_own() {
        let mut w = Writing::default();
        w.toggle("lyrics");
        w.brief = "About rain".into();
        w.toggle("style");
        assert!(w.is_open("style") && w.brief.is_empty());
        w.toggle("lyrics");
        assert_eq!(w.brief, "About rain");
        w.toggle("lyrics");
        assert!(!w.is_open("lyrics"));
    }

    #[test]
    fn a_model_id_names_a_vendor_and_cannot_be_an_option() {
        for good in ["", "qwen/qwen3.7-flash", "me/ft:base:run-1"] {
            assert_eq!(model_error(good), None, "{good}");
        }
        for bad in ["gpt-5", "-x/y", "a/", "/b", "a b/c", &format!("a/{}", "b".repeat(96))] {
            assert!(model_error(bad).is_some(), "{bad}");
        }
    }
}
