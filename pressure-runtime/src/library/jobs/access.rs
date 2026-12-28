// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

// Read the connected account immediately before a write. Drafts and validation stay offline.
pub(super) fn check(tool: &str, args: &V, v: &V, read: impl FnOnce(&str, V) -> R<V>) -> Option<ResultData> {
    let Ok(data) = read("account-usage", json!({})) else {
        return Some(ResultData::Blocked("account_unknown", "Could not verify Suno access. Nothing submitted."));
    };
    let has = |key: &str, value: &str| data[key].as_array().is_some_and(|items| items.iter().any(|item| item == value));
    let denied = || {
        Some(ResultData::Blocked(
            "plan_required",
            "This Suno account does not offer the selected operation or settings.",
        ))
    };
    if !has("tools", tool) {
        return denied();
    }
    let feature = match tool {
        "audio-create"
            if v["mode"] == "custom"
                || args.get("lyrics").is_some() && args.get("description").is_none()
                || args.get("style").is_some() =>
        {
            "generate.custom"
        }
        "audio-create" => "generate.simple",
        "audio-covers-create" => "generate.cover",
        "audio-full-song" | "audio-extensions-create" => "generate.extend",
        "audio-stems-create" => "generate.stems",
        "audio-upload-create" => "audio.upload",
        _ => "",
    };
    if !feature.is_empty() && !has("features", feature) {
        return denied();
    }
    // Visual generation uses a separate visual credit quote.
    if matches!(tool, "image-create" | "video-create") {
        return None;
    }
    if let Some(model) = args["model"].as_str()
        && !has("allowed_models", model)
    {
        return denied();
    }
    let advanced = args["controls"].as_object().is_some_and(|m| m.keys().any(|k| k != "variety"))
        || args.get("negative_style").is_some()
        || args.get("vocal_gender").is_some();
    if advanced && !has("features", "controls.advanced") {
        return denied();
    }
    if !matches!(tool, "audio-upload-create" | "audio-full-song")
        && !data["suno_account"]["credits_remaining"].as_f64().is_some_and(|n| n > 0.)
    {
        return Some(ResultData::Blocked(
            "credits_unverified",
            "No positive Suno song credit balance verified. Nothing submitted.",
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guard_uses_current_features_and_balance() {
        let mut data = json!({"features":["generate.simple","generate.extend"],"tools":["audio-create","audio-full-song"],"suno_account":{"credits_remaining":0}});
        let blocked = |tool: &str, args: V, data: &V| {
            check(tool, &args, &V::Null, |name, input| {
                assert_eq!(name, "account-usage");
                assert_eq!(input, json!({}));
                Ok(data.clone())
            })
            .is_some()
        };
        assert!(blocked("audio-create", json!({}), &data));
        assert!(!blocked("audio-full-song", json!({}), &data));
        data["suno_account"]["credits_remaining"] = json!(1);
        assert!(!blocked("audio-create", json!({"description":"test"}), &data));
        assert!(blocked("audio-create", json!({"lyrics":"test"}), &data));
        assert!(blocked("audio-create", json!({"controls":{"weirdness":0.2}}), &data));
        assert!(blocked("audio-create", json!({"model":"other"}), &data));
        data["tools"].as_array_mut().unwrap().push(json!("speech-create"));
        for tool in ["speech-create", "audio-create"] {
            for args in [json!({"vocal_gender":"female"}), json!({"negative_style":"choir"})] {
                assert!(blocked(tool, args.clone(), &data));
                let mut upgraded = data.clone();
                upgraded["features"].as_array_mut().unwrap().push(json!("controls.advanced"));
                assert!(!blocked(tool, args, &upgraded));
            }
        }
        assert!(blocked("audio-stems-create", json!({}), &data));
        assert!(check("audio-create", &V::Null, &V::Null, |_, _| Err("offline".into())).is_some());
    }
    #[test]
    fn join_is_free_but_still_requires_confirmation() {
        let id = Uuid::new_v4().to_string();
        let mut v = json!({"operation":"full_song","audio_id":id,"provider":"suno","suno":{}});
        assert!(request(&v).is_err());
        v["confirmed"] = json!(true);
        assert!(!request(&v).unwrap());
        assert_eq!(create::payload(&v, "key").unwrap(), ("audio-full-song", json!({"id":id,"idempotency_key":"key"})));
        v["suno"]["style"] = json!("other");
        assert!(request(&v).is_err());
    }
}
