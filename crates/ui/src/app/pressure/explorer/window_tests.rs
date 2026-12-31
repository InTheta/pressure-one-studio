// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! The Suno place in the whole window, on made-up songs. Nothing here starts a worker: the rows
//! are given to the browser, and the one read asked for is refused by a page still pending.
use super::*;
use crate::settings::view_settings::BrowserView;
use egui_kittest::{Harness, kittest::Queryable};
use suhina_session::{Session, blank_project};
use suhina_test_support::{WavFormat, write_wav};

const FIRST: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const SECOND: &str = "bbbbbbbb-0000-4000-8000-000000000002";

struct Fixture {
    h: Harness<'static, App>,
    dir: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fixture(name: &str, view: BrowserView, width: u32) -> Fixture {
    let dir = std::env::temp_dir().join(format!("suno-rows-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("local.wav");
    let samples: Vec<f32> = (0..24_000).map(|i| (i as f32 * 0.05).sin() * (i % 6000) as f32 / 6000.).collect();
    write_wav(&wav, 48_000, 1, WavFormat::Int16, &samples);
    let mut app = App::new();
    app.engineer.studio_enabled = true;
    app.set_session(Session::new(blank_project()), &[]);
    app.set_file_library(suhina_library::Library::new(Some(dir.clone())));
    app.settings.browser_open = true;
    app.settings.browser_width = width;
    app.settings.preview_autoplay = false;
    app.settings.view.browser_view = view;
    app.browser.view = view;
    app.browser.place = Some(Place::Studio("suno"));
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280., 860.))
        .with_step_dt(0.05)
        .with_max_steps(40)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    h.run();
    assert!(h.state().engineer.explorer.awaiting.is_none(), "opening the fixture asks the provider for nothing");
    let app = h.state_mut();
    let e = &mut app.engineer.explorer;
    e.remote.receive(&json!({"ok":true,"songs":[
        {"id":FIRST,"title":"Night Bus","status":"complete","style":"dub techno","created_at":"2026-12-12",
         "duration_seconds":204.2,"group_ids":["split-one","split-two"]},
        {"id":SECOND,"title":"Night Bus","status":"complete","group_ids":[]},
        {"id":"cccccccc-3","title":"Draft","status":"processing"},
        {"id":"dddddddd-4","title":"On Disk","status":"complete","path":wav}]}));
    e.rebuild(&mut app.browser, &app.engineer.studio);
    h.run();
    h.state().browser.sync_visuals();
    h.run();
    Fixture { h, dir }
}

fn chosen(h: &Harness<'_, App>) -> Option<String> {
    let b = &h.state().browser;
    b.selected.first().and_then(|item| b.studio.songs.get(&item.key).cloned())
}

#[test]
fn remote_songs_are_cards_told_apart_in_every_view() {
    for (view, card) in [(BrowserView::List, false), (BrowserView::Detail, true), (BrowserView::Wave, true)] {
        let f = fixture(view.title(), view, 420);
        let first = f.h.get_by_label("Browser Night Bus · Version 1").rect();
        let second = f.h.get_by_label("Browser Night Bus · Version 2").rect();
        assert!(first.bottom() <= second.top() + 0.1);
        // A title of its own needs no ID.
        let local = f.h.get_by_label("Browser On Disk").rect();
        assert_eq!(first.height() > 30., card, "{view:?}");
        assert_eq!(first.height(), local.height(), "{view:?}: remote and local songs are the same kind of row");
    }
}

#[test]
fn a_click_selects_and_the_details_open_by_button_double_click_and_enter() {
    let mut f = fixture("open", BrowserView::Wave, 420);
    let h = &mut f.h;
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    assert_eq!(chosen(h).as_deref(), Some(FIRST));
    assert!(h.query_by_label("Close details").is_none(), "a click only selects");
    h.get_by_label("Show song details").click();
    h.run();
    h.get_by_label("Close details");
    h.get_by_label("View stems");
    h.get_by_label("View stems 2");
    h.get_by_label("Close details").click();
    h.run();
    assert!(h.query_by_label("Close details").is_none());

    // The keyboard: down to the second song, Enter opens it, Escape closes it.
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    h.key_press(egui::Key::ArrowDown);
    h.run();
    assert_eq!(chosen(h).as_deref(), Some(SECOND));
    h.key_press(egui::Key::Enter);
    h.run();
    h.get_by_label("Close details");
    assert!(h.query_by_label("View stems").is_none(), "no split is known for this one");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().browser.studio.details);

