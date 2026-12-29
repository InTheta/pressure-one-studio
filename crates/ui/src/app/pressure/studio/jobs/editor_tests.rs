// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn new_songs_prefer_available_v61_and_respect_explicit_defaults() {
    let mut editor = Editor::default();
    let account = json!({"allowed_models":["v6.0","v6.1"]});
    editor.prefer_song_model(&json!({"allowed_models":["v6.0"]}));
    assert!(editor.request()["suno"]["model"].is_null());
    editor.prefer_song_model(&account);
    assert_eq!(editor.request()["suno"]["model"], "v6.1");
    editor.settings = json!({});
    editor.model_chosen = true;
    editor.prefer_song_model(&account);
    assert!(editor.request()["suno"]["model"].is_null());
    editor.switch("sounds");
    editor.prefer_song_model(&account);
    assert!(editor.request()["suno"]["model"].is_null());
}

#[test]
fn parked_audio_and_timing_do_not_require_grants_or_make_an_empty_controls_object() {
    let mut s = Studio::default();
    s.jobs.account = json!({"features":["generate.custom","generate.simple"],"tools":["audio-create"]});
    s.edit_draft(
        &json!({"provider":"suno","mode":"custom","suno":{
            "lyrics":"One","style":"warm","negative_style":"brass","title":"First",
            "controls":{"audio_influence":0.8},"duration_strict":true,"duration_guidance":false
        }}),
        false,
    )
    .unwrap();
    assert_eq!(
        s.editor_request()["suno"],
        json!({"lyrics":"One","style":"warm","negative_style":"brass","title":"First"})
    );
    assert!(s.unsupported().is_some());
    s.jobs.editor.custom = false;
    s.jobs.editor.settings["description"] = json!("Intro");
    assert_eq!(s.editor_request()["suno"], json!({"description":"Intro"}));
    assert!(s.unsupported().is_none());
    s.jobs.editor.references = "first".into();
    assert!(s.unsupported().is_none(), "a reference song takes no Audio Influence");
    s.jobs.editor.references.clear();
    s.jobs.editor.settings["voice_id"] = json!("voice-1");
    assert!(s.unsupported().is_some());
    assert_eq!(s.editor_request()["suno"]["controls"], json!({"audio_influence":0.8}));
}

#[test]
fn a_request_holds_only_what_its_mode_takes() {
    let mut s = Studio::default();
    s.edit_draft(
        &json!({"provider":"suno","mode":"custom","suno":{"max_mode":true,"instrumental":true,"lyrics":"One"}}),
        false,
    )
    .unwrap();
    assert_eq!(s.editor_request()["suno"], json!({"instrumental":true}), "no style and no sung words");
    s.jobs.editor.settings["style"] = json!("ambient");
    s.jobs.editor.settings["midi_upload_id"] = json!("score");
    assert_eq!(s.editor_request()["suno"], json!({"instrumental":true,"style":"ambient","max_mode":true}));
    s.jobs.editor.custom = false;
    assert_eq!(s.editor_request()["suno"], json!({"instrumental":true,"midi_upload_id":"score"}));
    s.edit_draft(&json!({"provider":"suno","operation":"cover","audio_id":"a","suno":{"max_mode":true}}), false)
        .unwrap();
    assert_eq!(s.editor_request()["suno"], json!({"max_mode":true}), "a cover needs no words for it");
}

#[test]
fn text_longer_than_suno_takes_blocks_review_only_while_it_is_in_use() {
    let mut s = Studio::default();
    let long = "é".repeat(1001);
    s.edit_draft(&json!({"provider":"suno","mode":"custom","suno":{"lyrics":"One","style":long}}), false).unwrap();
    assert!(s.unsupported().is_some_and(|reason| reason.contains("Shorten")));
    s.jobs.editor.custom = false;
    assert!(s.unsupported().is_none());
    s.jobs.editor.custom = true;
    s.jobs.editor.settings["style"] = json!("é".repeat(1000));
    assert!(s.unsupported().is_none());
    for (operation, key, limit) in [("speech", "prompt", 2947), ("sounds", "description", 500)] {
        for (length, blocked) in [(limit, false), (limit + 1, true)] {
            let suno = json!({key:"a".repeat(length)});
            s.edit_draft(&json!({"provider":"suno","operation":operation,"suno":suno}), false).unwrap();
            assert_eq!(s.unsupported().is_some(), blocked, "{operation} {length}");
        }
    }
}

