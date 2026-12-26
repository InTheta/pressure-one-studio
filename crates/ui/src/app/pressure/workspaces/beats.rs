// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Review the source attacks before cutting an arrangement clip.
use super::*;
use crate::kit::widgets::{Action, number_input};
use suhina_session::BeatSource;

struct Review {
    source: BeatSource,
    result: Receiver<Result<Value, String>>,
    report: Option<Value>,
    selected: usize,
}

#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    target: Option<(Target, u32)>,
    around: f64,
    lookback: f64,
    review: Option<Review>,
    notice: String,
}

impl Panel {
    fn launch(&mut self, ctx: &Context, source: BeatSource) {
        let (tx, rx) = channel();
        let worker = source.clone();
        let (at, span) = (self.around, self.lookback);
        let repaint = ctx.clone();
        self.notice.clear();
        if std::thread::Builder::new()
            .name("beat-grid".into())
            .spawn(move || {
                let _ = tx.send(worker.analyse(at, span).map_err(|e| e.to_string()));
                repaint.request_repaint();
            })
            .is_err()
        {
            self.notice = "Could not start beat analysis".into();
            return;
        }
        self.review = Some(Review { source, result: rx, report: None, selected: 0 });
    }

    fn draw(&mut self, ui: &mut Ui, s: &Session, target: Target, clip: Option<u32>) -> Option<Action> {
        if s.comparing_mix() {
            ui.label("Finish comparing mixes before reviewing the beat grid.");
            return None;
        }
        let Some(id) = clip else {
            self.target = None;
            self.review = None;
            ui.label("Select an arrangement audio clip, then choose the bar to check. Start with the drums for tempo.");
            return None;
        };
        let meter = s.project().transport.meter();
        let cursor = s.player().map(|p| p.monitor()).map(|m| if m.running() { m.beat() } else { m.start_beat() });
        if self.target != Some((target, id)) {
            self.target = Some((target, id));
            self.around = cursor.unwrap_or(0.).max(0.);
            self.lookback = 2.;
            self.review = None;
            self.notice.clear();
        }
        let p = meter.position(self.around);
        let mut bar = p.bar.saturating_add(1);
        let mut pulse = 1. + (self.around - p.bar_start) * f64::from(p.time_signature.denominator) / 4.;
        let prev = (self.around, self.lookback);
        let mut scan = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Clip {id}"));
            let l = ui.small("Bar");
            let changed =
                number_input(ui, None, egui::DragValue::new(&mut bar).range(1..=1_000_000)).labelled_by(l.id).changed();
            let start = meter.bar_start(bar.saturating_sub(1));
            let ts = meter.position(start).time_signature;
            let l = ui.small("Beat");
            if number_input(
                ui,
                None,
                egui::DragValue::new(&mut pulse).speed(0.125).range(1.0..=f64::from(ts.numerator) + 0.999),
            )
            .labelled_by(l.id)
            .changed()
                || changed
            {
                self.around = start + (pulse - 1.) * 4. / f64::from(ts.denominator.max(1));
            }
            if button_if(ui, "At cursor", cursor.is_some()).clicked() {
                self.around = cursor.unwrap_or(0.).max(0.);
            }
            let l = ui.small("Look back (beats)");
            number_input(ui, None, egui::DragValue::new(&mut self.lookback).speed(0.25).range(0.125..=16.))
                .labelled_by(l.id);
            let pending = self.review.as_ref().is_some_and(|r| r.report.is_none());
            scan = button_if(ui, if pending { "Analysing…" } else { "Check attacks" }, !pending).clicked();
            if button(ui, "Close").clicked() {
                self.open = false;
            }
        });
        if prev != (self.around, self.lookback) {
            self.review = None;
            self.notice.clear();
        }
        if self.review.is_some() || scan {
            match BeatSource::new(s, &json!({"clip":id})) {
                Ok(input) if scan => self.launch(ui.ctx(), input),
                Ok(input) if self.review.as_ref().is_some_and(|r| !r.source.unchanged(&input)) => {
                    self.review = None;
                    self.notice = "Clip or project changed. Check attacks again.".into();
                }
                Err(e) => {
                    self.review = None;
                    self.notice = e.to_string();
                }
                _ => {}
            }
        }
        if let Some(r) = &mut self.review
            && r.report.is_none()
        {
            match r.result.try_recv() {
                Ok(Ok(report)) => {
                    r.selected = report["transients"]
                        .as_array()
                        .and_then(|list| list.iter().position(|t| *t == report["pickup"]))
                        .unwrap_or(0);
                    r.report = Some(report);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                _ => {
                    self.notice = "Check a beat inside this clip and try again.".into();
                    self.review = None;
                }
            }
        }
        if !self.notice.is_empty() {
            ui.small(&self.notice);
        }
        let review = self.review.as_mut()?;
        let report = review.report.as_ref()?;
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            let bpm = report["project_bpm"].as_f64().unwrap_or_default();
            ui.small(format!("Project {bpm:.2} BPM"));
            if let Some(found) = report["source_bpm"].as_f64() {
                ui.label(format!("Source estimate {found:.1} BPM"));
                if (found - bpm).abs() > 0.05
                    && button_if(ui, "Set project tempo", report["can_correct"] == true)
                        .on_hover_text(
                            "Change the project tempo for aligned stems before any cuts. Audio keeps its speed.",
                        )
                        .on_disabled_hover_text("Correct tempo before splitting, moving or warping stems.")
                        .clicked()
                {
                    action =
                        Some(Action::new("clip.correctBeatGrid", json!({"clip":id,"expectedBpm":bpm,"bpm":found})));
                }
            } else {
                ui.small("No clear pulse");
            }
            if report["pickup"].is_object() {
                ui.strong("Attack before boundary");
            }
        });
        let hits = report["transients"].as_array()?;
        if hits.is_empty() {
            ui.small("No clear attacks in this range.");
        }
        egui::ScrollArea::horizontal().id_salt(("attack-row", target, id)).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (n, hit) in hits.iter().enumerate() {
                    let beat = hit["beat"].as_f64().unwrap_or_default();
                    let at = meter.position(beat);
                    let label = format!(
                        "{} · {:.2}",
                        at.bar.saturating_add(1),
                        1. + (beat - at.bar_start) * f64::from(at.time_signature.denominator) / 4.
                    );
                    ui.push_id(n, |ui| {
                        if choice_word(ui, &label, &label, review.selected == n).clicked() {
                            review.selected = n;
                        }
                    });
                }
            });
        });
        if let Some(hit) = hits.get(review.selected) {
            let beat = hit["beat"].as_f64()?;
            let seconds = hit["seconds"].as_f64()?;
            ui.horizontal_wrapped(|ui| {
                ui.small(format!("Source {seconds:.3} s   /   {:+.3} beats from boundary", beat - self.around));
                if button(ui, "Set start").clicked() {
                    action = Some(Action::new("transport.setStart", json!({"beats":beat})));
                }
                if button(ui, "Mark attack").clicked() {
                    action = Some(Action::new("marker.add", json!({"beat":beat,"name":"Attack"})));
                }
                if let Some(cut) = hit["safe_split_beat"].as_f64()
                    && button(ui, "Split 12 ms before").clicked()
                {
                    action = Some(Action::new("clip.split", json!({"clip":id,"at":cut})));
                }
            });
        }
        action
    }
}

impl crate::App {
    pub(super) fn show_beat_grid(&mut self, ui: &mut Ui) {
        if !self.engineer.studio_enabled
            || !self.engineer.workspace.beats.open
            || self.engineer.workspace.view != View::Arrangement
            || self.dialog_holds_actions()
            || self.settings_open
        {
            return;
        }
        let Some(target) = self.studio_target() else { return };
        let selected = self.arrangement.selected_clip();
        let Ok(session) = self.projects.session_mut(None) else { return };
        let clip = selected.or_else(|| session.selected_clip()).map(|(_, clip)| clip.0);
        let mut action = None;
        egui::Panel::top("studio-beat-grid").resizable(false).show(ui, |ui| {
            action = self.engineer.workspace.beats.draw(ui, session, target, clip);
        });
        if let Some(action) = action {
            self.run(&action);
        }
    }
}
