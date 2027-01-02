// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The first run on made-up answers. No test starts a worker, reaches the network, reads this
//! computer's models or touches a stored key.
use super::service::{Ask, State};
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::{path::PathBuf, sync::atomic::Ordering};
use suhina_session::{Player, blank_project};

/// A settings folder of its own, gone with the test.
struct Profile(PathBuf);

impl Profile {
    fn new() -> Self {
        let mut id = [0; 16];
        getrandom::fill(&mut id).unwrap();
        let path = std::env::temp_dir().join(format!("first-run-{:032x}", u128::from_le_bytes(id)));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SIZES: [(f32, f32); 5] = [(290., 490.), (640., 330.), (777., 520.), (1280., 800.), (1440., 900.)];

fn studio() -> App {
    let mut app = App::new();
    app.engineer.studio_enabled = true;
    app
}

/// The bar with the guide over a stand-in for the editor.
fn bar(app: App, size: (f32, f32)) -> Harness<'static, App> {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(size).build_ui_state(
        |ui, a: &mut App| {
            a.frame_ctx = Some(ui.ctx().clone());
            a.poll_demo();
            if a.session().is_some() {
                a.studio_navigation(ui, "Example", "120 BPM");
            } else {
                a.start_guide(ui);
            }
        },
        app,
    );
    crate::kit::theme::install(&h.ctx);
    h.run_steps(3);
    h
}

fn guide_app(page: Page) -> App {
    let mut app = studio();
    app.set_session(Session::new(blank_project()), &[]);
    app.engineer.workspace.guide.show(page);
    app.engineer.workspace.guide.stems.assume(false);
    app
}

fn on(page: Page, size: (f32, f32)) -> Harness<'static, App> {
    let mut app = guide_app(page);
    if page == Page::Splice {
        app.engineer.workspace.guide.splice.pending_test_scan()();
    }
    bar(app, size)
}

/// A harness in a profile of its own, for what writes files.
fn saved(profile: &Profile, size: (f32, f32)) -> Harness<'static, App> {
    let mut app = studio();
    app.set_file_library(suhina_library::Library::new(Some(profile.0.clone())));
    bar(app, size)
}

fn guide<'a>(h: &'a mut Harness<'_, App>) -> &'a mut Guide {
    &mut h.state_mut().engineer.workspace.guide
}

fn press(h: &mut Harness<'_, App>, label: &str) {
    let node = h.get_by_label(label);
    node.scroll_to_me();
    h.run_steps(3);
    h.get_by_label(label).click();
    h.run_steps(4);
}

fn shown(h: &Harness<'_, App>, label: &str) -> bool {
    h.query_by_label(label).is_some()
}

fn says(h: &Harness<'_, App>, part: &str) -> bool {
    h.query_by_label_contains(part).is_some()
}

/// What the guide asked the worker, answered with `reply`.
fn answer(h: &mut Harness<'_, App>, reply: Value) -> Ask {
    let (ask, tx) = guide(h).line.wire.take().expect("a request");
    let _ = tx.send(reply);
    h.run_steps(4);
    ask
}

fn is_ask(ask: &Ask, wanted: &Ask) {
    // A key must not reach a failed test's output, so `Ask` has no Debug.
    assert!(ask == wanted, "another request");
}

fn opened(h: &Harness<'_, App>) -> Vec<String> {
    let mut out = Vec::new();
    for command in &h.output().platform_output.commands {
        match command {
            egui::OutputCommand::OpenUrl(open) => out.push(open.url.clone()),
            egui::OutputCommand::CopyText(text) => out.push(text.clone()),
            _ => {}
        }
    }
    out
}

fn steps(states: &[(&str, &str)]) -> Value {
    let steps: Vec<_> =
        states.iter().map(|(id, state)| json!({"id":id,"state":state,"title":id,"detail":"","action":{}})).collect();
    json!({"engine":true,"steps":steps})
}

/// Gives the open project a player that needs no device.
fn software_player(app: &mut App) -> suhina_engine::Renderer {
    let session = app.projects.session_mut(None).unwrap();
    let mut renderer =
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_session::devices())
            .unwrap();
    session.attach_player(Player::new(renderer.controller(), None));
    renderer
}

fn loudness(renderer: &mut suhina_engine::Renderer) -> f32 {
    let mut sum = 0.;
    for _ in 0..200 {
        let mut block = [0.0f32; 1024];
        renderer.process(&mut block);
        sum += block.iter().map(|x| x * x).sum::<f32>();
    }
    sum
}

#[test]
fn the_invitation_is_optional_kept_and_the_guide_stays_in_reach() {
    let mut app = studio();
    app.set_session(Session::new(blank_project()), &[]);
    let mut h = bar(app, (850., 490.));
    assert!(shown(&h, "Play the demo song") && shown(&h, "Start my own song"));
    press(&mut h, "Not now");
    assert!(!shown(&h, "Play the demo song"));
    let settings = crate::settings::Settings::from_text(&h.state().settings.to_text()).0;
    assert!(settings.studio_guide_seen && !settings.agents);
    press(&mut h, "Setup guide");
    assert!(shown(&h, "What would you like to do first? You need no account for either."));
    assert_eq!(guide(&mut h).page, Page::Music);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!guide(&mut h).open && !guide(&mut h).line.busy());
}

/// The way of someone who never used a music program: one press to sound, one to an edit.
#[test]
fn the_demo_is_heard_edited_and_put_back_in_a_press_each() {
    let profile = Profile::new();
    let mut h = saved(&profile, (900., 600.));
    h.state_mut().first_choice(true);
    h.run_steps(2);
    assert!(says(&h, "Making Night Signal"), "it says what it is doing");
    h.state_mut().wait_demo();
    h.run_steps(3);
    assert_eq!(h.state().session().unwrap().project().tracks.len(), 6);
    assert!(h.state().engineer.workspace.view == View::Arrangement, "the ordinary editor");
    // Without a sound output that is said, with the way to one.
    assert!(says(&h, "No sound output is open") && shown(&h, "Choose audio output…"));

    // It plays by itself as soon as there is one: the first press asked for music.
    let mut renderer = software_player(h.state_mut());
    h.run_steps(3);
    let before = loudness(&mut renderer);
    assert!(before > 0.1, "it sounds, with no further press");
    h.run_steps(3);
    assert!(says(&h, "Step 2 of 3"));
    press(&mut h, "Mute the melody");
    let signal = |h: &Harness<'_, App>| {
        let p = h.state().session().unwrap().project();
        p.tracks.iter().find(|t| t.name == "Signal").and_then(|t| t.channel).and_then(|c| p.channel(c)).unwrap().mute
    };
    assert!(signal(&h));
    h.run_steps(3);
    assert!(says(&h, "Step 3 of 3"));
    // Putting the edit back is the main action, and then the way on is.
    let (undo, extras) = (h.get_by_label("Undo my edit").rect(), h.get_by_label("Set up extras").rect());
    assert!(undo.right() <= extras.left() && says(&h, "Undo takes the last change back."));
    press(&mut h, "Undo my edit");
    assert!(!signal(&h));
    assert!(says(&h, "Step 3 of 3. The melody is back.") && !shown(&h, "Undo my edit"));
    press(&mut h, "Set up extras");
    assert!(guide(&mut h).page == Page::Stems && guide(&mut h).open);
    assert!(!guide(&mut h).line.busy() && !guide(&mut h).stems.loading(), "nothing was started or asked");
}