    let at = h.get_by_label("Browser Draft").rect().center();
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run();
    assert!(h.state().browser.studio.details);
    assert_eq!(chosen(h).as_deref(), Some("cccccccc-3"));
    assert!(!h.state().session().unwrap().has_unsaved_changes(), "a remote song never enters the project");
}

#[test]
fn stems_are_not_asked_for_while_a_page_is_pending() {
    let mut f = fixture("stems", BrowserView::Detail, 420);
    let app = f.h.state_mut();
    app.engineer.explorer.awaiting = Some(json!({"pending":true}));
    app.browser.studio.action = Some(("stems", format!("{REMOTE_SONG}{FIRST}")));
    app.finish_explorer(&Context::default());
    assert_eq!(app.browser.studio.message, "Wait for the current page");
    assert_eq!(app.engineer.explorer.remote.songs.len(), 4, "the list stays as it was");
}

/// Frames until `done`, with the worker's and the reader's threads given their turn.
fn until(h: &mut Harness<'_, App>, what: &str, done: impl Fn(&App) -> bool) {
    let start = std::time::Instant::now();
    while !done(h.state()) {
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "{what}");
        h.step();
        std::thread::yield_now();
    }
}

/// A fixture whose project has a player, and the renderer that stands for the sound card.
fn heard(name: &str) -> (Fixture, suhina_engine::Renderer) {
    let mut f = fixture(name, BrowserView::Wave, 420);
    let app = f.h.state_mut();
    let project = blank_project();
    let pool = suhina_engine::AudioPool::new();
    let mut renderer = suhina_engine::Renderer::stopped(&project, &pool, 48_000, suhina_session::devices()).unwrap();
    let session = app.projects.session_mut(None).unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    f.h.run();
    (f, renderer)
}

fn sounds(app: &App, renderer: &mut suhina_engine::Renderer) -> bool {
    let mut block = [0.; 8192];
    renderer.process(&mut block);
    let player = app.session().unwrap().player().unwrap();
    player.preview_monitor().playing() && !player.monitor().running() && block.iter().any(|s| s.abs() > 0.001)
}

fn status_of(app: &App, id: &str) -> String {
    let view = &app.browser.studio;
    let row = view.entries.iter().find(|r| view.songs.get(&r.item.key).is_some_and(|song| song == id)).unwrap();
    row.context.clone().unwrap()
}

#[test]
fn play_gets_a_remote_song_once_and_sounds_through_the_preview_voice() {
    let (mut f, mut renderer) = heard("listen");
    let wav = f.dir.join("fetched.wav");
    std::fs::copy(f.dir.join("local.wav"), &wav).unwrap();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    let h = &mut f.h;
    h.state_mut().engineer.studio.play_with(move |request| {
        assert_eq!(request, json!({"op":"suno_play","audio_id":FIRST}), "no price, no consent, no format");
        gate.lock().unwrap().recv().unwrap();
        Ok(json!({"ok":true,"id":FIRST,"path":wav,"message":"Ready to play."}))
    });
    assert!(!h.state().settings.preview_autoplay, "an explicit Play does not need Auto");
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    assert!(h.state().engineer.studio.play_wanted().is_none(), "selecting alone asks for nothing");
    h.get_by_label("Play song").click();
    h.step();
    h.step();
    assert_eq!(status_of(h.state(), FIRST), "Loading");
    h.get_by_label("Stop loading");
    release.send(()).unwrap();
    until(h, "the fetched song previews", |app| app.browser.previewing.is_some());
    assert!(sounds(h.state(), &mut renderer));
    assert_eq!(status_of(h.state(), FIRST), "Ready");
    assert_eq!(chosen(h).as_deref(), Some(FIRST), "the same song stays selected as its row becomes a file");
    assert_eq!(h.state().browser.studio.title(&h.state().browser.selected[0]), "Night Bus · Version 1");
    assert!(!h.state().session().unwrap().has_unsaved_changes());
}

