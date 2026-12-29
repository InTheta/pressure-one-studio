// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{Harness, kittest::Queryable};

type State = (Workspace, Session, usize);

fn harness(goal: &str, width: f32) -> Harness<'static, State> {
    let status = json!({"Codex":"Connected","Claude Code":"Connected","OpenRouter":"Connected",
        "cli_task_options":1,"router_task_options":1,"focus_options":1});
    let mut h = Harness::builder().allow_missing_glyphs().with_size((width, 420.)).build_ui_state(
        move |ui, (w, s, provider): &mut State| {
            w.control(ui, s, Some(1), &mut Agent { provider, locked: false, status: Some(&status), compact: false });
        },
        (
            Workspace {
                access: true,
                goal: goal.into(),
                selected_parts: vec![("Bass".into(), json!({"kind":"track","track":1}))],
                ..Default::default()
            },
            Session::new(suhina_session::blank_project()),
            0,
        ),
    );
    h.run();
    h
}

#[test]
fn tab_goes_through_the_card_as_it_looks_and_ends_on_send() {
    for width in [242., 480.] {
        let mut h = harness("Check faders", width);
        h.state_mut().0.consent = true;
        h.get_by_label("Allow this task").focus();
        h.run();
        let mut left = f32::NEG_INFINITY;
        for label in ["Focus on selection", "Dictate prompt", "Clear draft", "Run with Codex"] {
            h.key_press(egui::Key::Tab);
            h.run();
            let node = h.get_by_label(label);
            let rect = node.rect();
            assert!(node.is_focused(), "{width} {label}");
            assert!(rect.left() > left && rect.right() <= width, "{width} {label} {rect:?}");
            left = rect.left();
        }
    }
}

#[test]
fn a_click_beside_the_controls_writes_and_a_dead_send_says_why() {
    const REASON: &str = "Select Allow this task to authorize this request";
    let mut h = harness("Check faders", 480.);
    let at = h.get_by_label("Run with Codex").rect().center();
    let bare = egui::pos2(h.get_by_label("Allow this task").rect().right() + 40., at.y);
    let click = |h: &mut Harness<'static, State>, at: egui::Pos2| {
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.step();
        h.drop_at(at);
        h.run();
    };
    click(&mut h, bare);
    assert!(h.get_by_label("Live edit request").is_focused());
    assert!(h.query_by_label(REASON).is_none());
    click(&mut h, at);
    h.get_by_label(REASON);
    let w = &h.state().0;
    assert!(w.task.is_none() && !w.consent && w.goal == "Check faders");
}

#[test]
fn clearing_keeps_the_keys_and_undo_brings_the_draft_back_unapproved() {
    let mut h = harness("", 480.);
    h.get_by_label("Live edit request").focus();
    h.run();
    h.get_by_label("Live edit request").type_text("Check faders");
    h.run();
    h.state_mut().0.consent = true;
    h.get_by_label("Clear draft").focus();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.state().0.goal.is_empty() && h.get_by_label("Live edit request").is_focused());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert!(h.state().0.goal == "Check faders" && !h.state().0.consent);
}

#[test]
fn a_picker_works_from_the_keyboard_and_gives_the_keys_back() {
    let mut h = harness("", 480.);
    h.get_by_label("Live reasoning low").focus();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.get_by_label("Low").is_focused(), "the current choice");
    h.key_press(egui::Key::ArrowDown);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().0.cli_options.as_ref().unwrap().effort, 1);
    assert!(h.get_by_label("Live reasoning medium").is_focused());
    h.key_press(egui::Key::Enter);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("High").is_none() && h.get_by_label("Live reasoning medium").is_focused());
}

#[test]
fn long_suggestions_stay_inside_and_name_their_own_track_in_full() {
    let long = |end: &str| format!("{} {end}", "WIDE MASTER VOCAL DOUBLE WMWM".repeat(2));
    for scale in [1., 1.25, 1.5] {
        for width in [242., 310., 480.] {
            let mut h = harness("", width);
            h.set_pixels_per_point(scale);
            let mut session = Session::new(crate::demo::demo_project());
            let ids: Vec<_> = live_rows::tracks(session.project()).take(4).map(|t| t.id.0).collect();
            for (id, name) in ids.iter().zip([long("left"), long("right"), "Twin".into(), "Twin".into()]) {
                session.execute("track.rename", &json!({"track":id,"name":name})).unwrap();
            }
            h.state_mut().1 = session;
            h.run();
            let labels = [
                format!("−1 dB · {}", long("left")),
                format!("−1 dB · {}", long("right")),
                format!("−1 dB · Twin (ID {})", ids[2]),
                format!("−1 dB · Twin (ID {})", ids[3]),
            ];
            for label in &labels {
                let rect = h.get_by_label(label).rect();
                assert!(rect.left() >= 0. && rect.right() <= width, "{scale} {width} {rect:?}");
            }
            assert!(h.get_by_label("Run with Codex").rect().right() <= width);
            h.state_mut().0.consent = true;
            h.get_by_label(&labels[1]).click();
            h.run();
            let w = &h.state().0;
            assert_eq!(w.level_draft.as_ref().map(|d| (d.0, d.1.clone())), Some((ids[1], long("right"))));
            assert!(!w.consent && w.goal.contains(&format!("track ID {} ", ids[1])));
        }
    }
}

#[test]
fn a_long_entry_is_bounded_named_in_full_and_known_as_the_lists_own() {
    let long = "vendor/a-synthetic-model-with-a-very-long-name-".repeat(6);
    for scale in [1., 1.25, 1.5] {
        for width in [242., 480., 1280.] {
            let items = [format!("{long}one"), format!("{long}two")];
            let names = items.clone();
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_pixels_per_point(scale)
                .with_size((width, 300.))
                .build_ui_state(
                    move |ui, picked: &mut usize| {
                        let items: Vec<_> = items.iter().map(String::as_str).collect();
                        if let Some(index) = picker(ui, ("Model", "x", "x"), 120., "", &items, Some(*picked)) {
                            *picked = index;
                        }
                    },
                    0,
                );
            h.run();
            h.get_by_label("Model x").focus();
            h.run();
            h.key_press(egui::Key::Enter);
            h.run();
            for name in &names {
                let rect = h.get_by_label(name).rect();
                assert!(rect.left() >= 0. && rect.right() <= width, "{scale} {width} {rect:?}");
            }
            assert!(h.get_by_label(&names[0]).is_focused());
            assert!(list_holds(&h.ctx, h.ctx.memory(|m| m.focused()).unwrap()));
            h.key_press(egui::Key::ArrowUp);
            h.run();
            assert!(h.get_by_label(&names[1]).is_focused(), "round to the last");
            h.key_press(egui::Key::Enter);
            h.run();
            assert_eq!(*h.state(), 1);
            assert!(h.get_by_label("Model x").is_focused());
        }
    }
}
