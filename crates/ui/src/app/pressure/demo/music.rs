// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Night Signal. Original score and synthesized stems by the Suhina contributors,
//! released under CC0-1.0. This offline generator is the complete source. No samples.

use std::f32::consts::TAU;

const RATE: f32 = 48_000.0;
const BARS: usize = 16;
const STEP: f64 = 48_000.0 * 60.0 / (132.0 * 4.0);
type Frame = [f32; 2];

// Anchor every sixteenth to the absolute grid. Delay alternate hits by 15 ms.
fn frame(step: usize) -> usize {
    (STEP * (step as f64 + 0.13 * (step % 2) as f64)).round() as usize
}

fn hz(note: i32) -> f32 {
    440.0 * 2.0_f32.powf((note - 69) as f32 / 12.0)
}

fn hit(track: &mut [Frame], start: usize, seconds: f32, gain: f32, pan: f32, mut voice: impl FnMut(f32) -> f32) {
    let Some(tail) = track.get_mut(start..) else { return };
    let count = (seconds * RATE).round() as usize;
    for (i, sample) in tail.iter_mut().take(count).enumerate() {
        let fade = ((count - i) as f32 / 240.0).min(1.0);
        let x = voice(i as f32 / RATE) * gain * fade;
        sample[0] += x * (1.0 - pan);
        sample[1] += x * (1.0 + pan);
    }
}

fn drums(bar: usize, kick: &mut [Frame], snare: &mut [Frame], hats: &mut [Frame], seed: &mut u32) {
    let at = |step| frame(bar * 16 + step);
    let mut noise = || {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed as i32 as f32 / 2_147_483_648.0
    };
    let kicks: &[usize] = match bar {
        8 => &[],
        9 | 15 => &[0, 7],
        _ if bar % 4 == 3 => &[0, 3, 9, 14],
        _ if bar % 2 == 1 => &[0, 6, 10],
        _ => &[0, 7, 10],
    };
    for &step in kicks {
        hit(kick, at(step), 0.34, if step == 0 { 0.34 } else { 0.29 }, 0.0, |t| {
            let phase = TAU * (53.0 * t + 1.45 * (1.0 - (-87.0 * t).exp()));
            let body = (phase.sin() * 1.6).tanh() * (-12.0 * t).exp();
            body + noise() * 0.23 * (-540.0 * t).exp()
        });
    }
    for step in [4, 12, 3, 11, 14, 15] {
        let level = match step {
            4 | 12 if bar != 8 => 0.18,
            3 if bar % 4 == 2 => 0.034,
            11 if bar % 2 == 1 => 0.043,
            14 | 15 if bar % 4 == 3 && bar != 15 => 0.074,
            _ => continue,
        };
        let mut lp = 0.0;
        hit(snare, at(step) + 155, 0.26, level, 0.0, |t| {
            let n = noise();
            lp += 0.19 * (n - lp);
            let shell = (TAU * (182.0 * t + 0.31 * (1.0 - (-122.0 * t).exp()))).sin();
            let claps = if t < 0.026 { (-290.0 * (t % 0.013)).exp() } else { 0.0 };
            let snap = shell * (-29.0 * t).exp() + (n - lp) * (claps * 0.52 + (-19.0 * t).exp() * 0.88);
            1.4 * snap.tanh()
        });
    }
    for step in 0..16 {
        if (bar == 8 && step % 4 != 2) || (bar == 15 && step >= 12) {
            continue;
        }
        let level = match step % 4 {
            2 => 0.098,
            3 => 0.048,
            1 if (bar + step).is_multiple_of(3) => 0.040,
            0 => 0.026,
            _ => continue,
        };
        let open = step == 14 || (step == 6 && bar % 2 == 1);
        let mut last = 0.0;
        hit(hats, at(step), if open { 0.23 } else { 0.071 }, level, if step % 2 == 0 { -0.24 } else { 0.36 }, |t| {
            let n = noise();
            let high = n - last;
            last = n;
            let ring = (TAU * 7130.0 * t).sin() * (TAU * 2790.0 * t).sin();
            (0.69 * high + 0.32 * ring) * (if open { -22.0 } else { -79.0 } * t).exp()
        });
    }
}

// F minor, D flat, A flat and E flat. Keep the upper extensions close
// while the mono bass jumps an octave on the pickups.
const CHORDS: [(i32, [i32; 4]); 4] =
    [(29, [56, 60, 63, 67]), (25, [53, 60, 63, 68]), (32, [55, 60, 63, 70]), (27, [55, 60, 65, 70])];

