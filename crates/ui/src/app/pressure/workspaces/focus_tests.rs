// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::app::App;
use crate::kit::widgets::Action as Command;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

fn worker(focus: bool) -> Value {
    let mut status = json!({"Codex":"Connected","models":{"Codex":["test-main","test-mini"]},"cli_task_options":1,"router_task_options":1});
    if focus {
        status["focus_options"] = json!(1);
    }
    status
}

fn demo() -> App {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.settings.agents = true;
    app.engineer.studio_enabled = true;
    app.engineer.status = Some(worker(true));
    app
}

fn window(app: App, size: (f32, f32)) -> Harness<'static, App> {
    let h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(size)
        .with_max_steps(40)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    h
}

/// The demo's Bass, with an EQ on it, and one of its clips.
fn bass(app: &mut App) -> (u32, usize, u32) {
    let track = live_rows::tracks(app.session().unwrap().project()).find(|t| t.name == "Bass").unwrap().id;
    app.projects.execute("device.add", &json!({"track":track.0,"id":"eq"})).unwrap();
    let project = app.session().unwrap().project();
    let index = project.channel_of_track(track).unwrap().devices.len() - 1;
    let clip = project.arrangement.lanes.iter().find(|l| l.track == Some(track)).unwrap().clips[0].id.0;
    (track.0, index, clip)
}

fn focus(app: &App, params: &Value) -> Focus {
    Focus::from_params(params, app.session().unwrap().project()).unwrap()
}

fn name(app: &App, focus: &Focus) -> Option<String> {
    focus.describe(app.session().unwrap().project())
}

#[test]
fn every_kind_is_named_and_sent_with_its_own_target() {
    let mut app = demo();
    let (track, eq, clip) = bass(&mut app);
    let id = app.session().unwrap().project().channel_of_track(TrackId(track)).unwrap().devices[eq].id.0;
    for (params, label, target) in [
        (json!({"kind":"track","track":track}), "Bass", json!({"kind":"track","track":track})),
        (json!({"kind":"track","track":TrackId::MAIN.0}), "Main", json!({"kind":"track","track":"main"})),
        (
            json!({"kind":"device","track":track,"device":eq}),
            "Bass › EQ",
            json!({"kind":"device","track":track,"device":eq,"device_id":id}),
        ),
        (
            json!({"kind":"time","tracks":[track],"start":8.,"end":16.}),
            "Bass › beats 8–16",
            json!({"kind":"time","tracks":[track],"start":8.,"end":16.}),
        ),
        (
            json!({"kind":"lane","track":track,"param":"volume","start":0.,"end":4.}),
            "Bass › Volume automation, beats 0–4",
            json!({"kind":"lane","track":track,"param":"volume","start":0.,"end":4.}),
        ),
    ] {
        let focus = focus(&app, &params);
        assert_eq!(name(&app, &focus).as_deref(), Some(label));
        let mut sent = focus.payload(label);
        assert_eq!(sent.as_object_mut().unwrap().remove("label"), Some(json!(label)));
        assert_eq!(sent, target);
    }
    let clips = focus(&app, &json!({"kind":"clips","clips":[clip]}));
    assert!(name(&app, &clips).unwrap().starts_with("Bass › "));
    assert_eq!(clips.payload("x")["clips"], json!([clip]));
    let lane = focus(&app, &json!({"kind":"lane","track":track,"device":eq,"param":"unlisted"}));
    assert_eq!(lane.payload("x")["device_id"], id);
    let project = app.session().unwrap().project();
    for wrong in [
        json!({"kind":"track","track":9999}),
        json!({"kind":"device","track":track,"device":99}),
        json!({"kind":"device","track":track,"device":[0,1]}),
        json!({"kind":"clips","clips":[]}),
        json!({"kind":"time","tracks":[track],"start":4.,"end":4.}),
        json!({"kind":"time","tracks":[],"start":0.,"end":4.}),
        json!({"kind":"project"}),
    ] {
        assert!(Focus::from_params(&wrong, project).is_err(), "{wrong}");
    }
}

