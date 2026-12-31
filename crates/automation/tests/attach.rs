// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The app's endpoints end to end (ADR 0028): one instance per build, and an agent that waits
//! for the person's answer and then works on the window's projects through its job queue.

#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use suhina_automation::endpoint::{self, Endpoint};
use suhina_automation::{AppEndpoints, AppEvent, StartError};
use suhina_session::Projects;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// A folder of its own per test, so each test is a build of its own.
fn build_folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-attach-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start(folder: &std::path::Path) -> AppEndpoints {
    match AppEndpoints::start(folder, Arc::new(|| {})) {
        Ok(endpoints) => endpoints,
        Err(e) => panic!("{e:?}"),
    }
}

/// Runs `step` as the window would, every few milliseconds, until it returns `Some`.
fn frames<T>(mut step: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = step() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_second_start_of_the_build_hands_its_project_to_the_first() {
    let folder = build_folder("instance");
    let first = start(&folder);
    let Err(StartError::Running(running)) = AppEndpoints::start(&folder, Arc::new(|| {})) else {
        panic!("a second start of the same build must find the first");
    };
    let project = folder.join("song.suhina");
    std::fs::write(&project, b"{}").unwrap();
    running.hand_over(std::slice::from_ref(&project)).unwrap();
    let files = frames(|| first.take_opens());
    assert_eq!(files.len(), 1);
    assert!(files[0].ends_with("song.suhina"), "{files:?}");
    // A start with no project only brings the window forward.
    running.hand_over(&[]).unwrap();
    assert_eq!(frames(|| first.take_opens()), Vec::<PathBuf>::new());
    // Another build's folder is another build.
    let other = start(&build_folder("instance-other"));
    drop(other);
    let _ = std::fs::remove_dir_all(&folder);
}

/// A client speaking MCP line by line over the build's MCP endpoint, on the endpoints' runtime.
/// `calls` are sent after the handshake; each answer (or `None` when the connection closed)
/// comes back on the returned channel.
fn agent(endpoints: &AppEndpoints, folder: &std::path::Path, calls: Vec<Value>) -> mpsc::Receiver<Option<Value>> {
    let (send, answers) = stepped_agent(endpoints, folder);
    for call in calls {
        send.send(call).unwrap();
    }
    answers
}

/// A connected client that sends one settled tool call per value sent on the returned channel.
fn stepped_agent(
    endpoints: &AppEndpoints,
    folder: &std::path::Path,
) -> (tokio::sync::mpsc::UnboundedSender<Value>, mpsc::Receiver<Option<Value>>) {
    let key = endpoint::build_key(folder);
    let (calls, mut incoming) = tokio::sync::mpsc::unbounded_channel();
    let (send, answers) = mpsc::channel();
    endpoints.runtime().spawn(async move {
        let stream = loop {
            match endpoint::connect(&key, Endpoint::Mcp).await {
                Ok(stream) => break stream,
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        let (read, mut write) = tokio::io::split(stream);
        let mut lines = BufReader::new(read).lines();
        let init = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "Test agent", "version": "1"}}});
        send_line(&mut write, init).await;
        let _ = lines.next_line().await;
        send_line(&mut write, json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await;
        let mut id = 0;
        while let Some(call) = incoming.recv().await {
            id += 1;
            let request = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": call});
            if !send_line(&mut write, request).await {
                let _ = send.send(None);
                return;
            }
            let answer = loop {
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        let value: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                        if value["id"] == json!(id) {
                            break Some(value);
                        }
                    }
                    _ => break None,
                }
            };
            let closed = answer.is_none();
            let _ = send.send(answer);
            if closed {
                return;
            }
        }
    });
    (calls, answers)
}

/// Sends one JSON-RPC message as a line; false when the connection is gone.
async fn send_line(write: &mut (impl tokio::io::AsyncWrite + Unpin), message: Value) -> bool {
    let mut text = message.to_string();
    text.push('\n');
    write.write_all(text.as_bytes()).await.is_ok() && write.flush().await.is_ok()
}

fn text(answer: &Value) -> String {
    answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string()
}

fn is_error(answer: &Value) -> bool {
    answer["result"]["isError"] == json!(true)
}

