// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Estimate the selected clip or an explicitly chosen source while the scale menu is open.
use super::{App, Scale, ScaleMode, Ui, View};
use crate::kit::menu;
use std::sync::{Arc, OnceLock, Weak};
use suhina_engine::AudioData;
use suhina_session::MusicEstimate;

#[derive(Debug, PartialEq)]
pub(super) enum Suggestion {
    Scale(Scale),
    Tempo(f64),
}

#[derive(Clone)]
struct Scan {
    source: Weak<AudioData>,
    result: Arc<OnceLock<MusicEstimate>>,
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

/// Only offer sources used by clips. The audio pool may also contain instrument samples.
fn source_picker(ui: &mut Ui, app: &App) -> Option<Arc<AudioData>> {
    let id = ui.scope_id().with(("key-source", app.projects.active()));
    if let Some(audio) = selected(app) {
        ui.data_mut(|d| d.remove::<Weak<AudioData>>(id));
        return Some(audio);
    }
    let session = app.session()?;
    let project = session.project();
    let clips = project
        .arrangement
        .lanes
        .iter()
        .flat_map(|lane| &lane.clips)
        .chain(project.launcher.columns.iter().flat_map(|c| c.slots.iter().filter_map(|s| s.clip.as_ref())));
    let mut files = std::collections::BTreeMap::new();
    for clip in clips {
        let Some(content) = project.content(clip.content) else { continue };
        for lane in &content.lanes {
            if let suhina_engine::model::LaneData::Audio(region) = &lane.data
                && let Some(audio) = session.audio().files.get(&region.file)
            {
                files.insert(region.file.as_str(), audio);
            }
        }
    }
    if files.is_empty() {
        menu::entry(ui, "Load an audio clip first", None, false);
        return None;
    }
    let current = ui.data(|d| d.get_temp::<Weak<AudioData>>(id)).and_then(|w| w.upgrade());
    let chosen = current.filter(|a| files.values().any(|b| Arc::ptr_eq(a, b)));
    let open = id.with("open");
    let expanded = ui.data(|d| d.get_temp::<bool>(open)).unwrap_or(false);
    let caption = if chosen.is_some() { "Change audio source…" } else { "Detect key from…" };
    if menu::entry(ui, caption, None, true).clicked() {
        ui.data_mut(|d| d.insert_temp(open, !expanded));
    }
    if expanded {
        egui::ScrollArea::vertical().max_height(180.).show(ui, |ui| {
            for (file, audio) in files {
                let name = std::path::Path::new(file).file_name().and_then(|s| s.to_str()).unwrap_or(file);
                let (face, _) = crate::kit::table::middle_cut(
                    ui.painter(),
                    name,
                    &crate::kit::theme::ui_font(crate::kit::theme::TEXT),
                    135.,
                );
                let row = menu::Entry::new(&face).named(name).show(ui).on_hover_text(file);
                if row.clicked() {
                    ui.data_mut(|d| {
                        d.insert_temp(id, Arc::downgrade(audio));
                        d.insert_temp(open, false);
                    });
                    ui.ctx().request_repaint();
                }
            }
        });
        return None;
    }
    chosen
}

#[derive(Clone)]
struct MainScan {
    project: suhina_session::ProjectId,
    stamp: suhina_session::MainWaveformStamp,
    result: Arc<OnceLock<Result<MusicEstimate, String>>>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}

fn main_suggestion(ui: &mut Ui, app: &mut App) -> Option<Suggestion> {
    let project = app.projects.active()?;
    let session = app.projects.get_mut(project)?;
    let id = egui::Id::unique("main-key-scan");
    let mut current = ui.data(|d| d.get_temp::<MainScan>(id));
    if let Some(scan) = &current
        && (scan.project != project || scan.stamp != session.main_waveform_stamp())
    {
        scan.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        ui.data_mut(|d| d.remove::<MainScan>(id));
        current = None;
    }
    let available = session.project().arrangement.lanes.iter().any(|l| !l.clips.is_empty());
    let busy = current.as_ref().is_some_and(|scan| scan.result.get().is_none());
    let label = if busy { "Analyzing Main…" } else { "Detect from Main" };
    if menu::entry(ui, label, None, available && !busy)
        .on_hover_text("Estimate key and tempo from the middle of Main with solos, mutes and effects.")
        .clicked()
    {
        let job = session.main_waveform_job(false);
        let scan =
            MainScan { project, stamp: session.main_waveform_stamp(), result: Arc::default(), cancel: Arc::default() };
        let worker = scan.clone();
        let ctx = ui.ctx().clone();
        if std::thread::Builder::new()
            .name("main-key".into())
            .spawn(move || {
                let _ = worker.result.set(job.main_music(&worker.cancel).map_err(String::from));
                ctx.request_repaint();
            })
            .is_err()
        {
            let _ = scan.result.set(Err("Could not start worker".into()));
        }
        ui.data_mut(|d| d.insert_temp(id, scan));
        ui.ctx().request_repaint();
        return None;
    }
    match current.as_ref()?.result.get()? {
        Ok(result) => offer(ui, result, "Main"),
        Err(reason) => {
            menu::entry(ui, "Main unavailable", None, false).on_hover_text(reason);
            None
        }
    }
}

pub(super) fn suggestion(ui: &mut Ui, app: &mut App) -> Option<Suggestion> {
    if let Some(scale) = main_suggestion(ui, app) {
        return Some(scale);
    }
    let audio = source_picker(ui, app)?;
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
                    let _ = result.set(MusicEstimate::source(&audio));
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
        menu::entry(ui, "Detecting key and BPM…", None, false);
        return None;
    };
    offer(ui, estimate, "Source")
}

