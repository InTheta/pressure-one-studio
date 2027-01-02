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
    for (error, code) in [
        ("login", "sign_in_required"),
        ("Suno unavailable", "provider_missing"),
        ("Unavailable", "tool_missing"),
        ("unreachable", "unreachable"),
    ] {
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

#[test]
fn a_confirmed_split_can_be_found_by_parent_or_part_after_restarting() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let song = Uuid::from_u128(1).to_string();
    let stem = Uuid::from_u128(2).to_string();
    let split = format!("stemgrp_{}", Uuid::new_v4());
    for (id, name) in [(&song, "Original"), (&stem, "Extract")] {
        let folder = root.join("Suno").join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("Local - {name}.MP3")), silence()).unwrap();
    }
    let data = json!({"status":"complete","stems":[{"audio_id":stem,"take":2,"stem_type":"bass","model_name":"chirp","version":"6.1","prompt":"private"}]});
    browser::group(root, &song, &split, &data).unwrap();
    let page = browser::list(root,&json!({"query":"original"}), |_,_|Ok(json!({"items":[{"id":stem,"title":"Extract"},{"id":song,"title":"Original"},{"id":stem,"title":"Duplicate"}]}))).unwrap();
    assert_eq!(page["songs"].as_array().unwrap().len(), 2);
    assert_eq!(page["songs"][1]["group_ids"], json!([split]));
    let online = &page["songs"][0];
    for q in ["bass", "chirp", "6.1", "original", &song] {
        let local = on_disk(root, &json!({"query":q})).unwrap();
        let row = local["songs"].as_array().unwrap().iter().find(|s| s["id"] == stem).unwrap();
        for (k, v) in [
            ("source_id", song.as_str()),
            ("part", "bass"),
            ("take", "2"),
            ("group_id", split.as_str()),
            ("source_title", "Original"),
            ("model", "chirp"),
            ("version", "6.1"),
        ] {
            assert_eq!(row[k], v, "local {k}");
            assert_eq!(online[k], v, "provider {k}");
        }
        assert!(!row.to_string().contains("private"));
    }
    let files = inventory::list(root);
    assert!(
        files["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["take"].as_str().unwrap().contains(&split) && f["full_mix"] == false)
    );
    let ask = json!({"audio_id":stem,"approved_song":stem,"download_credits":1});
    let again = unlock(root, &ask, |_, _| panic!("must never charge for local audio"), |_| panic!()).unwrap();
    assert_eq!(again["format"], "mp3");
    assert_eq!(again["path"], online["path"]);
}

#[test]
fn cache_arriving_during_a_credit_check_wins_before_confirm() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = Uuid::new_v4().to_string();
    let v = json!({"audio_id":id,"approved_song":id,"download_credits":1});
    let answer = unlock(
        root,
        &v,
        |tool, args| {
            if tool == "audio-retrieve" {
                return unlocked(tool, args);
            }
            assert!(args["confirm"].is_null());
            let folder = root.join("Suno").join(&id);
            fs::create_dir_all(&folder).unwrap();
            for file in ["z.mp3", "a.MP3"] {
                fs::write(folder.join(file), silence()).unwrap();
            }
            Ok(json!({"status":"requires_credit"}))
        },
        |_| panic!("network"),
    )
    .unwrap();
    assert_eq!(answer["ok"], true);
    assert!(answer["path"].as_str().unwrap().ends_with("a.MP3"));
}

#[test]
fn local_download_retains_only_bounded_model_labels() {
    let root = tempfile::tempdir().unwrap();
    let id = Uuid::new_v4().to_string();
    let v = json!({"audio_id":id});
    let answer=play(root.path(),&v,|tool,args|{
        if tool=="audio-retrieve"{return Ok(json!({"status":"complete","title":"Fixture","metadata":{"model_name":"chirp","model_version":"6.1","take":2,"prompt":"hidden","url":"https://example.invalid/secret"}}))}
        unlocked(tool,args)
    },|_|Ok(silence())).unwrap();
    assert_eq!(answer["ok"], true);
    let rows = on_disk(root.path(), &json!({"query":"6.1"})).unwrap();
    assert_eq!(rows["songs"][0]["model"], "chirp");
    assert_eq!(rows["songs"][0]["take"], "2");
    let file = root.path().join("Suno").join(&id).join("details.json");
    let data: V = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(data, json!({"model":"chirp","version":"6.1","take":"2"}));
}

#[test]
fn a_broken_transfer_does_not_buy_the_same_song_or_its_stems_twice() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = Uuid::new_v4().to_string();
    let stem = Uuid::new_v4().to_string();
    let group = format!("stemgrp_{}", Uuid::new_v4());
    browser::group(
        root,
        &source,
        &group,
        &json!({"status":"complete","stems":[{"audio_id":stem,"stem_type":"drums"}]}),
    )
    .unwrap();
    let mut charges = 0;
    for id in [&source, &source, &stem] {
        let ask = json!({"audio_id":id,"approved_song":id,"download_credits":1});
        let result = unlock(
            root,
            &ask,
            |tool, args| {
                if tool == "audio-retrieve" {
                    return unlocked(tool, args);
                }
                if args["confirm"] == true {
                    charges += 1;
                    return Ok(json!({"status":"ok","format":"mp3","url":URL}));
                }
                Ok(json!({"status":"requires_credit"}))
            },
            |_| Err("transfer interrupted".into()),
        )
        .unwrap();
        assert_eq!(result["code"], "check_download");
        assert_eq!(charges, 1);
    }
    // A free response can still restore the download. A receipt cannot supply audio.
    let restored = play(root, &json!({"audio_id":stem}), unlocked, |_| Ok(silence())).unwrap();
    assert_eq!(restored["ok"], true);
    assert!(!paid_before(root, &Uuid::new_v4().to_string()));
}
