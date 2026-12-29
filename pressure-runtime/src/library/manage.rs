// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Native-only Suno library actions. No tool names or provider payloads supplied by clients.
use super::*;
use sha2::{Digest, Sha256};

fn text(v: &V, max: usize) -> R<&str> {
    Ok(v.as_str()
        .filter(|s| !s.trim().is_empty() && s.chars().count() <= max && !s.contains('\0'))
        .ok_or("Invalid text")?)
}

fn route(change: &V) -> R<(&'static str, V)> {
    let mut args = json!({});
    let action = change["action"].as_str().ok_or("Missing action")?;
    let keys = change.as_object().ok_or("Missing change")?;
    let tool = match action {
        "playlist_create" | "workspace_create" if keys.len() == 2 => {
            args["name"] = json!(text(&change["name"], 128)?);
            if action == "playlist_create" {
                args["visibility"] = json!("private");
                "playlists-create"
            } else {
                "workspaces-create"
            }
        }
        "like" | "dislike" | "clear_rating" if keys.len() == 2 => {
            args["id"] = json!(uid(&change["song"])?);
            if action == "clear_rating" {
                "audio-unlike"
            } else {
                args["dislike"] = json!(action == "dislike");
                "audio-like"
            }
        }
        "title" | "caption" | "lyrics" | "cover_image_id" if keys.len() == 3 => {
            args["id"] = json!(uid(&change["song"])?);
            let value = &change["value"];
            args[action] = match action {
                "caption" if value == "" => json!(""),
                "cover_image_id" => json!(
                    create::provider_id(value)
                        .filter(|id| id.starts_with("ast_") && id.len() > 4)
                        .ok_or("Choose a ready image")?
                ),
                _ => json!(text(
                    value,
                    match action {
                        "caption" => 500,
                        "title" => 256,
                        _ => 16000,
                    }
                )?),
            };
            "audio-edit"
        }
        "playlist_add" | "playlist_remove" | "workspace_add" | "workspace_remove" if keys.len() == 3 => {
            args["id"] = json!(uid(&change["folder"])?);
            let ids = json!([uid(&change["song"])?]);
            if action.starts_with("playlist_") {
                args["clip_ids"] = ids;
                if action == "playlist_add" { "playlists-add-clips" } else { "playlists-remove-clips" }
            } else {
                args[if action == "workspace_add" { "add" } else { "remove" }] = ids;
                "workspaces-update-clips"
            }
        }
        _ => return Err("Unsupported library change".into()),
    };
    Ok((tool, args))
}

fn private(id: &V, call: &mut impl FnMut(&str, V) -> R<V>) -> R<()> {
    let mut args = json!({"limit":50});
    for _ in 0..20 {
        let page = call("playlists-list", args.clone())?;
        if let Some(row) = page["playlists"].as_array().ok_or("Missing playlists")?.iter().find(|row| row["id"] == *id)
        {
            if (row["visibility"] == "private" && row["is_public"] != true)
                || (row.get("visibility").is_none() && row["is_public"] == false)
            {
                return Ok(());
            }
            break;
        }
        let Some(cursor) = page["next_cursor"].as_str().filter(|s| !s.is_empty() && s.len() <= 8192) else { break };
        args["cursor"] = json!(cursor);
    }
    Err("Private playlist required".into())
}

pub(super) fn change(root: &Path, v: &V, mut call: impl FnMut(&str, V) -> R<V>) -> R<V> {
    let (tool, args) = route(&v["change"])?;
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&json!([tool, args]))?));
    let dir = root.join("LibraryReviews");
    if v["op"] == "suno_review_change" {
        let token = Uuid::new_v4().to_string();
        publish(&dir, &token, digest.as_bytes())?;
        return Ok(json!({"ok":true,"review":token,"change":v["change"],"message":"Review this one Suno change."}));
    }
    if v["op"] != "suno_apply_change" || v["approve"] != v["change"]["action"] {
        return Err("Action approval required".into());
    }
    let path = dir.join(uid(&v["review"])?);
    if path.is_symlink()
        || fs::metadata(&path)?.modified()?.elapsed()? > Duration::from_secs(600)
        || fs::read_to_string(&path)? != digest
    {
        return Err("Review again".into());
    }
    // Atomic removal admits at most one caller, even after an interrupted write.
    fs::remove_file(path)?;
    if matches!(tool, "playlists-add-clips" | "playlists-remove-clips") && private(&args["id"], &mut call).is_err() {
        return Ok(json!({"ok":false,"message":"Could not verify a private playlist. Nothing sent to the playlist."}));
    }
    let Ok(data) = call(tool, args) else {
        return Ok(json!({"ok":false,"message":"Change unverified. Check Suno before trying again."}));
    };
    if !data.is_object()
        || !data["error"].is_null()
        || data["success"] == false
        || data["ok"] == false
        || ["failed", "skipped"].iter().any(|k| !data[*k].is_null() && !data[*k].as_array().is_some_and(Vec::is_empty))
    {
        return Ok(json!({"ok":false,"message":"Suno did not confirm the change. Check the library."}));
    }
    Ok(json!({"ok":true,"message":"Suno accepted the change. Refresh the library to see it."}))
}

