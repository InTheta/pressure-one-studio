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
    assert!(h.query_by_label("Set up connections").is_none());
    let settings = crate::settings::Settings::from_text(&h.state().settings.to_text()).0;
    assert!(settings.studio_guide_seen && !settings.agents);
    h.get_by_label("Setup guide").click();
    h.run();
    h.get_by_label("Pressure One works offline. Edit, save and export with no account and nothing connected.");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().engineer.workspace.guide.open);
    assert!(h.state().engineer.workspace.guide.pending.is_none());
}

#[test]
fn guide_opens_the_selected_agent_mode_without_consent_or_a_request() {
    for (step, label, external) in [(WRITER, "Open in-app prompt", false), (EXTERNAL, "Open external MCP", true)] {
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
    h.get_by_label("Set up connections").click();
    h.run();
    for label in &STEPS[..STEPS.len() - 1] {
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
    h.get_by_label("Setup topics What you can connect").click();
    h.run();
    h.get_by_label("Connect Suno").click();
    h.run();
    h.get_by_label("Copy Suno command");
    assert_eq!(h.state().engineer.workspace.guide.step, SUNO_STEP);
    assert!(h.state().engineer.workspace.guide.pending.is_none());
    assert!(!h.state().settings.agents);
}

#[test]
fn a_check_result_does_not_move_next_under_the_pointer() {
    let mut h = app(290.);
    let guide = &mut h.state_mut().engineer.workspace.guide;
    guide.open = true;
    guide.step = SUNO_STEP;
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
    g.step = SUNO_STEP;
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
        (WRITER, "Get Codex", CODEX),
        (WRITER, "Get Claude Code", CLAUDE),
        (WRITER, "Get an OpenRouter key", OPENROUTER),
        (WRITER, "Copy key command", key.as_str()),
        (EXTERNAL, "Get T3 Code", T3),
        (SUNO_STEP, "About Suno MCP", SUNO),
        (SUNO_STEP, "Copy Suno command", SUNO_ADD),
        (SUNO_STEP, "Open Cloud Studio", CLOUD_STUDIO),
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
    g.step = WRITER;
    g.receive(
        "status",
        json!({"Codex":"Connected · Codex","OpenRouter":"Connected · OpenRouter","Claude Code":"Check Claude login"}),
    );
    g.receive("suno_status", json!({"ok":false,"message":"Connect Suno in Codex first."}));
    h.run();
    h.get_by_label("Key found locally. Balance and access unchecked.");
    h.get_by_label("CLI signed in at last check.");
    h.get_by_label("Sign-in or configuration unverified.");
    h.state_mut().engineer.workspace.guide.step = SUNO_STEP;
    h.run();
    h.get_by_label("Connect Suno in Codex first.");
    assert!(h.state().engineer.workspace.guide.pending.is_none());
}

/// The overview tells the account, the agents and the sound sources apart, and its buttons only
/// go to their topics.
#[test]
fn the_overview_leads_to_each_connection_without_starting_one() {
    for width in [290., 600., 777., 1440.] {
        for (label, step) in [
            ("Set up a writer", WRITER),
            ("Use an external agent", EXTERNAL),
            ("Set up Suno", SUNO_STEP),
            ("Set up Splice", SPLICE),
        ] {
            let mut h = app(width);
            h.state_mut().engineer.workspace.guide.open = true;
            h.run();
            for part in ["Pressure One account", "AI agents", "Sound sources"] {
                h.get_by_label(part);
            }
            h.get_by_label(label).scroll_to_me();
            h.run();
            assert!(h.get_by_label(label).rect().right() <= width, "{label} at {width}");
            h.get_by_label(label).click();
            h.run();
            let guide = &h.state().engineer.workspace.guide;
            assert_eq!(guide.step, step, "{label}");
            assert!(guide.open && guide.pending.is_none() && !h.state().settings.agents);
        }
    }
}

#[test]
fn only_the_account_button_opens_the_account_window() {
    let mut h = app(740.);
    h.state_mut().engineer.workspace.guide.open = true;
    h.run();
    assert!(!h.state().account.open);
    h.get_by_label("Open account…").click();
    h.run();
    assert!(h.state().account.open && !h.state().engineer.workspace.guide.open);
}

/// Each answer of the worker leaves only the steps that can still help.
#[test]
fn a_suno_check_leaves_only_the_steps_still_to_do() {
    for (reply, sign_in, codex, command) in [
        (None, true, true, true),
        (Some(json!({"ok":false,"code":"account_unknown","message":"m"})), true, true, true),
        (Some(json!({"ok":false,"code":"provider_missing","message":"m"})), true, false, true),
        (Some(json!({"ok":false,"code":"sign_in_required","message":"m"})), true, false, false),
        (Some(json!({"ok":false,"code":"access_denied","message":"m"})), true, false, false),
        (Some(json!({"ok":false,"code":"quota_exhausted","message":"m"})), false, false, false),
        (Some(json!({"ok":true,"message":"m"})), false, false, false),
    ] {
        let mut h = app(740.);
        let g = &mut h.state_mut().engineer.workspace.guide;
        (g.open, g.step, g.suno) = (true, SUNO_STEP, reply.clone());
        h.run();
        h.get_by_label("Check Suno plan");
        let shown = |label: &str| h.query_by_label(label).is_some();
        assert_eq!(
            (shown("Sign in to Suno"), shown("Get Codex"), shown("Copy Suno command")),
            (sign_in, codex, command),
            "{reply:?}"
        );
        let ok = reply.is_some_and(|v| v["ok"] == true);
        assert_eq!(shown("Open Cloud Studio"), !ok);
        assert_eq!(shown("Connected at last check. Find your songs in Browser → Suno."), ok);
    }
}

#[test]
fn the_pairing_code_field_has_a_name() {
    let mut h = app(290.);
    let g = &mut h.state_mut().engineer.workspace.guide;
    (g.open, g.step) = (true, WRITER);
    h.run();
    h.get_by_role_and_label(egui::accesskit::Role::PasswordInput, "Pairing code");
}

/// Renders the guide's overview and Suno steps to `target/ui-snapshots`, with a made-up answer.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_guide() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&folder).unwrap();
    let missing =
        json!({"ok":false,"code":"provider_missing","message":"Connect Suno in Codex and check the account again."});
    for (width, height) in [(600., 640.), (1280., 800.)] {
        for (name, step, suno) in
            [("overview", 0, None), ("suno", SUNO_STEP, None), ("suno-missing", SUNO_STEP, Some(missing.clone()))]
        {
            let mut app = App::new();
            app.engineer.studio_enabled = true;
            let guide = &mut app.engineer.workspace.guide;
            (guide.open, guide.step, guide.suno) = (true, step, suno);
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_size((width, height))
                .with_pixels_per_point(1.25)
                .wgpu()
                .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
            crate::kit::theme::install(&h.ctx);
            h.run_steps(12);
            h.render().unwrap().save(folder.join(format!("guide-{name}-{width}.png"))).unwrap();
        }
    }
}

#[test]
fn disconnected_openrouter_leads_to_private_settings_without_a_request() {
    for width in [290., 850.] {
        let mut state = App::new();
        state.engineer.studio_enabled = true;
        state.settings.studio_guide_seen = true;
        state.engineer.provider = 2;
        state.engineer.status = Some(json!({"OpenRouter":"Set OpenRouter key"}));
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(width, 520.)).build_ui_state(
            |ui, a: &mut App| {
                a.engineer.status_row(ui, false);
                a.setup_guide(ui);
            },
            state,
        );
        h.run();
        h.get_by_label("Set OpenRouter key…").click();
        h.run();
        h.get_by_label("Create a key on OpenRouter ↗");
        h.get_by_label("API key");
        assert!(h.state().engineer.workspace.guide.key_page);
        assert!(h.state().engineer.workspace.guide.pending.is_none());
        h.get_by_label("Done").click();
        h.run();
        assert!(!h.state().engineer.workspace.guide.open);
        assert!(!h.state().engineer.workspace.consent);
    }
}

#[test]
fn examples_never_send_or_replace_a_prompt() {
    for goal in ["", "Keep my lyrics"] {
        let mut h = app(740.);
        let w = &mut h.state_mut().engineer.workspace;
        w.guide.open = true;
        w.goal = goal.into();
        h.run();
        h.get_by_label("Try an agent edit").click();
        h.run();
        let w = &h.state().engineer.workspace;
        assert_eq!(w.goal, if goal.is_empty() { EDIT } else { goal });
        assert!(!w.consent && w.task.is_none() && w.view == View::Agents);
    }
}