#[test]
fn a_song_already_on_disk_still_plays_from_the_suno_list() {
    let (mut f, mut renderer) = heard("cached");
    let h = &mut f.h;
    h.state_mut().engineer.studio.play_with(|_| panic!("a local song asks the provider for nothing"));
    h.get_by_label("Browser On Disk").click();
    h.run();
    h.get_by_label("Preview").click();
    h.step();
    until(h, "the local song previews", |app| app.browser.previewing.is_some());
    assert!(sounds(h.state(), &mut renderer));
}

#[test]
fn a_song_that_needs_a_credit_says_so_and_offers_its_own_page() {
    let (mut f, _renderer) = heard("locked");
    let h = &mut f.h;
    let link = format!("https://suno.com/song/{FIRST}");
    let app = h.state_mut();
    app.engineer.explorer.remote.songs[0]["song_url"] = json!(link);
    app.engineer
        .studio
        .play_with(|_| Ok(json!({"ok":false,"code":"audio_locked","message":"Needs 1 credit. No credit used."})));
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    h.get_by_label("Play song").click();
    h.step();
    until(h, "the refusal shows", |app| status_of(app, FIRST) == "Needs credit");
    h.run();
    let app = h.state();
    let key = format!("{REMOTE_SONG}{FIRST}");
    assert_eq!(app.browser.studio.notes[&key].why, "Needs 1 credit. No credit used.");
    assert!(app.browser.previewing.is_none() && !app.browser.preview_pending());
    assert_eq!(status_of(app, SECOND), "Remote", "one refusal says nothing of the other songs");
    h.get_by_label("Play on Suno").click();
    h.step();
    let opened = h
        .output()
        .platform_output
        .commands
        .iter()
        .any(|command| matches!(command, egui::OutputCommand::OpenUrl(open) if open.url == link));
    assert!(opened, "the song's own page opens in the person's browser");
}

#[test]
fn local_choice_plays_the_exact_take_and_never_authorizes_a_credit() {
    let (mut f, mut renderer) = heard("local-choice");
    let path = f.dir.join("export.wav");
    std::fs::copy(f.dir.join("local.wav"), &path).unwrap();
    let h = &mut f.h;
    let expected = path.clone();
    h.state_mut().engineer.studio.play_with(move |request| {
        assert_eq!(request, json!({"op":"suno_local_copy","audio_id":FIRST,"source":expected}));
        Ok(json!({"ok":true,"id":FIRST,"path":expected}))
    });
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    h.get_by_label("Use local file…").click();
    h.step();
    let (song, _, paid) = h.state_mut().take_suno_audio_choice().unwrap();
    assert_eq!(song, FIRST);
    assert!(!paid);
    h.state_mut().accept_suno_audio_choice(&song, Some(&path));
    until(h, "the local export previews", |app| app.browser.previewing.is_some());
    assert!(sounds(h.state(), &mut renderer));
    assert_eq!(status_of(h.state(), FIRST), "Ready");
    assert_eq!(status_of(h.state(), SECOND), "Remote");
}

