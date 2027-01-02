// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The start screen, the setup guide and the dialogs with a keyboard only. Every step is a key sent
//! to the window; nothing is pressed by its label, and no focus is set by hand.

use super::*;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

const SIZE: (f32, f32) = (1280., 800.);

fn window(mut app: App, size: (f32, f32)) -> Harness<'static, App> {
    app.engineer.studio_enabled = true;
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(size)
        .with_step_dt(0.05)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&h.ctx);
    h.run_steps(4);
    h
}

/// A song open in Arrangement, the first start behind it.
fn song() -> App {
    let mut app = App::new();
    app.settings.studio_guide_seen = true;
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.shown = View::Arrangement;
    app
}

fn key(h: &mut Harness<'_, App>, key: Key) {
    h.key_press(key);
    h.run_steps(3);
}

fn back(h: &mut Harness<'_, App>) {
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run_steps(3);
}

/// The name and role a screen reader says for what has the focus.
fn focus(h: &Harness<'_, App>) -> Option<(String, Role)> {
    let id = h.ctx.memory(|m| m.focused())?;
    let node = h.root().children_recursive().find(|n| n.accesskit_node().is_focused());
    let node = node.unwrap_or_else(|| panic!("the control {id:?} in focus is not told to screen readers"));
    let node = node.accesskit_node();
    let name = node.label().or_else(|| node.value()).unwrap_or_default();
    Some((name, node.role()))
}

fn at(h: &Harness<'_, App>) -> String {
    focus(h).map(|(name, _)| name).unwrap_or_default()
}

/// Tab until the first control comes again: every stop, in order. Each has a name and is a control.
fn walk(h: &mut Harness<'_, App>) -> Vec<String> {
    let mut stops: Vec<String> = Vec::new();
    let mut first = None;
    for _ in 0..80 {
        key(h, Key::Tab);
        let id = h.ctx.memory(|m| m.focused()).expect("Tab finds a control");
        if first == Some(id) {
            return stops;
        }
        first.get_or_insert(id);
        let (name, role) = focus(h).unwrap();
        assert!(
            !name.trim().is_empty(),
            "a nameless {role:?} after {stops:?}: {:?}",
            h.ctx.viewport(|v| v.prev_pass.widgets.get(id).copied())
        );
        assert!(!matches!(role, Role::Label | Role::GenericContainer | Role::Unknown), "{name} is a {role:?}");
        let rect = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)).unwrap().interact_rect;
        assert!(rect.is_positive() && h.ctx.content_rect().intersects(rect), "{name} is out of sight: {rect:?}");
        stops.push(name);
    }
    panic!("Tab does not come round: {stops:?}");
}

/// Tab to the control called `name`.
fn reach(h: &mut Harness<'_, App>, name: &str) {
    for _ in 0..80 {
        if at(h) == name {
            return;
        }
        key(h, Key::Tab);
    }
    panic!("Tab never reaches {name}, last at {}", at(h));
}

fn in_order(stops: &[String], wanted: &[&str]) {
    let mut from = 0;
    for name in wanted {
        let found = stops[from..].iter().position(|stop| stop == name);
        from += found.unwrap_or_else(|| panic!("{name} is not reached in order in {stops:?}")) + 1;
    }
}

fn player(app: &mut App) -> suhina_engine::Renderer {
    let session = app.projects.session_mut(None).unwrap();
    let mut renderer =
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_session::devices())
            .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    renderer
}

fn plays(h: &mut Harness<'_, App>, renderer: &mut suhina_engine::Renderer) -> bool {
    for _ in 0..40 {
        renderer.process(&mut [0.0f32; 1024]);
    }
    h.run_steps(2);
    h.state().session().unwrap().player().unwrap().monitor().running()
}

#[test]
fn the_start_screen_is_gone_through_with_tab_from_its_main_button() {
    for size in [SIZE, (640., 330.)] {
        let mut app = App::new();
        app.set_project_lists(vec!["Songs/Night drive.p1proj".into()], Vec::new());
        let mut h = window(app, size);
        assert!(focus(&h).is_none(), "nothing is marked before a key is used");
        let stops = walk(&mut h);
        assert_eq!(stops[0], "Play the demo song", "the main button is first");
        // In the smallest window the page has no room for the list and the audio card.
        let all = size == SIZE;
        in_order(
            &stops,
            if !all {
                &["Play the demo song", "Start my own song", "Open a project", "Open the setup guide", "File"]
            } else {
                &[
                    "Play the demo song",
                    "Start my own song",
                    "Open a project",
                    "Open the setup guide",
                    "Set up stem splitting",
                    "Recent projects",
                    "Cloud projects",
                    "Search projects",
                    "Open Night drive",
                    "Audio settings",
                    "Open Settings",
                    "File",
                    "Help",
                ]
            },
        );
        // And the same way back.
        back(&mut h);
        assert_eq!(&at(&h), stops.last().unwrap());
    }
}

