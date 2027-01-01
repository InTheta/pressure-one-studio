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

const ROUTER: usize = 2;

/// A signed-in worker that takes a model and an effort for every provider.
fn worker() -> Value {
    json!({"Codex":"Connected","Claude Code":"Connected","OpenRouter":"Connected",
        "cli_task_options":1,"router_task_options":1,"focus_options":1})
}

fn options(ui: &mut Ui, w: &mut Workspace, provider: &mut usize, status: &Value) {
    w.task_options(ui, &mut composer::Agent { provider, locked: false, status: Some(status), compact: false });
}

fn compose(ui: &mut Ui, w: &mut Workspace, s: &mut Session, provider: &mut usize) {
    let status = worker();
    w.control(ui, s, Some(1), &mut composer::Agent { provider, locked: false, status: Some(&status), compact: false });
}

/// The example in the empty request names a track that is there.
#[test]
fn the_example_request_uses_the_open_songs_own_track() {
    use composer::example;
    let mut demo = Session::new(crate::demo::demo_project());
    let name = demo.project().tracks[0].name.clone();
    demo.execute("track.rename", &json!({"track":name,"name":"Sub bass"})).unwrap();
    assert_eq!(example(&demo), "Lower Sub bass by 1 dB and leave other tracks unchanged");
    let starter = crate::app::App::starter_session(false).unwrap();
    assert_eq!(example(&starter), "Lower Keys by 1 dB and leave other tracks unchanged");
    assert_eq!(example(&Session::new(suhina_engine::model::Project::default())), "Describe one change to this song");
}

#[test]
fn router_presets_custom_ids_and_legacy_worker() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(360., 350.)).build_ui_state(
        |ui, w: &mut Workspace| {
            let status = if w.access { worker() } else { json!({"OpenRouter":"Connected"}) };
            options(ui, w, &mut { ROUTER }, &status);
        },
        Workspace { access: true, ..Default::default() },
    );
    h.run();
    h.state_mut().consent = true;
    h.get_by_label("Live model qwen/qwen3.7-flash").click();
    h.run();
    h.get_by_label("deepseek/deepseek-v4-flash-0731").click();
    h.run();
    assert!(!h.state().consent);
    assert_eq!(h.state().cli_options.as_ref().unwrap().model("OpenRouter"), Ok("deepseek/deepseek-v4-flash-0731"));
    h.state_mut().consent = true;
    h.get_by_label("Live reasoning low").click();
    h.run();
    h.get_by_label("Medium").click();
    h.run();
    assert!(!h.state().consent);
    assert_eq!(h.state().cli_options.as_ref().unwrap().effort, 1);
    h.get_by_label("Live reasoning medium");
    h.get_by_label("Live model deepseek/deepseek-v4-flash-0731").click();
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
    h.get_by_label("qwen/qwen3.7-flash · default reasoning");
}

#[test]
fn invalid_model_blocks_run_inline_and_keeps_consent_at_narrow_widths() {
    for scale in [1., 1.25, 1.5] {
        for width in [242., 310., 480.] {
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
                    |ui, (w, s): &mut (Workspace, Session)| compose(ui, w, s, &mut { ROUTER }),
                    (w, Session::new(suhina_session::blank_project())),
                );
            h.run();
            assert!(h.state().0.consent && h.state().0.notice.is_empty());
            assert!(h.get_by_label("Run with OpenRouter").accesskit_node().is_disabled());
            h.get_by_label("Use letters, digits or . _ - / : without a leading dash.");
            let rects = [
                "Provider OpenRouter",
                "Live model Custom…",
                "Live reasoning low",
                "Custom model ID",
                "Allow this task",
                "Dictate prompt",
                "Clear draft",
                "Run with OpenRouter",
            ]
            .map(|label| h.get_by_label(label).rect());
            for (index, rect) in rects.iter().enumerate() {
                assert!(rect.is_positive() && rect.left() >= 0. && rect.right() <= width, "{scale} {width} {rects:?}");
                assert!(
                    rects.iter().take(index).all(|r| !rect.shrink(0.5).intersects(*r)),
                    "{scale} {width} {rects:?}"
                );
            }
            let run = h.get_by_label("Run with OpenRouter").rect();
            h.state_mut().0.cli_options.as_mut().unwrap().custom = "vendor/model:free".into();
            h.run();
            assert!(!h.get_by_label("Run with OpenRouter").accesskit_node().is_disabled());
            assert_eq!(run.size(), h.get_by_label("Run with OpenRouter").rect().size());
            for rect in [rects[0], rects[1], rects[2], rects[5]] {
                assert!((rect.height() - run.height()).abs() <= 1., "{scale} {width} {rect:?} {run:?}");
            }
        }
    }
}

