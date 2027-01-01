// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Decoded audio and the pool of it a project plays ([`AudioData`], [`AudioPool`]). They live in
//! the model, which depends on nothing, so a crate that decodes files (`media`) needs neither the
//! engine nor every device the engine builds (#764 › 11). The engine re-exports both.

use std::collections::HashMap;
use std::sync::Arc;

/// Decoded audio, interleaved f32.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioData {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl AsRef<[f32]> for AudioData {
    fn as_ref(&self) -> &[f32] {
        &self.samples
    }
}

impl AudioData {
    /// How many frames it holds (samples per channel).
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    /// The stereo sample at `seconds` into the file, linearly interpolated; silence outside it.
    pub fn stereo_at(&self, seconds: f64) -> (f32, f32) {
        self.frame_at(seconds * f64::from(self.sample_rate))
    }

    /// The stereo sample at frame `position` of the file (fractional frames interpolate
    /// linearly); silence outside it. Mono plays on both sides.
    pub fn frame_at(&self, position: f64) -> (f32, f32) {
        let channels = usize::from(self.channels.max(1));
        // Past the end (a huge or infinite position from hostile warp markers or offsets
        // included) is silence, before the cast could saturate; NaN fails this too.
        if !(position >= 0.0 && position < self.frames() as f64) {
            return (0.0, 0.0);
        }
        let index = position.floor() as usize;
        let fraction = (position - position.floor()) as f32;
        let frame = |i: usize| -> (f32, f32) {
            let base = i.saturating_mul(channels);
            let left = self.samples.get(base).copied().unwrap_or(0.0);
            let right =
                if channels > 1 { self.samples.get(base.saturating_add(1)).copied().unwrap_or(0.0) } else { left };
            (left, right)
        };
        let (l0, r0) = frame(index);
        let (l1, r1) = frame(index.saturating_add(1));
        (l0 + (l1 - l0) * fraction, r0 + (r1 - r0) * fraction)
    }
}

/// The audio a project needs, prepared before playback.
#[derive(Debug, Clone, Default)]
pub struct AudioPool {
    /// Decoded files, keyed by the `file` string of the project's audio regions.
    pub files: HashMap<String, Arc<AudioData>>,
    #[cfg(target_arch = "wasm32")]
    pub ranges: HashMap<String, Arc<FrameCache>>,
}

impl AudioPool {
    pub fn new() -> Self {
        Self::default()
    }
}

// Three independently decoded pages per file. The host supplies them between blocks.
// Only the direct arrangement reader uses this cache. Stretch and sampler sources
// still require a resident sample.
#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
pub struct FrameCache {
    frames: usize,
    page: usize,
    pages: std::sync::Mutex<[Option<(usize, AudioData)>; 3]>,
    misses: std::sync::atomic::AtomicUsize,
    missing: std::sync::atomic::AtomicUsize,
}

#[cfg(target_arch = "wasm32")]
impl FrameCache {
    pub fn new(frames: usize, page: std::num::NonZeroUsize) -> Self {
        Self {
            frames,
            page: page.get(),
            pages: Default::default(),
            misses: Default::default(),
            missing: Default::default(),
        }
    }

    pub fn supply(&self, first: usize, audio: AudioData) -> bool {
        if audio.channels != 2
            || audio.sample_rate != 48000
            || first >= self.frames
            || !first.is_multiple_of(self.page)
            || audio.frames() != self.page.min(self.frames - first)
        {
            return false;
        }
        let Ok(mut pages) = self.pages.try_lock() else { return false };
        pages[(first / self.page) % 3] = Some((first, audio));
        true
    }

    pub fn misses(&self) -> (usize, usize) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.misses.load(Relaxed), self.missing.load(Relaxed))
    }

    pub fn stereo_at(&self, seconds: f64) -> (f32, f32) {
        let position = seconds * 48000.0;
        if !(0.0..self.frames as f64).contains(&position) {
            return (0., 0.);
        }
        let index = position.floor() as usize;
        let fraction = (position - position.floor()) as f32;
        let silence = |frame: usize| {
            use std::sync::atomic::Ordering::Relaxed;
            self.missing.store(frame / self.page * self.page, Relaxed);
            self.misses.fetch_add(1, Relaxed);
            (0., 0.)
        };
        let Ok(pages) = self.pages.try_lock() else { return silence(index) };
        let read = |i: usize| {
            if i >= self.frames {
                return Some((0., 0.));
            }
            let (first, data) = pages[(i / self.page) % 3].as_ref()?;
            let base = i.checked_sub(*first)?.checked_mul(2)?;
            Some((*data.samples.get(base)?, *data.samples.get(base + 1)?))
        };
        let Some((l, r)) = read(index) else { return silence(index) };
        if fraction == 0.0 {
            return (l, r);
        }
        let Some((x, y)) = read(index + 1) else { return silence(index + 1) };
        (l + (x - l) * fraction, r + (y - r) * fraction)
    }
}