/// The first page says what each way holds, and the demo's words stand right above its button.
#[test]
fn beta5_guide_describes_the_actual_song() {
    let h = on(Page::Music, (900., 600.));
    assert!(!says(&h, "Keys and drums are ready."));
    let mut app = studio();
    app.set_session(App::starter_session(false).unwrap(), &[]);
    app.typing.on = false;
    let mut h = bar(app, (900., 600.));
    press(&mut h, "Start my own song");
    assert!(says(&h, "Your instruments are ready."));
    assert!(!EDIT.contains("bass"));
}

#[test]
fn the_first_page_says_what_is_ready_beside_each_button() {
    for size in SIZES {
        let h = on(Page::Music, size);
        let note = h.get_by_label_contains("You can change it with one click.").rect();
        let button = h.get_by_label("Play the demo song").rect();
        let gap = button.top() - note.bottom();
        assert!((0. ..16.).contains(&gap) && button.bottom() < size.1, "{size:?}: {note:?} {button:?}");
        assert!(says(&h, "Add a starter beat or your own audio files."));
    }
    // A fresh starter session still supplies both instruments.
    let song = App::starter_session(false).unwrap();
    let names: Vec<_> = song.project().tracks.iter().take(2).map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Keys", "Drums"]);
    assert!(song.project().channels.iter().filter(|c| !c.devices.is_empty()).count() >= 2);
}

/// Any edit of their own counts as the step, not only the button's.
#[test]
fn an_edit_made_in_the_editor_finishes_the_step_and_the_demo_is_not_made_twice() {
    let profile = Profile::new();
    let mut h = saved(&profile, (900., 600.));
    h.state_mut().first_choice(true);
    h.run_steps(2);
    h.state_mut().wait_demo();
    h.run_steps(3);
    press(&mut h, "Go on without sound");
    h.state_mut().run(&crate::kit::widgets::Action::new("track.setVolume", json!({"tracks":["Kick"],"db":-6.})));
    h.run_steps(3);
    assert!(says(&h, "Step 3 of 3. You edited a song. Undo takes the last change back."));
    press(&mut h, "Undo my edit");
    assert!(says(&h, "Your change is undone."));
    press(&mut h, "Done");
    assert!(!says(&h, "Step "));
    let tabs = h.state().projects.ids().len();
    h.state_mut().first_choice(true);
    h.run_steps(3);
    assert!(says(&h, "Step 1 of 3"));
    assert_eq!(h.state().projects.ids().len(), tabs, "the open demo is used again");
}

#[test]
fn a_demo_that_cannot_be_made_brings_the_choice_back_with_the_reason() {
    let mut app = studio();
    app.set_file_library(suhina_library::Library::new(None));
    let mut h = bar(app, (640., 330.));
    h.state_mut().first_choice(true);
    h.run_steps(4);
    assert!(guide(&mut h).open && guide(&mut h).page == Page::Music);
    h.get_by_label("No local settings folder");
    assert!(shown(&h, "Play the demo song") && shown(&h, "Start my own song"));
    press(&mut h, "Start my own song");
    assert!(h.state_mut().take_new_request().is_some());
}

#[test]
fn a_song_of_ones_own_starts_with_a_beat() {
    let profile = Profile::new();
    let mut h = saved(&profile, (900., 600.));
    h.state_mut().first_choice(false);
    h.run_steps(3);
    assert!(!says(&h, "Step "), "it waits for the project");
    // What the desktop does with the request.
    assert!(h.state_mut().take_new_request().is_some());
    h.state_mut().set_session(Session::new(blank_project()), &[]);
    h.run_steps(3);
    assert!(says(&h, "Step 1 of 3"));
    press(&mut h, "Add a starter beat");
    h.state_mut().wait_beat();
    h.run_steps(3);
    let p = h.state().session().unwrap().project();
    assert_eq!(p.transport.tempo_bpm, 132.);
    assert_eq!(p.arrangement.lanes.iter().map(|l| l.clips.len()).sum::<usize>(), 1);
    let mut renderer = software_player(h.state_mut());
    h.run_steps(3);
    assert!(says(&h, "Step 2 of 3"));
    press(&mut h, "Play my song");
    assert!(loudness(&mut renderer) > 0.1);
    h.run_steps(3);
    assert!(says(&h, "Step 3 of 3"));
}

/// A new song comes with keys and drums, so it is not called empty.
#[test]
fn a_song_with_instruments_is_ready_to_play() {
    let mut app = studio();
    app.set_session(App::starter_session(false).unwrap(), &[]);
    app.starter_opened();
    let mut h = bar(app, (850., 490.));
    press(&mut h, "Start my own song");
    assert!(h.state_mut().take_new_request().is_none());
    assert!(says(&h, "Your song is ready. Play the keys A to K") && !says(&h, "Your song is empty"));
    assert!(shown(&h, "Add a starter beat"));
}

#[test]
fn a_song_uses_the_empty_project_on_screen_and_leaves_one_with_work_alone() {
    let mut app = studio();
    app.set_session(Session::new(blank_project()), &[]);
    let mut h = bar(app, (850., 490.));
    press(&mut h, "Start my own song");
    assert!(h.state_mut().take_new_request().is_none());
    assert!(says(&h, "Your song is empty"));
    let mut app = studio();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let mut h = bar(app, (850., 490.));
    press(&mut h, "Start my own song");
    assert!(h.state_mut().take_new_request().is_some());
    assert!(!says(&h, "Step "), "the open song gets no steps");
}

#[test]
fn the_stem_model_is_chosen_beside_its_terms_and_nothing_loads_before_the_button() {
    let mut h = on(Page::Stems, (740., 490.));
    let tick = h.get_by_label("Stem splitting · 166 MB").rect();
    let terms = crate::app::separation::TERMS_TEXT;
    assert!(terms.contains("only for scientific purposes") && terms.contains("not under the MIT license"));
    let words = h.get_by_label(terms).rect();
    let button = h.get_by_label(crate::app::separation::DOWNLOAD).rect();
    assert!(tick.bottom() <= words.top() && words.bottom() <= button.top(), "choice, terms, button");
    assert!(!guide(&mut h).stems.loading());
    // One press takes it off, the terms stay, and there is a way on.
    press(&mut h, "Stem splitting · 166 MB");
    assert!(shown(&h, terms) && !shown(&h, crate::app::separation::DOWNLOAD));
    press(&mut h, "Continue without it");
    assert!(guide(&mut h).page == Page::Connections && !guide(&mut h).stems.loading());
    press(&mut h, "Back");
    press(&mut h, "Stem splitting · 166 MB");
    press(&mut h, crate::app::separation::DOWNLOAD);
    assert!(guide(&mut h).stems.loading());
}

