// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn config_preserves_original_bytes() -> R<()> {
    for original in
        [r#" { "other" : [1, " x"] } "#, r#"{"mcpServers": { "other":{"args":["}"]}}}"#, r#"{ "mcpServers" : { } }"#]
    {
        let p = Profile::parse("claude", original, "pressure")?;
        let entry = r#""pressure":{"command":"run 'é' \"here\"","args":["sources"]}"#;
        let next = p.insert(entry)?;
        let edited = Profile::parse("claude", &next, "pressure")?;
        assert_eq!(edited.raw()?, entry);
        assert_eq!(edited.remove(!p.has_container(), false)?, original);
    }
    for original in ["", "# preserved\r\n[other]\r\nspace = 'yes'\r\n", "# no newline"] {
        let p = Profile::parse("codex", original, "pressure")?;
        let entry = "[mcp_servers.pressure]\ncommand = \"run 'é' \\\"here\\\"\"\nargs = [\"sources\"]";
        let next = p.insert(entry)?;
        let edited = Profile::parse("codex", &next, "pressure")?;
        assert_eq!(edited.raw()?, entry);
        assert_eq!(edited.remove(false, !original.ends_with('\n'))?, original);
    }
    Ok(())
}

#[test]
fn refuse_malformed_or_ambiguous_settings() {
    for s in ["{", "null", r#"{"mcpServers":[]}"#, r#"{"mcpServers":{},"mcpServers":{}}"#] {
        assert!(Profile::parse("claude", s, "pressure").is_err())
    }
    for s in ["[bad", "mcp_servers=1", "[mcp_servers.pressure]\nargs=[]\nargs=[]"] {
        assert!(Profile::parse("codex", s, "pressure").is_err())
    }
}
#[test]
fn parse_consent() {
    for args in ["apply --clients codex --yes --with stems", "plan --clients claude,codex", "check --json", "undo"] {
        assert!(Options::parse(&args.split_whitespace().map(str::to_owned).collect::<Vec<_>>()).is_some())
    }
    for args in [
        "check --yes",
        "apply --with unknown --yes",
        "apply --clients codex, --yes",
        "plan --clients claude --with suno",
        "undo --yes",
    ] {
        assert!(Options::parse(&args.split_whitespace().map(str::to_owned).collect::<Vec<_>>()).is_none())
    }
}

#[test]
fn stale_and_concurrent_writers_fail() -> R<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("config");
    config::save(&file, None, "first")?;
    let lock = fs::File::open(&file)?;
    lock.try_lock()?;
    assert!(fs::File::open(&file)?.try_lock().is_err());
    drop(lock);
    assert!(config::save(&file, None, "second").is_err());
    assert!(config::save(&file, Some("wrong"), "second").is_err());
    assert_eq!(fs::read_to_string(file)?, "first");
    Ok(())
}
#[test]
fn timeout_stops_the_probe() -> R<()> {
    #[cfg(windows)]
    let (exe, args) = (
        PathBuf::from(env::var_os("SystemRoot").ok_or("system")?)
            .join("System32/WindowsPowerShell/v1.0/powershell.exe"),
        vec!["-NoProfile", "-Command", "Start-Sleep -Seconds 20"],
    );
    #[cfg(not(windows))]
    let (exe, args) = (PathBuf::from("/bin/sleep"), vec!["20"]);
    let start = std::time::Instant::now();
    assert_eq!(cli::invoke(&exe, &args, None, 1).unwrap_err().to_string(), "timeout");
    assert!(start.elapsed() < Duration::from_secs(10));
    Ok(())
}

#[cfg(unix)]
#[test]
fn dotfile_link_preserves_target_mode_and_rejects_unsafe_links() -> R<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir()?;
    for name in [".claude.json", "config.toml"] {
        let link = root.path().join(name);
        let file = root.path().join("target");
        symlink("target", &link)?;
        assert!(config::resolve(&link).is_err());
        fs::write(&file, "{}")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;
        let target = config::resolve(&link)?;
        assert_eq!(target, file.canonicalize()?);
        config::save(&target, Some("{}"), "new")?;
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&link)?, "new");
        assert_eq!(file.metadata()?.permissions().mode() & 0o777, 0o640);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o666))?;
        assert!(config::resolve(&link).is_err());
        fs::remove_file(&file)?;
        fs::create_dir(&file)?;
        assert!(config::resolve(&link).is_err());
        fs::remove_dir(&file)?;
    }
    Ok(())
}

#[test]
fn diagnostics_do_not_include_raw_errors() {
    for (error, detail) in [
        ("malformed", "Malformed"),
        ("readonly", "read-only"),
        ("changed", "changed while"),
        ("timeout", "timed out"),
        ("command failed", "command failed"),
    ] {
        let result = failed("codex.cli", error.into());
        assert!(result["detail"].as_str().unwrap().contains(detail));
    }
    assert!(!failed("codex.cli", "planted-secret".into()).to_string().contains("planted-secret"));
}
