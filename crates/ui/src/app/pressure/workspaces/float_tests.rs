// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

const REQUEST: &str = "Live edit request";
const CLOSE: &str = "Close agent prompt";

fn window(size: (f32, f32)) -> Harness<'static, App> {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.agents = true;
    app.shown = crate::app::View::Arrangement;
    app.detail_open = false;
    app.engineer.studio_enabled = true;
    // A known status: nothing asks a provider.
    app.engineer.status = Some(json!({"Codex":"Connected","Claude Code":"Connected",
        "models":{"Codex":["test-main"]},"cli_task_options":1,"router_task_options":1,"focus_options":1}));
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(size)
        .with_max_steps(40)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    h.run_steps(4);
    h
}

fn shortcut(h: &mut Harness<'static, App>) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F10);
    h.run_steps(5);
}

fn count(h: &Harness<'static, App>, label: &str) -> usize {
    h.query_all_by_label(label).count()
}

#[test]
fn it_opens_from_the_bar_over_the_lanes_only_and_fits() {
    for size in [(1280., 800.), (1600., 900.), (1920., 1080.)] {
        let mut h = window(size);
        assert_eq!(count(&h, REQUEST), 0, "closed until asked for");
        h.get_by_label(NAME).click();
        h.run_steps(5);
        assert!(!visible(&h.ctx), "{size:?}: no side panel");
        assert!(h.state().engineer.workspace.floating(), "{size:?}");
        assert_eq!(count(&h, REQUEST), 1);
        assert!(h.get_by_label(REQUEST).is_focused(), "{size:?}: ready to type");
        let card = egui::AreaState::load(&h.ctx, egui::Id::unique("float-prompt")).unwrap().rect();
        let lanes = h.state().engineer.workspace.float.shown.unwrap();
        assert!(lanes.contains_rect(card), "{size:?} {card:?} {lanes:?}");
        // All of it shows without scrolling, the button that sends included.
        for label in ["Codex connected", CLOSE, "Provider Codex", "Allow this task", "Run with Codex"] {
            assert!(card.contains_rect(h.get_by_label(label).rect()), "{size:?} {label}");
        }
        for label in ["+ MIDI track", "+ Audio track", "+ Return track"] {
            if let Some(add) = h.query_by_label(label) {
                assert!(!card.intersects(add.rect()), "{size:?} {label}");
            }
        }
        let note = h.get_by_label("Sends mix data to Codex · Uses plan or credits").rect();
        assert!(card.contains_rect(note), "{size:?} {note:?} {card:?}");
    }
}

#[test]
fn it_shares_the_draft_focus_and_options_with_the_side_panel_one_at_a_time() {
    let mut h = window((1280., 800.));
    let track = live_rows::tracks(h.state().session().unwrap().project()).find(|t| t.name == "Bass").unwrap().id.0;
    shortcut(&mut h);
    h.get_by_label(REQUEST).type_text("Lower it");
    h.run_steps(3);
    h.state_mut().run(&crate::kit::widgets::Action::new(FOCUS, json!({"kind":"track","track":track})));
    h.run_steps(5);
    assert!(!visible(&h.ctx), "a focus stays in the prompt that is open");
    h.get_by_label("Focus: Bass");
    h.state_mut().engineer.workspace.cli_options.as_mut().unwrap().effort = 2;
    h.get_by_label("Open in side panel").click();
    h.run_steps(5);
    assert!(visible(&h.ctx) && !h.state().engineer.workspace.floating());
    assert_eq!((count(&h, REQUEST), count(&h, CLOSE)), (1, 0));
    h.get_by_label("Focus: Bass");
    h.get_by_label("Live reasoning high");
    shortcut(&mut h);
    assert!(!visible(&h.ctx) && h.state().engineer.workspace.floating(), "and back");
    assert_eq!((count(&h, REQUEST), count(&h, CLOSE)), (1, 1));
    let w = &h.state().engineer.workspace;
    assert_eq!((w.goal.as_str(), w.cli_options.as_ref().unwrap().effort), ("Lower it", 2));
    // F10 takes the prompt with it instead of showing the mix review.
    h.key_press(egui::Key::F10);
    h.run_steps(5);
    assert!(visible(&h.ctx) && !h.state().engineer.workspace.floating());
    assert_eq!(count(&h, REQUEST), 1);
}

