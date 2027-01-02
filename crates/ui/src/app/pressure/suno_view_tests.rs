// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Suno view in the whole window, on made-up songs. No test reaches a worker or a provider.
use super::*;
use crate::app::{View, pressure::studio::WORKERS};
use crate::interaction::drop;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::{Value, json};
use suhina_session::Session;

/// A folder of small files, gone with the test.
struct Files(PathBuf);

impl Files {
    fn new() -> Self {
        let mut id = [0; 16];
        getrandom::fill(&mut id).unwrap();
        let path = std::env::temp_dir().join(format!("suno-view-{:032x}", u128::from_le_bytes(id)));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn add(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, [0; 64]).unwrap();
        path
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct Local(PathBuf);

impl egui::DroppedFile for Local {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        panic!("a drop only keeps the path")
    }
}

fn account() -> Value {
    json!({"ok":true,"message":"Pro Plan · 1370 credits · 11 downloads","credits":1370,"visuals":224,
        "features":["generate.simple","generate.custom","generate.extend","generate.cover","generate.stems",
            "controls.advanced","voices","audio.upload"],
        "tools":["audio-create","audio-covers-create","audio-extensions-create","audio-mashups-create",
            "audio-stems-create","audio-full-song","audio-upload-create","speech-create","sounds-create",
            "video-create","image-create","voices-list","workspaces-list","custom-models-list"],
        "allowed_models":["v6.1","v6"]})
}

fn app(custom: bool) -> App {
    WORKERS.with(|n| n.set(0));
    let mut app = App::new();
    app.engineer.studio_enabled = true;
    app.settings.studio_guide_seen = true;
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let target = app.studio_target();
    let name = app.projects.active().and_then(|id| app.projects.name(id)).unwrap_or("Untitled").to_owned();
    let studio = &mut app.engineer.studio;
    studio.set_destination(target, &name);
    let request = if custom {
        json!({"provider":"suno","mode":"custom","suno":{"title":"Harbor","style":"slow folk"}})
    } else {
        json!({"provider":"suno","mode":"simple","suno":{"description":"Night train by the coast"}})
    };
    studio.generation("studio.editDraft", &request, &Context::default()).unwrap();
    studio.assume_account(account());
    app
}

fn window(app: App, size: (f32, f32)) -> Harness<'static, App> {
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(size)
        .with_max_steps(40)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    h.run_steps(6);
    h
}

#[test]
fn a_failed_draft_save_holds_the_project_open_until_quit_is_resolved() {
    for discard in [false, true] {
        let files = Files::new();
        let path = files.0.join("drafts.json");
        let block = path.with_extension("json.new");
        std::fs::create_dir(&block).unwrap();
        let mut h = window(app(false), (1280., 800.));
        let ctx = h.ctx.clone();
        let app = h.state_mut();
        app.keep_suno_drafts_in(path.clone());
        app.engineer.studio.follow_draft(Some(&files.0.join("project.p1proj")), &ctx);
        app.defer_hidden_close(&ctx);
        h.run_steps(5);
        assert!(!h.state().quitting());
        h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.push(egui::ViewportEvent::Close);
        h.run_steps(3);
        assert!(h.state().draft_quit_prompt);
        if discard {
            h.get_by_label("Cancel").click();
        } else {
            h.key_press(egui::Key::Escape);
        }
        h.run_steps(4);
        assert!(h.state().projects.active().is_some());
        assert!(!h.state().draft_quit_prompt);
        h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.push(egui::ViewportEvent::Close);
        h.run_steps(5);
        if discard {
            h.get_by_label("Quit without saving drafts").click();
        } else {
            std::fs::remove_dir(block).unwrap();
            h.get_by_label("Retry save").click();
        }
        h.run_steps(3);
        assert!(h.state().quitting());
        assert_eq!(path.is_file(), !discard);
    }
}

#[test]
fn first_open_shows_suno_without_a_draft_or_account() {
    let mut app = App::new();
    app.engineer.studio_enabled = true;
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let mut h = window(app, (1280., 800.));
    open(&mut h);
    assert_eq!(request(&h)["provider"], "suno");
    h.get_by_label("Upload audio…");
    idle(&h);
}

