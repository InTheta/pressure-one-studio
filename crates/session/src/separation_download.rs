// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Explicit desktop and CLI opt-in only. Model listing and local imports stay offline.

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use super::{ModelRegistry, Session};

const URL: &str = "https://huggingface.co/StemSplitio/htdemucs-onnx/resolve/d54ed9eb60e258ea82131c6ee14578628816456a/htdemucs_fp16weights.onnx";

struct Download(PathBuf);

impl Drop for Download {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

impl Session {
    /// Download only on explicit request. The caller must run this outside the UI and audio threads.
    pub fn install_stem_model(&self, cancel: &AtomicBool, progress: impl FnMut(usize)) -> Result<String, String> {
        let registry = self.models_registry().map_err(String::from)?;
        install(&registry, cancel, |file, size| {
            #[cfg(windows)]
            let mut curl = Command::new(
                PathBuf::from(std::env::var_os("SystemRoot").ok_or("Missing Windows system folder")?)
                    .join("System32")
                    .join("curl.exe"),
            );
            #[cfg(not(windows))]
            let mut curl = Command::new("curl");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                curl.creation_flags(0x0800_0000);
            }
            let mut child = curl
                .args([
                    "--disable",
                    "--silent",
                    "--fail",
                    "--location",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--max-redirs",
                    "8",
                    "--connect-timeout",
                    "15",
                    "--max-time",
                    "900",
                    "--speed-limit",
                    "1024",
                    "--speed-time",
                    "30",
                    "--max-filesize",
                    &size.to_string(),
                    URL,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("Cannot start curl ({e}). Use Browse to install a local file."))?;
            let copied = match child.stdout.take() {
                Some(input) => copy(input, file, size, cancel, progress),
                None => Err("Cannot read the model download".into()),
            };
            let status = child.wait().map_err(|e| e.to_string())?;
            copied?;
            if !status.success() {
                return Err(format!("Model download failed ({status}). Retry or use Browse."));
            }
            Ok(())
        })
    }
}

fn install(
    registry: &ModelRegistry,
    cancel: &AtomicBool,
    fetch: impl FnOnce(File, u64) -> Result<(), String>,
) -> Result<String, String> {
    let preset = ModelRegistry::htdemucs_preset().map_err(|e| e.to_string())?;
    preset.check_supported().map_err(|e| e.to_string())?;
    let graph = preset.onnx_file().map_err(|e| e.to_string())?;
    if registry.root().join(&preset.id).try_exists().map_err(|e| e.to_string())? {
        let installed =
            registry.model(&preset.id).map_err(|e| format!("{e}. Remove the damaged model before reinstalling."))?;
        if installed.manifest != preset {
            return Err("Another model already uses this ID. No files were changed.".into());
        }
        return Ok(preset.id);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Download canceled".into());
    }
    std::fs::create_dir_all(registry.root()).map_err(|e| e.to_string())?;
    // A private, hidden folder on the registry volume. Never reuse or clear someone else's work.
    let dir = registry.root().join(format!(".download-htdemucs-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| format!("Cannot start another model download ({e})"))?;
    let staged = Download(dir.join(&graph.path));
    let file = File::create_new(&staged.0).map_err(|e| e.to_string())?;
    fetch(file, graph.size)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Download canceled".into());
    }
    // Direct import verifies the pinned size and SHA-256 before publication and again while copying.
    registry.add_model(&staged.0).map(|model| model.manifest.id).map_err(|e| e.to_string())
}

fn copy(
    mut input: impl Read,
    mut output: impl Write,
    size: u64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize),
) -> Result<(), String> {
    let mut buffer = vec![0; 65536];
    let mut count = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Download canceled".into());
        }
        let n = input.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        count = count.saturating_add(n as u64);
        if count > size {
            return Err("Model download exceeded the expected size".into());
        }
        output.write_all(buffer.get(..n).ok_or("Invalid download block")?).map_err(|e| e.to_string())?;
        progress((count.saturating_mul(100) / size.max(1)) as usize);
    }
    if count != size {
        return Err("Incomplete model download. Retry or use Browse.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separation_download_is_bounded_and_cancelable() {
        let cancel = AtomicBool::new(false);
        let mut bytes = Vec::new();
        let mut progress = Vec::new();
        copy(&b"abc"[..], &mut bytes, 3, &cancel, |n| progress.push(n)).unwrap();
        assert_eq!(bytes, b"abc");
        assert_eq!(progress, [100]);
        assert!(copy(&b"ab"[..], Vec::new(), 3, &cancel, |_| {}).is_err());
        assert!(copy(&b"abcd"[..], Vec::new(), 3, &cancel, |_| {}).is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(copy(&b"abc"[..], Vec::new(), 3, &cancel, |_| {}).is_err());
    }

    #[test]
    fn separation_download_never_publishes_partial_or_canceled_files() {
        let dir = std::env::temp_dir().join(format!("suhina-download-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let registry = ModelRegistry::new(&dir);
        let cancel = AtomicBool::new(false);
        let preset = ModelRegistry::htdemucs_preset().unwrap();
        let graph = preset.onnx_file().unwrap();
        assert!(URL.ends_with(&graph.path));
        assert!(URL.contains("d54ed9eb60e258ea82131c6ee14578628816456a"));
        for mode in 0..3 {
            let result = install(&registry, &cancel, |mut file, size| {
                assert_eq!(size, graph.size);
                file.write_all(b"unexpected").unwrap();
                if mode == 0 {
                    return Err("network interrupted".into());
                }
                if mode == 2 {
                    cancel.store(true, Ordering::Relaxed);
                }
                Ok(())
            });
            assert!(result.is_err());
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        }
        cancel.store(false, Ordering::Relaxed);
        let existing = dir.join(&preset.id);
        std::fs::create_dir(&existing).unwrap();
        std::fs::write(existing.join("manifest.json"), b"broken").unwrap();
        assert!(install(&registry, &cancel, |_, _| panic!("must not fetch over an existing model")).is_err());
        assert_eq!(std::fs::read(existing.join("manifest.json")).unwrap(), b"broken");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