#[test]
fn an_allowed_agent_works_on_the_windows_projects_and_never_closes_a_tab() {
    let folder = build_folder("allow");
    let endpoints = start(&folder);
    endpoints.set_enabled(true);
    let mut projects = Projects::new();
    let calls = vec![
        json!({"name": "command_run", "arguments": {"id": "project.list"}}),
        json!({"name": "command_run", "arguments": {"id": "project.close", "params": {"project": 1}}}),
        json!({"name": "project_open", "arguments": {"path": "song.suhina"}}),
    ];
    let answers = agent(&endpoints, &folder, calls);
    // The agent connects and the window is asked about it; nothing runs before the answer.
    let (connection, client) = frames(|| {
        endpoints.take_events().into_iter().find_map(|e| match e {
            AppEvent::Ask { connection, client } => Some((connection, client)),
            AppEvent::Gone { .. } => None,
        })
    });
    assert_eq!(client, "Test agent");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(endpoints.run_jobs(&mut projects), 0, "a call waits for the person's answer");
    assert!(answers.try_recv().is_err());
    assert!(endpoints.connected().is_empty());
    endpoints.answer(connection, true);
    assert_eq!(endpoints.connected(), vec![(connection, "Test agent".to_string())]);
    // The window runs the agent's work between frames.
    let listed = frames(|| {
        endpoints.run_jobs(&mut projects);
        answers.try_recv().ok()
    })
    .expect("an answer");
    assert!(!is_error(&listed), "{listed}");
    let close = frames(|| answers.try_recv().ok()).expect("an answer");
    assert!(is_error(&close) && text(&close).contains("never close a tab"), "{close}");
    let open = frames(|| answers.try_recv().ok()).expect("an answer");
    assert!(is_error(&open) && text(&open).contains("the person opens projects"), "{open}");
    // The person disconnects it.
    endpoints.disconnect(connection);
    frames(|| endpoints.take_events().into_iter().any(|e| e == AppEvent::Gone { connection }).then_some(()));
    assert!(endpoints.connected().is_empty());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn reasking_allowed_agents_asks_again_and_lets_them_work_after_allow() {
    let folder = build_folder("reask");
    let endpoints = start(&folder);
    endpoints.set_enabled(true);
    let mut projects = Projects::new();
    let (calls, answers) = stepped_agent(&endpoints, &folder);
    let connection = frames(|| {
        endpoints.take_events().into_iter().find_map(|e| match e {
            AppEvent::Ask { connection, .. } => Some(connection),
            AppEvent::Gone { .. } => None,
        })
    });
    endpoints.answer(connection, true);
    let call = json!({"name": "command_run", "arguments": {"id": "project.list"}});
    calls.send(call.clone()).unwrap();
    let first = frames(|| {
        endpoints.run_jobs(&mut projects);
        answers.try_recv().ok()
    })
    .expect("an answer");
    assert!(!is_error(&first), "{first}");
    assert_eq!(endpoints.connected(), vec![(connection, "Test agent".to_string())]);

    // Closing or replacing the last project with a remembered decision made calls wait again.
    endpoints.reask_allowed();
    assert!(endpoints.connected().is_empty());
    let (again, client) = frames(|| {
        endpoints.take_events().into_iter().find_map(|e| match e {
            AppEvent::Ask { connection, client } => Some((connection, client)),
            AppEvent::Gone { .. } => None,
        })
    });
    assert_eq!(again, connection);
    assert_eq!(client, "Test agent");
    endpoints.answer(connection, true);
    assert_eq!(endpoints.connected(), vec![(connection, "Test agent".to_string())]);
    calls.send(call).unwrap();
    let second = frames(|| {
        endpoints.run_jobs(&mut projects);
        answers.try_recv().ok()
    })
    .expect("an answer");
    assert!(!is_error(&second), "{second}");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_denied_agent_is_disconnected_and_nothing_listens_while_agents_are_off() {
    let folder = build_folder("deny");
    let endpoints = start(&folder);
    let key = endpoint::build_key(&folder);
    // Off by default: nothing listens.
    let absent = endpoints.runtime().block_on(endpoint::connect(&key, Endpoint::Mcp));
    assert!(absent.is_err_and(|e| endpoint::is_absent(&e)));
    endpoints.set_enabled(true);
    let mut projects = Projects::new();
    let answers = agent(&endpoints, &folder, vec![json!({"name": "command_run", "arguments": {"id": "project.list"}})]);
    let connection = frames(|| {
        endpoints.take_events().into_iter().find_map(|e| match e {
            AppEvent::Ask { connection, .. } => Some(connection),
            AppEvent::Gone { .. } => None,
        })
    });
    endpoints.answer(connection, false);
    let answer = frames(|| {
        endpoints.run_jobs(&mut projects);
        answers.try_recv().ok()
    });
    if let Some(answer) = answer {
        assert!(is_error(&answer) && text(&answer).contains("did not allow"), "{answer}");
    }
    assert!(endpoints.connected().is_empty());
    let _ = std::fs::remove_dir_all(&folder);
}

/// Attestation requires the test host, worker and CLI to be actual siblings. The first call copies
/// this test program beside the package and runs `test` there; only that copy gets the folder.
#[cfg(windows)]
fn beside_the_package(test: &str) -> Option<PathBuf> {
    let host = std::env::current_exe().unwrap();
    if std::env::var_os("PRESSURE_TEST_CHILD").is_some() {
        return Some(host.parent().unwrap().to_path_buf());
    }
    let package = PathBuf::from(std::env::var_os("PRESSURE_TEST_PACKAGE").unwrap());
    let folder = std::env::temp_dir().join(format!("{test}-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    for exe in ["pressure-runtime.exe", "suhina-cli.exe"] {
        std::fs::copy(package.join(exe), folder.join(exe)).unwrap();
    }
    let probe = folder.join("studio-probe.exe");
    std::fs::copy(host, &probe).unwrap();
    let result = std::process::Command::new(probe)
        .env("PRESSURE_TEST_CHILD", "1")
        .args(["--ignored", "--exact", test])
        .status()
        .unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    assert!(result.success());
    None
}

/// The packaged worker's session server for one task, as an agent CLI starts it. No provider runs:
/// the test sends the tool calls a model would.
#[cfg(windows)]
struct Worker {
    child: std::process::Child,
    input: Option<std::process::ChildStdin>,
    replies: mpsc::Receiver<Value>,
    calls: u32,
    request: String,
    base: PathBuf,
    job: PathBuf,
}

#[cfg(windows)]
impl Worker {
    /// `case` names its folder; `change` edits the task's scope before the worker reads it.
    fn start(folder: &std::path::Path, case: &str, projects: &mut Projects, change: impl FnOnce(&mut Value)) -> Self {
        use std::hash::{Hash, Hasher};
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        case.hash(&mut hash);
        let request = format!("{:016x}{:016x}", std::process::id(), hash.finish());
        let job = std::env::temp_dir().join(format!("pressure-task-{request}"));
        std::fs::create_dir(&job).unwrap();
        let base = folder.join(case);
        std::fs::create_dir(&base).unwrap();
        let info = projects.execute("project.info", &json!({})).unwrap();
        let mut scope = json!({"live":true,"task_key":"test-only","request_id":request,"job_dir":job,
            "provider":"Test agent","project":projects.active().unwrap().0,"editor":info["editor_instance"],
            "identity":info["project_id"],"source":info["source"]});
        change(&mut scope);
        std::fs::write(base.join("scope.json"), scope.to_string()).unwrap();
        let mut child = Command::new(folder.join("pressure-runtime.exe"))
            .arg("session")
            .arg(base.join("scope.json"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let (tx, replies) = mpsc::channel();
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(serde_json::from_str::<Value>(&line).unwrap()).is_err() {
                    break;
                }
            }
        });
        Self { child, input, replies, calls: 0, request, base, job }
    }

    fn write(&mut self, method: &str, params: Value) {
        use std::io::Write;
        self.calls += 1;
        let line = json!({"jsonrpc":"2.0","id":self.calls,"method":method,"params":params});
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{line}").unwrap();
        input.flush().unwrap();
    }

    fn send(&mut self, name: &str, args: Value) {
        self.write("tools/call", json!({"name":name,"arguments":args}));
    }

    /// The next answer, while the window keeps drawing frames. The CLI reconnects once after a refusal
    /// or a lost connection. The task's key is spent by then, so the window refuses that one too.
    fn reply(&self, endpoints: &AppEndpoints, projects: &mut Projects) -> Value {
        frames(|| {
            for event in endpoints.take_events() {
                if let AppEvent::Ask { connection, .. } = event {
                    endpoints.answer(connection, false);
                }
            }
            endpoints.run_jobs(projects);
            self.replies.try_recv().ok()
        })
    }

    fn command(&mut self, endpoints: &AppEndpoints, projects: &mut Projects, id: &str, params: Value) -> Value {
        self.send("studio_command", json!({"id":id,"params":params}));
        self.reply(endpoints, projects)
    }

    fn journal(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.base.join("actions")).unwrap_or_default();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// Why the worker closed the task, as the receipt reports it.
    fn cause(&self) -> String {
        let raw = std::fs::read(self.base.join("failed")).unwrap();
        serde_json::from_slice::<Value>(&raw).unwrap()["cause"].as_str().unwrap().to_owned()
    }

    fn finish(mut self) {
        drop(self.input.take());
        assert!(self.child.wait().unwrap().success());
        std::fs::remove_dir_all(&self.job).unwrap();
    }
}

/// The connection a worker's first tool call opened. Nothing runs before the window answers it.
#[cfg(windows)]
fn asked(endpoints: &AppEndpoints, projects: &mut Projects) -> u64 {
    let connection = frames(|| {
        endpoints.take_events().into_iter().find_map(|e| match e {
            AppEvent::Ask { connection, .. } => Some(connection),
            AppEvent::Gone { .. } => None,
        })
    });
    assert_eq!(endpoints.run_jobs(projects), 0);
    connection
}

#[cfg(windows)]
fn blank_projects() -> Projects {
    let mut projects = Projects::new();
    projects.add(suhina_session::Session::new(suhina_session::blank_project()), Some("Probe".into())).unwrap();
    projects
}

/// Run against the packaged CLI and worker in an isolated endpoint folder.
#[cfg(windows)]
#[test]
#[ignore = "requires PRESSURE_TEST_PACKAGE with both Windows executables"]
fn studio_agent_controls_only_the_target_over_mcp() {
    let Some(folder) = beside_the_package("studio_agent_controls_only_the_target_over_mcp") else { return };
    let endpoints = start(&folder);
    endpoints.set_enabled(true);
    // Every refusal closes that grant. Use a fresh MCP session and private journal per case.
    for case in ["devices", "cancel", "switch", "concurrent"] {
        let mut projects = blank_projects();
        let id = projects.active().unwrap();
        let mut worker = Worker::start(&folder, case, &mut projects, |_| {});
        worker.send("studio_context", json!({}));
        let conn = asked(&endpoints, &mut projects);
        assert_eq!(endpoints.take_studio_key(conn).as_deref(), Some("test-only"));
        assert_eq!(endpoints.take_studio_key(conn), None);
        endpoints.answer(conn, true);
        let context = worker.reply(&endpoints, &mut projects);
        assert!(!is_error(&context), "{context}");
        let tracks = projects.execute("project.tracks", &json!({})).unwrap();
        let progress = |worker: &Worker| std::fs::read_to_string(worker.job.join("progress")).unwrap();
        assert_eq!(progress(&worker), "Reading");
        let reply = worker.command(&endpoints, &mut projects, "track.setMute", json!({"tracks":[1],"mute":true}));
        assert!(!is_error(&reply), "{reply}");
        let first_edit = worker.journal();
        assert_eq!(first_edit.len(), 1);
        let receipt = &first_edit[0];
        assert_eq!(receipt["request_id"], worker.request);
        assert_eq!(receipt["provider"], "Test agent");
        assert_eq!(receipt["project"], id.0);
        assert_eq!(receipt["outcome"], "verified");
        assert_eq!(receipt["before"][0]["name"], tracks[0]["name"]);
        assert_eq!(receipt["before"][0]["value"], false);
        assert_eq!(receipt["after"][0]["value"], true);
        assert_eq!(progress(&worker), "Verifying");
        assert!(!worker.base.join("pending").exists());
        let mut expected = tracks.clone();
        expected[0]["mute"] = json!(true);
        assert_eq!(projects.execute("project.tracks", &json!({})).unwrap(), expected);
        if case == "devices" {
            let level = json!({"tracks":[1],"db":-1.5});
            let changed = worker.command(&endpoints, &mut projects, "track.adjustVolume", level);
            assert!(!is_error(&changed), "{changed}");
            let edits = worker.journal();
            assert_eq!(edits[1]["before"][0]["unit"], "dB");
            assert_eq!(edits[1]["before"][0]["value"], 0.0);
            assert_eq!(edits[1]["after"][0]["value"], -1.5);
            let add = json!({"track":"main","id":"eq"});
            assert!(!is_error(&worker.command(&endpoints, &mut projects, "device.add", add)));
            assert_eq!(projects.get(id).unwrap().project().main_channel().unwrap().devices.len(), 1);
            worker.send("studio_context", json!({}));
            let ctx = worker.reply(&endpoints, &mut projects);
            let data: Value = serde_json::from_str(&text(&ctx)).unwrap();
            assert_eq!(data["main"][0]["name"], "EQ");
            let first = &data["main"][0]["params"][0];
            assert!(first["id"].is_string(), "{data}");
            let set = json!({"track":"main","device":0,"param":first["id"],"value":first["value"]});
            assert!(!is_error(&worker.command(&endpoints, &mut projects, "device.setParam", set)));
            let color = json!({"tracks":[1,2],"color":"#aa3300"});
            let colored = worker.command(&endpoints, &mut projects, "track.setColor", color);
            assert!(!is_error(&colored), "{colored}");
            let now = projects.execute("project.tracks", &json!({})).unwrap();
            assert!([0, 1].iter().all(|i| now[*i]["color"] == "#AA3300"), "{now}");
            let delete = worker.command(&endpoints, &mut projects, "track.delete", json!({"tracks":[1]}));
            assert!(is_error(&delete));
            assert_eq!(worker.cause(), "blocked");
            let edits = worker.journal();
            assert_eq!(edits.len(), 5);
            assert!(edits.iter().all(|e| e["outcome"] == "verified"));
            assert_eq!(edits[2]["after"][0]["value"], json!(["EQ"]));
            assert_eq!(edits[3]["after"][0]["parameter"], first["id"]);
            assert_eq!(edits[4]["after"].as_array().map(Vec::len), Some(2));
        } else {
            match case {
                "cancel" => std::fs::write(worker.job.join("cancel"), "").unwrap(),
                "switch" => {
                    projects
                        .add(suhina_session::Session::new(suhina_session::blank_project()), Some("Other".into()))
                        .unwrap();
                }
                "concurrent" => {
                    projects.execute("track.setMute", &json!({"tracks":[2],"mute":true})).unwrap();
                    expected[1]["mute"] = json!(true);
                }
                _ => panic!("unexpected case"),
            }
            let late = worker.command(&endpoints, &mut projects, "track.setMute", json!({"tracks":[1],"mute":false}));
            assert!(is_error(&late));
            assert_eq!(projects.execute_in(Some(id), "project.tracks", &json!({})).unwrap(), expected);
            if case == "concurrent" {
                assert_eq!(worker.journal()[1]["outcome"], "concurrent");
            } else {
                assert_eq!(worker.journal(), first_edit);
            }
            if case == "switch" {
                assert_eq!(projects.execute("project.tracks", &json!({})).unwrap(), tracks);
            }
        }
        worker.finish();
    }
}

/// The command IDs a tool description offers: the words before each ` {`.
#[cfg(windows)]
fn offered(description: &str) -> std::collections::BTreeSet<String> {
    let ids = description.split(" {").filter_map(|part| part.rsplit([' ', ',']).next());
    ids.filter(|id| id.contains('.') && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'))
        .map(str::to_owned)
        .collect()
}

/// What an agent is offered, what the editor runs and what a receipt verifies are three lists.
/// This holds them together: a command added to or renamed in one of them fails here until it runs
/// and reads back in a real session.
#[cfg(windows)]
#[test]
#[ignore = "requires PRESSURE_TEST_PACKAGE with both Windows executables"]
fn every_offered_command_runs_and_verifies_in_the_editor() {
    let Some(folder) = beside_the_package("every_offered_command_runs_and_verifies_in_the_editor") else { return };
    let endpoints = start(&folder);
    endpoints.set_enabled(true);
    let whole = vec![
        ("track.adjustVolume", json!({"tracks":[1],"db":-1.5})),
        ("track.setMute", json!({"tracks":[1],"mute":true})),
        ("track.setSolo", json!({"tracks":[2],"solo":true})),
        ("track.setPan", json!({"tracks":[1],"pan":-0.25})),
        ("track.rename", json!({"track":1,"name":"Kick"})),
        ("track.setColor", json!({"tracks":[1,2],"color":"#3344cc"})),
        ("device.add", json!({"track":1,"id":"utility"})),
        ("device.setParam", json!({"track":1,"device":0,"param":"width","value":0.5})),
        ("device.setEnabled", json!({"track":1,"device":0,"enabled":false})),
        ("clip.setEnabled", json!({"clips":[{"clip":"CLIP"}],"enabled":false})),
        // The engine starts out running.
        ("transport.stop", json!({})),
        ("transport.play", json!({})),
    ];
    let lane = vec![
        ("automation.addPoint", json!({"track":1,"param":"volume","beat":4.0,"value":-6.0})),
        ("automation.movePoint", json!({"track":1,"param":"volume","point":{"id":"POINT"},"value":-3.0})),
        ("automation.deletePoint", json!({"track":1,"param":"volume","point":{"id":"POINT"}})),
    ];
    let base: std::collections::BTreeSet<_> = whole.iter().map(|(id, _)| (*id).to_owned()).collect();
    for (case, focus, commands) in [
        ("whole-project", Value::Null, whole),
        ("lane", json!({"kind":"lane","track":1,"param":"volume","label":"Volume"}), lane),
    ] {
        let mut projects = blank_projects();
        let project = projects.active().unwrap();
        // The engine runs without a sound device, so the transport really starts and stops.
        let session = projects.get_mut(project).unwrap();
        let mut engine = suhina_engine::Renderer::new(session.project(), 48_000, suhina_session::devices()).unwrap();
        session.attach_player(suhina_session::Player::new(engine.controller(), None));
        let (stop_engine, stopped) = mpsc::channel::<()>();
        let audio = std::thread::spawn(move || {
            while stopped.recv_timeout(Duration::from_millis(2)) == Err(mpsc::RecvTimeoutError::Timeout) {
                engine.process(&mut [0.0; 512]);
            }
        });
        projects.execute("clip.create", &json!({"track":1,"start":0.0})).unwrap();
        let clip = projects.execute("project.clips", &json!({})).unwrap()[0]["id"].clone();
        let mut worker = Worker::start(&folder, case, &mut projects, |scope| scope["focus"] = focus);

        // The schema agents are given, exactly. Nothing here needs the editor.
        worker.write("tools/list", json!({}));
        let tools = worker.reply(&endpoints, &mut projects)["result"]["tools"].clone();
        let shape: Vec<_> = tools.as_array().unwrap().iter().map(|t| (&t["name"], &t["inputSchema"])).collect();
        let context = json!({"type":"object","properties":{},"additionalProperties":false});
        let command = json!({"type":"object","properties":{"id":{"type":"string"},"params":{"type":"object"}},
            "required":["id","params"],"additionalProperties":false});
        assert_eq!(shape[..2], [(&json!("studio_context"), &context), (&json!("studio_command"), &command)]);
        assert_eq!(
            shape[2..].iter().map(|(name, _)| name.as_str().unwrap()).collect::<Vec<_>>(),
            [
                "command_list",
                "command_run",
                "command_batch",
                "project_inspect",
                "agent_knowledge",
                "audio_listen",
                "project_render",
                "project_open"
            ]
        );
        let mut expected: std::collections::BTreeSet<_> = commands.iter().map(|(id, _)| (*id).to_owned()).collect();
        expected.extend(base.iter().cloned());
        assert_eq!(offered(tools[1]["description"].as_str().unwrap()), expected, "test every offered command here");

        worker.send("studio_context", json!({}));
        let connection = asked(&endpoints, &mut projects);
        endpoints.answer(connection, true);
        let context = worker.reply(&endpoints, &mut projects);
        assert!(!is_error(&context), "{context}");
        let count = commands.len();
        for (index, (id, mut params)) in commands.into_iter().enumerate() {
            if id == "clip.setEnabled" {
                params["clips"][0]["clip"] = clip.clone();
            }
            if params["point"].is_object() {
                let lanes = projects.execute("automation.list", &json!({"track":1})).unwrap();
                params["point"]["id"] = lanes["mixer"][0]["points"][0]["id"].clone();
            }
            let reply = worker.command(&endpoints, &mut projects, id, params.clone());
            assert!(!is_error(&reply), "{id}: {reply}");
            let result: Value = serde_json::from_str(&text(&reply)).unwrap();
            assert_eq!(result["calls"], index + 1);
            let journal = worker.journal();
            let receipt = &journal[index];
            assert_eq!((&receipt["id"], &receipt["outcome"]), (&json!(id), &json!("verified")), "{receipt}");
            assert_ne!(receipt["before"], receipt["after"], "{id} changes something here");
            assert_eq!(result["after"], receipt["after"]);
        }
        if count == 12 {
            // The limit in the approval text holds whatever the agent sends.
            let more = worker.command(&endpoints, &mut projects, "track.setMute", json!({"tracks":[1],"mute":false}));
            assert!(is_error(&more) && text(&more).contains("limit of 12"), "{more}");
            assert_eq!(worker.cause(), "limit");
            assert_eq!(projects.execute("project.tracks", &json!({})).unwrap()[0]["mute"], true);
        }
        worker.finish();
        drop(stop_engine);
        audio.join().unwrap();
    }
}

/// The attached registry supplies the schemas. Both batch steps pass through the same
/// receipt path as individual commands, including when the provider repeats a correction.
#[cfg(windows)]
#[test]
#[ignore = "requires PRESSURE_TEST_PACKAGE with both Windows executables"]
fn scoped_discovery_analysis_and_grouped_commands() {
    let Some(folder) = beside_the_package("scoped_discovery_analysis_and_grouped_commands") else { return };
    let endpoints = start(&folder);
    endpoints.set_enabled(true);
    let mut projects = blank_projects();
    projects.execute("clip.create", &json!({"track":1,"start":0.0,"length":8.0})).unwrap();
    let before = projects.execute("project.clips", &json!({})).unwrap();
    let clip = &before[0]["id"];
    let mut worker = Worker::start(&folder, "grouped", &mut projects, |_| {});
    worker.send("project_inspect", json!({}));
    let connection = asked(&endpoints, &mut projects);
    endpoints.answer(connection, true);
    assert!(!is_error(&worker.reply(&endpoints, &mut projects)));
    for id in ["clip.beatGrid", "audio.analyze", "clip.trimMany", "clip.moveMany", "marker.add"] {
        worker.send("command_list", json!({"filter":id}));
        let specs: Value = serde_json::from_str(&text(&worker.reply(&endpoints, &mut projects))).unwrap();
        assert_eq!(specs[0]["id"], id);
        assert!(specs[0]["params"]["properties"].is_object());
    }
    let trim = json!({"id":"clip.trimMany","params":{"clips":[{"clip":clip}],"edge":"start","by":0.25}});
    worker.send("command_batch",json!({"steps":[trim,{"id":"clip.moveMany","params":{"clips":[{"clip":clip}],"beats":-0.25}},{"id":"project.clips"}]}));
    let reply = worker.reply(&endpoints, &mut projects);
    assert!(!is_error(&reply), "{reply}");
    let data: Value = serde_json::from_str(&text(&reply)).unwrap();
    assert_eq!(data["calls"], 2);
    assert_eq!(data["steps"][2]["result"][0]["length"], 7.75);
    assert_eq!(data["steps"][2]["result"][0]["start"], 0.0);
    worker.send("command_run", trim);
    assert!(is_error(&worker.reply(&endpoints, &mut projects)));
    assert_eq!(worker.journal().len(), 2);
    worker.finish();
    for _ in 0..2 {
        projects.execute("edit.undo", &json!({})).unwrap();
    }
    assert_eq!(projects.execute("project.clips", &json!({})).unwrap(), before);
}

/// A command outside the small automatic set uses the same dispatch as an external
/// client, but only after the desktop approves its parameters. No provider calls.
#[cfg(windows)]
#[test]
#[ignore = "requires PRESSURE_TEST_PACKAGE with both Windows executables"]
fn review_full_registry_with_one_use_permissions() {
    let Some(folder) = beside_the_package("review_full_registry_with_one_use_permissions") else { return };
    let endpoints = start(&folder);
    endpoints.set_enabled(true);
    struct Editor {
        projects: Projects,
        seen: Vec<Value>,
    }
    impl suhina_automation::attach::StudioHost for Editor {
        fn projects_mut(&mut self) -> &mut Projects {
            &mut self.projects
        }
        fn studio_enabled(&self) -> bool {
            true
        }
        fn studio_command(&mut self, _: Option<u32>, id: &str, p: &Value) -> Result<Value, String> {
            if id == "studio.performance" {
                assert_eq!(self.seen.last().unwrap()["action"], id);
                return Ok(json!({"running":false}));
            }
            assert_eq!(id, "studio.reviewTask");
            assert_eq!(p["key"], "test-only");
            assert!(matches!(p["action"].as_str(), Some("track.setVolume" | "studio.performance")));
            self.seen.push(p.clone());
            Ok(json!({"allow":self.seen.len()<=2}))
        }
    }
    let mut host = Editor { projects: blank_projects(), seen: vec![] };
    let mut worker = Worker::start(&folder, "review", &mut host.projects, |s| {
        s["provider"] = json!("Codex");
        s["review_actions"] = json!(true);
    });
    worker.send("studio_context", json!({}));
    let connection = asked(&endpoints, &mut host.projects);
    endpoints.answer(connection, true);
    assert!(!is_error(&worker.reply(&endpoints, &mut host.projects)));
    let receive = |host: &mut Editor, worker: &Worker| {
        frames(|| {
            endpoints.run_jobs_with_studio(host);
            worker.replies.try_recv().ok()
        })
    };
    worker.send("command_list", json!({"include_restricted":true}));
    let list: Value = serde_json::from_str(&text(&receive(&mut host, &worker))).unwrap();
    for command in suhina_session::all_commands().as_array().unwrap() {
        let entry = list.as_array().unwrap().iter().find(|r| r["id"] == command["id"]).unwrap();
        assert_eq!(entry["params"], command["params"], "{}", command["id"]);
    }
    assert!(list.as_array().unwrap().iter().any(|s| s["id"] == "studio.performance"));
    let native = suhina_session::all_commands();
    let commands = native.as_array().unwrap();
    let denied = list.as_array().unwrap().iter().filter(|r| r.get("attached_restriction").is_some()).count();
    println!(
        "Native {} + attached {}. Editor restricts {denied}.",
        commands.len(),
        list.as_array().unwrap().len() - commands.len()
    );
    worker.send("command_run", json!({"id":"studio.performance","params":{}}));
    let performance = receive(&mut host, &worker);
    assert!(!is_error(&performance), "{performance}");
    assert_eq!(serde_json::from_str::<Value>(&text(&performance)).unwrap()["result"]["running"], false);
    for (db, deny) in [(-9, false), (-18, true)] {
        let args = json!({"tracks":[1],"db":db});
        worker.send("command_run", json!({"id":"track.setVolume","params":args}));
        let result = receive(&mut host, &worker);
        assert_eq!(is_error(&result), deny, "{result}");
        assert_eq!(host.seen.last().unwrap()["params"], args);
        let tracks = host.projects.execute("project.tracks", &json!({})).unwrap();
        assert!((tracks[0]["volume_db"].as_f64().unwrap() + 9.).abs() < 0.01);
    }
    assert_ne!(host.seen[1]["nonce"], host.seen[2]["nonce"]);
    assert_eq!(worker.journal().len(), 2);
    worker.finish();
}

/// A task without a current grant for exactly this project reads and changes nothing.
#[cfg(windows)]
#[test]
#[ignore = "requires PRESSURE_TEST_PACKAGE with both Windows executables"]
fn denied_stale_and_wrong_project_tasks_change_nothing() {
    let Some(folder) = beside_the_package("denied_stale_and_wrong_project_tasks_change_nothing") else { return };
    let endpoints = start(&folder);
    endpoints.set_enabled(true);
    let refused = "permission";
    for (case, allow, cause) in [
        ("denied", false, refused),
        ("used-key", false, refused),
        ("withdrawn", true, "disconnected"),
        ("other-tab", true, "changed"),
        ("other-project", true, "changed"),
        ("other-file", true, "changed"),
        ("old-editor", true, "changed"),
    ] {
        let mut projects = blank_projects();
        let before = projects.execute("project.tracks", &json!({})).unwrap();
        let mut worker = Worker::start(&folder, case, &mut projects, |scope| match case {
            "other-tab" => scope["project"] = json!(scope["project"].as_u64().unwrap() + 1),
            "other-project" => scope["identity"] = json!(scope["identity"].as_u64().unwrap() ^ 1),
            "other-file" => scope["source"] = json!("another.suhina"),
            "old-editor" => scope["editor"] = json!("an editor that was closed"),
            _ => {}
        });
        worker.send("studio_context", json!({}));
        let connection = asked(&endpoints, &mut projects);
        // The window keeps one key per task and takes it once, so a second use has none to match
        // (`Engineer::consume_task`, tested in crates/ui).
        let key = endpoints.take_studio_key(connection);
        assert_eq!(key.as_deref(), Some("test-only"));
        let allow = if case == "used-key" { endpoints.take_studio_key(connection) == key } else { allow };
        endpoints.answer(connection, allow);
        let first = worker.reply(&endpoints, &mut projects);
        if case == "withdrawn" {
            assert!(!is_error(&first), "{first}");
            endpoints.disconnect(connection);
        } else {
            assert!(is_error(&first), "{case}: {first}");
        }
        for _ in 0..2 {
            let edit = json!({"tracks":[1],"color":"#aa3300"});
            let reply = worker.command(&endpoints, &mut projects, "track.setColor", edit);
            assert!(is_error(&reply) && text(&reply).contains("task is closed"), "{case}: {reply}");
        }
        assert_eq!(worker.cause(), cause, "{case}");
        assert!(worker.journal().is_empty(), "{case}");
        assert_eq!(projects.execute("project.tracks", &json!({})).unwrap(), before, "{case}");
        worker.finish();
    }
}
/// No editor at handshake, followed by two desktop lifetimes and an in-place CLI swap.
#[cfg(windows)]
#[test]
#[ignore = "requires PRESSURE_TEST_PACKAGE"]
fn cold_attach_survives_a_package_swap_and_restart() {
    use std::io::{BufRead, Write};
    use std::process::{Command, Stdio};
    let dir = std::env::temp_dir().join(format!("studio-lifetime-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let exe = dir.join("suhina-cli.exe");
    let package = PathBuf::from(std::env::var_os("PRESSURE_TEST_PACKAGE").unwrap());
    std::fs::copy(package.join("suhina-cli.exe"), &exe).unwrap();
    let mut child =
        Command::new(&exe).args(["mcp", "--attach"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(serde_json::from_str::<Value>(&line).unwrap()).is_err() {
                break;
            }
        }
    });
    let mut send = |v: Value| writeln!(input, "{v}").unwrap();
    let read = || rx.recv_timeout(Duration::from_secs(10)).unwrap();
    send(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"probe","version":"1"},"protocolVersion":"2025-06-18","capabilities":{}}}),
    );
    assert!(read()["result"]["serverInfo"].is_object());
    send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    assert!(read()["result"]["tools"].is_array());
    for round in 0..2 {
        let endpoints = start(&dir);
        endpoints.set_enabled(true);
        let mut projects = Projects::new();
        let title = format!("Lifetime {round}");
        projects.add(suhina_session::Session::new(suhina_session::blank_project()), Some(title.clone())).unwrap();
        send(
            json!({"jsonrpc":"2.0","id":3+round,"method":"tools/call","params":{"name":"command_run","arguments":{"id":"project.list","params":{}}}}),
        );
        let reply = frames(|| {
            for event in endpoints.take_events() {
                if let AppEvent::Ask { connection, .. } = event {
                    endpoints.answer(connection, true);
                }
            }
            endpoints.run_jobs(&mut projects);
            rx.try_recv().ok()
        });
        assert!(text(&reply).contains(&title), "{reply}");
        if round == 0 {
            std::fs::rename(&exe, dir.join("previous.exe")).unwrap();
            std::fs::copy(package.join("suhina-cli.exe"), &exe).unwrap();
        }
        drop(endpoints);
        std::thread::sleep(Duration::from_millis(250));
        send(json!({"jsonrpc":"2.0","method":"ping","id":10+round}));
        assert_eq!(read()["id"], 10 + round);
    }
    drop(input);
    assert!(child.wait().unwrap().success());
    std::fs::remove_dir_all(dir).unwrap();
}