#[test]
fn cancelled_upload_returns_to_song_controls_at_1024_by_768() {
    let files = Files::new();
    let mut first = app(false);
    first.settings.browser_open = true;
    let mut h = window(first, (1024., 768.));
    open(&mut h);
    let at = h.get_by_label("Audio").rect().center();
    let file = files.add("Evening rehearsal - verse two - clean stereo mix for the upload review.wav");
    drop_files(&mut h, at, &[file]);
    assert_eq!(request(&h)["operation"], "upload");
    // Stand in for the local audio validation reply. No worker opens the file or sends it.
    h.state_mut().engineer.studio.assume_upload_review();
    h.run_steps(5);
    let job = h.state().engineer.studio.generation_snapshot()["job"].clone();
    assert_eq!(job["waveform"].as_array().unwrap().len(), 128);
    h.get_by_label(job["credit_impact"].as_str().unwrap());
    h.get_by_label("63.50 s · verified audio");
    h.get_by_label("Review the request before confirming.");
    let cancel = h.get_by_label("Cancel job").rect();
    assert!(cancel.top() > 0. && cancel.bottom() < 768., "Cancel job: {cancel:?}");
    let confirm = h.get_by_label("Confirm draft").rect();
    h.hover_at(egui::pos2(confirm.center().x, 620.));
    h.step();
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0., -250.),
        modifiers: Default::default(),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    h.run_steps(20);
    let scrolled_confirm = h.get_by_label("Confirm draft").rect();
    assert!(scrolled_confirm.top() < confirm.top() - 150., "{confirm:?} -> {scrolled_confirm:?}");
    assert_eq!(h.get_by_label("Cancel job").rect(), cancel);
    // Click screen coordinates. Accessibility can still describe a button hidden under the header.
    click_at(&mut h, cancel.center());
    h.run_steps(5);
    let current = h.state().engineer.studio.generation_snapshot()["job"].clone();
    assert_eq!(current["code"], "cancelled_before_submission");
    assert!(h.query_by_label("Check status").is_none());
    let new_song = h.get_by_label("New song").rect();
    let header = h.get_by_label("Review upload").rect();
    assert!(new_song.top() >= header.bottom() && new_song.bottom() <= 768., "{new_song:?}, header {header:?}");
    eprintln!(
        "1024x768: Cancel {cancel:?}, Confirm {confirm:?} -> {scrolled_confirm:?}, New song {new_song:?}, header {header:?}"
    );
    click_at(&mut h, new_song.center());
    h.run_steps(5);
    assert!(request(&h)["operation"].is_null());
    assert!(h.query_by_label("Check status").is_none());
    for label in ["Mode: Simple", "Upload audio…", "Audio", "Voice", "Inspo"] {
        let rect = h.get_by_label(label).rect();
        assert!(rect.top() >= 0. && rect.bottom() <= 768. && rect.right() <= 1024., "{label}: {rect:?}");
    }
    assert_eq!(WORKERS.with(std::cell::Cell::get), 0);
}

fn click_at(h: &mut Harness<'static, App>, at: Pos2) {
    h.hover_at(at);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        h.step();
    }
}

fn open(h: &mut Harness<'static, App>) {
    h.get_by_label("Suno view").click();
    h.run_steps(6);
    assert!(h.state().engineer.creating());
}

fn request(h: &Harness<'static, App>) -> Value {
    h.state().engineer.studio.generation_snapshot()["editor"].clone()
}

/// Nothing was sent, asked for or approved.
fn idle(h: &Harness<'static, App>) {
    let snapshot = h.state().engineer.studio.generation_snapshot();
    assert!(snapshot["job"].is_null() && snapshot["pending"] == false, "{snapshot}");
    assert_eq!(WORKERS.with(std::cell::Cell::get), 0, "a worker was asked for");
}

