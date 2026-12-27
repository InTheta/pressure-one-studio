// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a waveform is made of: how loud a file's low, middle and high frequencies are along it,
//! and the colors that say so (`docs/spec/waveforms.md` › Frequency colors).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use egui::Color32;
use suhina_dsp::crossover::LinkwitzRiley;
use suhina_engine::AudioData;
use suhina_session::MAIN_WAVEFORM_CROSSOVERS;

use super::{LEVELS, MAX_LANES, Peaks};
use crate::kit::{motion, theme};

/// The colors of the low, middle and high bands. They say what the sound is made of, as a track's
/// color says which track it is, so they are the same in every theme.
pub const COLORS: [Color32; 3] =
    [Color32::from_rgb(255, 92, 77), Color32::from_rgb(52, 211, 153), Color32::from_rgb(56, 132, 255)];
/// How much louder the middle and the treble count for the color: music's level falls toward the
/// treble, and unweighted every mix would be red.
const WEIGHTS: [f32; 3] = [1.0, 1.4, 2.2];
/// The contrast a band's color keeps on a clip's body, and how far it may go to the body's ink for
/// it: far enough to read, not so far that the three look the same.
const CONTRAST: f32 = 2.0;
const MOST_INK: f32 = 0.6;

/// One file's bands: the mean square of each, over the same stretches as its [`Peaks`] have.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bands {
    levels: Vec<Vec<[f32; 3]>>,
}

impl Bands {
    /// Splits `data` into its bands; `None` once `cancel` is set. It filters every sample, so it
    /// belongs on a worker.
    pub fn of(data: &AudioData, cancel: &AtomicBool) -> Option<Self> {
        let channels = usize::from(data.channels.max(1));
        let rate = f64::from(data.sample_rate);
        if data.sample_rate == 0 {
            return Some(Self::default());
        }
        // Below half the rate, for a file too slow to hold the high band.
        let at = |frequency: f64| LinkwitzRiley::new(rate, frequency.min(rate * 0.45));
        let (low, high) = MAIN_WAVEFORM_CROSSOVERS;
        let mut splits = [(at(low), at(high)); MAX_LANES];
        let mut finest = Vec::with_capacity(data.samples.len() / channels / LEVELS[0] + 1);
        for chunk in data.samples.chunks(LEVELS[0] * channels) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let mut sums = [0.0f64; 3];
            let mut count = 0u32;
            for frame in chunk.chunks_exact(channels) {
                for (sample, (low, high)) in frame.iter().zip(&mut splits) {
                    let sample = if sample.is_finite() { f64::from(*sample) } else { 0.0 };
                    let (bass, rest) = low.split(sample);
                    let (mid, treble) = high.split(rest);
                    for (sum, band) in sums.iter_mut().zip([bass, mid, treble]) {
                        *sum += band * band;
                    }
                    count += 1;
                }
            }
            finest.push(sums.map(|sum| (sum / f64::from(count.max(1))) as f32));
        }
        let mut levels = vec![finest];
        for pair in LEVELS.windows(2) {
            let ratio = pair[1] / pair[0];
            let below = levels.last().map(Vec::as_slice).unwrap_or_default();
            levels.push(below.chunks(ratio).map(mean).collect());
        }
        Some(Self { levels })
    }

    /// How loud each band is from frame `from` to frame `to`, read as [`Peaks::column`] reads the
    /// peaks; the finest stretch around them when they are closer together.
    pub fn between(&self, from: f64, to: f64) -> [f32; 3] {
        if !(from.is_finite() && to.is_finite()) {
            return [0.0; 3];
        }
        let (from, to) = (from.min(to).max(0.0), from.max(to).max(0.0));
        let found = LEVELS.iter().zip(&self.levels).rev().find(|(frames, _)| **frames as f64 <= to - from);
        let Some((frames, buckets)) = found.or_else(|| LEVELS.iter().zip(&self.levels).next()) else {
            return [0.0; 3];
        };
        let first = (from / *frames as f64).floor() as usize;
        let last = ((to / *frames as f64).ceil() as usize).max(first.saturating_add(1)).min(buckets.len());
        buckets.get(first..last).map_or([0.0; 3], mean)
    }
}

fn mean(buckets: &[[f32; 3]]) -> [f32; 3] {
    let mut sums = [0.0f32; 3];
    for bucket in buckets {
        for (sum, band) in sums.iter_mut().zip(bucket) {
            *sum += band;
        }
    }
    sums.map(|sum| sum / buckets.len().max(1) as f32)
}

/// `colors` mixed by how loud each band is (`squares`: its level squared, so the loudest decides
/// and the mix does not turn gray); `None` for silence.
pub fn mix(squares: [f32; 3], colors: [Color32; 3]) -> Option<Color32> {
    let mut shares = [0.0; 3];
    for ((share, square), weight) in shares.iter_mut().zip(squares).zip(WEIGHTS) {
        *share = square.max(0.0) * weight * weight;
    }
    let all: f32 = shares.iter().sum();
    if !(all.is_finite() && all > 0.0) {
        return None;
    }
    let channel = |at: usize| {
        let sum: f32 = shares.iter().zip(&colors).map(|(share, color)| share * f32::from(color.to_array()[at])).sum();
        (sum / all).round() as u8
    };
    Some(Color32::from_rgb(channel(0), channel(1), channel(2)))
}

/// The bands' colors as they read on `body`: each moved toward the body's own ink until it stands
/// out from it, so a red waveform shows on a red clip. The body is left as it is.
pub fn colors_on(body: Color32) -> [Color32; 3] {
    let ink = theme::text_on(body);
    COLORS.map(|color| {
        let mut shown = color;
        let mut share = 0.0;
        while share < MOST_INK && theme::text_contrast(shown, body) < CONTRAST {
            share += 0.1;
            shown = motion::mix(color, ink, share);
        }
        shown
    })
}