#[test]
fn load_more_keeps_the_place_and_adds_a_later_song_without_a_credit() {
    let (mut f, _renderer) = heard("more");
    let wav = f.dir.join("later.wav");
    std::fs::copy(f.dir.join("local.wav"), &wav).unwrap();
    let h = &mut f.h;
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = asked.clone();
    let later = "eeeeeeee-0000-4000-8000-000000000005";
    h.state_mut().engineer.studio.play_with(move |request| {
        log.lock().unwrap().push(request.clone());
        Ok(match request["op"].as_str().unwrap() {
            "suno_library" if request["cursor"] == "two" => json!({"ok":true,"songs":[
                {"id":FIRST,"title":"Night Bus","status":"complete"},
                {"id":later,"title":"Page Two","status":"complete"}],"next_cursor":"three"}),
            "suno_library" => json!({"ok":true,"songs":[],"next_cursor":null}),
            "suno_play" => json!({"ok":true,"path":wav}),
            op => panic!("{op} was never asked for"),
        })
    });
    let app = h.state_mut();
    app.engineer.explorer.remote.cursor = json!("two");
    app.engineer.explorer.remote.message = app.engineer.explorer.remote.count();
    app.engineer.explorer.rebuild(&mut app.browser, &app.engineer.studio);
    h.run();
    assert_eq!(h.state().browser.studio.message, "4 songs loaded · more available");
    h.get_by_label("Browser Night Bus · Version 2").click();
    h.run();
    h.get_by_label("Load more").click_accesskit();
    h.step();
    h.step();
    until(h, "the second page arrives", |app| app.engineer.explorer.remote.songs.len() == 5);
    h.run();
    assert_eq!(chosen(h).as_deref(), Some(SECOND), "the selection stays");
    assert_eq!(h.state().browser.studio.message, "5 songs loaded · more available");

    // From the keyboard too: Down past the last song.
    for _ in 0..3 {
        h.key_press(egui::Key::ArrowDown);
        h.run();
    }
    assert_eq!(chosen(h).as_deref(), Some(later));
    assert_eq!(asked.lock().unwrap().len(), 1, "reaching the last song asks for nothing yet");
    h.key_press(egui::Key::ArrowDown);
    h.step();
    h.step();
    until(h, "the last page arrives", |app| app.browser.studio.message == "5 songs · all loaded");
    h.run();
    assert!(h.query_by_label("Load more").is_none() && !h.state().browser.studio.details);

    h.state_mut().browser.scroll = 10_000.;
    h.run();
    h.get_by_label("Browser Page Two").click();
    h.run();
    h.get_by_label("Add to arrangement · WAV").click();
    h.step();
    h.step();
    until(h, "the later song is in the project", |app| app.session().unwrap().has_unsaved_changes());
    let app = h.state();
    assert_eq!(status_of(app, later), "Ready");
    assert_eq!(app.session().unwrap().project().tracks.len(), blank_project().tracks.len() + 1);
    assert!(app.browser.previewing.is_none(), "adding does not start a preview");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 3);
    assert_eq!(asked[2], json!({"op":"suno_play","audio_id":later,"format":"wav"}), "the free request, once");
}

#[test]
fn a_refused_add_changes_nothing_and_is_not_kept_for_later() {
    let (mut f, _renderer) = heard("refused-add");
    let h = &mut f.h;
    h.state_mut()
        .engineer
        .studio
        .play_with(|_| Ok(json!({"ok":false,"code":"audio_locked","message":"Needs 1 credit. No credit used."})));
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    h.get_by_label("Add to arrangement · MP3").click();
    h.step();
    until(h, "the refusal shows", |app| status_of(app, FIRST) == "Needs credit");
    h.run();
    let app = h.state_mut();
    assert!(app.engineer.explorer.adding.is_none());
    assert!(!app.session().unwrap().has_unsaved_changes());
    assert!(app.take_suno_audio_choice().is_none(), "a credit is only ever offered, never asked for by Add");
    assert!(h.query_by_label_contains("Add to arrangement").is_none());
}

/// Silence as MPEG-1 Layer III at 48 kHz and 128 kb/s.
fn write_mp3(path: &std::path::Path) {
    let mut frame = [0u8; 384];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x94, 0]);
    std::fs::write(path, frame.repeat(40)).unwrap();
}

/// The audio files of the clips in the project's arrangement, by type.
fn added(app: &App) -> Vec<String> {
    let project = app.session().unwrap().project();
    let mut formats = Vec::new();
    for clip in project.arrangement.lanes.iter().flat_map(|lane| &lane.clips) {
        for lane in &project.content(clip.content).unwrap().lanes {
            if let suhina_engine::model::LaneData::Audio(region) = &lane.data {
                formats.push(std::path::Path::new(&region.file).extension().unwrap().to_str().unwrap().to_owned());
            }
        }
    }
    formats.sort();
    formats
}

fn tracks(app: &App) -> usize {
    app.session().unwrap().project().tracks.len() - blank_project().tracks.len()
}

