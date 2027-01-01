// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn picking_a_model_only_fills_an_open_manager() {
    let mut app = App::new();
    let field = super::super::PickField::SeparationModel;
    assert!(!field.folder());
    assert_eq!(field.extensions(), ["onnx", "json"]);
    app.separation.open = true;
    app.set_picked(field, "htdemucs_fp16weights.onnx".into());
    assert_eq!(app.separation.path, "htdemucs_fp16weights.onnx");
    assert!(app.separation.worker.is_none());
    app.separation.open = false;
    app.set_picked(field, "manifest.json".into());
    assert_eq!(app.separation.path, "htdemucs_fp16weights.onnx");
}

#[test]
fn separation_shows_the_weights_terms_and_opens_them_only_on_click() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut state = Manager { target: Some((1, 7)), ..Default::default() };
    state.set_models(
        vec![
            json!({"id":BANDS,"installed":true,"usable":true}),
            json!({"id":"htdemucs-4","name":"HTDemucs 4","installed":true,"usable":true,
                "license":{"spdx":DEMUCS_LICENSE},
                "stems":[{"name":"Drums"},{"name":"Bass"},{"name":"Other"},{"name":"Vocals"}]}),
        ],
        None,
    );
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(310., 480.)).build_ui_state(
        |ui, state: &mut Manager| {
            crate::kit::theme::install(ui.ctx());
            let _ = state.draw(ui, ui.max_rect());
        },
        state,
    );
    h.run();
    h.get_by_label("Drums · Bass · Other · Vocals");
    h.get_by_label("The author provides these weights only for scientific purposes, not under the MIT license.");
    h.get_by_label("Separate stems");
    assert!(h.query_by_label("Split frequency bands").is_none());
    assert!(!h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::OpenUrl(_))));
    h.get_by_label("HTDemucs weights license (GitHub)").click();
    let mut urls = Vec::new();
    for _ in 0..4 {
        h.step();
        for cmd in &h.output().platform_output.commands {
            if let egui::OutputCommand::OpenUrl(url) = cmd {
                urls.push(url.url.clone());
            }
        }
    }
    assert_eq!(urls, [TERMS]);
}

#[test]
fn separation_prefers_usable_four_stems_then_tracks_choices_by_id() {
    let bands = json!({"id":BANDS,"installed":true,"usable":true});
    let bad = json!({"id":"bad","installed":true,"usable":false,"stems":[1,2,3,4]});
    let four = json!({"id":"htdemucs","installed":true,"usable":true,"stems":[1,2,3,4]});
    let new = json!({"id":"duo","installed":true,"usable":true,"stems":[1,2]});
    let mut state = Manager { target: Some((1, 7)), ..Default::default() };
    state.set_models(vec![bad.clone(), bands.clone()], None);
    assert_eq!(state.models[state.index], bands);
    state.set_models(vec![bands.clone(), bad, four.clone()], None);
    assert_eq!(state.models[state.index], four);
    state.set_models(vec![bands.clone(), new.clone(), four.clone()], Some("duo".into()));
    assert_eq!(state.models[state.index], new);
    state.set_models(vec![bands.clone(), four.clone(), new.clone()], None);
    assert_eq!(state.models[state.index], new);
    state.set_models(vec![bands.clone(), four.clone()], None);
    assert_eq!(state.models[state.index], four);
    state.preferred = Some(BANDS.into());
    state.set_models(vec![four, bands.clone()], None);
    assert_eq!(state.models[state.index], bands);
}

#[test]
fn separation_errors_are_readable_and_unavailable_models_cannot_split() {
    use egui_kittest::{Harness, kittest::Queryable};
    let missing = "The model file weights/voice-model-large.onnx is missing. Check the local model folder.";
    let incompatible = "The model cannot run in this version: models that work on a spectrogram (onnx_stft_mask) are not supported yet";
    let state = Manager {
        target: Some((1, 7)),
        message: missing.into(),
        models: vec![
            json!({"id":"mask", "installed":true, "usable":false, "reason":incompatible}),
            json!({"id":"gone", "installed":false, "usable":false, "reason":null}),
            json!({"id":"band-splitter", "installed":true, "usable":true, "reason":null}),
        ],
        ..Default::default()
    };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(400., 420.)).build_ui_state(
        |ui, state: &mut Manager| {
            crate::kit::theme::install(ui.ctx());
            let _ = state.draw(ui, ui.max_rect());
        },
        state,
    );
    harness.run();
    harness.get_by_label(missing);
    harness.get_by_label(incompatible);
    harness.get_by_label("Copy error details");
    assert!(harness.query_by_label("Separate stems").is_none());
    assert!(harness.query_by_label(PATH_LABEL).is_none(), "a file of one's own is no first step");
    harness.get_by_label("More options").click();
    harness.run();
    harness.get_by_label("Next model").scroll_to_me();
    harness.run();
    harness.get_by_label("Next model").click();
    harness.run();
    harness.get_by_label("Model missing. Install its local file, then refresh.");
    assert!(harness.query_by_label("Separate stems").is_none());
    harness.get_by_label("Next model").scroll_to_me();
    harness.run();
    harness.get_by_label("Next model").click();
    harness.run();
    harness.get_by_label("Split frequency bands");
    assert_eq!(harness.state().preferred.as_deref(), Some(BANDS));
    assert!(harness.query_by_label("Separate stems").is_none());
    harness.get_by_label(PATH_LABEL);
    harness.get_by_label("HTDemucs weights license (GitHub)");
}