fn harmony(bar: usize, bass: &mut [Frame], keys: &mut [Frame]) {
    let (root, chord) = CHORDS[bar % 4];
    let at = |step| frame(bar * 16 + step);
    let line: &[(usize, usize, i32)] = match bar {
        8 => &[],
        9 | 15 => &[(0, 7, 0), (8, 4, 7)],
        _ if bar.is_multiple_of(2) => &[(0, 5, 0), (6, 2, 12), (8, 3, 0), (11, 2, 7), (14, 2, 12)],
        _ => &[(0, 3, 0), (3, 2, 7), (6, 4, 0), (11, 3, 12), (15, 1, 7)],
    };
    for &(step, length, interval) in line {
        let duration = (at(step + length) - at(step)) as f32 / RATE;
        let f = hz(root + interval);
        hit(bass, at(step), duration, 0.16, 0.0, |t| {
            let p = TAU * f * t;
            let attack = (t * if step == 0 { 10.0 } else { 80.0 }).min(1.0);
            let env = attack * ((duration - t) * 25.0).min(1.0);
            let color = 0.25 + 0.47 * (-9.0 * t).exp();
            (p.sin() + color * (2.0 * p).sin() + 0.22 * (3.0 * p).sin()).tanh() * env
        });
    }
    for (i, note) in chord.into_iter().enumerate() {
        let f = hz(note);
        let pan = [-0.50, 0.42, -0.26, 0.38][i];
        hit(keys, at(0), 2.45, 0.026, pan, |t| {
            let env = (t * 4.0).min(1.0) * ((2.45 - t) * 1.4).min(1.0);
            let p = TAU * f * t;
            env * (p.sin() + 0.53 * (1.004 * p).sin() + 0.23 * (2.0 * p).sin())
        });
        for step in [0, 5, 10, 13] {
            if bar == 8 || (step == 13 && bar.is_multiple_of(2)) || (bar == 15 && step > 5) {
                continue;
            }
            hit(keys, at(step) + i * 62, 0.59, 0.047, -pan, |t| {
                let p = TAU * f * t;
                let tone = (p + 1.14 * (-16.0 * t).exp() * (2.0 * p).sin()).sin();
                tone * (t * 280.0).min(1.0) * (-9.0 * t).exp()
            });
        }
    }
}

fn signal(bar: usize, lead: &mut [Frame]) {
    let phrase: &[(usize, i32)] = match bar % 4 {
        0 => &[(0, 75), (2, 72), (5, 79), (8, 77), (13, 72)],
        1 => &[(3, 68), (6, 75), (7, 72), (11, 65)],
        2 => &[(0, 72), (2, 70), (5, 75), (9, 79), (11, 82), (14, 79)],
        _ if bar == 15 => &[(0, 77), (3, 75), (6, 72), (8, 77)],
        _ => &[(1, 77), (4, 70), (10, 67), (15, 72)],
    };
    for &(step, note) in phrase {
        let f = hz(note);
        let start = frame(bar * 16 + step);
        hit(lead, start, 0.84, 0.102, 0.06, |t| {
            let p = TAU * f * t + 0.08 * (TAU * 5.4 * t).sin();
            let strike = 1.35 * (-22.0 * t).exp() * (3.01 * p).sin();
            let sound = (p + strike).sin() + 0.26 * (2.002 * p).sin();
            sound * (t * 390.0).min(1.0) * (-5.8 * t).exp()
        });
        if bar >= 10 && step % 2 == 0 {
            hit(lead, start + 540, 0.55, 0.041, -0.52, |t| {
                (TAU * 0.501 * f * t).sin() * (t * 27.0).min(1.0) * (-6.0 * t).exp()
            });
        }
    }
}

/// The drums alone, mixed, for the first `bars` bars.
pub(super) fn beat(bars: usize) -> Vec<Frame> {
    let blank = || vec![[0.0; 2]; frame(16 * bars)];
    let (mut kick, mut snare, mut hats) = (blank(), blank(), blank());
    let mut seed = 0x6b70_f519;
    for bar in 0..bars {
        drums(bar, &mut kick, &mut snare, &mut hats, &mut seed);
    }
    for (sum, (snare, hats)) in kick.iter_mut().zip(snare.iter().zip(&hats)) {
        sum[0] += snare[0] + hats[0];
        sum[1] += snare[1] + hats[1];
    }
    kick
}

/// A sung vowel: first three formants in Hz.
type Vowel = [f32; 3];
const AH: Vowel = [760.0, 1220.0, 2600.0];
const OH: Vowel = [490.0, 910.0, 2500.0];
const EE: Vowel = [320.0, 2150.0, 2900.0];
const OO: Vowel = [350.0, 780.0, 2350.0];

