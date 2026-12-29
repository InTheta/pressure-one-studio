// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded, offline key estimation from sounding pitches in the source audio.

use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PitchClass {
    C,
    CSharp,
    D,
    DSharp,
    E,
    F,
    FSharp,
    G,
    GSharp,
    A,
    ASharp,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Major,
    Minor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyEstimate {
    pub root: PitchClass,
    pub mode: Mode,
    /// Profile fit and separation from the runner-up, in [0, 1]. Not a probability.
    pub confidence: f32,
    pub name: String,
    pub camelot: &'static str,
}

/// Estimate the key of mono PCM at concert pitch (A4 = 440 Hz).
pub fn detect_key(samples: &[f32], sample_rate: u32) -> Option<KeyEstimate> {
    detect_interleaved(samples, sample_rate, 1)
}

/// Analyze at most 80 evenly spaced Hann windows, mixing only those frames to mono.
pub fn detect_interleaved(samples: &[f32], sample_rate: u32, channels: usize) -> Option<KeyEstimate> {
    if !(8000..=384000).contains(&sample_rate) || !(1..=32).contains(&channels) {
        return None;
    }
    let frames = samples.len() / channels;
    // Average short blocks before decimation to bound the Goertzel work at high sample rates.
    let stride = sample_rate as usize / 8000;
    let rate = f64::from(sample_rate) / stride as f64;
    let len = (0.4 * rate).round() as usize;
    let width = len * stride;
    if frames < width {
        return None;
    }
    let count = (1 + (frames - width) / (width / 2)).min(80);
    let window: Vec<_> = (0..len).map(|i| 0.5 - 0.5 * (TAU * i as f64 / len as f64).cos()).collect();
    // Include a guard semitone on either side of C2..C7. A quarter-tone-wide
    // search picks up slightly detuned instruments and pitch-shifted samples.
    let coefficients = (35..=97)
        .map(|midi| {
            [-0.25, 0., 0.25].map(|delta| {
                let hz = 440.0 * 2.0_f64.powf((f64::from(midi - 69) + delta) / 12.0);
                2.0 * (TAU * hz / rate).cos()
            })
        })
        .collect::<Vec<_>>();
    let mut buffer = vec![0.; len];
    let mut chroma = [0.; 12];
    let step = (frames - width) / (count - 1).max(1);
    for i in 0..count {
        let start = step * i;
        let slice = samples.get(start * channels..(start + width) * channels)?;
        for ((out, w), block) in buffer.iter_mut().zip(&window).zip(slice.chunks_exact(stride * channels)) {
            *out = w * block.iter().map(|&x| f64::from(x)).sum::<f64>() / block.len() as f64;
        }
        // A stereo difference signal disappears in a mono fold-down. Fall back
        // to the first channel only when mixing has cancelled most of its energy.
        if channels == 2 {
            let side_energy = slice.as_chunks::<2>().0.iter().map(|x| f64::from(x[0]).powi(2)).sum::<f64>();
            if buffer.iter().map(|x| x * x).sum::<f64>() * (stride as f64) < 0.01 * side_energy {
                for ((out, w), block) in buffer.iter_mut().zip(&window).zip(slice.chunks_exact(stride * 2)) {
                    *out = w * block.iter().step_by(2).map(|&x| f64::from(x)).sum::<f64>() / stride as f64;
                }
            }
        }
        let energy = buffer.iter().map(|x| x * x).sum::<f64>();
        if !energy.is_finite() || energy < len as f64 * 1e-10 {
            continue;
        }
        let mut powers = [0.0; 63];
        for (power, probes) in powers.iter_mut().zip(&coefficients) {
            for &c in probes {
                let (mut prev, mut older) = (0., 0.);
                for x in &buffer {
                    (prev, older) = (x + c * prev - older, prev);
                }
                *power = f64::max(*power, prev * prev + older * older - c * prev * older);
            }
        }
        // A kick's broad spectrum can dominate several adjacent notes. Keep the
        // prominence above the neighbouring semitones, and taper the sub-bass
        // where the window cannot reliably resolve a semitone.
        let mut bins = [0.; 12];
        // Keep the full register for low chords with no upper voices. Probe 14 is C#3.
        let upper = powers[14..].iter().sum::<f64>() > 0.005 * len as f64 * energy;
        for (note, band) in powers.windows(3).enumerate() {
            let contrast = (band[1] - (band[0] + band[2]) * 0.5).max(0.);
            bins[note % 12] += contrast * if upper && note < 7 { 0.08 } else { 1. };
        }
        let total = bins.iter().sum::<f64>();
        // A Hann-windowed sine at a probe gives about N * energy / 3. Reject
        // broadband frames before folding random maxima into pitch classes.
        if total < 0.02 * len as f64 * energy {
            continue;
        }
        for (class, power) in chroma.iter_mut().zip(bins) {
            *class += (power / total).sqrt();
        }
    }
    classify(chroma)
}

fn normalize(mut values: [f64; 12]) -> Option<[f64; 12]> {
    let mean = values.iter().sum::<f64>() / 12.;
    for v in &mut values {
        *v -= mean;
    }
    let norm = values.iter().map(|v| v * v).sum::<f64>().sqrt();
    (norm > 0.).then(|| values.map(|v| v / norm))
}

fn classify(chroma: [f64; 12]) -> Option<KeyEstimate> {
    use PitchClass::*;
    const ROOTS: [(PitchClass, &str); 12] = [
        (C, "C"),
        (CSharp, "C#"),
        (D, "D"),
        (DSharp, "D#"),
        (E, "E"),
        (F, "F"),
        (FSharp, "F#"),
        (G, "G"),
        (GSharp, "G#"),
        (A, "A"),
        (ASharp, "A#"),
        (B, "B"),
    ];
    // Krumhansl-Schmuckler profiles in semitone order from the tonic.
    const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let peak = chroma.iter().copied().fold(0., f64::max);
    if chroma.iter().filter(|&&v| v > peak * 0.15).count() < 3 {
        return None;
    }
    let normalized = normalize(chroma)?;
    let mut winner = None;
    let (mut best, mut second) = (0., 0.);
    for (mode, profile, codes) in [
        (Mode::Major, MAJOR, ["8B", "3B", "10B", "5B", "12B", "7B", "2B", "9B", "4B", "11B", "6B", "1B"]),
        (Mode::Minor, MINOR, ["5A", "12A", "7A", "2A", "9A", "4A", "11A", "6A", "1A", "8A", "3A", "10A"]),
    ] {
        // A sustained third can otherwise tip a major chord toward the minor
        // key rooted on that third. Give a complete tonic triad a small bonus.
        let mut triad = [0.; 12];
        triad[0] = 1.;
        triad[if mode == Mode::Major { 4 } else { 3 }] = 1.;
        triad[7] = 1.;
        let chord = normalize(triad)?;
        let mut weights = normalize(profile)?;
        for (w, tone) in weights.iter_mut().zip(chord) {
            *w = 0.8 * *w + 0.2 * tone;
        }
        for (index, &(root, label)) in ROOTS.iter().enumerate() {
            let fit = weights.iter().enumerate().map(|(n, w)| w * normalized[(index + n) % 12]).sum::<f64>();
            if fit > best {
                second = best;
                best = fit;
                winner = Some((root, label, mode, codes[index]));
            } else if fit > second {
                second = fit;
            }
        }
    }
    let (root, label, mode, camelot) = winner?;
    let margin = best - second;
    if best < 0.55 || margin < 0.04 {
        return None;
    }
    let confidence = (best * (margin / 0.2).min(1.)).clamp(0., 1.) as f32;
    let quality = match mode {
        Mode::Major => "major",
        Mode::Minor => "minor",
    };
    Some(KeyEstimate { root, mode, confidence, name: format!("{label} {quality}"), camelot })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triads_and_arpeggios() {
        for (root, third, name, code) in
            [(36, 4, "C major", "8B"), (57, 3, "A minor", "8A"), (60, 4, "C major", "8B"), (54, 3, "F# minor", "11A")]
        {
            for rate in [8000, 44100, 48000] {
                for broken in [false, true] {
                    let notes = [root, root + third, root + 7].map(|n| 440. * 2.0_f64.powf(f64::from(n - 69) / 12.));
                    let samples = (0..rate * 3)
                        .map(|i| {
                            let t = f64::from(i) / f64::from(rate);
                            let tone = |hz: f64| (TAU * t * hz).sin() as f32 * 0.25;
                            if broken { tone(notes[(i / rate) as usize]) } else { notes.map(tone).iter().sum() }
                        })
                        .collect::<Vec<_>>();
                    let k = detect_key(&samples, rate).unwrap();
                    assert_eq!((k.name.as_str(), k.camelot), (name, code));
                    assert!((0.0..=1.).contains(&k.confidence));
                }
            }
        }
    }

    #[test]
    fn all_tonic_triads_follow_the_circle_of_fifths() {
        for (third, mode, suffix, first) in [(3, Mode::Minor, 'A', 8), (4, Mode::Major, 'B', 11)] {
            for n in 0..12 {
                let root = (first + 7 * n) % 12;
                let mut chroma = [0.; 12];
                for interval in [0, third, 7] {
                    chroma[(root + interval) % 12] = 1.;
                }
                let key = classify(chroma).unwrap();
                assert_eq!(key.root as usize, root);
                assert_eq!(key.mode, mode);
                assert_eq!(key.camelot, format!("{}{suffix}", n + 1));
            }
        }
        assert_eq!(classify([1.; 12]), None);
    }

    #[test]
    fn stereo_phase_cancellation_does_not_hide_a_chord() {
        let samples = (0..16000)
            .flat_map(|i| {
                let t = f64::from(i) * TAU / 8000.;
                let x = [261.626, 329.628, 391.995].map(|hz| (t * hz).sin() as f32 * 0.2).iter().sum::<f32>();
                [x, -x]
            })
            .collect::<Vec<_>>();
        assert_eq!(detect_interleaved(&samples, 8000, 2).unwrap().name, "C major");
    }

    #[test]
    fn detuned_chords_survive_a_louder_kick() {
        let rate = 8000;
        let samples = (0..rate * 8)
            .map(|i| {
                let seconds = f64::from(i) / f64::from(rate);
                let local = seconds % (60. / 128.);
                let kick = (TAU * (105. * local - 120. * local * local)).sin() * (-local * 16.).exp();
                let chord = [261.626, 329.628, 391.995].map(|f| (TAU * f * seconds * 1.012).sin()).iter().sum::<f64>();
                (kick * 0.7 + chord * 0.05) as f32
            })
            .collect::<Vec<_>>();
        assert_eq!(detect_key(&samples, rate).unwrap().name, "C major");
    }

    #[test]
    fn abstains_without_tonal_evidence() {
        let mut seed = 123_u32;
        let noise = (0..16000)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed as i32 as f32 / i32::MAX as f32
            })
            .collect::<Vec<_>>();
        for samples in [&noise[..], &[0.; 8000], &[f32::NAN; 8000], &noise[..500]] {
            assert_eq!(detect_key(samples, 8000), None);
        }
        assert_eq!(detect_key(&noise, 0), None);
        assert_eq!(detect_interleaved(&noise, 8000, 0), None);
    }
}
