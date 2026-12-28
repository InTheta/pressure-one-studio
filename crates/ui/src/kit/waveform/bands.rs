// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a waveform is made of: how loud a file's low, middle and high frequencies are along it,
//! and the colors that say so (`docs/spec/waveforms.md` › Frequency colors).

use std::sync::atomic::{AtomicBool, Ordering};

use egui::Color32;
use suhina_engine::AudioData;
use suhina_session::{BandPeak, BandSplit};

use super::{Column, LEVELS, MAX_LANES};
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
/// The same on an Arrangement clip's own body, where a compact lane leaves the waveform a few points:
/// it has to read as the clip's text does.
const CLIP_CONTRAST: f32 = 3.0;
const MOST_CLIP_INK: f32 = 0.9;

/// One file's bands: the mean square of each, over the same stretches as its [`super::Peaks`] have.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bands {
    levels: Vec<Vec<[f32; 3]>>,
}

impl Bands {
    /// Splits `data` into its bands; `None` once `cancel` is set. It filters every sample, so it
    /// belongs on a worker.
    pub fn of(data: &AudioData, cancel: &AtomicBool) -> Option<Self> {
        let channels = usize::from(data.channels.max(1));
        if data.sample_rate == 0 {
            return Some(Self::default());
        }
        let mut splits = [BandSplit::new(data.sample_rate); MAX_LANES];
        let mut finest = Vec::with_capacity(data.samples.len() / channels / LEVELS[0] + 1);
        for chunk in data.samples.chunks(LEVELS[0] * channels) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let mut sums = [0.0f64; 3];
            let mut count = 0u32;
            for frame in chunk.chunks_exact(channels) {
                for (sample, split) in frame.iter().zip(&mut splits) {
                    for (sum, band) in sums.iter_mut().zip(split.split(*sample)) {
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

    /// How loud each band is from frame `from` to frame `to`, read as [`super::Peaks::column`] reads the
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
    mixed(squares, colors, true)
}

/// [`mix`]; with `lift` as bright as the colors it is made of, else their plain mean, which is no
/// lighter than they are.
fn mixed(squares: [f32; 3], colors: [Color32; 3], lift: bool) -> Option<Color32> {
    let mut shares = [0.0; 3];
    for ((share, square), weight) in shares.iter_mut().zip(squares).zip(WEIGHTS) {
        *share = square.max(0.0) * weight * weight;
    }
    let all: f32 = shares.iter().sum();
    if !(all.is_finite() && all > 0.0) {
        return None;
    }
    let mean = |of: &dyn Fn(Color32) -> u8| {
        shares.iter().zip(colors).map(|(share, color)| share * f32::from(of(color))).sum::<f32>() / all
    };
    let mixed = [0, 1, 2].map(|at| mean(&|color| color.to_array()[at]));
    let brightest = |color: Color32| color.to_array().into_iter().take(3).max().unwrap_or(0);
    // As bright as the colors it is made of: an even mix of them is a gray darker than any.
    let lift = if lift { mean(&brightest) / mixed.into_iter().fold(1.0, f32::max) } else { 1.0 };
    let [r, g, b] = mixed.map(|value| (value * lift).round().clamp(0.0, 255.0) as u8);
    Some(Color32::from_rgb(r, g, b))
}

/// The bands' colors as they read on `body`: each moved toward the body's own ink until it stands
/// out from it, so a red waveform shows on a red clip. The body is left as it is.
pub fn colors_on(body: Color32) -> [Color32; 3] {
    colors_within(body, CONTRAST, MOST_INK)
}

fn colors_within(body: Color32, contrast: f32, most: f32) -> [Color32; 3] {
    let ink = theme::text_on(body);
    COLORS.map(|color| {
        let mut shown = color;
        let mut share: f32 = 0.0;
        while share < most && theme::text_contrast(shown, body) < contrast {
            share = (share + 0.05).min(most);
            shown = motion::mix(color, ink, share);
        }
        shown
    })
}

/// The squares [`mix`] takes, of a stretch of rendered sound.
pub fn squares(peak: BandPeak) -> [f32; 3] {
    [peak.low, peak.mid, peak.high].map(|level| level.max(0.0).powi(2))
}

/// The dark plate a frequency-colored waveform is drawn on where it does not stand on a clip's own
/// color: nearly black, tinted by `around` (the clip's body, or Main's panel), so the bands show at
/// their full strength. `lit` for the selection's fill, which stays easier to tell.
pub fn plate(around: Color32, lit: bool) -> Color32 {
    motion::mix(around, Color32::from_rgb(12, 12, 14), if lit { 0.72 } else { 0.86 })
}

/// The bands' inks on an Arrangement clip: straight on its body, whose color runs on under the
/// waveform as it does under the name ([`ClipInks::on`]), or on a [`plate`] ([`ClipInks::on_plate`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipInks {
    bands: [Color32; 3],
    /// What the loud core of the waveform goes toward: the ink that reads on the body.
    core: Color32,
    /// The inks are lighter than the body, so a mix of them is kept as light.
    light: bool,
    /// The peaks are see-through, as a plain waveform's are.
    soft: bool,
}

impl ClipInks {
    /// On the dark `plate`, at the bands' own strength.
    pub fn on_plate(plate: Color32, share: f32) -> Self {
        let bands = colors_on(plate).map(|ink| motion::mix(plate, ink, share));
        Self { bands, core: plate, light: true, soft: true }
    }

    /// On `body`, `share` (0 to 1) of the way out of it: a muted clip's step back.
    pub fn on(body: Color32, share: f32) -> Self {
        let text = theme::text_on(body);
        let out = |ink: Color32| motion::mix(body, ink, share);
        Self {
            bands: colors_within(body, CLIP_CONTRAST, MOST_CLIP_INK).map(out),
            core: out(text),
            light: theme::text_contrast(text, Color32::BLACK) > theme::text_contrast(body, Color32::BLACK),
            soft: false,
        }
    }

    /// The colors of a stretch with `squares` in its bands; `None` for silence. On a clip's body the
    /// peaks are solid: see-through they were lost on one of nearly their lightness.
    pub fn colors(&self, squares: [f32; 3]) -> Option<super::Colors> {
        let peak = mixed(squares, self.bands, self.light)?;
        if self.soft {
            return Some(super::Colors::from(peak));
        }
        Some(super::Colors { peak, rms: motion::mix(peak, self.core, 0.25) })
    }
}

/// The colors of a clip's `columns`, as [`column_colors`].
pub fn clip_colors(
    columns: &[Column],
    squares: impl Fn(&Column) -> [f32; 3],
    inks: impl Fn(f32) -> ClipInks,
    silent: Color32,
) -> impl Fn(f32) -> super::Colors {
    let colors = columns.iter().map(|column| inks(column.x).colors(squares(column))).collect();
    by_column(columns, colors, silent)
}

/// The colors of `columns`, by what sounds in each (`squares`), in `inks`; `silent` where nothing
/// does.
pub fn column_colors(
    columns: &[Column],
    squares: impl Fn(&Column) -> [f32; 3],
    inks: impl Fn(&Column) -> [Color32; 3],
    silent: Color32,
) -> impl Fn(f32) -> super::Colors {
    let colors = columns.iter().map(|c| mix(squares(c), inks(c)).map(super::Colors::from)).collect();
    by_column(columns, colors, silent)
}

fn by_column(
    columns: &[Column],
    colors: Vec<Option<super::Colors>>,
    silent: Color32,
) -> impl Fn(f32) -> super::Colors + use<> {
    let first = columns.first().map_or(0.0, |column| column.x);
    let silent = super::Colors::from(silent);
    // Columns are a point apart.
    move |x| {
        let at = (x - first).max(0.0).round() as usize;
        colors.get(at.min(colors.len().saturating_sub(1))).copied().flatten().unwrap_or(silent)
    }
}

/// Whether waveforms outside the Arrangement's clips are colored by frequency in this window.
pub fn shown(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(egui::Id::unique("waveform-frequencies"))).unwrap_or(false)
}

pub fn show(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("waveform-frequencies"), on));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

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
        let even = mix([1.0, 1.0 / 1.96, 1.0 / 4.84], COLORS).unwrap().to_array();
        assert!(even.into_iter().take(3).max() >= Some(230), "as bright as its parts: {even:?}");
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

