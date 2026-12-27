// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::sample_edits::SampleEdits;
use suhina_device_sdk::sample_instrument::SliceAnalysis;
type Pcm = Arc<dyn AsRef<[f32]> + Send + std::marker::Sync>;
#[derive(Default)]
pub(super) struct Source {
    pcm: Option<Pcm>,
    channels: usize,
    pub rate: f64,
    pub frames: usize,
    analysis: SliceAnalysis,
    edits: Option<Arc<SampleEdits>>,
    manual: Option<Arc<[f64]>>,
}
pub(super) enum Selection {
    Whole,
    Pad(usize),
    Audition(usize),
}
impl Selection {
    fn index(&self, count: usize) -> Option<usize> {
        match *self {
            Self::Pad(i) => Some(i % count),
            Self::Audition(i) if i < count => Some(i),
            _ => None,
        }
    }
}
impl Source {
    pub fn region(&self, params: &ParamBank<COUNT>, tempo: f64, selection: Selection) -> Option<(f64, f64)> {
        let start = params.get(Start as usize);
        let end = params.get(End as usize);
        let frames = self.frames as f64;
        if start >= end || self.frames == 0 {
            return None;
        }
        if matches!(selection, Selection::Whole) {
            return Some((start * frames, end * frames));
        }
        let mode = params.get(SliceBy as usize);
        if mode == 3. && self.edits.is_none() {
            let marks = self.manual.as_deref().unwrap_or_default();
            let first = marks.partition_point(|x| *x <= start);
            let last = marks.partition_point(|x| *x < end);
            let i = selection.index(last.saturating_sub(first) + 1)?;
            let lo = if i == 0 { start } else { marks.get(first + i - 1).copied().unwrap_or(start) };
            let hi = marks.get(first + i).copied().unwrap_or(end).min(end);
            return Some((lo * frames, hi * frames));
        }
        // Legacy sampler waveform uses normalized sensitivity for beat divisions and region count.
        let mut values = [0.; 61];
        values[1] = start;
        values[2] = end;
        values[59] = params.get(Sensitivity as usize);
        values[60] = mode;
        let points = if let Some(edits) = self.edits.as_deref() {
            let mut points = [end; 129];
            points[0] = start;
            for (slot, x) in points[1..128].iter_mut().zip(self.analysis.edited_points(
                &values,
                self.frames,
                self.rate,
                tempo,
                edits,
            )) {
                *slot = x
            }
            points
        } else {
            self.analysis.points(&values, self.frames, self.rate, tempo)
        };
        let n = points.partition_point(|x| *x < end).clamp(1, 128);
        let i = selection.index(n)?;
        Some((points[i] * frames, points[i + 1] * frames))
    }
    pub fn read(&self, pos: f64, end: f64) -> [f64; 2] {
        let Some(pcm) = self.pcm.as_deref() else { return [0.; 2] };
        let data = pcm.as_ref();
        let i = pos as usize;
        let next = if ((i + 1) as f64) < end { i + 1 } else { i };
        std::array::from_fn(|side| {
            let at = |frame: usize| {
                let sample = data.get(frame * self.channels + side.min(self.channels - 1)).copied().unwrap_or_default();
                if sample.is_finite() { f64::from(sample).clamp(-16., 16.) } else { 0. }
            };
            let a = at(i);
            a + (at(next) - a) * pos.fract()
        })
    }
}
impl Voice {
    pub(super) fn read_position(&self) -> Option<f64> {
        // The final fractional frame holds the endpoint in either direction.
        let inside = if self.reverse { self.pos > self.lo - 1. } else { self.pos >= self.lo };
        (self.active && self.hi > self.lo && inside && self.pos < self.hi).then_some(self.pos.max(self.lo))
    }
}
impl SampleSource for BreakLab {
    fn audition_slice(&mut self, index: usize, velocity: f32, tempo: f64) -> bool {
        self.set_context(&ProcessContext { tempo, ..Default::default() });
        BreakLab::audition_slice(self, index, velocity)
    }
    fn release_slice(&mut self) {
        if self.voice.audition {
            self.stop();
        }
    }

    fn load_sample_edits(&mut self, edits: Option<Arc<SampleEdits>>) {
        self.source.edits = edits
    }
    fn swap_sample_edits(&mut self, edits: &mut Option<Arc<SampleEdits>>) {
        std::mem::swap(&mut self.source.edits, edits)
    }
    fn sample_position(&self) -> Option<f32> {
        self.voice.read_position().map(|pos| (pos / self.source.frames.max(1) as f64) as f32)
    }
    fn load_sample(&mut self, rate: u32, channels: u16, samples: Arc<[f32]>) {
        self.load_shared_sample(rate, channels, Arc::new(samples));
    }
    fn load_shared_sample(&mut self, rate: u32, channels: u16, samples: Pcm) {
        self.reset();
        let channels = usize::from(channels);
        let data = samples.as_ref().as_ref();
        if channels == 0 || rate == 0 || data.len() < channels {
            self.source = Source::default();
            return;
        }
        let frames = data.len() / channels;
        let rate = f64::from(rate);
        let analysis = SliceAnalysis::new(&data[..frames * channels], channels, rate);
        self.source = Source { pcm: Some(samples), rate, channels, frames, analysis, edits: None, manual: None };
    }
    fn load_sample_slices(&mut self, slices: Option<Arc<[f64]>>) {
        self.source.manual =
            slices.filter(|s| s.iter().all(|x| x.is_finite() && (0.0..=1.).contains(x)) && s.is_sorted());
    }
    fn swap_sample_slices(&mut self, slices: &mut Option<Arc<[f64]>>) {
        std::mem::swap(&mut self.source.manual, slices);
    }
}