/// Lets `files` go at `at`, as the native window reports it.
fn drop_files(h: &mut Harness<'static, App>, at: Pos2, files: &[PathBuf]) {
    let input = h.input_mut();
    input.events.push(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    for file in files {
        input.dropped_files.push(std::sync::Arc::new(Local(file.clone())));
    }
    h.run_steps(4);
}

/// Drags `items` from the browser to `at` and lets go.
fn drag_items(h: &mut Harness<'static, App>, at: Pos2, items: Vec<BrowserItem>) {
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.state_mut().browser.drag = Some(items);
    h.step();
    h.drop_at(at);
    h.run_steps(4);
}

const SONG: [&str; 20] = [
    "Songs",
    "Speech",
    "Sounds",
    "Visuals",
    "Mode: Simple",
    "Mode: Advanced",
    "Model Suno default",
    "Audio",
    "Voice",
    "Inspo",
    "Upload audio…",
    "Lyrics",
    "Style",
    "Weirdness: Auto",
    "Style Influence: Auto",
    "Audio Influence: Auto",
    "Variety: Auto",
    "Vocal gender: Female",
    "Duration: Custom",
    "Max mode: On",
];

#[test]
fn the_view_takes_the_room_of_the_timeline_and_gives_it_back_as_it_was() {
    // With the detail area open there is no room for the mixer's strips in this window.
    for (detail, names) in [(false, &["Track Bass", "Mixer track Bass"][..]), (true, &["Track Bass"])] {
        there_and_back(detail, names);
    }
}

fn there_and_back(detail: bool, names: &'static [&'static str]) {
    let mut first = app(true);
    first.detail_open = detail;
    first.shown = View::Arrangement;
    first.mixer_visible = Some(true);
    first.settings.browser_open = true;
    let mut h = window(first, (1440., 900.));
    h.state_mut().arrangement.beat_width = 37.;
    h.state_mut().arrangement.scroll = vec2(120., 14.);
    h.run_steps(4);
    let layout = |h: &Harness<'static, App>| {
        let app = h.state();
        (
            names.iter().map(|name| h.get_by_label(name).rect()).collect::<Vec<_>>(),
            (app.detail_open, app.mixer_visible, app.settings.browser_open, app.shown == View::Arrangement),
            (app.arrangement.beat_width, app.arrangement.scroll),
        )
    };
    let before = layout(&h);
    // By the switch, the key and the menu, and back by each way there is.
    for (there, back) in [("switch", "Editor"), ("key", "key"), ("menu", "Arrangement view"), ("key", "Toggle mixer")] {
        match there {
            "switch" => h.get_by_label("Suno view").click(),
            "key" => h.key_press(egui::Key::F7),
            _ => h.state_mut().queue_menu_item("view.suno"),
        }
        h.run_steps(6);
        assert!(h.state().engineer.creating(), "{there}");
        for &name in names {
            assert!(h.query_by_label(name).is_none(), "{name} is covered");
        }
        h.get_by_label("Play");
        if back == "key" {
            h.key_press(egui::Key::F7);
        } else {
            h.get_by_label(back).click();
        }
        h.run_steps(8);
        assert!(!h.state().engineer.creating(), "{back}");
        assert_eq!(layout(&h), before, "{there} and {back}");
    }
    idle(&h);
}

#[test]
fn a_browser_the_form_opened_closes_with_the_view() {
    let mut first = app(false);
    first.settings.browser_open = false;
    let mut h = window(first, (1440., 900.));
    open(&mut h);
    assert!(!h.state().settings.browser_open, "opening the view opens nothing else");
    h.get_by_label("Inspo").click();
    h.run_steps(4);
    h.state_mut().browser.studio.connect = true;
    h.get_by_label("Choose in the Suno browser").click();
    h.run_steps(2);
    assert!(h.state().settings.browser_open);
    h.state_mut().engineer.show_arrangement();
    h.step();
    assert!(!h.state().settings.browser_open);
}

#[test]
fn the_song_form_and_its_review_fit_a_laptop_window_with_the_browser_open() {
    for (custom, scale) in [(true, 1.), (false, 1.)] {
        let mut first = app(custom);
        first.settings.browser_open = true;
        let mut h = window(first, (1440., 900.));
        h.ctx.set_pixels_per_point(scale);
        open(&mut h);
        let room = h.get_by_label("Create song").rect();
        let labels: Vec<_> = SONG
            .into_iter()
            .filter(|label| custom || !matches!(*label, "Lyrics" | "Style" | "Max mode: On"))
            .chain(if custom { vec!["Title", "Excluded styles"] } else { vec!["Description"] })
            .chain(["Select workspace", "Save draft"])
            .collect();
        for label in labels {
            let rect = h.query_all_by_label(label).map(|n| n.rect()).max_by(|a, b| a.left().total_cmp(&b.left()));
            let rect = rect.unwrap_or_else(|| panic!("{label} is missing"));
            assert!(rect.is_positive() && rect.bottom() <= 876. && rect.right() <= 1440., "{label} {rect:?}");
            assert!(rect.top() >= room.top(), "{label} {rect:?}");
        }
        idle(&h);
    }
}