#[test]
fn separation_menu_targets_only_one_audio_clip() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, actions: &mut Vec<crate::kit::widgets::Action>| {
            crate::kit::theme::install(ui.ctx());
            crate::interaction::menus::reverse_item(ui, &[suhina_engine::model::ClipId(7)], actions);
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("Separate stems…").click();
    harness.run();
    let action = &harness.state()[0];
    assert_eq!(action.id, "menu.separateClip");
    assert_eq!(action.params, json!({"clip":7}));
}

#[test]
fn separation_dialog_holds_shortcuts_and_discards_closed_jobs() {
    let mut app = App::new();
    let (tx, rx) = mpsc::channel();
    app.separation.open = true;
    app.separation.worker = Some(rx);
    assert!(app.dialog_holds_actions());
    app.separation.open = false;
    tx.send(Ok(Reply::List(vec![json!({"id":"stale"})], None))).unwrap();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        app.separation_dialog(ui, ui.max_rect());
    });
    output.textures_delta.clear();
    assert!(app.separation.models.is_empty());
    assert!(app.separation.worker.is_none());
}

#[test]
fn stem_mix_is_optional_and_follows_model_order() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut state = Manager { target: Some((1, 7)), more: true, ..Default::default() };
    state.set_models(vec![json!({"id":"local","name":"Local","installed":true,"usable":true,"stems":[{"name":"Bass"},{"name":"Voice"}]})],None);
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(380., 680.)).build_ui_state(
        |ui, state: &mut Manager| {
            crate::kit::theme::install(ui.ctx());
            let _ = state.controls(ui);
        },
        state,
    );
    h.run();
    assert!(h.state().split_params(7, json!("local")).get("stemMix").is_none());
    h.get_by_label("Stem EQ & Rebalance: off").click();
    h.run();
    h.state_mut().mix.as_mut().unwrap()[1] = [-2.0, 1.0, 0.0, 3.0];
    assert_eq!(h.state().split_params(7, json!("local"))["stemMix"], json!([0.0, 0.0, 0.0, 0.0, -2.0, 1.0, 0.0, 3.0]));
    h.get_by_label("Reset stem mix").click();
    h.run();
    assert_eq!(h.state().mix.as_deref(), Some([[0.0; 4]; 2].as_slice()));
    h.get_by_label("Stem EQ & Rebalance: on").click();
    h.run();
    assert!(h.state().mix.is_none());
}

#[test]
fn separation_offers_the_download_under_its_terms_until_it_is_installed() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(340., 560.)).build_ui_state(
        |ui, (state, asked): &mut (Manager, bool)| {
            crate::kit::theme::install(ui.ctx());
            *asked |= matches!(state.draw(ui, ui.max_rect()), Some(Choice::Download));
        },
        (Manager::default(), false),
    );
    let terms = TERMS_TEXT;
    let bands = json!({"id":BANDS,"installed":true,"usable":true});
    // Another model does not hide the offer.
    let other = json!({"id":"duo","installed":true,"usable":true,"stems":[1,2]});
    h.state_mut().0.set_models(vec![bands.clone(), other], None);
    h.run();
    let (terms_at, button) = (h.get_by_label(terms).rect(), h.get_by_label(DOWNLOAD));
    let source = h.get_by_label("HTDemucs weights license (GitHub)").rect();
    assert!(
        terms_at.bottom() <= source.top() && source.bottom() <= button.rect().top(),
        "the terms and link come before the button"
    );
    assert!(h.query_by_label("Install model").is_none(), "behind More options");
    assert!(!h.state().1, "opening the dialog downloads nothing");
    h.get_by_label(DOWNLOAD).click();
    h.run();
    assert!(h.state().1);
    h.state_mut().0.set_models(vec![bands, json!({"id":HTDEMUCS,"installed":true,"usable":true})], None);
    h.run();
    assert!(h.query_by_label(DOWNLOAD).is_none() && h.query_by_label(terms).is_none());
}

