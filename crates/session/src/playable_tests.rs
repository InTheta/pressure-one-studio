// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::Session;
use serde_json::json;
use std::{fs, sync::Arc};
use suhina_engine::{LaunchCommand, RenderInputs, RenderOptions, Renderer, render_offline_from};
use suhina_model::{
    AudioData, AudioRegion, ClipContent, ContentId, ContentLane, LoopRange, StretchMode, TempoPoint, WarpMarker,
};

fn fixture(mode: StretchMode) -> (Project, AudioPool) {
    let mut p = crate::blank_project();
    p.transport.tempo_bpm = 100.;
    let mut clip = Clip::new(ContentId(1), 0., 16.);
    clip.audio.warped = true;
    clip.audio.stretch = mode;
    clip.audio.warp_markers = vec![WarpMarker { time: 0., audio_time: 0. }, WarpMarker { time: 16., audio_time: 8. }];
    clip.fade_in = 0.05;
    clip.fade_out = 0.1;
    clip.audio.gain = 0.8;
    let region = AudioRegion {
        file: "tone.wav".into(),
        absolute_file: None,
        sample_rate: Some(RATE),
        channels: Some(2),
        duration_seconds: Some(8.),
        stream: None,
    };
    p.contents.push(ClipContent {
        id: clip.content,
        name: "tone".into(),
        length: 16.,
        linked: false,
        scale: None,
        extensions: Default::default(),
        lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
    });
    p.arrangement.lanes[2].clips.push(clip);
    p.assign_ids().unwrap();
    let mut audio = AudioPool::new();
    let samples = (0..RATE * 8)
        .flat_map(|i| {
            let t = f64::from(i);
            [(0.031 * t).sin() as f32 * 0.5, if i % 17009 == 0 { 0.7 } else { 0. }]
        })
        .collect();
    audio.files.insert("tone.wav".into(), Arc::new(AudioData { samples, channels: 2, sample_rate: RATE }));
    (p, audio)
}

fn compare(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    assert!(a.iter().any(|v| v.abs() > 0.001));
    for ch in 0..2 {
        let mut peak = 0f64;
        let mut sum = 0.;
        for (x, y) in a.iter().zip(b).skip(ch).step_by(2) {
            let d = f64::from(*x) - f64::from(*y);
            peak = peak.max(d.abs());
            sum += d * d;
        }
        let rms = (sum / (a.len() / 2) as f64).sqrt();
        eprintln!("channel {ch} peak={peak} rms={rms}");
        assert!(peak <= 0.0001 && rms <= 0.00001);
    }
}
fn mix(p: &Project, a: &AudioPool) -> Vec<f32> {
    render_offline_from(p, RenderInputs::from_audio(a, crate::devices()), RATE, 512, None).unwrap()
}
fn replay(manifest: &Manifest, dir: &Path, base: &Project) -> AudioPool {
    let mut pool = AudioPool::new();
    let mut n = 0;
    for placement in &manifest.placements {
        let mut samples = vec![];
        for page in &placement.pages {
            let path = dir.join(format!("{n}.flac"));
            n += 1;
            page.verify(&fs::read(&path).unwrap()).unwrap();
            let data = suhina_media::decode_file(&path).unwrap();
            assert_eq!((data.channels, data.sample_rate, data.frames()), (2, RATE, page.frames as usize));
            samples.extend(data.samples.into_iter().map(|x| x * page.scale));
        }
        let clip =
            base.arrangement.lanes.iter().flat_map(|l| l.clips.iter()).find(|c| c.id.0 == placement.clip).unwrap();
        placement
            .bind(base, base, clip, 0., Arc::new(AudioData { samples, channels: 2, sample_rate: RATE }), &mut pool)
            .unwrap();
    }
    pool
}

