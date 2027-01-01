// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The optional HTDemucs download, the same on every system. It runs only after someone accepts the
//! weights' terms in the split dialog or on the command line. No command or agent tool starts it, and
//! listing, adding and running models stay offline.

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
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
    /// Downloads the four-stem model. The caller shows the weights' terms and has them accepted
    /// first, and runs this outside the UI and audio threads.
    pub fn install_stem_model(
        &self,
        cancel: &AtomicBool,
        progress: impl FnMut(usize) + Send,
    ) -> Result<String, String> {
        let registry = self.models_registry().map_err(String::from)?;
        install(&registry, cancel, |file, size| {
            #[cfg(windows)]
            let mut curl = suhina_child::command(
                PathBuf::from(std::env::var_os("SystemRoot").ok_or("Missing Windows system folder")?)
                    .join("System32")
                    .join("curl.exe"),
            );
            #[cfg(not(windows))]
            let mut curl = suhina_child::command("curl");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                curl.creation_flags(0x0800_0000);
            }
            let child = curl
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
                .map_err(|e| {
                    format!("Cannot start curl ({e}). Install curl and retry, or use Browse for a local file.")
                })?;
            receive(child, file, size, cancel, progress)
        })
    }
}

// A pipe read can block until the network times out. Monitor just this transfer so Cancel
// also works while curl is connecting or waiting for the first bytes. Always reap the helper.
fn receive(
    mut child: Child,
    file: File,
    size: u64,
    cancel: &AtomicBool,
    progress: impl FnMut(usize) + Send,
) -> Result<(), String> {
    let Some(input) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Cannot read the model download".into());
    };
    std::thread::scope(|scope| {
        let reader = std::thread::Builder::new()
            .name("stem-download".into())
            .spawn_scoped(scope, move || copy(input, file, size, cancel, progress));
        let reader = match reader {
            Ok(thread) => thread,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        };
        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                break child.wait();
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(80)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(e);
                }
            }
        };
        let copied = reader.join().map_err(|_| "The download reader stopped")?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Download canceled".into());
        }
        let status = status.map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("Model download failed ({status}). Retry or use Browse."));
        }
        copied
    })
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
    let path = dir.join(&graph.path);
    let file = File::create_new(&path).map_err(|e| {
        let _ = std::fs::remove_dir(&dir);
        e.to_string()
    })?;
    let staged = Download(path);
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
        let mut partial = Vec::new();
        let input = vec![0u8; 131072];
        assert!(copy(&input[..], &mut partial, 131072, &cancel, |_| cancel.store(true, Ordering::Relaxed)).is_err());
        assert_eq!(partial.len(), 65536);
        cancel.store(false, Ordering::Relaxed);
        assert!(copy(&b"ab"[..], Vec::new(), 3, &cancel, |_| {}).is_err());
        assert!(copy(&b"abcd"[..], Vec::new(), 3, &cancel, |_| {}).is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(copy(&b"abc"[..], Vec::new(), 3, &cancel, |_| {}).is_err());
    }

    #[test]
    fn separation_download_cancel_interrupts_a_stalled_pipe() {
        // The helper is this test in a separate process, with no network client or model.
        const MARKER: &str = "SUHINA_TEST_STEM_STREAM";
        if std::env::var_os(MARKER).is_some() {
            std::thread::sleep(std::time::Duration::from_secs(5));
            return;
        }
        let path = std::env::temp_dir().join(format!("suhina-stem-pipe-{}", std::process::id()));
        let file = File::create_new(&path).unwrap();
        let child = suhina_child::command(std::env::current_exe().unwrap())
            .arg("separation_download_cancel_interrupts_a_stalled_pipe")
            .env(MARKER, "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let cancel = AtomicBool::new(false);
        // Stop after reading the test harness's first bytes, while waiting for the rest.
        let result = receive(child, file, 65536, &cancel, |_| cancel.store(true, Ordering::Relaxed));
        std::fs::remove_file(path).unwrap();
        assert_eq!(result.unwrap_err(), "Download canceled");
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
        cancel.store(true, Ordering::Relaxed);
        assert!(install(&registry, &cancel, |_, _| panic!("must not fetch after cancellation")).is_err());
        cancel.store(false, Ordering::Relaxed);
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
