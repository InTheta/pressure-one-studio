// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

struct FakeBackend {
    host: &'static str,
    default: Option<&'static str>,
    configured: bool,
    usable: bool,
    opens: usize,
    probes: usize,
}

impl FakeBackend {
    fn poll(&mut self, watch: &mut Watch, choice: &OutputChoice, now: Instant, generation: u64) -> bool {
        watch.follow(choice, generation);
        let probe = watch.probe.get_or_insert_default();
        probe.check(
            now,
            || {
                self.probes += 1;
                let name = self.default?;
                if !self.configured || in_place_of(choice, self.host, name) {
                    return None;
                }
                Some((Endpoint { id: None, name: name.into(), rate: 48_000, channels: 2, buffer: None }, self.usable))
            },
            |usable| {
                self.opens += 1;
                usable
            },
        )
    }
}

#[test]
fn a_listed_host_or_device_is_not_enough_to_replace_working_audio() {
    for host in ["PulseAudio", "ALSA", "WASAPI", "ASIO", "CoreAudio"] {
        let choice = OutputChoice { host: Some(host.into()), ..OutputChoice::default() };
        let mut backend = FakeBackend { host, default: None, configured: false, usable: false, opens: 0, probes: 0 };
        let mut watch = Watch::default();
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        assert!(!backend.poll(&mut watch, &choice, start, 0), "{host}: no default");
        backend.default = Some("USB");
        assert!(!backend.poll(&mut watch, &choice, at(3), 0), "{host}: no config");
        backend.configured = true;
        assert!(!backend.poll(&mut watch, &choice, at(9), 0), "{host}: cannot open");
        for i in 1..=40 {
            assert!(!backend.poll(&mut watch, &choice, at(9 + 3 * i), 0));
        }
        assert!(backend.probes < 12, "{host}: discovery backs off");
        assert_eq!(backend.opens, 1, "{host}: one open for an unchanged target");
        backend.usable = true;
        assert!(backend.poll(&mut watch, &choice, at(130), 1), "{host}: a device event bypasses backoff");
        // If the endpoint vanished between probe and handoff, the same answer must not loop.
        watch.opened(&choice, true);
        assert!(!backend.poll(&mut watch, &choice, at(140), 1));
        backend.default = None;
        assert!(!backend.poll(&mut watch, &choice, at(200), 1));
        backend.default = Some("USB");
        assert!(backend.poll(&mut watch, &choice, at(260), 1), "{host}: endpoint returned");
        backend.default = Some("Speakers");
        assert!(backend.poll(&mut watch, &choice, at(320), 1), "{host}: new default");
        let named = OutputChoice { device: Some("USB".into()), ..choice };
        assert!(!backend.poll(&mut watch, &named, at(321), 1), "{host}: wrong endpoint");
        assert_eq!(backend.opens, 4);
    }
}

#[test]
fn device_removal_requires_recovery_but_rerouting_and_underruns_do_not() {
    let playing = Progress::default();
    for kind in [cpal::ErrorKind::DeviceChanged, cpal::ErrorKind::Xrun, cpal::ErrorKind::RealtimeDenied] {
        playing.stream_failed(&cpal::Error::new(kind));
        assert!(!playing.failed());
    }
    assert_eq!(playing.underruns(), 1);
    playing.stream_failed(&cpal::Error::new(cpal::ErrorKind::DeviceNotAvailable));
    assert!(playing.failed());
    assert_eq!(playing.failure(), Some("the device is gone or taken"));
}

#[test]
fn fallback_tries_the_requested_buffer_before_leaving_it_to_the_driver() {
    let choice = OutputChoice {
        host: Some("PulseAudio".into()),
        device: Some("USB".into()),
        buffer_frames: Some(4096),
        cue_pair: Some(2),
        ..OutputChoice::default()
    };
    let attempts = output_attempts(&choice);
    let fallback: Vec<_> = attempts.iter().filter(|(c, _)| c.host.is_none() && c.device.is_none()).collect();
    assert_eq!(fallback.len(), 2);
    assert_eq!(fallback[0].0.buffer_frames, Some(4096));
    assert_eq!(fallback[1].0.buffer_frames, None);
    assert!(fallback.iter().all(|(c, _)| c.cue_pair == Some(2)));
}
