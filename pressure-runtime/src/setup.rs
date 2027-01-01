// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared first-run engine. No editor attachment or inference.
use super::*;
use cli::Server;
use config::Profile;
use sha2::{Digest, Sha256};
pub(crate) mod cli;
mod config;
pub(crate) mod keys;
pub(super) mod mcp;
#[cfg(test)]
mod tests;

fn digest(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
fn step(id: &str, state: &str, detail: &str) -> V {
    let title = match id {
        "app.files" => "Pressure One files",
        "app.audio" => "Audio output",
        "app.agent_access" => "Editor agent access",
        "openrouter.key" => "OpenRouter app key",
        "cloud.account" => "Cloud account",
        "stems.model" => "HTDemucs 4",
        "claude.pressure_live" | "codex.pressure_live" => "pressure_live edits the open project",
        "claude.pressure" | "codex.pressure" => "pressure finds songs and sounds",
        "clients.cli" => "Agent clients",
        "claude.cli" => "Claude Code",
        "codex.cli" => "Codex",
        _ => id,
    };
    json!({"id":id,"title":title,"state":state,"detail":detail,"action":{"kind":"none","value":""}})
}
fn action(mut v: V, kind: &str, value: &str) -> V {
    v["action"] = json!({"kind":kind,"value":value});
    v
}
fn failed(id: &str, error: Box<dyn std::error::Error>) -> V {
    let detail = match error.to_string().as_str() {
        "link probe" => {
            return step(
                id,
                "needs_person",
                "Windows could not check the configuration link permissions. Check access and try again.",
            );
        }
        "link owner" => {
            return step(
                id,
                "needs_person",
                "Cannot verify a safe, user-owned configuration link target. Review ownership and permissions.",
            );
        }
        "link type" => return step(id, "needs_person", "The configuration link must point to a regular file."),
        "broken link" => {
            return step(id, "needs_person", "The configuration link is broken or inaccessible. Repair it first.");
        }
        "timeout" | "Provider timeout" => "The client command timed out.",
        "readonly" | "read only" => "Configuration is read-only. Check file permissions.",
        "changed" | "concurrent change" | "verify" => {
            "Configuration changed while setup was running. Check again before retrying."
        }
        "command failed" | "unexpected registration" | "bad entry" => {
            "The client command failed or did not produce the expected entry."
        }
        "malformed" => "Malformed client configuration. Correct it before running setup.",
        "record" => "Malformed ownership record. Review setup history before making changes.",
        "busy" => "Another setup operation is running. Wait for it to finish.",
        "unsafe profile" => "Cannot safely read this configuration. Check the file type, size and permissions.",
        "installer" => "The stem installer failed or the model did not verify.",
        _ if error.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied) => {
            "Configuration access denied. Check permissions."
        }
        _ => "Cannot read or update setup files. Check the profile and available space.",
    };
    step(id, "failed", detail)
}
struct Options<'a> {
    verb: &'a str,
    explicit: bool,
    clients: Vec<&'a str>,
    extras: Vec<&'a str>,
    yes: bool,
}
impl<'a> Options<'a> {
    fn parse(args: &'a [String]) -> Option<Self> {
        let mut args = args.iter().map(String::as_str);
        let verb = args.next()?;
        if !matches!(verb, "check" | "plan" | "apply" | "undo") {
            return None;
        }
        let mut o = Self { verb, explicit: false, clients: vec!["claude", "codex"], extras: vec![], yes: false };
        let mut seen = std::collections::HashSet::new();
        while let Some(arg) = args.next() {
            if !seen.insert(arg) {
                return None;
            }
            match arg {
                "--json" => (),
                "--yes" if verb == "apply" => o.yes = true,
                "--clients" | "--with"
                    if matches!(verb, "apply" | "plan") || (verb == "check" && arg == "--clients") =>
                {
                    let choices: Vec<_> = args.next()?.split(',').collect();
                    if arg == "--clients" && choices.iter().all(|x| matches!(*x, "claude" | "codex")) {
                        o.explicit = true;
                        o.clients = choices
                    } else if arg == "--with"
                        && choices.iter().all(|x| matches!(*x, "suno" | "openrouter-mcp" | "stems"))
                    {
                        o.extras = choices
                    } else {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        if o.extras.contains(&"suno") && !o.clients.contains(&"codex") {
            return None;
        }
        Some(o)
    }
    fn undo(&self) -> bool {
        self.verb == "undo"
    }
    fn write(&self) -> bool {
        self.yes || self.undo()
    }
    fn selected(&self, extra: &str) -> bool {
        self.verb == "check" || self.undo() || self.extras.contains(&extra)
    }
}

struct Records {
    file: PathBuf,
    original: Option<String>,
    data: V,
    _lock: Option<fs::File>,
}
impl Records {
    fn open(write: bool) -> R<Self> {
        let root = platform::user_home().ok_or("home")?.join(".pressure-one");
        let lock = if write {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.recursive(true).create(&root)?;
            if root.is_symlink() {
                return Err("unsafe record".into());
            }
            let f = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(root.join("setup.lock"))?;
            f.try_lock().map_err(|_| "busy")?;
            Some(f)
        } else {
            None
        };
        let file = root.join("setup.json");
        let original = config::read(&file)?;
        let data: V = serde_json::from_str(original.as_deref().unwrap_or("{}")).map_err(|_| "record")?;
        if !data.is_object() {
            return Err("record".into());
        }
        Ok(Self { file, original, data, _lock: lock })
    }
    fn persist(&mut self) -> R<()> {
        let new = self.data.to_string();
        if self.original.as_ref() != Some(&new) {
            config::save(&self.file, self.original.as_deref(), &new)?;
            self.original = Some(new)
        }
        Ok(())
    }
}

/// The Connect button is consent for the Suno entry only, never the editor or other providers.
pub(super) fn connect_suno(exe: &Path) -> Result<(), &'static str> {
    let server = Server { client: "codex", name: "suno", target: "https://api.suno.com/mcp", args: &[] };
    let options = Options { verb: "apply", explicit: true, clients: vec!["codex"], extras: vec!["suno"], yes: true };
    let entry = {
        let mut records = Records::open(true).map_err(|_| "setup")?;
        registration(&options, &mut records, &server, Some(exe), "codex.suno").map_err(|_| "setup")?
    };
    match entry["state"].as_str() {
        Some("changed") => return Err("changed"),
        Some("needs_person" | "ready") => (),
        _ => return Err("setup"),
    }
    // Do not hold the setup lock during interactive OAuth or forward CLI output.
    match cli::invoke(exe, &["mcp", "login", "suno"], None, 150) {
        Ok((true, _, _)) => Ok(()),
        Err(e) if e.to_string() == "timeout" => Err("timeout"),
        _ => Err("login"),
    }
}

fn registration(o: &Options, records: &mut Records, server: &Server, exe: Option<&Path>, id: &str) -> R<V> {
    let path = config::path(server.client)?;
    let profile = digest(path.to_str().ok_or("profile")?);
    let key = format!("{profile}.{id}");
    let original = config::read(&path)?;
    let text = original.as_deref().unwrap_or(if server.client == "claude" { "{}" } else { "" });
    let p = Profile::parse(server.client, text, server.name).map_err(|_| "malformed")?;
    let record = records.data[&key].clone();
    let owned = p.raw().is_ok_and(|raw| {
        record["hash"] == digest(raw) && (record["pending"].is_null() || record["pending"] == digest(text))
    });
    let same = p.value.as_ref().is_some_and(|v| server.matches(v));
    let remote = server.args.is_empty();
    let ready = || {
        if !remote {
            return step(id, "ready", "Registered at user scope.");
        }
        let command = format!("{} mcp login {}", server.client, server.name);
        if o.verb == "check" {
            let result = exe.ok_or_else(|| "missing client".into()).and_then(|path| cli::auth(server, path));
            match result {
                Ok(Some(true)) => {
                    return step(
                        id,
                        "ready",
                        if server.client == "claude" {
                            "Claude reports the server is connected."
                        } else {
                            "The client reports a signed-in connection."
                        },
                    );
                }
                Ok(Some(false)) => {
                    return action(step(id, "needs_person", "Sign in through your browser."), "command", &command);
                }
                Err(ref e) if id == "codex.suno" && e.to_string() == "quota_exhausted" => {
                    return step(id, "ready", "Signed in. The Suno usage limit is reached for now.");
                }
                Err(ref e) if id == "codex.suno" && e.to_string() == "access_denied" => {
                    let mut v = step(
                        id,
                        "needs_person",
                        "Suno answered without account access. Check its permissions in Codex.",
                    );
                    v["optional"] = json!(true);
                    v["code"] = json!("access_denied");
                    return v;
                }
                _ => {
                    let timed =
                        result.err().is_some_and(|e| matches!(e.to_string().as_str(), "timeout" | "Provider timeout"));
                    if id == "codex.suno" {
                        // A refused sign-in can look like this too, so name both ways on.
                        let mut v = action(
                            step(
                                id,
                                "needs_person",
                                if timed {
                                    "Suno took too long to reply. Check your connection and try again."
                                } else {
                                    "Could not reach Suno. Check your connection. If you are online, sign in again."
                                },
                            ),
                            "command",
                            &command,
                        );
                        v["optional"] = json!(true);
                        v["indeterminate"] = json!(true);
                        return v;
                    }
                    let mut v = action(
                        step(
                            id,
                            "needs_person",
                            if timed {
                                "Sign-in check timed out. Verify in the client."
                            } else {
                                "The client could not confirm sign-in. Verify in the client."
                            },
                        ),
                        "command",
                        &command,
                    );
                    v["optional"] = json!(true);
                    return v;
                }
            }
        }
        action(step(id, "needs_person", "Sign in if needed, then run setup check."), "command", &command)
    };
    if o.undo() {
        if record.is_null() {
            return Ok(step(id, "skipped", "No setup record."));
        }
        if p.value.is_some() {
            if !owned {
                return Ok(step(id, "changed", "Entry edited since setup. Left unchanged."));
            }
            // The CLI normally verifies removal on an isolated copy. If it has
            // been uninstalled, the same strict parser, recorded hash, verified
            // post-image and compare-before-write guards still apply.
            if let Some(path) = exe {
                server.stage(path, Some(p.raw()?))?;
            }
            if config::path(server.client)? != path {
                return Err("changed".into());
            }
            let next = p.remove(records.data[&profile]["container"] == true, record["newline"] == true)?;
            if Profile::parse(server.client, &next, server.name)?.value.is_some() {
                return Err("undo".into());
            }
            if records.data[&profile]["absent"] == true && next == if server.client == "claude" { "{}" } else { "" } {
                if config::read(&path)? != original || fs::metadata(&path)?.permissions().readonly() {
                    return Err("changed".into());
                }
                fs::remove_file(&path)?;
            } else {
                config::save(&path, original.as_deref(), &next)?
            }
        }
        records.data.as_object_mut().unwrap().remove(&key);
        if !records.data.as_object().unwrap().keys().any(|k| k.starts_with(&format!("{profile}."))) {
            records.data.as_object_mut().unwrap().remove(&profile);
        }
        records.persist()?;
        return Ok(step(id, "ready", "Setup registration removed or already absent."));
    }
    if same {
        if o.write() && owned && !record["pending"].is_null() {
            records.data[&key]["pending"] = V::Null;
            records.persist()?;
        }
        return Ok(ready());
    }
    if p.value.is_some() {
        if owned && !remote {
            return Ok(action(
                step(id, "changed", "Pressure One moved. Review setup undo, then apply from the new installation."),
                "command",
                "pressure-runtime setup undo",
            ));
        }
        return Ok(step(id, "changed", "Another entry uses this name. Left unchanged."));
    }
    if o.verb == "check" && !record.is_null() {
        return Ok(step(
            id,
            "missing",
            "A setup entry disappeared. Close the client, apply setup again, then restart the client.",
        ));
    }
    if !remote && !Path::new(server.target).is_file() {
        return Ok(step(id, "missing", "Install the complete Pressure One package first."));
    }
    if fs::metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
        return Err("readonly".into());
    }
    if !o.write() {
        return Ok(step(id, "missing", "Setup can add this user registration."));
    }
    let raw = server.stage(exe.ok_or("missing client")?, None)?;
    if config::path(server.client)? != path {
        return Err("changed".into());
    }
    let next = p.insert(&raw)?;
    let parsed = Profile::parse(server.client, &next, server.name)?;
    if !parsed.value.as_ref().is_some_and(|v| server.matches(v)) || parsed.raw()? != raw {
        return Err("bad entry".into());
    }
    // Write intent first. After an interruption only an exact post-image can
    // establish ownership. Never persist command lines, paths or credentials.
    if records.data[&profile].is_null() {
        records.data[&profile] = json!({"absent":original.is_none(),"container":!p.has_container()})
    }
    records.data[&key] =
        json!({"hash":digest(&raw),"pending":digest(&next),"newline":!text.is_empty()&&!text.ends_with('\n')});
    records.persist()?;
    config::save(&path, original.as_deref(), &next)?;
    if config::read(&path)?.as_ref() != Some(&next) {
        return Err("verify".into());
    }
    records.data[&key]["pending"] = V::Null;
    records.persist()?;
    Ok(ready())
}

fn settings() -> R<PathBuf> {
    let home = platform::user_home().ok_or("home")?;
    let root = if cfg!(windows) {
        PathBuf::from(env::var_os("APPDATA").ok_or("profile")?)
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"))
    };
    const LEGACY: &str = "Loopwerk"; // rename_suhina: keep
    const LEGACY_UNIX: &str = "loopwerk"; // rename_suhina: keep
    let (name, old) =
        if cfg!(windows) || cfg!(target_os = "macos") { ("Suhina", LEGACY) } else { ("suhina", LEGACY_UNIX) };
    Ok(if !root.join(name).exists() && root.join(old).exists() { root.join(old) } else { root.join(name) })
}
fn stems(o: &Options, cli: &Path) -> R<V> {
    let folder = settings()?.join("models/htdemucs-4");
    let installed = || -> R<bool> {
        let mut f = fs::File::open(folder.join("htdemucs_fp16weights.onnx"))?;
        if f.metadata()?.len() != 165612636 || !folder.join("manifest.json").is_file() {
            return Ok(false);
        }
        let mut h = Sha256::new();
        io::copy(&mut f, &mut h)?;
        Ok(format!("{:x}", h.finalize()) == "d05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a")
    };
    let state = if installed().unwrap_or(false) {
        "ready"
    } else if o.yes {
        if cli::invoke(cli, &["--install-stems", "--accept-terms"], None, 900)?.0 && installed()? {
            "ready"
        } else {
            return Err("installer".into());
        }
    } else {
        "missing"
    };
    let terms = "The author provides these weights only for scientific purposes, not under the MIT license. https://github.com/facebookresearch/demucs/issues/327";
    let mut v = step("stems.model", state, &format!("HTDemucs 4, 166 MB from Hugging Face. {terms}"));
    v["size_bytes"] = json!(165612636);
    v["terms"] = json!(terms);
    Ok(v)
}
fn inspect(o: &Options, worker: &Path) -> R<Vec<V>> {
    let mut records = Records::open(o.write())?;
    let cli = sibling_cli(worker);
    let mut steps = vec![];
    if !o.undo() {
        steps.push(if cli.is_file() {
            step("app.files", "ready", "Runtime and sibling CLI found.")
        } else {
            step("app.files", "missing", "Install the complete package beside this runtime.")
        });
        steps.push(action(
            step("app.audio", "skipped", "Play the demo to verify your output device."),
            "in_app",
            "Audio settings",
        ));
        let root = settings()?;
        let data = if cfg!(windows) {
            root.join("data")
        } else if cfg!(target_os = "macos") {
            root
        } else {
            env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or(platform::user_home().ok_or("home")?.join(".local/share"))
                .join("suhina")
        };
        let dir = env::var_os("SUHINA_DATA")
            .map(PathBuf::from)
            .or_else(|| {
                fs::read_to_string(data.join("data-location.txt"))
                    .ok()
                    .map(|s| PathBuf::from(s.trim()))
                    .filter(|p| p.is_absolute())
            })
            .unwrap_or(data);
        let access = fs::read_to_string(dir.join("settings.txt"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('='))
            .rfind(|(k, _)| k.trim() == "agents")
            .is_some_and(|(_, v)| v.trim() == "on");
        steps.push(if access {
            step("app.agent_access", "ready", "Enabled in saved settings. Approve each connection in the editor.")
        } else {
            action(
                step("app.agent_access", "needs_person", "Enable AI agents in Settings to allow connections."),
                "in_app",
                "Settings > AI agents",
            )
        });
    }
    let auto = o.verb == "check" && !o.explicit;
    let none = auto && ["claude", "codex"].iter().all(|c| cli::find(c).is_err());
    if none {
        steps.push(step("clients.cli","missing","Install Claude Code from https://code.claude.com/docs/en/setup or Codex from https://developers.openai.com/codex/cli/ to use agents."));
    }
    let mut visited = std::collections::HashSet::new();
    for client in ["claude", "codex"] {
        if none || !o.clients.contains(&client) {
            continue;
        }
        let id = format!("{client}.cli");
        let exe = cli::find(client);
        if auto && exe.is_err() {
            let mut missing = step(&id, "missing", "Optional client not installed.");
            missing["optional"] = json!(true);
            steps.push(missing);
            continue;
        }
        let profile = match config::path(client) {
            Ok(path) => path,
            Err(e) => {
                steps.push(failed(&id, e));
                continue;
            }
        };
        let prefix = format!("{}.", digest(profile.to_str().ok_or("profile")?));
        if o.undo() && !records.data.as_object().unwrap().keys().any(|k| k.starts_with(&prefix)) {
            continue;
        }
        let mut blocked = false;
        // Undo checks each recorded server separately, including when the
        // client has been removed. No login is needed to verify saved bytes.
        if !o.undo() {
            let valid = config::read(&profile).and_then(|s| {
                Profile::parse(client, s.as_deref().unwrap_or(if client == "claude" { "{}" } else { "" }), "pressure")
                    .map(|_| ())
                    .map_err(|_| "malformed".into())
            });
            if let Err(e) = valid {
                steps.push(failed(&id, e));
                continue;
            }
            let login = match &exe {
                Err(_) => step(&id, "missing", "Install this client to register servers."),
                Ok(_) if client == "claude" && !profile.exists() => action(
                    step(&id, "needs_person", "Open Claude Code and sign in first."),
                    "command",
                    "claude auth login --claudeai",
                ),
                Ok(path) => match cli::login(client, path) {
                    Ok(true) => step(&id, "ready", "Subscription sign-in found."),
                    Ok(false) => action(
                        step(&id, "needs_person", "Sign in with your subscription."),
                        "command",
                        if client == "claude" { "claude auth login --claudeai" } else { "codex login" },
                    ),
                    Err(e) => failed(&id, e),
                },
            };
            blocked = login["state"] == "failed";
            steps.push(login);
        }
        let mut servers = [
            ("pressure_live", cli.to_str().ok_or("path")?, &["mcp", "--attach"][..], ""),
            ("pressure", worker.to_str().ok_or("path")?, &["sources"][..], ""),
            ("suno", "https://api.suno.com/mcp", &[][..], "suno"),
            ("openrouter", "https://mcp.openrouter.ai/mcp", &[][..], "openrouter-mcp"),
        ];
        if o.undo() {
            servers.reverse();
        }
        for (name, target, args, extra) in servers {
            if name == "suno" && client == "claude" || !extra.is_empty() && !o.selected(extra) {
                continue;
            }
            let id = format!("{client}.{}", if name == "openrouter" { "openrouter_mcp" } else { name });
            let server = Server { client, name, target, args };
            if o.undo() {
                let key = format!("{prefix}{id}");
                if records.data[&key].is_null() {
                    steps.push(step(&id, "skipped", "No setup record."));
                    continue;
                }
                visited.insert(key);
            } else if blocked || exe.is_err() {
                steps.push(step(&id, "skipped", "Check this client first."));
                continue;
            }
            let result = registration(o, &mut records, &server, exe.as_deref().ok(), &id);
            steps.push(result.unwrap_or_else(|e| {
                let mut problem = failed(&id, e);
                if o.undo() {
                    problem["state"] = json!("failed");
                    problem["reason"] = json!(if exe.is_err() { "client_missing" } else { "owned_skipped" });
                }
                problem
            }));
        }
    }
    if o.undo() {
        // The ledger can also cover a different CODEX_HOME / CLAUDE_CONFIG_DIR.
        // Never guess its path or expose it, and never claim it was cleaned.
        if records
            .data
            .as_object()
            .is_some_and(|entries| entries.keys().any(|key| key.contains('.') && !visited.contains(key)))
        {
            let mut problem = step(
                "app.profiles",
                "failed",
                "Setup entries remain in another or unavailable profile. Retry with the original client profile.",
            );
            problem["reason"] = json!("owned_skipped");
            steps.push(problem);
        }
        for s in &mut steps {
            if s["state"] == "needs_person" {
                s["state"] = json!("failed");
                s["reason"] = json!("owned_skipped");
            }
        }
    }
    if o.verb == "check" {
        steps.push(if keys::local().is_ok() {
            step("openrouter.key", "ready", "Key present. Run key status to verify limits.")
        } else {
            action(
                step(
                    "openrouter.key",
                    "missing",
                    "Optional. Use a separate key with a small monthly limit and expiry.",
                ),
                "command",
                "pressure-runtime key",
            )
        });
        let saved = keyring::Entry::new("Pressure One", "desktop-account")
            .and_then(|e| e.get_secret())
            .map(zeroize::Zeroizing::new)
            .is_ok_and(|v| !v.is_empty());
        steps.push(if saved {
            step("cloud.account", "ready", "Local session present. Online validity unchecked.")
        } else {
            action(step("cloud.account", "needs_person", "Optional. Sign in for cloud copies."), "in_app", "Cloud")
        });
    }
    if !o.undo() && o.selected("stems") {
        steps.push(stems(o, &cli).unwrap_or_else(|e| failed("stems.model", e)))
    }
    if o.verb == "check" {
        for s in &mut steps {
            if matches!(s["id"].as_str(), Some("openrouter.key" | "cloud.account" | "stems.model"))
                || matches!(s["id"].as_str(), Some("codex.suno" | "codex.openrouter_mcp" | "claude.openrouter_mcp"))
                    && s["state"] == "missing"
            {
                s["optional"] = json!(true)
            }
        }
    }
    if !o.undo() {
        let registered = |client: &str| {
            ["pressure_live", "pressure"]
                .iter()
                .all(|name| steps.iter().any(|s| s["id"] == format!("{client}.{name}") && s["state"] == "ready"))
        };
        let clients: Vec<_> = o.clients.iter().copied().filter(|c| registered(c)).collect();
        for s in &mut steps {
            let id = s["id"].as_str().unwrap_or_default();
            if s["state"] == "needs_person"
                && s["optional"] != true
                && ((!clients.is_empty() && id == "app.agent_access") || clients.iter().any(|c| id.starts_with(*c)))
            {
                s["detail"] =
                    json!(format!("Registered. One step left for you: {}", s["detail"].as_str().unwrap_or_default()));
            }
        }
    }
    Ok(steps)
}

fn report(args: &[String]) -> (i32, V) {
    let options = Options::parse(args);
    let steps = match &options {
        Some(o) => env::current_exe()
            .map_err(Into::into)
            .and_then(|p| inspect(o, &p))
            .unwrap_or_else(|e| vec![failed("app.files", e)]),
        None => vec![step(
            "app.files",
            "failed",
            "Use setup check, plan, apply --yes or undo. Check client and option names.",
        )],
    };
    let code = if options.as_ref().is_some_and(|o| o.verb == "apply" && !o.yes) {
        2
    } else if steps.iter().any(|s| s["optional"] != true && s["state"] == "failed") {
        1
    } else if steps.iter().any(|s| s["optional"] != true && !matches!(s["state"].as_str(), Some("ready" | "skipped"))) {
        2
    } else {
        0
    };
    (
        code,
        json!({"schema":1,"ok":code==0,"version":env!("CARGO_PKG_VERSION"),"platform":env::consts::OS,"steps":steps}),
    )
}

pub(super) fn run(args: &[String]) -> i32 {
    let (code, result) = report(args);
    if args.iter().any(|s| s == "--json") {
        println!("{result}");
    } else {
        let options = Options::parse(args);
        for s in result["steps"].as_array().into_iter().flatten() {
            println!(
                "{} [{}{}] {} {}",
                s["title"].as_str().unwrap_or_default(),
                s["state"].as_str().unwrap_or_default(),
                if s["optional"] == true { ", optional" } else { "" },
                s["detail"].as_str().unwrap_or_default(),
                s["action"]["value"].as_str().unwrap_or_default()
            );
        }
        if options.as_ref().is_some_and(|o| o.verb == "apply" && !o.yes) {
            println!("Review this plan and add --yes to apply.")
        }
    }
    code
}
