// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Live tasks through the real worker, with no account, network or spending. Copies of this
//! program stand in for the agent CLIs (`codex`, `claude`) and for the editor (`suhina-cli`).
//! They speak the same arguments and MCP lines, so the worker cannot tell them apart.
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

const KEY: &str = "b3a3ee04d0bd4ba5a62d0ebd11cad038";
const REQUEST: &str = "Re-colour the tracks to match the sound";

fn main() {
    let me = env::current_exe().unwrap();
    match me.file_stem().and_then(|s| s.to_str()) {
        Some("codex") => codex(),
        Some("claude") => claude(),
        Some("suhina-cli") => editor(),
        _ => tests(),
    }
}

fn folder() -> PathBuf {
    env::current_exe().unwrap().parent().unwrap().to_path_buf()
}
fn note(file: &str, line: &str) {
    let mut log = fs::OpenOptions::new().append(true).create(true).open(folder().join(file)).unwrap();
    writeln!(log, "{line}").unwrap();
}
fn scenario() -> String {
    env::var("FIXTURE_AGENT").unwrap_or_default()
}

// The agent CLIs.

struct Mcp(Child, ChildStdin, BufReader<ChildStdout>, u64);
impl Mcp {
    fn start(exe: &str, args: &V) -> Self {
        let mut child = Command::new(exe)
            .args(args.as_array().unwrap().iter().map(|a| a.as_str().unwrap()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (input, output) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Self(child, input, output, 0)
    }
    fn ask(&mut self, method: &str, params: V) -> V {
        self.3 += 1;
        writeln!(self.1, "{}", json!({"jsonrpc":"2.0","id":self.3,"method":method,"params":params})).unwrap();
        let mut line = String::new();
        self.2.read_line(&mut line).unwrap();
        let reply: V = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.3);
        reply
    }
    fn call(&mut self, name: &str, args: V) -> Result<V, String> {
        let reply = self.ask("tools/call", json!({"name":name,"arguments":args}));
        let text = reply["result"]["content"][0]["text"].as_str().unwrap().to_owned();
        if reply["result"]["isError"] == true { Err(text) } else { Ok(serde_json::from_str(&text).unwrap()) }
    }
    fn color(&mut self, tracks: &[u64], color: &str) -> Result<V, String> {
        self.call("studio_command", json!({"id":"track.setColor","params":{"tracks":tracks,"color":color}}))
    }
    fn close(self) {
        let Self(mut child, input, ..) = self;
        drop(input);
        child.wait().unwrap();
    }
}

/// What a model would do in each scenario. Returns its last message.
fn agent(exe: &str, args: &V, prompt: &str) -> String {
    note("agent.log", "ran");
    assert!(env::var_os("STUDIO_FIXTURE_SECRET").is_none());
    assert!(!prompt.contains(KEY));
    assert!(env::args().all(|arg| !arg.contains(KEY)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let base = Path::new(args[1].as_str().unwrap()).parent().unwrap();
        assert_eq!(base.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    assert!(prompt.ends_with(REQUEST) && prompt.contains("one track.setColor call"), "{prompt}");
    let answer =
        |complete: bool, count: V, note: &str| json!({"complete":complete,"count":count,"note":note}).to_string();
    let scenario = scenario();
    match scenario.as_str() {
        "crash" => std::process::exit(3),
        "undiscovered" => return answer(false, json!(0), "I have no Studio tools."),
        _ => {}
    }
    let mut mcp = Mcp::start(exe, args);
    // Current Codex asks for discovery first and falls back to initialize.
    assert!(mcp.ask("server/discover", json!({}))["error"].is_object());
    mcp.ask(
        "initialize",
        json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}),
    );
    let scope = fs::read_to_string(args[1].as_str().unwrap()).unwrap();
    assert!(!scope.contains(KEY), "the agent's side never holds the task's key");
    let tools = mcp.ask("tools/list", json!({}))["result"]["tools"].clone();
    let expected = [
        "studio_context",
        "studio_command",
        "command_list",
        "command_run",
        "command_batch",
        "project_inspect",
        "agent_knowledge",
        "audio_listen",
        "project_render",
        "project_open",
    ];
    assert_eq!(tools.as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect::<Vec<_>>(), expected);
    assert!(tools[1]["description"].as_str().unwrap().contains("track.setColor"));
    if scenario == "unused" {
        mcp.close();
        return answer(false, json!(0), "");
    }
    let context = match mcp.call("studio_context", json!({})) {
        Ok(context) => context,
        Err(why) => {
            note("agent.log", &why);
            assert!(mcp.color(&[1], "#aa3300").is_err(), "a refused task stays closed");
            mcp.close();
            return answer(false, json!(0), "The editor refused me.");
        }
    };
    if scenario.starts_with("review-") {
        let step = json!({"id":"track.setVolume","params":{"tracks":[1],"db":-9}});
        let reply = mcp.call("command_run", step);
        let answer = if scenario == "review-allowed" {
            let reply = reply.unwrap();
            assert_eq!(reply["acknowledged"], true);
            answer(true, reply["calls"].clone(), "Kick is lower.")
        } else {
            assert!(reply.unwrap_err().contains("You declined an action"));
            assert!(mcp.color(&[1], "#aa3300").is_err(), "a declined task stays closed");
            answer(false, json!(0), "")
        };
        mcp.close();
        return answer;
    }
    let specs = mcp.call("command_list", json!({"filter":"clip."})).unwrap();
    assert_eq!(specs.as_array().unwrap().len(), 2);
    assert_eq!(specs[0]["params"]["properties"]["around"]["type"], "number");
    assert!(specs[1]["params"]["properties"].get("toTrack").is_none());
    let analysis = mcp
        .call(
            "command_batch",
            json!({"steps":[{"id":"project.clips"},{"id":"clip.beatGrid","params":{"clip":34,"around":12}}]}),
        )
        .unwrap();
    assert_eq!(analysis["calls"], 0);
    assert_eq!(analysis["steps"][1]["result"]["transients"][0]["beat"], 12.25);
    assert!(!analysis.to_string().contains("secret.wav"));
    let named = |words: &[&str]| -> Vec<u64> {
        let rows = context["tracks"].as_array().unwrap();
        let fits = |t: &&V| words.iter().any(|w| t["name"].as_str().unwrap().contains(w));
        rows.iter().filter(fits).map(|t| t["id"].as_u64().unwrap()).collect()
    };
    assert_eq!(context["tracks"][0]["plays"], "audio");
    if scenario == "second" {
        // Another server started for the same task shares neither the connection nor the approval.
        let mut other = Mcp::start(exe, args);
        assert!(other.call("studio_context", json!({})).is_err());
        assert!(other.color(&[4], "#ffffff").is_err());
        other.close();
    }
    let reply = match scenario.as_str() {
        "decline" => answer(false, json!(0), "The names do not say what plays."),
        "matches" => answer(true, json!(0), "Colors already match."),
        "lie" => answer(true, json!(3), "Done."),
        "same" => {
            let done = mcp.color(&named(&["Bass"]), "#112233").unwrap();
            answer(true, done["calls"].clone(), "Bass is already blue.")
        }
        "blocked" => {
            let why = mcp.call("studio_command", json!({"id":"track.delete","params":{"tracks":[1]}})).unwrap_err();
            assert!(why.contains("does not allow"), "{why}");
            answer(false, json!(0), "I could not delete it.")
        }
        "late" => {
            // The project changed after the approval: the edit is refused, not only the start.
            fs::write(folder().join("switched"), "1").unwrap();
            assert!(mcp.color(&named(&["Bass"]), "#3344cc").is_err());
            answer(false, json!(0), "")
        }
        "refused" => {
            assert!(mcp.color(&[1, 2], "#aa3300").is_err());
            answer(false, json!(0), "")
        }
        _ => {
            // One call per kind of sound, however many tracks there are.
            mcp.color(&named(&["Kick", "Snare"]), "#AA3300").unwrap();
            let done = mcp.color(&named(&["Bass"]), "#3344cc").unwrap();
            let after = mcp.call("studio_context", json!({})).unwrap();
            assert_eq!(after["tracks"][0]["color"], "#AA3300");
            let left = named(&["Audio"]);
            answer(
                left.is_empty(),
                done["calls"].clone(),
                if left.is_empty() { "Drums and bass." } else { "Audio 4 is unknown." },
            )
        }
    };
    mcp.close();
    reply
}

fn stdin() -> String {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    text
}
fn after<'a>(args: &'a [String], flag: &str) -> &'a str {
    &args[args.iter().position(|a| a == flag).unwrap_or_else(|| panic!("no {flag}")) + 1]
}

