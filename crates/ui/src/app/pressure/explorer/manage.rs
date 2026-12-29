// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! One native Suno library action per review. No bridge write surface.
use super::{Duration, Value, json};
use crate::kit::widgets::{text_area, text_input};
use egui::{Rect, Ui};
use std::sync::mpsc::{Receiver, channel};

#[derive(Default)]
pub(super) struct Panel {
    open: bool,
    pending: Option<Receiver<Result<Value, String>>>,
    result: Value,
    source: String,
    query: String,
    song: Option<(String, String)>,
    name: String,
    value: String,
    field: usize,
    review: Option<Value>,
    message: String,
}

const EDITS: [(&str, &str); 4] = [
    ("title", "Rename song"),
    ("caption", "Replace caption"),
    ("lyrics", "Replace displayed lyrics"),
    ("cover_image_id", "Replace cover image"),
];

fn label(action: &str) -> &str {
    match action {
        "like" => "Like song",
        "dislike" => "Dislike song",
        "clear_rating" => "Clear like or dislike",
        "playlist_create" => "Create private playlist",
        "workspace_create" => "Create workspace",
        "playlist_add" => "Add to private playlist",
        "playlist_remove" => "Remove from private playlist",
        "workspace_add" => "Move to workspace",
        "workspace_remove" => "Remove from workspace",
        _ => EDITS.iter().find(|(id, _)| *id == action).map_or("Unknown action", |e| e.1),
    }
}

fn browse(source: &str, query: &str, cursor: &Value) -> Value {
    let (scope, collection) = match source {
        "loved" => ("voices", "loved"),
        "shared" => ("models", "shared"),
        other => (other, "own"),
    };
    let mut v = if matches!(scope, "profile" | "visuals" | "characters" | "sequences" | "visual_models") {
        json!({"op":"suno_catalog","source":scope})
    } else {
        json!({"op":"suno_library","source":scope,"query":query.trim(),"limit":20})
    };
    if matches!(scope, "voices" | "models") {
        v["collection"] = json!(collection);
    }
    if cursor.is_string() {
        v["cursor"] = cursor.clone();
    }
    v
}