#[test]
fn the_download_goes_on_behind_the_music_and_can_be_canceled() {
    let mut h = on(Page::Stems, (740., 490.));
    let (tx, cancel, progress) = guide(&mut h).stems.feed();
    progress.store(40, Ordering::Relaxed);
    h.run_steps(3);
    h.get_by_label("Downloading stem splitting · 40% of 166 MB");
    press(&mut h, "Close guide");
    assert!(!guide(&mut h).open && guide(&mut h).stems.loading());
    h.get_by_label("Downloading stem splitting · 40% of 166 MB");
    assert!(!h.state().dialog_holds_actions(), "the editor and its keys are free");
    h.state_mut().open_separation(None);
    h.run_steps(2);
    assert!(h.state().stem_model_coming());
    h.state_mut().separation.open = false;
    h.run_steps(2);
    let rect = h.get_by_label("Cancel download").rect();
    assert!(rect.right() <= 740., "it wraps into the window: {rect:?}");
    press(&mut h, "Cancel download");
    assert!(cancel.load(Ordering::Relaxed));
    h.get_by_label("Canceling the download…");
    tx.send(Err("Download canceled".into())).unwrap();
    h.run_steps(3);
    assert!(!guide(&mut h).stems.loading() && !says(&h, "download"), "no error for what was asked for");
}

#[test]
fn an_offline_download_says_so_and_is_tried_again() {
    let mut h = on(Page::Stems, (740., 490.));
    let (tx, ..) = guide(&mut h).stems.feed();
    tx.send(Err("Model download failed (exit code: 6). Retry or use Browse.".into())).unwrap();
    h.run_steps(4);
    assert!(says(&h, "No connection to the download server"));
    // Closed, the strip keeps the way to try again.
    press(&mut h, "Close guide");
    assert!(says(&h, "No connection to the download server"));
    press(&mut h, "Try the download again");
    assert!(guide(&mut h).stems.loading() && !says(&h, "No connection"));
    let (tx, ..) = guide(&mut h).stems.feed();
    tx.send(Ok(())).unwrap();
    h.run_steps(4);
    assert!(guide(&mut h).stems.ready());
    h.get_by_label("Stem splitting is ready.");
    h.get_by_label("Split the demo");
    press(&mut h, "Not now");
    assert!(!says(&h, "Stem splitting is ready"));
}

fn finish_split(h: &mut Harness<'_, App>) {
    guide(h).stems.finish_work();
    h.run_steps(3);
}

/// The models' own window adds and removes the model too. The guide says what is there when its
/// page is entered again and when that window is done, and an old answer never undoes a download.
#[test]
fn the_guide_notices_a_model_installed_or_removed_elsewhere() {
    let mut h = on(Page::Stems, (740., 490.));
    assert!(shown(&h, crate::app::separation::DOWNLOAD));
    guide(&mut h).stems.disk = true;
    press(&mut h, "Skip");
    press(&mut h, "Back");
    assert!(shown(&h, "Split the demo") && !shown(&h, crate::app::separation::DOWNLOAD));
    guide(&mut h).stems.disk = false;
    h.state_mut().engineer.stem_models_changed();
    h.run_steps(3);
    assert!(shown(&h, crate::app::separation::DOWNLOAD) && !shown(&h, "Split the demo"));
    // The disk was read before the download ended.
    h.state_mut().engineer.stem_models_changed();
    let (tx, ..) = guide(&mut h).stems.feed();
    tx.send(Ok(())).unwrap();
    guide(&mut h).stems.disk = true;
    h.run_steps(4);
    assert!(guide(&mut h).stems.ready());
}

/// Neither demo is saved into the hidden folder it was made in: the first Save asks where, for both
/// at once, and a project saved elsewhere saves there from then on.
#[test]
fn the_first_save_of_either_demo_asks_for_a_place() {
    let profile = Profile::new();
    let mut h = saved(&profile, (900., 600.));
    let (mix, _tx, _) = splitting(&mut h);
    h.state_mut().request_night_signal();
    h.run_steps(2);
    h.state_mut().wait_demo();
    h.run_steps(2);
    let song = h.state().projects.active().unwrap();
    assert_ne!(mix, song);
    for id in [song, mix] {
        let app = h.state_mut();
        app.projects.switch(id).unwrap();
        let hidden = app.session().unwrap().source().unwrap().to_owned();
        let before = std::fs::read(&hidden).unwrap();
        app.run(&crate::kit::widgets::Action::new("transport.setTempo", json!({"bpm":99})));
        app.save_active(false);
        assert!(app.save_prompt.take().is_some(), "{}", hidden.display());
        assert_eq!(std::fs::read(&hidden).unwrap(), before, "nothing was written");
        let mine = profile.0.join(format!("Mine {}.p1proj", id.0));
        app.projects.execute("project.save", &json!({"path": mine})).unwrap();
        app.save_active(false);
        assert!(app.save_prompt.is_none(), "it has a place now");
    }
}

/// The whole split on the generated mix with the built-in model, which needs no download.
#[test]
fn the_demo_split_adds_its_stems_as_one_edit_and_never_while_it_plays() {
    let profile = Profile::new();
    let mut h = saved(&profile, (900., 600.));
    guide(&mut h).stems.assume(true);
    guide(&mut h).stems.model = Some("band-splitter");
    guide(&mut h).show(Page::Stems);
    h.run_steps(3);
    press(&mut h, "Split the demo");
    assert!(!guide(&mut h).open, "the timeline is in sight");
    finish_split(&mut h);
    let tracks = |h: &Harness<'_, App>| h.state().session().unwrap().project().tracks.len();
    assert_eq!(tracks(&h), 1, "the mix on its own");
    // Listening meanwhile does not lose the stems: they wait for the stop.
    let mut renderer = software_player(h.state_mut());
    let run = |h: &mut Harness<'_, App>, id: &'static str| {
        h.state_mut().run(&crate::kit::widgets::Action::new(id, json!({})));
    };
    run(&mut h, "transport.play");
    assert!(loudness(&mut renderer) > 0.1);
    finish_split(&mut h);
    assert_eq!(tracks(&h), 1);
    assert!(says(&h, "Stop playback to put them on the timeline"));
    run(&mut h, "transport.stop");
    loudness(&mut renderer);
    h.run_steps(4);
    assert_eq!(tracks(&h), 4, "the mix and the three bands");
    let clips = |h: &Harness<'_, App>| {
        let lanes = &h.state().session().unwrap().project().arrangement.lanes;
        lanes.iter().flat_map(|l| &l.clips).map(|c| (c.enabled, c.length)).collect::<Vec<_>>()
    };
    let lengths = clips(&h);
    assert_eq!(lengths.iter().filter(|c| c.0).count(), 3, "the source is muted, so nothing plays twice");
    assert!(lengths.iter().all(|c| c.1 == lengths[0].1), "aligned with the mix");
    press(&mut h, "Undo split");
    assert_eq!((tracks(&h), clips(&h)[0].0), (1, true));
    press(&mut h, "Redo split");
    assert_eq!(tracks(&h), 4);
}

/// A demo mix open in its tab, its split under way until the test answers.
fn splitting(
    h: &mut Harness<'_, App>,
) -> (
    suhina_session::ProjectId,
    std::sync::mpsc::Sender<Result<suhina_session::SeparationResult, String>>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    guide(h).stems.model = Some("band-splitter");
    let ctx = h.ctx.clone();
    h.state_mut().split_demo(&ctx);
    finish_split(h);
    let (id, identity) = h.state().studio_target().unwrap();
    let id = suhina_session::ProjectId(id);
    let (tx, cancel) = guide(h).stems.feed_split(id, identity);
    h.run_steps(2);
    (id, tx, cancel)
}