#[test]
fn a_download_shows_its_progress_and_closing_cancels_it() {
    use egui_kittest::kittest::Queryable;
    let (mut h, folder) = ready_to_split();
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let state = &mut h.state_mut().separation;
    (state.worker, state.cancel, state.downloading) = (Some(rx), Some(cancel.clone()), true);
    state.progress.store(40, Ordering::Relaxed);
    h.step();
    h.get_by_label("Download: 40%");
    // The last part is the check and the copy, which are not stopped half way.
    h.state().separation.progress.store(100, Ordering::Relaxed);
    h.step();
    h.get_by_label("Checking the model and saving it on this computer…");
    assert!(h.query_by_label("Cancel download").is_none());
    h.state().separation.progress.store(60, Ordering::Relaxed);
    h.step();
    h.get_by_label("Cancel download").click();
    h.step();
    h.step();
    assert!(cancel.load(Ordering::Relaxed) && !h.state().separation.open);
    h.state_mut().open_separation(None);
    assert!(matches!(&h.state().status, Status::Hint(hint) if hint.starts_with("Canceling the model download")));
    tx.send(Err("Download canceled".into())).unwrap();
    h.step();
    assert!(h.state().separation.worker.is_none() && !h.state().separation.downloading);
    std::fs::remove_dir_all(folder).unwrap();
}

/// The dialog over an app with one audio clip, its split chosen and ready.
fn ready_to_split() -> (egui_kittest::Harness<'static, App>, std::path::PathBuf) {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let id = COUNT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("suhina-split-dialog-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let region = suhina_engine::model::AudioRegion::new("in.wav");
    let project = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Source")
        .audio(1, "Mix", 1.0, region)
        .clip(1, suhina_engine::model::Clip::new(suhina_engine::model::ContentId(1), 0.0, 1.0))
        .build();
    let clip = project.arrangement.lanes[0].clips[0].id.0;
    let mut session = Session::new(project);
    session.save(&folder.join("song.suhina"), false).unwrap();
    let mut audio = suhina_engine::AudioPool::default();
    let data = suhina_engine::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.25; 48000] };
    audio.files.insert("in.wav".into(), Arc::new(data));
    session.set_audio(audio);
    let mut app = App::new();
    let target = Some((session.studio_identity(), u64::from(clip)));
    app.projects.add(session, None).unwrap();
    app.separation = Manager { open: true, target, more: true, ..Default::default() };
    app.separation.set_models(vec![json!({"id":BANDS,"installed":true,"usable":true})], None);
    let harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(egui::vec2(500., 480.)).build_ui_state(
            |ui, app: &mut App| {
                crate::kit::theme::install(ui.ctx());
                app.separation_dialog(ui, ui.max_rect());
            },
            app,
        );
    (harness, folder)
}

fn tracks(app: &App) -> usize {
    app.session().unwrap().project().tracks.len()
}