#[test]
fn an_empty_request_keeps_every_button_inside_the_pane() {
    for width in [242., 310., 480.] {
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(width, 640.)).build_ui_state(
            |ui, (w, s): &mut (Workspace, Session)| compose(ui, w, s, &mut 0),
            (Workspace { access: true, ..Default::default() }, Session::new(crate::demo::demo_project())),
        );
        h.run();
        for label in ["Live edit request", "Live reasoning low", "Allow this task", "Dictate prompt", "Run with Codex"]
        {
            let rect = h.get_by_label(label).rect();
            assert!(rect.is_positive() && rect.left() >= 0. && rect.right() <= width, "{width} {label} {rect:?}");
        }
        assert!(h.query_by_label("Clear draft").is_none());
    }
}

#[test]
fn changing_effort_or_provider_revokes_approval_and_clears_options() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480., 400.)).build_ui_state(
        |ui, (w, s, provider): &mut (Workspace, Session, usize)| compose(ui, w, s, provider),
        (
            Workspace { access: true, goal: "Check faders".into(), ..Default::default() },
            Session::new(suhina_session::blank_project()),
            0,
        ),
    );
    h.run();
    h.state_mut().0.consent = true;
    h.get_by_label("Live reasoning low").click();
    h.run();
    h.get_by_label("High").click();
    h.run();
    assert!(!h.state().0.consent);
    assert_eq!(h.state().0.cli_options.as_ref().unwrap().effort, 2);
    h.state_mut().0.consent = true;
    h.run();
    assert!(!h.get_by_label("Run with Codex").accesskit_node().is_disabled());
    h.get_by_label("Provider Codex").click();
    h.run();
    h.get_by_label("Claude Code").click();
    h.run();
    assert_eq!(h.state().2, 1);
    assert!(!h.state().0.consent);
    assert!(h.get_by_label("Run with Claude Code").accesskit_node().is_disabled());
    let options = h.state().0.cli_options.as_ref().unwrap();
    assert_eq!((options.effort, options.preset.as_deref()), (0, Some("")));
}

#[test]
fn pickers_open_and_choose_from_the_keyboard() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480., 400.)).build_ui_state(
        |ui, (w, s, provider): &mut (Workspace, Session, usize)| compose(ui, w, s, provider),
        (Workspace { access: true, ..Default::default() }, Session::new(suhina_session::blank_project()), 0),
    );
    h.run();
    h.get_by_label("Provider Codex").focus();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.get_by_label("OpenRouter").focus();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().2, ROUTER);
    h.get_by_label("Live model qwen/qwen3.7-flash");
}

#[test]
fn the_send_shortcut_needs_the_same_approval_as_the_button() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480., 400.)).build_ui_state(
        |ui, (w, s, provider): &mut (Workspace, Session, usize)| compose(ui, w, s, provider),
        (
            Workspace { access: true, goal: "Check faders".into(), ..Default::default() },
            Session::new(suhina_session::blank_project()),
            0,
        ),
    );
    const REASON: &str = "Select Allow this task to authorize this request";
    h.run();
    h.get_by_label("Live edit request").focus();
    h.run();
    assert!(h.query_by_label(REASON).is_none());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Enter);
    h.run();
    let w = &h.state().0;
    assert!(w.task.is_none() && w.notice.is_empty() && !w.consent);
    assert_eq!(w.goal, "Check faders", "the shortcut types nothing");
    h.get_by_label(REASON);
    h.get_by_label("Allow this task").click();
    h.run();
    assert!(h.query_by_label(REASON).is_none());
    // No project target is set, so an approved request reaches start_task and is refused there.
    h.get_by_label("Live edit request").focus();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Enter);
    h.run();
    let w = &h.state().0;
    assert!(w.task.is_none() && !w.consent, "one approval covers one attempt");
    assert_eq!(w.notice, "Check the active project and agent connection.");
}

