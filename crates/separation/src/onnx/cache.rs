// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One process-local plan for the byte-verified four-stem export. Only workers
//! enter this lock. A split can wait for the dialog's preparation or cancel it.

use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use super::*;

struct Entry {
    shape: ModelShape,
    model: Arc<TypedRunnableModel>,
    last_use: Instant,
}

static PLAN: Mutex<Option<Entry>> = Mutex::new(None);

fn available() -> u64 {
    let Ok(mut system) = sysinfo::System::new() else { return 0 };
    system.refresh_memory();
    system.available_memory()
}

fn expired(idle: Duration, free: u64) -> bool {
    idle >= Duration::from_secs(180) || free < 1024 * 1024 * 1024
}

fn reap() {
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let Ok(mut slot) = PLAN.lock() else { return };
        let Some(entry) = slot.as_mut() else { return };
        if Arc::strong_count(&entry.model) > 1 {
            entry.last_use = Instant::now();
        } else if expired(entry.last_use.elapsed(), available()) {
            *slot = None;
            return;
        }
    }
}

#[cfg(test)]
pub(super) fn clear() {
    if let Ok(mut slot) = PLAN.lock() {
        *slot = None;
    }
}

pub(super) fn get(
    shape: &ModelShape,
    cancel: &AtomicBool,
    build: impl FnOnce() -> Result<Arc<TypedRunnableModel>, BackendError>,
) -> Result<Arc<TypedRunnableModel>, BackendError> {
    let mut slot = loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(BackendError("separation canceled".into()));
        }
        match PLAN.try_lock() {
            Ok(slot) => break slot,
            Err(TryLockError::Poisoned(_)) => return build(),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(40)),
        }
    };
    if let Some(entry) = slot.as_mut().filter(|e| e.shape == *shape) {
        entry.last_use = Instant::now();
        return Ok(entry.model.clone());
    }
    let model = build()?;
    if cancel.load(Ordering::Relaxed) {
        return Err(BackendError("separation canceled".into()));
    }
    if !expired(Duration::ZERO, available())
        && (slot.is_some() || std::thread::Builder::new().name("splitter-idle".into()).spawn(reap).is_ok())
    {
        *slot = Some(Entry { shape: shape.clone(), model: model.clone(), last_use: Instant::now() });
    }
    Ok(model)
}

/// Call only from a dedicated speculative worker. Skip if priority cannot be lowered.
pub(super) fn can_prepare() -> bool {
    thread_priority::set_current_thread_priority(thread_priority::ThreadPriority::Min).is_ok()
        && available() >= 3 * 1024 * 1024 * 1024
}

#[test]
fn releases_idle_or_low_memory_plans() {
    assert!(!expired(Duration::from_secs(179), 1 << 31));
    assert!(expired(Duration::from_secs(180), 1 << 31));
    assert!(expired(Duration::ZERO, 1 << 29));
}

#[test]
fn cancellation_wins_before_preparation() {
    let shape = crate::ModelRegistry::htdemucs_preset().unwrap().shape();
    let result = get(&shape, &AtomicBool::new(true), || Err(BackendError("unexpected build".into())));
    assert!(matches!(result, Err(BackendError(message)) if message.contains("canceled")));
}
