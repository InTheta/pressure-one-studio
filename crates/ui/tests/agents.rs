// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Agents in the window (ADR 0028): the person allows or denies each one that connects, may
//! remember that decision until the last project closes or agents are disconnected or turned
//! off, and disconnects one from the control bar.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;
use suhina_session::Session;
use suhina_ui::demo::demo_project;
use suhina_ui::{App, OpenAs, kit::theme};

fn window(app: App) -> Harness<'static, App> {
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((1280.0, 800.0))
        .with_step_dt(0.25)
        .with_max_steps(4)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    harness
}

fn demo_app() -> App {
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(demo_project()), &[]);
    app
}

/// `demo_app` with agents turned on, as the person has them when a question is shown.
fn agents_app() -> App {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.agents = true;
    app.set_settings(&egui::Context::default(), settings);
    app
}

#[test]
fn the_person_allows_or_denies_each_agent_that_connects() {
    let mut app = demo_app();
    app.ask_agent(7, "Claude Code".into());
    app.ask_agent(8, "Other agent".into());
    let mut harness = window(app);
    // One question at a time, the first first.
    assert!(harness.query_by_label("Allow Other agent").is_none());
    harness.get_by_label("Allow Claude Code").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(7, true)]);
    harness.get_by_label("Deny Other agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(8, false)]);
    assert!(harness.query_by_label("Deny Other agent").is_none(), "no question is left");
}

#[test]
fn a_question_goes_away_when_its_agent_leaves() {
    let mut app = demo_app();
    app.ask_agent(3, "Claude Code".into());
    app.agent_gone(3);
    let harness = window(app);
    assert!(harness.query_by_label("Allow Claude Code").is_none());
}

#[test]
fn an_agent_let_in_shows_in_the_control_bar_and_a_click_disconnects_it() {
    let mut app = demo_app();
    app.set_agents(vec![(5, "Claude Code".into())]);
    let mut harness = window(app);
    harness.get_by_label("MCP").click();
    harness.run();
    harness.get_by_label("Disconnect #5 · Claude Code").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_disconnects(), vec![5]);
}

#[test]
fn session_consent_is_not_persisted_or_shared_with_namesakes() {
    let mut app = demo_app();
    let mut settings = app.settings().clone();
    settings.agents = true;
    app.set_settings(&Default::default(), settings);
    app.ask_verified_codex(1);
    app.ask_agent(3, "Codex".into());
    app.ask_verified_codex(8);
    let mut h = window(app);
    h.get_by_label("Allow for this session").click();
    h.run();
    let mut replies = h.state_mut().take_agent_answers();
    replies.sort();
    assert_eq!(replies, vec![(1, true), (8, true)]);
    assert!(!h.state().settings().trust_local_codex);
    h.state_mut().ask_verified_codex(2);
    h.run();
    assert_eq!(h.state_mut().take_agent_answers(), vec![(2, true)]);
    assert!(h.query_by_label("Always allow Codex").is_none());
    h.get_by_label("Deny Codex").click();
    h.run();
    assert_eq!(h.state_mut().take_agent_answers(), vec![(3, false)]);
}

#[test]
fn only_always_survives_a_settings_round_trip() {
    let mut app = demo_app();
    app.ask_verified_codex(1);
    let mut h = window(app);
    h.get_by_label("Allow Codex").click();
    h.run();
    assert_eq!(h.state_mut().take_agent_answers(), vec![(1, true)]);
    h.state_mut().ask_verified_codex(2);
    h.run();
    h.get_by_label("Always allow Codex").click();
    h.run();
    assert_eq!(h.state_mut().take_agent_answers(), vec![(2, true)]);
    let saved = h.state_mut().take_changed_settings().expect("decision persisted").to_text();
    let (settings, warnings) = suhina_ui::settings::Settings::from_text(&saved);
    assert!(warnings.is_empty());
    let mut next = demo_app();
    next.set_settings(&Default::default(), settings);
    next.ask_verified_codex(3);
    next.ask_agent(4, "Codex".into());
    assert_eq!(next.take_agent_answers(), vec![(3, true)]);
    let mut revoked = next.settings().clone();
    revoked.trust_local_codex = false;
    next.set_settings(&Default::default(), revoked);
    next.ask_verified_codex(5);
    assert!(next.take_agent_answers().is_empty());
}

