// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Idea threads for each open project, kept in memory. The open thread's draft lives in the
//! workspace. The others wait here.
use super::*;
use std::collections::HashMap;

const MAX_THREADS: usize = 12;

struct Draft {
    goal: String,
    level: Option<(u32, String, f64)>,
    focus: Option<Focus>,
    options: Option<TaskOptions>,
    provider: usize,
}

struct Thread {
    name: String,
    draft: Option<Draft>,
}

struct Song {
    active: usize,
    threads: Vec<Thread>,
}

impl Default for Song {
    fn default() -> Self {
        Self { active: 0, threads: vec![Thread { name: "Arrangement".into(), draft: None }] }
    }
}

#[derive(Default)]
pub(super) struct Threads {
    // The session identity keeps a project opened in the same tab from inheriting drafts.
    songs: HashMap<Option<Target>, Song>,
    rename: Option<String>,
}

impl Threads {
    /// The open thread's index, which receipts carry. Threads are never removed from a song.
    pub(super) fn active(&self, song: Option<Target>) -> usize {
        self.songs.get(&song).map_or(0, |s| s.active)
    }

    pub(super) fn retain(&mut self, open: impl Fn(Target) -> bool) {
        self.songs.retain(|target, _| target.is_none_or(&open));
    }

    fn finish_rename(&mut self, song: Option<Target>) {
        if let Some(name) = self.rename.take()
            && !name.trim().is_empty()
            && let Some(song) = self.songs.get_mut(&song)
            && let Some(thread) = song.threads.get_mut(song.active)
        {
            thread.name = name.trim().to_owned();
        }
    }
}

impl Engineer {
    fn park_thread(&mut self) {
        let w = &mut self.workspace;
        w.threads.finish_rename(w.current);
        let draft = Draft {
            goal: std::mem::take(&mut w.goal),
            level: w.level_draft.take(),
            focus: w.focus.take(),
            options: w.cli_options.clone(),
            provider: self.provider,
        };
        let song = w.threads.songs.entry(w.current).or_default();
        if let Some(thread) = song.threads.get_mut(song.active) {
            thread.draft = Some(draft);
        }
        w.consent = false;
        w.dictating = false;
    }

    /// A thread opened for the first time keeps the provider and model already chosen.
    fn restore_thread(&mut self) {
        let w = &mut self.workspace;
        let song = w.threads.songs.entry(w.current).or_default();
        let Some(draft) = song.threads.get_mut(song.active).and_then(|t| t.draft.take()) else { return };
        w.goal = draft.goal;
        w.level_draft = draft.level;
        w.focus = draft.focus;
        w.cli_options = draft.options;
        if self.provider != draft.provider {
            self.provider = draft.provider;
            self.consent = false;
        }
    }

    pub(super) fn open_project_threads(&mut self, active: Option<Target>) {
        self.park_thread();
        if self.workspace.current != active {
            self.workspace.handoff.reset_project();
            if self.workspace.t3_mode {
                self.workspace.switch_mode(false, false);
            }
        }
        self.workspace.current = active;
        self.restore_thread();
    }

    pub(super) fn open_thread(&mut self, index: usize) {
        let w = &mut self.workspace;
        let song = w.threads.songs.entry(w.current).or_default();
        if index == song.active || index >= song.threads.len() {
            return;
        }
        self.park_thread();
        let w = &mut self.workspace;
        w.threads.songs.entry(w.current).or_default().active = index;
        self.restore_thread();
    }

    pub(super) fn new_thread(&mut self) {
        let w = &mut self.workspace;
        let song = w.threads.songs.entry(w.current).or_default();
        let index = song.threads.len();
        if index < MAX_THREADS {
            song.threads.push(Thread { name: format!("Idea {}", index + 1), draft: None });
            self.open_thread(index);
        }
    }

    pub(super) fn thread_bar(&mut self, ui: &mut Ui) {
        // The mix review shares the provider choice while it waits for an answer.
        let ready = self.waiting.is_none();
        let w = &mut self.workspace;
        let song = w.threads.songs.entry(w.current).or_default();
        let active = song.active;
        let mut open = None;
        let mut add = false;
        let mut rename = false;
        // As tall as the icons from the start, so the names sit on their middle line.
        ui.spacing_mut().interact_size.y = composer::ICON_ROW;
        ui.horizontal_wrapped(|ui| {
            for (index, thread) in song.threads.iter().enumerate() {
                composer::wrap_for(ui, &thread.name);
                ui.push_id(index, |ui| {
                    let label = format!("Thread {}", thread.name);
                    let choice =
                        ui.add_enabled_ui(ready, |ui| choice_word(ui, &thread.name, &label, index == active)).inner;
                    show_focus(ui, &choice);
                    if choice.clicked() {
                        open = Some(index);
                    }
                });
            }
            let room = song.threads.len() < MAX_THREADS;
            let idea = Action::NewIdea.draw(ui, ready && room).on_disabled_hover_text(if room {
                "Wait for the mix review to finish"
            } else {
                "This project has the most threads it can hold"
            });
            add = idea.clicked();
            rename = Action::Rename.draw(ui, true).clicked();
        });
        if rename && w.threads.rename.is_none() {
            w.threads.rename = song.threads.get(active).map(|t| t.name.clone());
        }
        if let Some(name) = &mut w.threads.rename {
            let field = text_input(
                ui,
                egui::TextEdit::singleline(name).desired_width(ui.available_width().min(220.)).char_limit(24),
            );
            field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Thread name"));
            show_focus(ui, &field);
            if rename {
                field.request_focus();
            } else if field.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    w.threads.rename = None;
                } else {
                    w.threads.finish_rename(w.current);
                }
            }
        }
        if add {
            self.new_thread();
        } else if let Some(index) = open {
            self.open_thread(index);
        }
    }
}
