// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! One editor connection per task. The worker opens it, and so asks for approval, before it starts
//! an agent CLI. The MCP server that the CLI starts only passes tool calls to the worker through the
//! task's private folder. It never connects to the editor and never sees the task's key.
use super::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Longer than an agent CLI may run.
const PATIENCE: Duration = Duration::from_secs(240);
/// Commands here are short. Nothing bigger is read.
const MAX_CALL: u64 = 65_536;

/// Replaces the directory entry, so a reader sees a whole message or none.
fn put(path: &Path, value: &V) -> R<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing folder")?)?;
    file.write_all(value.to_string().as_bytes())?;
    file.persist(path)?;
    Ok(())
}

/// The worker's side. Dropping it takes no further call. One that is already editing finishes.
pub(super) struct Broker(Arc<AtomicBool>);

impl Broker {
    /// Serves the agent's calls on `session`, whose connection the editor has accepted.
    pub fn start(mut session: Session) -> R<Self> {
        let dir = session.base.join("relay");
        fs::create_dir(&dir)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new().name("studio-relay".into()).spawn(move || {
            let mut next = 1u64;
            while !stopped.load(Ordering::Acquire) {
                let request = dir.join(format!("{next}.request"));
                if !request.exists() {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                let result = read_call(&request)
                    .and_then(|v| session.call(v["name"].as_str().ok_or("Missing tool")?, &v["arguments"]));
                let reply = result.map_or_else(|_| json!({"refused":true}), |v| json!({"result":v}));
                if put(&dir.join(format!("{next}.reply")), &reply).is_err() {
                    return;
                }
                next += 1;
            }
        })?;
        Ok(Self(stop))
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn read_call(path: &Path) -> R<V> {
    let info = path.symlink_metadata()?;
    if !info.is_file() || info.len() > MAX_CALL {
        return Err("Invalid call".into());
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

/// The side of the MCP server that the agent CLI starts.
pub(super) struct Client {
    base: PathBuf,
    calls: u64,
}

impl Client {
    pub fn new(base: &Path) -> Self {
        Self { base: base.to_owned(), calls: 0 }
    }
    pub fn call(&mut self, name: &str, arguments: &V) -> R<V> {
        let dir = self.base.join("relay");
        if self.calls == 0 {
            // An approval is for one agent session. A second server the CLI starts gets none.
            fs::OpenOptions::new().write(true).create_new(true).open(dir.join("claimed"))?;
        }
        self.calls += 1;
        put(&dir.join(format!("{}.request", self.calls)), &json!({"name":name,"arguments":arguments}))?;
        let reply = dir.join(format!("{}.reply", self.calls));
        let start = Instant::now();
        // The worker removes the scope when the task ends.
        while start.elapsed() < PATIENCE && self.base.join("scope.json").exists() {
            if let Ok(raw) = fs::read(&reply) {
                let mut value: V = serde_json::from_slice(&raw)?;
                return match value.get_mut("result") {
                    Some(result) => Ok(result.take()),
                    None => Err("Command refused".into()),
                };
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("The task ended".into())
    }
}