#[test]
fn provider_problems_stay_visible_and_scope_opens_on_request() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(310., 300.)).build_ui_state(
        |ui, e: &mut Engineer| {
            e.status_row(ui, true);
            e.workspace.scope_note(ui, PROVIDERS[e.provider]);
        },
        Engineer {
            status: Some(json!({"Codex":"Connected · Plan","Claude Code":"Offline · Check provider sign-in"})),
            ..Default::default()
        },
    );
    h.run();
    h.get_by_label("Codex connected");
    h.get_by_label("Connected · Plan");
    h.get_by_label("Sends mix data to Codex · Uses plan or credits");
    let refresh = h.get_by_label("Refresh provider status").rect();
    assert!(refresh.width() >= 24. && refresh.height() >= 20.);
    assert!(h.query_by_label_contains("12 edits at most").is_none());
    h.get_by_label("Task scope and data").focus();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.get_by_label_contains("12 edits at most");
    h.state_mut().provider = 1;
    h.run();
    h.get_by_label("Claude Code not connected");
    // The mark names the problem, and the line under it spells it out.
    assert_eq!(h.query_all_by_label("Offline · Check provider sign-in").count(), 2);
    h.state_mut().status = Some(json!({"Claude Code":"Check Claude login"}));
    h.run();
    h.get_by_label("Claude Code is not installed on this computer, or not signed in.");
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
    // The mark carries the state. The line of its own waits behind the details button.
    assert_eq!(h.query_all_by_label("Editor ready · 2 MCP clients").count(), 1);
    h.get_by_label("Tab 3 · Unsaved project");
    h.get_by_label("Connection details").click();
    h.run();
    assert_eq!(h.query_all_by_label("Editor ready · 2 MCP clients").count(), 2);
    h.get_by_label("Connection details").click();
    h.run();
    h.state_mut().0.access = false;
    h.run();
    assert_eq!(h.query_all_by_label("Agents cannot edit projects yet").count(), 2);
    h.get_by_label(ALLOW).click();
    h.run();
    assert!(h.state().0.allow, "asked for in place");
    assert!(h.get_by_label("Check local MCP").accesskit_node().is_disabled());
    h.state_mut().0.access = true;
    h.run();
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
    w.cli_options = Some(TaskOptions { preset: Some("test-codex".into()), effort: 2, ..Default::default() });
    h.run();
    h.get_by_label("New idea").click();
    h.run();
    let e = h.state_mut();
    assert!(e.workspace.goal.is_empty() && !e.workspace.consent);
    assert_eq!(e.workspace.threads.active(Some((1, 10))), 1);
    e.workspace.goal = "Try a drop".into();
    e.workspace.consent = true;
    e.provider = 2;
    e.workspace.cli_options = Some(TaskOptions { preset: Some(ROUTER_DEFAULT.into()), ..Default::default() });
    h.get_by_label("Rename thread").click();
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
    assert_eq!((options.preset.as_deref(), options.effort), (Some("test-codex"), 2));
    h.get_by_label("Thread Drop").click();
    h.run();
    let e = h.state();
    assert_eq!((e.workspace.goal.as_str(), e.provider), ("Try a drop", 2));
    assert_eq!(e.workspace.cli_options.as_ref().unwrap().preset.as_deref(), Some(ROUTER_DEFAULT));
}

#[test]
fn a_full_set_of_threads_wraps_inside_a_narrow_pane() {
    let mut e = Engineer::default();
    for _ in 0..11 {
        e.new_thread();
    }
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(310., 400.))
        .build_ui_state(|ui, e: &mut Engineer| e.thread_bar(ui), e);
    h.run();
    for label in ["Thread Arrangement", "Thread Idea 6", "Thread Idea 12", "New idea", "Rename thread"] {
        let rect = h.get_by_label(label).rect();
        assert!(rect.left() >= 0. && rect.right() <= 310., "{label} {rect:?}");
    }
    assert!(h.get_by_label("New idea").accesskit_node().is_disabled());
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
    const HINT: &str = "Press Win+H, or your system's dictation shortcut, to speak";
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(310., 640.)).build_ui_state(
        |ui, (w, s): &mut (Workspace, Session)| compose(ui, w, s, &mut 0),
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

fn measured() -> Engineer {
    let row = |id, name: &str, role, db| Row {
        id,
        name: name.into(),
        role,
        db,
        peak: -6.,
        rms: -18.,
        locked: false,
        delta: 0.,
    };
    Engineer {
        status: Some(worker()),
        rows: vec![row(1, "Drums", "drums", 0.), row(2, "Bass", "bass", -3.)],
        ..Default::default()
    }
}

#[test]
fn a_mix_review_is_sent_only_after_its_own_approval() {
    for width in [242., 310., 480.] {
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(width, 400.))
            .build_ui_state(|ui, e: &mut Engineer| e.mix_request(ui, PROVIDERS[e.provider]), measured());
        h.run();
        let send = h.get_by_label("Ask Codex");
        assert!(send.accesskit_node().is_disabled() && send.rect().right() <= width);
        h.get_by_label("Sends request, IDs, roles and levels to Codex · Uses plan or credits");
        h.get_by_label("Allow mix review").click();
        h.run();
        assert!(!h.get_by_label("Ask Codex").accesskit_node().is_disabled());
        h.get_by_label("Mix request").focus();
        h.run();
        h.get_by_label("Mix request").type_text("Check bass");
        h.run();
        assert!(!h.state().consent && h.state().waiting.is_none());
        assert!(h.get_by_label("Ask Codex").accesskit_node().is_disabled());
        h.state_mut().consent = true;
        h.state_mut().status = Some(json!({"Codex":"Offline"}));
        h.run();
        assert!(h.get_by_label("Ask Codex").accesskit_node().is_disabled());
    }
}

