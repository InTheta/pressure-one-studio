// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::{Path, PathBuf, R, env};

pub(super) fn user_home() -> Option<PathBuf> {
    #[cfg(windows)]
    let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"));
    #[cfg(not(windows))]
    let home = env::var_os("HOME");
    home.map(PathBuf::from).filter(|p| p.is_absolute())
}

pub(super) fn sibling_cli(worker: &Path) -> PathBuf {
    worker.with_file_name(format!("suhina-cli{}", env::consts::EXE_SUFFIX))
}

fn candidates(
    stem: &str,
    windows: bool,
    mut dirs: Vec<PathBuf>,
    home: Option<PathBuf>,
    appdata: Option<PathBuf>,
) -> impl Iterator<Item = PathBuf> {
    if let Some(home) = home {
        dirs.push(home.join(".local/bin"));
        if !windows {
            dirs.push(home.join(".npm-global/bin"));
        }
    }
    if windows {
        if let Some(root) = appdata {
            dirs.push(root.join("npm"));
        }
    } else {
        dirs.extend(["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    }
    let names = if windows { vec![format!("{stem}.exe"), format!("{stem}.cmd")] } else { vec![stem.to_owned()] };
    dirs.into_iter()
        .filter(|p| p.is_absolute())
        .flat_map(move |dir| names.clone().into_iter().map(move |name| dir.join(name)))
}

fn executable(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.is_file()
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
}

/// What [`binary`] says when a command is not installed.
fn missing(stem: &str) -> String {
    format!("Could not find {stem} on PATH or in standard install folders.")
}

/// Whether `error` is Codex not being installed, which is no fault of an account.
pub(super) fn no_codex(error: &str) -> bool {
    error == missing("codex")
}

pub(super) fn winget_package(stem: &str) -> Option<&'static str> {
    match stem {
        "codex" => Some("OpenAI.Codex"),
        "claude" => Some("Anthropic.ClaudeCode"),
        _ => None,
    }
}

pub(super) fn binary(name: &str) -> R<PathBuf> {
    #[cfg(windows)]
    if name == "Codex"
        && let Some(root) = env::var_os("APPDATA").filter(|p| Path::new(p).is_absolute())
    {
        let dir = PathBuf::from(root).join("npm/node_modules/@openai/codex/node_modules/@openai");
        for package in ["codex-win32-x64", "codex-win32-arm64"] {
            if let Ok(items) = std::fs::read_dir(dir.join(package).join("vendor")) {
                for item in items.flatten() {
                    let p = item.path().join("bin/codex.exe");
                    if p.is_file() {
                        return Ok(p);
                    }
                }
            }
        }
    }

    let stem = match name {
        "Codex" => "codex",
        "Claude Code" => "claude",
        _ => return Err("Unknown provider".into()),
    };
    #[cfg(target_os = "macos")]
    if name == "Codex" {
        // Finder does not inherit shell startup files. The desktop app ships a native CLI.
        let resource = "Codex.app/Contents/Resources/codex";
        let bundled = [PathBuf::from("/Applications").join(resource)]
            .into_iter()
            .chain(user_home().map(|p| p.join("Applications").join(resource)));
        if let Some(path) = bundled.filter(|p| executable(p)).find(|_| {
            !env::split_paths(&env::var_os("PATH").unwrap_or_default())
                .any(|p| p.is_absolute() && executable(&p.join("codex")))
        }) {
            return Ok(path);
        }
    }
    let dirs = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    #[cfg(windows)]
    let appdata = env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let appdata = None;
    candidates(stem, cfg!(windows), dirs, user_home(), appdata)
        .find(|p| executable(p))
        // The running editor predates the PATH update made by WinGet.
        .or_else(|| {
            if !cfg!(windows) {
                return None;
            }
            let local = PathBuf::from(env::var_os("LOCALAPPDATA")?);
            if !local.is_absolute() {
                return None;
            }
            // Without symlink privileges WinGet adds the portable package directory
            // itself to PATH. Only consider the exact default source and package.
            let root = local.join("Microsoft/WinGet");
            let package = winget_package(stem)?;
            [root.join("Links"), root.join(format!("Packages/{package}_Microsoft.Winget.Source_8wekyb3d8bbwe"))]
                .into_iter()
                .map(|dir| dir.join(format!("{stem}.exe")))
                .find(|path| executable(path))
        })
        .ok_or_else(|| missing(stem).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_uses_native_name() {
        let expected = if cfg!(windows) { "suhina-cli.exe" } else { "suhina-cli" };
        assert_eq!(sibling_cli(Path::new("package/worker")), Path::new("package").join(expected));
    }

    #[test]
    fn windows_path_and_shims() {
        let root = env::temp_dir();
        let dirs = vec![PathBuf::from("."), root.join("tools")];
        let paths: Vec<_> = candidates("claude", true, dirs, Some(root.clone()), Some(root.clone())).collect();
        assert_eq!(
            paths,
            [
                "tools/claude.exe",
                "tools/claude.cmd",
                ".local/bin/claude.exe",
                ".local/bin/claude.cmd",
                "npm/claude.exe",
                "npm/claude.cmd"
            ]
            .map(|p| root.join(p))
        );
    }

    #[test]
    fn unix_path_and_user_installs() {
        let root = env::temp_dir();
        let dirs = vec![PathBuf::from("relative"), root.join("tools")];
        let paths: Vec<_> = candidates("codex", false, dirs, Some(root.clone()), None).collect();
        assert!(paths.starts_with(&["tools/codex", ".local/bin/codex", ".npm-global/bin/codex"].map(|p| root.join(p))));
        #[cfg(unix)]
        assert!(paths.ends_with(
            &["/usr/local/bin/codex", "/opt/homebrew/bin/codex", "/usr/bin/codex", "/bin/codex"].map(PathBuf::from)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn skips_non_executable_files() -> R<()> {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir()?;
        let path = root.path().join("claude");
        std::fs::write(&path, b"fixture")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        assert!(!executable(&path));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
        assert!(executable(&path));
        Ok(())
    }
}
