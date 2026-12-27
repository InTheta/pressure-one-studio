// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Isolate a passage of an imported recording, without writing its source.
use super::*;
use suhina_engine::model::{LaneData, Project};

#[derive(Debug, PartialEq)]
struct Phrase {
    track: TrackId,
    clip: u32,
    start: f64,
    end: f64,
    cuts: Vec<f64>,
}

fn phrases(project: &Project, beat: f64) -> Vec<Phrase> {
    if !(0.0..=10_000_000.).contains(&beat) {
        return vec![];
    }
    let meter = project.transport.meter();
    let bar = meter.position(beat).bar.saturating_sub(4);
    let left = meter.bar_start(bar);
    let right = meter.bar_start(bar.saturating_add(8));
    let mut rows = Vec::new();
    for lane in &project.arrangement.lanes {
        let Some(track) = lane.track else { continue };
        if project.track(track).is_none_or(|t| t.frozen) {
            continue;
        }
        for c in &lane.clips {
            let stop = c.start + c.length;
            if !c.enabled || !(c.start..stop).contains(&beat) || !stop.is_finite() {
                continue;
            }
            let Some(content) = project.content(c.content) else { continue };
            if !matches!(content.lanes.as_slice(),[l] if matches!(l.data,LaneData::Audio(_))) {
                continue;
            }
            let start = left.max(c.start);
            let end = right.min(stop);
            if !(start <= beat && beat < end) {
                continue;
            }
            let mut cuts = Vec::new();
            if start > c.start {
                cuts.push(start);
            }
            if end < stop {
                cuts.push(end);
            }
            rows.push(Phrase { track, clip: c.id.0, start, end, cuts });
        }
    }
    rows
}

impl Phrase {
    fn isolate(&self, s: &mut Session) -> Result<String, String> {
        let id = if self.cuts.is_empty() {
            self.clip
        } else {
            let result = s
                .execute("clip.split", &json!({"track":self.track.0,"clip":self.clip,"ats":self.cuts}))
                .map_err(|e| e.to_string())?;
            let index = usize::from(self.cuts.first() == Some(&self.start));
            result["clips"][index]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("Check the split before continuing")?
        };
        Ok(format!(
            "Preview a dropout by disabling only clip {id} on track {} from beat {} to {}. Explain how to undo it. Leave all other clips and source audio unchanged.",
            self.track.0, self.start, self.end
        ))
    }
}

