// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! File and download decisions from the native song browser only.
use super::*;

impl App {
    /// The song ID, display title and whether the user requested a credit review.
    pub fn take_suno_audio_choice(&mut self) -> Option<(String, String, bool)> {
        self.engineer.explorer.audio_choice.take()
    }

    /// A picked file, or None only after the native download confirmation.
    pub fn accept_suno_audio_choice(&mut self, id: &str, file: Option<&std::path::Path>) {
        let key = format!("{REMOTE_SONG}{id}");
        let e = &mut self.engineer.explorer;
        if e.shown != Some("suno") || self.browser.studio.songs.get(&key).is_none_or(|s| s != id) {
            return;
        }
        if file.is_none() && !e.remote.refused.get(id).is_some_and(|(code, _)| code == "audio_locked") {
            return;
        }
        let Some(item) = self.browser.studio.entries.iter().find(|r| r.item.key == key).map(|r| r.item.clone()) else {
            return;
        };
        let studio = &mut self.engineer.studio;
        if let Err(error) = browser_view::can_preview(&self.projects).and_then(|()| studio.play_choice(id, file)) {
            self.browser.studio.message = error;
            return;
        }
        e.remote.refused.remove(id);
        e.adding = None;
        self.browser.select(vec![item]);
        self.browser.selection_changed = false;
        self.browser.studio.details = false;
        browser_view::stop_preview(&mut self.browser, &mut self.projects);
        e.rebuild(&mut self.browser, studio);
    }
}
