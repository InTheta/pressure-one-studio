// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Visual drafts use existing Suno assets. The worker checks its catalog again before quoting.
use super::super::cards::{Glyph, Hit, chip, model_picker, section, switch};
use super::super::panel::action;
use super::media::{optional_flag, options};
use super::settings::{field, forget, has, number};
use super::song::Form;
use super::*;

fn choices(ui: &mut Ui, v: &mut Value, model: &Value, key: &str, label: &str, words: &str) {
    let list: Vec<_> = model[format!("{key}s")].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !list.is_empty() {
        options(ui, v, key, label, &list, words);
    }
}

fn lengths<'a>(v: &Value, model: &'a Value) -> Vec<&'a Value> {
    let limit = v["resolution"]
        .as_str()
        .or_else(|| model["default_resolution"].as_str())
        .and_then(|r| model["max_duration_by_resolution"][r].as_f64());
    model["durations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d.as_f64().is_some_and(|s| s > 0. && limit.is_none_or(|max| s <= max)))
        .collect()
}

fn video_options(ui: &mut Ui, v: &mut Value, model: &Value) {
    let prior = v["resolution"].clone();
    let mut words = help::text("video", "resolution").to_owned();
    for (resolution, credits) in model["credits_per_second"].as_object().into_iter().flatten() {
        words += &format!("\n{resolution}: {credits} visual credits a second");
    }
    if model["credits_per_second"].is_object() {
        words += "\nListed rates. The quote has the price of this clip.";
    }
    choices(ui, v, model, "resolution", "Resolution", &words);
    let times = lengths(v, model);
    if prior != v["resolution"] && !times.iter().any(|s| s.as_f64() == v["duration_s"].as_f64()) {
        forget(v, &["duration_s"]);
    }
    if !times.is_empty() {
        help::label(ui, "Clip length", help::text("video", "duration_s"));
        ui.horizontal_wrapped(|ui| {
            let default = model["default_duration_s"].as_f64().or_else(|| model["durations"][0].as_f64());
            if times.iter().any(|s| s.as_f64() == default)
                && chip(ui, "Auto", "Clip length · Auto", v.get("duration_s").is_none()).clicked()
            {
                forget(v, &["duration_s"]);
            }
            for d in times {
                let label = format!("{d}s");
                if chip(ui, &label, &format!("Clip length · {label}"), d.as_f64() == v["duration_s"].as_f64()).clicked()
                {
                    v["duration_s"] = d.clone();
                }
            }
        });
    }
    if let Some(discount) = model["standard_discount_percent"].as_f64().filter(|d| *d > 0.) {
        options(
            ui,
            v,
            "speed",
            &format!("Speed · standard saves {discount}%"),
            &["standard", "turbo"],
            help::text("video", "speed"),
        );
    } else {
        help::unavailable(ui, "Speed", help::text("video", "speed"), "This model has one speed.");
    }
    if matches!(model["audio"].as_str(), Some("optional" | "required")) {
        field(
            ui,
            v,
            "song_id",
            if model["audio"] == "required" { "Song ID · required" } else { "Song ID · optional soundtrack" },
            1,
        );
        if v["song_id"].is_string() {
            number(ui, v, "song_start_s", "Song start (s)", 0., 86400., 0.1);
            optional_flag(ui, v, "lip_sync", "Lip sync");
        } else {
            forget(v, &["song_start_s", "lip_sync"]);
            help::unavailable(ui, "Lip sync", help::text("video", "lip_sync"), "Enter a Suno song first.");
        }
    } else {
        help::unavailable(ui, "Song", help::text("video", "song_id"), "This model takes no Suno song.");
        help::unavailable(ui, "Lip sync", help::text("video", "lip_sync"), "This model takes no Suno song.");
    }
}

fn sources(ui: &mut Ui, v: &mut Value, model: &Value, refs: &mut String) {
    let supports = |task| has(model, "tasks", task);
    let limit = model["max_reference_images"].as_u64().unwrap_or(0);
    if supports("image_to_video") || supports("extend") || supports("reference_to_video") {
        ui.small("Existing Suno asset IDs only. Choose one source.");
    }
    if supports("image_to_video") && refs.is_empty() && !v["continues_asset_id"].is_string() {
        field(ui, v, "first_frame_asset_id", "Start frame", 1);
        if v["first_frame_asset_id"].is_string() {
            field(ui, v, "last_frame_asset_id", "End frame", 1);
        } else {
            forget(v, &["last_frame_asset_id"]);
        }
    }
    if !v["first_frame_asset_id"].is_string() {
        if supports("reference_to_video") && limit > 0 && !v["continues_asset_id"].is_string() {
            let mut input = json!({"ids":refs});
            help::label(ui, "Reference images", help::text("video", "reference_asset_ids"));
            field(ui, &mut input, "ids", &format!("Up to {limit} IDs, comma separated"), 1);
            *refs = input["ids"].as_str().unwrap_or_default().to_owned();
            let ids: Vec<_> = refs.split(',').map(str::trim).filter(|id| !id.is_empty()).collect();
            if ids.is_empty() {
                forget(v, &["reference_asset_ids"]);
            } else {
                if ids.len() as u64 > limit {
                    ui.label("Remove extra references before requesting a quote.");
                }
                v["reference_asset_ids"] = json!(ids);
            }
        }
        if supports("extend") && refs.is_empty() {
            field(ui, v, "continues_asset_id", "Continue video", 1);
        }
    }
}

