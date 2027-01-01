// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Start helpers with their normal profile and device settings, without provider credentials.
use std::{env, ffi::OsStr, process::Command};

/// Default for all programs, including subscription CLIs that use their own signed-in profile.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    for (name, _) in env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        if ["ANTHROPIC_", "OPENAI_", "CLAUDE_CODE_", "CLAUDECODE", "CODEX_THREAD", "CODEX_INTERNAL", "OPENROUTER_"]
            .iter()
            .any(|prefix| upper.starts_with(prefix))
            || ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"].iter().any(|part| upper.contains(part))
        {
            cmd.env_remove(name);
        }
    }
    cmd
}

/// Only the bundled worker's OpenRouter requests and key checks may inherit this credential.
pub fn openrouter_worker(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = command(program);
    if let Some(key) = env::var_os("OPENROUTER_API_KEY") {
        cmd.env("OPENROUTER_API_KEY", key);
    }
    cmd
}