#[test]
fn playable_placement_roundtrip() {
    for mode in [StretchMode::Smooth, StretchMode::HighQuality] {
        let (mut p, a) = fixture(mode);
        if mode == StretchMode::HighQuality {
            p.transport.tempo_changes = vec![TempoPoint { beat: 8., bpm: 110., ramp: false }].into();
            p.arrangement.lanes[2].clips[0].loop_range = Some(LoopRange { start: 0., end: 8. });
        }
        let dir = std::env::temp_dir().join(format!("playable-{}-{mode:?}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let archive = hash(b"copy");
        let before = suhina_project_file::to_json(&p);
        let mut old = p.clone();
        old.arrangement.lanes[2].clips[0].audio.warped = false;
        assert!(write(&old, &a, &archive, &dir, || false).unwrap().is_none());
        assert!(write(&p, &a, &archive, &dir, || true).is_err());
        assert!(!dir.join("playable.v1.json").exists());
        let reference = mix(&p, &a);
        write(&p, &a, &archive, &dir, || false).unwrap().unwrap();
        let data = fs::read(dir.join("playable.v1.json")).unwrap();
        let manifest = Manifest::read(&data, &archive, &p).unwrap();
        assert!(Manifest::read(&data, &hash(b"wrong"), &p).is_err());
        let print = &manifest.placements[0];
        assert_eq!(print.pages.len(), 2);
        let mut invalid: serde_json::Value = serde_json::from_slice(&data).unwrap();
        invalid["placements"][0]["pages"][0]["frames"] = json!(0);
        assert!(Manifest::read(&serde_json::to_vec(&invalid).unwrap(), &archive, &p).is_err());
        assert!(Manifest::read(&[], &archive, &p).is_err());
        let mut corrupt = fs::read(dir.join("0.flac")).unwrap();
        corrupt[45] ^= 1;
        assert!(print.pages[0].verify(&corrupt).is_err());
        let pool = replay(&manifest, &dir, &p);
        compare(&reference, &mix(&p, &pool));
        assert_eq!(before, suhina_project_file::to_json(&p));
        let original = &p.arrangement.lanes[2].clips[0];
        let src = pool.recordings[&(original.id, 0)].source.clone();
        let mut session = Session::new(p.clone());
        session.execute("clip.split", &json!({"clip":original.id.0,"at":4.})).unwrap();
        let edited = session.project();
        let mut bound = AudioPool::new();
        for clip in &edited.arrangement.lanes[2].clips {
            print.bind(&p, edited, clip, clip.start, src.clone(), &mut bound).unwrap();
        }
        let split = mix(edited, &bound);
        // Use an ordinary desktop PCM track as an independent cut oracle, including
        // every sample of each click guard. Restarting a spectral voice at a cut
        // instead of slicing a recording is a different editing operation.
        let mut raw = Vec::new();
        playable::render(&p, &a, original, 0, |block| {
            raw.extend_from_slice(block);
            Ok(())
        })
        .unwrap();
        let mut direct = AudioPool::new();
        direct.files.insert("tone.wav".into(), Arc::new(AudioData { samples: raw, channels: 2, sample_rate: RATE }));
        let mut pcm = edited.clone();
        for clip in &mut pcm.arrangement.lanes[2].clips {
            clip.audio.warped = false;
            clip.loop_range = None;
        }
        compare(&mix(&pcm, &direct), &split);
        // Moving and duplicating a trimmed child keeps the source in the same
        // tempo segment. Recompute its fades in the graph, not in the recording.
        let mut copy = p.clone();
        let mut child = original.clone();
        child.start = 1.;
        child.length = 2.;
        child.offset = 1.;
        child.fade_in = 0.25;
        child.fade_out = 0.5;
        let mut duplicate = child.clone();
        duplicate.id = copy.new_clip_id().unwrap();
        duplicate.start = 4.;
        copy.arrangement.lanes[2].clips = vec![child, duplicate];
        let mut trims = AudioPool::new();
        for clip in &copy.arrangement.lanes[2].clips {
            print.bind(&p, &copy, clip, 1., src.clone(), &mut trims).unwrap();
        }
        let mut plain = copy.clone();
        for clip in &mut plain.arrangement.lanes[2].clips {
            clip.audio.warped = false;
            clip.loop_range = None;
        }
        compare(&mix(&plain, &direct), &mix(&copy, &trims));
        for doc in [&mut plain, &mut copy] {
            doc.transport.loop_range = Some(LoopRange { start: 1., end: 5. });
            doc.transport.loop_enabled = true;
        }
        let transport = |project: &Project, audio: &AudioPool| {
            let mut r = Renderer::build(
                project,
                RenderInputs::from_audio(audio, crate::devices()),
                RATE,
                RenderOptions::PLAYING,
            )
            .unwrap();
            r.set_offline(true);
            let mut audio = vec![0.; RATE as usize * 12];
            for block in audio.chunks_mut(1024) {
                r.process(block);
            }
            audio
        };
        compare(&transport(&plain, &direct), &transport(&copy, &trims));
        session.execute("edit.undo", &json!({})).unwrap();
        compare(&reference, &mix(session.project(), &pool));
        let mut changed = p.clone();
        changed.transport.tempo_bpm = 107.;
        assert!(print.bind(&p, &changed, original, 0., src.clone(), &mut bound).is_err());
        assert!(!bound.recordings.contains_key(&(original.id, 0)));
        let mut pitch = original.clone();
        pitch.audio.transpose += 1.;
        assert_eq!(playable::interval(&p, original, &p, &pitch, 0.), Err(STALE));
        let mut moved = original.clone();
        moved.start = 2.;
        moved.fade_in = 1.;
        moved.length = 2.;
        moved.offset = 1.;
        assert_eq!(playable::interval(&p, original, &p, &moved, 1.).unwrap().start, 28800);
        let mut renderer =
            Renderer::build(&p, RenderInputs::from_audio(&pool, crate::devices()), RATE, RenderOptions::PLAYING)
                .unwrap();
        renderer.set_offline(true);
        renderer.handle(LaunchCommand::SetPosition { beat: 2. });
        let mut block = vec![0.; 8192];
        renderer.process(&mut block);
        let start = suhina_engine::frame_of_beat(&p, 2., RATE) as usize * 2;
        compare(&reference[start..start + block.len()], &block);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
#[ignore = "trusted standalone benchmark, isolated profile, no network"]
fn playable_stems() {
    let dir = std::path::PathBuf::from(std::env::var_os("PRINT_OUT").unwrap());
    let path = std::path::PathBuf::from(std::env::var_os("PRINT_PROJECT").unwrap());
    let (mut s, warnings) = Session::open(&path).unwrap();
    assert!(warnings.is_empty());
    let mut projects = crate::Projects::new();
    assert!(projects.load_audio(&mut s).is_empty());
    let project = s.project();
    let audio = s.audio();
    let archive = std::env::var("PRINT_SHA").unwrap();
    if std::env::var_os("COMPARE").is_some() {
        let manifest = Manifest::read(&fs::read(dir.join("playable.v1.json")).unwrap(), &archive, project).unwrap();
        let ref_mix = mix(project, audio);
        let replayed = replay(&manifest, &dir, project);
        compare(&ref_mix, &mix(project, &replayed));
    } else {
        fs::create_dir(&dir).unwrap();
        let start = std::time::Instant::now();
        let manifest = write(project, audio, &archive, &dir, || false).unwrap();
        let bytes = fs::read_dir(dir).unwrap().map(|f| f.unwrap().metadata().unwrap().len()).sum::<u64>();
        eprintln!(
            "placements={} bytes={bytes} render_ms={}",
            manifest.map_or(0, |v| v.placements.len()),
            start.elapsed().as_millis()
        );
    }
}
