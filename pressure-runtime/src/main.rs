// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Pressure desktop worker and stdio source server. Never runs on the audio thread.
#![forbid(unsafe_code)]
mod account;
mod agents;
mod benchmark;
mod library;
mod models;
mod paired;
mod platform;
mod recover;
mod rpc;
mod soundcloud;
mod t3;
mod writing;
use platform::{binary, sibling_cli};
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use uuid::Uuid;
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn home() -> R<PathBuf> {
    Ok(platform::user_home().ok_or("No user folder")?.join("Music/Pressure"))
}
fn entry() -> R<keyring::Entry> {
    #[cfg(windows)]
    let result = keyring::Entry::new_with_target("StudioLab/openrouter", "StudioLab", "openrouter");
    #[cfg(not(windows))]
    let result = keyring::Entry::new("StudioLab", "openrouter");
    result.map_err(|_| "Credential store unavailable. Set OPENROUTER_API_KEY.".into())
}
fn valid_key(value: String) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && value.bytes().all(|b| b.is_ascii_graphic())).then(|| value.to_owned())
}
fn resolve_key(stored: impl FnOnce() -> R<Vec<u8>>, variable: Option<String>, env_first: bool) -> R<String> {
    let variable = variable.and_then(valid_key);
    if env_first && let Some(value) = variable {
        return Ok(value);
    }
    stored()
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(valid_key)
        .or(variable)
        .ok_or_else(|| "No usable OpenRouter key. Run pressure-runtime key or set OPENROUTER_API_KEY.".into())
}
fn key() -> R<String> {
    // Preserve the Windows launcher's explicit environment override.
    resolve_key(|| Ok(entry()?.get_secret()?), env::var("OPENROUTER_API_KEY").ok(), cfg!(windows))
}
fn command(path: &Path) -> Command {
    let mut c = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    for (k, _) in env::vars_os() {
        if [
            "ANTHROPIC_",
            "OPENAI_",
            "CLAUDE_CODE_",
            "CLAUDECODE",
            "CODEX_THREAD",
            "CODEX_INTERNAL",
            "OPENROUTER_",
            "GOOGLE_API_KEY",
            "GEMINI_API_KEY",
        ]
        .iter()
        .any(|prefix| k.to_string_lossy().starts_with(prefix))
        {
            c.env_remove(k);
        }
    }
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    c
}

/// Subscription probes and agent tasks both use the CLI's own login. Never pass another
/// integration's credential through the environment.
fn subscription_command(path: &Path) -> Command {
    let mut c = command(path);
    for (key, _) in env::vars_os() {
        let upper = key.to_string_lossy().to_ascii_uppercase();
        if ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"].iter().any(|s| upper.contains(s)) {
            c.env_remove(key);
        }
    }
    c
}
fn run(c: Command, text: &str, secs: u64) -> R<String> {
    run_until(c, text, secs, || false)
}
fn run_until(mut c: Command, text: &str, secs: u64, cancelled: impl Fn() -> bool) -> R<String> {
    if cancelled() {
        return Err("Task cancelled".into());
    }
    let mut child = c.spawn()?;
    if let Some(mut input) = child.stdin.take() {
        input.write_all(text.as_bytes())?;
    }
    let reader = child.stdout.take().ok_or("No stdout")?;
    let task = std::thread::spawn(move || {
        let mut b = String::new();
        reader.take(4_000_000).read_to_string(&mut b).map(|_| b)
    });
    let start = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err("Provider failed".into());
            }
            return Ok(task.join().map_err(|_| "Output failed")??);
        }
        if cancelled() || start.elapsed() > Duration::from_secs(secs) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Provider timeout".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}
fn status(name: &str) -> R<&'static str> {
    if name == "OpenRouter" {
        key()?;
        return Ok("Connected · OpenRouter");
    }
    let dir = tempfile::tempdir()?;
    let mut c = subscription_command(&binary(name)?);
    c.current_dir(dir.path());
    if name == "Codex" {
        return paired::signed_in(name).then_some("Connected · Codex").ok_or_else(|| "Sign in with ChatGPT".into());
    }
    c.args(["auth", "status", "--json"]);
    let v: V = serde_json::from_str(&run(c, "", 15)?)?;
    if paired::claude_subscription(&v) {
        return Ok("Connected · Claude");
    }
    Err("Sign in".into())
}
fn http() -> ureq::Agent {
    http_with_timeout(Duration::from_secs(360))
}
fn http_with_timeout(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build()
        .into()
}
fn router(body: V) -> R<ureq::Body> {
    let r = http()
        .post("https://openrouter.ai/api/v1/chat/completions")
        .header("Authorization", format!("Bearer {}", key()?))
        .send_json(body)?;
    if r.status().as_u16() != 200 {
        return Err("OpenRouter failed".into());
    }
    Ok(r.into_body())
}
fn dispatch(v: &V) -> R<V> {
    match v["op"].as_str().unwrap_or_default() {
        "codex_login" | "claude_login" => {
            let name = if v["op"] == "codex_login" { "Codex" } else { "Claude Code" };
            if !paired::signed_in(name) {
                let dir = tempfile::tempdir()?;
                let mut c = command(&binary(name)?);
                c.current_dir(dir.path());
                if name == "Codex" {
                    c.arg("login");
                } else {
                    c.args(["auth", "login", "--claudeai"]);
                }
                let _ = run(c, "", 180);
            }
            dispatch(&json!({"op":"status"}))
        }
        "agentPair" | "agentPoll" | "agentRun" | "agentDecline" | "agentLeave" => paired::exchange(v),
        "status" => Ok(
            json!({"models":models::discover(),"writing":writing::capabilities(),"cli_task_options":1,"router_task_options":1,"focus_options":1,"Codex":status("Codex").unwrap_or("Check Codex login"),"Claude Code":status("Claude Code").unwrap_or("Check Claude login"),"OpenRouter":status("OpenRouter").unwrap_or("Set OpenRouter key")}),
        ),
        "account" => Ok(account::dispatch(v)),
        "t3_check" => Ok(t3::check(v)),
        "t3_send" => Ok(t3::submit(v)),
        "connection_probe" => recover::probe(v),
        "control" => agents::ask(v, true),
        "master_advice" => agents::master::ask(v),
        "studio_form_check" => writing::form::check(v),
        "studio_form" => writing::form::draft(v),
        "studio_writing" => writing::draft(v),
        "" | "review" => agents::ask(v, false),
        _ => library::dispatch(v),
    }
}
fn router_secret(input: &str) -> Option<&str> {
    let key = input.trim();
    (input.len() <= 512 && key.starts_with("sk-or-") && key.len() >= 20 && key.bytes().all(|b| b.is_ascii_graphic()))
        .then_some(key)
}

