// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Splice panel on made-up folders. No test starts an app, opens a page or reads a real library.
use super::super::find::Found;
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::fs;
use suhina_plugins::scan::PluginInfo;
use suhina_session::{Session, blank_project};
use suhina_test_support::{WavFormat, write_wav};

pub(in super::super) struct Temp(pub PathBuf);

impl Temp {
    pub(in super::super) fn new() -> Self {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).unwrap();
        let dir = std::env::temp_dir().join(format!("splice-panel-{:032x}", u128::from_le_bytes(bytes)));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(in super::super) fn file(&self, below: &str) -> PathBuf {
        let path = self.0.join(below);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, []).unwrap();
        path
    }

    fn samples(&self, below: &str) -> PathBuf {
        let root = self.0.join(below);
        fs::create_dir_all(root.join("Dust Pack/Loops")).unwrap();
        let wave: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.2).collect();
        write_wav(&root.join("Dust Pack/Loops/amber_loop_120.wav"), 48_000, 1, WavFormat::Int16, &wave);
        write_wav(&root.join("Dust Pack/kick.wav"), 48_000, 1, WavFormat::Int16, &wave);
        root
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn window(temp: &Temp, width: u32, found: Found) -> Harness<'static, App> {
    let _ = fs::remove_dir_all(temp.0.join("settings"));
    let mut app = App::new();
    app.engineer.studio_enabled = true;
    app.set_session(Session::new(blank_project()), &[]);
    app.set_file_library(suhina_library::Library::new(Some(temp.0.join("settings"))));
    app.settings.browser_open = true;
    app.settings.browser_width = width;
    app.settings.preview_autoplay = false;
    app.browser.place = Some(Place::Studio("splice"));
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280., 860.))
        .with_step_dt(0.05)
        .with_max_steps(40)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    // The library worker is another process: this window lists no takes.
    h.step();
    h.state_mut().engineer.studio.library.panel = Some(Panel { found: Some(found), ..Panel::default() });
    h.step();
    h.step();
    h
}

fn press(h: &mut Harness<'_, App>, label: &str) {
    h.get_by_label(label).click();
    for _ in 0..4 {
        h.step();
    }
}

fn info(name: &str, vendor: &str, feature: &str) -> PluginInfo {
    PluginInfo {
        path: format!("{name}.vst3").into(),
        id: "00112233445566778899AABBCCDDEEFF".into(),
        name: name.into(),
        vendor: vendor.into(),
        version: "1".into(),
        features: vec![feature.into()],
        replaces: Vec::new(),
        ara: false,
    }
}

#[test]
fn a_chosen_folder_stays_while_it_can_be_read() {
    let folder = |path: &str, state, content| FolderStatus { path: path.into(), state, content, files: 0, note: None };
    let (mine, found) = (PathBuf::from("Drive/Packs"), PathBuf::from("Splice/Samples"));
    let ready = [folder("Drive", FolderState::Idle, FolderContent::Samples)];
    assert_eq!(library(&ready, Some(&mine), Some(&found)), Some(mine.clone()));
    let away = [folder("Drive", FolderState::Missing, FolderContent::Samples)];
    assert_eq!(library(&away, Some(&mine), Some(&found)), Some(found.clone()));
    assert_eq!(library(&away, Some(&mine), None), Some(mine.clone()), "named, to be reconnected");
    let presets = [folder("Drive", FolderState::Idle, FolderContent::Presets)];
    assert_eq!(library(&presets, Some(&mine), Some(&found)), Some(found), "a presets folder lists no samples");
    assert_eq!(library(&[], None, None), None);
}
#[test]
fn only_splice_plugins_are_offered() {
    let all = [
        info("Splice INSTRUMENT", "Splice", "Instrument"),
        info("Splice Bridge", "Distributed Creation", "Fx"),
        info("SpliceBridge", "Distributed Creation", "Fx"),
        info("Splicer", "Someone", "Fx"),
    ];
    let items = plugins(all.iter());
    let kinds: Vec<_> = items.iter().map(|i| (i.name.as_str(), i.kind)).collect();
    assert_eq!(
        kinds,
        [
            ("Splice Bridge", ItemKind::Effect),
            ("Splice INSTRUMENT", ItemKind::Instrument),
            ("SpliceBridge", ItemKind::Effect)
        ]
    );
    assert!(items.iter().all(|i| i.plugin && i.key.starts_with("plugin:")));
}

