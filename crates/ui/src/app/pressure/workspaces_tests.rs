// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{Harness, kittest::Queryable};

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
fn changing_cli_effort_revokes_approval_and_switching_provider_keeps_preferences() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(360., 180.)).build_ui_state(
        |ui, w: &mut Workspace| w.task_options(ui, "Codex", &json!({"":["high"]})),
        Workspace { consent: true, ..Default::default() },
    );
    h.run();
    h.get_by_label("Reasoning high").click();
    h.run();
    assert!(!h.state().consent);
    assert_eq!(h.state().options["Codex"].effort, "high");
    h.state_mut().reset_cli_options();
    assert!(!h.state().options_valid);
    assert_eq!(h.state().options["Codex"].effort, "high");
}

#[test]
fn router_picker_restricts_effort_at_narrow_widths() {
    for scale in [1., 1.25, 1.5] {
        let mut w = Workspace::default();
        w.restore_models(&json!({"last_live":{"OpenRouter":{"model":"openai/gpt-5-mini","effort":"high"}}}));
        let mut h = Harness::builder().with_pixels_per_point(scale).with_size(egui::vec2(310., 340.)).build_ui_state(
            |ui, w: &mut Workspace| {
                w.task_options(ui, "OpenRouter", &json!({"openai/gpt-5-mini":["high"],"openai/gpt-4.1-mini":[]}))
            },
            w,
        );
        h.run();
        assert!(h.state().options_valid);
        h.state_mut().consent = true;
        h.get_by_label("Model openai/gpt-4.1-mini").click();
        h.run();
        assert!(!h.state().consent);
        assert_eq!(h.state().options["OpenRouter"].effort, "default");
        assert!(h.query_by_label("Reasoning high").is_none());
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