/// The bands of decoded files, by the audio itself: the same name can be another file in another
/// project, and a file decoded again is new audio.
#[derive(Debug, Clone, Default)]
pub struct BandCache {
    /// By the audio's address, which the weak reference keeps from being used again.
    files: HashMap<usize, (Weak<AudioData>, Arc<Bands>)>,
}

impl BandCache {
    fn key(data: &Arc<AudioData>) -> usize {
        Arc::as_ptr(data) as usize
    }

    /// The bands of the file `peaks` were made from, once they are known.
    pub fn of(&self, peaks: &Peaks) -> Option<&Bands> {
        self.files.get(&Self::key(peaks.data()?)).map(|(_, bands)| bands.as_ref())
    }

    pub fn holds(&self, data: &Arc<AudioData>) -> bool {
        self.files.contains_key(&Self::key(data))
    }

    /// Keeps the bands of `data`, and lets go of those whose audio is gone.
    pub fn insert(&mut self, data: &Arc<AudioData>, bands: Bands) {
        self.files.retain(|_, (audio, _)| audio.strong_count() > 0);
        self.files.insert(Self::key(data), (Arc::downgrade(data), Arc::new(bands)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::waveform::peaks;

    const RATE: u32 = 48_000;

    fn sine(hz: f64, frames: usize) -> Vec<f32> {
        suhina_test_support::sine(hz, f64::from(RATE), frames, 0.5)
    }

    fn bands(samples: Vec<f32>, channels: u16, sample_rate: u32) -> Bands {
        Bands::of(&AudioData { sample_rate, channels, samples }, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn a_file_is_colored_by_where_its_low_middle_and_high_sounds_are() {
        // Each four of the coarsest stretches long.
        let part = LEVELS[2] * 4;
        let samples = [sine(80.0, part), sine(800.0, part), sine(8_000.0, part)].concat();
        let bands = bands(samples, 1, RATE);
        // From two of them down to closer than the finest stretch.
        for width in [32_768.0, 4_000.0, 300.0, 1.0] {
            for loudest in 0..3 {
                let from = (part * loudest + LEVELS[2]) as f64;
                let found = bands.between(from, from + width);
                assert!(
                    (0..3).all(|b| b == loudest || found[b] < found[loudest] * 0.05),
                    "{width} {loudest} {found:?}"
                );
                assert_eq!(mix(found, COLORS).map(brightest), Some(loudest));
            }
        }
        assert_eq!(bands.between(1e9, 2e9), [0.0; 3]);
        assert_eq!(bands.between(f64::NAN, 1.0), [0.0; 3]);
        assert_eq!(mix([0.0; 3], COLORS), None);
    }

    fn brightest(color: Color32) -> usize {
        let [r, g, b, _] = color.to_array();
        if r > g && r > b {
            0
        } else if g > b {
            1
        } else {
            2
        }
    }

    #[test]
    fn a_sound_on_the_right_alone_is_colored_too_and_odd_files_are_not_a_problem() {
        let right: Vec<f32> = sine(80.0, 9_600).into_iter().flat_map(|s| [0.0, s]).collect();
        let [low, mid, high] = bands(right, 2, RATE).between(2_000.0, 9_000.0);
        assert!(low > 0.01 && mid < low * 0.05 && high < low * 0.05);
        assert_eq!(bands(Vec::new(), 0, RATE).between(0.0, 100.0), [0.0; 3]);
        assert_eq!(bands(vec![0.5; 100], 1, 0).between(0.0, 100.0), [0.0; 3]);
        for rate in [1, 400, 4_000] {
            let found = bands([0.5, f32::NAN, f32::INFINITY, -0.5].repeat(500), 1, rate).between(0.0, 2_000.0);
            assert!(found.iter().all(|b| b.is_finite()), "{rate}: {found:?}");
        }
        let long = AudioData { sample_rate: RATE, channels: 1, samples: vec![0.0; 1_000] };
        assert!(Bands::of(&long, &AtomicBool::new(true)).is_none(), "given up");
    }

    #[test]
    fn the_colors_stand_out_on_any_body_and_stay_apart() {
        for body in [
            Color32::from_rgb(255, 153, 57),
            Color32::from_rgb(255, 83, 51),
            Color32::from_rgb(59, 208, 128),
            Color32::from_rgb(87, 192, 255),
            Color32::from_rgb(240, 240, 240),
            Color32::from_rgb(30, 30, 30),
        ] {
            let colors = colors_on(body);
            for (loudest, color) in colors.into_iter().enumerate() {
                assert!(theme::text_contrast(color, body) >= CONTRAST, "{color:?} on {body:?}");
                assert_eq!(brightest(color), loudest, "{color:?} on {body:?}");
            }
        }
    }

    #[test]
    fn the_cache_follows_the_audio_not_its_name() {
        let audio = |level| Arc::new(AudioData { sample_rate: RATE, channels: 1, samples: vec![level; 600] });
        let (first, second) = (audio(0.1), audio(0.2));
        let mut cache = BandCache::default();
        cache.insert(&first, Bands::default());
        assert!(cache.of(&peaks(&first)).is_some());
        assert!(cache.of(&peaks(&second)).is_none());
        assert!(cache.of(&peaks(&first).without_samples()).is_none());
        // Audio let go of is forgotten as the next comes in.
        drop(first);
        cache.insert(&second, Bands::default());
        assert_eq!(cache.files.len(), 1);
    }
}
