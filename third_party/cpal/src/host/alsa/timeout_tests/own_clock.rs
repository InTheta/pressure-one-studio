//! Deterministic playback simulations. Times are in microseconds. No PCM device is opened.

use super::*;

/// A device that plays 512-frame periods from a two-period buffer, in microseconds.
struct Server {
    level: i64,
    started: bool,
    wakes: bool,
    dead: bool,
}
const PERIOD: i64 = 10_667;
fn run(
    seconds: i64,
    lose_wakes_at: i64,
    wakes_back_at: i64,
    long: i32,
    dead: bool,
) -> (Vec<i64>, u32, bool, bool, u64) {
    let mut c = OwnClock::new(512, 48_000);
    let mut s = Server {
        level: 0,
        started: false,
        wakes: true,
        dead: false,
    };
    let (mut now, mut silent_since, mut gaps, mut xruns, mut restart, mut polls) =
        (0i64, 0i64, vec![], 0u32, false, 0u64);
    let end = seconds * 1_000_000;
    let mut hidden = false;
    while now < end {
        if s.wakes && now >= lose_wakes_at && now < wakes_back_at {
            s.wakes = false;
            s.level = 0;
            hidden = true;
            s.dead = dead;
            silent_since = now;
            s.started = false;
        }
        if !s.wakes && now >= wakes_back_at {
            s.wakes = true;
        }
        let wait = c.timeout(long) as i64 * 1000;
        polls += 1;
        let room = s.level <= PERIOD;
        let (slept, event) = if s.wakes && room {
            (50, true)
        } else if s.wakes {
            let until = s.level - PERIOD;
            if until <= wait {
                (until, true)
            } else {
                (wait, false)
            }
        } else {
            (wait, false)
        };
        now += slept.max(20);
        if s.started {
            s.level -= slept.max(20);
            if s.level <= 0 {
                s.level = 0;
                s.started = false;
                silent_since = now;
                hidden = true;
            }
        }
        if hidden {
            hidden = false;
            xruns += 1;
            if !event {
                c.missed();
            }
            if c.underran() {
                restart = true;
                break;
            }
            continue;
        }
        if s.dead {
            s.level = 0;
            if !event {
                c.missed();
            }
            c.fed();
            hidden = true;
            continue;
        }
        if s.level <= PERIOD {
            if event {
                c.woke();
            } else {
                c.missed();
            }
            s.level += PERIOD;
            c.fed();
            if !s.started && s.level >= 2 * PERIOD {
                s.started = true;
                if silent_since > 0 {
                    gaps.push(now - silent_since);
                }
            }
        }
    }
    (gaps, xruns, c.on, restart, polls)
}
#[test]
fn healthy_sound_never_uses_its_own_clock() {
    let (gaps, x, on, r, _) = run(60, i64::MAX, i64::MAX, 100, false);
    assert!(gaps.is_empty() && x == 0 && !on && !r, "{gaps:?} {x}");
}
#[test]
fn lost_wakes_cost_one_gap_then_play_on() {
    let (gaps, x, on, r, polls) = run(300, 5_000_000, i64::MAX, 100, false);
    assert!(gaps.len() == 1 && gaps[0] < 130_000, "{gaps:?}");
    assert!(x == 1 && on && !r);
    assert!(polls < 300 * 700, "{polls}");
}
#[test]
fn returning_wakes_hand_the_clock_back() {
    let (gaps, x, on, r, _) = run(60, 5_000_000, 20_000_000, 100, false);
    assert!(gaps.len() == 1 && x == 1 && !on && !r, "{gaps:?} {x} {on}");
}
#[test]
fn a_dead_server_is_reported_once_and_soon() {
    let (_, x, on, r, polls) = run(60, 5_000_000, i64::MAX, 100, true);
    assert!(r && !on && x == MAX_UNDERRUNS, "{x}");
    assert!(polls < 2000);
}
#[test]
fn a_device_with_endless_room_does_not_spin() {
    for takes in [true, false] {
        let mut c = OwnClock::new(512, 48_000);
        c.missed();
        let (mut polls, mut waited) = (0u32, 0i64);
        while waited < 1000 && polls <= 2600 {
            polls += 1;
            waited += c.timeout(100) as i64;
            c.missed();
            if takes {
                c.fed();
            }
        }
        assert!(polls <= 2600, "{polls}");
    }
}

#[test]
fn a_stalled_write_does_not_keep_pulling_audio_from_the_application() {
    let mut clock = OwnClock::new(512, 48_000);
    let mut period = PlaybackPeriod::default();
    let mut buffer = [0];
    let mut callbacks = 0;
    clock.missed();
    for attempt in 0..=1501 {
        let wait = clock.timeout(100);
        if attempt <= 1500 {
            assert!(wait > 0);
        }
        clock.missed();
        let accepted = period
            .transfer(
                &mut buffer,
                |b| {
                    callbacks += 1;
                    b[0] = callbacks;
                },
                |b| {
                    assert_eq!(b[0], if attempt <= 1500 { 1 } else { 2 });
                    Ok(attempt >= 1500)
                },
            )
            .unwrap();
        if accepted {
            clock.fed();
        }
    }
    assert_eq!(callbacks, 2);
    assert_eq!(clock.underruns, 0);
}

#[test]
fn a_device_with_no_room_does_not_produce_callbacks_or_spin() {
    for (frames, rate) in [(1, 192_000), (512, 48_000), (8192, 8000)] {
        let mut clock = OwnClock::new(frames, rate);
        clock.missed();
        clock.fed();
        let long = period_timeout(100, frames, rate);
        assert_eq!(clock.timeout(long), 0);
        for _ in 0..3000 {
            assert!(!has_period(frames as i64 - 1, frames));
            assert!((1..=10).contains(&clock.timeout(long)));
        }
        assert_eq!(clock.underruns, 0);
        assert!(clock.on);
    }
}
