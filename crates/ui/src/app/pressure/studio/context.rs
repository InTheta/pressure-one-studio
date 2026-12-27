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
        let clip = |id: &Value| {
            let id = ClipId(u32::try_from(id.as_u64()?).ok()?);
            project.arrangement.lanes.iter().flat_map(|lane| lane.clips.iter()).find(|clip| clip.id == id)
        };
        let part = parts.first();
        let clips = part.and_then(|(_, p)| p["clips"].as_array()).map_or(&[][..], Vec::as_slice);
        let chosen = clips.first().and_then(clip);
        let span = match (part, clips) {
            (Some((_, p)), _) if p["kind"] == "time" => p["start"].as_f64().zip(p["end"].as_f64()),
            (_, [_]) => chosen.map(|clip| (clip.start, clip.start + clip.length)),
            _ => None,
        }
        .filter(|(start, end)| start.is_finite() && end.is_finite() && *start >= 0. && end > start);
        let map = project.transport.tempo_map(1.);
        let time = project.transport.time_signature;
        Self {
            bpm: map.bpm_at(span.map_or(0., |(start, _)| start)),
            varies: !map.is_constant(),
            meter: (time.numerator, time.denominator),
            scale: chosen.and_then(|clip| project.content(clip.content)?.scale).or(project.default_scale),
            part: part.map(|(label, _)| {
                (label.clone(), span.map(|(start, end)| (end - start, map.span(start, end - start))))
            }),
        }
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
}