#[test]
fn enter_and_space_press_the_control_in_focus() {
    for press in [Key::Enter, Key::Space] {
        let mut h = window(App::new(), SIZE);
        reach(&mut h, "Start my own song");
        key(&mut h, press);
        assert!(h.state_mut().take_new_request().is_some(), "{press:?}");
    }
}

/// The ring is drawn around the focus, in a color that stands out in both schemes.
#[test]
fn the_focus_ring_stands_out_in_both_schemes() {
    for name in ["pressure-night", "pressure-night@light"] {
        let mut app = App::new();
        app.settings.theme = name.into();
        let mut h = window(app, SIZE);
        let rings = |h: &Harness<'_, App>, rect: Rect| {
            h.output()
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.stroke.width >= 2. && r.rect.contains_rect(rect) => {
                        (r.rect.width() < rect.width() + 12.).then_some(r.stroke)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for control in ["Play the demo song", "Open a project", "Search projects"] {
            let rect = h.get_by_label(control).rect();
            assert!(rings(&h, rect).is_empty(), "{control} before");
            reach(&mut h, control);
            let drawn = rings(&h, h.get_by_label(control).rect());
            assert_eq!(drawn.len(), 2, "{control} in {name}: {drawn:?}");
            let contrast = theme::text_contrast(drawn[1].color, drawn[0].color);
            assert!(contrast >= 3., "{contrast:.1} in {name}");
        }
    }
}

#[test]
fn the_guide_opens_from_the_start_screen_and_gives_the_focus_back() {
    let mut h = window(App::new(), SIZE);
    reach(&mut h, "Open the setup guide");
    key(&mut h, Key::Enter);
    assert!(h.state().engineer.guide_open());
    assert!(!at(&h).is_empty() && at(&h) != "Open the setup guide", "the focus is in the guide: {}", at(&h));
    let stops = walk(&mut h);
    in_order(
        &[stops.clone(), stops.clone()].concat(),
        &[
            "Step 1 of 3: Music",
            "Step 2 of 3: Stem splitting",
            "Step 3 of 3: Connections",
            "Start my own song",
            "Play the demo song",
            "Set up extras",
            "Close guide",
        ],
    );
    assert!(!stops.iter().any(|s| s == "Open a project" || s == "File"), "only the guide: {stops:?}");
    key(&mut h, Key::Escape);
    assert!(!h.state().engineer.guide_open());
    assert_eq!(at(&h), "Open the setup guide");
}

/// Each page of the guide, in the smallest window too, where most of it is scrolled to.
#[test]
fn every_page_of_the_guide_is_reached_to_its_last_control() {
    for size in [SIZE, (640., 330.)] {
        let mut h = window(song(), size);
        h.state_mut().open_setup_guide();
        h.run_steps(3);
        reach(&mut h, "Step 2 of 3: Stem splitting");
        key(&mut h, Key::Space);
        let stops = walk(&mut h);
        for name in ["Stem splitting · 166 MB", "Read the author's terms ↗", "Use a model file…", separation::DOWNLOAD]
        {
            assert!(stops.iter().any(|s| s == name), "{name} at {size:?}: {stops:?}");
        }
        reach(&mut h, "Stem splitting · 166 MB");
        key(&mut h, Key::Space);
        assert!(walk(&mut h).iter().any(|s| s == "Continue without it"), "Space takes the tick off");
        reach(&mut h, "Step 3 of 3: Connections");
        key(&mut h, Key::Enter);
        let stops = walk(&mut h);
        for name in ["Add an OpenRouter key", "Open Splice samples", "More ways to connect…", "Done"] {
            assert!(stops.iter().any(|s| s == name), "{name} at {size:?}: {stops:?}");
        }
        reach(&mut h, "Add an OpenRouter key");
        key(&mut h, Key::Enter);
        let stops = walk(&mut h);
        in_order(&[stops.clone(), stops].concat(), &["Create a key on OpenRouter ↗", "API key", "Back", "Done"]);
    }
}

/// Beside the editor the guide has the keys only once Tab went into it.
#[test]
fn space_plays_beside_the_guide_presses_inside_it_and_plays_after_it() {
    let mut h = window(song(), SIZE);
    let mut renderer = player(h.state_mut());
    h.state_mut().open_setup_guide();
    h.run_steps(3);
    assert!(focus(&h).is_none());
    key(&mut h, Key::Space);
    assert!(plays(&mut h, &mut renderer), "no control has the focus");
    key(&mut h, Key::Space);
    assert!(!plays(&mut h, &mut renderer));

    reach(&mut h, "Step 2 of 3: Stem splitting");
    assert!(h.state().shown == View::Arrangement, "Tab went through the guide, not to the other view");
    key(&mut h, Key::Space);
    assert!(!plays(&mut h, &mut renderer), "a control of the guide takes Space");
    assert!(h.query_by_label("Stem splitting · 166 MB").is_some());

    key(&mut h, Key::Escape);
    assert!(!h.state().engineer.guide_open() && focus(&h).is_none());
    key(&mut h, Key::Space);
    assert!(plays(&mut h, &mut renderer), "after the guide Space plays again");
    key(&mut h, Key::Tab);
    assert!(h.state().shown == View::Session, "and Tab switches the view");
}

/// The bars over the editor: F6, then Tab. There Enter presses and Space still plays.
#[test]
fn the_bars_over_the_editor_are_reached_from_f6() {
    let mut h = window(song(), SIZE);
    let mut renderer = player(h.state_mut());
    key(&mut h, Key::F6);
    assert_eq!(at(&h), "Editor");
    reach(&mut h, "Setup guide");
    key(&mut h, Key::Space);
    assert!(plays(&mut h, &mut renderer) && !h.state().engineer.guide_open());
    assert_eq!(at(&h), "Setup guide");
    key(&mut h, Key::Enter);
    assert!(h.state().engineer.guide_open() && at(&h) != "Setup guide");
    key(&mut h, Key::Escape);
    assert_eq!(at(&h), "Setup guide", "back where it was");
}

#[test]
fn a_menu_is_opened_gone_through_and_closed_with_the_keys() {
    let mut h = window(App::new(), SIZE);
    reach(&mut h, "Help");
    key(&mut h, Key::Enter);
    let first = at(&h);
    assert!(!first.is_empty() && first != "Help", "the menu has the focus: {first}");
    key(&mut h, Key::ArrowDown);
    assert_ne!(at(&h), first);
    key(&mut h, Key::ArrowUp);
    assert_eq!(at(&h), first);
    key(&mut h, Key::Escape);
    assert_eq!(at(&h), "Help");
    key(&mut h, Key::Enter);
    reach(&mut h, "About Pressure One");
    key(&mut h, Key::Enter);
    assert!(h.state().about_open, "the key that chose it does not answer it");
    key(&mut h, Key::Escape);
    assert!(!h.state().about_open);
    assert_eq!(at(&h), "Help", "back to the menu it came from");
}

/// Opens a dialog, walks it with Tab, closes it with Escape.
fn dialog(open: impl Fn(&mut App), is_open: impl Fn(&App) -> bool, wanted: &[&str]) {
    let mut h = window(song(), SIZE);
    open(h.state_mut());
    h.run_steps(4);
    assert!(is_open(h.state()));
    let stops = walk(&mut h);
    in_order(&[stops.clone(), stops.clone()].concat(), wanted);
    for behind in ["File", "Play", "Setup guide"] {
        assert!(!stops.iter().any(|s| s == behind), "{behind} is behind the dialog: {stops:?}");
    }
    key(&mut h, Key::Escape);
    assert!(!is_open(h.state()), "Escape closes it");
    assert!(focus(&h).is_none(), "nothing had the focus before: {}", at(&h));
    let mut renderer = player(h.state_mut());
    key(&mut h, Key::Space);
    assert!(plays(&mut h, &mut renderer), "the keys are the editor's again");
}

#[test]
fn the_save_dialog_works_from_the_keyboard() {
    dialog(
        |app| app.save_active(true),
        |app| app.save_prompt.is_some(),
        &["Name", "Folder", "Browse for the folder", "Type Pressure One project (.p1proj)", "Cancel saving", "Save"],
    );
}

#[test]
fn the_export_dialog_works_from_the_keyboard() {
    dialog(
        App::open_export,
        |app| app.export_dialog.is_some(),
        &[
            "File to export to",
            "Browse for the file to export to",
            "Normalize",
            "Overwrite",
            "Close Export audio",
            "File to export to",
        ],
    );
    // A list in it: opened, chosen from and closed without closing the dialog.
    let mut h = window(song(), SIZE);
    h.state_mut().open_export();
    h.run_steps(4);
    let list = (0..80).find_map(|_| {
        key(&mut h, Key::Tab);
        focus(&h).filter(|(name, role)| *role == Role::ComboBox && name.starts_with("Format"))
    });
    let (list, _) = list.expect("the format list");
    key(&mut h, Key::Enter);
    assert!(egui::Popup::is_any_open(&h.ctx));
    key(&mut h, Key::Escape);
    assert!(!egui::Popup::is_any_open(&h.ctx) && h.state().export_dialog.is_some(), "only the list closed");
    assert_eq!(at(&h), list);
    key(&mut h, Key::Enter);
    reach(&mut h, "FLAC");
    key(&mut h, Key::Enter);
    assert_eq!(at(&h), "Format FLAC");
    assert!(h.state().export_dialog.as_ref().unwrap().path.ends_with(".flac"));
}

#[test]
fn the_report_dialog_works_from_the_keyboard() {
    dialog(
        App::open_feedback,
        |app| app.feedback.open,
        &["Bug", "Idea", "What happened?", "What did you expect? (optional)", "Reply email (optional)", "Close"],
    );
}

#[test]
fn the_stem_dialog_works_from_the_keyboard() {
    let models = || vec![json!({"id":"band-splitter","installed":true,"usable":true})];
    dialog(
        move |app| app.separation.show_for_test(models()),
        |app| app.separation.open,
        &["HTDemucs weights license (GitHub)", separation::DOWNLOAD, "More options"],
    );
    let mut h = window(song(), SIZE);
    h.state_mut().separation.show_for_test(models());
    h.run_steps(3);
    reach(&mut h, "More options");
    key(&mut h, Key::Space);
    let stops = walk(&mut h);
    for name in ["Local model file path", "Browse…", "Install model", "Refresh"] {
        assert!(stops.iter().any(|s| s == name), "{name}: {stops:?}");
    }
}

/// A short clip shows its name whole, a wide one its gain too.
#[test]
fn a_short_clip_shows_its_name_rather_than_its_gain() {
    let mut app = song();
    let mut wave = vec![0.1f32; 48_000];
    wave[0] = 0.;
    let dir = std::env::temp_dir().join(format!("keyboard-clip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Night Signal mix.wav");
    suhina_test_support::write_wav(&path, 48_000, 1, suhina_test_support::WavFormat::Int16, &wave);
    let session = app.projects.session_mut(None).unwrap();
    let files = json!({"paths":[path],"separate":true,"requireAll":true,"start":0,"warp":"off"});
    session.execute("clip.addFiles", &files).unwrap();
    app.revision += 1;
    let mut h = window(app, (1600., 1400.));
    let gain = "Gain of Night Signal mix on Night Signal mix";
    for (width, shown) in [(60., false), (200., true)] {
        h.state_mut().arrangement.beat_width = width;
        h.run_steps(3);
        assert!(h.query_by_label_contains("Clip Night Signal mix on").is_some());
        assert_eq!(h.query_by_label(gain).is_some(), shown, "at {width} a beat");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_sign_in_window_gives_the_focus_back() {
    let mut h = window(App::new(), SIZE);
    reach(&mut h, "Pressure One account: Sign in");
    let opener = h.ctx.memory(|m| m.focused());
    key(&mut h, Key::Enter);
    assert!(h.state().account.open && at(&h) != "Pressure One account: Sign in");
    let stops = walk(&mut h);
    assert!(!stops.iter().any(|s| s == "File" || s == "Play the demo song"), "{stops:?}");
    key(&mut h, Key::Escape);
    assert!(!h.state().account.open);
    assert!(opener.is_some() && h.ctx.memory(|m| m.focused()) == opener, "{}", at(&h));
}

/// A dialog that puts the keys in a field of its own still gives them back to what opened it.
#[test]
fn a_dialog_with_a_field_gives_the_focus_back_to_its_opener() {
    let mut h = window(song(), SIZE);
    key(&mut h, Key::F6);
    reach(&mut h, "Save to Cloud");
    h.state_mut().open_export();
    h.run_steps(3);
    assert_eq!(at(&h), "File to export to");
    key(&mut h, Key::Escape);
    assert!(h.state().export_dialog.is_none());
    assert_eq!(at(&h), "Save to Cloud");
}

/// The ring as it is drawn: `KEYBOARD_SHOTS=<folder> cargo test … -- --ignored`.
#[test]
#[ignore = "needs a GPU adapter and a folder to write to"]
fn pictures_of_the_focus_ring() {
    let Some(out) = std::env::var_os("KEYBOARD_SHOTS").map(PathBuf::from) else { return };
    std::fs::create_dir_all(&out).unwrap();
    for (name, scheme) in [("pressure-night", "dark"), ("pressure-night@light", "light")] {
        let mut app = App::new();
        app.engineer.studio_enabled = true;
        app.settings.theme = name.into();
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(SIZE)
            .with_pixels_per_point(1.25)
            .wgpu()
            .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
        theme::install(&h.ctx);
        h.run_steps(6);
        let shot = |h: &mut Harness<'_, App>, name: &str| {
            h.run_steps(6);
            h.render().unwrap().save(out.join(format!("focus-{name}-{scheme}.png"))).unwrap();
        };
        reach(&mut h, "Play the demo song");
        shot(&mut h, "start");
        reach(&mut h, "Open the setup guide");
        key(&mut h, Key::Enter);
        reach(&mut h, "Set up extras");
        shot(&mut h, "guide");
    }
}
