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
    harness.get_by_label("Next model").click();
    harness.run();
    harness.get_by_label("Model missing. Install its local file, then refresh.");
    assert!(harness.query_by_label("Separate stems").is_none());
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
    let mut state = Manager { target: Some((1, 7)), ..Default::default() };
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
fn separation_offers_a_local_import_and_no_download() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(340., 460.)).build_ui_state(
        |ui, state: &mut Manager| {
            crate::kit::theme::install(ui.ctx());
            let _ = state.draw(ui, ui.max_rect());
        },
        Manager::default(),
    );
    let import = "For drums, bass, other and vocals, install a model file you already have.";
    h.state_mut().set_models(vec![json!({"id":BANDS,"installed":true,"usable":true})], None);
    h.run();
    h.get_by_label(import);
    h.get_by_label("Install model");
    assert!(h.query_by_label_contains("Download").is_none());
    h.state_mut().set_models(vec![json!({"id":"htdemucs-4","installed":true,"usable":true})], None);
    h.run();
    assert!(h.query_by_label(import).is_none());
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
    h.get_by_label("Loading the model…");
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
