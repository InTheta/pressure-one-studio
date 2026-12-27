// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Bind the worker's dry run to the editor job. Only a digest leaves memory.
use super::*;
use sha2::{Digest, Sha256};

fn receipt(root: &Path, v: &V) -> R<PathBuf> {
    Ok(root.join("VisualQuotes").join(format!("{}.quote", uid(&v["id"])?)))
}

fn account(data: &V) -> R<(&str, &str)> {
    let profile = data.get("profile").or_else(|| data.get("user")).unwrap_or(data);
    for key in ["id", "user_id", "handle"] {
        if let Some(value) = profile[key].as_str().filter(|s| !s.trim().is_empty()) {
            return Ok((key, value));
        }
    }
    Err("Cannot verify Suno account.".into())
}

fn estimate(v: &V, mut call: impl FnMut(&str, V) -> R<V>) -> R<(V, [u8; 32])> {
    if !matches!(v["operation"].as_str(), Some("video" | "image")) {
        return Err("Visuals quote required".into());
    }
    let (tool, mut args) = create::payload(v, &Uuid::new_v4().to_string())?;
    visuals::check(v, &call("visuals-models", json!({}))?)?;
    args["dry_run"] = json!(true);
    let data = call(tool, args)?;
    let item = &data["items"][0];
    let cost = data["credits"].as_f64().filter(|n| *n >= 0.).ok_or("Missing Visuals price")?;
    if data["dry_run"] != true
        || data["items"].as_array().map(Vec::len) != Some(1)
        || item["credits"].as_f64() != Some(cost)
        || !item["takes"].as_u64().is_some_and(|n| n > 0)
        || !item["task"].as_str().is_some_and(|s| !s.is_empty())
        || !item["model"].as_str().is_some_and(|s| !s.is_empty())
        || v["suno"].get("model").is_some_and(|m| m != &item["model"])
        || data.get("visuals_credits_remaining").is_some_and(|n| !n.is_number())
    {
        return Err("Invalid Visuals quote.".into());
    }
    // The account can change independently of the editor. Read it last, close to submission.
    let profile = call("account-me", json!({}))?;
    let owner = account(&profile)?;
    let binding = json!([uid(&v["id"])?, owner, tool, v["suno"], item]);
    let digest = Sha256::digest(serde_json::to_vec(&binding)?).into();
    let review = json!({"ok":true,"credits":data["credits"],"resolution":item["resolution"].as_str().map(clean),
        "takes":item["takes"].as_u64(),"speed":item["speed"].as_str().filter(|s| *s=="standard"),
        "visuals_credits_remaining":data["visuals_credits_remaining"].as_f64(),"model_label":item["model_label"].as_str().map(clean),
        "duration_s":item["duration_s"].as_f64()});
    Ok((review, digest))
}

pub(in crate::library) fn preview(root: &Path, v: &V, call: impl FnMut(&str, V) -> R<V>) -> R<V> {
    let path = receipt(root, v)?;
    let (review, digest) = estimate(v, call)?;
    let dir = path.parent().ok_or("Missing quote directory")?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&digest)?;
    tmp.persist(path)?;
    Ok(review)
}

pub(super) fn visual(root: &Path, v: &V, mut call: impl FnMut(&str, V) -> R<V>) -> R<ResultData> {
    let path = receipt(root, v)?;
    let saved =
        fs::symlink_metadata(&path).ok().filter(|m| m.is_file() && m.len() == 32).and_then(|_| fs::read(&path).ok());
    let Some(saved) = saved else {
        return Ok(ResultData::Failed("Review the Visuals price first. Nothing started."));
    };
    let Ok((price, digest)) = estimate(v, &mut call) else {
        return Ok(ResultData::Failed("Could not verify the account and Visuals quote. Nothing started."));
    };
    if price["credits"].as_f64() != v["video_credits"].as_f64() {
        return Ok(ResultData::Failed("Visuals price changed. Review the new quote before creating."));
    }
    if saved != digest {
        return Ok(ResultData::Failed("Suno account, request or quoted terms changed. Review a new draft."));
    }
    if let (Some(balance), Some(cost)) = (price["visuals_credits_remaining"].as_f64(), price["credits"].as_f64())
        && balance < cost
    {
        return Ok(ResultData::Failed("Insufficient Visuals credits. Nothing started."));
    }
    let (tool, args) = create::payload(v, &uid(&v["id"])?)?;
    let data = call(tool, args)?;
    Ok(ResultData::Visual(create::provider_id(&data["id"]).ok_or("Missing visual ID")?.into()))
}
