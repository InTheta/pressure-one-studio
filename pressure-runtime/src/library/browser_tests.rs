// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
#[test]
fn song_labels_keep_titles_and_follow_ids_across_pages() {
    let d = tempfile::tempdir().unwrap();
    let a = Uuid::from_u128(1).to_string();
    let b = Uuid::from_u128(2).to_string();
    let page = list(d.path(), &json!({}), |_, _| {
        Ok(json!({"items":[{"id":b,"title":"Twin"},{"id":a,"title":"Twin","metadata":{"duration":119.9,"bpm":"127.5","musical_key":"D minor"}}]}))
    })
    .unwrap();
    assert_eq!(page["songs"][0]["display_name"], "Twin · #00000002");
    assert_eq!(page["songs"][1]["display_name"], "Twin · 2:00 · #00000001");
    assert_eq!(page["songs"][1]["title"], "Twin");
    assert_eq!(page["songs"][1]["bpm"], 127.5);
    assert_eq!(page["songs"][1]["musical_key"], "D minor");
    assert_eq!(page["songs"][1]["id"], a);
}

#[test]
fn partial_group_preserves_take_and_missing_count() {
    let root = tempfile::tempdir().unwrap();
    let source = Uuid::new_v4().to_string();
    let split = Uuid::new_v4().to_string();
    let id = Uuid::new_v4().to_string();
    let data = json!({"status":"partial","stems":[{"audio_id":id,"take":2,"stem_type":"bass","status":"complete","tempo":124,"key_signature":"F#m"},{"status":"error"}]});
    let reply = group(root.path(), &source, &split, &data).unwrap();
    assert_eq!(reply["missing"], 1);
    assert_eq!(reply["songs"][0]["take"], "2");
    assert_eq!(reply["songs"][0]["source_id"], source);
    assert_eq!(reply["songs"][0]["bpm"], 124.0);
    assert_eq!(reply["songs"][0]["musical_key"], "F#m");
    assert_eq!(known(root.path(), &source), vec![split]);
}
#[test]
fn remote_artwork_is_independent_of_local_audio_and_never_a_signed_link() {
    let d = tempfile::tempdir().unwrap();
    let cover = "https://cdn1.suno.ai/abc_123.jpeg";
    let page = list(d.path(), &json!({}), |_, _| {
        Ok(json!({"items":[{"id":Uuid::new_v4().to_string(),"cover_image_large_url":cover,
            "cover_image_url":"https://cdn1.suno.ai/private.jpg?token=private"}]}))
    })
    .unwrap();
    assert!(page["songs"][0]["path"].is_null());
    assert_eq!(page["songs"][0]["thumbnail_url"], cover);
    assert!(!page.to_string().contains("private"));
}

