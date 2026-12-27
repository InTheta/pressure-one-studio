// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

#[test]
fn track_shortcuts_only_draft_and_reset_permission() {
    let mut w = Workspace { consent: true, ..Default::default() };
    w.draft_level(42, "Bass".into(), -4.);
    assert_eq!(w.level_draft, Some((42, "Bass".into(), -4.)));
    assert!(!w.consent && w.task.is_none());
    assert!(w.goal.contains("ID 42"));
}

#[test]
fn panes_reflow_without_overlap_on_both_sides_of_each_breakpoint() {
    for (width, expected) in [
        (310., 1),
        (480., 1),
        (739., 1),
        (740., 2),
        (741., 2),
        (777., 2),
        (1109., 2),
        (1110., 3),
        (1111., 3),
        (1440., 3),
    ] {
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(width + 32., 440.)).build_ui_state(
            move |ui, rects: &mut Vec<egui::Rect>| {
                ui.set_width(width);
                rects.clear();
                workspace_sections(ui, View::Agents, |ui, _| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(ui.available_width(), 100.), egui::Sense::hover());
                    rects.push(rect);
                });
            },
            Vec::new(),
        );
        h.run();
        let rects = h.state();
        assert_eq!(rects.len(), 3);
        let top = rects.iter().map(|r| r.top()).fold(f32::INFINITY, f32::min);
        assert_eq!(rects.iter().filter(|r| (r.top() - top).abs() < 1.).count(), expected, "{width}: {rects:?}");
        for (index, rect) in rects.iter().enumerate() {
            assert!(rect.is_positive() && rect.width() <= width + 1.);
            assert!(rects.iter().take(index).all(|other| !rect.intersects(*other)), "{width}: {rects:?}");
        }
    }
}

#[test]
fn workspace_keys_wrap_and_leave_text_editing_alone() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480., 230.)).build_ui_state(
        |ui, engineer: &mut Engineer| {
            engineer.navigation(ui, "Long name", "120 BPM");
            let edit = text_input(ui, egui::TextEdit::singleline(&mut engineer.workspace.goal).hint_text("Draft"));
            edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Draft"));
        },
        Engineer { studio_enabled: true, ..Default::default() },
    );
    h.run();
    h.key_press(egui::Key::F6);
    h.run();
    h.key_press(egui::Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().workspace.view, View::Mastering);
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert_eq!(h.state().workspace.view, View::Arrangement);
    h.get_by_label("Agents").focus();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().workspace.view, View::Agents);
    h.get_by_label("Draft").focus();
    h.run();
    h.key_press(egui::Key::F6);
    h.run();
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert_eq!(h.state().workspace.view, View::Agents);
}

#[test]
fn router_presets_custom_ids_and_legacy_worker() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(360., 350.)).build_ui_state(
        |ui, w: &mut Workspace| w.task_options(ui, "OpenRouter", w.access),
        Workspace { access: true, ..Default::default() },
    );
    h.run();
    h.state_mut().consent = true;
    h.get_by_label("Live model openai/gpt-5-mini").click();
    h.run();
    h.get_by_label("anthropic/claude-sonnet-4.6").click();
    h.run();
    assert!(!h.state().consent);
    assert_eq!(h.state().cli_options.as_ref().unwrap().model("OpenRouter"), Ok("anthropic/claude-sonnet-4.6"));
    h.state_mut().consent = true;
    h.get_by_label("Live reasoning medium").click();
    h.run();
    assert!(!h.state().consent);
    assert_eq!(h.state().cli_options.as_ref().unwrap().effort, 1);
    h.get_by_label("Live model anthropic/claude-sonnet-4.6").click();
    h.run();
    h.get_by_label("Custom…").click();
    h.run();
    h.state_mut().consent = true;
    h.get_by_label("Custom model ID").focus();
    h.run();
    h.get_by_label("Custom model ID").type_text("vendor/model:free");
    h.run();
    assert!(!h.state().consent);
    let options = h.state().cli_options.as_ref().unwrap();
    assert_eq!(options.model("OpenRouter"), Ok("vendor/model:free"));
    assert!(options.model("Codex").is_err());
    h.state_mut().access = false;
    h.run();
    assert!(h.state().cli_options.is_none());
}

