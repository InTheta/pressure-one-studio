// Copyright (C) 2027 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn stream() -> OutputInfo {
    OutputInfo { sample_rate: 48_000, buffer_frames: 512, ..OutputInfo::default() }
}

#[test]
fn only_continuous_observation_of_a_running_stalled_device_counts() {
    let start = Instant::now();
    let mut watch = Watchdog::default();
    let mut info = stream();
    for i in 0..60 {
        let now = start + Duration::from_millis(i * 250);
        if i % 7 == 0 {
            info.render_diagnostics[0] += 1;
        }
        assert!(!watch.stalled(now, true, &info));
    }
    // A long unobserved interval, followed by a stopped transport.
    let resume = start + Duration::from_secs(300);
    assert!(!watch.stalled(resume, true, &info));
    for i in 0..20 {
        assert!(!watch.stalled(resume + Duration::from_millis(i * 250), false, &info));
    }
    for i in 0..=8 {
        assert_eq!(watch.stalled(resume + Duration::from_millis(5000 + i * 250), true, &info), i == 8);
    }
    info.render_diagnostics[0] += 1;
    assert!(!watch.stalled(resume + Duration::from_secs(7), true, &info));
}

#[test]
fn large_exclusive_buffers_allow_four_periods() {
    let start = Instant::now();
    let mut watch = Watchdog::default();
    let info = OutputInfo { sample_rate: 8000, buffer_frames: 8000, exclusive: true, ..stream() };
    for i in 0..=16 {
        assert_eq!(watch.stalled(start + Duration::from_millis(i * 250), true, &info), i == 16);
    }
}

#[test]
fn blocked_close_is_requested_once_and_never_waits_on_the_control_thread() {
    let (close, requests) = mpsc::channel();
    let (done, back) = mpsc::channel();
    let mut owner = Owner { close, back: Some(back), watchdog: Watchdog::default(), wait_without_timeout: true };
    let start = Instant::now();
    for i in 0..=8 {
        let result = owner.poll_output(start + Duration::from_millis(i * 250), true, &stream());
        assert_eq!(result, if i == 8 { OutputRecovery::Started } else { OutputRecovery::Healthy });
    }
    assert!(matches!(requests.try_recv(), Ok(OwnerRequest::Close { keep_plugins: true })));
    let later = start + Duration::from_secs(43);
    for _ in 0..100 {
        assert_eq!(owner.poll_output(later, true, &stream()), OutputRecovery::Closing);
    }
    assert!(matches!(requests.try_recv(), Err(mpsc::TryRecvError::Empty)));
    done.send(Some((48_000, Plugins::new()))).unwrap();
    assert_eq!(owner.poll_output(later, true, &stream()), OutputRecovery::Closed);
    assert_eq!(owner.close().map(|(rate, _)| rate), Some(48_000));
    assert!(requests.try_recv().is_err());
}

#[test]
fn quitting_during_a_stall_drops_the_reply_channel_without_a_second_close() {
    use suhina_session::OutputHandle;
    let (close, requests) = mpsc::channel();
    let (done, back) = mpsc::channel();
    let mut owner = Owner { close, back: Some(back), watchdog: Watchdog::default(), wait_without_timeout: false };
    let start = Instant::now();
    for i in 0..=8 {
        owner.poll_output(start + Duration::from_millis(i * 250), true, &stream());
    }
    assert!(!owner.can_exchange_renderer());
    assert!(matches!(requests.try_recv(), Ok(OwnerRequest::Close { keep_plugins: true })));
    drop(owner);
    assert!(matches!(requests.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
    assert!(done.send(None).is_err());
}