fn record_probe() {
    assert!(env::var_os("STUDIO_FIXTURE_SECRET").is_none());
    note("probe.log", "checked");
    if scenario() == "disconnect-during-status" {
        fs::write(folder().join("disconnected"), "1").unwrap();
    }
    if scenario() == "switch-during-status" {
        fs::write(folder().join("switched"), "1").unwrap();
    }
}

fn codex() {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["login", "status"] {
        record_probe();
        println!("{}", if scenario() == "signedout" { "Not logged in" } else { "Logged in using ChatGPT" });
        return;
    }
    assert_eq!(args[0], "exec");
    assert_eq!(after(&args, "--sandbox"), "read-only");
    for flag in [
        "--ignore-user-config",
        "--ignore-rules",
        "--ephemeral",
        "features.shell_tool=false",
        "features.unified_exec=false",
        "features.apps=false",
        r#"web_search="disabled""#,
    ] {
        assert!(args.iter().any(|a| a == flag), "{flag}");
    }
    assert!(!args.iter().any(|a| a.contains("dangerously") || a == "--approve-for-me"));
    let server = args.iter().find_map(|a| a.strip_prefix("mcp_servers.pressure={")).unwrap();
    let value = |key: &str| -> V {
        let from = server.find(&format!("{key}=")).unwrap() + key.len() + 1;
        serde_json::Deserializer::from_str(&server[from..]).into_iter().next().unwrap().unwrap()
    };
    assert_eq!(
        value("enabled_tools"),
        json!([
            "studio_context",
            "studio_command",
            "command_list",
            "command_run",
            "command_batch",
            "project_inspect",
            "agent_knowledge",
            "audio_listen",
            "project_render",
            "project_open"
        ])
    );
    let reply = agent(value("command").as_str().unwrap(), &value("args"), &stdin());
    fs::write(after(&args, "-o"), reply).unwrap();
}