#[test]
fn a_replaced_device_or_a_deleted_clip_makes_the_focus_stale_until_undo() {
    let mut app = demo();
    let (track, eq, clip) = bass(&mut app);
    let device = focus(&app, &json!({"kind":"device","track":track,"device":eq}));
    let clips = focus(&app, &json!({"kind":"clips","clips":[clip]}));
    app.projects.execute("device.remove", &json!({"track":track,"device":eq})).unwrap();
    app.projects.execute("device.add", &json!({"track":track,"id":"eq"})).unwrap();
    assert_eq!(name(&app, &device), None, "the same kind in the same place is another device");
    app.projects.execute("edit.undo", &json!({})).unwrap();
    app.projects.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(name(&app, &device).as_deref(), Some("Bass › EQ"));
    app.projects.execute("clip.delete", &json!({"clips":[{"clip":clip}]})).unwrap();
    assert_eq!(name(&app, &clips), None);
    app.projects.execute("edit.undo", &json!({})).unwrap();
    assert!(name(&app, &clips).is_some());
}

#[test]
fn the_request_carries_the_focus_and_a_stale_one_is_never_sent() {
    let mut app = demo();
    let (track, eq, _) = bass(&mut app);
    let target = app.studio_target().unwrap();
    app.engineer.check_task_target(Some(target), true);
    app.engineer.workspace.goal = "Cut some mud".into();
    let build = |app: &mut App| {
        let App { engineer, projects, .. } = app;
        engineer.workspace.payload(projects.session_mut(None).unwrap(), target, "Codex", ("key", "request"))
    };
    let (plain, _) = build(&mut app).unwrap();
    assert!(plain.get("focus").is_none());
    let eq_focus = focus(&app, &json!({"kind":"device","track":track,"device":eq}));
    app.engineer.workspace.set_focus(Some(eq_focus));
    let (sent, settings) = build(&mut app).unwrap();
    assert_eq!((&sent["focus"]["kind"], &sent["focus"]["label"]), (&json!("device"), &json!("Bass › EQ")));
    assert_eq!((&sent["request"], &sent["consent"]), (&json!("Cut some mud"), &json!(true)));
    assert!(settings.ends_with(" · Focus Bass › EQ"));
    app.projects.execute("device.remove", &json!({"track":track,"device":eq})).unwrap();
    assert_eq!(build(&mut app).unwrap_err(), "The focus changed. Pick it again.");
}

#[test]
fn picking_a_focus_opens_the_prompt_beside_the_project_without_an_approval() {
    let mut app = demo();
    let (track, ..) = bass(&mut app);
    let mut h = window(app, (1280., 800.));
    h.run_steps(4);
    h.state_mut().engineer.workspace.consent = true;
    h.state_mut().run(&Command::new(COMMAND, json!({"kind":"track","track":track})));
    h.run_steps(6);
    assert!(visible(&h.ctx) && !h.state().engineer.full(), "the project stays in view");
    assert!(!h.state().engineer.workspace.consent);
    h.get_by_label("Focus: Bass");
    h.get_by_label("Can change: level, pan, mute, solo, name, devices, clips on or off");
    assert!(h.get_by_label("Live edit request").is_focused());
    h.state_mut().engineer.workspace.goal = "Lower it".into();
    h.state_mut().engineer.workspace.consent = true;
    h.run_steps(3);
    assert!(!h.get_by_label("Run with Codex").accesskit_node().is_disabled());

    // An older worker would run on the whole project, so it gets nothing.
    h.state_mut().engineer.status = Some(worker(false));
    h.run_steps(3);
    assert!(h.get_by_label("Run with Codex").accesskit_node().is_disabled());
    h.get_by_label("Update pressure-runtime to send a focus, or remove it");
    h.state_mut().engineer.status = Some(worker(true));

    // Deleting the track leaves a focus that names nothing.
    h.state_mut().projects.execute("track.delete", &json!({"tracks":[track]})).unwrap();
    h.run_steps(3);
    assert!(h.get_by_label("Run with Codex").accesskit_node().is_disabled());
    assert!(!h.state().engineer.workspace.consent);
    assert!(h.query_all_by_label("Focus is gone").next().is_some());
    h.get_by_label("Remove focus").click();
    h.run_steps(4);
    assert!(h.state().engineer.workspace.focus.is_none());
    assert_eq!(h.state().engineer.workspace.goal, "Lower it", "the request stays");
    h.get_by_label("Review").click();
    h.run_steps(4);
    assert!(h.query_by_label("Live edit request").is_none());
    h.get_by_label("Arrangement versions");
}