#[test]
fn both_sides_of_the_mix_comparison_fit_the_pane() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(242., 300.)).build_ui_state(
        |ui, (e, s): &mut (Engineer, Session)| {
            e.compare_controls(ui, s, 1);
        },
        (measured(), Session::new(suhina_session::blank_project())),
    );
    h.run();
    let (a, b) = (h.get_by_label("A   Original").rect(), h.get_by_label("B   Preview").rect());
    assert!(b.is_positive() && a.right() <= 242. && b.right() <= 242. && !a.intersects(b), "{a:?} {b:?}");
}

#[test]
fn two_cards_in_one_column_keep_their_own_buttons() {
    let mut e = measured();
    e.workspace.access = true;
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480., 560.)).build_ui_state(
        |ui, (e, s): &mut (Engineer, Session)| {
            compose(ui, &mut e.workspace, s, &mut e.provider);
            e.mix_request(ui, PROVIDERS[e.provider]);
        },
        (e, Session::new(suhina_session::blank_project())),
    );
    h.run();
    h.state_mut().0.consent = true;
    h.run();
    assert!(h.get_by_label("Run with Codex").accesskit_node().is_disabled());
    assert!(!h.get_by_label("Ask Codex").accesskit_node().is_disabled());
}

/// Pictures of an approved request beside a mix request, from the demo project. Nothing is sent.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn draws_the_approved_composer() {
    use crate::app::App;
    for width in [480., 1440.] {
        let mut app = App::new();
        app.set_session(Session::new(crate::demo::demo_project()), &[]);
        app.settings.agents = true;
        app.engineer.studio_enabled = true;
        app.engineer.status = Some(worker());
        app.engineer.workspace.view = View::Agents;
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(width, 900.))
            .with_pixels_per_point(1.25)
            .wgpu()
            .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
        crate::kit::theme::install(&h.ctx);
        h.run_steps(8);
        let e = &mut h.state_mut().engineer;
        e.rows = measured().rows;
        e.workspace.goal = "Lower Bass by 1 dB and leave other tracks unchanged.".into();
        e.workspace.scope = true;
        e.workspace.consent = true;
        h.run_steps(4);
        h.get_by_label("Live edit request").focus();
        h.run_steps(8);
        assert!(!h.get_by_label("Run with Codex").accesskit_node().is_disabled());
        h.render().unwrap().save(format!("../../target/agent-composer-{width}.png")).unwrap();
    }
}

#[test]
fn live_models_follow_the_worker_catalog_and_allow_custom_when_offline() {
    let mut status = worker();
    status["models"] =
        json!({"Codex":["test-latest","test-latest","--no","bad option"], "Claude Code":["claude-current"]});
    assert_eq!(presets("Codex", Some(&status)), ["", "test-latest"]);
    assert_eq!(presets("Claude Code", Some(&status)), ["", "claude-current"]);
    assert_eq!(presets("Claude Code", None), [""]);
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(480., 400.))
        .build_ui_state(move |ui, w: &mut Workspace| options(ui, w, &mut 0, &status), Workspace::default());
    h.run();
    h.state_mut().consent = true;
    h.get_by_label("Live model CLI default").click();
    h.run();
    h.get_by_label("test-latest").click();
    h.run();
    assert_eq!(h.state().cli_options.as_ref().unwrap().model("Codex"), Ok("test-latest"));
    assert!(!h.state().consent);
}

#[test]
fn t3_handoff_keeps_the_cli_provider_and_requires_new_approval() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480., 600.)).build_ui_state(
        |ui, (w, provider): &mut (Workspace, usize)| {
            if w.external {
                w.handoff.draw(ui);
            } else {
                options(ui, w, provider, &worker());
            }
        },
        (Workspace { access: true, goal: "Review the break".into(), ..Default::default() }, 0),
    );
    h.run();
    h.state_mut().0.consent = true;
    h.get_by_label("Provider Codex").click();
    h.run();
    h.get_by_label("T3 Code").click();
    h.run();
    let (w, provider) = h.state();
    assert_eq!(*provider, 0);
    assert!(w.external && w.t3_mode && !w.consent);
    assert_eq!(h.get_by_label("T3 prompt").value().as_deref(), Some("Review the break"));
    assert!(h.get_by_label("Send to T3 Code").accesskit_node().is_disabled());
    assert!(h.get_by_label("Check T3 thread").accesskit_node().is_disabled());
}