#[test]
fn invalid_model_blocks_run_inline_and_keeps_consent_at_narrow_widths() {
    for scale in [1., 1.25, 1.5] {
        for width in [242., 310.] {
            let w = Workspace {
                access: true,
                consent: true,
                goal: "Check faders".into(),
                cli_options: Some(TaskOptions { custom: "-flag".into(), ..Default::default() }),
                ..Default::default()
            };
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_pixels_per_point(scale)
                .with_size(egui::vec2(width, 640.))
                .build_ui_state(
                    |ui, (w, s): &mut (Workspace, Session)| {
                        w.task_options(ui, "OpenRouter", true);
                        w.control(ui, s, Some(1), "OpenRouter", true);
                    },
                    (w, Session::new(suhina_session::blank_project())),
                );
            h.run();
            assert!(h.state().0.consent && h.state().0.notice.is_empty());
            assert!(h.get_by_label("Run with OpenRouter").accesskit_node().is_disabled());
            h.get_by_label("Use letters, digits or . _ - / : without a leading dash.");
            for label in [
                "Live model Custom…",
                "Custom model ID",
                "Live reasoning high",
                "Clear draft",
                "Allow this task",
                "Run with OpenRouter",
            ] {
                assert!(h.get_by_label(label).rect().right() <= width + 1., "{scale} {width} {label}");
            }
            if width < 260. {
                assert!(
                    h.get_by_label("Live model").rect().bottom() <= h.get_by_label("Live model Custom…").rect().top()
                );
            }
            h.state_mut().0.cli_options.as_mut().unwrap().custom = "vendor/model:free".into();
            h.run();
            assert!(!h.get_by_label("Run with OpenRouter").accesskit_node().is_disabled());
        }
    }
}

#[test]
fn changing_cli_effort_revokes_approval_and_switching_provider_clears_options() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(360., 280.)).build_ui_state(
        |ui, e: &mut Engineer| {
            e.providers(ui);
            e.workspace.task_options(ui, PROVIDERS[e.provider], true);
        },
        Engineer { status: Some(json!({"Codex":"Connected","Claude Code":"Connected"})), ..Default::default() },
    );
    h.run();
    let refresh = h.get_by_label("Refresh provider status");
    assert!(refresh.rect().width() >= 24. && refresh.rect().height() >= 20.);
    refresh.focus();
    h.run();
    h.state_mut().workspace.consent = true;
    h.get_by_label("Live reasoning high").click();
    h.run();
    assert!(!h.state().workspace.consent);
    assert_eq!(h.state().workspace.cli_options.as_ref().unwrap().effort, 2);
    h.state_mut().workspace.consent = true;
    h.get_by_label("Claude Code").click();
    h.run();
    assert_eq!(h.state().provider, 1);
    assert!(!h.state().workspace.consent);
    let options = h.state().workspace.cli_options.as_ref().unwrap();
    assert_eq!(options.effort, 0);
    assert_eq!(options.preset, Some(""));
}

#[test]
fn scrolling_navigation_and_projects_have_separate_rows_at_fractional_scale() {
    use crate::app::{App, OpenAs};
    for scale in [1., 1.25, 1.5] {
        let mut app = App::new();
        let first = app.open_project(Session::new(suhina_session::blank_project()), &[], OpenAs::NewTab).unwrap();
        for _ in 0..4 {
            app.open_project(Session::new(suhina_session::blank_project()), &[], OpenAs::NewTab).unwrap();
        }
        let label = format!("Tab {} · {}", first.0, app.projects.name(first).unwrap());
        app.engineer.studio_enabled = true;
        app.engineer.workspace.view = View::Agents;
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_pixels_per_point(scale)
            .with_size(egui::vec2(310., 240.))
            .build_ui_state(
                |ui, app: &mut App| {
                    app.studio_navigation(ui, "Test", "120 BPM");
                    ui.label("Workspace body");
                },
                app,
            );
        h.run();
        let nav = h.get_by_label("Agents").rect();
        let tab = h.get_by_label(&label).rect();
        assert!(nav.height() >= 19. && tab.height() >= 19.);
        assert!(nav.bottom() + 8. <= tab.top(), "{scale} {nav:?} {tab:?}");
        assert!(tab.bottom() + 8. <= h.get_by_label("Workspace body").rect().top());
    }
}