#[test]
fn the_selection_list_works_from_the_keyboard_beside_the_project_and_in_agents() {
    for full in [false, true] {
        let mut app = demo();
        let (track, eq, _) = bass(&mut app);
        app.arrangement.selected_tracks = vec![TrackId(track)];
        app.selected_device = crate::detail::detail_view::DeviceAt::parse(&json!(eq)).map(|at| (TrackId(track), at));
        app.engineer.workspace.beside = true;
        if full {
            app.engineer.workspace.view = View::Agents;
        }
        let mut h = window(app, (1280., 800.));
        if !full {
            toggle(&h.ctx);
        }
        h.run_steps(6);
        let press = |h: &mut Harness<'static, App>, key| {
            h.key_press(key);
            h.run_steps(4);
        };
        const BUTTON: &str = "Focus on selection";
        const DEVICE: &str = "Bass › EQ";
        // The track's own name is on other controls too, so the item is the one that has the keys.
        let on_track = |h: &Harness<'static, App>| h.query_all_by_label("Bass").any(|n| n.is_focused());
        let button = h.get_by_label(BUTTON);
        assert!(!button.accesskit_node().is_disabled());
        button.focus();
        h.run_steps(3);
        press(&mut h, egui::Key::Enter);
        assert!(h.get_by_label(DEVICE).is_focused(), "{full}: the first part");
        press(&mut h, egui::Key::ArrowDown);
        assert!(on_track(&h), "{full}: down");
        press(&mut h, egui::Key::ArrowDown);
        assert!(h.get_by_label(DEVICE).is_focused(), "{full}: round, not to a control behind the list");
        press(&mut h, egui::Key::ArrowUp);
        assert!(on_track(&h), "{full}: up, round");
        press(&mut h, egui::Key::Home);
        assert!(h.get_by_label(DEVICE).is_focused(), "{full}: home");
        press(&mut h, egui::Key::End);
        assert!(on_track(&h), "{full}: end");

        press(&mut h, egui::Key::Escape);
        assert!(h.query_by_label(DEVICE).is_none(), "{full}: closed");
        assert!(h.get_by_label(BUTTON).is_focused(), "{full}: back on the button");
        assert!(h.state().engineer.workspace.focus.is_none() && h.state().engineer.full() == full);

        h.state_mut().engineer.workspace.consent = true;
        press(&mut h, egui::Key::Enter);
        assert!(h.get_by_label(DEVICE).is_focused(), "{full}: opens again on the first part");
        press(&mut h, egui::Key::Enter);
        let w = &h.state().engineer.workspace;
        assert!(matches!(w.focus, Some(Focus::Device { index, .. }) if index == eq), "{full}");
        assert!(!w.consent, "{full}: a new focus needs a new approval");
        h.get_by_label("Can change: its parameters, on or off");
        assert!(h.get_by_label("Live edit request").is_focused(), "{full}: ready to type");
    }
}