impl Panel {
    fn send(&mut self, v: Value) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("suno-library".into())
            .spawn(move || {
                let _ = tx.send(super::super::review(v));
            })
            .is_ok()
        {
            self.pending = Some(rx);
            self.message = "Working…".into();
        } else {
            self.message = "Could not start the library worker.".into();
        }
    }

    fn poll(&mut self, ui: &Ui) {
        let Some(rx) = &self.pending else { return };
        let reply = match rx.try_recv() {
            Ok(Ok(reply)) => reply,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(125));
                return;
            }
            _ => json!({"ok":false,"message":"No verified response. Check Suno before repeating a change."}),
        };
        self.pending = None;
        self.message = reply["message"].as_str().unwrap_or("Check the library.").into();
        if reply["ok"] == true {
            if reply["review"].is_string() {
                self.review = Some(reply);
            } else if reply["songs"].is_array() {
                self.result = reply;
            }
        }
    }

    fn stage(&mut self, change: Value) {
        self.send(json!({"op":"suno_review_change","change":change}));
    }

    fn approval(&mut self, ui: &mut Ui) {
        let Some(review) = &self.review else { return };
        let change = &review["change"];
        let action = change["action"].as_str().unwrap_or("");
        ui.strong(label(action));
        if matches!(action, "title" | "caption" | "lyrics" | "cover_image_id") {
            ui.label("If this song is public, its updated details will be visible. Visibility stays unchanged.");
        }
        if let Some(folder) = change["folder"].as_str()
            && let Some(title) = self.result["songs"]
                .as_array()
                .and_then(|rows| rows.iter().find(|r| r["id"] == folder))
                .and_then(|r| r["title"].as_str())
        {
            ui.label(format!("Destination · {title}"));
        }
        if let Some((_, title)) = &self.song
            && change["song"].is_string()
        {
            ui.label(title);
        }
        for key in ["song", "folder", "name", "value"] {
            if let Some(s) = change[key].as_str() {
                ui.label(format!("{key} · {}", if s.is_empty() { "(clear)" } else { s }));
            }
        }
        ui.label(match action {
            "workspace_add" => "This moves the song out of its previous workspace.",
            "playlist_remove" => "Adding it back later puts it at the end.",
            "lyrics" => "Replaces all displayed words. The recording stays unchanged.",
            "cover_image_id" => "Replaces the existing image or video cover.",
            "like" | "dislike" => "Replaces your previous rating.",
            _ => "Changes your signed-in Suno library.",
        });
        if ui.button(format!("Confirm · {}", label(action))).clicked() {
            let request = json!({"op":"suno_apply_change","review":review["review"],"change":change,"approve":action});
            self.review = None;
            self.result = Value::Null;
            self.send(request);
        } else if ui.button("Cancel change").clicked() {
            self.review = None;
            self.message.clear();
        }
    }

    fn body(&mut self, ui: &mut Ui, selected: Option<(&str, &str)>) {
        ui.label(&self.message);
        if self.pending.is_some() {
            ui.spinner();
            return;
        }
        if self.review.is_some() {
            self.approval(ui);
            return;
        }
        if let Some((id, title)) = selected
            && ui.button(format!("Use selected · {title}")).clicked()
        {
            self.song = Some((id.into(), title.into()));
            self.value.clear();
        }
        if let Some((id, title)) = self.song.clone() {
            ui.strong(title);
            ui.small(&id);
            ui.horizontal_wrapped(|ui| {
                for action in ["like", "dislike", "clear_rating"] {
                    if ui.button(label(action)).clicked() {
                        self.stage(json!({"action":action,"song":id}));
                    }
                }
            });
            ui.collapsing("Edit song details", |ui| {
                for (i, (_, title)) in EDITS.iter().enumerate() {
                    if ui.selectable_value(&mut self.field, i, *title).changed() {
                        self.value.clear();
                    }
                }
                let (action, title) = EDITS[self.field];
                let field_label = ui.label(title);
                text_area(
                    ui,
                    egui::TextEdit::multiline(&mut self.value)
                        .hint_text(if self.field == 3 { "Ready Suno image ID" } else { title })
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(field_label.id);
                if ui.button(format!("Review · {title}")).clicked() {
                    self.stage(json!({"action":action,"song":id,"value":self.value}));
                }
            });
        } else {
            ui.small("Select one browser song or choose a song below.");
        }
        ui.collapsing("New playlist or workspace", |ui| {
            let name_label = ui.label("New name");
            text_input(ui, egui::TextEdit::singleline(&mut self.name).char_limit(128).desired_width(f32::INFINITY))
                .labelled_by(name_label.id);
            for action in ["playlist_create", "workspace_create"] {
                if ui.button(label(action)).clicked() {
                    self.stage(json!({"action":action,"name":self.name}));
                }
            }
        });
        ui.separator();
        let search_label = ui.label("Song, folder, voice or model");
        if text_input(ui, egui::TextEdit::singleline(&mut self.query).char_limit(128).desired_width(f32::INFINITY))
            .labelled_by(search_label.id)
            .changed()
        {
            self.result = Value::Null;
        }
        ui.horizontal_wrapped(|ui| {
            for (source, title) in [
                ("profile", "Profile"),
                ("songs", "Songs"),
                ("liked", "Liked"),
                ("playlists", "Playlists"),
                ("workspaces", "Workspaces"),
                ("voices", "My voices"),
                ("loved", "Loved voices"),
                ("models", "My models"),
                ("shared", "Shared models"),
                ("visual_models", "Visual models"),
                ("visuals", "Images & videos"),
                ("characters", "Characters"),
                ("sequences", "Sequences"),
            ] {
                if ui.button(title).clicked() {
                    self.source = source.into();
                    self.result = Value::Null;
                    self.send(browse(source, &self.query, &Value::Null));
                }
            }
        });
        if self.result["next_cursor"].is_string() && ui.button("Next page").clicked() {
            self.send(browse(&self.source, &self.query, &self.result["next_cursor"]));
        }
        let mut change = None;
        for row in self.result["songs"].as_array().into_iter().flatten() {
            ui.separator();
            let title = row["title"].as_str().unwrap_or("Untitled");
            if self.source == "visuals" {
                ui.horizontal_wrapped(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(48., 48.), egui::Sense::hover());
                    if ui.is_rect_visible(rect)
                        && let Some(url) = row["thumbnail_url"].as_str()
                        && let Some(texture) = crate::browser::remote_art(ui.ctx(), url, super::read_cover)
                    {
                        ui.put(rect, egui::Image::new((texture.id(), rect.size())).corner_radius(4));
                    }
                    let kind = match row["kind"].as_str() {
                        Some("image") => "Image",
                        Some("video") => "Video",
                        _ => "Visual",
                    };
                    ui.strong(kind);
                    if let Some(s) = row["duration_s"].as_f64() {
                        ui.label(format!("{s:.1} s"));
                    }
                    if let Some(model) = row["model_label"].as_str() {
                        ui.label(model);
                    }
                    if let Some(status) = row["status"].as_str() {
                        ui.label(status);
                    }
                    for (field, label) in [("suno_url", "Open on Suno"), ("editor_url", "Open editor")] {
                        if let Some(link) = row[field].as_str() {
                            ui.hyperlink_to(label, link);
                        }
                    }
                });
            } else {
                ui.label(title);
            }
            let Some(id) = row["id"].as_str() else { continue };
            ui.push_id(id, |ui| {
                ui.label(egui::RichText::new(id).small());
                if ui.button("Copy ID").clicked() {
                    ui.ctx().copy_text(id.into());
                }
                match self.source.as_str() {
                    "liked" | "songs" => {
                        if ui.button("Use this song").clicked() {
                            self.song = Some((id.into(), title.into()));
                            self.value.clear();
                        }
                    }
                    "playlists" | "workspaces" => {
                        if let Some((song, _)) = &self.song {
                            for verb in ["add", "remove"] {
                                let action = format!("{}_{}", self.source.trim_end_matches('s'), verb);
                                if ui.button(label(&action)).clicked() {
                                    change = Some(json!({"action":action,"song":song,"folder":id}));
                                }
                            }
                        }
                    }
                    "visuals" if row["kind"] == "image" && row["status"] == "ready" && self.song.is_some() => {
                        if ui.button("Review as song cover").clicked() {
                            change = Some(
                                json!({"action":"cover_image_id","song":self.song.as_ref().map(|s|&s.0),"value":id}),
                            );
                        }
                    }
                    _ => {}
                }
            });
        }
        if let Some(change) = change {
            self.stage(change);
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, area: Rect, inside: &mut Rect, selected: Option<(&str, &str)>) {
        self.poll(ui);
        let mut region = *inside;
        let h = if self.open { (region.height() * 0.52).min(370.) } else { 30. };
        region.max.y = region.min.y + h.min(region.height().max(0.));
        ui.scope_builder(egui::UiBuilder::new().max_rect(region), |ui| {
            ui.shrink_clip_rect(area.intersect(region));
            if ui.toggle_value(&mut self.open, "Manage Suno library").changed() {
                ui.ctx().request_repaint();
            }
            if self.open && h > 30. {
                egui::ScrollArea::vertical()
                    .id_salt(("suno-manager", self.review.as_ref().and_then(|r| r["review"].as_str())))
                    .show(ui, |ui| self.body(ui, selected));
            }
        });
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(125));
        }
        inside.min.y = region.bottom();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_is_frozen_and_cancellable_at_both_widths() {
        use egui_kittest::{Harness, kittest::Queryable};
        for width in [224., 420.] {
            let panel = Panel {
                open: true,
                review: Some(
                    json!({"change":{"action":"workspace_add","song":"one","folder":"two"},"review":"fixture"}),
                ),
                ..Panel::default()
            };
            let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(width, 760.)).build_ui_state(
                |ui, p: &mut Panel| {
                    let area = ui.available_rect_before_wrap();
                    let mut inside = area;
                    p.show(ui, area, &mut inside, Some(("other", "Different selection")));
                },
                panel,
            );
            h.run();
            h.get_by_label("Confirm · Move to workspace");
            h.get_by_label("This moves the song out of its previous workspace.");
            h.get_by_label("Cancel change").click();
            h.run();
            assert!(h.state().review.is_none() && h.state().pending.is_none());
            h.get_by_label("Use selected · Different selection");
        }
    }

    #[test]
    fn ready_videos_offer_the_provider_page_without_audio_or_cover_actions() {
        use egui_kittest::{Harness, kittest::Queryable};
        let panel = Panel {
            open: true,
            source: "visuals".into(),
            result: json!({"songs":[{"id":"v","kind":"video","status":"ready","duration_s":5,
                "model_label":"Example","suno_url":"https://suno.com/visual/demo"}]}),
            ..Default::default()
        };
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(420., 900.))
            .build_ui_state(|ui, p: &mut Panel| p.body(ui, None), panel);
        h.run();
        h.get_by_label("Video");
        h.get_by_label("Open on Suno");
        h.get_by_label("5.0 s");
        assert!(h.query_by_label("Review as song cover").is_none());
    }

    #[test]
    fn catalog_requests_do_not_send_unrelated_searches() {
        assert_eq!(browse("profile", "private", &Value::Null), json!({"op":"suno_catalog","source":"profile"}));
        assert_eq!(browse("loved", "v", &Value::Null)["collection"], "loved");
        assert_eq!(browse("shared", "m", &json!("page"))["cursor"], "page");
        assert_eq!(browse("shared", "m", &Value::Null)["source"], "models");
    }
}