#[test]
fn a_song_here_as_mp3_is_added_as_either_type_and_a_refused_wav_adds_nothing() {
    let (mut f, _renderer) = heard("formats");
    let (mp3, wav) = (f.dir.join("song.mp3"), f.dir.join("song.wav"));
    write_mp3(&mp3);
    std::fs::copy(f.dir.join("local.wav"), &wav).unwrap();
    let h = &mut f.h;
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = asked.clone();
    h.state_mut().engineer.studio.play_with(move |request| {
        let mut log = log.lock().unwrap();
        log.push(request);
        Ok(match log.len() {
            1 => json!({"ok":false,"code":"format_unavailable","format":"wav","message":"No WAV on this plan."}),
            _ => json!({"ok":true,"path":wav,"format":"wav"}),
        })
    });
    let app = h.state_mut();
    app.engineer.explorer.remote.songs[0]["path"] = json!(mp3);
    app.engineer.explorer.rebuild(&mut app.browser, &app.engineer.studio);
    h.run();
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    h.get_by_label("Browser Night Bus · Version 1").click_secondary();
    h.run();
    h.get_by_label("Add to arrangement · WAV").click();
    h.step();
    until(h, "the refusal is told", |app| app.browser.studio.message == "No WAV on this plan.");
    h.run();
    assert_eq!(tracks(h.state()), 0, "the MP3 that is here is not added instead");
    assert_eq!(status_of(h.state(), FIRST), "Ready", "the MP3 is still here");
    assert_eq!(chosen(h).as_deref(), Some(FIRST));

    // The type that is here needs no worker.
    let add = |h: &mut Harness<'_, App>, action| {
        let key = h.state().browser.selected[0].key.clone();
        h.state_mut().browser.studio.action = Some((action, key));
        h.step();
    };
    add(h, "add_mp3");
    until(h, "the MP3 is in the project", |app| tracks(app) == 1);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(added(h.state()), ["mp3"]);

    add(h, "add_wav");
    until(h, "the WAV is in the project", |app| tracks(app) == 2);
    assert_eq!(added(h.state()), ["mp3", "wav"]);
    assert_eq!(chosen(h).as_deref(), Some(FIRST), "the same song stays selected as its file changes type");
    let request = json!({"op":"suno_play","audio_id":FIRST,"format":"wav"});
    assert_eq!(*asked.lock().unwrap(), [request.clone(), request]);
}

#[test]
fn a_worker_that_ignores_the_choice_is_not_believed() {
    let (mut f, _renderer) = heard("old-worker");
    let mp3 = f.dir.join("song.mp3");
    write_mp3(&mp3);
    let h = &mut f.h;
    h.state_mut().engineer.studio.play_with(move |_| Ok(json!({"ok":true,"path":mp3})));
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    h.get_by_label("Add to arrangement · WAV").click();
    h.step();
    until(h, "the wrong type is refused", |app| status_of(app, FIRST) == "No WAV");
    h.run();
    assert!(!h.state().session().unwrap().has_unsaved_changes());
    assert!(h.query_by_label("Add to arrangement · MP3").is_some(), "the other type is a new choice");
}