#[test]
fn remembering_allow_answers_later_agents_until_a_disconnect_or_the_last_project_closes() {
    let mut app = agents_app();
    app.ask_agent(7, "Claude Code".into());
    let mut harness = window(app);
    assert!(harness.query_by_label("Remember decision").is_some());
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Allow Claude Code").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(7, true)]);

    // A later connection is allowed without a question.
    harness.state_mut().ask_agent(8, "Other agent".into());
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(8, true)]);
    assert!(harness.query_by_label("Allow Other agent").is_none(), "no question was shown");

    // Disconnecting forgets the remembered answer.
    harness.state_mut().set_agents(vec![(8, "Other agent".into())]);
    harness.run();
    harness.get_by_label("MCP").click();
    harness.run();
    harness.get_by_label("Disconnect #8 · Other agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_disconnects(), vec![8]);
    harness.state_mut().ask_agent(9, "Third agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Third agent").is_some(), "the question is back");
    assert!(harness.state_mut().take_agent_answers().is_empty());

    // Without the box ticked, the next connection asks again.
    harness.get_by_label("Allow Third agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(9, true)]);
    harness.state_mut().ask_agent(10, "Fourth agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Fourth agent").is_some(), "unticked does not remember");
    assert!(harness.state_mut().take_agent_answers().is_empty());

    // Tick it once more, and closing the last project forgets the remembered answer.
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Allow Fourth agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(10, true)]);
    let id = harness.state().projects().active().expect("open project");
    harness.state_mut().projects_mut().execute("project.close", &json!({"project": id.0})).unwrap();
    harness.run();
    assert!(harness.state_mut().take_agent_reask(), "closing the last project makes allowed agents ask again");
    // Reopen a project before asking: the question must come from clearing the remembered
    // answer, not from `ask_agent`'s guard for a window with no project.
    harness.state_mut().set_session(Session::new(demo_project()), &[]);
    harness.run();
    harness.state_mut().ask_agent(11, "Fifth agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Fifth agent").is_some(), "closing the last project forgets it");
    assert!(harness.state_mut().take_agent_answers().is_empty());

    // Replacing the only open project closes it too, so the replacement starts fresh.
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Allow Fifth agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(11, true)]);
    harness.state_mut().ask_agent(12, "Sixth agent".into());
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(12, true)], "remembered before the replacement");
    harness.state_mut().set_session(Session::new(demo_project()), &[]);
    harness.run();
    assert!(harness.state_mut().take_agent_reask(), "replacing the last project makes allowed agents ask again");
    harness.state_mut().ask_agent(13, "Seventh agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Seventh agent").is_some(), "replacing the last project forgets it");
    assert!(harness.state_mut().take_agent_answers().is_empty());

    // Replacing one of two open projects leaves the other open, so a remembered answer stays.
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Allow Seventh agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(13, true)]);
    harness.state_mut().open_project(Session::new(demo_project()), &[], OpenAs::NewTab);
    harness.run();
    harness.state_mut().open_project(Session::new(demo_project()), &[], OpenAs::Replace);
    harness.run();
    assert!(!harness.state_mut().take_agent_reask(), "another open project keeps the allowed agent");
    harness.state_mut().ask_agent(14, "Eighth agent".into());
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(14, true)]);
    assert!(harness.query_by_label("Allow Eighth agent").is_none(), "the other project kept it");
}

#[test]
fn closing_the_last_project_without_a_remembered_decision_keeps_connected_agents() {
    let app = agents_app();
    let mut harness = window(app);
    let id = harness.state().projects().active().expect("open project");
    harness.state_mut().projects_mut().execute("project.close", &json!({"project": id.0})).unwrap();
    harness.run();
    assert!(!harness.state_mut().take_agent_reask(), "only a remembered decision is made to ask again");
}

#[test]
fn a_leaving_agent_clears_the_remember_box_for_the_next_question() {
    let mut app = agents_app();
    app.ask_agent(1, "First agent".into());
    let mut harness = window(app);
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.state_mut().agent_gone(1);
    harness.run();
    harness.state_mut().ask_agent(2, "Second agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Second agent").is_some());
    // The abandoned question's ticked box is not carried over to the next agent's question.
    harness.get_by_label("Allow Second agent").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(2, true)]);
    harness.state_mut().ask_agent(3, "Third agent".into());
    harness.run();
    assert!(harness.query_by_label("Allow Third agent").is_some(), "the second answer was not remembered");
    assert!(harness.state_mut().take_agent_answers().is_empty());
}

#[test]
fn remembering_deny_answers_later_agents_without_asking() {
    let mut app = agents_app();
    app.ask_agent(7, "Claude Code".into());
    app.ask_agent(8, "Other agent".into());
    let mut harness = window(app);
    assert!(harness.query_by_label("Allow Other agent").is_none(), "one question at a time");
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Deny Claude Code").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(7, false), (8, false)]);
    assert!(harness.query_by_label("Deny Other agent").is_none(), "the waiting question is answered too");
    harness.state_mut().ask_agent(9, "Later".into());
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(9, false)]);
    assert!(harness.query_by_label("Allow Later").is_none());
    let id = harness.state().projects().active().expect("open project");
    harness.state_mut().projects_mut().execute("project.close", &json!({"project": id.0})).unwrap();
    harness.run();
    assert!(!harness.state_mut().take_agent_reask(), "a remembered Deny leaves no allowed agent to ask again");
}