fn offer(ui: &mut Ui, result: &MusicEstimate, source: &str) -> Option<Suggestion> {
    let mut choice = None;
    if let Some(key) = &result.key {
        if let Some(scale) = offer_scale(ui, key, source) {
            choice = Some(Suggestion::Scale(scale));
        }
    } else {
        let tip = if source == "Main" {
            "Check mute and solo. Try a sustained chord track if the middle of the arrangement is silent or mostly drums."
        } else {
            "Select a clip with several pitched notes. The original source is measured before edits."
        };
        menu::entry(ui, &format!("{source}: key uncertain"), None, false).on_hover_text(tip);
    }
    if let Some(bpm) = result.bpm {
        if menu::entry(ui, &format!("Use {source} {bpm} BPM"), None, true)
            .on_hover_text(
                "Set project tempo. Check for half or double time first. MIDI and warped clips follow the new tempo.",
            )
            .clicked()
        {
            choice = Some(Suggestion::Tempo(bpm));
        }
    } else {
        menu::entry(ui, &format!("{source}: no steady beat"), None, false)
            .on_hover_text("Try a drum track with at least six seconds of regular beats.");
    }
    choice
}

fn offer_scale(ui: &mut Ui, key: &suhina_media::KeyEstimate, source: &str) -> Option<Scale> {
    let mode = match key.mode {
        suhina_media::Mode::Major => ScaleMode::Major,
        suhina_media::Mode::Minor => ScaleMode::Minor,
    };
    let scale = Scale::new(key.root as u8, mode)?;
    let label = if source == "Main" { format!("Use Main {}", key.name) } else { format!("Use detected {}", key.name) };
    menu::entry(ui, &label, None, true)
        .on_hover_text(format!(
            "{source} before any further edits. {} · fit {:.2} of 1. Sets the project scale.",
            key.camelot, key.confidence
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
    fn a_tempo_without_a_key_waits_for_a_click() {
        let estimate = MusicEstimate { key: None, bpm: Some(128.) };
        let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
            move |ui, picked: &mut Option<Suggestion>| {
                if let Some(choice) = offer(ui, &estimate, "Main") {
                    *picked = Some(choice);
                }
            },
            None,
        );
        h.run();
        h.get_by_label("Main: key uncertain");
        assert!(h.state().is_none());
        h.get_by_label("Use Main 128 BPM").click();
        h.run();
        assert_eq!(*h.state(), Some(Suggestion::Tempo(128.)));
    }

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
            |ui, (app, picked): &mut (App, Option<Suggestion>)| {
                if let Some(scale) = suggestion(ui, app) {
                    *picked = Some(scale);
                }
            },
            (app, None),
        );
        h.run();
        let scan = h.ctx.data(|d| d.get_temp::<Scan>(egui::Id::unique("source-key"))).unwrap();
        assert_eq!(scan.result.wait().key.as_ref().unwrap().name, "C major");
        h.run();
        assert!(h.state().1.is_none());
        h.get_by_label("Use detected C major").click();
        h.run();
        assert_eq!(h.state().1, Scale::new(0, ScaleMode::Major).map(Suggestion::Scale));
        h.state_mut().0.view.selected_slot = None;
        h.run();
        assert!(h.query_by_label("Use detected C major").is_none());
        h.get_by_label("Detect key from…").click();
        h.run();
        h.get_by_label("test.wav").click();
        h.run();
        assert!(h.query_by_label("Use detected C major").is_some());
        h.state_mut().0.set_session(Session::new(suhina_session::blank_project()), &[]);
        h.run();
        assert!(h.query_by_label("Use detected C major").is_none());
        assert!(h.query_by_label("Load an audio clip first").is_some());
    }
}