fn claude() {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["auth", "status", "--json"] {
        record_probe();
        println!("{}", json!({"loggedIn":scenario() != "signedout","authMethod":"claude.ai"}));
        return;
    }
    assert_eq!(args[0], "-p");
    assert_eq!(after(&args, "--tools"), "");
    assert_eq!(after(&args, "--setting-sources"), "");
    assert_eq!(
        after(&args, "--allowedTools"),
        "mcp__pressure__studio_context,mcp__pressure__studio_command,mcp__pressure__command_list,mcp__pressure__command_run,mcp__pressure__command_batch,mcp__pressure__project_inspect,mcp__pressure__agent_knowledge,mcp__pressure__audio_listen,mcp__pressure__project_render,mcp__pressure__project_open"
    );
    assert!(args.iter().any(|a| a == "--strict-mcp-config") && !args.iter().any(|a| a.contains("dangerously")));
    let config: V = serde_json::from_str(after(&args, "--mcp-config")).unwrap();
    let server = &config["mcpServers"]["pressure"];
    let reply = agent(server["command"].as_str().unwrap(), &server["args"], &stdin());
    println!("{}", json!({"is_error":false,"result":reply}));
}

// The editor: one project in a file, and a log of every command it ran.

fn info() -> V {
    json!({"project_id":100,"editor_instance":"editor","source":"song.suhina","tempo_bpm":120})
}

fn editor() {
    assert_eq!(env::args().skip(1).collect::<Vec<_>>(), ["mcp", "--attach"]);
    let state = folder().join("project.json");
    let mode = env::var("FIXTURE_EDITOR").unwrap_or_default();
    for line in std::io::stdin().lines() {
        let request: V = serde_json::from_str(&line.unwrap()).unwrap();
        let Some(id) = request.get("id") else { continue };
        let result = if request["method"] == "initialize" {
            let name = request["params"]["clientInfo"]["name"].as_str().unwrap();
            if name == "Pressure One" {
                note("clients.log", "ordinary");
            } else {
                assert!(name == format!("studio-task:{KEY}"));
                note("clients.log", "keyed");
            }
            json!({})
        } else {
            let args = &request["params"]["arguments"];
            let reply = if args["filter"] == "track.setVolume" {
                Ok(json!([{"id":"track.setVolume","effect":"edit"}]))
            } else if request["params"]["name"] == "command_list" {
                Ok(json!([
                    {"id":"clip.beatGrid","effect":"read","params":{"properties":{"around":{"type":"number"}}}},
                    {"id":"clip.moveMany","effect":"edit","params":{"properties":{"toTrack":{},"beats":{}}}},
                    {"id":"clip.addFiles","effect":"edit"}
                ]))
            } else {
                run(&state, &mode, args["id"].as_str().unwrap(), args)
            };
            match reply {
                Ok(v) => json!({"content":[{"type":"text","text":v.to_string()}]}),
                Err(e) => json!({"isError":true,"content":[{"type":"text","text":e}]}),
            }
        };
        println!("{}", json!({"jsonrpc":"2.0","id":id,"result":result}));
    }
}

