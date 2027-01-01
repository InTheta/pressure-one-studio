// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A fresh private directory connects one account worker to its caller.
// Only the monitor thread does file I/O. The UI sees messages and an atomic cancel flag.
use super::*;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    time::Duration,
};

pub(super) fn download(
    mut request: Value,
    progress: Option<Arc<ExportProgress>>,
    tx: &Sender<Value>,
    mut review: impl FnMut(Value) -> Result<Value, String>,
) -> Value {
    let Some(dir) = Scratch::new() else { return json!({"error":"storage"}) };
    let active = dir.0.join("active");
    if fs::write(&active, []).is_err() {
        return json!({"error":"storage"});
    }
    request["transferRoot"] = json!(dir.0);
    let total = request["bytes"].as_u64().unwrap_or(0);
    let (done, rx) = channel::<()>();
    std::thread::scope(|scope| {
        let path = dir.0.join("received");
        scope.spawn(move || {
            let mut previous = 0;
            while matches!(rx.recv_timeout(Duration::from_millis(100)), Err(std::sync::mpsc::RecvTimeoutError::Timeout))
            {
                if progress.as_ref().is_some_and(|p| p.cancelled()) {
                    let _ = fs::remove_file(&active);
                    break;
                }
                let Ok(mut file) = fs::File::open(&path) else { continue };
                let mut buf = [0; 8];
                if file.seek(SeekFrom::End(-8)).is_err() || file.read_exact(&mut buf).is_err() {
                    continue;
                }
                let bytes = u64::from_le_bytes(buf);
                if bytes > previous && bytes <= total {
                    previous = bytes;
                    if tx.send(json!({"receivedBytes":bytes})).is_err() {
                        let _ = fs::remove_file(&active);
                        break;
                    }
                }
            }
        });
        let reply = review(request).unwrap_or_default();
        drop(done);
        reply
    })
}

#[test]
fn monitor_reports_bytes_and_withdraws_active_marker() {
    let progress = Arc::new(ExportProgress::default());
    let (tx, rx) = channel();
    let result = download(json!({"bytes":2048}), Some(progress.clone()), &tx, |request| {
        let dir = Path::new(request["transferRoot"].as_str().unwrap());
        fs::write(dir.join("received"), 1024_u64.to_le_bytes()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap()["receivedBytes"], 1024);
        progress.cancel();
        for _ in 0..30 {
            if !dir.join("active").exists() {
                return Ok(json!({"error":"cancelled"}));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("timeout".into())
    });
    assert_eq!(result["error"], "cancelled");
}