impl Workspace {
    pub(super) fn recorded_set(&mut self, ui: &mut Ui, s: &mut Session, ready: bool) -> bool {
        let mut pick = None;
        let mut cue = None;
        let panel = ui.collapsing("Recorded set · marker edit", |ui| {
            if s.project().arrangement.markers.is_empty() {
                ui.small("Import a recording, then add a marker on the timeline.");
                return;
            }
            ui.small("Choose a marker to review up to eight bars. Check the beat grid first.");
            if !ready {
                ui.small("Finish the active task or clear the draft first.");
            }
            for (id, m) in s.project().arrangement.markers.entries() {
                ui.push_id(id.0, |ui| {
                    let label = format!("{} · beat {:.2}", m.name, m.beat);
                    let row = ui.collapsing(label, |ui| {
                        let options = phrases(s.project(), m.beat);
                        if options.is_empty() {
                            ui.small("Place the marker inside an enabled audio clip on an unfrozen track.");
                        }
                        for phrase in options {
                            let Some(track) = s.project().track(phrase.track) else { continue };
                            ui.push_id(phrase.clip, |ui| {
                                ui.label(format!("{} · beats {:.2}–{:.2}", track.name, phrase.start, phrase.end));

                                let can_cue = s.player().is_some() && phrase.end <= 120000. && self.task.is_none();
                                if can_cue {
                                    ui.small("Moves play start and replaces the loop. Press Play to listen. Undo restores the loop.");
                                } else if s.player().is_none() {
                                    ui.small("Connect audio output to preview.");
                                } else if phrase.end > 120000. {
                                    ui.small("Preview ends beyond the transport limit.");
                                } else {
                                    ui.small("Wait for the active task to finish before previewing.");
                                }
                                if review_button(ui, "Set preview loop", can_cue).clicked() {
                                    cue = Some((phrase.start, phrase.end));
                                }
                                let cuts = phrase.cuts.len();
                                let label = if cuts == 0 {
                                    "Draft dropout"
                                } else {
                                    let noun = if cuts == 1 { "cut" } else { "cuts" };
                                    ui.small(format!("Makes {cuts} {noun} now. Undo once to restore the clip. Source audio stays intact."));
                                    "Split and draft dropout"
                                };
                                ui.small("Review the mute request before sending. Drafting leaves audio enabled.");
                                if s.is_armed(phrase.track) {
                                    ui.small("Disarm the track before editing.");
                                } else if review_button(ui, label, ready).clicked() {
                                    pick = Some(phrase);
                                }
                            });
                        }
                    });
                    studio::show_focus(ui, &row.header_response);
                });
            }
        });
        studio::show_focus(ui, &panel.header_response);
        if let Some((start, end)) = cue {
            if let Err(e) = s.execute("transport.setLoop", &json!({"start":start,"end":end,"enabled":true})) {
                self.notice = e.to_string();
                return false;
            }
            self.notice = match s.execute("transport.setStart", &json!({"beats":start})) {
                Ok(_) => "Preview loop set. Press Play to listen.".into(),
                Err(e) => format!("Loop set, but could not move play start. {e}"),
            };
            return true;
        }
        let Some(phrase) = pick else { return false };
        match phrase.isolate(s) {
            Ok(goal) => {
                self.prepare(Focus::Time { tracks: vec![phrase.track.0], start: phrase.start, end: phrase.end }, goal);
                !phrase.cuts.is_empty()
            }
            Err(e) => {
                self.notice = e;
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_engine::model::*;
    fn recording() -> Session {
        let mut project = Project::default();
        let track = TrackId(1);
        project.tracks.push(Track::new(track, "Set"));
        project.contents.push(ClipContent {
            id: ContentId(1),
            name: "Set".into(),
            length: 96.,
            linked: false,
            scale: None,
            extensions: Default::default(),
            lanes: vec![ContentLane { target: None, data: LaneData::Audio(AudioRegion::new("fixture.wav")) }].into(),
        });
        project.arrangement.lanes.push(ArrangementLane {
            id: Default::default(),
            name: "Set".into(),
            track: Some(track),
            clips: vec![Clip::new(ContentId(1), 0., 96.)],
        });
        project.arrangement.markers.push(Marker::new(48., "Drop"));
        Session::new(project)
    }

    #[test]
    fn recorded_set_splits_once_preserves_source_and_undo() {
        let mut s = recording();
        let before = s.project().clone();
        let phrase = phrases(&before, before.arrangement.markers[0].beat).remove(0);
        assert_eq!(phrase.cuts, [32., 64.]);
        assert!(phrases(&before, 96.).is_empty());
        assert!(phrases(&before, f64::NAN).is_empty());
        assert_eq!(phrases(&before, 0.)[0].cuts, [32.]);
        assert_eq!(phrases(&before, 95.)[0].cuts, [76.]);
        let draft = phrase.isolate(&mut s).unwrap();
        let clips = &s.project().arrangement.lanes[0].clips;
        assert_eq!(clips.len(), 3);
        assert!(draft.contains(&format!("clip {} ", clips[1].id.0)));
        assert_eq!((clips[1].start, clips[1].length, clips[1].offset), (32., 32., 32.));
        assert_eq!(before.contents, s.project().contents);
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(before.arrangement, s.project().arrangement);
    }

    #[test]
    fn recorded_set_panel_previews_before_cutting_and_revokes_consent() {
        use egui_kittest::{Harness, kittest::Queryable};
        let s = recording();
        let w = Workspace { current: Some((1, s.studio_identity())), consent: true, ..Default::default() };
        let mut h = Harness::builder().allow_missing_glyphs().with_size((310., 720.)).build_ui_state(
            |ui, state: &mut (Workspace, Session)| {
                state.0.review_session(ui, &mut state.1);
            },
            (w, s),
        );
        h.run_steps(3);
        h.get_by_label("Recorded set · marker edit").click();
        h.run_steps(20);
        h.get_by_label("Drop · beat 48.00").click();
        h.run_steps(20);
        assert_eq!(h.state().1.project().arrangement.lanes[0].clips.len(), 1);
        h.get_by_label("Connect audio output to preview.");
        h.get_by_label("Makes 2 cuts now. Undo once to restore the clip. Source audio stays intact.");
        let split = h.get_by_label("Split and draft dropout");
        assert!(split.rect().right() <= 310.);
        split.click();
        h.run_steps(3);
        let (w, s) = h.state();
        assert_eq!(s.project().arrangement.lanes[0].clips.len(), 3);
        assert_eq!(w.focus, Some(Focus::Time { tracks: vec![1], start: 32., end: 64. }));
        assert!(!w.consent && w.task.is_none() && w.beside);
        assert!(w.goal.contains("dropout"));
    }
}
