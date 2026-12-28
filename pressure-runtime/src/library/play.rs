// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Play and local imports never spend credits. Only a separate reviewed unlock can confirm.
use super::*;

fn refused(code: &str, message: &str) -> V {
    json!({"ok":false,"code":code,"message":message})
}

/// Why Suno could not be read, told apart so each has its own next step.
pub(super) fn explain(error: &str, other: &str) -> V {
    let (code, message) = match error {
        "login" => ("sign_in_required", "Sign in to Suno and try again."),
        "access_denied" => ("access_denied", "This Suno account has no access to this."),
        "quota_exhausted" => ("quota_exhausted", "Suno limit reached. Try again later."),
        "Suno unavailable" => ("provider_missing", "Connect Suno in Codex and try again."),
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
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Local audio");
        let title = stem.strip_prefix("Suno - ").unwrap_or(stem);
        if !title.to_lowercase().contains(&query) && !id.contains(&query) {
            continue;
        }
        if songs.len() == 100 {
            cursor = songs.last().map(|song: &V| song["id"].clone()).unwrap_or_default();
            break;
        }
        let mut song = json!({"id":id,"path":path,"title":title,"status":"complete"});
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
        if let Some(path) = cached_in(root, &id, None) {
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
                submitted = true;
                args["confirm"] = json!(true);
                return read(tool, args);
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

pub(super) fn play(
    root: &Path,
    v: &V,
    mut read: impl FnMut(&str, V) -> R<V>,
    get: impl FnOnce(&str) -> R<Vec<u8>>,
) -> R<V> {
    use jobs::ResultData;
    let id = uid(&v["audio_id"])?;
    let ready = |path: PathBuf| json!({"ok":true,"id":id,"path":path,"message":"Ready to play."});
    if let Some(path) = cached_in(root, &id, None) {
        return Ok(ready(path));
    }
    let mut state = String::from("complete");
    let mut page = V::Null;
    let result = prepare(
        root,
        &id,
        Some("mp3"),
        |tool, args| {
            let data = read(tool, args)?;
            if tool == "audio-retrieve" {
                page = browser::page_link(&data);
                state = data["status"].as_str().unwrap_or_default().to_owned();
            }
            Ok(data)
        },
        get,
    );
    let mut reply = match result {
        Ok(ResultData::Audio(path, bytes)) => match jobs::publish_audio(path, bytes) {
            Ok(_) => cached_in(root, &id, None).map(ready).ok_or("Missing audio")?,
            // Another window can publish the same song first.
            Err(_) => cached_in(root, &id, None)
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
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://cdn1.suno.ai/fixture.mp3?signature=private";

    // MPEG-1 Layer III silence at 48 kHz and 128 kb/s.
    fn silence() -> Vec<u8> {
        let mut frame = [0u8; 384];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x94, 0]);
        frame.repeat(20)
    }

    fn unlocked(tool: &str, args: V) -> R<V> {
        assert!(args.get("confirm").is_none(), "a listen never confirms a credit");
        Ok(match tool {
            "audio-retrieve" => json!({"status":"complete","title":"Fixture: one/two"}),
            "audio-download" => json!({"status":"ok","format":args["format"],"url":URL}),
            _ => panic!("{tool} is not part of a listen"),
        })
    }

    #[test]
    fn unlocked_audio_is_validated_published_once_and_then_read_locally() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        let v = json!({"audio_id":id});
        let reply = play(root.path(), &v, unlocked, |url| {
            assert_eq!(url, URL);
            Ok(silence())
        })
        .unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["id"], id);
        assert!(!reply.to_string().contains("signature"));
        let path = PathBuf::from(reply["path"].as_str().unwrap());
        assert_eq!(fs::read(&path).unwrap(), silence());
        assert_eq!(path.file_name().unwrap(), "Suno - Fixture_ one_two.mp3");
        let again = play(root.path(), &v, |_, _| panic!("asked again"), |_| panic!("fetched again")).unwrap();
        assert_eq!(again, reply);
        assert!(!root.path().join("GenerationJobs").exists());
        // A damaged WAV must not mask a playable MP3.
        let wav = path.with_extension("wav");
        fs::write(&wav, [0; 64]).unwrap();
        assert_eq!(cached_in(root.path(), &id, None), Some(path.clone()));
        assert_eq!(cached_in(root.path(), &id, Some("mp3")), Some(path));
    }

    #[test]
    fn unlock_is_bound_to_one_song_and_rechecks_price_and_disk() {
        for locked in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let id = Uuid::new_v4().to_string();
            let mut v = json!({"audio_id":id,"approved_song":"another","download_credits":1});
            assert!(unlock(root.path(), &v, |_, _| panic!(), |_| panic!()).is_err());
            v["approved_song"] = json!(id);
            let mut confirms = vec![];
            let reply = unlock(
                root.path(),
                &v,
                |tool, args| {
                    if tool == "audio-retrieve" {
                        return unlocked(tool, args);
                    }
                    assert_eq!(args["id"], id);
                    let paid = args["confirm"] == true;
                    confirms.push(paid);
                    if locked && !paid {
                        return Ok(json!({"status":"requires_credit"}));
                    }
                    Ok(json!({"status":"ok","format":"mp3","url":URL}))
                },
                |_| Ok(silence()),
            )
            .unwrap();
            assert_eq!(reply["ok"], true);
            assert_eq!(confirms, if locked { vec![false, true] } else { vec![false] });
            assert_eq!(unlock(root.path(), &v, |_, _| panic!(), |_| panic!()).unwrap()["path"], reply["path"]);
        }
    }

    #[test]
    fn local_export_becomes_a_cached_preview_for_one_id_only() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        let source = root.path().join("Twin.MP3");
        let v = json!({"audio_id":id,"source":source});
        fs::write(&source, [0; 96]).unwrap();
        assert_eq!(local_copy(root.path(), &v).unwrap()["ok"], false);
        fs::write(&source, silence()).unwrap();
        let copy = local_copy(root.path(), &v).unwrap();
        assert_eq!(copy["ok"], true);
        assert_eq!(fs::read(source).unwrap(), silence());
        let reply = play(root.path(), &v, |_, _| panic!("provider"), |_| panic!("network")).unwrap();
        assert_eq!(copy["path"], reply["path"]);
        let local = browser::list(root.path(), &json!({"source":"local","query":"twin"}), |_, _| panic!()).unwrap();
        assert_eq!(local["songs"][0]["id"], id);
        assert_eq!(local["songs"][0]["path"], copy["path"]);
        assert!(cached_in(root.path(), &Uuid::new_v4().to_string(), None).is_none());
    }

    #[test]
    fn locked_pending_and_failed_songs_say_why_and_leave_no_file() {
        let root = tempfile::tempdir().unwrap();
        let v = json!({"audio_id":Uuid::new_v4().to_string()});
        for (status, download, code) in [
            ("complete", json!({"status":"requires_credit"}), "audio_locked"),
            ("complete", json!({"status":"processing"}), "preparing"),
            ("complete", json!({"reason":"no_permission"}), "access_denied"),
            ("complete", json!({"reason":"rate_limited"}), "quota_exhausted"),
            ("complete", json!({"status":"ok","format":"mp3","url":"https://example.invalid/a.mp3"}), "suno_failed"),
            ("error", V::Null, "unavailable"),
            ("streaming", V::Null, "preparing"),
        ] {
            let reply = play(
                root.path(),
                &v,
                |tool, args| {
                    assert!(args.get("confirm").is_none());
                    Ok(if tool == "audio-retrieve" { json!({"status":status}) } else { download.clone() })
                },
                |_| panic!("nothing to fetch"),
            )
            .unwrap();
            assert_eq!((&reply["ok"], &reply["code"]), (&json!(false), &json!(code)), "{reply}");
            assert!(reply["path"].is_null() && !reply["message"].as_str().unwrap().is_empty());
        }
        for (error, code) in
            [("login", "sign_in_required"), ("Suno unavailable", "provider_missing"), ("Unavailable", "tool_missing")]
        {
            let reply = play(root.path(), &v, |_, _| Err(error.into()), |_| panic!("fetched")).unwrap();
            assert_eq!(reply["code"], code);
        }
        // An error page, a truncated frame and a dropped transfer never become a playable file.
        for body in [Ok(b"<html>expired</html>".to_vec()), Ok(silence()[..100].to_vec()), Err("dropped".into())] {
            let reply = play(root.path(), &v, unlocked, |_| body).unwrap();
            assert_eq!(reply["ok"], false, "{reply}");
        }
        assert!(cached_in(root.path(), v["audio_id"].as_str().unwrap(), None).is_none());
        assert!(play(root.path(), &json!({"audio_id":"../x"}), unlocked, |_| panic!()).is_err());
    }
}
