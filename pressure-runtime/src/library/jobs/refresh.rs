// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Explicit reads only. A refresh cannot start or repeat a generation.
use super::*;

fn visual(job: &mut V, result: &V) -> R<()> {
    let item = result["jobs"]
        .as_array()
        .and_then(|jobs| jobs.iter().find(|j| j["id"] == job["video_id"]))
        .ok_or("Missing visual generation")?;
    match item["status"].as_str() {
        Some("ready") => {
            let mut assets = vec![];
            for asset in item["assets"].as_array().ok_or("Missing visual assets")? {
                if asset["status"] != "ready" || asset.get("media_type").is_some_and(|kind| *kind != job["operation"]) {
                    continue;
                }
                let Some(id) = create::provider_id(&asset["asset_id"]) else { continue };
                let mut take = json!({"asset_id":id});
                if let Some(url) = asset["suno_url"].as_str().filter(|s| {
                    s.len() <= 1024
                        && s.strip_prefix("https://suno.com/").is_some_and(|path| {
                            !path.is_empty()
                                && path.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'/'))
                        })
                }) {
                    take["suno_url"] = json!(url);
                }
                assets.push(take);
            }
            let first = assets.first().ok_or("Missing visual asset")?;
            job["asset_id"] = first["asset_id"].clone();
            if let Some(url) = first.get("suno_url") {
                job["suno_url"] = url.clone();
            }
            job["assets"] = V::Array(assets);
            let image = job["operation"] == "image";
            set(
                job,
                "ready",
                if image { "Image ready in your Suno library." } else { "Video ready in your Suno library." },
            );
        }
        Some("failed") => set(job, "failed", "Suno visual failed. Check your library before creating another."),
        Some("processing" | "unread") => set(job, "submitted", "Still waiting for the Suno visual."),
        _ => return Err("Unknown visual status".into()),
    }
    for key in ["credits_charged", "credits_reserved", "credits_refunded"] {
        if item[key].is_number() {
            job[key] = item[key].clone();
        }
    }
    Ok(())
}

pub(super) fn poll(journal: &Journal, mut read: impl FnMut(&str, V) -> R<V>) -> R<V> {
    let mut job = journal.status(false)?;
    if job["state"] != "submitted" || job["provider"] != "suno" {
        return Ok(job);
    }
    if matches!(job["operation"].as_str(), Some("image" | "video")) {
        let id = create::provider_id(&job["video_id"]).ok_or("Invalid visual ID")?;
        let data = read("visuals-wait", json!({"ids":id,"view":"full"}))?;
        visual(&mut job, &data)?;
    } else if let Some(ids) = job["audio_ids"].as_array().filter(|a| (1..=24).contains(&a.len())) {
        let mut ready = vec![];
        let mut failed = 0;
        let count = ids.len();
        for id in ids {
            let id = uid(id)?;
            let clip = read("audio-retrieve", json!({"id":id}))?;
            if uid(clip.get("id").unwrap_or(&clip["audio_id"]))? != id {
                return Err("Mismatched audio result".into());
            }
            match clip["status"].as_str() {
                Some("complete") => ready.push(id),
                Some("error" | "failed") => failed += 1,
                Some(_) => {}
                None => return Err("Missing clip status".into()),
            }
        }
        if failed == count {
            set(&mut job, "failed", "Suno could not process the audio.");
        } else if ready.len() + failed == count {
            set(&mut job, "ready", &format!("{} of {count} ready. Prepare unlocked audio separately.", ready.len()));
        } else {
            set(&mut job, "submitted", &format!("{} of {count} ready. Check again later.", ready.len()));
        }
        job["ready_audio_ids"] = json!(ready);
    } else {
        return Ok(job);
    }
    let _guard = journal.guard()?;
    let current = journal.read()?;
    if current["state"] != "submitted" {
        return Ok(current);
    }
    journal.store(&job)?;
    Ok(job)
}
