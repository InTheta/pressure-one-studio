// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Recover editable notes alongside the exact sound printed by Cloud Studio.
use super::*;
use std::io::Read;
use suhina_engine::model::Note;

// Cloud encodePattern writes a 16-byte PCM fmt chunk followed by p1md.
// Read only that bounded header from the worker's own generated filename.
pub(super) fn pattern(path: &Path, tempo: f64, length: f64) -> Option<Vec<Note>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0; 44];
    file.read_exact(&mut header).ok()?;
    if &header[..4] != b"RIFF" || &header[8..16] != b"WAVEfmt " || &header[36..40] != b"p1md" {
        return Some(vec![]);
    }
    let size = u32::from_le_bytes(header[40..].try_into().ok()?) as usize;
    if size > 128 * 1024 {
        return None;
    }
    let mut bytes = vec![0; size];
    file.read_exact(&mut bytes).ok()?;
    let data: Value = serde_json::from_slice(&bytes).ok()?;
    if data["version"] != 1 {
        return None;
    }
    let per_tick = tempo / number(&data["bpm"], 20., 400.)? / 96.;
    let mut notes = Vec::new();
    for row in data["notes"].as_array().filter(|n| n.len() <= 2048)? {
        let [pitch, start, duration, velocity] = serde_json::from_value::<[u32; 4]>(row.clone()).ok()?;
        if pitch > 127
            || duration == 0
            || !(1..=127).contains(&velocity)
            || f64::from(start.checked_add(duration)?) * per_tick > length + 1e-5
        {
            return None;
        }
        notes.push(Note::new(
            f64::from(start) * per_tick,
            f64::from(duration) * per_tick,
            pitch as u8,
            velocity as f32 / 127.,
        ));
    }
    notes.sort_by(|a, b| a.time.total_cmp(&b.time));
    Some(notes)
}

pub(super) fn restore(folder: &Path, p: &mut Project, mix: &Value, notices: &mut Vec<&'static str>) {
    let mut added = false;
    let mut unreadable = false;
    for (i, t) in mix["tracks"].as_array().into_iter().flatten().enumerate() {
        let relative = format!("Audio/Track {}.wav", i + 1);
        if t["file"] != relative {
            continue;
        }
        let length = p.contents[i].length;
        let Some(notes) = pattern(&folder.join(relative), p.transport.tempo_bpm, length) else {
            unreadable = true;
            continue;
        };
        if notes.is_empty() {
            continue;
        }
        // The native master has ID 100. Allocate above all existing routes.
        let id = p.channels.iter().map(|c| c.id.0).chain(p.tracks.iter().map(|t| t.id.0)).max().unwrap_or(0) + 1;
        let name = format!("{} MIDI", p.tracks[i].name);
        let output = p.channels[i].output;
        let clips = p.arrangement.lanes[i]
            .clips
            .iter()
            .map(|source| {
                let mut clip = Clip::new(ContentId(id), source.start, source.length);
                clip.offset = source.offset;
                clip
            })
            .collect();
        p.contents.push(ClipContent {
            linked: false,
            id: ContentId(id),
            name: name.clone(),
            length,
            lanes: vec![ContentLane { target: None, data: LaneData::Notes(notes.into()) }].into(),
            extensions: Extensions::default(),
            scale: None,
        });
        p.tracks.push(Track {
            channel: Some(ChannelId(id)),
            content: ContentKinds { notes: true, audio: false },
            ..Track::new(TrackId(id), &name)
        });
        let main = p.channels.iter().position(|c| c.role == ChannelRole::Master).unwrap_or(p.channels.len());
        p.channels.insert(main, Channel { mute: true, output, ..Channel::new(ChannelId(id), &name) });
        p.arrangement.lanes.push(ArrangementLane {
            name,
            track: Some(TrackId(id)),
            clips,
            ..ArrangementLane::default()
        });
        p.launcher.columns.push(LauncherColumn {
            track: TrackId(id),
            slots: vec![Slot { clip: None, has_stop: true }; p.launcher.scenes.len()],
        });
        added = true;
    }
    if added {
        notices.push("Editable MIDI tracks start muted. Add an instrument, mute the matching audio and unmute MIDI to play your edits.");
    }
    if unreadable {
        notices.push("Some pattern data could not be read. The original audio is still included.");
    }
}