#[test]
fn turning_agents_off_forgets_a_remembered_decision() {
    let mut app = agents_app();
    app.ask_agent(1, "Helper".into());
    let mut harness = window(app);
    harness.get_by_label("Remember decision").click();
    harness.run();
    harness.get_by_label("Allow Helper").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_answers(), vec![(1, true)]);
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.agents = false;
    harness.state_mut().set_settings(&ctx, settings.clone());
    harness.run();
    settings.agents = true;
    harness.state_mut().set_settings(&ctx, settings);
    harness.state_mut().ask_agent(2, "Later".into());
    harness.run();
    assert!(harness.query_by_label("Allow Later").is_some(), "the question is back");
    assert!(harness.state_mut().take_agent_answers().is_empty());
}

#[test]
fn namesakes_share_a_compact_button_and_disconnect_by_id() {
    let mut app = demo_app();
    app.set_agents((1..=12).map(|id| (id, "Local MCP via codex.exe".to_owned())).collect());
    let mut harness = window(app);
    assert!(harness.query_by_label("Disconnect #2 · Local MCP via codex.exe").is_none());
    harness.get_by_label("MCP").click();
    harness.run();
    assert!(harness.query_by_label("Disconnect #2 · Local MCP via codex.exe").is_none());
    harness.get_by_label("Local MCP via codex.exe · 12 connections").click();
    harness.run();
    let _ = harness.get_by_label("Disconnect #1 · Local MCP via codex.exe");
    harness.get_by_label("Disconnect #2 · Local MCP via codex.exe").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_disconnects(), vec![2]);
}

#[test]
fn mcp_groups_repeated_labels_without_merging_permissions() {
    let mut app = demo_app();
    let local = "Local MCP via codex.exe";
    app.set_agents(vec![
        (99, "Codex".into()),
        (120, local.into()),
        (146, "Codex".into()),
        (152, "Codex".into()),
        (163, local.into()),
    ]);
    let mut harness = window(app);
    harness.get_by_label("MCP").click();
    harness.run();
    harness.get_by_label("Local MCP via codex.exe · 2 connections");
    harness.get_by_label("Codex · 3 connections").click();
    harness.run();
    assert!(harness.query_by_label("Disconnect #120 · Local MCP via codex.exe").is_none());
    harness.get_by_label("Disconnect #146 · Codex").click();
    harness.run();
    assert_eq!(harness.state_mut().take_agent_disconnects(), vec![146]);
}

#[test]
fn connections_menu_rechecks_ids_before_disconnect() {
    let mut app = demo_app();
    app.set_agents(vec![(12, "Local MCP".into())]);
    let ctx = egui::Context::default();
    app.run_menu_item("menu.disconnect.11", &ctx, &mut vec![]);
    assert!(app.take_agent_disconnects().is_empty());
    app.run_menu_item("menu.disconnect.12", &ctx, &mut vec![]);
    assert_eq!(app.take_agent_disconnects(), vec![12]);
}

#[test]
fn persistent_approval_is_per_launcher_and_revocable_after_restart() {
    let key = format!("claude.exe:{}", "a".repeat(64));
    let mut app = agents_app();
    app.ask_local_launcher(1, key.clone());
    app.ask_local_launcher(2, format!("claude.exe:{}", "b".repeat(64)));
    app.ask_local_launcher(3, key.clone());
    app.ask_agent(4, "claude.exe".into());
    let mut h = window(app);
    h.get_by_label("Always allow").click();
    h.run();
    assert_eq!(h.state_mut().take_agent_answers(), vec![(1, true), (3, true)]);
    assert!(!h.state().settings().trust_local_codex);
    let saved = h.state_mut().take_changed_settings().unwrap().to_text();
    let (settings, warnings) = suhina_ui::settings::Settings::from_text(&saved);
    assert!(warnings.is_empty());
    let mut next = agents_app();
    next.set_settings(&Default::default(), settings);
    next.ask_local_launcher(5, key.clone());
    next.ask_local_launcher(6, format!("t3.exe:{}", "a".repeat(64)));
    assert_eq!(next.take_agent_answers(), vec![(5, true)]);
    let mut revoked = next.settings().clone();
    revoked.trusted_launchers.clear();
    next.set_settings(&Default::default(), revoked);
    assert_eq!(next.take_agent_disconnects(), vec![5]);
    next.ask_local_launcher(7, key);
    assert!(next.take_agent_answers().is_empty());
}

#[test]
fn launcher_session_is_never_persisted_or_shared_with_other_clients() {
    let key = format!("codex.exe:{}", "f".repeat(64));
    let mut app = agents_app();
    app.ask_local_launcher(1, key.clone());
    app.ask_local_launcher(2, format!("openrouter.exe:{}", "e".repeat(64)));
    app.ask_verified_codex(3);
    let mut h = window(app);
    h.get_by_label("Allow for this session").click();
    h.run();
    h.state_mut().ask_local_launcher(4, key);
    assert_eq!(h.state_mut().take_agent_answers(), vec![(1, true), (4, true)]);
    assert!(h.state().settings().trusted_launchers.is_empty());
    assert!(!h.state().settings().trust_local_codex);
}
