// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! A dedicated, short-lived setup server. Project agents and sources never inherit it.
use super::*;

pub(crate) fn tools() -> V {
    json!([{"name":"pressure_setup","description":"Check or plan first. Apply, undo, install and sign-in require explicit approval. Browser consent and key entry belong to the person. Never pass credentials.",
      "inputSchema":{"type":"object","additionalProperties":false,"required":["action"],
      "properties":{"action":{"type":"string","enum":["check","plan","apply","undo","connect_suno","install","sign_in"]},
        "client":{"type":"string","enum":["codex","claude","t3"]},
        "suno":{"type":"boolean"},"openrouter":{"type":"boolean"},"confirmed":{"type":"boolean"}}}}])
}

pub(crate) fn call(name: &str, a: &V) -> R<V> {
    let fields = a.as_object().ok_or("arguments")?;
    let verb = a["action"].as_str().ok_or("action")?;
    if name != "pressure_setup"
        || fields.iter().any(|(k, v)| match k.as_str() {
            "action" => false,
            "confirmed" => !v.is_boolean(),
            "client" => !matches!(v.as_str(), Some("claude" | "codex" | "t3")),
            "suno" | "openrouter" => !v.is_boolean() || !matches!(verb, "plan" | "apply"),
            _ => true,
        })
    {
        return Err("arguments".into());
    }
    if !matches!(verb, "check" | "plan") && a["confirmed"] != true {
        return Err("approval".into());
    }
    let client = a["client"].as_str();
    if verb == "install" {
        return Ok(install(client.ok_or("client")?));
    }
    if verb == "connect_suno" && client.is_none() {
        let v = library::dispatch(&json!({"op":"suno_login"}))?;
        return Ok(if v["ok"] == true {
            json!({"ok":true,"state":"ready"})
        } else {
            json!({"ok":false,"code":v["code"],"message":v["message"]})
        });
    }
    if verb == "sign_in" {
        let op = match client {
            Some("claude") => "claude_login",
            Some("codex") => "codex_login",
            _ => return Err("client".into()),
        };
        crate::dispatch(&json!({"op":op}))?;
        return Ok(report(&["check".into(), "--clients".into(), client.ok_or("client")?.into()]).1);
    }
    if !matches!(verb, "check" | "plan" | "apply" | "undo")
        || client == Some("t3")
        || (verb == "undo" && client.is_some())
    {
        return Err("arguments".into());
    }
    let mut args = vec![verb.to_owned()];
    if let Some(c) = client {
        args.extend(["--clients".into(), c.into()]);
    }
    if verb == "apply" {
        args.push("--yes".into());
    }
    let mut extras = vec![];
    if a["suno"] == true {
        extras.push("suno");
    }
    if a["openrouter"] == true {
        extras.push("openrouter-mcp");
    }
    if !extras.is_empty() {
        args.extend(["--with".into(), extras.join(",")]);
    }
    Options::parse(&args).ok_or("arguments")?;
    Ok(report(&args).1)
}

pub(crate) fn install(client: &str) -> V {
    let mut reply = install_client(client);
    reply["schema"] = json!(1);
    reply
}

#[cfg(windows)]
fn install_windows(client: &str) -> V {
    let Some(package) = platform::winget_package(client) else {
        return json!({"ok":false,"message":"Choose Codex or Claude Code."});
    };
    let verify = |path: &Path| match cli::invoke(path, &["--version"], None, 8) {
        Ok((true, out, _)) if !out.trim().is_empty() => {
            json!({"ok":true,"message":"Client available. Check the connection."})
        }
        _ => {
            json!({"ok":false,"message":"The client did not pass its version check. Use Get it to repair the installation."})
        }
    };
    if let Ok(path) = cli::find(client) {
        return verify(&path);
    }
    let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()) else {
        return json!({"ok":false,"message":"WinGet is unavailable. Choose Get it to download the app."});
    };
    // Resolve the App Installer alias directly. Never search the project or PATH.
    // Do not accept agreements, upgrade an existing install or request machine scope.
    let winget = local.join("Microsoft/WindowsApps/winget.exe");
    let args = [
        "install",
        "--id",
        package,
        "--exact",
        "--source",
        "winget",
        "--scope",
        "user",
        "--no-upgrade",
        "--disable-interactivity",
        "--silent",
    ];
    match cli::invoke(&winget, &args, None, 300) {
        Ok((true, _, _)) => match cli::find(client) {
            Ok(path) => verify(&path),
            Err(_) => json!({"ok":false,"message":"WinGet finished. Reopen Pressure One to find the new app."}),
        },
        _ => {
            json!({"ok":false,"message":"WinGet could not finish. Choose Get it to download the app, then check connections again."})
        }
    }
}

fn install_client(client: &str) -> V {
    let package = match client {
        "codex" => "codex",
        "claude" => "claude-code",
        "t3" => "t3-code",
        _ => return json!({"ok":false,"message":"Unknown app."}),
    };
    #[cfg(windows)]
    if client != "t3" {
        return install_windows(client);
    }
    if !cfg!(target_os = "macos") {
        return json!({"ok":false,"message":"Use the download link for this system."});
    }
    if (client != "t3" && cli::find(client).is_ok())
        || (client == "t3" && Path::new("/Applications/T3 Code.app").is_dir())
    {
        return json!({"ok":true,"message":"Already installed. Check the connection."});
    }
    let Some(brew) = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"].into_iter().map(Path::new).find(|p| p.is_file())
    else {
        return json!({"ok":false,"message":"Homebrew is unavailable. Use the download link, then check again."});
    };
    match cli::invoke(brew, &["install", "--cask", package], None, 300) {
        Ok((true, _, _)) if client == "t3" || cli::find(client).is_ok() => {
            json!({"ok":true,"message":"Installation finished. Check the connection."})
        }
        _ => {
            json!({"ok":false,"message":"Could not confirm installation. Check the download and macOS permissions, then check again."})
        }
    }
}
