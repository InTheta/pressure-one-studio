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

fn open_draft(folder: &Path, name: &str) -> Studio {
    let mut studio = Studio::default();
    studio.keep_drafts_in(folder.join("drafts.json"));
    studio.set_destination(Some((1, 1)), name);
    studio.follow_draft(Some(&folder.join(name)), &egui::Context::default());
    studio
}

#[test]
fn two_windows_keep_edits_to_different_projects_and_protect_conflicting_words() {
    let dir = folder();
    let mut first = open_draft(&dir, "A");
    let mut second = open_draft(&dir, "B");
    let mut same = open_draft(&dir, "A");
    first.edit_draft(&song("first"), false).unwrap();
    assert!(first.flush_drafts());
    second.edit_draft(&song("second"), false).unwrap();
    assert!(second.flush_drafts());
    assert_eq!(open_draft(&dir, "A").editor_request(), song("first"));
    assert_eq!(open_draft(&dir, "B").editor_request(), song("second"));
    assert!(same.flush_drafts(), "a stale, unedited tab leaves another window's save alone");
    same.edit_draft(&song("conflicting words"), false).unwrap();
    assert!(!same.flush_drafts());
    assert_eq!(same.editor_request(), song("conflicting words"));
    assert_eq!(open_draft(&dir, "A").editor_request(), song("first"));
    same.set_destination(Some((3, 3)), "C");
    same.follow_draft(Some(&dir.join("C")), &egui::Context::default());
    same.edit_draft(&song("independent"), false).unwrap();
    assert!(!same.flush_drafts(), "the conflict still needs a decision");
    assert_eq!(open_draft(&dir, "C").editor_request(), song("independent"));
    same.set_destination(Some((1, 1)), "A");
    assert_eq!(same.editor_request(), song("conflicting words"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_busy_lock_leaves_the_file_and_the_pending_edit_intact_for_retry() {
    const CHILD: &str = "SUHINA_TEST_LOCKED_DRAFT";
    if let Some(path) = std::env::var_os(CHILD) {
        let file = File::options().read(true).write(true).open(path).unwrap();
        assert!(matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
        return;
    }
    let dir = folder();
    let mut studio = open_draft(&dir, "A");
    studio.edit_draft(&song("before"), false).unwrap();
    assert!(studio.flush_drafts());
    let lock = std::fs::File::options().read(true).write(true).open(dir.join("drafts.json.lock")).unwrap();
    lock.try_lock().unwrap();
    let child = suhina_child::command(std::env::current_exe().unwrap())
        .arg("a_busy_lock_leaves_the_file_and_the_pending_edit_intact_for_retry")
        .env(CHILD, dir.join("drafts.json.lock"))
        .output()
        .unwrap();
    assert!(child.status.success(), "{}", String::from_utf8_lossy(&child.stderr));
    assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
    studio.edit_draft(&song("after"), false).unwrap();
    assert!(!studio.flush_drafts());
    assert_eq!(open_draft(&dir, "A").editor_request(), song("before"));
    drop(lock);
    assert!(studio.flush_drafts());
    assert_eq!(open_draft(&dir, "A").editor_request(), song("after"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn moving_excludes_both_stores_and_invalidates_stale_editors_even_after_moving_back() {
    let old = folder();
    let new = folder();
    let mut owner = open_draft(&old, "A");
    owner.edit_draft(&song("recorded"), false).unwrap();
    assert!(owner.flush_drafts());
    let mut stale = open_draft(&old, "B");
    let mut destination = open_draft(&new, "C");
    stale.edit_draft(&song("from B"), false).unwrap();
    destination.edit_draft(&song("from C"), false).unwrap();
    let move_file = |from: &Path, to: &Path| {
        std::fs::rename(from.join("drafts.json"), to.join("drafts.json")).map_err(|e| e.to_string())
    };
    owner
        .move_drafts(&new, || {
            assert!(!stale.flush_drafts());
            assert!(!destination.flush_drafts());
            move_file(&old, &new)
        })
        .unwrap();
    assert!(!stale.flush_drafts());
    assert!(!old.join("drafts.json").exists());
    assert!(!destination.flush_drafts());
    owner.edit_draft(&song("in new"), false).unwrap();
    assert!(owner.flush_drafts());
    let projects = read(&new.join("drafts.json")).unwrap();
    assert_eq!(projects[old.join("A").to_str().unwrap()]["form"]["settings"]["lyrics"], "in new");
    owner.move_drafts(&old, || move_file(&new, &old)).unwrap();
    assert!(!stale.flush_drafts());
    assert_eq!(open_draft(&old, "A").editor_request(), song("in new"));
    std::fs::remove_dir_all(old).unwrap();
    std::fs::remove_dir_all(new).unwrap();
}

#[test]
fn a_failed_move_restores_both_generations_for_existing_editors() {
    let old = folder();
    let new = folder();
    let mut owner = open_draft(&old, "A");
    let mut source = open_draft(&old, "B");
    let mut destination = open_draft(&new, "C");
    assert!(owner.move_drafts(&new, || Err::<(), _>("Could not switch folders".into())).is_err());
    source.edit_draft(&song("from B"), false).unwrap();
    destination.edit_draft(&song("from C"), false).unwrap();
    assert!(source.flush_drafts() && destination.flush_drafts());
    assert_eq!(open_draft(&old, "B").editor_request(), song("from B"));
    assert_eq!(open_draft(&new, "C").editor_request(), song("from C"));
    std::fs::remove_dir_all(old).unwrap();
    std::fs::remove_dir_all(new).unwrap();
}

#[test]
fn a_full_store_keeps_each_existing_project() {
    let dir = folder();
    let file = dir.join("drafts.json");
    let projects: serde_json::Map<_, _> = (0..MOST).map(|i| (format!("Song {i}"), json!({"prompt":"kept"}))).collect();
    let before = json!({"version":1,"projects":projects}).to_string();
    std::fs::write(&file, &before).unwrap();
    let mut studio = open_draft(&dir, "New");
    studio.edit_draft(&song("more"), false).unwrap();
    assert!(!studio.flush_drafts());
    assert_eq!(std::fs::read_to_string(file).unwrap(), before);
    assert_eq!(studio.editor_request(), song("more"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn provider_and_mode_alone_survive_a_tab_change_and_restart() {
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    let dir = folder();
    for (name, label, choice) in [
        ("First", "Provider: Lyria 4", json!({"provider":"lyria","prompt":""})),
        ("Second", "Mode: Advanced", json!({"provider":"suno","mode":"custom","suno":{}})),
    ] {
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(900., 1600.))
            .build_ui_state(|ui, studio: &mut Studio| studio.job_panel(ui), open_draft(&dir, name));
        h.run();
        h.get_by_label(label).click();
        h.run();
        let studio = h.state_mut();
        assert_eq!(studio.editor_request(), choice);
        studio.set_destination(Some((2, 2)), "Other");
        studio.set_destination(Some((1, 1)), name);
        assert_eq!(studio.editor_request(), choice);
        assert_eq!(open_draft(&dir, name).editor_request(), choice);
    }
    std::fs::remove_dir_all(dir).unwrap();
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
fn repairing_an_unreadable_store_allows_a_retry_without_restarting() {
    let dir = folder();
    let file = dir.join("drafts.json");
    std::fs::write(&file, "{").unwrap();
    let mut studio = open_draft(&dir, "A");
    studio.edit_draft(&song("kept"), false).unwrap();
    assert!(!studio.flush_drafts());
    assert!(!studio.can_move_drafts());
    std::fs::write(&file, r#"{"version":1,"projects":{}}"#).unwrap();
    assert!(studio.can_move_drafts());
    assert!(studio.flush_drafts());
    assert_eq!(open_draft(&dir, "A").editor_request(), song("kept"));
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
