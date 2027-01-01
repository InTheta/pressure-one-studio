// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Keep only the first terminal backend error per stream. No formatting, locks or logging on
//! the callback. Never put a driver's arbitrary text (including possible paths) in the trace.
use super::*;
use cpal::ErrorKind;

#[derive(Default)]
pub(super) struct Diagnostic(AtomicU64);

const KINDS: &[ErrorKind] = &[
    ErrorKind::DeviceBusy,
    ErrorKind::DeviceChanged,
    ErrorKind::DeviceNotAvailable,
    ErrorKind::HostUnavailable,
    ErrorKind::InvalidInput,
    ErrorKind::PermissionDenied,
    ErrorKind::RealtimeDenied,
    ErrorKind::ResourceExhausted,
    ErrorKind::StreamInvalidated,
    ErrorKind::UnsupportedConfig,
    ErrorKind::UnsupportedOperation,
    ErrorKind::Xrun,
    ErrorKind::BackendError,
    ErrorKind::Other,
];

fn number(message: &str) -> Option<i64> {
    // CPAL has no numeric field. ALSA includes "(5)'" and std::io uses "(os error 5)".
    let tail = message.get(message.len().saturating_sub(96)..)?;
    let (_, code) = tail.rsplit_once('(')?;
    let code = code.trim_end_matches('\'').strip_suffix(')')?;
    let code = code.strip_prefix("os error ").unwrap_or(code);
    if let Some(hex) = code.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).ok().map(i64::from)
    } else {
        code.parse::<i32>().ok().map(i64::from)
    }
}

impl Diagnostic {
    fn record(&self, err: &cpal::Error) {
        let kind = KINDS.iter().position(|k| *k == err.kind()).unwrap_or(KINDS.len());
        let code = err.message().and_then(number).map_or(0, |n| (n - i64::from(i32::MIN) + 1) as u64);
        let value = (code << 8) | (kind as u64 + 1);
        let _ = self.0.compare_exchange(0, value, Ordering::Relaxed, Ordering::Relaxed);
    }

    fn take(&self) -> Option<(ErrorKind, Option<i64>)> {
        let value = self.0.load(Ordering::Relaxed);
        if value == 0 || value == u64::MAX || self.0.swap(u64::MAX, Ordering::Relaxed) == u64::MAX {
            return None;
        }
        let kind = KINDS.get((value as usize & 255) - 1).copied().unwrap_or(ErrorKind::Other);
        let code = value >> 8;
        Some((kind, (code != 0).then_some(code as i64 + i64::from(i32::MIN) - 1)))
    }

    pub(super) fn trace(&self) {
        if let Some((kind, code)) = self.take() {
            suhina_plugins::trace!("audio backend failure: {kind:?}, code {code:?}");
        }
    }
}

impl Progress {
    pub(super) fn stream_failed(&self, err: &cpal::Error) {
        match err.kind() {
            ErrorKind::Xrun => {
                self.underruns.fetch_add(1, Ordering::Relaxed);
            }
            ErrorKind::DeviceChanged => {
                recovery::DEVICE_CHANGE.fetch_add(1, Ordering::Relaxed);
            }
            ErrorKind::RealtimeDenied => {}
            _ => {
                self.backend_error.record(err);
                self.fail_because(Failure::of(err));
            }
        }
    }
}

#[cfg(test)]
#[test]
fn the_first_failure_keeps_its_kind_and_number_once() {
    let p = Progress::default();
    p.stream_failed(&cpal::Error::new(ErrorKind::Xrun));
    assert_eq!(p.underruns(), 1);
    assert!(!p.failed());
    p.stream_failed(&cpal::Error::with_message(
        ErrorKind::BackendError,
        "ALSA function 'x' failed with error 'I/O (5)'",
    ));
    p.stream_failed(&cpal::Error::new(ErrorKind::DeviceBusy));
    assert!(p.failed());
    assert_eq!(p.backend_error.take(), Some((ErrorKind::BackendError, Some(5))));
    assert_eq!(p.backend_error.take(), None);
    assert_eq!(number("OSStatus (-50)"), Some(-50));
    assert_eq!(number("HRESULT (0x80070005)"), Some(0x80070005));
    assert_eq!(number("unrelated text"), None);
}
