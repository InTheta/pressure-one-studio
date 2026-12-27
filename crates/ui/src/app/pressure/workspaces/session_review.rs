// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Local, per-playback review. Only read published monitors on the UI thread.
use super::*;

#[derive(Default)]
pub(super) struct Review {
    owner: Option<Target>,
    previous: Option<(Instant, u64)>,
    hot_since: Option<Instant>,
    sustained: bool,
    dismissed: bool,
    missed: u64,
    peak: f32,
}

impl Review {
    fn update(&mut self, owner: Target, now: Instant, sample: Option<(f64, u64, f32)>) {
        if self.owner != Some(owner) {
            *self = Self { owner: Some(owner), ..Self::default() };
        }
        let Some((load, count, peak)) = sample else {
            self.previous = None;
            self.hot_since = None;
            return;
        };
        if let Some((then, old)) = self.previous {
            if now.duration_since(then) > Duration::from_secs(1) {
                self.hot_since = None;
            }
            self.missed = self.missed.saturating_add(count.saturating_sub(old));
        } else {
            self.dismissed = false;
            self.sustained = false;
            self.missed = 0;
            self.peak = 0.;
        }
        self.previous = Some((now, count));
        if load.is_finite() && load >= 85. {
            self.sustained |= now.duration_since(*self.hot_since.get_or_insert(now)) >= Duration::from_secs(3);
        } else {
            self.hot_since = None;
        }
        if peak.is_finite() {
            self.peak = self.peak.max(peak);
        }
    }

    pub(super) fn observe(&mut self, target: Target, s: &Session) {
        let sample = s.player().filter(|p| p.monitor().running()).map(|p| {
            let [l, r] = p.meter_monitor().main().peak;
            (p.cpu_monitor().load_percent(), p.plugin_misses().0, l.max(r))
        });
        self.update(target, Instant::now(), sample);
    }

    fn finding(&self) -> String {
        let mut text = String::new();
        if self.sustained {
            text.push_str("Renderer load stayed at 85% or higher for 3+ seconds. ");
        }
        if self.missed == 1 {
            text.push_str("One missed plug-in deadline. ");
        } else if self.missed > 1 {
            text.push_str(&format!("{} missed plug-in deadlines. ", self.missed));
        }
        if self.peak >= 1. {
            text.push_str(&format!(
                "Main peaked at {:.2} dBFS. Trim the mix and recheck export true peak.",
                20. * self.peak.log10()
            ));
        }
        text.truncate(text.trim_end().len());
        text
    }
}

impl Workspace {
    pub(super) fn prepare(&mut self, focus: Focus, goal: String) {
        self.set_focus(Some(focus));
        self.goal = goal;
        self.consent = false;
        self.level_draft = None;
        self.external = false;
        self.beside = true;
        self.grab_keys = true;
    }

    pub(in crate::app::pressure) fn review_session(&mut self, ui: &mut Ui, s: &mut Session) -> bool {
        if master::blocked(s)
            || s.comparing_mix()
            || s.arrangement_versions().1.is_some()
            || self.current.map(|t| t.1) != Some(s.studio_identity())
        {
            return false;
        }
        let ready = self.task.is_none() && self.goal.trim().is_empty();
        let review = &self.review;
        if review.owner == self.current && review.previous.is_none() && !review.dismissed {
            let finding = review.finding();
            if !finding.is_empty() {
                ui.strong("Last playback");
                ui.label(&finding);
                if review.sustained || review.missed > 0 {
                    ui.small("Session-wide readings. Increase the audio buffer and replay the same section.");
                    ui.small(
                        "To test a track, check cache space, disarm it and choose Freeze. Compare, then Unfreeze.",
                    );
                }
                if review_button(ui, "Dismiss playback summary", true)
                    .on_hover_text("Hide this summary until the next playback.")
                    .clicked()
                {
                    self.review.dismissed = true;
                } else if ready
                    && s.project().main_channel().is_some()
                    && review_button(ui, "Draft an explanation request", true).clicked()
                {
                    self.prepare(
                        Focus::Track(TrackId::MAIN.0),
                        format!("Explain these session readings. Suggest checks only. Do not attribute load to a track or plug-in or edit the project. {finding}"),
                    );
                }
                ui.separator();
            }
        }
        self.recorded_set(ui, s, ready && self.goal.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_review_tracks_contiguous_pressure_and_new_misses_only() {
        let mut r = Review::default();
        let now = Instant::now();
        let target = (1, 2);
        for i in [0, 1, 3, 4] {
            r.update(target, now + Duration::from_secs(i), Some((90., 100, 0.8)));
        }
        assert!(r.finding().is_empty());
        for i in 5..=6 {
            r.update(target, now + Duration::from_secs(i), Some((86., 102, 1.1)));
        }
        r.update(target, now + Duration::from_secs(7), None);
        assert!(r.sustained);
        assert_eq!(r.missed, 2);
        assert!(r.finding().contains("dBFS"));
        r.update(target, now + Duration::from_secs(8), Some((10., 99, 0.1)));
        r.update(target, now + Duration::from_secs(9), Some((10., 1, 0.1)));
        assert!(r.finding().is_empty());
        r.update(target, now + Duration::from_secs(10), Some((10., 4, 0.1)));
        r.update((2, 3), now + Duration::from_secs(11), None);
        assert!(r.finding().is_empty());
    }

    #[test]
    fn session_review_waits_for_stop_then_dismisses_without_a_task() {
        use egui_kittest::{Harness, kittest::Queryable};
        let s = Session::new(suhina_engine::model::Project::default());
        let owner = (1, s.studio_identity());
        let mut w = Workspace { current: Some(owner), ..Default::default() };
        let now = Instant::now();
        w.review.update(owner, now, Some((60., 45, 0.4)));
        w.review.update(owner, now + Duration::from_millis(250), Some((65., 46, 0.4)));
        let mut h = Harness::builder().allow_missing_glyphs().with_size((260., 640.)).build_ui_state(
            |ui, state: &mut (Workspace, Session)| {
                state.0.review_session(ui, &mut state.1);
            },
            (w, s),
        );
        h.run_steps(3);
        assert!(h.query_all_by_label("Last playback").next().is_none());
        h.state_mut().0.review.update(owner, now + Duration::from_secs(1), None);
        h.run_steps(3);
        h.get_by_label("Dismiss playback summary").click();
        h.run_steps(3);
        assert!(h.query_all_by_label("Last playback").next().is_none());
        assert!(h.state().0.task.is_none() && h.state().0.goal.is_empty());
        assert!(!h.state().1.can_undo());
        let review = &mut h.state_mut().0.review;
        review.update(owner, now + Duration::from_secs(2), None);
        assert!(review.dismissed);
        assert_eq!(review.finding(), "One missed plug-in deadline.");
        review.update(owner, now + Duration::from_secs(3), Some((30., 46, 1.1)));
        review.update(owner, now + Duration::from_secs(4), None);
        h.run_steps(3);
        h.get_by_label("Last playback");
        assert_eq!(h.state().0.review.missed, 0);
        assert!(h.state().0.review.finding().contains("dBFS"));
    }
}
