// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Sanitize model discovery and check the live catalog before each dry run.
use super::*;

fn contains(list: &V, value: &V) -> bool {
    list.as_array().is_some_and(|items| items.contains(value))
}

pub(super) fn models(v: &V, data: &V) -> R<V> {
    let media = match v.get("media_type") {
        None => "video",
        Some(kind) if kind == "image" || kind == "video" => kind.as_str().ok_or("Missing media type")?,
        _ => return Err("Unknown visual media type".into()),
    };
    let tasks: &[&str] = if media == "image" {
        &["text_to_image"]
    } else {
        &["text_to_video", "image_to_video", "reference_to_video", "extend"]
    };
    let mut defaults = json!({});
    for task in tasks {
        if let Some(id) = data["defaults"][*task].as_str() {
            defaults[*task] = json!(id);
        }
    }
    let mut models = vec![];
    for m in data["models"].as_array().ok_or("Missing models")? {
        if m["media_type"] != media || !tasks.iter().any(|task| contains(&m["tasks"], &json!(task))) {
            continue;
        }
        let (Some(id), Some(label)) = (m["id"].as_str(), m["label"].as_str()) else { continue };
        let mut model = json!({"id":id,"label":clean(label),"media_type":media});
        for key in ["description", "guidance", "output_size", "audio", "default_resolution"] {
            if let Some(text) = m[key].as_str() {
                model[key] = json!(clean(text));
            }
        }
        for key in [
            "default_duration_s",
            "default_takes",
            "max_takes",
            "standard_discount_percent",
            "max_reference_images",
            "credits_per_generation",
        ] {
            if m[key].is_number() {
                model[key] = m[key].clone();
            }
        }
        for key in ["tasks", "aspects", "resolutions", "durations"] {
            if let Some(values) = m[key].as_array() {
                model[key] = V::Array(
                    values
                        .iter()
                        .filter(|value| match key {
                            "durations" => value.is_number(),
                            "tasks" => value.as_str().is_some_and(|task| tasks.contains(&task)),
                            "aspects" if media == "image" => matches!(value.as_str(), Some("1:1" | "9:16" | "16:9")),
                            "aspects" => {
                                matches!(value.as_str(), Some("21:9" | "16:9" | "4:3" | "1:1" | "3:4" | "9:16"))
                            }
                            _ => value.is_string(),
                        })
                        .cloned()
                        .collect(),
                );
            }
        }
        for key in ["max_duration_by_resolution", "credits_per_second", "full_credits_per_second", "task_default_takes"]
        {
            if let Some(obj) = m[key].as_object() {
                model[key] =
                    V::Object(obj.iter().filter(|(_, v)| v.is_number()).map(|(k, v)| (k.clone(), v.clone())).collect());
            }
        }
        models.push(model);
    }
    Ok(
        json!({"ok":true,"message":format!("{} {media} models available",models.len()),"models":models,"defaults":defaults}),
    )
}

pub(super) fn check(v: &V, data: &V) -> R<()> {
    let a = &v["suno"];
    let task = if v["operation"] == "image" {
        "text_to_image"
    } else if a.get("continues_asset_id").is_some() {
        "extend"
    } else if a.get("reference_asset_ids").is_some() {
        "reference_to_video"
    } else if a.get("first_frame_asset_id").is_some() {
        "image_to_video"
    } else {
        "text_to_video"
    };
    let id = a.get("model").unwrap_or(&data["defaults"][task]);
    let model = data["models"]
        .as_array()
        .and_then(|list| {
            list.iter().find(|m| {
                id.is_string()
                    && m["id"] == *id
                    && m["media_type"] == v["operation"]
                    && contains(&m["tasks"], &json!(task))
            })
        })
        .ok_or("Choose a model that supports these inputs.")?;
    for (field, list) in [("aspect", "aspects"), ("resolution", "resolutions")] {
        if let Some(value) = a.get(field)
            && !contains(&model[list], value)
        {
            return Err("Unsupported aspect or resolution.".into());
        }
    }
    if v["operation"] == "image" {
        return Ok(());
    }
    let durations = model["durations"].as_array();
    let seconds = a["duration_s"]
        .as_f64()
        .or_else(|| model["default_duration_s"].as_f64())
        .or_else(|| model["durations"][0].as_f64());
    if a.get("duration_s").is_some() && !durations.is_some_and(|list| list.iter().any(|d| d.as_f64() == seconds)) {
        return Err("Unsupported clip duration.".into());
    }
    let resolution = a["resolution"].as_str().or_else(|| model["default_resolution"].as_str());
    if let (Some(res), Some(length)) = (resolution, seconds)
        && model["max_duration_by_resolution"][res].as_f64().is_some_and(|limit| length > limit)
    {
        return Err("Clip too long for this resolution.".into());
    }
    if a["speed"] == "standard" && !model["standard_discount_percent"].is_number() {
        return Err("Non Turbo unavailable for this model.".into());
    }
    if let Some(refs) = a["reference_asset_ids"].as_array()
        && !model["max_reference_images"].as_u64().is_some_and(|limit| refs.len() as u64 <= limit)
    {
        return Err("Too many image references for this model.".into());
    }
    match (model["audio"].as_str(), a.get("song_id").is_some()) {
        (Some("optional"), _) | (Some("required"), true) | (Some("not_supported"), false) => Ok(()),
        _ => Err("Check this model's song requirements.".into()),
    }
}
