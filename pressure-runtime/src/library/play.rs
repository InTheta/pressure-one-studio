// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio for one listen. Uses a local file or a download the account has already
//! unlocked. Never confirms a credit, and leaves no entry in the generation history.
use super::*;

fn refused(code: &str, message: &str) -> V {
    json!({"ok":false,"code":code,"message":message})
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
    let mut finished = true;
    let result = prepare(
        root,
        &id,
        Some("mp3"),
        |tool, args| {
            let data = read(tool, args)?;
            if tool == "audio-retrieve" {
                finished = data["status"] == "complete";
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
        Ok(ResultData::Blocked("audio_locked", _)) => {
            refused("audio_locked", "Locked on Suno. Play it there, or unlock it there first. No credit used.")
        }
        Ok(ResultData::Blocked(code, message)) => refused(code, message),
        Ok(ResultData::Failed(message)) => refused("preparing", message),
        Ok(_) => return Err("Unexpected result".into()),
        Err(_) if !finished => refused("preparing", "Suno is still preparing this audio. Try again shortly."),
        Err(err) => match err.to_string().as_str() {
            "login" => refused("sign_in_required", "Sign in to Suno and try again."),
            "access_denied" => refused("access_denied", "This account cannot play the song here."),
            "quota_exhausted" => refused("quota_exhausted", "Suno download limit reached."),
            "Suno unavailable" => refused("provider_missing", "Connect Suno in Codex and try again."),
            _ => refused("play_failed", "Could not get this audio from Suno. Try again."),
        },
    };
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
        // A WAV saved later is the better local copy.
        let wav = path.with_extension("wav");
        fs::write(&wav, [0; 64]).unwrap();
        assert_eq!(cached_in(root.path(), &id, None), Some(wav));
        assert_eq!(cached_in(root.path(), &id, Some("mp3")), Some(path));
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
            ("complete", json!({"status":"ok","format":"mp3","url":"https://example.invalid/a.mp3"}), "play_failed"),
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
        for (error, code) in [("login", "sign_in_required"), ("Suno unavailable", "provider_missing")] {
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
