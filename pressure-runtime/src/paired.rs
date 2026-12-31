// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

pub(super) fn claude_subscription(v: &V) -> bool {
    v["loggedIn"] == true && v["authMethod"] == "claude.ai"
}

fn chatgpt_subscription(output: &[u8]) -> bool {
    String::from_utf8_lossy(output).lines().any(|s| s.trim().eq_ignore_ascii_case("Logged in using ChatGPT"))
}

#[test]
fn api_credentials_do_not_qualify_as_subscription_sign_ins() {
    assert!(chatgpt_subscription(b"Logged in using ChatGPT\r\n"));
    assert!(!chatgpt_subscription(b"Logged in using an API key"));
    assert!(!chatgpt_subscription(b"Not logged in using ChatGPT"));
    assert!(claude_subscription(&json!({"loggedIn":true,"authMethod":"claude.ai"})));
    assert!(!claude_subscription(&json!({"loggedIn":true,"authMethod":"api_key"})));
    assert!(!claude_subscription(&json!({"loggedIn":false,"authMethod":"claude.ai"})));
}

pub(super) fn signed_in(name: &str) -> bool {
    if name == "Claude Code" {
        return status(name).is_ok();
    }
    if name != "Codex" {
        return false;
    }
    let Ok(path) = binary(name) else { return false };
    let Ok(dir) = tempfile::tempdir() else { return false };
    subscription_command(&path)
        .current_dir(dir.path())
        .args(["login", "status"])
        .stderr(Stdio::piped())
        .output()
        .is_ok_and(|out| out.status.success() && [&out.stdout, &out.stderr].iter().any(|s| chatgpt_subscription(s)))
}

fn post(body: V) -> R<V> {
    Ok(http_with_timeout(Duration::from_secs(12))
        .post("https://mobile.pressureone.app/v1/mobile")
        .header("Origin", "https://mobile.pressureone.app")
        .header("Content-Type", "application/json")
        .send_json(body)?
        .body_mut()
        .with_config()
        .limit(65536)
        .read_json::<V>()?)
}

pub(super) fn exchange(v: &V) -> R<V> {
    let op = &v["op"];
    if op == "agentPair" {
        let mut models = models::discover();
        for name in ["Codex", "Claude Code"] {
            if !signed_in(name) {
                models.as_object_mut().unwrap().remove(name);
            }
        }
        if models == json!({}) {
            return Err("Sign in first".into());
        }
        return post(json!({"action":op,"code":v["code"],"models":models}));
    }
    let ticket = &v["ticket"];
    let job = &v["job"];
    let id = &job["id"];
    if op != "agentRun" {
        return post(json!({"action":op,"ticket":ticket,"id":id}));
    }
    let name = job["provider"].as_str().ok_or("Missing agent")?;
    if !signed_in(name) {
        return post(json!({"action":"agentDecline","ticket":ticket,"id":id}));
    }
    let claimed = post(json!({"action":"agentClaim","ticket":ticket,"id":id}))?;
    if claimed["ok"] != true || claimed["job"] != *job {
        return Err("Request changed".into());
    }
    let result = agents::paired_text(name, job).ok();
    post(json!({"action":"agentComplete","ticket":ticket,"id":id,"result":result}))
}