/// One sung note: a glottal pulse with breath, vibrato and the small unsteadiness of a person,
/// through moving formants, after a short consonant of noise. Synthesized from nothing, as the rest
/// of the demo. HTDemucs 4 puts a line of these into its vocals (`the_real_model_splits_the_demo`):
/// a steadier, quieter one went with the chords.
fn sing(track: &mut [Frame], start: usize, seconds: f32, note: i32, (from, to): (Vowel, Vowel), seed: &mut u32) {
    const WIDTHS: [f32; 5] = [80.0, 100.0, 140.0, 200.0, 260.0];
    const LEVELS: [f32; 5] = [1.0, 0.62, 0.36, 0.25, 0.15];
    const ABOVE: [f32; 2] = [3500.0, 4500.0];
    const PEAK: f32 = 0.42;
    const CLOSED: f32 = 0.6;
    let Some(tail) = track.get_mut(start..) else { return };
    let count = (seconds * RATE) as usize;
    let mut noise = || {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed as i32 as f32 / 2_147_483_648.0
    };
    // How far the pitch wanders, in semitones, and the loudness, each between random points.
    let points = |every: usize, size: f32, noise: &mut dyn FnMut() -> f32| -> Vec<f32> {
        (0..count / every + 2).map(|_| size * noise()).collect()
    };
    let wander = points(2400, 0.1, &mut noise);
    let shimmer = points(240, 0.085, &mut noise);
    let between = |points: &[f32], every: usize, i: usize| {
        let (at, part) = (i / every, (i % every) as f32 / every as f32);
        let point = |k: usize| points.get(k).copied().unwrap_or_default();
        point(at) + (point(at + 1) - point(at)) * part
    };
    let (mut phase, mut last_flow, mut last_noise) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut state = [[0.0_f32; 2]; 5];
    for (i, sample) in tail.iter_mut().take(count).enumerate() {
        let t = i as f32 / RATE;
        let n = noise();
        // A scoop up to the note, then vibrato as it is held.
        let bend = -0.8 * (-20.0 * t).exp() + 0.3 * (TAU * 5.4 * t).sin() * ((t - 0.18) * 4.0).clamp(0.0, 1.0);
        phase = (phase + hz(note) * 2.0_f32.powf((bend + between(&wander, 2400, i)) / 12.0) / RATE).fract();
        let flow = if phase < PEAK {
            0.5 - 0.5 * (TAU * 0.5 * phase / PEAK).cos()
        } else if phase < CLOSED {
            (TAU * 0.25 * (phase - PEAK) / (CLOSED - PEAK)).cos()
        } else {
            0.0
        };
        let strong = flow * (1.0 + between(&shimmer, 240, i));
        let voiced = ((t - 0.045) * 18.0).clamp(0.0, 1.0) * ((seconds - t) * 10.0).clamp(0.0, 1.0);
        let source = ((strong - last_flow) * 9.0 + n * 0.035 * (0.3 + flow)) * voiced;
        last_flow = strong;
        let glide = ((t / seconds - 0.25) / 0.45).clamp(0.0, 1.0);
        let mut out = 0.0;
        for (k, [y1, y2]) in state.iter_mut().enumerate() {
            let f = match (from.get(k), to.get(k)) {
                (Some(a), Some(b)) => a + (b - a) * glide,
                _ => ABOVE[k - from.len()],
            };
            let r = (-0.5 * TAU * WIDTHS[k] / RATE).exp();
            let y = (1.0 - r) * 7.0 * source + 2.0 * r * (TAU * f / RATE).cos() * *y1 - r * r * *y2;
            (*y2, *y1) = (*y1, y);
            out += y * LEVELS[k];
        }
        let consonant = (n - last_noise) * 0.04 * (t * 160.0).min(1.0) * (1.0 - t / 0.07).max(0.0);
        last_noise = n;
        let x = out * 0.034 + consonant;
        sample[0] += x;
        sample[1] += x;
    }
}

/// Four bars as one stereo mix with a sung line in place of the bell, for splitting into stems:
/// drums, bass, chords and a voice are all in it. Short, so that a split does not take long.
pub(super) fn sung_mix() -> Vec<Frame> {
    const BARS: usize = 4;
    let blank = || vec![[0.0; 2]; frame(16 * BARS)];
    let (mut kick, mut snare, mut hats) = (blank(), blank(), blank());
    let (mut bass, mut keys) = (blank(), blank());
    let mut seed = 0x6b70_f519;
    for bar in 0..BARS {
        drums(bar, &mut kick, &mut snare, &mut hats, &mut seed);
        harmony(bar, &mut bass, &mut keys);
    }
    let voice = voice(BARS);
    let mut mix = kick;
    for (i, sum) in mix.iter_mut().enumerate() {
        for part in [&snare, &hats, &bass, &keys, &voice] {
            sum[0] += part[i][0];
            sum[1] += part[i][1];
        }
    }
    for (i, sample) in mix.iter_mut().rev().take(4800).enumerate() {
        let gain = i as f32 / 4800.0;
        *sample = [sample[0] * gain, sample[1] * gain];
    }
    mix
}