#[test]
fn an_existing_stem_is_listed_and_added_as_wav_and_create_sends_nothing() {
    let (mut f, _renderer) = heard("stem-format");
    let wav = f.dir.join("drums.wav");
    std::fs::copy(f.dir.join("local.wav"), &wav).unwrap();
    let stem = "eeeeeeee-0000-4000-8000-000000000005";
    let group = "ffffffff-0000-4000-8000-000000000006";
    let h = &mut f.h;
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = asked.clone();
    h.state_mut().engineer.studio.play_with(move |request| {
        log.lock().unwrap().push(request.clone());
        Ok(match request["op"].as_str().unwrap() {
            "suno_stems" => json!({"ok":true,"status":"complete","message":"Split","songs":[
                {"id":stem,"audio_id":stem,"title":"Take 1 / drums","take":"1","part":"drums",
                    "source_id":FIRST,"group_id":group,"status":"complete","path":null}]}),
            "suno_play" => json!({"ok":true,"path":wav,"format":"wav"}),
            op => panic!("{op} was never asked for"),
        })
    });

    // Create stages the song as a reference in the editor. No worker runs.
    let key = format!("{REMOTE_SONG}{FIRST}");
    let app = h.state_mut();
    app.engineer.studio.create_from_browser(FIRST, "Night Bus", "create").unwrap();
    let draft = app.engineer.studio.generation_snapshot();
    assert_eq!(draft["editor"]["suno"]["reference_audio_ids"], json!([FIRST]));
    assert_eq!((&draft["job"], &draft["pending"]), (&Value::Null, &json!(false)));
    assert!(asked.lock().unwrap().is_empty());

    app.engineer.explorer.remote.songs[0]["group_ids"] = json!([group]);
    app.engineer.explorer.rebuild(&mut app.browser, &app.engineer.studio);
    app.browser.studio.action = Some(("stems", key));
    h.step();
    until(h, "the split is listed", |app| app.browser.studio.songs.values().any(|id| id == stem));
    h.run();
    h.get_by_label("Browser Take 1 / drums").click();
    h.run();
    // The same choice over MCP, which names the listed ID and the type.
    let app = h.state_mut();
    assert!(app.explorer_command("studio.browser.add", &json!({"id":FIRST,"format":"wav"})).is_err(), "not listed");
    assert!(app.explorer_command("studio.browser.add", &json!({"id":stem})).is_err(), "no type named");
    let reply = app.explorer_command("studio.browser.add", &json!({"id":stem,"format":"wav"})).unwrap();
    assert_eq!(reply["rows"][0]["id"], stem);
    until(h, "the stem is in the project", |app| tracks(app) == 1);
    assert_eq!(added(h.state()), ["wav"]);
    let reply = h.state_mut().explorer_command("studio.browser.list", &json!({})).unwrap();
    assert_eq!((&reply["rows"][0]["format"], &reply["rows"][0]["status"]), (&json!("wav"), &json!("Ready")));
    assert_eq!(
        *asked.lock().unwrap(),
        [
            json!({"op":"suno_stems","audio_id":FIRST,"group_id":group}),
            json!({"op":"suno_play","audio_id":stem,"format":"wav"})
        ]
    );
}

#[test]
fn an_empty_page_still_offers_the_next_one() {
    let mut f = fixture("empty", BrowserView::List, 224);
    let app = f.h.state_mut();
    let e = &mut app.engineer.explorer;
    e.remote.receive(&json!({"ok":true,"songs":[],"next_cursor":"next"}));
    e.rebuild(&mut app.browser, &app.engineer.studio);
    f.h.run();
    let button = f.h.get_by_label("Load more").rect();
    assert!(button.width() > 80. && button.height() >= 20., "{button:?}");
    assert_eq!(f.h.state().browser.studio.message, "No matches so far. Load more to keep looking.");
}

#[test]
fn choosing_something_else_or_stopping_keeps_a_late_song_silent() {
    let (mut f, _renderer) = heard("late");
    let wav = f.dir.join("late.wav");
    std::fs::copy(f.dir.join("local.wav"), &wav).unwrap();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    let h = &mut f.h;
    h.state_mut().engineer.studio.play_with(move |request| {
        gate.lock().unwrap().recv().unwrap();
        if request["audio_id"] == FIRST {
            return Ok(json!({"ok":true,"path":wav}));
        }
        Err("stopped".into())
    });
    h.get_by_label("Browser Night Bus · Version 1").click();
    h.run();
    h.get_by_label("Play song").click();
    h.step();
    h.get_by_label("Browser Night Bus · Version 2").click();
    h.step();
    h.step();
    assert!(h.state().engineer.studio.play_wanted().is_none());
    // The second waits for the running one: never two workers.
    h.get_by_label("Play song").click();
    h.step();
    assert_eq!(h.state().engineer.studio.play_wanted(), Some(SECOND));
    release.send(()).unwrap();
    until(h, "the late song is listed as local", |app| status_of(app, FIRST) == "Ready");
    assert_eq!(chosen(h).as_deref(), Some(SECOND));
    assert!(h.state().browser.previewing.is_none() && !h.state().browser.preview_pending());
    release.send(()).unwrap();
    until(h, "a lost worker is reported", |app| app.engineer.studio.play_wanted().is_none());
    h.step();
    let key = format!("{REMOTE_SONG}{SECOND}");
    assert!(h.state().browser.studio.notes[&key].why.contains("Try again"));
    assert_eq!(status_of(h.state(), SECOND), "Remote", "it can be asked for again");
}