/// Every width: nothing reaches past the window's edge, and what is under it is reached by
/// scrolling down.
#[test]
fn the_form_reflows_without_a_sideways_scroll() {
    for (width, height, form_columns) in [(820., 900., 1), (1024., 768., 2), (1440., 900., 3), (2000., 1094., 3)] {
        for browser in [true, false] {
            let mut first = app(true);
            first.settings.browser_open = browser;
            let mut h = window(first, (width, height));
            open(&mut h);
            for label in
                SONG.into_iter().chain(["Create song", "Recent jobs", "Draft from one brief", "New stem brief"])
            {
                for node in h.query_all_by_label(label) {
                    let rect = node.rect();
                    assert!(rect.left() >= 0. && rect.right() <= width, "{label} at {width}: {rect:?}");
                }
                assert!(h.query_all_by_label(label).next().is_some(), "{label} at {width}");
            }
            let cards = ["Lyrics section", "Styles section", "More options section"].map(|l| h.get_by_label(l).rect());
            if browser {
                let across = cards.iter().filter(|r| (r.top() - cards[0].top()).abs() < 1.).count();
                assert_eq!(across, form_columns, "{width}: {cards:?}");
            }
            // The helpers are beside the form or under it, never over it.
            let brief = h.get_by_label("Draft from one brief").rect();
            let form = h.get_by_label("Songs").rect();
            assert!(brief.left() > form.left() || brief.top() > cards[0].bottom(), "{width}: {brief:?}");
            if width >= 2000. {
                let jobs = h.get_by_label("Recent jobs").rect();
                assert!(cards[2].right() < brief.left() && brief.right() < jobs.left(), "form, brief, results");
            }
            idle(&h);
        }
    }
}

#[test]
fn files_from_the_system_land_in_the_slot_under_them() {
    let files = Files::new();
    let mut h = window(app(true), (1440., 900.));
    open(&mut h);
    let song = request(&h);
    let wav = files.add("field recording.wav");
    for (slot, words) in [
        ("Audio", "is in Audio"),
        ("Inspo", "is in Inspo"),
        ("Lyrics section", "is in Audio"),
        ("Title and workspace section", "is in Audio"),
    ] {
        let at = h.get_by_label(slot).rect().center();
        drop_files(&mut h, at, std::slice::from_ref(&wav));
        assert_eq!(request(&h)["upload_path"], json!(wav), "{slot}");
        assert!(h.query_by_label_contains(words).is_some(), "{slot} says {words}");
        h.get_by_label("field recording.wav");
        idle(&h);
        h.get_by_label("Undo drop").click();
        h.run_steps(4);
        assert_eq!(request(&h), song, "{slot}");
    }
    // Refused ones leave the form alone and the project too.
    let tracks = h.state().session().unwrap().project().tracks.len();
    for (paths, words) in [
        (vec![files.add("notes.txt")], "notes.txt is TXT"),
        (vec![files.add("loop.flac")], "loop.flac is FLAC"),
        (vec![wav.clone(), files.add("b.wav")], "2 files"),
        (vec![files.0.clone()], "is a folder"),
        (vec![files.0.join("gone.mp3")], "gone.mp3 is missing"),
    ] {
        let at = h.get_by_label("Audio").rect().center();
        drop_files(&mut h, at, &paths);
        assert!(h.query_by_label_contains(words).is_some(), "{words}");
        assert_eq!(request(&h), song);
    }
    let at = h.get_by_label("Voice").rect().center();
    drop_files(&mut h, at, std::slice::from_ref(&wav));
    assert!(h.query_by_label_contains("voices saved in your account").is_some());
    h.get_by_label("Put it in Audio").click();
    h.run_steps(4);
    assert_eq!(request(&h)["upload_path"], json!(wav));
    assert_eq!(h.state().session().unwrap().project().tracks.len(), tracks);
    assert!(!h.state().session().unwrap().can_undo());
    idle(&h);
}