fn run(state: &Path, mode: &str, id: &str, args: &V) -> Result<V, &'static str> {
    if mode == "deny" || folder().join("disconnected").exists() {
        return Err("the person did not allow this connection");
    }
    if mode == "waits" {
        // The person has not answered yet.
        note("asked.log", id);
        std::thread::sleep(std::time::Duration::from_secs(60));
        return Err("no answer");
    }
    let mut tracks: V = serde_json::from_slice(&fs::read(state).unwrap()).unwrap();
    note("commands.log", id);
    let p = &args["params"];
    match id {
        "project.list" => {
            Ok(json!({"active":if mode == "switched" || folder().join("switched").exists() { 8 } else { 7 }}))
        }
        "project.info" => Ok(info()),
        "clip.beatGrid" => {
            assert_eq!(args["params"], json!({"clip":34,"around":12}));
            assert_eq!(args["project"], 7);
            assert_eq!(args["expected_target"]["editor"], "editor");
            Ok(json!({"clip":34,"audio_file":"secret.wav","transients":[{"beat":12.25,"frame":123}]}))
        }
        "project.tracks" => Ok(tracks),
        "project.clips" | "track.devices" => Ok(json!([])),
        "track.setColor" => {
            assert_eq!(
                args["expected_target"],
                json!({"project":7,"identity":100,"source":"song.suhina","editor":"editor"})
            );
            for track in tracks.as_array_mut().unwrap() {
                if p["tracks"].as_array().unwrap().contains(&track["id"]) {
                    track["color"] = json!(p["color"].as_str().unwrap().to_uppercase());
                }
            }
            // An editor that says yes and does nothing must not pass verification.
            if mode != "ignores" {
                fs::write(state, tracks.to_string()).unwrap();
            }
            Ok(json!({"changed":true}))
        }
        "studio.reviewTask" => {
            // Only the worker holds the key, and the person sees the exact action.
            assert_eq!(p["key"], KEY);
            assert_eq!(p["nonce"].as_str().unwrap().len(), 32);
            assert_eq!((&p["action"], &p["params"]), (&json!("track.setVolume"), &json!({"tracks":[1],"db":-9})));
            let asked = folder().join("reviewing");
            if !asked.exists() {
                fs::write(asked, "1").unwrap();
                return Ok(json!({"waiting":true}));
            }
            Ok(json!({"allow":mode != "declines"}))
        }
        "track.setVolume" => {
            assert_eq!(args["expected_target"]["identity"], 100);
            tracks[0]["volume_db"] = p["db"].clone();
            fs::write(state, tracks.to_string()).unwrap();
            Ok(json!({"changed":true}))
        }
        _ => Err("Unknown command"),
    }
}

// The cases.

