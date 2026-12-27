// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Splice panel on made-up folders. No test starts an app, opens a page or reads a real library.
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::fs;
use suhina_plugins::scan::PluginInfo;
use suhina_session::{Session, blank_project};
use suhina_test_support::{WavFormat, write_wav};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).unwrap();
        let dir = std::env::temp_dir().join(format!("splice-panel-{:032x}", u128::from_le_bytes(bytes)));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, below: &str) -> PathBuf {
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
    let mut app = App::new();
    app.engineer.studio_enabled = true;
    app.set_session(Session::new(blank_project()), &[]);
    app.set_file_library(suhina_library::Library::new(Some(temp.0.join("settings"))));
    app.settings.browser_open = true;
    app.settings.browser_width = width;
    app.settings.preview_autoplay = false;
    app.browser.place = Some(Place::Studio("collections"));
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
fn finds_the_configured_library_the_apps_and_the_exports() {
    let temp = Temp::new();
    let roots = Roots {
        home: Some(temp.0.join("home")),
        local: Some(temp.0.join("local")),
        common: Some(temp.0.join("common")),
    };
    let nothing = find(&roots);
    assert!(nothing.samples.is_none() && nothing.missing.is_none() && nothing.exports.is_none());
    assert!(nothing.apps.iter().all(Option::is_none) && !nothing.instrument);

    let moved = temp.0.join("Moved");
    let settings = temp.file("local/SpliceSettings/users/default/user-1/settings.json");
    fs::write(&settings, json!({"splice_folder": moved.display().to_string()}).to_string()).unwrap();
    let away = find(&roots);
    assert_eq!(away.missing.as_ref(), Some(&moved), "a drive that is away is said, not passed over");
    assert!(away.samples.is_none());

    fs::create_dir_all(moved.join("Samples")).unwrap();
    fs::create_dir_all(temp.0.join("home/Music/Splice Create Exports")).unwrap();
    let desktop = temp.file("local/Microsoft/WindowsApps/Splice_xpwcknj9p1bc6/splice.exe");
    let create = temp.file("local/Programs/Splice/Create/Create.exe");
    temp.file("common/VST3/Splice/Splice INSTRUMENT.vst3/Contents/x86_64-win/Splice INSTRUMENT.vst3");
    let all = find(&roots);
    assert_eq!(all.samples, Some(moved.join("Samples")));
    assert!(all.missing.is_none() && all.exports.is_some() && all.instrument);
    assert_eq!(
        all.apps.map(|a| a.map(|p| p.canonicalize().unwrap())),
        [desktop, create].map(|p| p.canonicalize().ok())
    );
}

#[test]
fn a_picked_folder_comes_before_a_found_one_and_preset_folders_hold_no_samples() {
    let folder = |path: &str, content| FolderStatus {
        path: path.into(),
        state: FolderState::Idle,
        content,
        files: 0,
        note: None,
    };
    let folders =
        [folder("Splice/presets", FolderContent::Presets), folder("Drive/SPLICE/Mine", FolderContent::Samples)];
    let (picked, found) = (PathBuf::from("picked"), PathBuf::from("found"));
    assert_eq!(library(&folders, Some(&picked), Some(&found)), Some(picked));
    assert_eq!(library(&folders, None, Some(&found)), Some(found));
    assert_eq!(library(&folders, None, None), Some("Drive/SPLICE/Mine".into()), "chosen in an earlier session");
    assert_eq!(library(&folders[..1], None, None), None);
    assert!(holds(&folders[1], Path::new("Drive/SPLICE/Mine/Pack")));
}

#[test]
fn only_splice_plugins_are_offered() {
    let all = [
        info("Splice INSTRUMENT", "Splice", "Instrument"),
        info("Splice Bridge", "Distributed Creation", "Fx"),
        info("Splicer", "Someone", "Fx"),
    ];
    let items = plugins(all.iter());
    let kinds: Vec<_> = items.iter().map(|i| (i.name.as_str(), i.kind)).collect();
    assert_eq!(kinds, [("Splice Bridge", ItemKind::Effect), ("Splice INSTRUMENT", ItemKind::Instrument)]);
    assert!(items.iter().all(|i| i.plugin && i.key.starts_with("plugin:")));
}

#[test]
fn an_app_that_cannot_start_says_so() {
    let mut panel = Panel { found: Some(Found::default()), ..Panel::default() };
    let gone = std::env::temp_dir().join("no-such-splice-folder/Splice.exe");
    let error = start(&gone).unwrap_err();
    let (tx, rx) = mpsc::channel();
    panel.starting = Some(("Splice", rx));
    panel.poll();
    assert!(panel.starting.is_some(), "still starting");
    tx.send(Err(error)).unwrap();
    panel.poll();
    assert!(panel.starting.is_none());
    assert!(panel.message.starts_with("Could not start Splice: "), "{}", panel.message);
}

#[test]
fn collections_offer_splice_and_its_samples_become_a_searchable_browser_folder() {
    let temp = Temp::new();
    let root = temp.samples("Splice/Samples");
    let mut h = window(&temp, 420, Found { samples: Some(root.clone()), ..Found::default() });
    press(&mut h, "Back to collections");
    h.get_by_label("Splice…");
    h.state_mut().engineer.studio.library.panel =
        Some(Panel { found: Some(Found { samples: Some(root.clone()), ..Found::default() }), ..Panel::default() });
    h.step();
    h.step();
    press(&mut h, "Add samples to Browser");
    let app = h.state_mut();
    assert!(!app.engineer.studio.splice_open());
    assert_eq!(app.browser.place, Some(Place::Folder(root.clone())));
    let folders = app.projects.file_library_mut().folders();
    assert_eq!(folders.len(), 1);
    assert_eq!((&folders[0].path, folders[0].content, folders[0].files), (&root, FolderContent::Samples, 2));
    app.browser.search = "amber".into();
    app.browser.refresh_rows(&mut app.projects).unwrap();
    let rows = app.browser.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].item.kind, ItemKind::Sample, "an ordinary sample row: previews and drags as any other");
    assert_eq!(rows[0].item.path(), Some(root.join("Dust Pack/Loops/amber_loop_120.wav")));
    assert!(!app.session().unwrap().has_unsaved_changes());

    // Listed already: the same folder, or a pack inside it, is shown and not added twice.
    for path in [root.clone(), root.join("Dust Pack")] {
        app.browse_splice_folder(path.clone()).unwrap();
        assert_eq!(app.browser.place, Some(Place::Folder(path)));
        assert_eq!(app.projects.file_library_mut().folders().len(), 1);
    }
}