/// Pictures for a person to look at: `SUNO_ROWS_SHOTS=<folder> cargo test … -- --ignored`.
#[test]
#[ignore = "writes pictures for a visual check"]
fn pictures_of_every_view() {
    let Some(out) = std::env::var_os("SUNO_ROWS_SHOTS").map(std::path::PathBuf::from) else { return };
    for (view, width) in [
        (BrowserView::List, 420),
        (BrowserView::Detail, 420),
        (BrowserView::Wave, 420),
        (BrowserView::Wave, 224),
        (BrowserView::Image, 420),
    ] {
        let mut f = fixture("shots", view, width);
        let app = f.h.state_mut();
        app.engineer.explorer.remote.cursor = json!("next");
        app.engineer.explorer.remote.message = app.engineer.explorer.remote.count();
        app.engineer.explorer.rebuild(&mut app.browser, &app.engineer.studio);
        f.h.get_by_label("Browser Night Bus · Version 1").click();
        f.h.run();
        f.h.render().unwrap().save(out.join(format!("{}-{width}.png", view.title()))).unwrap();
        f.h.get_by_label("Show song details").click();
        f.h.run();
        f.h.render().unwrap().save(out.join(format!("{}-{width}-details.png", view.title()))).unwrap();
    }
}

#[test]
fn suno_disclosure_toggles_only_linked_stems_without_starting_playback() {
    for view in [BrowserView::List, BrowserView::Wave, BrowserView::Detail, BrowserView::Image] {
        let mut f = fixture("fold", view, 360);
        let h = &mut f.h;
        let app = h.state_mut();
        let e = &mut app.engineer.explorer;
        e.remote.songs.push(json!({"id":"drum-id","title":"Night Bus","source_id":FIRST,"part":"Drums"}));
        e.rebuild(&mut app.browser, &app.engineer.studio);
        h.run();
        assert!(h.query_by_label("Browser Drums").is_none());
        h.get_by_label("Show stems for Night Bus · Version 1").click();
        h.run();
        assert!(chosen(h).is_none());
        assert!(h.state().engineer.explorer.awaiting.is_none());
        h.get_by_label("Browser Drums").click();
        h.run();
        assert_eq!(chosen(h).as_deref(), Some("drum-id"));
        h.get_by_label("Hide stems for Night Bus · Version 1").click();
        h.run();
        assert!(h.query_by_label("Browser Drums").is_none());
        assert!(chosen(h).is_none());
    }
}

#[test]
fn local_stem_keeps_its_file_and_selection_when_the_parent_arrives() {
    let mut f = fixture("stem-page", BrowserView::Wave, 360);
    let app = f.h.state_mut();
    let e = &mut app.engineer.explorer;
    let local = &mut e.remote.songs[3];
    local["part"] = json!("Bass");
    local["source_id"] = json!("late");
    local["group_id"] = json!("split");
    local["take"] = json!("1");
    e.rebuild(&mut app.browser, &app.engineer.studio);
    let item = app.browser.studio.entries[3].item.clone();
    assert_eq!(item.kind, ItemKind::Sample);
    assert_eq!(item.name, "Bass");
    assert!(app.browser.studio.stems.contains_key(&item.key));
    app.browser.select(vec![item.clone()]);
    e.remote.songs.push(json!({"id":"late","title":"Late song"}));
    e.rebuild(&mut app.browser, &app.engineer.studio);
    f.h.run();
    f.h.get_by_label("Hide stems for Late song");
    f.h.get_by_label("Browser Bass");
    assert_eq!(chosen(&f.h).as_deref(), Some("dddddddd-4"));
    assert_eq!(f.h.state().browser.selected[0].path(), item.path());
}
