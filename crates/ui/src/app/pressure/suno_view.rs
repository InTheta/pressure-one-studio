// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Suno view: the song form in the room of the timeline and the mixer, and everything that can
//! be dropped on it. The editor behind it keeps its panels, scroll and zoom, as nothing here sets them.
use super::studio::{Carried, pasted_files};
use crate::app::{App, Carry, CarryFrom, PickField, browser_panel::drag_out_files, drops::pill};
use crate::interaction::drop::{BrowserItem, ItemKind};
use egui::{Context, Pos2, Rect, Ui, vec2};
use std::path::{Path, PathBuf};
use suhina_engine::model::{ClipId, LaneData, TrackId};

/// A file that opens as a project wherever it is dropped.
fn opens(path: &Path) -> bool {
    let is = |ext: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext));
    ["als", "flp", "p1copy", "dawproject", "zip"].into_iter().any(is) || suhina_session::is_project_file(path)
}

impl App {
    fn suno_takes_drops(&self) -> bool {
        self.engineer.creating() && !self.dialog_holds_actions() && !self.settings_open && !self.missing.open
    }

    /// Browser rows as Suno would take them. A song of the account goes by its ID, here or not.
    fn suno_items(&self, items: &[BrowserItem]) -> Carried {
        let songs = &self.browser.studio.songs;
        let known: Vec<_> =
            items.iter().filter_map(|item| Some((songs.get(&item.key)?.clone(), item.name.clone()))).collect();
        if !items.is_empty() && known.len() == items.len() {
            return Carried::Songs(known);
        }
        let files = drag_out_files(items);
        if !items.is_empty() && files.len() == items.len() {
            return Carried::Files(files);
        }
        let other = items.iter().find(|item| item.kind != ItemKind::Sample);
        Carried::Refused(match other.map(|item| (item.kind, item.name.as_str())) {
            Some((ItemKind::Folder, name)) => format!("{name} is a folder. Drop one WAV or MP3."),
            Some((ItemKind::Midi, name)) => format!("{name} is MIDI. Suno takes WAV or MP3."),
            Some((_, name)) => format!("{name} is not audio. Suno takes WAV or MP3."),
            None => "This row has no file on this computer.".into(),
        })
    }

    fn suno_clip(&self, carry: &Carry) -> Carried {
        let CarryFrom::Arrangement { clip, .. } = carry.from else {
            return Carried::Refused(
                "Launcher clips cannot go to Suno directly. Copy the clip to the Arrangement first.".into(),
            );
        };
        let audio = self.session().is_some_and(|s| {
            let project = s.project();
            project
                .clip(clip)
                .and_then(|clip| project.content(clip.content))
                .is_some_and(|content| content.lanes.iter().any(|lane| matches!(lane.data, LaneData::Audio(_))))
        });
        let name = self.carry_name(carry);
        if audio { Carried::Clip(name) } else { Carried::Refused(format!("{name} is MIDI. Suno takes audio clips.")) }
    }

    /// What is dragged over the window, as Suno would take it, and where the pointer is.
    fn suno_carried(&self, ui: &Ui) -> Option<(Carried, Option<Pos2>)> {
        let at = self.drag_pointer(ui.ctx());
        if let Some(items) = &self.browser.drag {
            return Some((self.suno_items(items), at));
        }
        if let Some(carry) = &self.carry {
            return Some((self.suno_clip(carry), at));
        }
        ui.input(|i| {
            let files = &i.raw.hovered_files;
            if files.is_empty() || files.iter().filter_map(|f| f.path.as_deref()).any(opens) {
                return None;
            }
            // Some systems name the files only once they are dropped.
            let paths: Option<Vec<PathBuf>> = files.iter().map(|f| f.path.clone()).collect();
            Some((paths.map_or(Carried::Unnamed, Carried::Files), at))
        })
    }

