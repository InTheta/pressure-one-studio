// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn folder() -> PathBuf {
    let path = std::env::temp_dir().join(format!("suno-drafts-{}", fresh(false).unwrap()));
    std::fs::create_dir(&path).unwrap();
    path
}

fn song(text: &str) -> Value {
    json!({"provider":"suno","mode":"custom","suno":{"lyrics":text,"controls":{"weirdness":0.2}}})
}

#[test]
fn each_tab_keeps_its_own_form_and_no_approval() {
    let mut s = Studio::default();
    s.set_destination(Some((1, 1)), "One");
    s.draft_job(&song("first")).unwrap();
    s.confirmed = true;
    s.set_destination(Some((2, 2)), "Two");
    assert!(s.blank_form() && s.jobs.current.is_none());
    s.edit_draft(&json!({"provider":"lyria","prompt":"second"}), false).unwrap();
    s.set_destination(Some((1, 1)), "One");
    assert_eq!(s.editor_request(), song("first"));
    assert!(s.jobs.current.is_none() && !s.confirmed, "the review has to be made again");
    // A project saved under another name is the same project.
    s.set_destination(Some((1, 1)), "One b");
    assert_eq!(s.editor_request(), song("first"));
    s.set_destination(Some((2, 2)), "Two");
    assert_eq!(s.editor_request()["prompt"], "second");
}

#[test]
fn a_request_on_its_way_is_uncertain_when_its_tab_comes_back() {
    let mut s = Studio::default();
    s.set_destination(Some((1, 1)), "One");
    s.edit_draft(&song("words"), false).unwrap();
    s.jobs.current = Some(json!({"id":"job","state":"running","provider":"suno","paid":true}));
    s.set_destination(Some((2, 2)), "Two");
    assert!(s.jobs.current.is_none());
    s.set_destination(Some((1, 1)), "One");
    let job = s.jobs.current.clone().unwrap();
    assert_eq!((job["state"].as_str(), job["id"].as_str()), (Some("unknown"), Some("job")));
    let again = s.generation("studio.generationDraft", &song("words"), &egui::Context::default());
    assert!(again.is_err() && !s.jobs.busy(), "it is never sent again by itself");
}

#[test]
fn a_saved_project_has_its_form_back_after_a_restart_but_no_upload() {
    let folder = folder();
    let (file, project) = (folder.join("suno-drafts.json"), folder.join("Song.p1proj"));
    let ctx = egui::Context::default();
    let open = || {
        let mut s = Studio::default();
        s.keep_drafts_in(file.clone());
        s.set_destination(Some((1, 1)), "Song");
        s.follow_draft(Some(&project), &ctx);
        s
    };
    let mut s = open();
    s.edit_draft(&song("[Verse]\nSalt"), false).unwrap();
    s.jobs.editor.attach_upload(&folder.join("private.wav").to_string_lossy(), false);
    s.flush_drafts();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("Salt") && !text.contains("private.wav"), "{text}");
    let mut s = open();
    assert_eq!(s.editor_request()["upload_path"], "");
    s.jobs.editor.forget_upload();
    assert_eq!(s.editor_request(), song("[Verse]\nSalt"));
    assert!(!s.jobs.busy() && s.jobs.current.is_none());
    // What a damaged or changed file says is not trusted.
    for text in ["{", "[]", r#"{"projects":{"x":1}}"#, r#"{"projects":[]}"#] {
        std::fs::write(&file, text).unwrap();
        assert!(open().blank_form());
    }
    let hostile = json!({"projects":{project.to_string_lossy():{"suno":true,"prompt":7,
            "form":{"operation":"format","settings":"x","saved":{"cover":{"source":"a"},"nope":{}}}}}});
    std::fs::write(&file, hostile.to_string()).unwrap();
    assert_eq!(open().editor_request(), json!({"provider":"suno","mode":"simple","suno":{}}));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn failed_flush_can_be_retried_before_moving_the_folder() {
    let dir = std::env::temp_dir().join(format!("pressure-draft-retry-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("drafts.json");
    let mut s = Studio::default();
    s.keep_drafts_in(path.clone());
    s.set_destination(Some((1, 1)), "Song");
    s.follow_draft(Some(&dir.join("Song.p1proj")), &egui::Context::default());
    s.edit_draft(&song("first"), false).unwrap();
    assert!(s.flush_drafts());
    let block = path.with_extension("json.new");
    std::fs::create_dir(&block).unwrap();
    s.edit_draft(&song("revised"), false).unwrap();
    assert!(!s.flush_drafts());
    assert!(std::fs::read_to_string(&path).unwrap().contains("first"));
    std::fs::remove_dir(block).unwrap();
    assert!(s.flush_drafts());
    let moved = dir.join("moved.json");
    std::fs::rename(&path, &moved).unwrap();
    s.keep_drafts_in(moved.clone());
    assert!(std::fs::read_to_string(&moved).unwrap().contains("revised"));
    s.edit_draft(&song("after move"), false).unwrap();
    assert!(s.flush_drafts());
    assert!(!path.exists());
    assert!(std::fs::read_to_string(moved).unwrap().contains("after move"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_write_is_retried_from_a_different_tab() {
    let dir = folder();
    let file = dir.join("drafts.json");
    let block = file.with_extension("json.new");
    let mut s = Studio::default();
    s.keep_drafts_in(file.clone());
    s.set_destination(Some((1, 1)), "A");
    s.follow_draft(Some(&dir.join("A.p1proj")), &egui::Context::default());
    s.edit_draft(&song("from A"), false).unwrap();
    std::fs::create_dir(&block).unwrap();
    s.set_destination(Some((2, 2)), "B");
    assert!(!s.flush_drafts());
    std::fs::remove_dir(block).unwrap();
    assert!(s.flush_drafts());
    assert!(std::fs::read_to_string(file).unwrap().contains("from A"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_unreadable_store_is_never_replaced_by_an_empty_one() {
    let dir = folder();
    let file = dir.join("drafts.json");
    for text in ["{".to_string(), " ".repeat(LARGEST as usize), r#"{"version":2,"projects":{}}"#.into()] {
        std::fs::write(&file, &text).unwrap();
        let mut s = Studio::default();
        s.keep_drafts_in(file.clone());
        s.set_destination(Some((1, 1)), "A");
        s.follow_draft(Some(&dir.join("A.p1proj")), &egui::Context::default());
        assert!(s.flush_drafts(), "an untouched unreadable store must not block exit");
        assert!(!s.can_move_drafts());
        s.edit_draft(&song("new"), false).unwrap();
        assert!(!s.flush_drafts());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn without_a_file_nothing_is_written() {
    let mut s = Studio::default();
    s.set_destination(Some((1, 1)), "Song");
    s.edit_draft(&song("x"), false).unwrap();
    s.follow_draft(Some(Path::new("nowhere/Song.p1proj")), &egui::Context::default());
    s.flush_drafts();
    assert!(s.drafts.saved.is_none() && s.drafts.project.is_none());
}