pub(super) fn catalog(v: &V, read: impl FnOnce(&str, V) -> R<V>) -> R<V> {
    let (tool, field, mut args) = match v["source"].as_str() {
        Some("profile") => ("account-me", "profile", json!({})),
        Some("visuals") => ("visuals-library", "jobs", json!({"limit":20})),
        Some("characters") => ("characters-list", "characters", json!({"presets":true})),
        Some("sequences") => ("sequence-list", "sequences", json!({"limit":20})),
        Some("visual_models") => ("visuals-models", "models", json!({})),
        _ => return Err("Unknown catalog".into()),
    };
    if !v["cursor"].is_null() {
        if !matches!(field, "jobs" | "sequences") {
            return Err("Unexpected cursor".into());
        }
        args["cursor"] = json!(text(&v["cursor"], 8192)?);
    }
    let data = read(tool, args)?;
    let mut rows = vec![];
    if field == "profile" {
        let p = data.get("profile").or_else(|| data.get("user")).unwrap_or(&data);
        for key in ["display_name", "handle", "username", "name"] {
            if let Some(s) = p[key].as_str() {
                rows.push(json!({"title":format!("{key} · {}",clean(s))}));
            }
        }
        if rows.is_empty() {
            return Err("No public profile fields".into());
        }
    } else {
        let mut add = |row: &V, job: Option<&V>| {
            let Some(id) = ["asset_id", "sequence_id", "id", "ref"]
                .iter()
                .find_map(|k| row[*k].as_str())
                .filter(|s| s.len() <= 255 && !s.contains("://"))
            else {
                return;
            };
            let title = ["title", "label", "media_type"].iter().find_map(|k| row[*k].as_str()).unwrap_or(field);
            let mut entry = json!({"id":id,"title":clean(title),"status":row["status"].as_str().map(clean),"kind":row["media_type"].as_str().map(clean)});
            if let Some(job) = job {
                entry["model_label"] = json!(job["model_label"].as_str().map(clean));
                entry["song_id"] = json!(uid(&job["song_id"]).ok());
                entry["duration_s"] = json!(row["duration_s"].as_f64().filter(|s| (0.0..=86400.).contains(s)));
                entry["thumbnail_url"] = json!(row["thumbnail_url"].as_str().and_then(cover::public_url));
                entry["suno_url"] = browser::page_link(&json!({"song_url":row["suno_url"]}));
                entry["editor_url"] = browser::page_link(&json!({"song_url":job["editor_url"]}));
            }
            rows.push(entry);
        };
        for row in data[field].as_array().ok_or("Unknown catalog response")?.iter().take(256) {
            if field == "jobs" {
                for asset in row["assets"].as_array().into_iter().flatten().take(32) {
                    add(asset, Some(row));
                }
            } else {
                add(row, None);
            }
        }
        if field == "characters" {
            for key in ["preset_characters", "preset_backgrounds"] {
                for row in data[key].as_array().into_iter().flatten().take(128) {
                    add(row, None);
                }
            }
        }
    }
    let next = data["cursor"].as_str().filter(|s| !s.is_empty() && s.len() <= 8192 && v["cursor"] != **s);
    Ok(json!({"ok":true,"songs":rows,"next_cursor":next,"message":format!("{} entries",rows.len())}))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn approved(root: &Path, c: V) -> V {
        let result = change(root, &json!({"op":"suno_review_change","change":c}), |_, _| panic!()).unwrap();
        json!({"op":"suno_apply_change","change":c,"approve":c["action"],"review":result["review"]})
    }
    #[test]
    fn approval_is_specific_and_consumed_even_when_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        let v = approved(dir.path(), json!({"action":"caption","song":id,"value":""}));
        for (key, val) in [
            ("song", json!(Uuid::new_v4().to_string())),
            ("value", json!("other")),
            ("action", json!("lyrics")),
            ("visibility", json!("public")),
        ] {
            let mut bad = v.clone();
            bad["change"][key] = val;
            assert!(change(dir.path(), &bad, |_, _| panic!()).is_err());
        }
        let mut bad = v.clone();
        bad["approve"] = json!("like");
        assert!(change(dir.path(), &bad, |_, _| panic!()).is_err());
        assert_eq!(
            change(dir.path(), &v, |tool, args| {
                assert_eq!(tool, "audio-edit");
                assert_eq!(args, json!({"id":id,"caption":""}));
                Err("offline".into())
            })
            .unwrap()["ok"],
            false
        );
        assert!(change(dir.path(), &v, |_, _| panic!()).is_err());
    }
    #[test]
    fn private_only_and_failed_rows_are_not_success() {
        let dir = tempfile::tempdir().unwrap();
        let song = Uuid::new_v4().to_string();
        let folder = Uuid::new_v4().to_string();
        for visibility in ["public", "unknown", "private"] {
            let v = approved(dir.path(), json!({"action":"playlist_add","song":song,"folder":folder}));
            let mut writes = 0;
            let result = change(dir.path(), &v, |tool, args| {
                if tool == "playlists-list" {
                    return Ok(json!({"playlists":[{"id":folder,"visibility":visibility}]}));
                }
                writes += 1;
                assert_eq!(tool, "playlists-add-clips");
                assert_eq!(args, json!({"id":folder,"clip_ids":[song]}));
                Ok(json!({"failed":[song]}))
            })
            .unwrap();
            assert_eq!(writes, i32::from(visibility == "private"));
            assert_eq!(result["ok"], false);
        }
        let v = approved(dir.path(), json!({"action":"workspace_add","song":song,"folder":folder}));
        assert_eq!(
            change(dir.path(), &v, |tool, args| {
                assert_eq!(tool, "workspaces-update-clips");
                assert_eq!(args, json!({"id":folder,"add":[song]}));
                Ok(json!({"skipped":[song]}))
            })
            .unwrap()["ok"],
            false
        );
    }
    #[test]
    fn review_expires_and_success_is_single_use() {
        let dir = tempfile::tempdir().unwrap();
        let v = approved(dir.path(), json!({"action":"workspace_create","name":"Example"}));
        let path = dir.path().join("LibraryReviews").join(v["review"].as_str().unwrap());
        fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        assert!(change(dir.path(), &v, |_, _| panic!()).is_err());
        let current = approved(dir.path(), v["change"].clone());
        assert_eq!(
            change(dir.path(), &current, |name, args| {
                assert_eq!(name, "workspaces-create");
                assert_eq!(args, json!({"name":"Example"}));
                Ok(json!({"id":"created"}))
            })
            .unwrap()["ok"],
            true
        );
        assert!(change(dir.path(), &current, |_, _| panic!()).is_err());
    }

    #[test]
    fn write_contracts_are_closed() {
        let song = Uuid::new_v4().to_string();
        assert_eq!(
            route(&json!({"action":"playlist_create","name":"Test"})).unwrap(),
            ("playlists-create", json!({"name":"Test","visibility":"private"}))
        );
        assert_eq!(
            route(&json!({"action":"workspace_create","name":"Test"})).unwrap(),
            ("workspaces-create", json!({"name":"Test"}))
        );
        for (action, tool) in [("like", "audio-like"), ("dislike", "audio-like"), ("clear_rating", "audio-unlike")] {
            let (name, args) = route(&json!({"action":action,"song":song})).unwrap();
            assert_eq!(name, tool);
            assert_eq!(args.get("dislike"), (action != "clear_rating").then_some(&json!(action == "dislike")));
        }
        for action in ["title", "caption", "lyrics", "cover_image_id"] {
            let (_, args) = route(&json!({"action":action,"song":song,"value":"ast_test"})).unwrap();
            assert_eq!(args, json!({"id":song,action:"ast_test"}));
        }
        for c in [
            json!({"action":"playlist_create","name":"Test","visibility":"public"}),
            json!({"action":"caption","song":song,"value":"x".repeat(501)}),
            json!({"action":"publish","song":song}),
            json!({"action":"title","song":"bad","value":"x"}),
        ] {
            assert!(route(&c).is_err());
        }
    }
    #[test]
    fn catalog_omits_private_fields() {
        let data = catalog(&json!({"source":"profile"}), |tool, args| {
            assert_eq!(tool, "account-me");
            assert_eq!(args, json!({}));
            Ok(json!({"handle":"demo","email":"private"}))
        })
        .unwrap();
        assert!(!data.to_string().contains("private"));
        let data=catalog(&json!({"source":"visuals","cursor":"next"}),|tool,args|{
            assert_eq!(tool,"visuals-library");assert_eq!(args,json!({"limit":20,"cursor":"next"}));
            Ok(json!({"jobs":[{"assets":[{"asset_id":"ast_test","media_type":"image","status":"ready","url":"private","thumbnail_url":"https://cdn1.suno.ai/visual/abc.jpg","suno_url":"https://suno.com/visual/abc"},{"asset_id":"ast_vid","media_type":"video","status":"ready","duration_s":5,"suno_url":"https://suno.com.example/visual/id","thumbnail_url":"https://cdn1.suno.ai/visual/private.jpg?token=private"}]}],"cursor":"more"}))
        }).unwrap();
        assert_eq!(data["songs"][0]["id"], "ast_test");
        assert_eq!(data["songs"][0]["thumbnail_url"], "https://cdn1.suno.ai/visual/abc.jpg");
        assert_eq!(data["songs"][0]["suno_url"], "https://suno.com/visual/abc");
        assert_eq!(data["songs"][1]["kind"], "video");
        assert_eq!(data["songs"][1]["duration_s"], 5.0);
        assert!(data["songs"][1]["suno_url"].is_null() && data["songs"][1]["thumbnail_url"].is_null());
        assert_eq!(data["next_cursor"], "more");
        assert!(!data.to_string().contains("private"));
        assert!(catalog(&json!({"source":"video-create"}), |_, _| panic!()).is_err());
    }
}