#[test]
fn an_upload_needs_the_upload_feature_once_the_account_is_known() {
    let mut s = Studio::default();
    s.jobs.suno = true;
    s.jobs.editor.set_upload_file("take.wav");
    assert!(s.unsupported().is_none());
    s.jobs.account = json!({"features":[],"tools":["audio-upload-create"]});
    assert!(s.unsupported().is_some());
    s.jobs.account["features"] = json!(["audio.upload"]);
    assert!(s.unsupported().is_none());
}

#[test]
fn cached_capabilities_block_unsupported_settings_without_blocking_local_edits() {
    let mut s = Studio::default();
    s.jobs.account = json!({"features":["generate.simple"],"tools":["audio-create"],"allowed_models":["default"]});
    s.edit_draft(&json!({"provider":"suno","suno":{"description":"text","controls":{"variety":0}}}), false).unwrap();
    assert!(s.unsupported().is_none());
    s.jobs.editor.settings["controls"]["weirdness"] = json!(0);
    assert!(s.unsupported().is_some());
    s.jobs.account["features"] = json!(["generate.simple", "controls.advanced"]);
    assert!(s.unsupported().is_none());
    s.jobs.editor.settings["model"] = json!("invalid");
    assert!(s.unsupported().is_some());
}
#[test]
fn legacy_prompt_is_bound_to_only_the_simple_description() {
    let mut s = Studio::default();
    s.draft_job(&json!({"provider":"suno","prompt":"example"})).unwrap();
    let j = s.jobs.current.clone().unwrap();
    assert!(s.matches_editor(&j));
    s.jobs.editor.settings["duration"] = json!(15);
    assert!(!s.matches_editor(&j));
}
#[test]
fn preset_retains_content_and_unset_differs_from_zero() {
    let mut s = Studio::default();
    s.edit_draft(&json!({"provider":"suno","suno":{"lyrics":"text","title":"name","style":"old"}}), false).unwrap();
    s.edit_draft(&json!({"provider":"suno","mode":"custom","suno":{"style":"new","controls":{"variety":0}}}), true)
        .unwrap();
    assert_eq!(
        s.editor_request()["suno"],
        json!({"title":"name","lyrics":"text","style":"new","controls":{"variety":0}})
    );
    assert!(s.edit_draft(&json!({"provider":"suno","suno":{"lyrics":"text","description":"mixed"}}), false).is_err());
}

#[test]
fn video_presets_keep_the_song_timing_and_review_preserves_other_forms() {
    let mut s = Studio::default();
    s.edit_draft(
        &json!({"provider":"suno","operation":"video",
            "suno":{"prompt":"Forest","song_id":"first","song_start_s":0,"lip_sync":false}}),
        false,
    )
    .unwrap();
    s.edit_draft(&json!({"provider":"suno","operation":"video","suno":{"aspect":"1:1"}}), true).unwrap();
    let video = s.editor_request();
    assert_eq!(
        video["suno"],
        json!({"prompt":"Forest","song_id":"first","song_start_s":0,
            "lip_sync":false,"aspect":"1:1"})
    );
    s.jobs.editor.switch("cover");
    s.jobs.editor.source = "second".into();
    s.draft_job(&s.editor_request()).unwrap();
    s.jobs.editor.switch("video");
    assert_eq!(s.editor_request(), video);
}

#[test]
fn changes_to_workspace_or_source_block_submission() {
    let mut s = Studio::default();
    s.set_destination(Some((1, 1)), "Project");
    s.create_from_browser("song-1", "One", "extend").unwrap();
    let p = s.editor_request();
    assert_eq!(p["operation"], "extend");
    assert_eq!(p["audio_id"], "song-1");
    s.draft_job(&p).unwrap();
    let mut j = s.jobs.current.clone().unwrap();
    j["accept_cost"] = json!(true);
    s.change_job("studio.generationConfirm", &j).unwrap();
    s.jobs.editor.settings["workspace_id"] = json!("workspace-2");
    assert!(s.change_job("studio.generationSubmit", &j).is_err());
    s.create_from_browser("song-2", "Two", "create").unwrap();
    assert!(s.jobs.current.is_none());
    assert_eq!(s.editor_request()["suno"]["reference_audio_ids"], json!(["song-2"]));
    assert!(!s.jobs.busy());
}
