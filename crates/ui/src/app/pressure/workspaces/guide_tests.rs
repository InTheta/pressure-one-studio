// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{Harness, kittest::Queryable};

fn app(width: f32) -> Harness<'static, App> {
    let mut app = App::new();
    app.engineer.studio_enabled = true;
    Harness::builder().allow_missing_glyphs().with_size(egui::vec2(width, 490.)).build_ui_state(
        |ui, a: &mut App| {
            a.studio_navigation(ui, "Example", "120 BPM");
            ui.label("Editor body");
        },
        app,
    )
}

#[test]
fn invite_is_optional_persisted_and_reopenable() {
    let mut h = app(850.);
    h.run();
    assert!(h.state().engineer.workspace.guide.pending.is_none());
    assert!(!h.state().settings.studio_guide_seen);
    h.get_by_label("Skip guide").click();
    h.run();
    assert!(h.query_by_label("Set up agents").is_none());
    let settings = crate::settings::Settings::from_text(&h.state().settings.to_text()).0;
    assert!(settings.studio_guide_seen && !settings.agents);
    h.get_by_label("Setup guide").click();
    h.run();
    h.get_by_label("Check writer status");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().engineer.workspace.guide.open);
    assert!(h.state().engineer.workspace.guide.pending.is_none());
}

#[test]
fn guide_opens_the_selected_agent_mode_without_consent_or_a_request() {
    for (step, label, external) in [(0, "Open in-app prompt", false), (1, "Open external MCP", true)] {
        let mut h = app(290.);
        let w = &mut h.state_mut().engineer.workspace;
        w.guide.open = true;
        w.guide.step = step;
        w.external = !external;
        w.t3_mode = true;
        w.consent = true;
        h.run();
        h.get_by_label(label).click();
        h.run();
        let state = h.state();
        let w = &state.engineer.workspace;
        assert!(w.view == View::Agents && w.external == external);
        assert!(!w.guide.open && !w.t3_mode && !w.consent && !state.settings.agents);
        assert!(w.guide.pending.is_none() && state.engineer.waiting.is_none());
    }
}

#[test]
fn narrow_guide_reaches_a_draft_without_access_or_requests() {
    let mut h = app(290.);
    h.run();
    h.get_by_label("Set up agents").click();
    h.run();
    for label in ["Choose a writer", "External MCP and T3 Code", "Connect Suno", "Add Splice samples"] {
        h.get_by_label(label);
        assert!(h.get_by_label("Next").rect().right() <= 290.);
        h.get_by_label("Next").click();
        h.run();
    }
    h.get_by_label("Open draft form").click();
    h.run();
    let state = h.state();
    assert!(state.settings.studio_guide_seen && !state.settings.agents);
    assert!(state.engineer.workspace.guide.pending.is_none());
    assert!(state.engineer.workspace.view == View::Generation && state.engineer.studio.reveal_brief);
}

#[test]
fn jump_to_a_setup_topic_without_starting_a_provider() {
    let mut h = app(290.);
    h.state_mut().engineer.workspace.guide.open = true;
    h.run();
    h.get_by_label("Setup topics Choose a writer").click();
    h.run();
    h.get_by_label("Connect Suno").click();
    h.run();
    h.get_by_label("Copy Suno command");
    assert_eq!(h.state().engineer.workspace.guide.step, 2);
    assert!(h.state().engineer.workspace.guide.pending.is_none());
    assert!(!h.state().settings.agents);
}

#[test]
fn a_check_result_does_not_move_next_under_the_pointer() {
    let mut h = app(290.);
    let guide = &mut h.state_mut().engineer.workspace.guide;
    guide.open = true;
    guide.step = 2;
    h.run();
    let next = h.get_by_label("Next").rect();
    h.state_mut().engineer.workspace.guide.suno = Some(json!({"message": "Account details ".repeat(60)}));
    h.run();
    assert_eq!(h.get_by_label("Next").rect(), next);
    h.get_by_label("Next").click();
    h.run();
    h.get_by_label("Add Splice samples");
}

#[test]
fn failed_check_replaces_previous_success_without_starting_a_worker() {
    let mut h = app(740.);
    let g = &mut h.state_mut().engineer.workspace.guide;
    g.open = true;
    g.step = 2;
    g.receive("suno_status", json!({"ok":true,"message":"Previous account"}));
    let (tx, rx) = channel();
    g.pending = Some(("suno_status", rx));
    tx.send(Err("worker missing".into())).unwrap();
    h.run();
    assert!(h.query_by_label("Previous account").is_none());
    h.get_by_label("Suno unavailable. Check the worker and Codex installation.");
    assert!(h.state().engineer.workspace.guide.pending.is_none());
}

#[test]
fn setup_links_and_commands_act_only_when_pressed() {
    let mut h = app(740.);
    h.state_mut().engineer.workspace.guide.open = true;
    h.run();
    let sent = |h: &Harness<'_, App>| {
        let mut out = Vec::new();
        for command in &h.output().platform_output.commands {
            match command {
                egui::OutputCommand::OpenUrl(open) => out.push(open.url.clone()),
                egui::OutputCommand::CopyText(text) => out.push(text.clone()),
                _ => {}
            }
        }
        out
    };
    let key = key_command();
    assert!(key.ends_with(" key") && key.contains("pressure-runtime"));
    for (step, label, wanted) in [
        (0, "Get Codex", CODEX),
        (0, "Get Claude Code", CLAUDE),
        (0, "Get an OpenRouter key", OPENROUTER),
        (0, "Copy key command", key.as_str()),
        (1, "Get T3 Code", T3),
        (2, "About Suno MCP", SUNO),
        (2, "Copy Suno command", SUNO_ADD),
    ] {
        h.state_mut().engineer.workspace.guide.step = step;
        h.run();
        assert!(sent(&h).is_empty(), "{label} waits to be pressed");
        h.get_by_label(label).scroll_to_me();
        h.run();
        h.get_by_label(label).click();
        h.step();
        assert_eq!(sent(&h), [wanted], "{label}");
    }
    assert!(h.state().engineer.workspace.guide.pending.is_none());
}

#[test]
fn fixture_status_distinguishes_keys_from_account_access() {
    let mut h = app(740.);
    let g = &mut h.state_mut().engineer.workspace.guide;
    g.open = true;
    g.receive(
        "status",
        json!({"Codex":"Connected · Codex","OpenRouter":"Connected · OpenRouter","Claude Code":"Check Claude login"}),
    );
    g.receive("suno_status", json!({"ok":false,"message":"Connect Suno in Codex first."}));
    h.run();
    h.get_by_label("Key found locally. Balance and access unchecked.");
    h.get_by_label("CLI signed in at last check.");
    h.get_by_label("Sign-in or configuration unverified.");
    h.state_mut().engineer.workspace.guide.step = 2;
    h.run();
    h.get_by_label("Connect Suno in Codex first.");
    assert!(h.state().engineer.workspace.guide.pending.is_none());
}
