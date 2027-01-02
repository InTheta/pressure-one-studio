// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

pub(super) fn claude_subscription(v: &V) -> bool {
    v["loggedIn"] == true && v["authMethod"] == "claude.ai"
}

pub(crate) fn chatgpt_subscription(probe: R<(bool, String, String)>) -> R<bool> {
    let (ok, out, err) = probe?;
    Ok(ok && out.lines().chain(err.lines()).any(|line| line.trim().eq_ignore_ascii_case("Logged in using ChatGPT")))
}

/// Claude answers a signed-out check with an error exit. Silence is not an answer.
pub(crate) fn claude_signed_in(probe: R<(bool, String, String)>) -> R<bool> {
    let (ok, out, _) = probe?;
    Ok(ok && claude_subscription(&serde_json::from_str(&out)?))
}

#[test]
fn a_silent_claude_is_not_signed_out() -> R<()> {
    let signed_in = r#"{"loggedIn":true,"authMethod":"claude.ai"}"#;
    assert!(claude_signed_in(Ok((true, signed_in.into(), String::new())))?);
    assert!(!claude_signed_in(Ok((false, r#"{"loggedIn":false}"#.into(), String::new())))?);
    assert_eq!(claude_signed_in(Err("timeout".into())).unwrap_err().to_string(), "timeout");
    Ok(())
}

#[test]
fn codex_status_requires_success_and_preserves_probe_failures() -> R<()> {
    let signed_in = "Logged in using ChatGPT\r\n";
    assert!(chatgpt_subscription(Ok((true, signed_in.into(), String::new())))?);
    assert!(chatgpt_subscription(Ok((true, String::new(), signed_in.into())))?);
    assert!(!chatgpt_subscription(Ok((false, signed_in.into(), String::new())))?);
    assert_eq!(chatgpt_subscription(Err("timeout".into())).unwrap_err().to_string(), "timeout");
    Ok(())
}

#[test]
fn api_credentials_do_not_qualify_as_subscription_sign_ins() -> R<()> {
    for text in ["Logged in using an API key", "Not logged in using ChatGPT"] {
        assert!(!chatgpt_subscription(Ok((true, text.into(), String::new())))?);
    }
    assert!(claude_subscription(&json!({"loggedIn":true,"authMethod":"claude.ai"})));
    assert!(!claude_subscription(&json!({"loggedIn":true,"authMethod":"api_key"})));
    assert!(!claude_subscription(&json!({"loggedIn":false,"authMethod":"claude.ai"})));
    Ok(())
}

/// A timed-out probe gives no reason to start another browser sign-in.
pub(super) fn check_sign_in(name: &str) -> R<bool> {
    match name {
        "Claude Code" => {
            let probe = setup::cli::invoke(&binary(name)?, &["auth", "status", "--json"], None, 15);
            match claude_signed_in(probe) {
                // It answered, only not in a form that proves a sign-in.
                Err(e) if e.is::<serde_json::Error>() => Ok(false),
                answer => answer,
            }
        }
        "Codex" => chatgpt_subscription(setup::cli::invoke(&binary(name)?, &["login", "status"], None, 15)),
        _ => Ok(false),
    }
}

pub(super) fn signed_in(name: &str) -> bool {
    check_sign_in(name).unwrap_or(false)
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
