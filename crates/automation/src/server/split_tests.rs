// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Attached stem separation works off the window's thread and asks again before it writes or edits.

use super::*;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);

/// A window with one saved project holding one audio clip, and a runtime whose only blocking
/// worker is held until [`Window::release`], so what runs before then runs on the window.
struct Window {
    folder: PathBuf,
    endpoints: crate::AppEndpoints,
    projects: Projects,
    song: ProjectId,
    clip: Value,
    runtime: tokio::runtime::Runtime,
    held: Option<mpsc::Sender<()>>,
}

impl Drop for Window {
    fn drop(&mut self) {
        self.release();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Window {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("suhina-split-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let wav = folder.join("mix.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&wav, spec).unwrap();
        for i in 0..4800_i32 {
            writer.write_sample((i % 97 * 100) as i16).unwrap();
        }
        writer.finalize().unwrap();
        let mut session = Session::new(suhina_session::blank_project());
        let added = session
            .execute("clip.addFiles", &json!({"paths": [wav], "start": 0, "warp": "off", "requireAll": true}))
            .unwrap();
        let clip = added["clips"][0]["clip"].clone();
        session.save(&folder.join("song.suhina"), false).unwrap();
        let mut projects = Projects::new();
        let song = projects.add(session, None).unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (held, release) = mpsc::channel::<()>();
        let (entered, ready) = mpsc::channel();
        runtime.spawn_blocking(move || {
            entered.send(()).unwrap();
            let _ = release.recv();
        });
        ready.recv_timeout(WAIT).unwrap();
        let endpoints = crate::AppEndpoints::start(&folder, Arc::new(|| {})).unwrap();
        Self { folder, endpoints, projects, song, clip, runtime, held: Some(held) }
    }

    fn release(&mut self) {
        self.held = None;
    }

    fn frames(&mut self, mut done: impl FnMut(usize) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !done(self.endpoints.run_jobs(&mut self.projects)) {
            assert!(Instant::now() < deadline, "the window job did not complete");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Starts a split and draws frames until its work is handed to the held worker.
    fn start(&mut self) -> tokio::task::JoinHandle<Result<Value, String>> {
        let server = SuhinaMcp::attached(self.endpoints.local_host());
        let params = json!({"clip": self.clip});
        let call = self.runtime.spawn(async move { server.run_command(run("separation.splitBands", params)).await });
        self.frames(|ran| ran > 0);
        call
    }

    fn finish<T: Send + 'static>(&mut self, call: tokio::task::JoinHandle<T>) -> T {
        self.release();
        self.frames(|_| call.is_finished());
        self.runtime.block_on(call).unwrap()
    }

    fn session(&mut self) -> &mut Session {
        self.projects.session_mut(Some(self.song)).unwrap()
    }

    fn tracks(&mut self) -> usize {
        self.session().project().tracks.len()
    }

    fn files(&self) -> usize {
        std::fs::read_dir(self.folder.join("Separated")).map_or(0, |entries| entries.count())
    }
}

fn run(id: &str, params: Value) -> RunParams {
    RunParams { expected_target: None, id: id.into(), params: Some(params), project: None }
}

#[test]
fn a_split_leaves_the_window_available_and_lands_as_one_edit() {
    let mut w = Window::new("window");
    let before = w.tracks();
    let split = w.start();
    // Another job completes while the split's worker is held, and its edit stays.
    let server = SuhinaMcp::attached(w.endpoints.local_host());
    let edit = w.runtime.spawn(async move { server.run_command(run("transport.setTempo", json!({"bpm": 97}))).await });
    w.frames(|_| edit.is_finished());
    w.runtime.block_on(edit).unwrap().unwrap();
    assert!(!split.is_finished());
    assert_eq!((w.tracks(), w.files()), (before, 0), "the split must wait for its worker, not run on the window");

    let result = w.finish(split).unwrap();
    assert_eq!(result["tracks"].as_array().unwrap().len(), 3);
    assert_eq!((w.tracks(), w.files()), (before + 3, 3));
    assert_eq!(w.session().execute("project.info", &json!({})).unwrap()["tempo_bpm"], 97.0);
    w.session().execute("edit.undo", &json!({})).unwrap();
    assert_eq!(w.tracks(), before);
}

#[test]
fn a_split_adds_nothing_once_its_clip_folder_or_project_is_gone() {
    type Change = fn(&mut Window);
    let changes: [(&str, Change); 3] = [
        ("clip", |w| {
            let clip = w.clip.clone();
            w.session().execute("clip.delete", &json!({"clips": [{"clip": clip}]})).unwrap();
        }),
        ("folder", |w| w.projects.set_mcp_write_folders(false, &[])),
        ("project", |w| {
            w.projects.add(Session::new(suhina_session::blank_project()), None).unwrap();
            w.projects.execute("project.close", &json!({"project": w.song.0})).unwrap();
        }),
    ];
    for (name, change) in changes {
        let mut w = Window::new(name);
        let before = w.tracks();
        let split = w.start();
        change(&mut w);
        assert!(w.finish(split).is_err(), "{name}");
        assert_eq!(w.files(), 0, "{name}");
        if let Some(session) = w.projects.get(w.song) {
            assert_eq!(session.project().tracks.len(), before, "{name}");
        }
    }
}

#[test]
fn a_finished_split_waits_for_the_person_to_stop_playback() {
    use suhina_engine::{RenderInputs, RenderOptions, Renderer};
    let mut w = Window::new("playing");
    let before = w.tracks();
    let split = w.start();
    let session = w.projects.session_mut(Some(w.song)).unwrap();
    let inputs = RenderInputs::from_audio(session.audio(), suhina_session::devices());
    let mut renderer = Renderer::build(session.project(), inputs, 48_000, RenderOptions::STOPPED).unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut block = vec![0.0; 1024];
    session.execute("transport.play", &json!({})).unwrap();
    renderer.process(&mut block);
    assert!(session.separation_waits());

    w.release();
    // The stems are made and their job waits on the window, frame after frame.
    w.frames(|ran| ran > 0);
    for _ in 0..3 {
        assert!(w.endpoints.run_jobs(&mut w.projects) > 0);
    }
    assert!(!split.is_finished());
    assert_eq!((w.tracks(), w.files()), (before, 0));

    w.session().execute("transport.stop", &json!({})).unwrap();
    renderer.process(&mut block);
    w.finish(split).unwrap();
    assert_eq!((w.tracks(), w.files()), (before + 3, 3));
}

#[test]
fn one_split_runs_at_a_time_and_a_dropped_one_stops() {
    let mut w = Window::new("turns");
    let before = w.tracks();
    let first = w.start();
    let second = w.start();
    w.frames(|_| second.is_finished());
    assert!(w.runtime.block_on(second).unwrap().unwrap_err().contains("still running"));

    first.abort();
    assert!(w.runtime.block_on(first).unwrap_err().is_cancelled());
    w.release();
    // The only blocking worker runs its work in order: after this the dropped split has stopped.
    let drained = w.runtime.spawn_blocking(|| ());
    w.runtime.block_on(drained).unwrap();
    w.endpoints.run_jobs(&mut w.projects);
    assert_eq!((w.tracks(), w.files()), (before, 0));
    let again = w.start();
    assert!(w.finish(again).is_ok(), "the dropped split gave its turn back");
}

#[test]
fn a_batch_stops_when_the_person_changed_tabs_during_its_split() {
    for change in [false, true] {
        let mut w = Window::new(if change { "batch-tab" } else { "batch" });
        let before = w.tracks();
        let server = SuhinaMcp::attached(w.endpoints.local_host());
        let steps = vec![
            StepParams { id: "separation.splitBands".into(), params: Some(json!({"clip": w.clip})) },
            StepParams { id: "transport.setTempo".into(), params: Some(json!({"bpm": 97})) },
        ];
        let batch = w.runtime.spawn(async move {
            server.command_batch(Parameters(BatchParams { steps, stop_on_error: Some(false), project: None })).await
        });
        // The batch looks up the active project, then prepares the split.
        let mut ran = 0;
        w.frames(|n| {
            ran += n;
            ran >= 2
        });
        let other = change.then(|| w.projects.add(Session::new(suhina_session::blank_project()), None).unwrap());
        assert_eq!(w.projects.active(), Some(other.unwrap_or(w.song)));
        let result = w.finish(batch).unwrap();
        assert_eq!(result.is_error == Some(true), change, "{result:?}");
        assert_eq!(w.tracks(), before + 3, "the split belongs to the project it began on");
        for id in std::iter::once(w.song).chain(other) {
            let info = w.projects.session_mut(Some(id)).unwrap().execute("project.info", &json!({})).unwrap();
            assert_eq!(info["tempo_bpm"] == 97.0, !change);
        }
    }
}

#[test]
fn the_windows_thread_refuses_to_run_a_split_itself() {
    let mut w = Window::new("refuse");
    let params = Some(json!({"clip": w.clip}));
    let error =
        run_step(&mut w.projects, &Files::PerProject, None, false, "separation.splitBands", params).unwrap_err();
    assert!(error.contains("clip's menu"), "{error}");
    assert_eq!(w.files(), 0);
}

#[test]
fn only_calls_with_a_split_are_dropped_on_cancellation() {
    let request = |value: Value| serde_json::from_value::<CallToolRequestParams>(value).unwrap();
    let single = |id: &str| request(json!({"name": "command_run", "arguments": {"id": id}}));
    let batch = |id: &str| {
        request(json!({"name": "command_batch", "arguments": {"steps": [{"id": "project.info"}, {"id": id}]}}))
    };
    for id in ["separation.separate", "separation.splitBands"] {
        assert!(split::requests_split(&single(id)) && split::requests_split(&batch(id)), "{id}");
    }
    for id in ["separation.models", "project.export"] {
        assert!(!split::requests_split(&single(id)) && !split::requests_split(&batch(id)), "{id}");
    }
}
