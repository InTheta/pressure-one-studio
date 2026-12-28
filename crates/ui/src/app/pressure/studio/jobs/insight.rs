// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What Suno can say about a finished song in the account: its analysis, the words it sings and
//! the answer to one question. All of it is text about that song. It never hears the project and
//! makes no lyrics and no stems.
use super::cards::{chip, flip_term, has_term};
use super::*;
use panel::action;

const QUESTION: &str =
    "Describe the genre, tempo, instruments, vocal character and production of this song as one short style prompt.";

#[derive(Default)]
pub(super) struct Insight {
    open: bool,
    /// A song typed here, when the request has none of its own.
    typed: String,
    question: Option<String>,
    /// The song that the results below are about.
    song: String,
    /// The question Suno is still answering.
    listening: Option<String>,
    answer: String,
    analysis: Value,
    words: String,
}

/// The words of an alignment, in order. Suno keeps line breaks inside them.
fn sung(words: &Value) -> String {
    let mut text = String::new();
    for word in words.as_array().into_iter().flatten().take(8000) {
        let Some(word) = word.as_str().or_else(|| word["word"].as_str()).or_else(|| word["text"].as_str()) else {
            continue;
        };
        if !text.is_empty() && !text.ends_with(char::is_whitespace) && !word.starts_with(char::is_whitespace) {
            text.push(' ');
        }
        text.push_str(word);
    }
    text.trim().chars().take(10000).collect()
}

fn listed(account: &Value, tool: &str) -> Option<&'static str> {
    (account.is_object() && !account["tools"].as_array().is_some_and(|tools| tools.iter().any(|t| t == tool)))
        .then_some("Not offered to this Suno account")
}

/// What the row asks its card to do.
pub(super) enum Ask {
    Send(Value),
    Style(String),
    Lyrics(String),
}

impl Insight {
    /// Starts a read about `song`. Results of another song are dropped.
    pub(super) fn begin(&mut self, action: &str, p: &Value) {
        if let Some(song) = p["audio_id"].as_str()
            && self.song != song
        {
            self.song = song.into();
            self.listening = None;
            self.answer.clear();
            self.words.clear();
            self.analysis = Value::Null;
        }
        if action == "listen" {
            self.listening = None;
            self.answer.clear();
        }
    }

    pub(super) fn finish(&mut self, op: &str, v: &Value) {
        match op {
            "suno_analysis" => self.analysis = v["data"].clone(),
            "suno_alignment" => self.words = sung(&v["data"]["words"]),
            "suno_listen" | "suno_listen_wait" => {
                self.listening = None;
                match v["status"].as_str() {
                    Some("processing") => self.listening = v["listen_id"].as_str().map(str::to_owned),
                    Some("complete") => self.answer = v["answer"].as_str().unwrap_or_default().into(),
                    _ => (),
                }
            }
            _ => (),
        }
    }

    #[cfg(test)]
    pub(super) fn waiting(&self) -> bool {
        self.listening.is_some()
    }

    /// One line of the analysis: only what Suno reported.
    pub(super) fn brief_notes(&self, current: &Value) -> Option<String> {
        let source = current["audio_id"]
            .as_str()
            .or_else(|| current["suno"]["song_id"].as_str())
            .or_else(|| current["suno"]["reference_audio_ids"][0].as_str());
        if self.song.is_empty() || source != Some(self.song.as_str()) {
            return None;
        }
        let mut facts = self.facts();
        facts.extend(self.terms());
        (!facts.is_empty()).then(|| format!("Suno source analysis: {}", facts.join(", ")))
    }

    fn facts(&self) -> Vec<String> {
        let a = &self.analysis;
        let mut facts = Vec::new();
        facts.extend(a["bpm"].as_f64().map(|bpm| format!("{} BPM", (bpm * 10.).round() / 10.)));
        for key in ["key", "time_signature"] {
            facts.extend(a[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned));
        }
        facts
    }

    fn terms(&self) -> Vec<String> {
        let lists = ["terms", "labels"].into_iter().flat_map(|key| self.analysis[key].as_array().into_iter().flatten());
        let mut terms: Vec<String> = Vec::new();
        for term in lists {
            let name = term.as_str().or_else(|| term["name"].as_str()).or_else(|| term["label"].as_str());
            if let Some(name) = name.map(str::trim).filter(|s| !s.is_empty() && s.len() <= 60 && !s.contains(','))
                && !terms.iter().any(|t| t.eq_ignore_ascii_case(name))
            {
                terms.push(name.into());
            }
        }
        terms.truncate(16);
        terms
    }

