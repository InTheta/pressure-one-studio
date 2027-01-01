// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A list entry is not a working output. Check the exact endpoint and try opening it on a
//! worker, while the current stream still owns its driver. Never offer a fallback as a recovery.
use super::*;

// A reroute can make the same endpoint usable again without changing its display name.
pub(super) static DEVICE_CHANGE: AtomicU64 = AtomicU64::new(0);

#[derive(PartialEq)]
struct Endpoint {
    id: Option<cpal::DeviceId>,
    name: String,
    rate: u32,
    channels: u16,
    buffer: Option<u32>,
}

#[derive(Default)]
struct Probe {
    attempted: Option<Endpoint>,
    misses: u32,
    next: Option<Instant>,
}

impl Probe {
    // Only rediscover after a failure. Do not build another stream for the same endpoint
    // until it disappears, its format changes, or the backend reports a device change.
    fn check<T>(
        &mut self,
        now: Instant,
        resolve: impl FnOnce() -> Option<(Endpoint, T)>,
        open: impl FnOnce(T) -> bool,
    ) -> bool {
        if self.next.is_some_and(|due| now < due) {
            return false;
        }
        let ready = match resolve() {
            Some((endpoint, target)) if self.attempted.as_ref() != Some(&endpoint) => {
                self.attempted = Some(endpoint);
                open(target)
            }
            Some(_) => false,
            None => {
                self.attempted = None;
                false
            }
        };
        self.next = Some(now + Duration::from_secs(3 << self.misses.min(4)));
        self.misses = self.misses.saturating_add(1);
        ready
    }
}

fn resolve(choice: &OutputChoice) -> Option<(Endpoint, Output)> {
    if let Some(name) = &choice.host
        && ((devices::same_name(name, "ASIO") && ASIO_OPEN.load(Ordering::Acquire))
            || !cpal::available_hosts().iter().any(|id| devices::same_name(id.name(), name)))
    {
        return None;
    }
    let output = Output::choose(choice).ok()?;
    if in_place_of(choice, &output.host, &output.device_name) {
        return None;
    }
    let endpoint = Endpoint {
        id: match &output.backend {
            Backend::Cpal { device, .. } => device.id().ok(),
            #[cfg(windows)]
            Backend::Exclusive { .. } => None,
        },
        name: output.device_name.clone(),
        rate: output.sample_rate,
        channels: output.channels,
        buffer: output.asked,
    };
    Some((endpoint, output))
}

fn can_open(output: Output) -> bool {
    let (_producer, ring) = ring(output.block);
    let progress = Arc::new(Progress::default());
    output.open_device(ring, &progress).is_ok() && !progress.failed()
}

#[derive(Default)]
pub(super) struct Watch {
    choice: Option<OutputChoice>,
    generation: u64,
    probe: Option<Probe>,
    pending: bool,
    revision: u64,
    answer: Option<(Instant, bool)>,
}

impl Watch {
    fn follow(&mut self, choice: &OutputChoice, generation: u64) {
        if self.generation != generation || self.choice.as_ref() != Some(choice) {
            self.reset();
            self.choice = Some(choice.clone());
            self.generation = generation;
        }
    }

    pub(super) fn opened(&mut self, choice: &OutputChoice, fallback: bool) {
        if !fallback || self.choice.as_ref() != Some(choice) {
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.choice = None;
        self.answer = None;
        self.probe = None;
    }

    pub(super) fn poll(shared: &Arc<std::sync::Mutex<Self>>, choice: &OutputChoice) -> Option<bool> {
        let mut watch = shared.try_lock().ok()?;
        let generation = DEVICE_CHANGE.load(Ordering::Relaxed);
        watch.follow(choice, generation);
        if watch.pending {
            return None;
        }
        if let Some((at, ready)) = watch.answer.take() {
            // Never act on a successful check held across a long pause or playback.
            if ready && at.elapsed() >= Duration::from_secs(1) {
                watch.probe = None;
                return Some(false);
            }
            return Some(ready);
        }
        let mut probe = watch.probe.take().unwrap_or_default();
        if probe.next.is_some_and(|due| Instant::now() < due) {
            watch.probe = Some(probe);
            return Some(false);
        }
        let revision = watch.revision;
        let (shared, choice) = (Arc::clone(shared), choice.clone());
        watch.pending = std::thread::Builder::new()
            .name("suhina-device-watch".into())
            .spawn(move || {
                let ready = probe.check(Instant::now(), || resolve(&choice), can_open);
                if let Ok(mut state) = shared.lock() {
                    state.pending = false;
                    if state.revision == revision {
                        state.answer = Some((Instant::now(), ready));
                        state.probe = Some(probe);
                    }
                }
            })
            .is_ok();
        if watch.pending { None } else { Some(false) }
    }
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