#[test]
fn a_drop_without_a_position_and_a_pasted_path_go_to_audio() {
    let files = Files::new();
    let wav = files.add("x11.wav");
    let mut h = window(app(false), (1280., 800.));
    open(&mut h);
    h.remove_cursor();
    h.step();
    h.input_mut().dropped_files.push(std::sync::Arc::new(Local(wav.clone())));
    h.run_steps(4);
    assert_eq!(request(&h)["upload_path"], json!(wav));
    h.get_by_label("Undo drop").click();
    h.run_steps(4);
    h.event(egui::Event::Paste(format!("\"{}\"", wav.display())));
    h.run_steps(4);
    assert_eq!(request(&h)["upload_path"], json!(wav));
    h.event(egui::Event::Paste("just some words".into()));
    h.run_steps(4);
    assert!(h.query_by_label_contains("not a file path").is_some());
    assert_eq!(request(&h)["upload_path"], json!(wav));
    idle(&h);
    // In the editor a paste is the editor's again.
    h.get_by_label("Editor").click();
    h.run_steps(4);
    h.event(egui::Event::Paste("words".into()));
    h.run_steps(4);
    assert!(h.query_by_label_contains("not a file path").is_none());
}

#[test]
fn rows_of_the_browser_go_by_file_or_by_song() {
    let files = Files::new();
    let (wav, midi) = (files.add("sample.wav"), files.add("part.mid"));
    let mut h = window(app(false), (1440., 900.));
    open(&mut h);
    let song = request(&h);
    let at = h.get_by_label("Audio").rect().center();
    // A sample, a take or a pinned file is a file of this computer.
    drag_items(&mut h, at, vec![drop::system_file(&wav).unwrap()]);
    assert_eq!(request(&h)["upload_path"], json!(wav));
    assert!(h.state().browser.drag.is_none());
    h.get_by_label("Undo drop").click();
    h.run_steps(4);
    drag_items(&mut h, at, vec![drop::system_file(&midi).unwrap()]);
    assert!(h.query_by_label_contains("part.mid is MIDI").is_some());
    assert_eq!(request(&h), song);
    // A song of the account goes by its ID, whether its audio is here or not.
    let remote = BrowserItem {
        key: format!("{}remote-1", crate::browser::REMOTE_SONG),
        name: "Far away".into(),
        kind: ItemKind::Heading,
        plugin: false,
    };
    let here = drop::system_file(&wav).unwrap();
    let rows = &mut h.state_mut().browser.studio.songs;
    rows.insert(remote.key.clone(), "remote-1".into());
    rows.insert(here.key.clone(), "local-1".into());
    let inspo = h.get_by_label("Inspo").rect().center();
    drag_items(&mut h, inspo, vec![remote.clone(), here]);
    assert_eq!(request(&h)["suno"]["reference_audio_ids"], json!(["remote-1", "local-1"]));
    let at = h.get_by_label("Audio").rect().center();
    drag_items(&mut h, at, vec![remote]);
    assert_eq!((&request(&h)["operation"], &request(&h)["audio_id"]), (&json!("cover"), &json!("remote-1")));
    assert!(!h.state().session().unwrap().can_undo(), "the project is not touched");
    idle(&h);
}

#[test]
fn escape_lets_go_of_a_row_over_the_form() {
    let files = Files::new();
    let mut h = window(app(false), (1440., 900.));
    open(&mut h);
    let song = request(&h);
    let at = h.get_by_label("Audio").rect().center();
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.state_mut().browser.drag = Some(vec![drop::system_file(&files.add("a.wav")).unwrap()]);
    h.step();
    h.key_press(egui::Key::Escape);
    h.step();
    assert!(h.state().browser.drag.is_none());
    h.drop_at(at);
    h.run_steps(4);
    assert_eq!(request(&h), song);
}

