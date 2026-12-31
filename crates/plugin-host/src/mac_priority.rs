// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bound real-time scheduling in a shared macOS host. A large project may start hundreds
//! of workers before the first block. Reserve at thread start, never on a block boundary.

use std::sync::atomic::{AtomicUsize, Ordering};

const LIMIT: usize = 4;

#[cfg(target_os = "macos")]
static AVAILABLE: AtomicUsize = AtomicUsize::new(LIMIT);

pub(crate) struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

fn reserve(available: &AtomicUsize) -> Option<Slot<'_>> {
    available.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).ok().map(|_| Slot(available))
}

#[cfg(target_os = "macos")]
pub(crate) fn join() -> Option<(suhina_realtime::RealTime, Slot<'static>)> {
    let slot = reserve(&AVAILABLE)?;
    let priority = suhina_realtime::RealTime::join(1024, 48_000);
    // A refused or disabled promotion must not take a slot from a later worker.
    priority.priority().is_real_time().then_some((priority, slot))
}

#[test]
fn a_large_batch_cannot_exhaust_the_scheduler_and_slots_return_on_exit() {
    // Never actually raise the test process's priority.
    let free = AtomicUsize::new(LIMIT);
    let mut held: Vec<_> = (0..130).filter_map(|_| reserve(&free)).collect();
    assert_eq!(held.len(), 4);
    assert!(reserve(&free).is_none());
    held.pop();
    held.push(reserve(&free).unwrap());
    assert!(reserve(&free).is_none());
    drop(held);
    assert_eq!(free.load(Ordering::Relaxed), 4);
}

#[test]
fn racing_workers_share_one_limit() {
    let free = AtomicUsize::new(LIMIT);
    let barrier = std::sync::Barrier::new(12);
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                let slot = reserve(&free);
                barrier.wait();
                let remaining = free.load(Ordering::Relaxed);
                barrier.wait();
                drop(slot);
                assert_eq!(remaining, 0);
            });
        }
    });
    assert_eq!(free.load(Ordering::Relaxed), LIMIT);
}
