// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! What is known of the selected Suno song, and what can be done with it, over the list.
use crate::browser::BrowserState;
use crate::kit::controls::{button, heading, note, text};
use egui::{Rect, Ui};

const HEIGHT: f32 = 176.;

/// Draws the details in the top of `inside` while they are open and one song is selected.
pub(super) fn show(ui: &mut Ui, area: Rect, inside: &mut Rect, state: &mut BrowserState) {
    let [item] = state.selected.as_slice() else { return };
    let item = item.clone();
    let view = &mut state.studio;
    let (true, Some(id), Some(song)) = (view.details, view.songs.get(&item.key), view.notes.get(&item.key)) else {
        return;
    };
    let (id, song) = (id.clone(), song.clone());
    let status = view.entries.iter().find(|r| r.item.key == item.key).and_then(|r| r.context.clone());
    let mut region = *inside;
    region.max.y = region.min.y + HEIGHT.min(region.height().max(0.) * 0.5);
    let mut action = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(region.shrink2(egui::vec2(8., 4.))), |ui| {
        ui.shrink_clip_rect(area.intersect(region));
        egui::ScrollArea::vertical().id_salt(("suno-song", id.as_str())).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if button(ui, "Close details").clicked() {
                    view.details = false;
                }
                heading(ui, &item.name);
            });
            let status = status.unwrap_or_default();
            text(ui, &if song.facts.is_empty() { status } else { format!("{status} · {}", song.facts) });
            if !song.why.is_empty() {
                note(ui, &song.why);
            }
            note(ui, &song.metadata);
            ui.horizontal_wrapped(|ui| {
                for (name, label) in view.listen_actions(&item.key).into_iter().chain(view.song_actions(&item.key)) {
                    if button(ui, label).clicked() {
                        action = Some(name);
                    }
                    if name != "stems" {
                        continue;
                    }
                    // Every known split, where the menu has room for the first.
                    for (i, group) in song.groups.iter().enumerate().skip(1) {
                        if button(ui, &format!("View stems {}", i + 1)).clicked() {
                            view.groups.insert(item.key.clone(), group.clone());
                            action = Some("stems");
                        }
                    }
                }
                if button(ui, "Copy ID").clicked() {
                    ui.ctx().copy_text(id.clone());
                }
            });
            if song.parent.is_none() && song.groups.is_empty() && view.location != "stems" {
                note(ui, "No stem split of this song is known on this computer.");
            }
        });
    });
    if let Some(action) = action {
        view.action = Some((action, item.key));
    }
    inside.min.y = region.bottom();
}