#[test]
fn a_canceled_split_stops_and_adds_nothing() {
    let profile = Profile::new();
    let mut h = saved(&profile, (900., 600.));
    let (_, _tx, cancel) = splitting(&mut h);
    press(&mut h, "Cancel split");
    assert!(cancel.load(Ordering::Relaxed));
    assert_eq!(h.state().session().unwrap().project().tracks.len(), 1);
    assert!(!shown(&h, "Cancel split"));
}

/// Closing the demo's tab stops the model at once. Looking at another tab does not.
#[test]
fn closing_the_split_demo_stops_the_work_and_switching_tabs_does_not() {
    let profile = Profile::new();
    let mut h = saved(&profile, (900., 600.));
    let (id, _tx, cancel) = splitting(&mut h);
    let other = h.state_mut().projects.add(Session::new(blank_project()), None).unwrap();
    h.state_mut().projects.switch(other).unwrap();
    h.run_steps(3);
    assert!(!cancel.load(Ordering::Relaxed) && shown(&h, "Cancel split"));
    h.state_mut().projects.close(id).unwrap();
    h.run_steps(3);
    assert!(cancel.load(Ordering::Relaxed), "the model stops before it finished");
    assert!(says(&h, "tab was closed") && shown(&h, "Split the demo"), "and there is a way to try again");
}

/// The real model on this computer: four stems from the demo.
/// `APPDATA=<folder holding Suhina/models> cargo test … -- --ignored the_real_model`.
#[test]
#[ignore = "needs the HTDemucs model in the settings folder and takes minutes"]
fn the_real_model_splits_the_demo_into_four_stems() {
    let profile = Profile::new();
    let mut app = studio();
    app.settings.studio_guide_seen = true;
    app.set_file_library(suhina_library::Library::new(Some(profile.0.clone())));
    app.settings.theme = "pressure-night".into();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280., 800.))
        .with_pixels_per_point(1.25)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    let ctx = h.ctx.clone();
    h.state_mut().split_demo(&ctx);
    finish_split(&mut h);
    let started = std::time::Instant::now();
    finish_split(&mut h);
    println!("split took {:.1} s in this build", started.elapsed().as_secs_f32());
    let session = h.state().session().unwrap();
    let names: Vec<_> = session.project().tracks.iter().map(|t| t.name.clone()).collect();
    println!("{names:?}");
    assert_eq!(names.len(), 5);
    let voice = crate::app::pressure::demo::sung_line();
    for (key, audio) in &session.audio().files {
        let name = std::path::Path::new(key).file_name().unwrap().to_string_lossy().to_string();
        let sum = |f: &dyn Fn(f64, f64) -> f64| {
            audio.samples.iter().zip(voice.as_flattened()).map(|(a, b)| f(f64::from(*a), f64::from(*b))).sum::<f64>()
        };
        let (power, dot, line) = (sum(&|a, _| a * a), sum(&|a, b| a * b), sum(&|_, b| b * b));
        let level = 10. * (power / audio.samples.len() as f64).log10();
        let match_ = dot / (power * line).sqrt();
        println!("{name}: {level:.1} dBFS RMS, correlation with the sung line {match_:.3}");
        assert_eq!(audio.frames(), voice.len(), "aligned");
        assert!(level > -45., "{name} can be heard");
        if name.contains("Vocals") {
            assert!(match_ > 0.5, "the voice is in the vocals");
        }
    }
    if let Some(out) = std::env::var_os("FIRST_RUN_SHOTS").map(PathBuf::from) {
        h.run_steps(8);
        h.render().unwrap().save(out.join("after-12-real-stems-1280-dark.png")).unwrap();
    }
    press(&mut h, "Undo split");
    assert_eq!(h.state().session().unwrap().project().tracks.len(), 1);
}

#[test]
fn one_click_connects_only_the_selected_writer_and_rechecks() {
    for (client, label) in
        [("codex", "Connect Codex to Pressure One"), ("claude", "Connect Claude Code to Pressure One")]
    {
        let mut h = on(Page::Connections, (740., 700.));
        let status = format!("{client}.cli");
        let source = format!("{client}.pressure");
        let live = format!("{client}.pressure_live");
        let values = |state| steps(&[(&status, "ready"), (&source, state), (&live, state)]);
        is_ask(&answer(&mut h, values("missing")), &Ask::Check);
        press(&mut h, label);
        is_ask(&answer(&mut h, values("ready")), &Ask::Register(client));
        is_ask(&answer(&mut h, values("ready")), &Ask::Check);
        assert!(!says(&h, label));
        assert!(!guide(&mut h).line.busy());
    }
}

#[test]
fn opening_connections_checks_once_and_each_row_has_the_button_its_state_needs() {
    let mut h = on(Page::Connections, (740., 700.));
    let states = [
        ("codex.cli", "ready"),
        ("claude.cli", "needs_person"),
        ("codex.suno", "missing"),
        ("openrouter.key", "missing"),
    ];
    is_ask(&answer(&mut h, steps(&states)), &Ask::Check);
    assert!(!guide(&mut h).line.busy(), "one check, no polling");
    assert!(!says(&h, "Finish signing in"));
    for label in ["Codex: Ready", "Claude Code: Needs sign-in", "Suno: Not set up", "OpenRouter: Not set up"] {
        h.get_by_label(label);
    }
    for label in ["Use Codex", "Sign in to Claude Code", "Connect Suno", "Add an OpenRouter key", "Open Splice samples"]
    {
        h.get_by_label(label);
    }
    assert!(!says(&h, "codex mcp add"), "no command unless it is asked for");
    press(&mut h, "Connect Suno");
    is_ask(&answer(&mut h, json!({"ok":true,"message":"Connected"})), &Ask::Suno("suno_login"));
    press(&mut h, "Sign in to Claude Code");
    h.get_by_label("Finish signing in on the page that opened in your browser.");
    is_ask(&answer(&mut h, json!({})), &Ask::SignIn("claude_login"));
    let mut reply = steps(&[("codex.cli", "ready"), ("claude.cli", "ready"), ("codex.suno", "failed")]);
    reply["steps"][2]["optional"] = json!(true);
    reply["steps"][2]["detail"] = json!("offline");
    is_ask(&answer(&mut h, reply), &Ask::Check);
    h.get_by_label("Use Claude Code");
    // An extra that could not be read is not something wrong.
    h.get_by_label("Suno: Not checked yet");
    assert!(h.query_by_label("Suno: Could not check").is_none() && h.query_by_label("offline").is_none());
    press(&mut h, "Use Claude Code");
    let w = &h.state().engineer.workspace;
    assert!(w.view == View::Agents && !w.external && !w.consent && w.task.is_none());
    assert_eq!((h.state().engineer.provider, w.goal.as_str()), (1, EDIT), "loaded for review, not sent");
}