#[test]
fn separation_dialog_runs_a_split_to_its_end_and_adds_it() {
    use egui_kittest::kittest::Queryable;
    let (mut h, folder) = ready_to_split();
    h.step();
    let before = h.state().revision;
    h.get_by_label("Split frequency bands").click();
    // The dialog asks for a frame while the worker runs; draw them as the window does.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.state().separation.open {
        assert!(std::time::Instant::now() < deadline, "{}", h.state().separation.message);
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(h.state().separation.progress.load(Ordering::Relaxed), 100);
    assert_eq!(tracks(h.state()), 4);
    assert_ne!(h.state().revision, before, "the timeline draws the new tracks");
    assert!(matches!(&h.state().status, Status::Done(done) if done == "Separated stems"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_canceled_split_stops_its_worker_and_adds_nothing_even_when_it_had_finished() {
    use egui_kittest::kittest::Queryable;
    let (mut h, folder) = ready_to_split();
    // The work is here and not on a thread, so that the cancel surely comes first.
    let app = h.state_mut();
    let (_, clip) = app.separation.target.unwrap();
    let params = app.separation.split_params(clip, json!(BANDS));
    let job = |app: &App| app.session().unwrap().prepare_separation(&params).unwrap();
    let (late, stopped) = (job(app), job(app));
    let result = late.render(&AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read_dir(folder.join("Separated")).unwrap().count(), 3);
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    app.separation.worker = Some(rx);
    app.separation.cancel = Some(cancel.clone());
    app.separation.progress.store(LOADING, Ordering::Relaxed);
    h.step();
    h.get_by_label("Getting the splitter ready…");
    h.get_by_label("Cancel separation").click();
    h.step();
    h.step();
    assert!(!h.state().separation.open);
    assert!(cancel.load(Ordering::Relaxed));
    let error = stopped.render(&cancel, &mut |_, _| {}).err().unwrap();
    assert!(error.to_string().contains("cancel"), "{error}");
    tx.send(Ok(Reply::Stems(Box::new(result)))).unwrap();
    h.step();
    assert!(h.state().separation.worker.is_none());
    assert_eq!(tracks(h.state()), 1);
    assert_eq!(std::fs::read_dir(folder.join("Separated")).unwrap().count(), 0);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn separation_says_when_the_model_loads_and_when_a_canceled_one_still_stops() {
    use egui_kittest::{Harness, kittest::Queryable};
    let (_tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let state = Manager {
        open: true,
        worker: Some(rx),
        cancel: Some(cancel.clone()),
        progress: Arc::new(AtomicUsize::new(LOADING)),
        ..Default::default()
    };
    // A step a time: the dialog's own polling is not in `draw`, and nothing here settles.
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(340., 460.)).build_ui_state(
        |ui, state: &mut Manager| {
            crate::kit::theme::install(ui.ctx());
            let _ = state.draw(ui, ui.max_rect());
        },
        state,
    );
    h.run();
    h.get_by_label("Getting the splitter ready…");
    h.get_by_label("Cancel separation");
    h.state().progress.store(40, Ordering::Relaxed);
    h.run();
    h.get_by_label("Inference: 40%");

    let mut app = App::new();
    app.separation = std::mem::take(h.state_mut());
    app.separation.open = false;
    for (canceled, words) in [(false, "Waiting"), (true, "Canceling")] {
        cancel.store(canceled, Ordering::Relaxed);
        app.open_separation(None);
        assert!(matches!(&app.status, Status::Hint(hint) if hint.starts_with(words)));
        assert!(!app.separation.open);
    }
}

/// What someone who never split a song sees over a clip: what it does, the terms, one button.
#[test]
fn a_first_split_downloads_and_splits_in_one_press() {
    use egui_kittest::kittest::Queryable;
    let (mut h, folder) = ready_to_split();
    h.state_mut().separation.more = false;
    h.step();
    h.get_by_label("Split into drums, bass, vocals and other");
    h.get_by_label(TERMS_TEXT);
    h.get_by_label("Runs on this computer. Your audio is not uploaded.");
    for hidden in ["Split frequency bands", "Browse…", "Install model", PATH_LABEL] {
        assert!(h.query_by_label(hidden).is_none(), "{hidden}");
    }
    let button = h.get_by_label(DOWNLOAD_AND_SPLIT).rect();
    assert!(button.bottom() < h.get_by_label("More options").rect().top());

    // The model comes in: the clip is split without another question.
    let (tx, rx) = mpsc::channel();
    let state = &mut h.state_mut().separation;
    (state.worker, state.then_split) = (Some(rx), true);
    let there = json!({"id":HTDEMUCS,"installed":true,"usable":true,"stems":[1,2,3,4]});
    tx.send(Ok(Reply::List(vec![there], Some(HTDEMUCS.into())))).unwrap();
    h.step();
    let state = &h.state().separation;
    assert!(!state.then_split && (state.worker.is_some() || !state.message.is_empty()), "the split was started");
    if let Some(cancel) = &state.cancel {
        cancel.store(true, Ordering::Relaxed);
    }
    drop(h);
    let _ = std::fs::remove_dir_all(folder);

    // A download that failed splits nothing later.
    let (mut h, folder) = ready_to_split();
    let (tx, rx) = mpsc::channel();
    let state = &mut h.state_mut().separation;
    (state.worker, state.then_split) = (Some(rx), true);
    tx.send(Err("Download canceled".into())).unwrap();
    h.step();
    assert!(!h.state().separation.then_split && h.state().separation.worker.is_none());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn little_free_memory_is_said_and_an_unknown_amount_is_not() {
    assert_eq!(memory_warning(0), None);
    assert_eq!(memory_warning(8 << 30), None);
    assert!(memory_warning(1 << 30).is_some_and(|text| text.starts_with("Only 1.0 GB of memory is free.")));
}
