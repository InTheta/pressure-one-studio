// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{Harness, kittest::Queryable};

const TARGET: Target = (7, 100);
struct Fixture {
    engineer: Engineer,
    cancel: Receiver<()>,
    result: Sender<Result<Value, String>>,
    progress: Sender<String>,
}
fn fixture() -> Fixture {
    let mut engineer = Engineer::default();
    let (cancel, marker) = channel();
    let (send, result) = channel();
    let (updates, progress) = channel();
    let w = &mut engineer.workspace;
    w.current = Some(TARGET);
    w.target = Some(TARGET);
    w.grant = Some(("test-key".into(), Instant::now()));
    w.task = Some(Task {
        approval: Approval::default(),
        target: TARGET,
        thread: 0,
        request: "public-id".into(),
        provider: "Codex".into(),
        settings: "CLI default · low".into(),
        connection: None,
        cancel: Some(cancel),
        progress,
        phase: "Connecting".into(),
        result,
    });
    Fixture { engineer, cancel: marker, result: send, progress: updates }
}

fn verified() -> Value {
    json!({"project":7,"provider":"Codex","request_id":"public-id","ok":true,"status":"complete",
        "message":"One edit", "actions":"Bass -3 dB to -4 dB", "receipts":[{"outcome":"verified"}]})
}

#[test]
fn switches_close_and_access_revocation_cancel_only_the_granted_connection() {
    for (active, enabled) in [(Some((8, 100)), true), (Some((7, 101)), true), (None, true), (Some(TARGET), false)] {
        let mut f = fixture();
        assert!(f.engineer.consume_task("test-key", Some(TARGET), 81));
        f.engineer.check_task_target(active, enabled);
        assert!(f.cancel.try_recv().is_ok());
        assert_eq!(f.engineer.take_task_disconnect(), Some(81));
        f.engineer.check_task_target(active, enabled);
        assert_eq!(f.engineer.take_task_disconnect(), None);
        assert!(!f.engineer.consume_task("test-key", Some(TARGET), 82));
    }
}

#[test]
fn cancel_button_revokes_unclaimed_grant_and_retains_original_project_receipt() {
    let f = fixture();
    f.progress.send("Editing".into()).unwrap();
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(520., 260.)).build_ui_state(
        |ui, f: &mut Fixture| {
            f.engineer.receive_task(ui);
            let w = &mut f.engineer.workspace;
            w.task_panel(ui, w.current);
        },
        f,
    );
    h.run();
    h.get_by_label("Editing · Tab 7");
    h.get_by_label("Cancel task").click();
    h.run();
    assert!(h.state().cancel.try_recv().is_ok());
    assert!(h.state().engineer.workspace.grant.is_none());
    h.state().result.send(Ok(verified())).unwrap();
    h.run();
    h.get_by_label("Codex · Partial · check changes");
    h.get_by_label("Requested: CLI default · low\nOne edit\nBass -3 dB to -4 dB\nTab 7 · Task public-id");
    h.state_mut().engineer.check_task_target(Some((7, 101)), true);
    h.run();
    assert!(h.query_by_label("Task history").is_none());
    h.state_mut().engineer.check_task_target(Some(TARGET), true);
    h.run();
    h.get_by_label("Task history");
}

#[test]
fn partial_or_mismatched_results_cannot_claim_verified_completion() {
    let mut f = fixture();
    f.engineer.reset_capture(Some((Some(7), 42)));
    let task = f.engineer.workspace.task.as_ref().unwrap();
    let mut v = verified();
    assert!(task.receipt(Ok(v.clone())).title.contains("Verified"));
    assert!(task.receipt(Ok(v.clone())).detail.contains("CLI default · low"));
    v["receipts"][0]["outcome"] = json!("uncertain");
    assert!(task.receipt(Ok(v.clone())).title.contains("Partial"));
    for key in ["request_id", "provider", "project"] {
        let mut wrong = verified();
        wrong[key] = json!("unrelated");
        let receipt = task.receipt(Ok(wrong));
        assert!(!receipt.detail.contains("Bass"));
        assert!(receipt.title.contains("Unverified"));
    }
}