impl Editor {
    pub(super) fn visuals(&mut self, ui: &mut Ui, catalog: &Value, f: &mut Form<'_>) -> Option<&'static str> {
        let image = self.operation == "image";
        let kind = if image { "image" } else { "video" };
        let pick = switch(ui, "Visuals", &[("Image", "image"), ("Video", "video")], kind);
        let v = &mut self.settings;
        let rows: Vec<_> = catalog["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["media_type"] == kind && m["id"].is_string() && m["label"].is_string())
            .collect();
        if action(
            ui,
            if rows.is_empty() { "Browse models" } else { "Refresh models" },
            f.busy.then_some("Wait for this request"),
        ) {
            f.library(json!({"action":"video_models","media_type":kind}));
        }
        let task = if image {
            "text_to_image"
        } else if v["continues_asset_id"].is_string() {
            "extend"
        } else if v["reference_asset_ids"].is_array() {
            "reference_to_video"
        } else if v["first_frame_asset_id"].is_string() {
            "image_to_video"
        } else {
            "text_to_video"
        };
        let id = v.get("model").unwrap_or(&catalog["defaults"][task]);
        let current = rows.iter().position(|m| m["id"] == *id);
        let labels: Vec<_> = rows.iter().filter_map(|m| m["label"].as_str()).collect();
        let tip = current.and_then(|i| rows.get(i)?["description"].as_str()).unwrap_or("Models listed by Suno");
        let face = current.and_then(|i| labels.get(i).copied()).unwrap_or("Choose model");
        if !rows.is_empty()
            && let Some(index) = model_picker(ui, "Visual model", face, ui.available_width(), tip, &labels, current)
            && let Some(m) = rows.get(index)
            && v["model"] != m["id"]
        {
            let prompt = v.get("prompt").cloned();
            let song = v.get("song_id").cloned();
            *v = json!({"model":m["id"]});
            if let Some(text) = prompt {
                v["prompt"] = text;
            }
            if !image
                && m["audio"] != "not_supported"
                && let Some(song) = song
            {
                v["song_id"] = song;
            }
            self.visual_refs.clear();
        }
        let label = if image { "Describe the image" } else { "Scene, movement and camera" };
        self.words_card(ui, f, (kind, "prompt", "Prompt", label), 4);
        let v = &mut self.settings;
        if let Some(m) = rows.iter().find(|m| m["id"] == *v.get("model").unwrap_or(&catalog["defaults"][task])) {
            if let Some(hint) = m["guidance"].as_str() {
                ui.small(hint);
            }
            if !image {
                sources(ui, v, m, &mut self.visual_refs);
            }
            const KEYS: [&str; 6] = ["resolution", "duration_s", "speed", "song_start_s", "lip_sync", "aspect"];
            let tools = [(Glyph::Clear, "Reset options", KEYS.iter().any(|key| v.get(key).is_some()))];
            let hit = section(ui, "More options", f.layout.open("visual-options"), &tools, |ui| {
                if !image {
                    video_options(ui, v, m);
                }
                choices(ui, v, m, "aspect", "Aspect ratio", help::text("", "aspect"));
                if !image {
                    let reason = "Suno's tools take a character only as a start frame. Enter its ID there.";
                    help::unavailable(ui, "Character", help::text("video", "character"), reason);
                }
                let reason = "Only on suno.com. Describe the look in the prompt instead.";
                help::unavailable(ui, "Style guide", help::text("", "style_guide"), reason);
            });
            match hit {
                Some(Hit::Fold) => f.layout.flip("visual-options"),
                Some(Hit::Tool(_)) => forget(v, &KEYS),
                None => (),
            }
            if let Some(size) = m["output_size"].as_str() {
                ui.small(size);
            }
        } else {
            ui.small("Browse models to see supported options. Review the price before rendering.");
        }
        pick.map(|op| if op == "image" { "image" } else { "video" })
    }
}
