// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::{fs, process::Command};

#[test]
fn never_treat_urls_or_relative_paths_as_local_files() {
    for input in ["https://example.invalid/clip.mp4", "file:///clip.mp4", "clip.mp4", "pipe:0"] {
        assert!(media::load(input.into()).is_err());
    }
}

#[test]
#[ignore = "Requires local FFmpeg and ffprobe with lavfi, libx264 and AAC"]
fn local_preview_trim_retains_audio_and_refuses_overwrites() {
    let dir = std::env::temp_dir().join(format!("pressure-video-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let input = dir.join("test & sample.mp4");
    let dest = dir.join("clip.mp4");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-n",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x90:rate=30:duration=2",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-c:v",
                "libx264",
                "-c:a",
                "aac"
            ])
            .arg(&input)
            .status()
            .unwrap()
            .success()
    );
    let preview = media::load(input.clone()).unwrap();
    assert_eq!(preview.frames.len(), media::FRAME * media::FPS * 2);
    assert!(preview.peaks.iter().any(|v| *v > 0.03));
    let source = &preview.source;
    assert!(source.trim(0.0, 1.0, &input).is_err());
    for (a, b) in [(1., 0.), (-1., 1.), (0., 3.), (0., f64::NAN)] {
        assert!(source.trim(a, b, &dest).is_err());
    }
    assert!(!dest.exists());
    source.trim(0.5, 1.5, &dest).unwrap();
    let trimmed = media::load(dest.clone()).unwrap();
    assert!((trimmed.source.duration - 1.0).abs() < 0.1, "duration {}", trimmed.source.duration);
    assert!(trimmed.peaks.iter().any(|v| *v > 0.03));
    fs::remove_file(&dest).unwrap();
    fs::write(&input, b"changed").unwrap();
    assert!(source.trim(0.5, 1.5, &dest).is_err());
    assert!(!dest.exists());
    fs::remove_file(&input).unwrap();
    fs::remove_dir(&dir).unwrap();
}

#[test]
fn file_menu_opens_a_picker_once_without_a_project() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut app = super::super::App::new();
    app.run_menu_item("menu.video", &egui::Context::default(), &mut vec![]);
    assert!(app.video.open);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(vec2(420., 560.))
        .build_ui_state(|ui, app: &mut super::super::App| app.video.draw(ui.ctx()), app);
    harness.run();
    harness.get_by_label("Open video…").click();
    harness.run();
    assert_eq!(harness.state_mut().take_video_picker(), Some(false));
    assert_eq!(harness.state_mut().take_video_picker(), None);
}
