// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_test_support::ProjectBuilder;

const COMMAND: &str = "separation.splitBands";

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn separation_worker_rejects_stale_audio_edits_and_other_tabs() {
    let project = ProjectBuilder::new()
        .audio_track(1, "Source")
        .audio(1, "Test", 1.0, AudioRegion::new("in.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 1.0))
        .build();
    let args = json!({"clip": project.arrangement.lanes[0].clips[0].id.0, "model": BUILTIN});
    let path = std::env::temp_dir().join(format!("separation-worker-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let dir = TempDir(path);
    let mut s = Session::new(project.clone());
    s.source = Some(dir.0.join("test.suhina"));
    let data = || AudioData { sample_rate: 48000, channels: 1, samples: vec![0.25; 64] };
    s.add_audio("in.wav".into(), data());
    let render = |s: &Session| {
        let job = s.prepare_separation(&args).unwrap();
        std::thread::spawn(move || job.render(&AtomicBool::new(false), &mut |_, _| {})).join().unwrap().unwrap()
    };
    assert!(s.prepare_separation(&args).unwrap().render(&AtomicBool::new(true), &mut |_, _| {}).is_err());
    let mut other = Session::new(project);
    other.source = s.source.clone();
    other.set_audio(s.audio().clone());
    assert!(other.finish_separation(render(&s)).is_err());
    assert!(!other.can_undo());
    let result = render(&s);
    s.add_audio("in.wav".into(), data());
    assert!(s.finish_separation(result).is_err());
    let result = render(&s);
    s.project.contents[0].length = 0.5;
    assert!(s.finish_separation(result).is_err());
    s.project.contents[0].length = 1.0;
    let result = render(&s);
    let clips = std::mem::take(&mut s.project.arrangement.lanes[0].clips);
    assert!(s.finish_separation(result).is_err());
    s.project.arrangement.lanes[0].clips = clips;
    assert!(!s.can_undo());
    assert_eq!(std::fs::read_dir(dir.0.join("Separated")).unwrap().count(), 0);
    // An edit elsewhere meanwhile is kept, and the finished stems with it.
    let result = render(&s);
    s.project.tracks[0].name = "Edited".into();
    s.finish_separation(result).unwrap();
    assert_eq!(s.project.tracks[0].name, "Edited");
    assert_eq!(s.project.tracks.len(), 4);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.project.tracks.len(), 1);
    assert!(!s.can_undo());
}

#[test]
fn separation_checks_its_parameters_before_the_work() {
    let project = ProjectBuilder::new()
        .audio_track(1, "Source")
        .audio(1, "Test", 1.0, AudioRegion::new("in.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 1.0))
        .build();
    let clip = project.arrangement.lanes[0].clips[0].id.0;
    let mut s = Session::new(project);
    s.add_audio("in.wav".into(), AudioData { sample_rate: 48000, channels: 1, samples: vec![0.25; 64] });
    let bands = "separation.splitBands";
    for (id, params) in [
        ("separation.separate", json!({"clip": clip})),
        ("separation.separate", json!({"clip": clip, "model": BUILTIN, "mute": true})),
        (bands, json!({"clip": clip, "model": BUILTIN})),
        (bands, Value::Null),
        ("separation.models", json!({})),
        ("no.command", json!({})),
    ] {
        assert!(s.prepare_separation_command(id, &params).is_err(), "{id} {params}");
    }
    assert_eq!(s.prepare_separation_command(bands, &json!({"clip": clip})).unwrap().params["model"], BUILTIN);
}

#[test]
fn local_model_commands_validate_install_run_and_remove() {
    let path = std::env::temp_dir().join(format!("suhina-model-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let dir = TempDir(path);
    let root = dir.0.join("models");
    let path = dir.0.join("manifest.json");
    let project = ProjectBuilder::new()
        .audio_track(1, "Input")
        .audio(1, "Source", 1.0, AudioRegion::new("mix.wav"))
        .clip(1, Clip::new(ContentId(1), 2.0, 1.0))
        .build();
    let clip = project.arrangement.lanes[0].clips[0].id.0;
    let mut session = Session::new(project);
    session.source = Some(dir.0.join("test.suhina"));
    session.add_audio("mix.wav".into(), AudioData { sample_rate: 8000, channels: 1, samples: vec![0.25; 128] });
    session.with_models_root(root.clone(), |s| {
        let list = |s: &mut Session| s.execute("separation.models", &json!({})).unwrap()["models"].clone();
        assert_eq!(list(s)[0]["id"], BUILTIN);
        let manifest = json!({
            "id":"local", "name":"Local", "architecture":"band_splitter",
            "sample_rate":8000, "channels":1, "window":64, "hop":32, "weighting":"hann",
            "stems":[{"id":"a","name":"Bass","color":"#12ab34"},{"id":"b","name":"Rest","color":"#abcdef"}],
            "crossovers":[500.0],
            "license":{"spdx":"MIT","source_url":"https://example.invalid/license","checked_date":"2026-12-27"}
        });
        std::fs::write(dir.0.join("data"), b"x").unwrap();
        let add = json!({"path": path});
        for (key, value) in [
            ("id", json!("../escape")),
            ("id", json!(BUILTIN)),
            ("license", json!({})),
            ("files", json!([{"path":"data","size":1,"sha256":"0".repeat(64)}])),
        ] {
            let mut bad = manifest.clone();
            bad[key] = value;
            std::fs::write(&path, bad.to_string()).unwrap();
            assert!(s.execute("separation.addModel", &add).is_err());
            assert!(!root.exists());
        }
        std::fs::write(&path, manifest.to_string()).unwrap();
        assert_eq!(s.execute("separation.addModel", &add).unwrap()["model"], "local");
        assert!(s.execute("separation.addModel", &add).is_err());
        let installed = list(s);
        assert_eq!(installed[1]["stems"], manifest["stems"]);
        assert_eq!(installed[1]["license"], manifest["license"]);
        assert_eq!(installed[1]["usable"], true);
        assert_eq!(installed[1]["installed"], true);
        assert!(!s.can_undo());
        let args = json!({"model":"local","clip":clip});
        s.execute("separation.separate", &args).unwrap();
        assert_eq!(s.project.tracks[1].name, "Source · Bass");
        assert_eq!(s.project.tracks[1].color, Some(suhina_model::Rgb(0x12, 0xab, 0x34)));
        s.execute("edit.undo", &json!({})).unwrap();
        std::fs::write(root.join("local/manifest.json"), "{}").unwrap();
        assert_eq!(list(s)[1]["usable"], false);
        assert!(list(s)[1]["reason"].is_string());
        assert!(s.execute("separation.separate", &args).is_err());
        let remove = json!({"model":"local"});
        s.execute("separation.removeModel", &remove).unwrap();
        assert!(!root.join("local").exists());
        assert!(path.exists());
        assert_eq!(list(s).as_array().unwrap().len(), 1);
        assert!(s.execute("separation.removeModel", &remove).is_err());
        assert!(!s.can_undo());
    });
}

#[test]
fn split_reconstructs_the_source_and_is_one_edit() {
    for channels in [1u16, 2] {
        let name = format!("Mix-{}-{channels}", std::process::id());
        let mut clip = Clip::new(ContentId(1), 3.5, 0.75);
        clip.offset = 0.125;
        clip.fade_in = 0.05;
        let project = ProjectBuilder::new()
            .audio_track(1, "Input")
            .audio(1, &name, 1.0, AudioRegion::new("mix.wav"))
            .clip(1, clip)
            .build();
        let original = project.arrangement.lanes[0].clips[0].clone();
        let mut s = Session::new(project);
        let project = s.project.clone();
        let samples: Vec<f32> = (0..24001)
            .flat_map(|i| {
                (0..channels).map(move |c| {
                    let t = std::f32::consts::TAU * i as f32 / 48000.0;
                    ((65.0 * t).sin() + (900.0 * t).sin() + (8000.0 * t).sin()) * (0.2 + f32::from(c) * 0.1)
                })
            })
            .collect();
        s.add_audio("mix.wav".into(), AudioData { sample_rate: 48000, channels, samples: samples.clone() });
        let mut args = json!({"clip": original.id.0});
        if channels == 1 {
            args["muteSource"] = json!(false);
        }
        let result = if channels == 1 {
            s.execute(COMMAND, &args).unwrap()
        } else {
            args["model"] = json!(BUILTIN);
            for bad in [json!([1, 2, 3]), json!([0, 0, 0, 0, 0, 13, 0, 0, 0, 0, 0, 0])] {
                args["stemMix"] = bad;
                assert!(s.execute("separation.separate", &args).is_err());
                assert_eq!(s.project, project);
                assert!(!s.can_undo());
            }
            args["stemMix"] = json!([-4, 2, 0, 0, 0, 0, -3, 0, 1, 0, 0, 4]);
            s.execute("separation.separate", &args).unwrap()
        };
        assert_eq!(s.project.tracks.len(), 4);
        for (i, t) in s.project.tracks.iter().skip(1).enumerate() {
            let devices = &s.project.channel(t.channel.unwrap()).unwrap().devices;
            if channels == 1 {
                assert!(devices.is_empty());
            } else {
                assert_eq!(devices.len(), 1);
                assert_eq!(devices[0].kind, suhina_model::DeviceKind::Builtin("stem-eq".into()));
                for (j, param) in devices[0].params.iter().enumerate() {
                    assert_eq!(Some(param.value), args["stemMix"][4 * i + j].as_f64());
                }
            }
        }
        assert_eq!(s.project.clip(original.id).unwrap().enabled, channels == 1);
        let mut sum = vec![0.0f32; samples.len()];
        let mut keys = Vec::new();
        for (i, label) in ["Low", "Mid", "High"].iter().enumerate() {
            let track = &s.project.tracks[i + 1];
            assert_eq!(result["tracks"][i], track.id.0);
            assert_eq!(track.name, format!("{name} · {label}"));
            let lane = s.project.arrangement.lanes.iter().find(|l| l.track == Some(track.id)).unwrap();
            assert_eq!(lane.clips.len(), 1);
            let copy = &lane.clips[0];
            assert_eq!(result["clips"][i], copy.id.0);
            assert!(copy.enabled);
            assert_eq!((copy.start, copy.length, copy.offset, copy.fade_in), (3.5, 0.75, 0.125, 0.05));
            let region = crate::audio_timing::region(&s.project, copy.content).unwrap();
            let data = &s.audio().files[&region.file];
            assert_eq!((data.sample_rate, data.channels, data.frames()), (48000, channels, 24001));
            let mut wav = hound::WavReader::open(&region.file).unwrap();
            assert_eq!((wav.spec().sample_rate, wav.spec().channels), (48000, channels));
            assert_eq!(wav.samples::<f32>().collect::<Result<Vec<_>, _>>().unwrap(), data.samples);
            assert!(data.samples.iter().any(|v| v.abs() > 0.01));
            for (total, value) in sum.iter_mut().zip(&data.samples) {
                *total += value;
            }
            keys.push(region.file.clone());
        }
        assert!(sum.iter().zip(samples).all(|(a, b)| (a - b).abs() < 1e-5));
        let split = s.project.clone();
        s.execute("edit.undo", &json!({})).unwrap();
        // Undo reserves the new ids so later edits cannot reuse them.
        assert_eq!(s.project, suhina_model::Project { next_id: split.next_id, ..project });
        assert!(!s.can_undo());
        s.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(s.project, split);
        for key in keys {
            assert!(s.audio().files.contains_key(&key));
            std::fs::remove_file(key).unwrap();
        }
    }
}

#[test]
fn invalid_and_midi_clips_leave_no_history() {
    let project = ProjectBuilder::new()
        .midi_track(1, "MIDI")
        .notes(1, "Notes", 4.0, vec![])
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let id = project.arrangement.lanes[0].clips[0].id.0;
    let mut s = Session::new(project);
    let project = s.project.clone();
    for params in [
        json!({}),
        json!({"clip":999}),
        json!({"clip":false}),
        json!({"clip":id}),
        json!({"clip":id,"muteSource":"yes"}),
    ] {
        assert!(s.execute(COMMAND, &params).is_err());
        assert_eq!(s.project, project);
        assert!(!s.can_undo());
    }
}

#[test]
fn command_list_exposes_the_split() {
    let mut s = Session::new(Default::default());
    for list in [s.execute("command.list", &json!({})).unwrap(), crate::all_commands()] {
        for id in [COMMAND, "separation.models", "separation.addModel", "separation.removeModel", "separation.separate"]
        {
            assert!(list.as_array().unwrap().iter().any(|c| c["id"] == id));
        }
    }
}