/// A list wider than the panel it opened from still belongs to it: its keys are not the project's.
#[test]
fn a_long_name_keeps_the_keys_of_the_selection_list_at_every_width() {
    let long = "WIDE MASTER VOCAL DOUBLE ".repeat(8);
    let long = long.trim();
    for width in [480., 640., 800., 1280.] {
        let mut app = demo();
        let (track, eq, _) = bass(&mut app);
        app.projects.execute("track.rename", &json!({"track":track,"name":long})).unwrap();
        app.shown = crate::app::View::Arrangement;
        app.arrangement.selected_tracks = vec![TrackId(track)];
        app.arrangement.track_focus = true;
        app.selected_device = crate::detail::detail_view::DeviceAt::parse(&json!(eq)).map(|at| (TrackId(track), at));
        app.engineer.workspace.beside = true;
        let tracks = app.session().unwrap().project().tracks.len();
        let mut h = window(app, (width, 800.));
        toggle(&h.ctx);
        h.run_steps(6);
        let press = |h: &mut Harness<'static, App>, key| {
            h.key_press(key);
            h.run_steps(4);
        };
        let device = format!("{long} › EQ");
        h.get_by_label("Focus on selection").focus();
        h.run_steps(3);
        press(&mut h, egui::Key::Enter);
        // Every key here would act on the project: Delete takes the selected track away.
        let on = |h: &Harness<'static, App>, label: &str| h.query_all_by_label(label).any(|n| n.is_focused());
        let edits = h.state().session().unwrap().change_count();
        assert!(on(&h, &device), "{width}: the list has the keys");
        let rect = h.get_by_label(&device).rect();
        assert!(rect.left() >= 0. && rect.right() <= width, "{width}: {rect:?}");
        for (key, label) in [
            (egui::Key::Delete, device.as_str()),
            (egui::Key::ArrowDown, long),
            (egui::Key::Delete, long),
            (egui::Key::ArrowDown, device.as_str()),
            (egui::Key::End, long),
            (egui::Key::Home, device.as_str()),
        ] {
            press(&mut h, key);
            assert!(on(&h, label), "{width}: {key:?} stays in the list");
        }
        press(&mut h, egui::Key::Escape);
        assert!(h.get_by_label("Focus on selection").is_focused(), "{width}: back on the button");
        press(&mut h, egui::Key::Delete);
        press(&mut h, egui::Key::Enter);
        press(&mut h, egui::Key::Enter);
        assert!(matches!(h.state().engineer.workspace.focus, Some(Focus::Device { .. })), "{width}");
        assert!(h.get_by_label("Live edit request").is_focused(), "{width}: ready to type");
        let session = h.state().session().unwrap();
        assert_eq!((session.change_count(), session.project().tracks.len()), (edits, tracks), "{width}: untouched");

        // With the panel closed the same key is the project's again.
        toggle(&h.ctx);
        h.run_steps(4);
        press(&mut h, egui::Key::Delete);
        assert_eq!(h.state().session().unwrap().project().tracks.len(), tracks - 1, "{width}");
    }
}

/// The pickers beside the project are lists of the panel too. Past the last entry the arrows went
/// to the project behind, where the next Delete took the selected track away.
#[test]
fn the_pickers_keep_their_keys_from_the_project_at_every_width_and_scale() {
    for scale in [1., 1.25, 1.5] {
        for width in [380., 640., 1280.] {
            let mut app = demo();
            let (track, ..) = bass(&mut app);
            app.shown = crate::app::View::Arrangement;
            app.arrangement.selected_tracks = vec![TrackId(track)];
            app.arrangement.track_focus = true;
            app.engineer.workspace.beside = true;
            let mut h = window(app, (width, 800.));
            h.set_pixels_per_point(scale);
            toggle(&h.ctx);
            h.run_steps(6);
            let press = |h: &mut Harness<'static, App>, key| {
                h.key_press(key);
                h.run_steps(3);
            };
            let project = |h: &Harness<'static, App>| {
                let session = h.state().session().unwrap();
                (session.change_count(), session.project().tracks.len())
            };
            let before = project(&h);
            for (field, entries) in [
                ("Provider Codex", &["Codex", "Claude Code", "OpenRouter", "T3 Code"][..]),
                ("Live model CLI default", &["CLI default", "test-main", "test-mini", "Custom…"]),
                ("Live reasoning low", &["Low", "Medium", "High"]),
            ] {
                h.get_by_label(field).focus();
                h.run_steps(3);
                press(&mut h, egui::Key::Enter);
                // Once round, back to the first.
                for entry in entries.iter().chain(&entries[..1]) {
                    let on = h.query_all_by_label(entry).any(|n| n.is_focused());
                    assert!(on, "{scale} {width} {field}: {entry}");
                    press(&mut h, egui::Key::Delete);
                    press(&mut h, egui::Key::ArrowDown);
                }
                press(&mut h, egui::Key::Escape);
                assert!(h.get_by_label(field).is_focused(), "{scale} {width} {field}: back on the field");
                press(&mut h, egui::Key::Delete);
                assert_eq!(project(&h), before, "{scale} {width} {field}: the project is untouched");
            }
        }
    }
}