#[test]
fn an_app_that_cannot_start_says_so() {
    let mut panel = Panel { found: Some(Found::default()), ..Panel::default() };
    let (tx, rx) = mpsc::channel();
    panel.starting = Some(("Splice", rx));
    panel.poll();
    assert!(panel.starting.is_some(), "still starting");
    tx.send(Err(std::io::ErrorKind::NotFound.into())).unwrap();
    panel.poll();
    assert!(panel.starting.is_none());
    assert!(panel.message.starts_with("Could not start Splice: "), "{}", panel.message);
}

#[test]
fn the_splice_place_lists_the_samples_once_and_opens_on_them_from_then_on() {
    let temp = Temp::new();
    let root = temp.samples("Splice/Samples");
    let found = || Found { samples: Some(root.clone()), ..Found::default() };
    let mut h = window(&temp, 420, found());
    assert!(h.state_mut().projects.file_library_mut().folders().is_empty(), "nothing is listed unasked");
    press(&mut h, "Add samples to Browser");
    let app = h.state_mut();
    assert_eq!(app.browser.place, Some(Place::Folder(root.clone())));
    assert_eq!(app.settings.splice_folder, root.display().to_string());
    let folders = app.projects.file_library_mut().folders();
    assert_eq!(folders.len(), 1);
    assert_eq!((&folders[0].path, folders[0].content, folders[0].files), (&root, FolderContent::Samples, 2));
    h.get_by_label("Choose folder…");
    assert!(h.query_by_label("Add samples to Browser").is_none());

    let app = h.state_mut();
    app.browser.search = "amber".into();
    app.browser.refresh_rows(&mut app.projects).unwrap();
    let rows = app.browser.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].item.path(), Some(root.join("Dust Pack/Loops/amber_loop_120.wav")));
    app.browser.search.clear();
    h.step();

    // Away and back by the sidebar: the samples, with no question asked again.
    press(&mut h, "Place Takes");
    assert!(!h.state().engineer.studio.library.panel.is_some());
    h.get_by_label("Place Splice").click();
    h.step();
    h.state_mut().engineer.studio.library.panel = Some(Panel { found: Some(found()), ..Panel::default() });
    for _ in 0..4 {
        h.step();
    }
    let app = h.state_mut();
    assert_eq!(app.browser.place, Some(Place::Folder(root)));
    assert_eq!(app.projects.file_library_mut().folders().len(), 1);
    assert!(!app.session().unwrap().has_unsaved_changes());
}