#[test]
fn an_audio_clip_is_rendered_and_attached_by_drag_and_from_its_menu() {
    let files = Files::new();
    let wav = files.0.join("tone.wav");
    let samples: Vec<f32> = (0..48_000 * 2).map(|i| (i as f32 * 0.03).sin() * 0.5).collect();
    suhina_media::write::write_audio_file(
        &wav,
        &samples,
        &suhina_media::write::AudioFileSpec::float_wav(48_000),
        suhina_media::write::WriteMode::Export { overwrite: false },
    )
    .unwrap();
    let mut first = app(false);
    let session = first.projects.session_mut(None).unwrap();
    session.execute("project.save", &json!({"path":files.0.join("Song.p1proj")})).unwrap();
    session.execute("clip.addFiles", &json!({"paths":[wav],"start":0.0,"separate":true})).unwrap();
    let lane = |lane: &&suhina_engine::model::ArrangementLane| {
        lane.clips.iter().any(|c| {
            session
                .project()
                .content(c.content)
                .is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))))
        })
    };
    let lane = session.project().arrangement.lanes.iter().find(lane).unwrap();
    let (track, clip) = (lane.track.unwrap(), lane.clips.last().unwrap().id);
    let midi = session.project().arrangement.lanes.iter().find(|l| l.track != Some(track) && !l.clips.is_empty());
    let midi = midi.map(|l| (l.track.unwrap(), l.clips[0].id)).unwrap();
    let steps = session.undo_steps();
    first.revision += 1;
    let mut h = window(first, (1440., 900.));
    // Held over the Suno switch, the clip opens the view and goes on being carried.
    let carry = |(track, clip), name: &str| Carry { from: CarryFrom::Arrangement { track, clip }, name: name.into() };
    let tab = h.get_by_label("Suno view").rect().center();
    h.hover_at(tab);
    h.step();
    h.drag_at(tab);
    h.state_mut().carry = Some(carry((track, clip), "tone"));
    for _ in 0..60 {
        h.step();
    }
    assert!(h.state().engineer.creating() && h.state().carry.is_some());
    let at = h.get_by_label("Audio").rect().center();
    h.hover_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(4);
    let made = PathBuf::from(request(&h)["upload_path"].as_str().unwrap());
    assert!(made.is_file() && made.parent().unwrap().ends_with("Clip uploads"), "{made:?}");
    assert_ne!(made, wav, "the original stays where it is");
    h.get_by_label("Undo drop").click();
    h.run_steps(4);
    // The menu's way.
    let action = crate::kit::widgets::Action::new("studio.clipUpload", json!({"track":track.0,"clip":clip.0}));
    h.get_by_label("Editor").click();
    h.run_steps(4);
    h.state_mut().run(&action);
    h.run_steps(4);
    assert!(h.state().engineer.creating());
    assert!(request(&h)["upload_path"].is_string());
    h.get_by_label("Undo drop").click();
    h.run_steps(4);
    // MIDI and Launcher clips say why they cannot.
    let slot = Carry { from: CarryFrom::Slot { track, scene: 0 }, name: "Slot".into() };
    for (carry, words) in [(carry(midi, "Part"), "Part is MIDI"), (slot, "Launcher clips cannot")] {
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.state_mut().carry = Some(carry);
        h.step();
        h.drop_at(at);
        h.run_steps(4);
        assert!(h.query_by_label_contains(words).is_some(), "{words}");
    }
    assert_eq!(h.state().session().unwrap().undo_steps(), steps, "the project is not edited");
    idle(&h);
}

#[test]
fn the_draft_stays_through_views_and_tabs() {
    let mut h = window(app(true), (1440., 900.));
    open(&mut h);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Lyrics").click();
    h.step();
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Lyrics").type_text("Salt and tar");
    h.run_steps(3);
    let song = request(&h);
    assert_eq!(song["suno"]["lyrics"], "Salt and tar");
    for view in ["Editor", "Agents", "Mastering", "Suno view"] {
        h.get_by_label(view).click();
        h.run_steps(5);
        assert_eq!(request(&h), song, "{view}");
    }
    let first = h.state().projects.active().unwrap();
    let other = Session::new(suhina_session::blank_project());
    h.state_mut().open_project(other, &[], crate::app::OpenAs::NewTab).unwrap();
    h.run_steps(5);
    assert!(h.state().engineer.creating(), "the view stays as the tab changes");
    assert!(request(&h)["suno"].get("lyrics").is_none(), "another project has a form of its own");
    h.state_mut().run(&crate::kit::widgets::Action::new("project.switch", json!({"project":first.0})));
    h.run_steps(5);
    assert_eq!(request(&h), song);
    idle(&h);
}

#[test]
fn hidden_clips_are_safe_from_the_keys_and_the_form_is_walked_in_order() {
    let mut first = app(true);
    first.settings.browser_open = false;
    let mut h = window(first, (1440., 900.));
    let clips = |h: &Harness<'static, App>| {
        let project = h.state().session().unwrap().project();
        project.arrangement.lanes.iter().map(|l| l.clips.len()).sum::<usize>()
    };
    let before = clips(&h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(3);
    open(&mut h);
    for key in [egui::Key::Delete, egui::Key::A, egui::Key::Num0] {
        h.key_press(key);
        h.run_steps(2);
    }
    assert_eq!(clips(&h), before);
    assert!(!h.state().session().unwrap().can_undo());
    // From the first control of the form, Tab goes on through it in reading order.
    h.get_by_label("Songs").focus();
    h.step();
    let mut seen = Vec::new();
    for _ in 0..14 {
        h.key_press(egui::Key::Tab);
        h.run_steps(2);
        let held = h.root().children_recursive().find(|n| n.accesskit_node().is_focused());
        seen.extend(held.and_then(|n| n.accesskit_node().label()));
    }
    let wanted = ["Speech", "Sounds", "Visuals", "Mode: Simple", "Mode: Advanced", "Upload audio…", "Audio", "Voice"];
    let mut rest = seen.iter();
    for label in wanted {
        assert!(rest.any(|name| name == label), "{label} in {seen:?}");
    }
    idle(&h);
}

