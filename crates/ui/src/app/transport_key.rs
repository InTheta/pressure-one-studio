// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Estimate a selected clip's source key only while the scale menu asks for it.
use super::{App, Scale, ScaleMode, Ui, View};
use crate::kit::menu;
use std::sync::{Arc, OnceLock, Weak};
use suhina_engine::AudioData;

#[derive(Clone)]
struct Scan {
    source: Weak<AudioData>,
    result: Arc<OnceLock<Option<suhina_media::KeyEstimate>>>,
}

fn selected(app: &App) -> Option<Arc<AudioData>> {
    let session = app.session()?;
    let project = session.project();
    let (track, clip) = match app.shown {
        View::Session => {
            let (track, scene) = app.view.selected_slot?;
            let column = project.launcher.columns.iter().find(|c| c.track == track)?;
            (track, column.slots.get(scene)?.clip.as_ref()?)
        }
        View::Arrangement => {
            let (track, id) = app.arrangement.selected_clip()?;
            (track, project.clip(id)?)
        }
    };
    let content = project.content(clip.content)?;
    let view = crate::arrangement::timeline::audio_view(content, track, clip, project.transport.tempo_bpm)?;
    session.audio().files.get(&view.file).cloned()
}

pub(super) fn suggestion(ui: &mut Ui, app: &App) -> Option<Scale> {
    let Some(audio) = selected(app) else {
        menu::entry(ui, "Detect key", None, false).on_disabled_hover_text("Select a loaded audio clip");
        return None;
    };
    let id = egui::Id::unique("source-key");
    let previous = ui.ctx().data(|d| d.get_temp::<Scan>(id));
    let source = Arc::downgrade(&audio);
    // Keep only a weak reference after analysis. Never offer another selection's result.
    let scan = match previous {
        Some(scan) if scan.source.ptr_eq(&source) => scan,
        Some(scan) if scan.result.get().is_none() => {
            menu::entry(ui, "Waiting to detect key", None, false);
            return None;
        }
        _ => {
            let scan = Scan { source, result: Arc::default() };
            let result = scan.result.clone();
            let ctx = ui.ctx().clone();
            if std::thread::Builder::new()
                .name("source-key".into())
                .spawn(move || {
                    let key = suhina_media::key::detect_interleaved(
                        &audio.samples,
                        audio.sample_rate,
                        usize::from(audio.channels),
                    );
                    let _ = result.set(key);
                    ctx.request_repaint();
                })
                .is_err()
            {
                menu::entry(ui, "Key scan unavailable", None, false);
                return None;
            }
            ui.ctx().data_mut(|d| d.insert_temp(id, scan.clone()));
            scan
        }
    };
    let Some(estimate) = scan.result.get() else {
        menu::entry(ui, "Detecting key...", None, false);
        return None;
    };
    let Some(key) = estimate else {
        menu::entry(ui, "No clear source key", None, false);
        return None;
    };
    let mode = match key.mode {
        suhina_media::Mode::Major => ScaleMode::Major,
        suhina_media::Mode::Minor => ScaleMode::Minor,
    };
    let scale = Scale::new(key.root as u8, mode)?;
    let label = format!("Use detected {}", key.name);
    menu::entry(ui, &label, None, true)
        .on_hover_text(format!(
            "Source file before pitch edits. Fit {:.2} of 1. Sets the project scale.",
            key.confidence
        ))
        .clicked()
        .then_some(scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use suhina_engine::model::{AudioRegion, LaneData};
    use suhina_session::Session;

    #[test]
    fn source_key_needs_a_choice_and_leaves_with_the_selected_clip() {
        let mut project = crate::demo::demo_project();
        let track = project.launcher.columns[0].track;
        let content = project.launcher.columns[0].slots[0].clip.as_ref().unwrap().content;
        let selected = project.contents.iter_mut().find(|c| c.id == content).unwrap();
        selected.lanes[0].data = LaneData::Audio(AudioRegion::new("test.wav"));
        let samples = (0..16000)
            .map(|i| {
                let t = f64::from(i) * std::f64::consts::TAU / 8000.;
                [261.626, 329.628, 391.995].map(|hz| (t * hz).sin() as f32 * 0.25).iter().sum()
            })
            .collect();
        let mut audio = suhina_engine::AudioPool::default();
        audio.files.insert("test.wav".into(), Arc::new(AudioData { samples, channels: 1, sample_rate: 8000 }));
        let mut session = Session::new(project);
        session.set_audio(audio);
        let mut app = App::new();
        app.set_session(session, &[]);
        app.shown = View::Session;
        app.view.selected_slot = Some((track, 0));
        let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
            |ui, (app, picked): &mut (App, Option<Scale>)| {
                if let Some(scale) = suggestion(ui, app) {
                    *picked = Some(scale);
                }
            },
            (app, None),
        );
        h.run();
        let scan = h.ctx.data(|d| d.get_temp::<Scan>(egui::Id::unique("source-key"))).unwrap();
        assert_eq!(scan.result.wait().as_ref().unwrap().name, "C major");
        h.run();
        assert!(h.state().1.is_none());
        h.get_by_label("Use detected C major").click();
        h.run();
        assert_eq!(h.state().1, Scale::new(0, ScaleMode::Major));
        h.state_mut().0.view.selected_slot = None;
        h.run();
        assert!(h.query_by_label("Use detected C major").is_none());
    }
}