    /// Draws the view in `area`, and its targets over it while something is dragged.
    pub(in crate::app) fn suno_page(&mut self, ui: &mut Ui, area: Rect) {
        let studio = &mut self.engineer.studio;
        studio.attach_area(Some(area));
        let room = egui::UiBuilder::new()
            .id_salt("suno-view")
            .max_rect(area.shrink2(vec2(10., 8.)))
            .layout(egui::Layout::top_down(egui::Align::Min));
        ui.scope_builder(room, |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(area));
            studio.job_panel(ui);
        });
        if studio.take_file_wanted() {
            self.ask_pick(PickField::SunoAudio);
        }
        if self.suno_takes_drops()
            && let Some((carried, at)) = self.suno_carried(ui)
        {
            self.engineer.studio.attach_targets(ui, &carried, at);
        }
    }

    /// Files from the system let go over the view. False when they are for the rest of the window.
    pub(in crate::app) fn suno_system_drop(&mut self, ctx: &Context, files: &[PathBuf]) -> bool {
        if files.is_empty() || !self.suno_takes_drops() || files.iter().any(|path| opens(path)) {
            return false;
        }
        let at = self.drag_pointer(ctx);
        // Without a position from the system, the view that fills the window takes them.
        if at.is_some_and(|at| !self.engineer.studio.attach_contains(at)) {
            return false;
        }
        let slot = at.and_then(|at| self.engineer.studio.slot_at(at));
        self.engineer.studio.attach(slot, Carried::Files(files.to_vec()));
        true
    }

    /// A file's path pasted while no field has the keys. Read before the key map takes the paste.
    pub(in crate::app) fn suno_paste(&mut self, ctx: &Context) {
        if !self.suno_takes_drops() || ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
            return;
        }
        let text = ctx.input_mut(|i| {
            let at = i.events.iter().position(|e| matches!(e, egui::Event::Paste(_)))?;
            match i.events.remove(at) {
                egui::Event::Paste(text) => Some(text),
                _ => None,
            }
        });
        let Some(text) = text else { return };
        let files = pasted_files(&text);
        if !files.is_empty() && files.iter().all(|path| path.is_absolute()) {
            self.engineer.studio.attach(None, Carried::Files(files));
        } else {
            self.engineer
                .studio
                .attach_failed("The copied text is not a file path. Copy a file's path, or use Choose file….".into());
        }
    }

    /// Browser rows dragged over the view: what a drop there does, and the drop. True while the
    /// pointer is over it.
    pub(in crate::app) fn suno_browser_drop(
        &mut self,
        ui: &Ui,
        pointer: Option<Pos2>,
        items: &[BrowserItem],
        released: bool,
    ) -> bool {
        if !self.suno_takes_drops() {
            return false;
        }
        let Some(at) = pointer.filter(|at| self.engineer.studio.attach_contains(*at)) else { return false };
        let carried = self.suno_items(items);
        if released {
            let slot = self.engineer.studio.slot_at(at);
            self.engineer.studio.attach(slot, carried);
        } else {
            self.suno_hint(ui.ctx(), Some(at), &carried);
        }
        true
    }

    /// Files from the system over the view, before they are let go.
    pub(in crate::app) fn suno_system_hover(&mut self, ui: &Ui) -> bool {
        if !self.suno_takes_drops() {
            return false;
        }
        let Some((carried, at)) = self.suno_carried(ui) else { return false };
        if at.is_some_and(|at| !self.engineer.studio.attach_contains(at)) {
            return false;
        }
        self.suno_hint(ui.ctx(), at, &carried);
        true
    }

    fn suno_hint(&mut self, ctx: &Context, at: Option<Pos2>, carried: &Carried) {
        let (words, ok) = self.engineer.studio.attach_hint(at, carried);
        // Over a target its own words say it, which the label would cover.
        match at.filter(|at| self.engineer.studio.slot_at(*at).is_none()) {
            Some(at) => pill(ctx, at, &words, ok),
            None => ctx.request_repaint(),
        }
    }

    /// A clip carried from the arrangement over the view, and its drop.
    pub(in crate::app) fn suno_carry(&mut self, ui: &Ui, carry: &Carry) {
        let (released, escape) = ui.input(|i| (!i.pointer.primary_down(), i.key_pressed(egui::Key::Escape)));
        let at = ui.ctx().pointer_latest_pos().filter(|at| self.engineer.studio.attach_contains(*at));
        if !released && !escape {
            if at.is_some() {
                let carried = self.suno_clip(carry);
                self.suno_hint(ui.ctx(), at, &carried);
            }
            return;
        }
        self.carry = None;
        let Some(at) = at.filter(|_| !escape && self.suno_takes_drops()) else { return };
        let slot = self.engineer.studio.slot_at(at);
        match (self.suno_clip(carry), carry.from) {
            (Carried::Clip(_), CarryFrom::Arrangement { track, clip }) => self.attach_clip(slot, track, clip),
            (other, _) => {
                self.engineer.studio.attach(slot, other);
            }
        }
    }

    /// Renders one audio clip to a file beside the project and attaches the file. The project
    /// stays as it is.
    fn attach_clip(&mut self, slot: Option<super::studio::Slot>, track: TrackId, clip: ClipId) {
        // A slot that takes no file says so before anything is rendered.
        let refused = slot.and_then(|slot| self.engineer.studio.refuses(slot));
        let made = match (refused, self.session()) {
            (Some(why), _) => Err(why),
            (_, None) => Err("Open a project first.".into()),
            (None, Some(session)) => session.clip_upload_file(track, clip).map_err(|e| e.message().to_owned()),
        };
        match made {
            Ok(path) => {
                self.engineer.studio.attach(slot, Carried::Files(vec![path]));
            }
            Err(why) => self.engineer.studio.attach_failed(why),
        }
    }

    /// The clip menu's way to the same place, for those who do not drag.
    pub(in crate::app) fn clip_to_suno(&mut self, params: &serde_json::Value) {
        let Some(ctx) = self.frame_ctx.clone() else { return };
        let track = params["track"].as_u64().and_then(|n| u32::try_from(n).ok());
        let clip = params["clip"].as_u64().and_then(|n| u32::try_from(n).ok());
        let (Some(track), Some(clip)) = (track, clip) else { return };
        self.open_studio_create(&ctx, None);
        self.attach_clip(None, TrackId(track), ClipId(clip));
    }

    /// What the view keeps in step with the rest of the window, once a frame.
    pub(in crate::app) fn follow_suno_view(&mut self, ctx: &Context) {
        let here = self.engineer.creating() && self.session().is_some();
        self.browser.studio.accepts_songs = here;
        if !here {
            self.engineer.studio.attach_area(None);
            // The browser that a step of the form opened closes with the view.
            if std::mem::take(&mut self.engineer.workspace.browser_lent) {
                self.set_browser_open(false);
            }
        }
        if self.studio_enabled() {
            let source = self.projects.active().and_then(|id| self.projects.get(id)).and_then(|s| s.source());
            self.engineer.studio.follow_draft(source, ctx);
        }
    }

    /// Keep the Suno form's words between runs in `file`. For the desktop app only.
    pub fn keep_suno_drafts_in(&mut self, file: PathBuf) {
        self.engineer.studio.keep_drafts_in(file);
    }

    /// Do not carry an unreadable draft store into another folder.
    pub fn prepare_suno_drafts_for_move(&mut self) -> bool {
        self.engineer.studio.can_move_drafts() && self.engineer.studio.flush_drafts()
    }

    /// Run the settings move while other editors' draft saves are excluded.
    pub fn move_suno_drafts<T>(
        &mut self,
        to: &std::path::Path,
        moving: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        self.engineer.studio.move_drafts(to, moving)
    }

    /// Fallback for shutdown paths that bypass the normal quit dialog.
    pub fn flush_suno_drafts(&mut self) {
        if self.quitting.is_none() {
            self.engineer.studio.flush_drafts();
        }
    }
}

#[cfg(test)]
#[path = "suno_view_tests.rs"]
mod tests;
