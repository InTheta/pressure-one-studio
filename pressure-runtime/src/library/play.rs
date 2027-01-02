// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Play and local imports never spend credits. Only a separate reviewed unlock can confirm.
use super::*;

fn refused(code: &str, message: &str) -> V {
    json!({"ok":false,"code":code,"message":message})
}

/// The file type asked for, or None when any is wanted. A misspelled one is never a default.
fn wanted_format(v: &V) -> R<Option<&'static str>> {
    match (&v["format"], v["format"].as_str()) {
        (V::Null, _) => Ok(None),
        (_, Some("mp3")) => Ok(Some("mp3")),
        (_, Some("wav")) => Ok(Some("wav")),
        _ => Err("Invalid audio format".into()),
    }
}

/// Why Suno could not be read, told apart so each has its own next step.
pub(super) fn explain(error: &str, other: &str) -> V {
    let (code, message) = match error {
        "login" => ("sign_in_required", "Sign in to Suno and try again."),
        "access_denied" => ("access_denied", "This Suno account has no access to this."),
        "quota_exhausted" => ("quota_exhausted", "Suno limit reached. Try again later."),
        "Suno unavailable" => ("provider_missing", "Connect Suno in Codex and try again."),
        UNREACHABLE => {
            (UNREACHABLE, "Suno did not answer. Check your connection. If you are online, sign in to Suno again.")
        }
        e if no_codex(e) => ("provider_missing", GET_CODEX),
        "Unavailable" => ("tool_missing", "This Suno connection does not offer this. Check its permissions in Codex."),
        _ => ("suno_failed", other),
    };
    let mut reply = refused(code, message);
    reply["needs_login"] = json!(code == "sign_in_required");
    reply
}

/// Offline listing. Keep duplicate titles distinct and never scan unrelated folders.
pub(super) fn on_disk(root: &Path, v: &V) -> R<V> {
    let query = v["query"].as_str().unwrap_or("").trim().to_lowercase();
    let start = v["cursor"].as_str().unwrap_or("");
    let folder = root.join("Suno");
    let mut ids = Vec::new();
    if folder.is_dir() && !folder.is_symlink() {
        for entry in fs::read_dir(folder)?.flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            if id.as_str() > start && Uuid::parse_str(&id).is_ok_and(|uuid| uuid.to_string() == id) {
                ids.push(id);
            }
        }
    }
    ids.sort();
    let mut songs = Vec::new();
    let mut cursor = V::Null;
    for id in ids {
        let Some(path) = cached_in(root, &id, None) else { continue };
        let title = browser::local_title(&path);
        let mut song = json!({"id":id,"path":path,"title":title,"status":"complete"});
        browser::annotate(root, &id, &mut song, &V::Null);
        if !["id", "title", "part", "source_title", "source_id", "model", "version"]
            .iter()
            .any(|k| song[*k].as_str().is_some_and(|s| s.to_lowercase().contains(&query)))
        {
            continue;
        }
        if songs.len() == 100 {
            cursor = songs.last().map(|song: &V| song["id"].clone()).unwrap_or_default();
            break;
        }
        audio::describe(&mut song, Some(&path));
        song["display_name"] =
            json!(browser::take_label(title, &id, &song["duration_seconds"], song["duration_estimated"] == true));
        songs.push(song);
    }
    Ok(json!({"ok":true,"songs":songs,"message":format!("{} on this computer",songs.len()),"next_cursor":cursor}))
}

