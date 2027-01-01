// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The account worker is a one-request process. A blocked socket never owns
//! the staged file, so cancelling the receiver drops all partial data at once.
use super::*;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};

enum Event {
    Header(String),
    Bytes(Vec<u8>),
    Finished(ResultOf<()>),
}

fn read(url: String, auth: String, stall: Duration, tx: &SyncSender<Event>) -> ResultOf<()> {
    let mut res = http()
        .get(url)
        .header("Authorization", auth)
        .config()
        .timeout_global(None)
        .timeout_resolve(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(stall))
        .timeout_per_read(Some(stall + Duration::from_secs(2)))
        .build()
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(401) => "expired",
            ureq::Error::StatusCode(404) => "missing",
            ureq::Error::Timeout(_) => "stalled",
            _ => "offline",
        })?;
    let expected = res.headers().get("x-project-sha256").and_then(|h| h.to_str().ok()).ok_or("digest")?;
    tx.send(Event::Header(expected.into())).map_err(|_| "cancelled")?;
    let mut reader = res.body_mut().with_config().limit(LIMIT as u64 + 1).reader();
    loop {
        let mut buf = vec![0; 64 * 1024];
        let n = reader.read(&mut buf).map_err(|e| {
            if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) {
                "stalled"
            } else {
                "offline"
            }
        })?;
        if n == 0 {
            return Ok(());
        }
        buf.truncate(n);
        tx.send(Event::Bytes(buf)).map_err(|_| "cancelled")?;
    }
}

pub(super) fn fetch(v: &V, auth: String, base: &str, root: &Path, stall: Duration) -> ResultOf<V> {
    let id = copy_id(&v["id"]).ok_or("missing")?;
    let scratch = v["transferRoot"].as_str().map(Path::new);
    let check = || {
        if scratch.is_some_and(|p| !p.join("active").is_file()) { Err("cancelled") } else { Ok(()) }
    };
    check()?;
    let mut progress = if let Some(dir) = scratch {
        if !dir.is_absolute() || dir.is_symlink() {
            return Err("storage");
        }
        Some(fs::File::create_new(dir.join("received")).map_err(|_| "storage")?)
    } else {
        None
    };
    let (tx, rx) = sync_channel(2);
    let url = format!("{base}/projects/{id}");
    std::thread::Builder::new()
        .name("copy-download".into())
        .spawn(move || {
            let result = read(url, auth, stall, &tx);
            let _ = tx.send(Event::Finished(result));
        })
        .map_err(|_| "offline")?;
    let mut file = tempfile::tempfile().map_err(|_| "storage")?;
    let mut hash = Sha256::new();
    let mut expected = String::new();
    let mut len = 0usize;
    let mut last = std::time::Instant::now();
    let mut reported = 0;
    loop {
        check()?;
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Header(h)) => {
                if h.len() != 64 || v.get("sha256").is_some_and(|s| s != &h) {
                    return Err("digest");
                }
                expected = h;
                last = std::time::Instant::now();
            }
            Ok(Event::Bytes(buf)) => {
                last = std::time::Instant::now();
                len += buf.len();
                if len > LIMIT {
                    return Err("too_large");
                }
                if v["bytes"].as_u64().is_some_and(|n| len as u64 > n) {
                    return Err("digest");
                }
                hash.update(&buf);
                file.write_all(&buf).map_err(|_| "storage")?;
                if let Some(log) = &mut progress
                    && (len - reported >= 128 * 1024 || v["bytes"] == len)
                {
                    log.write_all(&(len as u64).to_le_bytes()).map_err(|_| "storage")?;
                    reported = len;
                }
            }
            Ok(Event::Finished(result)) => {
                result?;
                break;
            }
            Err(RecvTimeoutError::Timeout) if last.elapsed() >= stall => return Err("stalled"),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err("offline"),
        }
    }
    if format!("{:x}", hash.finalize()) != expected || v.get("bytes").is_some_and(|n| n != len) {
        return Err("digest");
    }
    check()?;
    file.rewind().map_err(|_| "storage")?;
    let path =
        restore_checked(&root.join("Cloud copies"), &mut file, len, v["name"].as_str().unwrap_or_default(), check)?;
    Ok(json!({"state":"cloud_restored","path":path,"bytes":len,"sha256":expected}))
}
