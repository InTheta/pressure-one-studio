// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Re-exec the test binary so neither test changes the runner's global environment.
use std::{env, process::Command};

const KEYS: &[&str] = &[
    "OPENROUTER_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "GOOGLE_API_KEY",
    "GEMINI_API_KEY",
    "OPENAI_BASE_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDECODE",
    "CODEX_THREAD_ID",
    "CODEX_INTERNAL_TEST",
    "OPENROUTER_OTHER",
    "sample_Token",
    "SERVICE_PASSWORD",
    "SOME_CREDENTIAL",
    "SERVICE_SECRET",
];

#[test]
fn child_environment() {
    let exe = env::current_exe().unwrap();
    match env::var("SUHINA_CHILD_TEST_STEP").as_deref() {
        Ok("parent") => {
            assert!(KEYS.iter().all(|k| env::var_os(k).is_some()));
            for (mut cmd, role) in
                [(suhina_child::command(&exe), "helper"), (suhina_child::openrouter_worker(&exe), "router")]
            {
                assert!(
                    cmd.args(["--exact", "child_environment"])
                        .env("SUHINA_CHILD_TEST_STEP", role)
                        .status()
                        .unwrap()
                        .success()
                );
            }
        }
        Ok(role @ ("helper" | "router")) => {
            for key in KEYS {
                assert_eq!(env::var_os(key).is_some(), role == "router" && *key == "OPENROUTER_API_KEY", "{key}");
            }
            assert_eq!(env::var("CLAP_PATH").unwrap(), "fixture plugins");
            assert_eq!(env::var("FAUST_LIB").unwrap(), "fixture libraries");
        }
        _ => {
            // Only the synthetic parent receives planted values.
            let mut parent = Command::new(exe);
            for key in KEYS {
                parent.env(key, "synthetic-test-value");
            }
            assert!(
                parent
                    .args(["--exact", "child_environment"])
                    .env("SUHINA_CHILD_TEST_STEP", "parent")
                    .env("CLAP_PATH", "fixture plugins")
                    .env("FAUST_LIB", "fixture libraries")
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
}
