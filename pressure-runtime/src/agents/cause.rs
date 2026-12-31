// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Why a live task ended without the requested edit. Permission, missing tools and a task that
//! had nothing to do need different answers from the user, so they are never one message.
use super::*;

/// What to tell the user about `cause`. Only fixed text: errors can hold paths or credentials.
pub(super) fn explain(cause: &str) -> &'static str {
    match cause {
        "permission" => {
            "The editor did not accept this task. Keep the project open, select Allow this task and run it again."
        }
        "refused" => {
            "You declined an action, or it was not answered within a minute. The task stopped there and earlier edits were kept."
        }
        "bridge" => "The editor connection could not start. Update Pressure One so its command line tool is included.",
        "disconnected" => "The editor connection closed or its permission was withdrawn.",
        "changed" => "The project changed or another tab became active while the task ran.",
        "blocked" => "The agent asked for an edit that this task does not allow, and it was refused.",
        "limit" => "The task reached its limit of 12 edits.",
        "target" => "The requested target could not be read, so it was not edited.",
        "mismatch" => "An edit did not read back as requested.",
        "discovery" => "The agent did not find the Studio tools, so it could not read or edit the project.",
        "unused" => "The agent had the Studio tools but did not read the project.",
        "signin" => "The agent is not signed in. Connect it again before running a task.",
        "timeout" => "The agent did not finish in time.",
        "provider" => "The agent stopped with an error. Check its sign-in and usage.",
        "answer" => "The agent did not return a usable result.",
        "unconfirmed" => "The agent reported edits, but none reached the project.",
        "unchanged" => "The project already matched the request, so nothing was changed.",
        "declined" => "The agent read the project and chose not to edit it.",
        _ => "The task stopped before it finished.",
    }
}

/// Keeps the first cause. Later calls only fail because the task is already closed.
pub(super) fn record(base: &Path, cause: &str, command: &str) -> R<()> {
    let path = base.join("failed");
    if !path.exists() {
        // The name comes from the agent and is shown to the user.
        let known = !command.is_empty()
            && command.len() <= 40
            && command.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.');
        fs::write(path, json!({"cause":cause,"command":if known { command } else { "" }}).to_string())?;
    }
    Ok(())
}

/// The recorded cause and the refused command, when there is one.
pub(super) fn recorded(base: &Path) -> Option<(String, String)> {
    let raw = fs::read(base.join("failed")).ok()?;
    let value: V = serde_json::from_slice(&raw).unwrap_or_default();
    let text = |key: &str, other: &str| value[key].as_str().unwrap_or(other).to_owned();
    Some((text("cause", "stopped"), text("command", "")))
}

/// Which way the provider itself failed.
pub(super) fn provider(error: &str) -> &'static str {
    match error {
        SIGNED_OUT => "signin",
        "Provider timeout" => "timeout",
        "Invalid plan" => "blocked",
        _ => "provider",
    }
}

/// The agent's own sentence, as one short line without control or direction characters.
pub(super) fn note(answer: &V) -> String {
    let text = answer["note"].as_str().unwrap_or_default();
    let clean: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'))
        .collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect()
}
