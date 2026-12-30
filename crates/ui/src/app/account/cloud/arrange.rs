// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! A saved web mix as a new native project: its sources, clip positions, levels, mutes and solos.
//! Whatever is not rebuilt is said before the project can be opened.
use super::*;
use suhina_engine::model::{
    ArrangementLane, AudioRegion, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds,
    ContentLane, Extensions, LaneData, LauncherColumn, Project, Slot, Track, TrackId,
};

mod patterns;

pub(super) struct Arranged {
    pub(super) path: PathBuf,
    pub(super) notes: Vec<&'static str>,
}

/// Seconds an arrangement may last. The web studio stops at 360.
const LONGEST: f64 = 361.0;

fn number(value: &Value, low: f64, high: f64) -> Option<f64> {
    value.as_f64().filter(|n| (low..=high).contains(n))
}

/// The project of a worker's reply. Web positions are seconds, so clips stay unwarped and only
/// the grid depends on the tempo.
fn project(mix: &Value) -> Option<Project> {
    let bpm = number(&mix["tempo"], 20.0, 400.0).unwrap_or(120.0);
    let beats = |seconds: f64| seconds * bpm / 60.0;
    let mut project = suhina_session::blank_project_with(false);
    project.transport.tempo_bpm = bpm;
    project.tracks.clear();
    project.channels.retain(|c| c.role == ChannelRole::Master);
    project.arrangement.lanes.clear();
    project.launcher.columns.clear();
    let master = project.channels.pop()?;
    let main = master.id;
    let scenes = project.launcher.scenes.len();
    let tracks = mix["tracks"].as_array().filter(|t| (1..=8).contains(&t.len()))?;
    for (id, track) in (1u32..).zip(tracks) {
        let name = track["name"].as_str()?;
        let file = track["file"].as_str()?;
        let seconds = number(&track["seconds"], 1e-6, LONGEST)?;
        project.tracks.push(Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(id)),
            ..Track::new(TrackId(id), name)
        });
        project.channels.push(Channel {
            volume: number(&track["gain"], 0.0, 1.5)?,
            mute: track["mute"].as_bool()?,
            solo: track["solo"].as_bool()?,
            output: Some(main),
            ..Channel::new(ChannelId(id), name)
        });
        let region = AudioRegion { duration_seconds: Some(seconds), ..AudioRegion::new(file) };
        project.contents.push(ClipContent {
            linked: false,
            id: ContentId(id),
            name: name.into(),
            length: beats(seconds),
            lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
            extensions: Extensions::default(),
            scale: None,
        });
        let cuts = track["clips"].as_array().filter(|c| (1..=64).contains(&c.len()))?;
        let mut clips: Vec<Clip> = Vec::with_capacity(cuts.len());
        let mut end = 0.0_f64;
        for cut in cuts {
            // Clips that touch on the web may overlap by a rounding error, never by more.
            let start = beats(number(&cut["start"], 0.0, LONGEST)?);
            if start < end - 1e-6 {
                return None;
            }
            let mut clip = Clip::new(ContentId(id), start.max(end), beats(number(&cut["length"], 1e-6, LONGEST)?));
            clip.offset = beats(number(&cut["offset"], 0.0, LONGEST)?);
            end = clip.start + clip.length;
            clips.push(clip);
        }
        project.arrangement.lanes.push(ArrangementLane {
            name: name.into(),
            track: Some(TrackId(id)),
            clips,
            ..ArrangementLane::default()
        });
        let slots = vec![Slot { clip: None, has_stop: true }; scenes];
        project.launcher.columns.push(LauncherColumn { track: TrackId(id), slots });
    }
    if let Some(routing) = mix.get("routing") {
        pressure_mix::restore(&mut project, master, routing.clone()).ok()?;
    } else {
        project.channels.push(master);
    }
    project.fill_track_colors();
    project.assign_ids().ok()?;
    Some(project)
}

/// What the user must know before opening. A part this version has no words for is still named.
fn notes(mix: &Value) -> Vec<&'static str> {
    let mut notes: Vec<&'static str> = Vec::new();
    for part in mix["unsupported"].as_array().into_iter().flatten() {
        // Older clients still need these notices. New clients have already
        // validated and reconstructed the supplied routing before calling notes.
        if mix.get("routing").is_some() && matches!(part.as_str(), Some("master" | "sidechain" | "returns")) {
            continue;
        }
        let note = match part.as_str() {
            Some("master") => "Not included: master effects.",
            Some("sidechain") => "Not included: sidechain ducking.",
            Some("returns") => "Not included: reverb and delay returns, and the sends to them.",
            _ => "Not included: other web edits this version can’t read.",
        };
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    if number(&mix["tempo"], 20.0, 400.0).is_none() {
        notes.push("No tempo was saved. The grid is set to 120 BPM and clips keep their positions in seconds.");
    }
    notes
}

/// Letters and digits of the mix's name, so that it cannot leave the folder or be a device name.
fn file_name(name: &str) -> String {
    let safe: String = name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).take(60).collect();
    let safe = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if safe.is_empty() { "Web mix".to_owned() } else { format!("Web mix - {safe}") };
    format!("{name}.{}", suhina_session::PROJECT_EXTENSION)
}

/// Writes the project beside the audio the worker downloaded. Never over an existing file.
pub(super) fn write(reply: &Value) -> Option<Arranged> {
    let mix = &reply["mix"];
    let folder = reply["folder"].as_str().map(Path::new).filter(|p| p.is_absolute())?;
    let path = folder.join(file_name(mix["name"].as_str()?));
    let mut project = project(mix)?;
    let mut notices = notes(mix);
    patterns::restore(folder, &mut project, mix, &mut notices);
    project.fill_track_colors();
    project.assign_ids().ok()?;
    if path.exists() {
        return None;
    }
    suhina_project_file::write_file(&path, &project).ok()?;
    Some(Arranged { path, notes: notices })
}

#[cfg(test)]
#[path = "arrange_tests.rs"]
mod tests;