#[test]
fn an_inconclusive_suno_check_retries_without_starting_login() {
    let mut h = on(Page::Connections, (740., 700.));
    let mut reply = steps(&[("codex.cli", "ready"), ("codex.suno", "needs_person")]);
    reply["steps"][1]["optional"] = json!(true);
    reply["steps"][1]["indeterminate"] = json!(true);
    reply["steps"][1]["detail"] = json!("Check your connection and try again.");
    is_ask(&answer(&mut h, reply), &Ask::Check);
    h.get_by_label("Check your connection and try again.");
    assert!(
        h.get_by_label("Check connections again").rect().top() < h.get_by_label("Optional connections").rect().top()
    );
    assert!(h.query_by_label("Sign in to Suno").is_none());
    press(&mut h, "Check Suno");
    is_ask(&answer(&mut h, json!({"ok":true,"message":"Connected"})), &Ask::Suno("suno_status"));
    h.get_by_label("Browse Suno songs");
}

/// Offline and a refused sign-in look the same, so the row offers a way on for each.
#[test]
fn a_silent_suno_offers_another_check_and_another_sign_in() {
    let mut h = on(Page::Connections, (740., 700.));
    let mut reply = steps(&[("codex.cli", "ready"), ("codex.suno", "needs_person")]);
    reply["steps"][1]["optional"] = json!(true);
    reply["steps"][1]["indeterminate"] = json!(true);
    answer(&mut h, reply);
    h.get_by_label("Sign in to Suno again");
    press(&mut h, "Check Suno");
    let silent = json!({"ok":false,"code":"unreachable","needs_login":false,"message":"Suno did not answer."});
    is_ask(&answer(&mut h, silent), &Ask::Suno("suno_status"));
    h.get_by_label("Suno: Could not check");
    h.get_by_label("Suno did not answer.");
    h.get_by_label("Check Suno");
    press(&mut h, "Sign in to Suno again");
    is_ask(&answer(&mut h, json!({"ok":true,"message":"Connected"})), &Ask::Suno("suno_login"));
    h.get_by_label("Browse Suno songs");
    assert!(h.query_by_label("Sign in to Suno again").is_none());
}

/// Suno answered, so the guide never answers with another sign-in.
#[test]
fn a_suno_permission_or_limit_is_not_a_sign_in() {
    let mut h = on(Page::Connections, (740., 700.));
    let mut reply = steps(&[("codex.cli", "ready"), ("codex.suno", "needs_person")]);
    reply["steps"][1]["optional"] = json!(true);
    reply["steps"][1]["code"] = json!("access_denied");
    reply["steps"][1]["detail"] = json!("Check its permissions in Codex.");
    answer(&mut h, reply);
    for _ in 0..2 {
        h.get_by_label("Suno: No access");
        h.get_by_label("Check its permissions in Codex.");
        for label in ["Sign in to Suno", "Sign in to Suno again"] {
            assert!(h.query_by_label(label).is_none(), "{label}");
        }
        press(&mut h, "Check Suno");
        let denied = json!({"ok":false,"code":"access_denied","message":"Check its permissions in Codex."});
        is_ask(&answer(&mut h, denied), &Ask::Suno("suno_status"));
    }
    press(&mut h, "Check Suno");
    answer(&mut h, json!({"ok":false,"code":"quota_exhausted","message":"Check the Suno usage limit."}));
    h.get_by_label("Browse Suno songs");
    assert!(h.query_by_label("Sign in to Suno again").is_none());
}

/// A worker from before the setup engine: what it cannot tell apart is said so.
#[test]
fn an_older_worker_still_shows_every_service() {
    let mut h = on(Page::Connections, (740., 700.));
    let old =
        json!({"Codex":"Connected · Codex","Claude Code":"Check Claude login","OpenRouter":"Connected · OpenRouter"});
    answer(&mut h, json!({"engine":false,"status":old}));
    h.get_by_label("Codex: Ready");
    h.get_by_label("OpenRouter key settings");
    h.get_by_label("Claude Code: Not signed in or not installed");
    h.get_by_label("Suno: Not checked yet");
    press(&mut h, "Sign in to Claude Code");
    is_ask(&answer(&mut h, old.clone()), &Ask::SignIn("claude_login"));
    // The sign-in changed nothing: the app itself is offered.
    h.get_by_label("Get Claude Code").scroll_to_me();
    h.run_steps(3);
    h.get_by_label("Get Claude Code").click();
    h.step();
    h.step();
    h.run_steps(2);
    h.get_by_label("Sign in to Claude Code");
    press(&mut h, "Check Suno");
    let reply = json!({"ok":false,"code":"sign_in_required","message":"Sign in to Suno first."});
    is_ask(&answer(&mut h, reply), &Ask::Suno("suno_status"));
    h.get_by_label("Sign in to Suno first.");
    press(&mut h, "Sign in to Suno");
    is_ask(&answer(&mut h, json!({"ok":true,"message":"Pro plan"})), &Ask::Suno("suno_login"));
    press(&mut h, "Browse Suno songs");
    assert_eq!(h.state().browser.studio_source(), Some("suno"));
}

#[test]
fn a_worker_that_does_not_answer_leaves_a_way_to_check_again_and_to_leave() {
    let mut h = on(Page::Connections, (740., 700.));
    answer(&mut h, json!({"engine":false,"status":null}));
    h.get_by_label("Codex: Could not check");
    press(&mut h, "Check Codex again");
    is_ask(&answer(&mut h, steps(&[("codex.cli", "needs_person")])), &Ask::Check);
    press(&mut h, "Sign in to Codex");
    press(&mut h, "Stop waiting");
    assert!(!guide(&mut h).line.busy());
    press(&mut h, "Done");
    assert!(!guide(&mut h).open);
}

const KEY: &str = "sk-or-v1-made-up-for-this-test-only";

fn key_status(limit: Value, expires: Value, warnings: Value) -> Value {
    json!({"schema":1,"saved":true,"source":"store","checked":true,"limit_usd":limit,"remaining_usd":limit,
        "reset":"monthly","expires_at":expires,"warnings":warnings})
}

#[test]
fn an_openrouter_key_is_saved_once_shows_its_limit_and_can_be_removed() {
    let mut h = on(Page::Connections, (740., 700.));
    answer(&mut h, steps(&[("openrouter.key", "missing")]));
    press(&mut h, "Add an OpenRouter key");
    h.get_by_label("Make a key only for Pressure One, with a small monthly limit and an expiry date.");
    h.get_by_role_and_label(egui::accesskit::Role::PasswordInput, "API key").click();
    h.run_steps(2);
    h.get_by_label("API key").type_text("wrong");
    h.run_steps(3);
    h.get_by_label("Paste one OpenRouter key starting with sk-or-.");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.get_by_label("API key").type_text(KEY);
    h.run_steps(3);
    press(&mut h, "Save key on this computer");
    // Handed over, and gone from the window.
    let debug = format!("{:?}", h.output().platform_output.commands);
    assert!(!debug.contains(KEY));
    is_ask(&answer(&mut h, json!({"saved":true})), &Ask::KeySave(KEY.into()));
    is_ask(&answer(&mut h, steps(&[("openrouter.key", "ready")])), &Ask::Check);
    let open = key_status(Value::Null, Value::Null, json!(["no_limit", "no_expiry"]));
    is_ask(&answer(&mut h, open), &Ask::KeyStatus);
    assert!(says(&h, "no spending limit") && says(&h, "never expires"));
    press(&mut h, "Remove key…");
    press(&mut h, "Keep it");
    press(&mut h, "Remove key…");
    press(&mut h, "Remove the key");
    is_ask(&answer(&mut h, json!({"schema":1,"saved":false})), &Ask::KeyRemove);
    assert!(says(&h, "Key removed from this computer"));
    is_ask(&answer(&mut h, steps(&[("openrouter.key", "missing")])), &Ask::Check);
    assert!(!shown(&h, "Remove key…"));
}