/// The sung line on its own.
pub(super) fn voice(bars: usize) -> Vec<Frame> {
    let mut voice = vec![[0.0; 2]; frame(16 * bars)];
    let mut seed = 0x51c6_0b37;
    // Bar, sixteenth, length in sixteenths, note, vowels.
    for (bar, step, length, note, vowels) in [
        (0, 0, 5, 60, (AH, AH)),
        (0, 6, 3, 63, (EE, EE)),
        (0, 10, 6, 65, (OH, OO)),
        (1, 2, 4, 65, (AH, AH)),
        (1, 7, 3, 63, (OH, OH)),
        (1, 11, 5, 60, (EE, AH)),
        (2, 0, 5, 63, (OO, OH)),
        (2, 6, 3, 67, (AH, AH)),
        (2, 10, 6, 68, (AH, EE)),
        (3, 2, 4, 67, (OH, OH)),
        (3, 7, 7, 63, (AH, OO)),
    ] {
        if bar < bars {
            let seconds = (STEP * f64::from(length) / 48_000.0) as f32;
            sing(&mut voice, frame(bar * 16 + step), seconds, note, vowels, &mut seed);
        }
    }
    voice
}

/// Render the six source tracks on the project worker, before engine playback.
pub(super) fn synthesize() -> Vec<(&'static str, Vec<Frame>)> {
    let blank = || vec![[0.0; 2]; frame(16 * BARS)];
    let (mut kick, mut snare, mut hats) = (blank(), blank(), blank());
    let (mut bass, mut keys, mut lead) = (blank(), blank(), blank());
    let mut seed = 0x6b70_f519;
    for bar in 0..BARS {
        drums(bar, &mut kick, &mut snare, &mut hats, &mut seed);
        harmony(bar, &mut bass, &mut keys);
        signal(bar, &mut lead);
    }
    // Cross-feed a dotted eighth echo between the speakers.
    let delay = (STEP * 3.0).round() as usize;
    for i in delay..lead.len() {
        let [l, r] = lead[i - delay];
        lead[i][0] += r * 0.45;
        lead[i][1] += l * 0.23;
    }
    let mut stems = vec![
        ("Kick", kick),
        ("Snare", snare),
        ("Hats", hats),
        ("Sub bass", bass),
        ("Cloud keys", keys),
        ("Signal", lead),
    ];
    for (_, track) in &mut stems {
        for (i, sample) in track.iter_mut().rev().take(9600).enumerate() {
            let gain = i as f32 / 9600.0;
            sample[0] *= gain;
            sample[1] *= gain;
        }
    }
    stems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_grid_and_repeatable_drums() {
        assert_eq!(frame(16 * BARS), 1_396_364);
        assert!(frame(1) * 2 > frame(2));
        let blank = || vec![[0.0; 2]; frame(16)];
        let (mut kick, mut snare, mut hats) = (blank(), blank(), blank());
        drums(0, &mut kick, &mut snare, &mut hats, &mut 47);
        let mut copy = blank();
        drums(0, &mut copy, &mut blank(), &mut blank(), &mut 47);
        assert_eq!(kick, copy);
        for track in [&kick, &snare, &hats] {
            assert!(track.iter().any(|s| s[0].abs() > 0.01));
        }
    }

    #[test]
    fn the_mix_to_split_is_short_leaves_headroom_and_has_a_voice_in_it() {
        let (mix, voice) = (sung_mix(), voice(4));
        assert_eq!((mix.len(), voice.len()), (frame(64), frame(64)));
        assert!(mix.len() < 8 * 48_000);
        assert!(mix.iter().flatten().all(|s| s.abs() < 0.95 && s.is_finite()));
        let power = |x: &[Frame]| x.iter().flatten().map(|s| s * s).sum::<f32>() / (2 * x.len()) as f32;
        let part = 10.0 * (power(&voice) / power(&mix)).log10();
        assert!((-12.0..0.0).contains(&part), "the voice is {part:.1} dB of the mix");
    }

    #[test]
    fn demo_stems_align_and_leave_headroom() {
        let stems = synthesize();
        assert_eq!(stems.len(), 6);
        let frames = frame(16 * BARS);
        let mut mix = vec![[0.0; 2]; frames];
        for (_, track) in stems {
            assert_eq!(track.len(), frames);
            assert_eq!(track.last(), Some(&[0.0; 2]));
            assert!(track.iter().any(|s| s[0].abs() > 0.05));
            for (sum, sample) in mix.iter_mut().zip(track) {
                sum[0] += sample[0];
                sum[1] += sample[1];
            }
        }
        assert!(mix.iter().flatten().all(|s| s.abs() < 0.71));
    }
}
