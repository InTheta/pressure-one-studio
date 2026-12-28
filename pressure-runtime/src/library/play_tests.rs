// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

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
fn each_format_is_cached_apart_and_never_replaces_the_other() {
    let root = tempfile::tempdir().unwrap();
    let id = Uuid::new_v4().to_string();
    let ask = |format: &str| json!({"audio_id":id,"format":format});
    let mp3 = play(root.path(), &ask("mp3"), unlocked, |_| Ok(silence())).unwrap();
    assert_eq!((&mp3["ok"], &mp3["format"]), (&json!(true), &json!("mp3")), "{mp3}");

    // With the MP3 on disk, a WAV is still asked for, once, and a refusal does not hand out the MP3.
    for (answer, code) in [
        (json!({"reason":"plan_required"}), "format_unavailable"),
        (json!({"reason":"format_unsupported"}), "format_unavailable"),
        (json!({"status":"requires_credit"}), "audio_locked"),
        (json!({"status":"processing"}), "preparing"),
        (json!({"status":"ok","format":"mp3","url":URL}), "suno_failed"),
    ] {
        let mut asked = vec![];
        let refused = play(
            root.path(),
            &ask("wav"),
            |tool, args| {
                if tool == "audio-retrieve" {
                    return unlocked(tool, args);
                }
                assert!(args.get("confirm").is_none(), "a format choice never confirms a credit");
                asked.push(args["format"].clone());
                Ok(answer.clone())
            },
            |_| panic!("nothing to fetch"),
        )
        .unwrap();
        assert_eq!((&refused["ok"], &refused["code"]), (&json!(false), &json!(code)), "{refused}");
        assert_eq!(refused["format"], "wav");
        assert!(refused["path"].is_null());
        assert_eq!(asked, [json!("wav")]);
    }
    // MP3 bytes under a WAV answer are not a WAV.
    assert_eq!(play(root.path(), &ask("wav"), unlocked, |_| Ok(silence())).unwrap()["ok"], false);

    let bytes = jobs::tests::wav();
    let wav = play(root.path(), &ask("wav"), unlocked, |_| Ok(bytes.clone())).unwrap();
    assert_eq!((&wav["ok"], &wav["format"]), (&json!(true), &json!("wav")), "{wav}");
    assert_ne!(wav["path"], mp3["path"]);
    assert_eq!(fs::read(wav["path"].as_str().unwrap()).unwrap(), bytes);
    for (format, first) in [("mp3", &mp3), ("wav", &wav)] {
        let again = play(root.path(), &ask(format), |_, _| panic!("asked"), |_| panic!("fetched")).unwrap();
        assert_eq!(&again, first);
    }
    for format in [json!("flac"), json!("WAV"), json!(1)] {
        let v = json!({"audio_id":id,"format":format});
        assert!(play(root.path(), &v, |_, _| panic!("asked"), |_| panic!("fetched")).is_err());
    }
    let v = json!({"audio_id":id,"approved_song":id,"download_credits":1,"format":"wav"});
    assert!(unlock(root.path(), &v, |_, _| panic!("asked"), |_| panic!("fetched")).is_err());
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