fn pointer(h: &mut Harness<'_, App>, at: egui::Pos2, pressed: Option<bool>) {
    h.event(egui::Event::PointerMoved(at));
    if let Some(pressed) = pressed {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.step();
}

#[test]
fn a_browsed_sample_decodes_for_preview_without_editing_the_project() {
    let temp = Temp::new();
    let root = temp.samples("Splice/Samples");
    let mut h = window(&temp, 420, Found { samples: Some(root.clone()), ..Found::default() });
    press(&mut h, "Add samples to Browser");
    let app = h.state_mut();
    app.browser.search = "amber".into();
    app.browser.refresh_rows(&mut app.projects).unwrap();
    let path = app.browser.rows()[0].item.path().unwrap();
    let original = fs::read(&path).unwrap();
    crate::browser::browser_view::preview_sample(&mut app.browser, &mut app.projects, path.clone(), 0.025);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let (decoded, offset, _audio) = loop {
        app.browser.poll();
        if let Some(ready) = app.browser.take_ready_preview() {
            break ready;
        }
        assert!(app.browser.preview_pending() && std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(decoded, root.join("Dust Pack/Loops/amber_loop_120.wav"));
    assert_eq!(offset, 0.025);
    assert_eq!(fs::read(path).unwrap(), original);
    assert!(!app.session().unwrap().has_unsaved_changes());
}

#[test]
fn a_splice_sample_drags_into_the_project_as_a_clip() {
    let temp = Temp::new();
    let root = temp.samples("Splice/Samples");
    let mut h = window(&temp, 420, Found { samples: Some(root.clone()), ..Found::default() });
    press(&mut h, "Add samples to Browser");
    h.state_mut().browser.search = "amber".into();
    h.step();
    h.step();
    let clips = |h: &Harness<'_, App>| {
        let project = h.state().session().unwrap().project();
        project.launcher.columns.iter().flat_map(|c| &c.slots).filter(|s| s.clip.is_some()).count()
    };
    assert_eq!(clips(&h), 0);
    let from = h.get_by_label("Browser amber_loop_120.wav").rect().center();
    // The first slot of the first audio track.
    let to = h.get_by_label("Track 3 Audio").rect().center() + egui::vec2(0., 26.);
    pointer(&mut h, from, None);
    pointer(&mut h, from, Some(true));
    pointer(&mut h, from + egui::vec2(12., 4.), None);
    assert!(h.state().browser.drag.is_some());
    pointer(&mut h, to, None);
    pointer(&mut h, to, Some(false));
    h.state_mut().finish_drop();
    h.step();
    assert_eq!(clips(&h), 1);
    assert!(root.join("Dust Pack/Loops/amber_loop_120.wav").is_file(), "the download stays where it was");
}

/// From the panel to the Arrangement's timeline: a clip where it was dropped, taken back in one undo.
#[test]
fn a_splice_sample_drags_onto_the_timeline_and_undo_takes_it_off() {
    let temp = Temp::new();
    let root = temp.samples("Splice/Samples");
    let mut h = window(&temp, 420, Found { samples: Some(root.clone()), ..Found::default() });
    press(&mut h, "Add samples to Browser");
    h.state_mut().shown = crate::app::View::Arrangement;
    h.state_mut().browser.search = "amber".into();
    for _ in 0..4 {
        h.step();
    }
    let clips = |h: &Harness<'_, App>| {
        let project = h.state().session().unwrap().project();
        project.arrangement.lanes.iter().map(|l| l.clips.len()).sum::<usize>()
    };
    assert_eq!(clips(&h), 0);
    let from = h.get_by_label("Browser amber_loop_120.wav").rect().center();
    let ruler = h.get_by_label("Ruler").rect();
    let lane = h.get_by_label("Track 3 Audio").rect();
    let to = egui::pos2(ruler.left() + 60., lane.center().y);
    pointer(&mut h, from, None);
    pointer(&mut h, from, Some(true));
    pointer(&mut h, from + egui::vec2(12., 4.), None);
    pointer(&mut h, to, None);
    pointer(&mut h, to, Some(false));
    h.state_mut().finish_drop();
    h.step();
    assert_eq!(clips(&h), 1);
    let played = h.state().session().unwrap().project().contents.len();
    assert!(played >= 1);
    h.state_mut().run(&crate::kit::widgets::Action::new("edit.undo", json!({})));
    h.step();
    assert_eq!(clips(&h), 0);
    assert!(root.join("Dust Pack/Loops/amber_loop_120.wav").is_file(), "the download stays where it was");
}

#[test]
fn an_empty_folder_says_so_before_and_after_it_is_listed() {
    let temp = Temp::new();
    let empty = temp.0.join("Splice/Samples");
    fs::create_dir_all(&empty).unwrap();
    let words = "No samples in this folder yet. Download one in Splice, or choose another folder.";
    let mut h = window(&temp, 420, Found { samples: Some(empty.clone()), empty: true, ..Found::default() });
    h.get_by_label(words);
    press(&mut h, "Add samples to Browser");
    assert_eq!(h.state().browser.place, Some(Place::Folder(empty)));
    h.get_by_label(words);
    h.get_by_label("Choose folder…");
}

#[test]
fn a_listed_folder_that_moved_away_is_not_offered_to_browse() {
    let temp = Temp::new();
    let root = temp.samples("Splice/Samples");
    let mut h = window(&temp, 420, Found { samples: Some(root.clone()), ..Found::default() });
    press(&mut h, "Add samples to Browser");
    fs::rename(&root, temp.0.join("Splice/Elsewhere")).unwrap();
    h.state_mut().projects.execute("library.refresh", &json!({})).unwrap();
    h.state_mut().browser.place = Some(Place::Studio("splice"));
    h.state_mut().engineer.studio.library.panel = Some(Panel { found: Some(Found::default()), ..Panel::default() });
    for _ in 0..4 {
        h.step();
    }
    h.get_by_label("This folder is not available. Reconnect its drive or choose another.");
    assert!(h.query_by_label("Browse samples").is_none() && h.query_by_label("Add samples to Browser").is_none());
    h.get_by_label("Choose folder…");
}

#[test]
fn choosing_a_folder_opens_and_remembers_it_and_closing_the_dialog_changes_nothing() {
    let temp = Temp::new();
    let mine = temp.samples("Elsewhere");
    let mut h = window(&temp, 420, Found::default());
    press(&mut h, "Choose folder…");
    let asked = h.state_mut().take_pick_request().unwrap();
    assert_eq!(asked.field, PickField::BrowserFolder);
    h.step();
    let app = h.state_mut();
    assert!(app.projects.file_library_mut().folders().is_empty());
    assert_eq!(app.browser.studio_source(), Some("splice"));
    assert_eq!(app.browser.new_folder_content, FolderContent::All, "a later + Add folder keeps its default");

    press(&mut h, "Choose folder…");
    let asked = h.state_mut().take_pick_request().unwrap();
    h.state_mut().set_picked(asked.field, mine.clone());
    h.step();
    let app = h.state_mut();
    assert_eq!(app.settings.splice_folder, mine.display().to_string());
    assert!(app.settings_changed);
    assert_eq!(app.browser.place, Some(Place::Folder(mine)));
    assert_eq!(app.projects.file_library_mut().folders()[0].content, FolderContent::Samples);
}

#[test]
fn opening_an_indexed_fallback_keeps_the_preferred_folder_for_reconnection() {
    let temp = Temp::new();
    let fallback = temp.samples("Splice/Samples");
    let preferred = temp.0.join("Offline").display().to_string();
    let mut h = window(&temp, 420, Found { samples: Some(fallback.clone()), ..Found::default() });
    let app = h.state_mut();
    app.settings.splice_folder = preferred.clone();
    app.projects
        .execute("library.addFolder", &json!({"folder": fallback, "content": FolderContent::Samples.name()}))
        .unwrap();
    h.step();
    h.step();
    assert_eq!(h.state().browser.place, Some(Place::Folder(fallback)));
    assert_eq!(h.state().settings.splice_folder, preferred);
}

#[test]
fn a_folder_that_is_gone_is_reported_and_the_panel_stays() {
    let temp = Temp::new();
    let gone = temp.0.join("Splice/Samples");
    let mut h = window(&temp, 420, Found { samples: Some(gone), ..Found::default() });
    press(&mut h, "Add samples to Browser");
    let panel = h.state().engineer.studio.library.panel.as_ref().unwrap();
    assert!(panel.message.contains("is not a folder"), "{}", panel.message);
    assert!(h.state().settings.splice_folder.is_empty());
    assert_eq!(h.state().browser.studio_source(), Some("splice"));
}

fn everything(temp: &Temp) -> Found {
    let exe = temp.file("app.exe");
    Found {
        samples: Some(temp.samples("Splice/Samples")),
        empty: false,
        missing: None,
        exports: Some(temp.0.clone()),
        apps: [Some(exe.clone()), Some(exe)],
        instrument: true,
        bridge: false,
    }
}

#[test]
fn a_narrow_browser_keeps_every_action_reachable_by_name() {
    let temp = Temp::new();
    let h = window(&temp, 224, everything(&temp));
    for label in [
        "Add samples to Browser",
        "Create exports",
        "Choose folder…",
        "Open Splice",
        "Open Splice Create",
        "Scan for Splice plug-ins",
        "What to install",
    ] {
        assert!(h.get_by_label(label).rect().right() <= 224. + 24., "{label}");
    }
}

/// What is installed here, read only: `cargo test … -- --ignored --nocapture installed_splice`.
#[test]
#[ignore = "reads this computer's own installation"]
fn installed_splice() {
    let found = super::super::find::find(&super::super::find::Roots::system());
    println!(
        "samples {} missing {} exports {} apps {:?} instrument {} bridge {}",
        found.samples.is_some(),
        found.missing.is_some(),
        found.exports.is_some(),
        found.apps.each_ref().map(Option::is_some),
        found.instrument,
        found.bridge
    );
}

/// Pictures for a person to look at: `SPLICE_SHOTS=<folder> cargo test … -- --ignored`.
#[test]
#[ignore = "writes pictures for a visual check"]
fn pictures_of_the_panel() {
    let Some(out) = std::env::var_os("SPLICE_SHOTS").map(PathBuf::from) else { return };
    let temp = Temp::new();
    for width in [224, 420] {
        let mut h = window(&temp, width, everything(&temp));
        let save = |h: &mut Harness<'_, App>, name: &str| {
            h.render().unwrap().save(out.join(format!("{name}-{width}.png"))).unwrap();
        };
        save(&mut h, "found");
        press(&mut h, "Add samples to Browser");
        save(&mut h, "samples");
        let mut h = window(&temp, width, Found { missing: Some("E:/Samples/Splice".into()), ..Found::default() });
        press(&mut h, "What to install");
        save(&mut h, "install");
    }
}