#[test]
fn router_key_input_is_bounded_and_never_accepts_a_command_or_multiple_lines() {
    assert!(router_secret(" sk-or-v1-test-fixture-only ").is_some());
    for input in [
        "",
        "sk-or-",
        "other-provider-test-fixture",
        "sk-or-v1-test-fixture only",
        "sk-or-v1-test-fixture\nsecond",
        &format!("sk-or-{}", "x".repeat(507)),
    ] {
        assert!(router_secret(input).is_none());
    }
}

fn main() -> R<()> {
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("benchmark")) {
        return benchmark::run();
    }
    #[cfg(windows)]
    if let Some(real) = env::var_os("PRESSURE_REAL_APPDATA") {
        // Start a clean worker with the normal provider profile. The DAW keeps its own settings.
        let code = Command::new(env::current_exe()?)
            .args(env::args_os().skip(1))
            .env("APPDATA", real)
            .env_remove("PRESSURE_REAL_APPDATA")
            .status()?;
        if !code.success() {
            return Err("Worker failed".into());
        }
        return Ok(());
    }
    match env::args().nth(1).as_deref() {
        Some("soundcloud-setup") => soundcloud::setup(),
        Some("soundcloud-draft") => soundcloud::draft(),
        Some("copy-pack" | "copy-restore") => account::cloud::transfer(&env::args().skip(1).collect::<Vec<_>>()),
        Some("recover") => recover::run(),
        Some("sources") => rpc::serve(None),
        Some("session") => rpc::serve(Some(PathBuf::from(env::args_os().nth(2).ok_or("Missing scope")?))),
        // Private stdin only. No key in argv, project data, agent payloads or replies.
        Some("save-router-key") => {
            let mut input = String::new();
            io::stdin().take(513).read_to_string(&mut input)?;
            let secret = router_secret(&input).ok_or("Invalid OpenRouter key")?;
            entry()?.set_secret(secret.as_bytes()).map_err(|_| "Cannot save OpenRouter key")?;
            if entry()?.get_secret().map_err(|_| "Cannot read OpenRouter key")? != secret.as_bytes() {
                return Err("Could not verify the saved key".into());
            }
            println!("saved");
            Ok(())
        }
        Some("key") => {
            let k = rpassword::prompt_password("OpenRouter API key (hidden): ")?;
            if k.trim().is_empty() || !k.trim().bytes().all(|b| b.is_ascii_graphic()) {
                return Err("Invalid key".into());
            }
            entry()?
                .set_secret(k.trim().as_bytes())
                .map_err(|_| "Could not save OpenRouter key. Set OPENROUTER_API_KEY.")?;
            #[cfg(not(windows))]
            println!("Saved to the system credential store.");
            #[cfg(windows)]
            println!("Saved to Windows Credential Manager.");
            Ok(())
        }
        None => {
            let v: V = serde_json::from_reader(io::stdin().take(4_000_000))?;
            let result = dispatch(&v).unwrap_or_else(|e| {
                if v["op"] == "control" && e.to_string() == agents::NOT_ALLOWED {
                    return json!({"ok":false,"status":"failed","cause":"permission","actions":"","receipts":[],"message":"This task was not allowed. Nothing was sent to the agent or changed.","request_id":v["request_id"],"project":v["project"],"provider":v["provider"]});
                }
                if v["op"] == "control" {
                    return json!({"ok":false,"status":"failed","actions":"","receipts":[],"message":"Control interrupted. Inspect the project before repeating any edits.","request_id":v["request_id"],"project":v["project"],"provider":v["provider"]});
                }
                let msg = match v["op"].as_str() {
                    Some("studio_form_check") => "Invalid draft. Choose editable Suno, Lyria, video or sound JSON without actions, references or Max.",
                    Some("studio_form" | "studio_writing") => "No complete writing draft. Check the selected provider and usage before making another request.",
                    Some("master_advice") => "No verified mastering proposal. Check the measured context, agent login and native parameter ranges.",
                    Some("studio_lyria") if key().is_err() => "Set your OpenRouter key before generating.",
                    Some("studio_lyria") => "No verified audio. Check OpenRouter usage before retrying.",
                    Some(op) if op.starts_with("suno") || op == "studio_group" => {
                        "Suno request failed. Check sign-in, permissions and source IDs."
                    }
                    _ => "No verified reply. Check account access and MCP permissions.",
                };
                json!({"ok":false,"message":msg,"error":msg,"needs_login":e.to_string()=="login"})
            });
            println!("{result}");
            Ok(())
        }
        _ => Err("Use recover, sources, session or key".into()),
    }
}

#[cfg(test)]
mod checks;
