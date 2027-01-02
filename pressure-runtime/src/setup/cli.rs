// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use config::Profile;

pub(super) fn find(client: &str) -> R<PathBuf> {
    let result = binary(if client == "codex" { "Codex" } else { "Claude Code" });
    #[cfg(windows)]
    if result.is_err() {
        let mut dirs = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
        dirs.extend(platform::user_home().map(|p| p.join(".local/bin")));
        dirs.extend(env::var_os("APPDATA").map(|p| PathBuf::from(p).join("npm")));
        if let Some(p) = dirs.iter().map(|d| d.join(format!("{client}.ps1"))).find(|p| p.is_absolute() && p.is_file()) {
            return Ok(p);
        }
    }
    result
}

pub(crate) fn invoke(exe: &Path, args: &[&str], stage: Option<&Path>, secs: u64) -> R<(bool, String, String)> {
    let tmp = tempfile::tempdir()?;
    #[cfg(windows)]
    let mut cmd = if exe.extension().is_some_and(|s| s.eq_ignore_ascii_case("ps1")) {
        let shell = PathBuf::from(env::var_os("SystemRoot").ok_or("shell")?)
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let mut cmd = subscription_command(&shell);
        cmd.args(["-NoProfile", "-NonInteractive", "-File"]).arg(exe);
        cmd
    } else {
        subscription_command(exe)
    };
    #[cfg(not(windows))]
    let mut cmd = subscription_command(exe);
    if let Some(root) = stage {
        for var in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "CODEX_HOME",
            "CLAUDE_CONFIG_DIR",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
        ] {
            cmd.env(var, root);
        }
        // Codex can start OAuth during HTTP add. Defer login to the person's
        // normal profile and never request a token in a staging directory.
        cmd.env("HTTPS_PROXY", "http://127.0.0.1:0")
            .env("https_proxy", "http://127.0.0.1:0")
            .env_remove("NO_PROXY")
            .env_remove("no_proxy");
    }
    let mut child = cmd
        .current_dir(tmp.path())
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "command failed")?;
    let (tx, rx) = std::sync::mpsc::channel();
    let streams: [Box<dyn Read + Send>; 2] =
        [Box::new(child.stdout.take().ok_or("pipe")?), Box::new(child.stderr.take().ok_or("pipe")?)];
    for (index, pipe) in streams.into_iter().enumerate() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.take(1024 * 1024).read_to_end(&mut bytes);
            let _ = tx.send((index, String::from_utf8_lossy(&bytes).into_owned()));
        });
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(status) = child.try_wait()? {
            let mut output = [String::new(), String::new()];
            for _ in 0..2 {
                let (i, s) = rx
                    .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                    .map_err(|_| "timeout")?;
                output[i] = s;
            }
            let [stdout, stderr] = output;
            return Ok((status.success(), stdout, stderr));
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("timeout".into());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub(super) fn login(client: &str, exe: &Path) -> R<bool> {
    if client == "claude" {
        paired::claude_signed_in(invoke(exe, &["auth", "status", "--json"], None, 15))
    } else {
        paired::chatgpt_subscription(invoke(exe, &["login", "status"], None, 15))
    }
}

pub(super) struct Server<'a> {
    pub client: &'a str,
    pub name: &'a str,
    pub target: &'a str,
    pub args: &'a [&'a str],
}
impl Server<'_> {
    pub fn matches(&self, v: &V) -> bool {
        let mut v = v.clone();
        let Some(fields) = v.as_object_mut() else { return false };
        if self.args.is_empty() {
            if fields.remove("type").is_some_and(|t| t != "http" && t != "streamable-http")
                || fields.remove("url") != Some(json!(self.target))
            {
                return false;
            }
            if fields.get("headers") == Some(&json!({})) {
                fields.remove("headers");
            }
        } else {
            if fields.remove("type").is_some_and(|t| t != "stdio")
                || fields.remove("command") != Some(json!(self.target))
                || fields.remove("args") != Some(json!(self.args))
            {
                return false;
            }
            if fields.get("env") == Some(&json!({})) {
                fields.remove("env");
            }
        }
        if self.client == "codex" {
            if fields.get("enabled") == Some(&V::Bool(true)) {
                fields.remove("enabled");
            }
            for name in ["startup_timeout_sec", "tool_timeout_sec"] {
                if fields.get(name).and_then(V::as_u64).is_some() {
                    fields.remove(name);
                }
            }
        }
        fields.is_empty()
    }
    pub fn stage(&self, exe: &Path, remove: Option<&str>) -> R<String> {
        let tmp = tempfile::tempdir()?;
        let claude = self.client == "claude";
        let file = tmp.path().join(if claude { ".claude.json" } else { "config.toml" });
        let mut args = vec!["mcp", if remove.is_some() { "remove" } else { "add" }];
        if claude {
            args.extend(["--scope", "user"])
        }
        if let Some(raw) = remove {
            fs::write(&file, if claude { format!(r#"{{"mcpServers":{{{raw}}}}}"#) } else { raw.to_owned() })?;
            args.push(self.name)
        } else if self.args.is_empty() {
            if claude {
                args.extend(["--transport", "http", self.name, self.target])
            } else {
                args.extend([self.name, "--url", self.target])
            }
        } else {
            args.extend([self.name, "--", self.target]);
            args.extend(self.args);
        }
        if !invoke(exe, &args, Some(tmp.path()), 25)?.0 {
            return Err("command failed".into());
        }
        let text = config::read(&file)?.unwrap_or_else(|| if claude { "{}".into() } else { String::new() });
        let result = Profile::parse(self.client, &text, self.name)?;
        if remove.is_some() && result.value.is_none() {
            return Ok(String::new());
        }
        if remove.is_none() && result.value.as_ref().is_some_and(|v| self.matches(v)) {
            return Ok(result.raw()?.to_owned());
        }
        Err("unexpected registration".into())
    }
}

// Check only exact user registrations. Never log in or return account details.
pub(super) fn auth(server: &Server, exe: &Path) -> R<Option<bool>> {
    if server.name == "suno" {
        let mut cmd = subscription_command(&env::current_exe()?);
        let tmp = tempfile::tempdir()?;
        cmd.current_dir(tmp.path());
        let reply: V = serde_json::from_str(&crate::run(cmd, r#"{"op":"suno_status"}"#, 15)?)?;
        return Ok(if reply["ok"] == true {
            Some(true)
        } else if reply["needs_login"] == true || reply["code"] == "sign_in_required" {
            Some(false)
        } else if let Some(reason @ ("access_denied" | "quota_exhausted")) = reply["code"].as_str() {
            // Suno answered. Another sign-in would not change either of these.
            return Err(reason.into());
        } else {
            None
        });
    }
    if server.client == "codex" {
        let (ok, out, _) = invoke(exe, &["mcp", "list", "--json"], None, 12)?;
        if !ok {
            return Ok(None);
        }
        let servers: Vec<V> = serde_json::from_str(&out)?;
        let Some(row) = servers
            .iter()
            .find(|r| r["name"] == server.name && r["enabled"] == true && r["transport"]["url"] == server.target)
        else {
            return Ok(None);
        };
        return Ok(match row["auth_status"].as_str() {
            Some("oauth" | "o_auth" | "bearer_token" | "bearerToken") => Some(true),
            Some("not_logged_in" | "notLoggedIn") => Some(false),
            _ => None,
        });
    }
    let (ok, out, _) = invoke(exe, &["mcp", "get", server.name], None, 12)?;
    let status = out.lines().find_map(|s| s.trim().strip_prefix("Status:")).unwrap_or_default().trim();
    Ok(if ok && matches!(status, "Connected" | "✓ Connected" | "✔ Connected") {
        Some(true)
    } else if status.ends_with("Needs authentication") || status.ends_with("Needs auth") {
        Some(false)
    } else {
        None
    })
}