#[test]
fn choosing_a_folder_opens_it_and_closing_the_dialog_changes_nothing() {
    let temp = Temp::new();
    let mine = temp.samples("Elsewhere");
    let mut h = window(&temp, 420, Found::default());
    press(&mut h, "Choose folder…");
    let asked = h.state_mut().take_pick_request().unwrap();
    assert_eq!(asked.field, PickField::BrowserFolder);
    h.step();
    let app = h.state_mut();
    assert!(app.engineer.studio.splice_open() && app.projects.file_library_mut().folders().is_empty());
    assert_eq!(app.browser.new_folder_content, FolderContent::All, "a later + Add folder keeps its default");

    press(&mut h, "Choose folder…");
    let asked = h.state_mut().take_pick_request().unwrap();
    h.state_mut().set_picked(asked.field, mine.clone());
    h.step();
    let app = h.state_mut();
    assert_eq!(app.browser.place, Some(Place::Folder(mine)));
    assert_eq!(app.projects.file_library_mut().folders()[0].content, FolderContent::Samples);
}

#[test]
fn a_folder_that_is_gone_is_reported_and_the_panel_stays() {
    let temp = Temp::new();
    let gone = temp.0.join("Splice/Samples");
    let mut h = window(&temp, 420, Found { samples: Some(gone), ..Found::default() });
    press(&mut h, "Add samples to Browser");
    let panel = h.state().engineer.studio.library.panel.as_ref().unwrap();
    assert!(panel.message.contains("is not a folder"), "{}", panel.message);
    assert_eq!(h.state().browser.studio_source(), Some("collections"));
}

#[test]
fn a_narrow_browser_keeps_every_action_reachable_by_name() {
    let temp = Temp::new();
    let exe = temp.file("app.exe");
    let found = Found {
        samples: Some(temp.samples("Splice/Samples")),
        missing: None,
        exports: Some(temp.0.clone()),
        apps: [Some(exe.clone()), Some(exe)],
        instrument: true,
    };
    let h = window(&temp, 224, found);
    let right = 224. + 24.;
    for label in [
        "Back to collections",
        "Add samples to Browser",
        "Create exports",
        "Choose folder…",
        "Open Splice",
        "Open Splice Create",
        "Splice help",
        "Scan for INSTRUMENT",
    ] {
        assert!(h.get_by_label(label).rect().right() <= right, "{label}");
    }
}

/// What is installed here, read only: `cargo test … -- --ignored --nocapture installed_splice`.
#[test]
#[ignore = "reads this computer's own installation"]
fn installed_splice() {
    let found = find(&Roots::system());
    println!(
        "samples {} missing {} exports {} apps {:?} instrument {}",
        found.samples.is_some(),
        found.missing.is_some(),
        found.exports.is_some(),
        found.apps.each_ref().map(Option::is_some),
        found.instrument
    );
}

/// Pictures for a person to look at: `SPLICE_SHOTS=<folder> cargo test … -- --ignored`.
#[test]
#[ignore = "writes pictures for a visual check"]
fn pictures_of_the_panel() {
    let Some(out) = std::env::var_os("SPLICE_SHOTS").map(PathBuf::from) else { return };
    let temp = Temp::new();
    let exe = temp.file("app.exe");
    for width in [224, 420] {
        let found = Found {
            samples: Some(temp.samples("Splice/Samples")),
            missing: None,
            exports: Some(temp.0.clone()),
            apps: [Some(exe.clone()), Some(exe.clone())],
            instrument: true,
        };
        let mut h = window(&temp, width, found);
        h.render().unwrap().save(out.join(format!("splice-{width}.png"))).unwrap();
        press(&mut h, "Back to collections");
        h.render().unwrap().save(out.join(format!("collections-{width}.png"))).unwrap();
        let away = Found { missing: Some("E:/Samples/Splice".into()), ..Found::default() };
        let h2 = &mut window(&temp, width, away);
        h2.render().unwrap().save(out.join(format!("missing-{width}.png"))).unwrap();
    }
}
