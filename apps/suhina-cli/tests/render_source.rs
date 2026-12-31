// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `suhina-cli render --source`: the node is a track's id or its name, and the warnings name only
//! the files that are missing.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use suhina_engine::model::*;

/// A folder of the test's own, with a project of short constant tones: `Song/a.wav` (0.25), beside
/// the project, on the track with id 7, `Samples/b.wav` (0.5), outside its folder, on the track
/// with id 9, and `Song/gone.wav`, which is not there, on the track with id 11 when `gone`.
struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str, names: [&str; 2], gone: bool) -> Self {
        let dir = std::env::temp_dir().join(format!("suhina-cli-render-source-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["Song", "Samples", "data", "settings"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        tone(&dir.join("Song/a.wav"), 0.25);
        tone(&dir.join("Samples/b.wav"), 0.5);
        let mut project = Project::default();
        let mut add = |id: u32, name: &str, file: &str| {
            project.tracks.push(Track {
                content: ContentKinds { notes: false, audio: true },
                channel: Some(ChannelId(id)),
                ..Track::new(TrackId(id), name)
            });
            project.channels.push(Channel::new(ChannelId(id), name));
            project.contents.push(ClipContent {
                linked: false,
                id: ContentId(id),
                name: name.into(),
                length: 1.0,
                lanes: vec![ContentLane { target: None, data: LaneData::Audio(AudioRegion::new(file)) }].into(),
                extensions: Extensions::default(),
                scale: None,
            });
            project.arrangement.lanes.push(ArrangementLane {
                id: Default::default(),
                name: name.into(),
                track: Some(TrackId(id)),
                clips: vec![Clip::new(ContentId(id), 0.0, 1.0)],
            });
        };
        add(7, names[0], "a.wav");
        add(9, names[1], "../Samples/b.wav");
        if gone {
            add(11, "Gone", "gone.wav");
        }
        suhina_project_file::write_file(&dir.join("Song/song.p1proj"), &project).unwrap();
        Self { dir }
    }

    /// Renders `source`: the peak of what was written and the warnings, or the error.
    fn render(&self, source: &str) -> Result<(f32, Vec<String>), String> {
        let out = self.dir.join("out.wav");
        let _ = std::fs::remove_file(&out);
        // Run from a folder that is not the project's, with no settings or library of the person's.
        let run = Command::new(env!("CARGO_BIN_EXE_suhina-cli"))
            .current_dir(&self.dir)
            .env("SUHINA_DATA", self.dir.join("data"))
            .env("APPDATA", self.dir.join("settings"))
            .env("XDG_CONFIG_HOME", self.dir.join("settings"))
            .arg("render")
            .arg(self.dir.join("Song/song.p1proj"))
            .arg("-o")
            .arg(&out)
            .args(["--source", source])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stderr).into_owned();
        if !run.status.success() {
            return Err(said);
        }
        let peak = hound::WavReader::open(&out)
            .unwrap()
            .samples::<f32>()
            .map(Result::unwrap)
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        Ok((peak, said.lines().filter(|line| line.starts_with("warning:")).map(str::to_string).collect()))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn tone(path: &Path, level: f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for _ in 0..24_000 {
        writer.write_sample(level).unwrap();
    }
    writer.finalize().unwrap();
}

/// The help and `docs/spec/export.md` offer a track's id beside its name: both render the same.
#[test]
fn a_track_is_named_by_its_id_or_its_name() {
    let song = Fixture::new("id", ["Quiet", "Loud"], false);
    let peak = |source: &str| song.render(source).unwrap().0;
    let (quiet, loud) = (peak("Quiet"), peak("Loud"));
    assert!(quiet > 0.1 && (loud / quiet - 2.0).abs() < 0.01, "the tracks can be told apart: {quiet} {loud}");
    assert_eq!(peak("7").to_bits(), quiet.to_bits());
    assert_eq!(peak("9").to_bits(), loud.to_bits());
    let unknown = song.render("8").unwrap_err();
    assert!(unknown.contains("no track named \"8\""), "{unknown}");
}

/// A track whose name is a number is still found by it, unless another track has that id.
#[test]
fn a_number_that_is_no_tracks_id_is_a_name() {
    let song = Fixture::new("number", ["808", "7"], false);
    let peak = |source: &str| song.render(source).unwrap().0;
    let (quiet, loud) = (peak("808"), peak("9"));
    assert!((loud / quiet - 2.0).abs() < 0.01, "808 is the quiet track's name: {quiet} {loud}");
    assert_eq!(peak("7").to_bits(), quiet.to_bits(), "7 is the quiet track's id before it is the loud one's name");
}

/// Files beside the project and outside its folder were read, so nothing is said about them.
#[test]
fn files_that_were_read_are_not_called_missing() {
    let song = Fixture::new("read", ["Quiet", "Loud"], false);
    let (peak, warnings) = song.render("Quiet").unwrap();
    assert!(peak > 0.1, "the file was read: {peak}");
    assert_eq!(warnings, Vec::<String>::new());
}

/// A file that is not there is still named, alone.
#[test]
fn a_missing_file_is_still_named() {
    let song = Fixture::new("gone", ["Quiet", "Loud"], true);
    let (_, warnings) = song.render("Quiet").unwrap();
    assert!(!warnings.is_empty());
    assert!(warnings.iter().all(|warning| warning.contains("gone.wav")), "{warnings:?}");
}
