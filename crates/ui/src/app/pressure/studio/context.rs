// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the open project says about its own music: tempo, meter, scale and the selected part.
//! It is read from project data, never from audio. Nothing here is sent anywhere until the
//! musician adds it to a field they can read first.
use super::Value;
use suhina_engine::model::{ClipId, Project, Scale, ScaleMode};

#[derive(Debug, Clone, PartialEq)]
pub(in crate::app) struct Context {
    /// The tempo where the selection starts, or at the start of the song.
    bpm: f64,
    /// The song changes tempo, so one number does not describe all of it.
    varies: bool,
    meter: (u8, u8),
    start: Option<f64>,
    location: String,
    /// The selected clip's scale, or the one the project gives new clips.
    scale: Option<Scale>,
    /// What is selected, in the words of the focus picker, with its length in beats and seconds.
    part: Option<(String, Option<(f64, f64)>)>,
}

fn number(value: f64) -> String {
    let rounded = (value * 100.).round() / 100.;
    format!("{rounded}")
}

impl Context {
    /// `parts` are the focus picker's entries, the most specific selection first.
    pub(in crate::app) fn read(project: &Project, parts: &[(String, Value)]) -> Self {
        let part = parts.first();
        let data = part.map(|(_, data)| data).unwrap_or(&Value::Null);
        let ids = data["clips"].as_array().map_or(&[][..], Vec::as_slice);
        let mut span = data["start"].as_f64().zip(data["end"].as_f64());
        let mut scale = None;
        let mut conflict = false;
        let mut names = Vec::new();
        // Only the selected tracks contribute keys. A disagreement must not silently pick the first.
        if !ids.is_empty() || span.is_some() {
            let selected: std::collections::BTreeSet<_> =
                ids.iter().filter_map(|v| u32::try_from(v.as_u64()?).ok().map(ClipId)).collect();
            let tracks = data["tracks"].as_array().map_or(&[][..], Vec::as_slice);
            let mut keys = std::collections::BTreeMap::new();
            for lane in &project.arrangement.lanes {
                let Some(track) = lane.track else { continue };
                if selected.is_empty() && !tracks.iter().any(|id| *id == track.0) && data["track"] != track.0 {
                    continue;
                }
                let mut named = false;
                for clip in &lane.clips {
                    let last = clip.start + clip.length;
                    if !selected.is_empty() {
                        if !selected.contains(&clip.id) {
                            continue;
                        }
                        span = Some(span.map_or((clip.start, last), |(a, b)| (a.min(clip.start), b.max(last))));
                    } else if !clip.enabled || !span.is_some_and(|(a, b)| clip.start < b && last > a) {
                        continue;
                    }
                    if !named && names.len() < 4 && (ids.len() > 1 || tracks.len() > 1) {
                        let name = project.shown_track_name(track);
                        if !names.contains(&name) {
                            names.push(name);
                        }
                        named = true;
                    }
                    keys.insert(clip.content, None);
                }
            }
            for content in &project.contents {
                if let Some(key) = keys.get_mut(&content.id) {
                    *key = content.scale;
                }
            }
            for key in keys.into_values() {
                if let Some(key) = key.or(project.default_scale) {
                    conflict |= scale.is_some_and(|other| other != key);
                    scale = Some(key);
                }
            }
        }
        let span = span.filter(|(a, b)| a.is_finite() && b.is_finite() && *a >= 0. && b > a);
        let start = span.map(|(a, _)| a);
        let map = project.transport.tempo_map(1.);
        let meter = project.transport.meter();
        let pos = meter.position(start.unwrap_or_default());
        let time = pos.time_signature;
        let mut location = String::new();
        if let Some((a, b)) = span {
            let pulse = 1. + (a - pos.bar_start) * f64::from(time.denominator) / 4.;
            location = format!(
                "Bar {}, beat {} ({} s from start)",
                pos.bar.saturating_add(1),
                number(pulse),
                number(map.time_at(a))
            );
            if meter.changes().any(|(_, beat, _)| beat > a && beat < b) {
                location += ", meter changes";
            }
            if !names.is_empty() {
                location += &format!(" · {}", names.join(", "));
            }
        }
        if conflict {
            location += " · mixed keys";
        }
        Self {
            start,
            location,
            bpm: map.bpm_at(start.unwrap_or_default()),
            varies: !map.is_constant(),
            meter: (time.numerator, time.denominator),
            scale: if conflict { None } else { scale.or(project.default_scale) },
            part: part.map(|(label, _)| {
                (label.clone(), span.map(|(start, end)| (end - start, map.span(start, end - start))))
            }),
        }
    }

    pub(super) fn start(&self) -> Option<f64> {
        self.start.filter(|beat| (0.0..=10_000_000.0).contains(beat))
    }

    /// The tempo as a whole number, as Suno's sound tempo takes it.
    pub(super) fn tempo(&self) -> Option<u64> {
        let bpm = self.bpm.round();
        (1. ..=300.).contains(&bpm).then_some(bpm as u64)
    }

    /// The key as Suno names it. Other modes have no name there, so none is offered for them.
    pub(super) fn key(&self) -> Option<String> {
        let scale = self.scale?;
        match scale.mode {
            ScaleMode::Major => Some(scale.root_name().to_owned()),
            ScaleMode::Minor => Some(format!("{}m", scale.root_name())),
            _ => None,
        }
    }

    /// Tempo and scale as terms of a style prompt.
    pub(super) fn terms(&self) -> Vec<String> {
        let mut terms = vec![format!("{} BPM", number(self.bpm))];
        terms.extend(self.scale.map(Scale::describe));
        terms
    }