#[test]
fn a_key_that_cannot_be_saved_or_read_says_what_to_do() {
    let mut h = on(Page::Key, (740., 600.));
    for (code, part) in [
        (json!("offline"), "could not be reached"),
        (json!("management_key"), "ordinary API key"),
        (json!("revoked_or_invalid"), "does not accept this key"),
        (Value::Null, "Unlock your keychain"),
    ] {
        guide(&mut h).router.receive(&Ask::KeySave(String::new()), json!({"saved":false,"refused":code}));
        h.run_steps(3);
        assert!(says(&h, part), "{part}");
    }
    guide(&mut h).router.receive(&Ask::KeySave(String::new()), json!({"saved":true}));
    h.run_steps(3);
    answer(&mut h, json!({"old":true}));
    assert!(says(&h, "cannot read the key's limit") && !shown(&h, "Remove key…"));
    guide(&mut h).router.receive(&Ask::KeyStatus, key_status(json!(5), json!("2027-02-01T00:00:00Z"), json!([])));
    h.run_steps(3);
    h.get_by_label("Limit: $5.00, monthly. $5.00 left.");
    h.get_by_label("Expires: 2027-02-01.");
    assert!(!says(&h, "Warning"));
}

#[test]
fn links_and_commands_act_only_when_pressed() {
    let mut h = on(Page::More, (740., 700.));
    assert!(!says(&h, SUNO_ADD), "closed until asked for");
    press(&mut h, "Connect Suno for the first time");
    h.get_by_label(SUNO_ADD);
    for (label, wanted) in [
        ("Get Codex", CODEX),
        ("Copy Suno command", SUNO_ADD),
        ("Open Cloud Studio", CLOUD_STUDIO),
        ("About Suno MCP", SUNO),
    ] {
        h.get_by_label(label).scroll_to_me();
        h.run_steps(3);
        assert!(opened(&h).is_empty(), "{label} waits to be pressed");
        h.get_by_label(label).click();
        h.step();
        assert_eq!(opened(&h), [wanted], "{label}");
        h.run_steps(2);
    }
    press(&mut h, "Pair with Cloud Studio");
    h.get_by_role_and_label(egui::accesskit::Role::PasswordInput, "Pairing code");
    press(&mut h, "Let an agent outside the editor work here");
    press(&mut h, "Open external MCP");
    let state = h.state();
    let w = &state.engineer.workspace;
    assert!(w.view == View::Agents && w.external && !w.consent && !state.settings.agents);
}

#[test]
fn the_agent_page_leads_to_the_private_key_page_without_a_request() {
    for width in [290., 850.] {
        let mut state = studio();
        state.settings.studio_guide_seen = true;
        state.engineer.provider = 2;
        state.engineer.status = Some(json!({"OpenRouter":"Set OpenRouter key"}));
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(width, 520.)).build_ui_state(
            |ui, a: &mut App| {
                a.engineer.status_row(ui, false);
                a.setup_guide(ui);
            },
            state,
        );
        h.run();
        h.get_by_label("Set OpenRouter key…").click();
        h.run();
        h.get_by_label("Create a key on OpenRouter ↗");
        h.get_by_label("API key");
        assert!(guide(&mut h).page == Page::Key && !guide(&mut h).line.busy());
        press(&mut h, "Done");
        assert!(!guide(&mut h).open && !h.state().engineer.workspace.consent);
    }
}

#[test]
fn focused_splice_action_stays_visible_when_the_scan_finishes() {
    const ACTION: &str = "Open Splice in Browser";
    let mut app = guide_app(Page::Splice);
    let finish_scan = app.engineer.workspace.guide.splice.pending_test_scan();
    let mut h = bar(app, (640., 330.));
    h.get_by_label("Looking for Splice on this computer…");
    for _ in 0..20 {
        h.key_press(egui::Key::Tab);
        h.run_steps(2);
        if h.get_by_label(ACTION).is_focused() {
            break;
        }
    }
    assert!(h.get_by_label(ACTION).is_focused(), "Tab must reach the primary action");
    let initial = h.get_by_label(ACTION).rect();
    assert!(initial.top() >= 0. && initial.bottom() <= 330., "{initial:?}");

    finish_scan();
    h.run_steps(3);
    assert!(!shown(&h, "Looking for Splice on this computer…"));
    let action = h.get_by_label(ACTION);
    assert!(action.is_focused());
    let rect = action.rect();
    assert!(rect.top() >= 0. && rect.bottom() <= 330., "focused action after scan: {rect:?}");
    assert_eq!(rect, initial, "the checklist must not move the focused action");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(!guide(&mut h).open);
    assert!(matches!(h.state().browser.place, Some(crate::browser::Place::Studio("splice"))));
}

/// Each page's main action and its way out are inside the window and in reach of the keys.
#[test]
fn every_page_fits_and_works_from_the_keyboard_at_each_size() {
    for size in SIZES {
        for (page, main, out) in [
            (Page::Music, "Play the demo song", "Close guide"),
            (Page::Stems, crate::app::separation::DOWNLOAD, "Close guide"),
            (Page::Connections, "Add an OpenRouter key", "Done"),
            (Page::Key, "Create a key on OpenRouter ↗", "Done"),
            (Page::Splice, "Open Splice in Browser", "Done"),
            (Page::More, "Connect Suno for the first time", "Done"),
        ] {
            let mut h = on(page, size);
            if page == Page::Connections {
                answer(&mut h, steps(&[]));
            }
            let at = format!("{page:?} at {size:?}");
            h.get_by_label(main).scroll_to_me();
            h.run_steps(4);
            for label in [main, out] {
                let rect = h.get_by_label(label).rect();
                assert!(
                    rect.left() >= 0. && rect.right() <= size.0 && rect.bottom() <= size.1,
                    "{label} {at}: {rect:?}"
                );
                h.get_by_label(label).focus();
                h.run_steps(3);
                assert!(h.get_by_label(label).is_focused(), "{label} {at}");
            }
            h.key_press(egui::Key::Enter);
            h.run_steps(3);
            assert!(!guide(&mut h).open, "Enter on {out} {at}");
        }
    }
}

/// The rows over the project stay inside a narrow and short window too.
#[test]
fn the_steps_fit_the_smallest_window() {
    let profile = Profile::new();
    for size in [(290., 490.), (640., 330.)] {
        let mut h = saved(&profile, size);
        h.state_mut().first_choice(true);
        h.run_steps(2);
        h.state_mut().wait_demo();
        h.run_steps(3);
        for label in ["Go on without sound", "Mute the melody", "Set up extras"] {
            let rect = h.get_by_label(label).rect();
            assert!(rect.right() <= size.0 && rect.bottom() <= size.1 * 0.5, "{label} at {size:?}: {rect:?}");
            press(&mut h, label);
        }
    }
}