    /// The folded row in the Styles card. `from` is the song the request already names.
    pub(super) fn panel(
        &mut self,
        ui: &mut Ui,
        from: Option<(&str, &str)>,
        style: &str,
        account: &Value,
        busy: bool,
    ) -> Option<Ask> {
        let fold = crate::kit::controls::disclosure(ui, "Learn from a Suno song", self.open);
        show_focus(ui, &fold);
        if fold.clicked() {
            self.open = !self.open;
        }
        if !self.open {
            return None;
        }
        ui.small("Reads a finished song in your Suno account. It cannot hear this project.");
        let song = if let Some((id, name)) = from {
            ui.label(format!("Song · {}", if name.is_empty() { id } else { name })).on_hover_text(id);
            id.to_owned()
        } else {
            let id = text_input(
                ui,
                egui::TextEdit::singleline(&mut self.typed)
                    .desired_width(ui.available_width())
                    .char_limit(128)
                    .hint_text("Suno song ID"),
            );
            id.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Song to learn from"));
            self.typed.trim().to_owned()
        };
        let wait = busy
            .then_some("Wait for the current operation")
            .or(song.is_empty().then_some("Enter a Suno song ID first"));
        let mut ask = None;
        let mut send = |action: &str, p: Value| {
            let mut p = p;
            p["action"] = json!(action);
            ask = Some(Ask::Send(p));
        };
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Read analysis", wait.or_else(|| listed(account, "audio-analysis"))) {
                send("analysis", json!({"audio_id":song}));
            }
            if action(ui, "Read sung words", wait.or_else(|| listed(account, "audio-lyrics-alignment"))) {
                send("alignment", json!({"audio_id":song}));
            }
        });
        let question = self.question.get_or_insert_with(|| QUESTION.into());
        let edit = text_area(
            ui,
            egui::TextEdit::multiline(question).desired_width(ui.available_width()).desired_rows(2).char_limit(2000),
        );
        edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Question for Suno"));
        let empty = question.trim().is_empty().then_some("Enter a question first");
        ui.small("Suno receives this question. It is free and counts toward a usage limit.");
        let about = !song.is_empty() && self.song == song;
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Ask Suno", wait.or(empty).or_else(|| listed(account, "audio-listen"))) {
                send("listen", json!({"audio_id":song,"question":question.trim()}));
            }
            if about
                && let Some(id) = &self.listening
                && action(ui, "Check for the answer", wait.or_else(|| listed(account, "audio-listen-wait")))
            {
                send("listen_wait", json!({"listen_id":id}));
            }
        });
        if !about {
            return ask;
        }
        let (facts, terms) = (self.facts(), self.terms());
        if !(facts.is_empty() && terms.is_empty()) {
            ui.small("From Suno's analysis of that song");
            ui.horizontal_wrapped(|ui| {
                for term in facts.iter().chain(&terms) {
                    if chip(ui, term, &format!("Style from song: {term}"), has_term(style, term)).clicked() {
                        ask = Some(Ask::Style(flip_term(style, term)));
                    }
                }
            });
        }
        if !self.answer.is_empty() {
            ui.separator();
            ui.strong("Suno's answer");
            ui.label(&self.answer);
            if action(ui, "Use answer as style", None) {
                // A style is one field of a request. The rest of a long answer is not cut silently.
                ask = Some(Ask::Style(self.answer.clone()));
            }
        }
        if !self.words.is_empty() {
            ui.separator();
            ui.strong("Words Suno hears in that song");
            egui::ScrollArea::vertical().id_salt("sung-words").max_height(110.).show(ui, |ui| ui.label(&self.words));
            if action(ui, "Use as lyrics", None) {
                ask = Some(Ask::Lyrics(self.words.clone()));
            }
        }
        ask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_belong_to_the_song_that_was_asked_about() {
        let mut i = Insight::default();
        i.begin("listen", &json!({"audio_id":"one"}));
        i.finish("suno_listen", &json!({"status":"processing","listen_id":"q1"}));
        assert_eq!(i.listening.as_deref(), Some("q1"));
        i.begin("listen_wait", &json!({"listen_id":"q1"}));
        i.finish("suno_listen_wait", &json!({"status":"complete","listen_id":"q1","answer":"Slow soul"}));
        assert_eq!((i.answer.as_str(), i.listening.is_none()), ("Slow soul", true));
        i.begin("analysis", &json!({"audio_id":"two"}));
        assert!(i.answer.is_empty());
    }

    #[test]
    fn only_reported_facts_become_terms() {
        let mut i = Insight::default();
        assert!(i.facts().is_empty() && i.terms().is_empty());
        i.finish(
            "suno_analysis",
            &json!({"data":{"bpm":123.96,"key":"F# minor","time_signature":null,
                "terms":["house","House",{"name":"warm"}, 4],"labels":["a, b"]}}),
        );
        assert_eq!(i.facts(), ["124 BPM", "F# minor"]);
        assert_eq!(i.terms(), ["house", "warm"]);
    }

    #[test]
    fn sung_words_keep_their_lines() {
        assert_eq!(sung(&json!([{"word":"Down"},{"word":"the"},{"word":"road\n"},"again", 3])), "Down the road\nagain");
        assert_eq!(sung(&Value::Null), "");
    }
}