#[test]
fn what_the_plan_or_suno_does_not_offer_stays_in_view_with_its_reason() {
    let mut first = app(true);
    first.engineer.studio.assume_account(json!({"ok":true,"features":["generate.custom"],"tools":["audio-create"],
        "allowed_models":["v6.1"]}));
    let mut h = window(first, (1440., 900.));
    open(&mut h);
    for label in ["Voice", "Weirdness: Auto", "Style Influence: Auto", "Audio Influence: Auto"] {
        assert!(h.get_by_label(label).accesskit_node().is_disabled(), "{label}");
    }
    for label in ["About Excluded styles", "About Vocal gender", "About Personalize", "About Duration rules"] {
        assert!(h.get_by_label(label).rect().is_positive(), "{label}");
    }
}

/// Pictures for a look by eye, at the sizes and in the schemes people use: `$SUNO_VIEW_OUT`.
#[test]
#[ignore = "writes pictures, needs a graphics adapter"]
fn the_view_is_drawn_for_review() {
    let out = PathBuf::from(std::env::var_os("SUNO_VIEW_OUT").unwrap_or_else(|| "../../target".into()));
    let files = Files::new();
    for (width, height, scale) in [
        (820., 900., 1.),
        (1024., 768., 1.),
        (1440., 900., 1.),
        (2000., 1094., 1.),
        (1440., 900., 1.25),
        (1440., 900., 1.5),
    ] {
        for light in [false, true] {
            for scene in ["advanced", "simple", "drag", "upload", "review", "speech", "sounds", "visuals"] {
                if (light || scale > 1.) && !matches!(scene, "advanced" | "drag") {
                    continue;
                }
                let mut first = app(scene != "simple");
                first.settings.browser_open = true;
                first.enable_pressure_appearance();
                first.settings.follow_system_theme = false;
                first.settings.theme = if light { "pressure-night@light" } else { "pressure-night" }.into();
                let studio = &mut first.engineer.studio;
                let ctx = Context::default();
                let page = match scene {
                    "speech" => {
                        json!({"provider":"suno","operation":"speech","suno":{"script":"Welcome.","style":"warm"}})
                    }
                    "sounds" => {
                        json!({"provider":"suno","operation":"sounds","suno":{"description":"Rain","tempo":120}})
                    }
                    "visuals" => json!({"provider":"suno","operation":"video","suno":{"prompt":"Rain on glass"}}),
                    _ => Value::Null,
                };
                if page.is_object() {
                    studio.generation("studio.editDraft", &page, &ctx).unwrap();
                }
                if scene == "review" {
                    studio.assume_review();
                }
                // The window is this large in points of its own, as a screen of that scale has it.
                let mut h = Harness::builder()
                    .allow_missing_glyphs()
                    .with_size((width / scale, height / scale))
                    .with_pixels_per_point(scale)
                    .wgpu()
                    .build_ui_state(|ui, app: &mut App| app.ui(ui), first);
                crate::kit::theme::install(&h.ctx);
                h.run_steps(6);
                open(&mut h);
                let wav = files.add("Field recording.wav");
                match scene {
                    "drag" => {
                        let at = h.get_by_label("Audio").rect().center() + vec2(0., 30.);
                        h.hover_at(at);
                        h.step();
                        h.drag_at(at);
                        h.step();
                        h.state_mut().browser.drag = Some(vec![drop::system_file(&wav).unwrap()]);
                        h.run_steps(3);
                    }
                    "upload" => {
                        let at = h.get_by_label("Audio").rect().center();
                        drop_files(&mut h, at, &[wav]);
                    }
                    _ => h.run_steps(6),
                }
                let scheme = if light { "light" } else { "dark" };
                let name = format!("{scene}-{width}x{height}-{}-{scheme}.png", (scale * 100.) as u32);
                h.render().unwrap().save(out.join(name)).unwrap();
            }
        }
    }
}