#[test]
fn a_task_without_edits_says_whether_permission_tools_or_the_request_stopped_it() {
    let f = fixture();
    let task = f.engineer.workspace.task.as_ref().unwrap();
    for (status, cause, title) in [
        ("failed", "permission", "Not permitted"),
        ("failed", "disconnected", "Not permitted"),
        ("failed", "blocked", "Edit not allowed"),
        ("failed", "discovery", "Studio tools not reached"),
        ("failed", "unused", "Studio tools not reached"),
        ("failed", "signin", "Sign-in needed"),
        ("failed", "changed", "Project changed"),
        ("failed", "unconfirmed", "No edit confirmed"),
        ("failed", "provider", "Failed"),
        ("read_only", "declined", "No edits made"),
        ("read_only", "unchanged", "No change needed"),
        // An older worker sends no cause, and a worker cannot turn a failure into a success.
        ("read_only", "", "No edits made"),
        ("failed", "", "Failed"),
        ("failed", "complete", "Failed"),
    ] {
        let receipt = task.receipt(Ok(json!({"project":7,"provider":"Codex","request_id":"public-id","ok":false,
            "status":status,"cause":cause,"message":"Why it ended","actions":"","receipts":[]})));
        assert_eq!(receipt.title, format!("Codex · {title}"), "{status} {cause}");
        assert!(receipt.detail.contains("Why it ended") && !receipt.verified);
    }
    let mut same = verified();
    same["cause"] = json!("unchanged");
    assert_eq!(task.receipt(Ok(same.clone())).title, "Codex · No change needed");
    same["receipts"][0]["outcome"] = json!("mismatch");
    assert_eq!(task.receipt(Ok(same)).title, "Codex · Partial · check changes");
}

#[test]
fn verified_receipts_fold_and_other_outcomes_open_on_their_own() {
    const DETAIL: &str = "Requested: CLI default · low\nOne edit\nBass -3 dB to -4 dB\nTab 7 · Task public-id";
    for (outcome, title, open) in
        [("verified", "Codex · Verified", false), ("uncertain", "Codex · Partial · check changes", true)]
    {
        let f = fixture();
        let mut value = verified();
        value["receipts"][0]["outcome"] = json!(outcome);
        f.result.send(Ok(value)).unwrap();
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(310., 260.)).build_ui_state(
            |ui, f: &mut Fixture| {
                f.engineer.receive_task(ui);
                let w = &mut f.engineer.workspace;
                w.task_panel(ui, w.current);
            },
            f,
        );
        h.run();
        assert_eq!(h.query_by_label(DETAIL).is_some(), open, "{title}");
        h.get_by_label(title).focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(h.query_by_label(DETAIL).is_some(), !open, "{title}");
    }
}

#[test]
fn receipts_stay_with_the_thread_that_started_the_task() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(520., 260.)).build_ui_state(
        |ui, f: &mut Fixture| {
            f.engineer.receive_task(ui);
            let w = &mut f.engineer.workspace;
            w.task_panel(ui, w.current);
        },
        fixture(),
    );
    h.state_mut().engineer.new_thread();
    h.state().result.send(Ok(verified())).unwrap();
    h.run();
    assert!(h.query_by_label("Task history").is_none());
    h.state_mut().engineer.workspace.external = true;
    h.run();
    h.get_by_label("Task history");
    h.state_mut().engineer.workspace.external = false;
    h.state_mut().engineer.open_thread(0);
    h.run();
    h.get_by_label("Task history");
}

#[test]
fn action_permission_is_bound_to_payload_and_spent_once() {
    let mut a = Approval { key: "test".into(), ..Default::default() };
    let mut request =
        json!({"key":"test","nonce":"0123456789abcdef0123456789abcdef","action":"track.delete","params":{"track":1}});
    assert_eq!(a.review(&request).unwrap()["waiting"], true);
    a.pending.as_mut().unwrap().1 = Some(true);
    request["params"]["track"] = json!(2);
    assert!(a.review(&request).is_err());
    request["params"]["track"] = json!(1);
    assert_eq!(a.review(&request).unwrap()["allow"], true);
    assert!(a.review(&request).is_err());
    request["nonce"] = json!("1123456789abcdef0123456789abcdef");
    request["key"] = json!("stale");
    assert!(a.review(&request).is_err());
    request["key"] = json!("test");
    assert_eq!(a.review(&request).unwrap()["waiting"], true);
    a.pending.as_mut().unwrap().1 = Some(false);
    assert_eq!(a.review(&request).unwrap()["allow"], false);
}

#[test]
fn action_dialog_shows_parameters_and_only_the_selected_decision_reaches_the_task() {
    for (button, allowed) in [("Allow this action once", true), ("Deny", false)] {
        let mut f = fixture();
        let w = &mut f.engineer.workspace;
        w.task.as_mut().unwrap().approval.key = "test".into();
        let p = json!({"key":"test","request_id":"public-id","nonce":"0123456789abcdef0123456789abcdef","action":"track.setVolume","params":{"tracks":[1],"db":-9}});
        assert!(w.review_action((9, 100), &p).is_err());
        assert_eq!(w.review_action(TARGET, &p).unwrap()["waiting"], true);
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(720., 520.))
            .build_ui_state(|ui, f: &mut Fixture| f.engineer.receive_task(ui), f);
        h.run();
        h.get_by_label("track.setVolume");
        h.get_by_label_contains("-9");
        h.get_by_label(button).click();
        h.run();
        let w = &mut h.state_mut().engineer.workspace;
        assert_eq!(w.review_action(TARGET, &p).unwrap()["allow"], allowed);
        assert!(w.review_action(TARGET, &p).is_err());
    }
}