#[test]
fn a_page_s_buttons_stay_still_while_an_answer_comes_in() {
    let mut h = on(Page::Connections, (290., 490.));
    let done = h.get_by_label("Done").rect();
    let long = json!({"ok":false,"code":"account_unknown","message":"Account details ".repeat(60)});
    guide(&mut h).services.receive(&Ask::Suno("suno_status"), long);
    h.run_steps(3);
    assert_eq!(h.get_by_label("Done").rect(), done);
    assert!(guide(&mut h).services.state("Suno") == State::Failed);
}

/// The steps as pictures, in both schemes: `FIRST_RUN_SHOTS=<folder> cargo test … -- --ignored`.
#[test]
#[ignore = "needs a GPU adapter and a folder to write to"]
fn pictures_of_the_first_run() {
    let Some(out) = std::env::var_os("FIRST_RUN_SHOTS").map(PathBuf::from) else { return };
    std::fs::create_dir_all(&out).unwrap();
    let ready = steps(&[
        ("codex.cli", "ready"),
        ("claude.cli", "needs_person"),
        ("codex.suno", "missing"),
        ("openrouter.key", "ready"),
    ]);
    for (theme, scheme) in [("pressure-night", "dark"), ("pressure-night@light", "light")] {
        for (width, height) in [(1280., 800.), (640., 330.)] {
            let profile = Profile::new();
            let mut app = studio();
            app.set_file_library(suhina_library::Library::new(Some(profile.0.clone())));
            app.settings.theme = theme.into();
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_size((width, height))
                .with_pixels_per_point(1.25)
                .wgpu()
                .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
            crate::kit::theme::install(&h.ctx);
            let shot = |h: &mut Harness<'_, App>, name: &str| {
                h.run_steps(8);
                h.render().unwrap().save(out.join(format!("after-{name}-{width}-{scheme}.png"))).unwrap();
            };
            shot(&mut h, "1-start");
            press(&mut h, "Play the demo song");
            h.state_mut().wait_demo();
            h.run_steps(3);
            let mut renderer = software_player(h.state_mut());
            h.run_steps(3);
            loudness(&mut renderer);
            shot(&mut h, "3-edit");
            press(&mut h, "Mute the melody");
            shot(&mut h, "4-edited");
            h.state_mut().run(&crate::kit::widgets::Action::new("transport.stop", json!({})));
            loudness(&mut renderer);
            press(&mut h, "Set up extras");
            guide(&mut h).stems.assume(false);
            shot(&mut h, "5-stems");
            let (tx, _, progress) = guide(&mut h).stems.feed();
            progress.store(40, Ordering::Relaxed);
            shot(&mut h, "6-downloading");
            press(&mut h, "Close guide");
            shot(&mut h, "7-in-background");
            tx.send(Err("Model download failed (exit code: 6).".into())).unwrap();
            shot(&mut h, "8-offline");
            guide(&mut h).stems = Default::default();
            guide(&mut h).show(Page::Connections);
            h.run_steps(3);
            answer(&mut h, ready.clone());
            shot(&mut h, "9-connections");
            guide(&mut h).show(Page::Key);
            h.run_steps(3);
            answer(&mut h, key_status(json!(5), json!("2027-02-01T00:00:00Z"), json!([])));
            shot(&mut h, "10-key");
            press(&mut h, "Done");
            guide(&mut h).stems.model = Some("band-splitter");
            let ctx = h.ctx.clone();
            h.state_mut().split_demo(&ctx);
            finish_split(&mut h);
            finish_split(&mut h);
            shot(&mut h, "11-split");
        }
    }
}

/// The whole window, as the desktop draws it.
fn whole(app: App, size: (f32, f32)) -> Harness<'static, App> {
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(size)
        .with_step_dt(0.05)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    h.run_steps(4);
    h
}

fn playing(h: &Harness<'_, App>) -> bool {
    h.state().session().unwrap().player().unwrap().monitor().running()
}

/// From a fresh install at the size the window opens in: the one main button opens the demo in
/// Arrangement with all six tracks in sight, and the menus stay.
#[test]
fn the_first_press_shows_all_six_tracks_and_the_menus() {
    let profile = Profile::new();
    for size in [(1280., 800.), (1280., 720.)] {
        let mut app = studio();
        app.set_file_library(suhina_library::Library::new(Some(profile.0.clone())));
        let mut h = whole(app, size);
        press(&mut h, "Play the demo song");
        h.state_mut().wait_demo();
        software_player(h.state_mut());
        h.run_steps(6);
        assert!(h.state().engineer.workspace.view == View::Arrangement);
        let floor = h.get_by_label("Select Main").rect().top();
        for name in ["Kick", "Snare", "Hats", "Sub bass", "Cloud keys", "Signal"] {
            let clip = h.get_by_label(&format!("Clip {name} on {name} at bar 1")).rect();
            assert!(
                clip.height() > 20. && clip.bottom() <= floor + 1.,
                "{name} at {size:?}: {clip:?}, Main at {floor}"
            );
        }
        for menu in ["File", "Edit", "View", "Help"] {
            h.get_by_label(menu);
        }
        assert!(!says(&h, "Select a track or a clip"), "the empty panel stays closed");
        assert!(!h.state().mixer_open());
    }
}

/// Space plays and stops in every view, with a button in focus too, and types a space in a field.
#[test]
fn space_plays_and_stops_in_every_view_and_the_menus_are_there() {
    let mut app = studio();
    app.settings.studio_guide_seen = true;
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    let mut h = whole(app, (1280., 800.));
    let mut renderer = software_player(h.state_mut());
    let mut turn = |h: &mut Harness<'_, App>| {
        h.key_press(egui::Key::Space);
        h.run_steps(2);
        loudness(&mut renderer);
        h.run_steps(2);
    };
    for view in [View::Arrangement, View::Generation, View::Agents, View::Mastering] {
        let ctx = h.ctx.clone();
        h.state_mut().engineer.open_workspace(&ctx, view);
        h.run_steps(4);
        for menu in ["File", "Edit", "View", "Projects", "Options", "Help"] {
            assert!(h.query_all_by_label(menu).count() >= 1, "{menu} in {view:?}");
        }
        assert!(!playing(&h), "{view:?}");
        turn(&mut h);
        assert!(playing(&h), "Space plays in {view:?}");
        turn(&mut h);
        assert!(!playing(&h), "Space stops in {view:?}");
        // The view's own switch keeps the focus after a press.
        h.get_by_label("Setup guide").focus();
        h.run_steps(2);
        turn(&mut h);
        assert!(playing(&h) && !guide(&mut h).open, "Space plays with a button in focus in {view:?}");
        turn(&mut h);
        assert!(!playing(&h));
    }
    let ctx = h.ctx.clone();
    h.state_mut().engineer.workspace.switch_mode(false, false);
    h.state_mut().engineer.open_workspace(&ctx, View::Agents);
    h.run_steps(4);
    let field = h.get_by_label("Live edit request").rect().center();
    h.hover_at(field);
    h.drag_at(field);
    h.drop_at(field);
    h.run_steps(3);
    assert!(h.ctx.text_edit_focused());
    turn(&mut h);
    assert!(!playing(&h), "in a text field Space is a character");
}