#[test]
fn it_sends_only_with_the_same_approval_and_escape_keeps_the_draft() {
    let mut h = window((1280., 800.));
    shortcut(&mut h);
    h.get_by_label(REQUEST).type_text("Lower Bass");
    h.run_steps(3);
    assert!(h.get_by_label("Run with Codex").accesskit_node().is_disabled());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Select Allow this task to authorize this request");
    h.get_by_label("Sends mix data to Codex · Uses plan or credits");
    assert!(h.state().engineer.workspace.task.is_none());
    h.get_by_label("Allow this task").click();
    h.run_steps(3);
    assert!(!h.get_by_label("Run with Codex").accesskit_node().is_disabled());
    let edits = h.state().session().unwrap().change_count();

    // Escape closes an open list first, then the prompt.
    h.get_by_label("Live reasoning low").focus();
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(h.get_by_label("Low").is_focused());
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    assert!(h.state().engineer.workspace.floating(), "only the list closed");
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    let w = &h.state().engineer.workspace;
    assert!(!w.floating() && !w.float.open && w.goal == "Lower Bass" && !w.consent);
    assert_eq!(count(&h, REQUEST), 0);
    assert_eq!(h.state().session().unwrap().change_count(), edits);
}

#[test]
fn its_keys_are_not_the_projects_and_the_timeline_still_works_beside_it() {
    let mut h = window((1280., 800.));
    let track = live_rows::tracks(h.state().session().unwrap().project()).next().unwrap().id;
    h.state_mut().arrangement.selected_tracks = vec![track];
    h.state_mut().arrangement.track_focus = true;
    let tracks = h.state().session().unwrap().project().tracks.len();
    shortcut(&mut h);
    for label in [REQUEST, "Allow this task", CLOSE] {
        h.get_by_label(label).focus();
        h.run_steps(3);
        h.key_press(egui::Key::Delete);
        h.run_steps(3);
        assert_eq!(h.state().session().unwrap().project().tracks.len(), tracks, "{label}");
    }
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(!h.state().engineer.workspace.floating(), "Enter on the close button");
    h.key_press(egui::Key::Delete);
    h.run_steps(4);
    assert_eq!(h.state().session().unwrap().project().tracks.len(), tracks - 1, "the project has its keys again");
}

#[test]
fn without_room_or_over_the_launcher_it_opens_in_the_side_panel() {
    for (size, launcher) in [((1280., 360.), false), ((1280., 800.), true)] {
        let mut h = window(size);
        if launcher {
            h.state_mut().shown = crate::app::View::Session;
        }
        h.run_steps(3);
        shortcut(&mut h);
        assert!(visible(&h.ctx) && !h.state().engineer.workspace.floating(), "{size:?} {launcher}");
        assert_eq!(count(&h, REQUEST), 1);
    }
}

#[test]
fn a_dialog_hides_it_and_it_comes_back_with_the_draft() {
    let mut h = window((1280., 800.));
    shortcut(&mut h);
    h.state_mut().engineer.workspace.goal = "Lower Bass".into();
    h.state_mut().about_open = true;
    h.run_steps(4);
    assert_eq!(count(&h, REQUEST), 0);
    h.state_mut().about_open = false;
    h.run_steps(4);
    assert_eq!(count(&h, REQUEST), 1);
    assert_eq!(h.state().engineer.workspace.goal, "Lower Bass");
}

#[test]
fn choosing_t3_code_continues_in_the_side_panel() {
    let mut h = window((1280., 800.));
    shortcut(&mut h);
    h.get_by_label(REQUEST).type_text("Lower Bass");
    h.run_steps(3);
    h.get_by_label("Provider Codex").click();
    h.run_steps(4);
    h.get_by_label("T3 Code").click();
    h.run_steps(6);
    let w = &h.state().engineer.workspace;
    assert!(visible(&h.ctx) && !w.floating() && w.external && w.goal == "Lower Bass");
}

#[test]
fn it_says_how_the_last_task_ended() {
    let mut h = window((1280., 800.));
    shortcut(&mut h);
    let target = h.state().studio_target().unwrap();
    h.state_mut().engineer.workspace.preview_task(target, false);
    h.run_steps(4);
    h.get_by_label("Claude Code · Failed");
    h.get_by_label("Connection interrupted before verification. Check Bass in the mixer before trying again.");
    assert!(h.get_by_label("Run with Codex").rect().is_positive());
}