#[test]
fn switch_projects_without_leaving_the_current_workspace() {
    use crate::app::{App, OpenAs};
    let mut app = App::new();
    let first = app.open_project(Session::new(suhina_session::blank_project()), &[], OpenAs::NewTab).unwrap();
    let second = app.open_project(Session::new(suhina_session::blank_project()), &[], OpenAs::NewTab).unwrap();
    assert_eq!(app.projects.active(), Some(second));
    let label = format!("Tab {} · {}", first.0, app.projects.name(first).unwrap());
    app.engineer.studio_enabled = true;
    app.engineer.workspace.view = View::Agents;
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(480., 230.))
        .build_ui_state(|ui, app: &mut App| app.studio_navigation(ui, "Test", "120 BPM"), app);
    h.run();
    h.get_by_label(&label).click();
    h.run();
    assert_eq!(h.state().projects.active(), Some(first));
    assert_eq!(h.state().engineer.workspace.view, View::Agents);
}

#[test]
fn page_keys_reach_lower_workspace_rows() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480., 300.)).build_ui_state(
        |ui, top: &mut f32| {
            workspace_sections(ui, View::Generation, |ui, section| {
                if section == 0 {
                    *top = ui.available_rect_before_wrap().top();
                }
                ui.allocate_space(egui::vec2(100., 280.));
            });
        },
        0.,
    );
    h.run();
    let initial = *h.state();
    h.key_press(egui::Key::PageDown);
    h.run();
    assert!(*h.state() < initial);
    let lower = *h.state();
    h.key_press(egui::Key::PageUp);
    h.run();
    assert!(*h.state() > lower);
}

#[test]
fn studio_task_requires_active_project_and_fresh_single_use_grant() {
    let mut engineer = Engineer::default();
    let (_tx, rx) = channel();
    engineer.workspace.probe = Some(rx);
    engineer.workspace.target = Some((7, 100));
    engineer.workspace.grant = Some(("secret".into(), std::time::Instant::now()));
    assert!(!engineer.consume_task("wrong", Some((7, 100)), 1));
    assert!(!engineer.consume_task("secret", Some((9, 100)), 2));
    assert!(!engineer.consume_task("secret", Some((7, 101)), 3));
    assert!(engineer.consume_task("secret", Some((7, 100)), 4));
    assert!(!engineer.consume_task("secret", Some((7, 100)), 4));
    engineer.workspace.grant = Some(("old".into(), std::time::Instant::now() - Duration::from_secs(221)));
    assert!(!engineer.consume_task("old", Some((7, 100)), 4));
    engineer.workspace.probe = None;
    assert!(!engineer.consume_task("old", Some((7, 100)), 4));
}

#[test]
fn copied_mcp_config_is_valid_json_with_and_without_the_cli() {
    for (cli, command) in
        [(Some(r#"C:\Pressure "One"\suhina-cli.exe"#), r#"C:\Pressure "One"\suhina-cli.exe"#), (None, "suhina-cli")]
    {
        let config: Value = serde_json::from_str(&bridge::mcp_config(cli)).unwrap();
        assert_eq!(config["mcpServers"]["pressure_live"]["command"], command);
        assert_eq!(config["mcpServers"]["pressure_live"]["args"], json!(["mcp", "--attach"]));
    }
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(310., 400.)).build_ui_state(
        |ui, (w, s): &mut (Workspace, Session)| {
            w.mode_bar(ui);
            w.connection_panel(ui, s, Some(3));
        },
        (Workspace { access: true, clients: 2, ..Default::default() }, Session::new(suhina_session::blank_project())),
    );
    h.run();
    h.get_by_label("Editor ready · 2 MCP clients");
    assert!(h.query_by_label("Copy MCP config").is_none());
    h.state_mut().0.consent = true;
    h.get_by_label("External MCP").click();
    h.run();
    assert!(!h.state().0.consent);
    h.get_by_label("Copy MCP config").click();
    let mut copied = None;
    for _ in 0..4 {
        h.step();
        for command in &h.output().platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                copied = Some(text.clone());
            }
        }
    }
    let config: Value = serde_json::from_str(&copied.unwrap()).unwrap();
    assert_eq!(config["mcpServers"]["pressure_live"]["args"], json!(["mcp", "--attach"]));
    h.get_by_label("Copied");
}