struct Case {
    agent: &'static str,
    editor: &'static str,
    change: fn(&mut V, &mut V),
    status: &'static str,
    cause: &'static str,
    says: &'static str,
    colors: [Option<&'static str>; 4],
    /// Whether the agent CLI may run at all.
    runs: bool,
}

const BEFORE: [Option<&str>; 4] = [None, None, Some("#112233"), None];

fn tests() {
    let none = |_: &mut V, _: &mut V| {};
    let base = Case {
        agent: "recolor",
        editor: "",
        change: none,
        status: "complete",
        cause: "",
        says: "2 edits verified",
        colors: [Some("#AA3300"), Some("#AA3300"), Some("#3344CC"), None],
        runs: true,
    };
    let idle = |agent, editor, status, cause, says| Case { agent, editor, status, cause, says, colors: BEFORE, ..base };
    let cases = [
        Case { status: "partial", says: "Codex said: Audio 4 is unknown.", ..base },
        Case {
            change: |_, tracks| {
                tracks.as_array_mut().unwrap().pop();
            },
            ..base
        },
        idle("same", "", "complete", "unchanged", "already matched"),
        idle("matches", "", "read_only", "unchanged", "Colors already match."),
        idle("decline", "", "read_only", "declined", "The names do not say what plays."),
        idle("lie", "", "failed", "unconfirmed", "none reached the project"),
        idle("blocked", "", "failed", "blocked", "(track.delete)"),
        Case {
            change: |request, _| request["focus"] = json!({"kind":"track","track":1,"label":"Kick"}),
            ..idle("refused", "", "failed", "blocked", "(track.setColor)")
        },
        // The agent never starts for a task the editor does not accept.
        Case { runs: false, ..idle("recolor", "deny", "failed", "permission", "did not accept this task") },
        Case { runs: false, ..idle("recolor", "switched", "failed", "changed", "another tab") },
        Case { runs: false, ..idle("recolor", "waits", "cancelled", "cancelled", "0 verified edits retained") },
        Case { runs: false, ..idle("switch-during-status", "", "failed", "changed", "another tab") },
        Case {
            runs: false,
            ..idle("disconnect-during-status", "", "failed", "disconnected", "permission was withdrawn")
        },
        // Older editors omit the flag. Windows already supported one-use keys.
        Case {
            change: |request, _| {
                request.as_object_mut().unwrap().remove("keyed");
            },
            status: "partial",
            says: "Audio 4 is unknown.",
            ..base
        },
        Case {
            runs: false,
            change: |request, _| {
                request.as_object_mut().unwrap().remove("keyed");
            },
            ..idle("recolor", "deny", "failed", "permission", "did not accept this task")
        },
        Case { status: "partial", says: "Audio 4 is unknown.", agent: "second", ..base },
        idle("late", "", "failed", "changed", "another tab"),
        // One action outside the standard grant, approved or declined in the editor.
        Case {
            change: |request, _| request["review_actions"] = json!(true),
            ..idle("review-allowed", "", "acknowledged", "", "1 individually approved")
        },
        Case {
            change: |request, _| request["review_actions"] = json!(true),
            ..idle("review-declined", "declines", "failed", "refused", "You declined an action")
        },
        idle("refused", "ignores", "partial", "mismatch", "0 edits verified"),
        idle("undiscovered", "", "failed", "discovery", "did not find the Studio tools"),
        idle("unused", "", "failed", "unused", "did not read the project"),
        idle("crash", "", "failed", "provider", "stopped with an error"),
        Case { runs: false, ..idle("signedout", "", "failed", "signin", "not signed in") },
        Case {
            runs: false,
            change: |request, _| request["task_key"] = V::Null,
            ..idle("recolor", "", "failed", "permission", "Nothing was sent")
        },
        Case {
            runs: false,
            change: |request, _| request["keyed"] = json!(false),
            ..idle("recolor", "", "failed", "permission", "Nothing was sent")
        },
        Case {
            runs: false,
            change: |request, _| request["task_key"] = json!("bad"),
            ..idle("recolor", "", "failed", "permission", "Nothing was sent")
        },
        Case {
            runs: false,
            change: |request, _| request["consent"] = json!(false),
            ..idle("recolor", "", "failed", "permission", "Nothing was sent")
        },
    ];
    for provider in ["Codex", "Claude Code"] {
        for (index, case) in cases.iter().enumerate() {
            check(provider, index, case);
            println!("ok {provider}: {} {} {}", case.agent, case.editor, case.cause);
        }
    }
    // OpenRouter bills each request, so only the tasks that must end before one are run.
    for (index, case) in
        cases.iter().enumerate().filter(|(_, c)| !c.runs && c.cause != "signin" && !c.agent.ends_with("-during-status"))
    {
        check("OpenRouter", index, case);
        println!("ok OpenRouter: {} {} {}", case.agent, case.editor, case.cause);
    }
}

fn check(provider: &str, index: usize, case: &Case) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    // The worker compares its job folder with the temporary folder as Windows spells it.
    let home = if cfg!(windows) { dir.path().to_path_buf() } else { root };
    let suffix = env::consts::EXE_SUFFIX;
    let worker = home.join(format!("pressure-runtime{suffix}"));
    fs::copy(env!("CARGO_BIN_EXE_pressure-runtime"), &worker).unwrap();
    for name in ["codex", "claude", "suhina-cli"] {
        fs::copy(env::current_exe().unwrap(), home.join(format!("{name}{suffix}"))).unwrap();
    }
    let id = format!("{index:032x}");
    let job = home.join(format!("pressure-task-{id}"));
    fs::create_dir(&job).unwrap();
    let track = |id: u64, name: &str, color: Option<&str>| {
        json!({"id":id,"name":name,"plays":"audio","role":"regular","color":color,"mute":false,"solo":false,
            "volume_db":0.0,"pan":0.0,"devices":[]})
    };
    let mut tracks = json!([
        track(1, "Kick", None),
        track(2, "Snare", None),
        track(3, "Bass", BEFORE[2]),
        track(4, "Audio 4", None)
    ]);
    let mut request = json!({"op":"control","task_key":KEY,"request_id":id,"job_dir":job,"consent":true,
        "provider":provider,"keyed":true,"request":REQUEST,"project":7,"editor":"editor","identity":100,"source":"song.suhina"});
    (case.change)(&mut request, &mut tracks);
    let count = tracks.as_array().unwrap().len();
    let state = home.join("project.json");
    fs::write(&state, tracks.to_string()).unwrap();
    let mut child = Command::new(&worker)
        .env("PATH", &home)
        // No real sign-in or installed CLI can be found from here.
        .envs(["APPDATA", "LOCALAPPDATA", "USERPROFILE", "HOME", "TMP", "TEMP", "TMPDIR"].map(|k| (k, &home)))
        .env_remove("PRESSURE_REAL_APPDATA")
        // If a task ever got as far as a request, it would meet a false key and a dead proxy.
        .envs([
            ("OPENROUTER_API_KEY", "none"),
            ("HTTPS_PROXY", "http://127.0.0.1:9"),
            ("ALL_PROXY", "http://127.0.0.1:9"),
        ])
        .env("STUDIO_FIXTURE_SECRET", "fixture")
        .env("FIXTURE_AGENT", case.agent)
        .env("FIXTURE_EDITOR", case.editor)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(request.to_string().as_bytes()).unwrap();
    if case.editor == "waits" {
        while !home.join("asked.log").exists() {
            assert!(child.try_wait().unwrap().is_none(), "the worker must wait for the answer");
            std::thread::yield_now();
        }
        fs::write(job.join("cancel"), "").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let reply: V = serde_json::from_slice(&out.stdout).unwrap();
    let context = format!("{provider} {} {}: {reply}", case.agent, case.editor);
    assert_eq!(reply["status"], case.status, "{context}");
    assert_eq!(reply["cause"], case.cause, "{context}");
    assert_eq!(reply["ok"], case.status == "complete", "{context}");
    let says = case.says.replace("Codex", provider);
    assert!(reply["message"].as_str().unwrap().contains(&says), "{context}");
    for key in ["request_id", "provider", "project"] {
        assert_eq!(reply[key], request[key], "{context}");
    }
    let now: V = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
    for (row, color) in now.as_array().unwrap().iter().zip(case.colors) {
        assert_eq!(row["color"], json!(color), "{context}");
    }
    assert_eq!(now.as_array().unwrap().len(), count);
    let log = |name: &str| fs::read_to_string(home.join(name)).unwrap_or_default();
    assert_eq!(!log("agent.log").is_empty(), case.runs, "{context}");
    assert!(!reply.to_string().contains(KEY));
    if !case.runs && case.cause != "signin" && !case.agent.ends_with("-during-status") {
        assert!(log("probe.log").is_empty(), "approval comes before even the status command");
    }
    if case.cause == "permission" {
        assert!(log("commands.log").is_empty(), "nothing runs without permission: {context}");
    }
    // One connection, so one approval, and none for a task that ends before it is needed.
    let expected = match case.cause {
        "permission" if case.editor.is_empty() => "",
        _ if request["keyed"] == true || cfg!(windows) => "keyed\n",
        _ => "ordinary\n",
    };
    assert_eq!(log("clients.log"), expected, "{context}");
    assert!(!log("commands.log").contains("track.delete"), "{context}");
    assert_eq!(log("commands.log").contains("track.setVolume"), case.agent == "review-allowed", "{context}");
}