    /// Whole seconds of the selection, when a song that long can be asked for.
    pub(super) fn seconds(&self) -> Option<u64> {
        let (_, seconds) = self.part.as_ref()?.1?;
        let seconds = seconds.round();
        (15. ..=360.).contains(&seconds).then_some(seconds as u64)
    }

    /// One line on the project, to be read before it is added to a brief.
    pub(super) fn summary(&self) -> String {
        let mut line = self.terms().join(", ");
        line += &format!(", {}/{}", self.meter.0, self.meter.1);
        if self.varies {
            line += ", tempo changes";
        }
        if !self.location.is_empty() {
            line += &format!(". {}", self.location);
        }
        if let Some((name, length)) = &self.part {
            line += &format!(". Selected: {name}");
            if let Some((beats, seconds)) = length {
                line += &format!(" ({} beats, {} s)", number(*beats), number(*seconds));
            }
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn project() -> Project {
        let mut project = crate::demo::demo_project();
        project.transport.tempo_bpm = 120.;
        project.transport.tempo_changes = Default::default();
        project.default_scale = Scale::new(6, ScaleMode::Minor);
        project
    }

    #[test]
    fn facts_come_from_the_project_and_the_selection() {
        let project = project();
        let none = Context::read(&project, &[]);
        assert_eq!(none.tempo(), Some(120));
        assert_eq!(none.key().as_deref(), Some("F#m"));
        assert_eq!(none.terms(), ["120 BPM", "F# minor"]);
        assert_eq!(none.seconds(), None);
        assert!(!none.summary().contains("Selected"));
        let time = json!({"kind":"time","tracks":[1],"start":8.,"end":72.});
        let some = Context::read(&project, &[("Bass › beats 8–72".into(), time)]);
        assert_eq!(some.seconds(), Some(32));
        assert!(some.summary().ends_with("Selected: Bass › beats 8–72 (64 beats, 32 s)"), "{}", some.summary());
    }

    #[test]
    fn a_clips_own_scale_wins_and_modes_without_a_suno_key_offer_none() {
        let mut project = project();
        let clip = project.arrangement.lanes.iter().flat_map(|l| l.clips.iter()).next().unwrap().clone();
        for content in project.contents.iter_mut().filter(|c| c.id == clip.content) {
            content.scale = Scale::new(2, ScaleMode::Dorian);
        }
        let parts = [("Clip".to_owned(), json!({"kind":"clips","clips":[clip.id.0]}))];
        let context = Context::read(&project, &parts);
        assert_eq!(context.key(), None);
        assert_eq!(context.terms().last().map(String::as_str), Some("D dorian"));
        // A clip that is gone falls back to the project rather than guessing.
        let gone = [("Clip".to_owned(), json!({"kind":"clips","clips":[u32::MAX]}))];
        assert_eq!(Context::read(&project, &gone).key().as_deref(), Some("F#m"));
    }

    #[test]
    fn lengths_suno_cannot_make_are_not_offered() {
        let project = project();
        for (end, seconds) in [(8., None), (30., Some(15)), (720., Some(360)), (900., None)] {
            let time = json!({"kind":"time","tracks":[1],"start":0.,"end":end});
            assert_eq!(Context::read(&project, &[("Part".into(), time)]).seconds(), seconds, "{end}");
        }
    }

    #[test]
    fn a_later_selection_uses_its_own_meter_and_local_tempo() {
        use suhina_engine::model::{TempoPoint, TimeSignature, TimeSignatureChange};
        let mut p = project();
        p.transport.time_signature = TimeSignature { numerator: 4, denominator: 4 };
        p.transport.time_signature_changes =
            vec![TimeSignatureChange { bar: 2, time_signature: TimeSignature { numerator: 6, denominator: 8 } }];
        p.transport.tempo_changes = vec![TempoPoint { beat: 8., bpm: 60., ramp: false }].into();
        let parts = [("Keys".into(), json!({"kind":"time","tracks":[900],"start":8.5,"end":24.5}))];
        let c = Context::read(&p, &parts);
        assert_eq!(c.tempo(), Some(60));
        assert_eq!(c.seconds(), Some(16));
        assert_eq!(c.start(), Some(8.5));
        assert!(c.summary().contains("6/8"));
        assert!(c.summary().contains("Bar 3, beat 2 (4.5 s from start)"), "{}", c.summary());
    }

    #[test]
    fn selected_clips_use_their_full_span_and_never_guess_between_different_keys() {
        let mut p = project();
        let first = p.arrangement.lanes.iter().flat_map(|lane| lane.clips.iter()).next().unwrap().clone();
        let mut second = first.clone();
        second.id = ClipId(909);
        second.start = first.start + first.length + 3.;
        let mut content = p.content(first.content).unwrap().clone();
        content.id = suhina_engine::model::ContentId(901);
        content.scale = Scale::new(0, ScaleMode::Major);
        second.content = content.id;
        p.contents.push(content);
        let lane = p.arrangement.lanes.iter_mut().find(|lane| !lane.clips.is_empty()).unwrap();
        lane.clips.push(second.clone());
        let parts = [("Two parts".into(), json!({"kind":"clips","clips":[second.id.0,first.id.0]}))];
        let c = Context::read(&p, &parts);
        assert_eq!(c.start(), Some(first.start));
        assert_eq!(c.key(), None);
        assert!(c.summary().contains("mixed keys"));
        assert_eq!(c.part.unwrap().1.unwrap().0, first.length + second.length + 3.);
    }
}