    /// On a clip's own body every sound reads, a lone band or any mix, at its peaks and its core,
    /// whatever the palette's color, theme and color strength made of the body.
    #[test]
    fn a_clips_inks_read_straight_on_its_body() {
        for surface in [Color32::from_rgb(26, 28, 32), Color32::from_rgb(243, 246, 244)] {
            for color in suhina_session::colors::PALETTE {
                for strength in [0.4, 0.82, 1.0] {
                    let body = motion::mix(surface, Color32::from_rgb(color.0, color.1, color.2), strength);
                    let inks = ClipInks::on(body, 1.0);
                    for (loudest, squares) in
                        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].into_iter().enumerate()
                    {
                        let colors = inks.colors(squares).unwrap();
                        assert_eq!(brightest(colors.peak), loudest, "{colors:?} on {body:?}");
                    }
                    for squares in [
                        [1.0, 0.0, 0.0],
                        [0.0, 1.0, 0.0],
                        [0.0, 0.0, 1.0],
                        [1.0, 0.51, 0.2],
                        [1.0, 0.51, 0.0],
                        [0.0, 0.4, 0.2],
                        [1.0, 0.0, 0.2],
                    ] {
                        let colors = inks.colors(squares).unwrap();
                        for shown in [colors.peak, colors.rms] {
                            let contrast = theme::text_contrast(shown, body);
                            assert!(contrast >= 2.95, "{squares:?} {shown:?} on {body:?}: {contrast}");
                        }
                    }
                    assert_eq!(inks.colors([0.0; 3]), None);
                }
            }
        }
    }

    #[test]
    fn the_bands_go_with_the_peaks_whoever_holds_them() {
        let data = Arc::new(AudioData { sample_rate: RATE, channels: 1, samples: sine(80.0, 9_600) });
        let whole = peaks(&data);
        // A copy let go of its samples before the bands are worked out has them too.
        let kept = whole.without_samples();
        assert!(kept.bands().is_none() && whole.lacks_bands() && !kept.lacks_bands(), "only samples can give them");
        whole.set_bands(Bands::of(&data, &AtomicBool::new(false)).unwrap());
        assert!(whole.bands().is_some() && kept.bands() == whole.bands() && !whole.lacks_bands());
    }
}