#[test]
fn threads_keep_their_own_drafts_and_choices_and_revoke_consent() {
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(310., 400.))
        .build_ui_state(|ui, e: &mut Engineer| e.thread_bar(ui), Engineer::default());
    h.run();
    let w = &mut h.state_mut().workspace;
    w.current = Some((1, 10));
    w.goal = "Lower Bass".into();
    w.consent = true;
    w.cli_options = Some(TaskOptions { preset: Some("gpt-5.4"), effort: 2, ..Default::default() });
    h.run();
    h.get_by_label("+ Idea").click();
    h.run();
    let e = h.state_mut();
    assert!(e.workspace.goal.is_empty() && !e.workspace.consent);
    assert_eq!(e.workspace.threads.active(Some((1, 10))), 1);
    e.workspace.goal = "Try a drop".into();
    e.workspace.consent = true;
    e.provider = 2;
    e.workspace.cli_options = Some(TaskOptions { preset: Some(ROUTER_DEFAULT), ..Default::default() });
    h.get_by_label("Rename").click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    h.get_by_label("Thread name").type_text("Drop");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.get_by_label("Thread Drop");
    h.get_by_label("Thread Arrangement").click();
    h.run();
    let e = h.state();
    assert_eq!((e.workspace.goal.as_str(), e.provider, e.workspace.consent), ("Lower Bass", 0, false));
    let options = e.workspace.cli_options.as_ref().unwrap();
    assert_eq!((options.preset, options.effort), (Some("gpt-5.4"), 2));
    h.get_by_label("Thread Drop").click();
    h.run();
    let e = h.state();
    assert_eq!((e.workspace.goal.as_str(), e.provider), ("Try a drop", 2));
    assert_eq!(e.workspace.cli_options.as_ref().unwrap().preset, Some(ROUTER_DEFAULT));
}

#[test]
fn projects_keep_their_own_threads_until_they_close() {
    let mut e = Engineer::default();
    let (one, two) = (Some((1, 10)), Some((2, 20)));
    e.check_task_target(one, true);
    e.workspace.goal = "First".into();
    e.new_thread();
    e.workspace.goal = "Second".into();
    e.workspace.consent = true;
    e.check_task_target(two, true);
    assert!(e.workspace.goal.is_empty() && !e.workspace.consent);
    assert_eq!(e.workspace.threads.active(two), 0);
    e.workspace.goal = "Other song".into();
    e.workspace.consent = true;
    e.check_task_target(one, true);
    assert_eq!(e.workspace.goal, "Second");
    assert!(!e.workspace.consent);
    e.open_thread(0);
    assert_eq!(e.workspace.goal, "First");
    // A new session in the same tab is another song.
    e.check_task_target(Some((1, 11)), true);
    assert!(e.workspace.goal.is_empty());
    e.workspace.threads.retain(|target| target != (2, 20));
    e.check_task_target(two, true);
    assert!(e.workspace.goal.is_empty());
    e.check_task_target(one, true);
    assert_eq!(e.workspace.goal, "First");
}

#[test]
fn dictate_button_focuses_the_request_and_shows_the_shortcut() {
    const HINT: &str = "Prompt focused — press Win+H (Windows) or your OS dictation shortcut to speak";
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(310., 640.)).build_ui_state(
        |ui, (w, s): &mut (Workspace, Session)| w.control(ui, s, Some(1), "Codex", true),
        (Workspace::default(), Session::new(suhina_session::blank_project())),
    );
    h.run();
    assert!(h.query_by_label(HINT).is_none());
    let button = h.get_by_label("Dictate prompt");
    assert_eq!(button.rect().size(), egui::vec2(30., 26.));
    button.click();
    h.run();
    assert!(h.get_by_label("Live edit request").is_focused());
    h.get_by_label(HINT);
    h.get_by_label("Live edit request").type_text("Lower Bass");
    h.run();
    assert_eq!(h.state().0.goal, "Lower Bass");
    assert!(h.query_by_label(HINT).is_none());
}