#[test]
fn song_facts_are_kept_only_when_well_formed() {
    let d = tempfile::tempdir().unwrap();
    let ids: Vec<_> = (0..3).map(|_| Uuid::new_v4().to_string()).collect();
    let page = list(d.path(), &json!({}), |_, _| {
        Ok(json!({"items":[
            {"id":ids[0],"title":"Same","created_at":"2026-12-12T10:00:00Z","metadata":{"duration":61.5,"style":"dub"}},
            {"id":ids[1],"title":"Same","created_at":"../../secret","duration":-4},
            {"id":ids[2],"title":"Same"}]}))
    })
    .unwrap();
    assert_eq!(page["songs"][0]["created_at"], "2026-12-12");
    assert_eq!(page["songs"][0]["duration_seconds"], 61.5);
    for (i, link) in [
        json!("https://suno.com/song/a-1"),
        json!("https://suno.com.example/song/a"),
        json!("https://suno.com/song/a?token=x"),
        V::Null,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(page_link(&json!({"song_url":link})), if i == 0 { link } else { V::Null });
    }
    for i in [1, 2] {
        assert!(page["songs"][i]["created_at"].is_null() && page["songs"][i]["duration_seconds"].is_null());
    }
}
#[test]
fn seventeen_pages_reach_every_song_and_an_empty_or_repeated_cursor_ends_the_list() {
    let d = tempfile::tempdir().unwrap();
    let mut ids = std::collections::HashSet::new();
    let (mut cursor, mut pages) = (V::Null, 0);
    loop {
        let page = list(d.path(), &json!({"source":"songs","cursor":cursor}), |tool, args| {
            assert_eq!((tool, &args["limit"]), ("library-list", &json!(50)));
            let start: u128 = args["cursor"].as_str().map_or(0, |c| c.parse().unwrap());
            let end = (start + 50).min(814);
            let items: Vec<_> = (start..end).map(|n| json!({"id":Uuid::from_u128(n + 1).to_string()})).collect();
            Ok(json!({"items":items,"next_cursor":if end < 814 { end.to_string() } else { String::new() }}))
        })
        .unwrap();
        pages += 1;
        ids.extend(page["songs"].as_array().unwrap().iter().map(|s| s["id"].to_string()));
        cursor = page["next_cursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    assert_eq!((pages, ids.len()), (17, 814));
    let same = json!({"cursor":"a"});
    let page = list(d.path(), &same, |_, _| Ok(json!({"items":[],"next_cursor":"a"}))).unwrap();
    assert!(page["next_cursor"].is_null());
}

#[test]
fn a_failed_page_says_what_to_repair() {
    let d = tempfile::tempdir().unwrap();
    for (error, code) in [
        ("login", "sign_in_required"),
        ("Suno unavailable", "provider_missing"),
        ("Unavailable", "tool_missing"),
        ("unreachable", "unreachable"),
        ("access_denied", "access_denied"),
        ("dropped", "suno_failed"),
    ] {
        let reply = list(d.path(), &json!({}), |_, _| Err(error.into())).unwrap();
        assert_eq!((&reply["ok"], &reply["code"]), (&json!(false), &json!(code)));
        assert_eq!(reply["needs_login"], code == "sign_in_required");
    }
}

#[test]
fn page_and_scope() {
    let d = tempfile::tempdir().unwrap();
    let id = Uuid::new_v4().to_string();
    let group = Uuid::new_v4().to_string();
    let group = format!("stemgrp_{group}");
    remember(d.path(), &id, &group).unwrap();
    let v = json!({"source":"workspace","folder_id":id,"query":"beat","cursor":"a/b","origin":"cover","liked":true,"visibility":"private","downloaded":false});
    let page=list(d.path(),&v,|tool,args|{
        assert_eq!(tool,"library-search");
        assert_eq!(args,json!({"workspace_id":id,"query":"beat","cursor":"a/b","origin":"cover","liked":true,"visibility":"private","downloaded":false,"limit":50}));
        Ok(json!({"items":[{"id":id,"title":"Same"},{"id":"../","title":"Same"}],"next_cursor":"next"}))
    }).unwrap();
    assert_eq!(page["next_cursor"], "next");
    assert_eq!(page["songs"].as_array().unwrap().len(), 1);
    assert_eq!(page["songs"][0]["group_ids"], json!([group]));
    for (source, field) in [
        ("playlists", "playlists"),
        ("albums", "albums"),
        ("workspaces", "workspaces"),
        ("voices", "voices"),
        ("models", "custom_models"),
    ] {
        let page = list(d.path(), &json!({"source":source,"query":"Same"}), |_, args| {
            assert_eq!(args["limit"].is_null(), source == "workspaces");
            Ok(json!({(field):[{"id":id,"name":"Same"}]}))
        })
        .unwrap();
        assert_eq!(page["songs"][0]["title"], "Same");
    }
    for source in ["liked", "playlist", "album"] {
        let page = list(d.path(), &json!({"source":source,"folder_id":id,"query":"missing"}), |_, args| {
            assert!(args.get("query").is_none());
            assert_eq!(args.get("id").is_some(), source != "liked");
            Ok(json!({"items":[{"id":id,"title":"Same"}],"next_cursor":"next"}))
        })
        .unwrap();
        assert_eq!(page["songs"], json!([]));
        assert_eq!(page["next_cursor"], "next");
    }
    assert!(route(&json!({"source":"album","folder_id":"../"})).is_err());
    assert!(route(&json!({"source":"audio-create"})).is_err());
}

#[test]
fn library_stem_links_require_an_explicit_split_not_similar_titles() {
    let d = tempfile::tempdir().unwrap();
    let source = Uuid::new_v4().to_string();
    let split = format!("stemgrp_{}", Uuid::new_v4());
    let stem = Uuid::new_v4().to_string();
    let other = Uuid::new_v4().to_string();
    let bad = json!({"status":"complete","source_id":other,"stems":[{"audio_id":stem,"part":"bass"}]});
    assert!(group(d.path(), &source, &split, &bad).is_err());
    let page = list(d.path(), &json!({}), |_, _| {
        Ok(json!({"items":[
            {"id":other,"source_id":source,"title":"Song-bass","model":"https://example.invalid/secret"},
            {"id":stem,"metadata":{"source_id":source,"stem_type":"bass","group_id":split,"take":2}},
            {"id":source,"title":"Song","source_id":source,"part":"drums","group_id":split}
        ]}))
    })
    .unwrap();
    assert!(!page.to_string().contains("secret"));
    for i in [0, 2] {
        assert!(page["songs"][i]["source_id"].is_null());
        assert!(page["songs"][i]["part"].is_null());
    }
    assert_eq!(page["songs"][1]["source_id"], source);
    assert_eq!(page["songs"][1]["source_title"], "Song");
    assert_eq!(page["songs"][1]["part"], "bass");
    assert_eq!(page["songs"][1]["take"], "2");
}