/// A menu item that needs the editor shows it and then runs, with its questions.
#[test]
fn a_menu_item_on_a_full_page_runs_in_the_editor() {
    let mut app = studio();
    app.settings.studio_guide_seen = true;
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.engineer.workspace.view = View::Mastering;
    app.run(&crate::kit::widgets::Action::new("transport.setTempo", json!({"bpm":99})));
    let mut h = whole(app, (1280., 800.));
    h.state_mut().queue_menu_item("edit.undo");
    h.run_steps(3);
    assert!(h.state().engineer.workspace.view == View::Mastering, "undo stays on the page");
    assert!(h.state().session().unwrap().project().transport.tempo_bpm != 99.);
    h.state_mut().run(&crate::kit::widgets::Action::new("transport.setTempo", json!({"bpm":98})));
    h.state_mut().queue_menu_item("menu.closeProject");
    h.run_steps(6);
    assert!(h.state().engineer.workspace.view == View::Arrangement);
    assert!(h.state().session().is_some() && h.state().unsaved_prompt.is_some(), "it asks about the changes");
}

/// What a split or the starter beat adds is on the timeline at once, not after the next edit.
#[test]
fn stems_and_the_starter_beat_are_drawn_without_another_edit() {
    let profile = Profile::new();
    let mut app = studio();
    app.settings.studio_guide_seen = true;
    app.set_file_library(suhina_library::Library::new(Some(profile.0.clone())));
    let mut h = whole(app, (1280., 800.));
    guide(&mut h).stems.model = Some("band-splitter");
    let ctx = h.ctx.clone();
    h.state_mut().split_demo(&ctx);
    finish_split(&mut h);
    assert!(says(&h, "Clip Night Signal mix on"));
    finish_split(&mut h);
    for band in ["Low", "Mid", "High"] {
        assert!(says(&h, &format!("Clip Night Signal mix · {band} on")), "{band} is on the timeline");
    }

    h.state_mut().set_session(Session::new(blank_project()), &[]);
    h.state_mut().start_song_tour();
    h.run_steps(3);
    press(&mut h, "Add a starter beat");
    h.state_mut().wait_beat();
    h.run_steps(3);
    assert!(says(&h, "Clip Starter beat on"));
}

/// Saved and opened again, a song made on the timeline shows its timeline, not an empty launcher.
#[test]
fn a_song_on_the_timeline_reopens_there() {
    let profile = Profile::new();
    let mut h = saved(&profile, (900., 600.));
    h.state_mut().first_choice(true);
    h.run_steps(2);
    h.state_mut().wait_demo();
    let mine = profile.0.join("Mine.p1proj");
    h.state_mut().projects.execute("project.save", &json!({"path": mine})).unwrap();
    let app = h.state_mut();
    app.shown = crate::app::View::Session;
    let (session, _) = Session::open(&mine).unwrap();
    app.open_project(session, &[], crate::app::OpenAs::NewTab).unwrap();
    assert!(app.shown == crate::app::View::Arrangement);
    // One with launcher clips keeps the view that was open.
    app.shown = crate::app::View::Session;
    app.open_project(Session::new(crate::demo::demo_project()), &[], crate::app::OpenAs::NewTab).unwrap();
    assert!(app.shown == crate::app::View::Session);
}

/// In the smallest window the main action and the terms over it are in sight without scrolling.
#[test]
fn the_main_action_is_in_sight_in_the_smallest_window() {
    for (page, main) in [(Page::Music, "Play the demo song"), (Page::Stems, crate::app::separation::DOWNLOAD)] {
        let h = on(page, (640., 330.));
        let rect = h.get_by_label(main).rect();
        assert!(rect.top() > 0. && rect.bottom() <= 330., "{main}: {rect:?}");
    }
    let h = on(Page::Stems, (640., 330.));
    let terms = h.get_by_label(crate::app::separation::TERMS_TEXT).rect();
    let tick = h.get_by_label("Stem splitting · 166 MB").rect();
    let button = h.get_by_label(crate::app::separation::DOWNLOAD).rect();
    assert!(tick.bottom() <= terms.top() && terms.bottom() <= button.top(), "{tick:?} {terms:?} {button:?}");
}

/// The guide leaves the menus and the track names in sight.
#[test]
fn the_guide_opens_clear_of_the_menus_and_the_track_names() {
    let mut app = studio();
    app.settings.studio_guide_seen = true;
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.shown = crate::app::View::Arrangement;
    let mut h = whole(app, (1280., 800.));
    press(&mut h, "Setup guide");
    let left = h.get_by_label("Step 1 of 3: Music").rect();
    assert!(left.left() > h.get_by_label("Help").rect().right() && left.top() > h.get_by_label("Help").rect().bottom());
    assert!(left.left() > 700., "{left:?}");
    assert!(h.get_by_label("Close guide").rect().right() <= 1280.);
}

/// The switch for agents is where it is missed, and turns on the same setting.
#[test]
fn agents_are_allowed_from_their_own_page() {
    let mut app = studio();
    app.settings.studio_guide_seen = true;
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.engineer.workspace.view = View::Agents;
    let mut h = whole(app, (1280., 800.));
    assert!(!h.state().settings.agents);
    press(&mut h, ALLOW);
    assert!(h.state().settings.agents && h.state().settings_changed);
    assert!(!shown(&h, ALLOW) && !h.state().engineer.workspace.consent, "each task still asks");
}

/// A second project opens with its track headers, and the rest of the window's own choices, as the
/// first one had them, and no setting changes by itself.
#[test]
fn a_new_tab_keeps_the_side_and_width_of_the_track_headers() {
    let mut app = studio();
    app.settings.studio_guide_seen = true;
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.shown = crate::app::View::Arrangement;
    let mut h = whole(app, (1280., 800.));
    h.state_mut().arrangement.header_width = 300.;
    h.run_steps(2);
    let before = (h.state().arrangement.headers_left, h.state().settings.track_headers);
    // Opened in the middle of a frame, as the demos are.
    h.state_mut().open_project(Session::new(crate::demo::demo_project()), &[], crate::app::OpenAs::NewTab).unwrap();
    assert_eq!(h.state().arrangement.headers_left, before.0);
    assert_eq!(h.state().arrangement.header_width, 300.);
    h.run_steps(3);
    assert_eq!((h.state().arrangement.headers_left, h.state().settings.track_headers), before);
}

#[test]
fn beta5_demo_card_stays_until_a_recent_song_exists() {
    let mut app = studio();
    app.settings.studio_guide_seen = true;
    assert!(app.start_extras().first_run);
    app.project_lists.recent.push("Song.p1proj".into());
    assert!(!app.start_extras().first_run);
}

#[cfg(windows)]
#[test]
fn missing_windows_clients_offer_only_the_selected_install_then_recheck() {
    for (label, client) in [
        ("Install Codex with WinGet", "codex"),
        ("Install Claude Code with WinGet", "claude"),
        ("Install Codex for Suno with WinGet", "codex"),
    ] {
        let mut h = on(Page::Connections, (740., 700.));
        let missing = steps(&[("codex.cli", "missing"), ("claude.cli", "missing")]);
        is_ask(&answer(&mut h, missing), &Ask::Check);
        assert!(!guide(&mut h).line.busy());
        press(&mut h, label);
        is_ask(&answer(&mut h, json!({"ok":true})), &Ask::Install(client));
        let status = format!("{client}.cli");
        is_ask(&answer(&mut h, steps(&[(&status, "ready")])), &Ask::Check);
        assert!(!says(&h, label));
        assert!(!guide(&mut h).line.busy());
    }
}