/// The person explicitly picked a local export for this exact take. Keep the
/// source untouched. Do not infer ownership or identity from duplicate titles.
pub(super) fn local_copy(root: &Path, v: &V) -> R<V> {
    let id = uid(&v["audio_id"])?;
    let import = || -> R<PathBuf> {
        let source = Path::new(v["source"].as_str().ok_or("Missing source")?);
        let ext = source.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        if !source.is_absolute() || !matches!(ext.as_str(), "wav" | "mp3") {
            return Err("Choose WAV or MP3".into());
        }
        let mut info = json!({});
        audio::inspect(&mut info, source, Some(&ext))?;
        let len = info["bytes"].as_u64().ok_or("Missing size")?;
        if !(45..=400_000_000).contains(&len) {
            return Err("Invalid size".into());
        }
        let mut bytes = Vec::new();
        fs::File::open(source)?.take(len + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != len {
            return Err("Source changed".into());
        }
        let cache = root.join("Suno");
        let dir = cache.join(&id);
        fs::create_dir_all(&dir)?;
        if cache.is_symlink() || dir.canonicalize()?.parent() != Some(cache.canonicalize()?.as_path()) {
            return Err("Invalid destination".into());
        }
        // A copy of the other type is not the file that was picked.
        if let Some(path) = cached_in(root, &id, Some(&ext)) {
            return Ok(path);
        }
        let title = clean(source.file_stem().and_then(|s| s.to_str()).unwrap_or("Export"))
            .replace(|c: char| !c.is_alphanumeric() && !" ._-()".contains(c), "_");
        let path = dir.join(format!("Local - {title}.{ext}"));
        jobs::publish_audio(path.clone(), bytes)?;
        Ok(path)
    };
    Ok(match import() {
        Ok(path) => json!({"ok":true,"id":id,"path":path}),
        Err(_) => refused("local_invalid", "Could not copy this file. Choose a readable WAV or MP3 up to 400 MB."),
    })
}

// A local receipt only blocks a second charge. It never grants access to audio.
// An ordinary, unconfirmed request can still refresh a lost file from Suno.
fn unlock_ids(root: &Path, id: &str) -> Vec<String> {
    let mut ids = vec![id.to_owned()];
    let mut row = json!({});
    browser::annotate(root, id, &mut row, &V::Null);
    if let Some(source) = row["source_id"].as_str() {
        ids.push(source.to_owned());
    }
    ids
}

pub(super) fn paid_before(root: &Path, id: &str) -> bool {
    let receipts = root.join("SunoUnlocks");
    unlock_ids(root, id).into_iter().any(|key| receipts.join(key).is_file())
}

/// Separate from Play. One explicit decision covers one MP3 for a named ID.
/// Check again after taking a cross-process lock. Never retry a paid call.
pub(super) fn unlock(
    root: &Path,
    v: &V,
    mut read: impl FnMut(&str, V) -> R<V>,
    get: impl FnOnce(&str) -> R<Vec<u8>>,
) -> R<V> {
    let id = uid(&v["audio_id"])?;
    if v["approved_song"] != id || v["download_credits"].as_u64() != Some(1) {
        return Err("Review the song and its download credit first".into());
    }
    // The reviewed prompt names an MP3.
    if !v["format"].is_null() {
        return Err("An unlock saves MP3 only".into());
    }
    fs::create_dir_all(root)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".suno-download.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(refused("busy", "Another download is underway. Check again when it finishes."));
    }
    let mut submitted = false;
    let result = play(
        root,
        v,
        |tool, mut args| {
            let check = read(tool, args.clone())?;
            if tool == "audio-download" && check["status"] == "requires_credit" {
                if submitted || cached_in(root, &id, None).is_some() {
                    return Err("Check local audio".into());
                }
                if paid_before(root, &id) {
                    return Ok(check);
                }
                submitted = true;
                args["confirm"] = json!(true);
                let answer = read(tool, args)?;
                // Record success before transferring bytes: a broken download must not
                // prompt another purchase for this take or its confirmed stem group.
                let receipts = root.join("SunoUnlocks");
                if answer["status"] == "ok" && !receipts.is_symlink() {
                    for key in unlock_ids(root, &id) {
                        let _ = publish(&receipts, &key, b"");
                    }
                }
                return Ok(answer);
            }
            Ok(check)
        },
        get,
    );
    if submitted && !matches!(&result, Ok(reply) if reply["ok"] == true) {
        return Ok(refused(
            "check_download",
            "Unlock requested. Check Suno downloads, then use Play to retry without spending.",
        ));
    }
    result
}

/// Audio for one song: the format in `v`, or any local copy and else an MP3 without one. An
/// explicit format is matched in the cache and at Suno, and never replaced by the other.
pub(super) fn play(
    root: &Path,
    v: &V,
    mut read: impl FnMut(&str, V) -> R<V>,
    get: impl FnOnce(&str) -> R<Vec<u8>>,
) -> R<V> {
    use jobs::ResultData;
    let id = uid(&v["audio_id"])?;
    let format = wanted_format(v)?;
    let ready = |path: PathBuf| {
        let kind = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        json!({"ok":true,"id":id,"path":path,"format":kind,"message":"Ready to play."})
    };
    if let Some(path) = cached_in(root, &id, format) {
        return Ok(ready(path));
    }
    let mut state = String::from("complete");
    let mut page = V::Null;
    let result = prepare(
        root,
        &id,
        Some(format.unwrap_or("mp3")),
        |tool, args| {
            if tool == "audio-download" && cached_in(root, &id, format).is_some() {
                return Err("Local audio is now ready".into());
            }
            let data = read(tool, args)?;
            if tool == "audio-retrieve" {
                page = browser::page_link(&data);
                state = data["status"].as_str().unwrap_or_default().to_owned();
            }
            Ok(data)
        },
        get,
    );
    // A local import or another worker may have finished during the provider check.
    if let Some(path) = cached_in(root, &id, format) {
        return Ok(ready(path));
    }
    let mut reply = match result {
        Ok(ResultData::Audio(path, bytes)) => match jobs::publish_audio(path, bytes) {
            Ok(_) => cached_in(root, &id, format).map(ready).ok_or("Missing audio")?,
            // Another window can publish the same song first.
            Err(_) => cached_in(root, &id, format)
                .map(ready)
                .unwrap_or_else(|| refused("audio_invalid", "Suno sent audio that could not be read. Try again.")),
        },
        Ok(ResultData::Blocked("audio_locked", _)) => refused(
            "audio_locked",
            "Suno asks 1 download credit for this song. Use a local export or play it on Suno. No credit used.",
        ),
        Ok(ResultData::Blocked(code, message)) => refused(code, message),
        Ok(ResultData::Failed(message)) => refused("preparing", message),
        Ok(_) => return Err("Unexpected result".into()),
        Err(_) if matches!(state.as_str(), "error" | "failed" | "deleted" | "unavailable") => {
            refused("unavailable", "Suno has no audio for this song. Use a local export if you have one.")
        }
        Err(_) if state != "complete" => refused("preparing", "Suno is still preparing this audio. Try again shortly."),
        Err(err) => explain(&err.to_string(), "Could not get this audio from Suno. Try again."),
    };
    if !page.is_null() && reply["ok"] == false {
        reply["song_url"] = page;
    }
    reply["id"] = json!(id);
    if reply["ok"] == false
        && let Some(format) = format
    {
        reply["format"] = json!(format);
    }
    Ok(reply)
}

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
