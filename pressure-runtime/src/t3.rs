// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Text-only handoff from a local editor action. No MCP route, automatic thread creation,
//! project serialization or retry. The destination thread owns its provider and permissions.
use super::*;

fn thread_id(input: &V) -> R<&str> {
    let id = input["thread"].as_str().ok_or("Missing thread")?;
    if !matches!(id.as_bytes().first(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9'))
        || id.len() > 256
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b":_-.".contains(&b))
    {
        return Err("Use a plain thread ID".into());
    }
    Ok(id)
}

fn request(input: &V) -> R<(&str, &str)> {
    let id = thread_id(input)?;
    let prompt = input["prompt"].as_str().ok_or("Missing prompt")?.trim();
    if input["confirmed"] != true || prompt.is_empty() || prompt.chars().count() > 4000 || prompt.contains('\0') {
        return Err("Review a prompt and a local thread ID".into());
    }
    Ok((id, prompt))
}

fn installed() -> Option<Command> {
    let home = platform::user_home()?;
    let path = home.join(if cfg!(windows) { ".t3/bin/t3.cmd" } else { ".t3/bin/t3" });
    if !path.is_file() {
        return None;
    }
    let mut cmd = command(&path);
    cmd.current_dir(home);
    Some(cmd)
}

/// With no --provider or --model, configure only reads the thread selection.
pub(super) fn check(input: &V) -> V {
    let Ok(id) = thread_id(input) else { return json!({"status":"invalid"}) };
    let Some(mut cmd) = installed() else { return json!({"status":"missing"}) };
    cmd.args(["thread", "configure", id, "--json"]);
    let output = run(cmd, "", 10).ok().and_then(|s| serde_json::from_str::<V>(&s).ok()).unwrap_or_default();
    let name = |key: &str| {
        output[key].as_str().filter(|x| !x.is_empty() && x.len() <= 128 && !x.chars().any(char::is_control))
    };
    match (name("instanceId"), name("model")) {
        (Some(provider), Some(model)) => json!({"status":"checked","provider":provider,"model":model}),
        _ => json!({"status":"unavailable"}),
    }
}

pub(super) fn submit(input: &V) -> V {
    let Ok((id, prompt)) = request(input) else {
        return json!({"ok":false,"status":"invalid"});
    };
    let Some(mut cmd) = installed() else { return json!({"ok":false,"status":"missing"}) };
    cmd.args(["thread", "send", id, "-"]);
    if run(cmd, prompt, 30).is_ok() {
        json!({"ok":true,"status":"sent"})
    } else {
        json!({"ok":false,"status":"unknown"})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_only_reviewed_text_and_plain_thread_ids() {
        let mut v = json!({"thread":"mcp:1234-abcd","prompt":"Draft a vertical video brief."});
        assert!(request(&v).is_err());
        v["confirmed"] = json!(true);
        assert_eq!(request(&v).unwrap(), ("mcp:1234-abcd", "Draft a vertical video brief."));
        for invalid in ["", "--help", "wrong thread", "id&other", "../other", "t3-thread://host/project"] {
            v["thread"] = json!(invalid);
            assert!(request(&v).is_err());
        }
    }
}