#[test]
fn a_mouse_pick_from_the_selection_list_still_works() {
    let mut app = demo();
    let (track, ..) = bass(&mut app);
    app.arrangement.selected_tracks = vec![TrackId(track)];
    app.engineer.workspace.view = View::Agents;
    let mut h = window(app, (1280., 800.));
    h.run_steps(6);
    let names = h.query_all_by_label("Bass").count();
    h.get_by_label("Focus on selection").click();
    h.run_steps(4);
    let items: Vec<_> = h.query_all_by_label("Bass").collect();
    assert_eq!(items.len(), names + 1);
    assert!(items.iter().all(|n| !n.is_focused()), "the pointer does not move the keys");
    let button = h.get_by_label("Focus on selection").rect();
    let near = |n: &egui_kittest::Node<'_>| n.rect().center().distance(button.center());
    items.iter().min_by(|a, b| near(a).total_cmp(&near(b))).unwrap().click();
    h.run_steps(5);
    assert_eq!(h.state().engineer.workspace.focus, Some(Focus::Track(track)));
}

#[test]
fn threads_and_projects_keep_their_own_focus() {
    let mut e = Engineer::default();
    e.check_task_target(Some((1, 10)), true);
    e.workspace.set_focus(Some(Focus::Track(3)));
    e.new_thread();
    assert_eq!(e.workspace.focus, None);
    e.workspace.set_focus(Some(Focus::Track(4)));
    e.check_task_target(Some((2, 20)), true);
    assert_eq!(e.workspace.focus, None, "another project never takes it over");
    e.check_task_target(Some((1, 10)), true);
    assert_eq!(e.workspace.focus, Some(Focus::Track(4)));
    e.open_thread(0);
    assert_eq!(e.workspace.focus, Some(Focus::Track(3)));
}

#[test]
fn the_focused_composer_fits_a_narrow_panel() {
    let mut app = demo();
    let (track, eq, _) = bass(&mut app);
    let eq_focus = focus(&app, &json!({"kind":"device","track":track,"device":eq}));
    app.engineer.workspace.set_focus(Some(eq_focus));
    app.engineer.workspace.goal = "Cut some mud".into();
    app.engineer.workspace.access = true;
    for width in [242., 310.] {
        let mut h = Harness::builder().allow_missing_glyphs().with_size((width, 640.)).build_ui_state(
            |ui, app: &mut App| {
                let App { engineer, projects, .. } = app;
                engineer.agent_column(ui, projects.session_mut(None).unwrap(), Some(1));
            },
            std::mem::replace(&mut app, demo()),
        );
        h.run_steps(5);
        for label in ["Focus: Bass › EQ", "Remove focus", "Focus on selection", "Clear draft", "Run with Codex"] {
            let rect = h.get_by_label(label).rect();
            assert!(rect.is_positive() && rect.left() >= 0. && rect.right() <= width, "{width} {label} {rect:?}");
        }
        app = std::mem::replace(h.state_mut(), demo());
    }
}

#[test]
fn the_real_menus_focus_a_track_a_clip_a_lane_and_a_device() {
    let mut app = demo();
    let (track, eq, _) = bass(&mut app);
    app.shown = crate::app::View::Arrangement;
    app.detail_open = true;
    let mut h = window(app, (1440., 900.));
    h.run_steps(6);
    let mut pick = |part: &str| {
        // Each menu is opened with the panel closed, on the whole width of the project.
        if visible(&h.ctx) {
            toggle(&h.ctx);
            h.run_steps(4);
        }
        h.state_mut().engineer.workspace.set_focus(None);
        // On a device its header, since the panel's own controls have other menus.
        let rect = h.get_by_label(part).rect();
        let at = if part.starts_with("Device") { rect.left_top() + egui::vec2(90., 8.) } else { rect.center() };
        h.hover_at(at);
        h.run_steps(2);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run_steps(5);
        h.get_by_label(ENTRY).click();
        h.run_steps(5);
        assert!(visible(&h.ctx), "{part}");
        let picked = h.state().engineer.workspace.focus.clone();
        if part == "Track Bass" {
            // The track's devices and its lanes come into view for the next menus.
            toggle(&h.ctx);
            h.run_steps(3);
            h.get_by_label("Track Bass").click();
            h.run_steps(3);
            h.get_by_label("Show automation of Bass").click();
            h.run_steps(5);
        }
        picked
    };
    assert_eq!(pick("Track Bass"), Some(Focus::Track(track)));
    assert_eq!(
        pick("Volume automation on Bass"),
        Some(Focus::Lane { track, device: None, param: "volume".into(), range: None })
    );
    assert!(matches!(pick("Clip Beat A on Drums at bar 1"), Some(Focus::Clips(clips)) if clips.len() == 1));
    assert!(matches!(pick("Device EQ"), Some(Focus::Device { track: t, index, .. }) if (t, index) == (track, eq)));
}

/// The worker edits points by id and reads them back from `automation.list`, and sets any
/// parameter of a focused built-in device inside the limits `track.devices` gives.
#[test]
fn the_session_answers_in_the_shapes_the_worker_checks() {
    let mut app = demo();
    let (track, eq, _) = bass(&mut app);
    let mut run = |id: &str, params: Value| app.projects.execute(id, &params).unwrap();
    let at = |beat: f64, value: f64| json!({"track":track,"param":"volume","beat":beat,"value":value});
    let first = run("automation.addPoint", at(0., -6.))["id"].clone();
    run("automation.addPoint", at(8., -9.));
    let list = run("automation.list", json!({"track":track}));
    let points = list["mixer"][0]["points"].as_array().unwrap().clone();
    assert_eq!((points.len(), &points[0]["id"]), (2, &first));
    assert!((points[1]["value"].as_f64().unwrap() + 9.).abs() <= 0.0051 && points[1]["beat"] == 8.);
    run("automation.movePoint", json!({"track":track,"param":"volume","point":{"id":first},"value":-3.}));
    let moved = run("automation.list", json!({"track":track}))["mixer"][0]["points"].clone();
    assert!((moved[0]["value"].as_f64().unwrap() + 3.).abs() <= 0.0051);
    assert_eq!(moved[1], points[1], "the other point is untouched");
    run("automation.deletePoint", json!({"track":track,"param":"volume","point":{"id":first}}));
    assert_eq!(run("automation.list", json!({"track":track}))["mixer"][0]["points"], json!([points[1]]));
    run("edit.undo", json!({}));
    assert_eq!(run("automation.list", json!({"track":track}))["mixer"][0]["points"], moved);
    let devices = run("track.devices", json!({"track":track}));
    let device = devices.as_array().unwrap().iter().find(|d| d["index"] == eq).unwrap();
    assert!(device["kind"] == "builtin" && device["device_id"].is_u64());
    assert!(device["params"].as_array().unwrap().iter().all(|p| p["min"].is_number() && p["max"].is_number()));
}

#[test]
fn workspace_switches_follow_the_view_switch_setting() {
    for icons in [true, false] {
        let mut app = demo();
        app.settings.view.view_icons = icons;
        let mut h = window(app, (1280., 800.));
        h.run_steps(4);
        for page in ["Generation", "Mastering", "Agents"] {
            let rect = h.get_by_label(page).rect();
            assert_eq!(rect.width() == 34., icons, "{page} {rect:?}");
            h.get_by_label(page).click();
            h.run_steps(4);
        }
        assert!(h.state().engineer.full());
    }
}

/// Pictures of the prompt beside the demo project, focused on a device. Nothing is sent.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn draws_the_prompt_beside_the_project() {
    let mut app = demo();
    let (track, eq, _) = bass(&mut app);
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280., 800.))
        .with_pixels_per_point(1.25)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    h.run_steps(6);
    h.state_mut().run(&Command::new(COMMAND, json!({"kind":"device","track":track,"device":eq})));
    h.state_mut().engineer.workspace.goal = "Cut some mud around 250 Hz.".into();
    h.run_steps(10);
    h.render().unwrap().save("../../target/agent-focus-1280.png").unwrap();
}
