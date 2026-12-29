// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Analyse decoded arrangement audio before a cut. No project mutations
//! or graph changes. Only the sample Arc crosses the editor's worker boundary.
use crate::{CommandError, Session, audio_timing::Mapping, commands::Args};
use serde_json::{Value, json};
use std::sync::Arc;
use suhina_model::AudioData;

/// Independent suggestions for the transport. Neither changes the project.
#[derive(Debug, Default, Clone)]
pub struct MusicEstimate {
    pub key: Option<suhina_media::KeyEstimate>,
    pub bpm: Option<f64>,
}

impl MusicEstimate {
    /// Inspect decoded audio on a worker. The beat grid needs contiguous audio,
    /// unlike key detection which can sample windows throughout a recording.
    pub fn source(data: &AudioData) -> Self {
        let mut result = Self::analyse(&data.samples, data.sample_rate, usize::from(data.channels));
        // Short, whole-bar loops don't have the six seconds needed for a pulse.
        if result.bpm.is_none() && data.frames() < data.sample_rate as usize * 6 {
            result.bpm = suhina_media::tempo::detect(data);
        }
        result
    }

    pub(crate) fn analyse(samples: &[f32], rate: u32, channels: usize) -> Self {
        if !(8000..=384000).contains(&rate) || !(1..=32).contains(&channels) {
            return Self::default();
        }
        let key = suhina_media::key::detect_interleaved(samples, rate, channels);
        let width = (24 * rate as usize).min(12_000_000 / channels);
        let frames = samples.len() / channels;
        let start = frames.saturating_sub(width) / 2;
        let span = &samples[start * channels..(start + frames.min(width)) * channels];
        let bpm = pulse(span, channels, f64::from(rate), 120.).map(|p| p.0);
        Self { key, bpm }
    }
}

#[derive(Clone)]
pub struct BeatSource {
    data: Arc<AudioData>,
    clip: u32,
    start: f64,
    end: f64,
    offset: f64,
    mapping: Mapping,
    tempo: f64,
    pub(crate) eligible: bool,
}

impl BeatSource {
    pub fn new(session: &Session, params: &Value) -> Result<Self, CommandError> {
        Self::read(session, params, false)
    }
    pub(crate) fn read(session: &Session, params: &Value, offline: bool) -> Result<Self, CommandError> {
        let (at, clip, region) = crate::clip_audio::audio_clip(session, params, "has a beat grid")?;
        if !matches!(at, crate::notes::ClipAt::Arrangement(..)) || clip.loop_range.is_some() {
            return Err("Choose a non-looping arrangement audio clip".into());
        }
        let project = session.project();
        let tempo = project.transport.tempo_bpm;
        if !(20.0..=999.0).contains(&tempo) || !project.transport.tempo_changes.is_empty() {
            return Err("Choose a constant project tempo for beat analysis".into());
        }
        let mapping = Mapping::of(&clip.audio, tempo).ok_or("The clip's warp map is not invertible")?;
        let data = match session.audio().files.get(region.pool_key().as_ref()) {
            Some(data) => Arc::clone(data),
            None if offline && session.player().is_none() && region.stream.is_none() => {
                let path = suhina_media::locate(
                    &region.file,
                    region.absolute_file.as_deref(),
                    session.audio_folder().ok_or("No project folder for offline analysis")?,
                    session.trusted(),
                )
                .ok_or("Missing audio in the project folder")?;
                Arc::new(suhina_media::decode_file(&path).map_err(|_| "Could not decode the clip audio")?)
            }
            None => return Err("Load this clip's audio before analysing it".into()),
        };
        if !(8000..=384000).contains(&data.sample_rate) || !(1..=32).contains(&data.channels) || data.frames() == 0 {
            return Err("No usable audio frames".into());
        }
        let eligible = project.arrangement.lanes.iter().flat_map(|l| &l.clips).all(|c| {
            c.start == 0.
                && c.offset == 0.
                && c.loop_range.is_none()
                && !c.audio.warped
                && c.audio.transpose == 0.
                && crate::audio_timing::region(project, c.content).is_some()
        });
        Ok(Self {
            data,
            clip: clip.id.0,
            start: clip.start,
            end: clip.start + clip.length,
            offset: clip.offset,
            mapping,
            tempo,
            eligible,
        })
    }

    pub fn unchanged(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
            && self.clip == other.clip
            && self.start == other.start
            && self.end == other.end
            && self.offset == other.offset
            && self.tempo == other.tempo
            && self.mapping == other.mapping
            && self.eligible == other.eligible
    }

    fn seconds(&self, beat: f64) -> f64 {
        self.mapping.seconds(self.offset + (beat - self.start) * self.mapping.rate())
    }

    fn beat(&self, seconds: f64) -> f64 {
        self.start + (self.mapping.beat(seconds) - self.offset) / self.mapping.rate()
    }

    pub fn analyse(&self, around: f64, lookback: f64) -> Result<Value, CommandError> {
        if !(self.start..=self.end).contains(&around) || !(0.125..=16.).contains(&lookback) {
            return Err("Use an arrangement beat inside the clip and a lookback of 0.125 to 16 beats".into());
        }
        let rate = f64::from(self.data.sample_rate);
        let channels = usize::from(self.data.channels);
        let frames = self.data.frames();
        let frame = |s: f64| ((s * rate).round() as usize).min(frames);
        let source_start = self.seconds(self.start);
        let source_end = self.seconds(self.end);
        let center = self.seconds(around);
        if !center.is_finite() || center < 0. || center > frames as f64 / rate + 0.001 {
            return Err("The requested beat is outside the recording".into());
        }
        let left = self.seconds((around - lookback).max(self.start));
        let right = self.seconds((around + 1.).min(self.end));
        if !left.is_finite() || !right.is_finite() || right - left > 24. || right <= left {
            return Err("Use a shorter analysis range".into());
        }
        // Keep context on both sides for the adaptive onset threshold, including at cut edges.
        let lo = frame(left - 0.15);
        let hi = frame(right + 0.15);
        let samples = self.data.samples.get(lo * channels..hi * channels).ok_or("Invalid clip range")?;
        if samples.len() > 24_000_000 {
            return Err("Use a shorter analysis range".into());
        }
        let attacks = suhina_stretch::transients(samples, channels, rate as f32);
        let mut hits = Vec::new();
        for index in attacks {
            let seconds = (lo + index) as f64 / rate;
            if seconds < left || seconds >= right {
                continue;
            }
            let stop = (index + (rate * 0.025) as usize).min(samples.len() / channels);
            let peak = samples[index * channels..stop * channels]
                .iter()
                .filter(|x| x.is_finite())
                .fold(0.0_f32, |a, x| a.max(x.abs()));
            if peak < 0.005 {
                continue;
            }
            let beat = self.beat(seconds);
            let guard = frame(seconds - 0.012) as f64 / rate;
            let cut = self.beat(guard).max(self.start);
            hits.push(json!({"beat":beat,"seconds":seconds,"frame":lo+index,"peak":peak,"before":beat<around,
              "safe_split_beat":if cut>self.start && cut<beat {Some(cut)} else {None}}));
        }
        // Sweep at most 48 seconds of the playing part, keeping the analysis near the review point.
        let a = frame((center - 24.).min(source_end - 48.).max(source_start));
        let b =
            frame(source_end).min(a.saturating_add((48. * rate) as usize)).min(a.saturating_add(12_000_000 / channels));
        let source = self.data.samples.get(a * channels..b * channels).unwrap_or_default();
        let estimate = pulse(source, channels, rate, self.tempo);
        let key = suhina_media::key::detect_interleaved(source, self.data.sample_rate, channels);
        let peak = hits.iter().filter_map(|h| h["peak"].as_f64()).fold(0., f64::max);
        let pickup = hits.iter().find(|h| h["before"] == true && h["peak"].as_f64().is_some_and(|p| p >= peak * 0.2));
        Ok(json!({"clip":self.clip,"project_bpm":self.tempo,"around":around,"lookback":lookback,"sample_rate":rate,
            "source_bpm":estimate.map(|e|e.0),"pulse_score":estimate.map(|e|e.1),"can_correct":self.eligible,
            "tempo_confidence":estimate.map_or(0., |e| e.1.clamp(0.,1.)),
            "half_bpm":estimate.map(|e|e.0/2.),"double_bpm":estimate.map(|e|e.0*2.),
            "key":key.as_ref().map(|k| &k.name),"camelot":key.as_ref().map(|k| k.camelot),
            "key_confidence":key.as_ref().map_or(0., |k| k.confidence),
            "pickup":pickup,"transients":hits}))
    }
}

// A long recording need not contain an integral number of bars. Correlate energy
// rises across several pulse lengths, refining the period at longer lags.
fn pulse(samples: &[f32], channels: usize, rate: f64, project: f64) -> Option<(f64, f64)> {
    let hop = (rate / 200.).round().max(1.) as usize;
    let hz = rate / hop as f64;
    let mut last = 0.;
    let onset: Vec<f64> = samples
        .chunks_exact(hop * channels)
        .map(|s| {
            let level = (s.iter().filter(|x| x.is_finite()).map(|x| f64::from(*x).powi(2)).sum::<f64>()
                / s.len() as f64)
                .sqrt();
            let rise = (level - last).max(0.);
            last = level;
            rise
        })
        .collect();
    if onset.len() < 1200 || onset.iter().filter(|x| **x > 0.01).count() < 8 {
        return None;
    }
    let mut smooth: Vec<f64> = onset.windows(3).map(|w| w[0] + w[1] * 2. + w[2]).collect();
    // Remove the baseline so uncorrelated noisy material does not suggest a pulse.
    let mean = smooth.iter().sum::<f64>() / smooth.len() as f64;
    for sample in &mut smooth {
        *sample -= mean;
    }
    let norm = smooth.iter().map(|x| x * x).sum::<f64>();
    if !norm.is_finite() || norm < 1e-6 {
        return None;
    }
    let mut cache = vec![None; smooth.len()];
    let mut correlation = |lag: usize| {
        if lag >= smooth.len() / 2 {
            return 0.;
        }
        *cache[lag].get_or_insert_with(|| smooth.iter().zip(&smooth[lag..]).map(|(a, b)| a * b).sum::<f64>() / norm)
    };
    let score = |period: f64, corr: &mut dyn FnMut(usize) -> f64| {
        let mut total = 0.;
        let mut weight = 0.0_f64;
        for n in [1., 2., 4., 8., 16., 32.] {
            let p = period * n;
            if p >= smooth.len() as f64 * 0.45 {
                break;
            }
            let frac = p.fract();
            let i = p as usize;
            total += corr(i) * (1. - frac) + corr(i + 1) * frac;
            weight += 1.;
        }
        total / weight.max(1.0_f64)
    };
    let mut best = (0., 0., 0.);
    for i in 600..=2100 {
        let bpm = f64::from(i) / 10.;
        let period = 60. * hz / bpm;
        let quality = score(period, &mut correlation);
        // Longer lags also agree at half speed. Prefer a common pulse when both
        // fit, but require direct support so a slow beat is not doubled on that basis.
        let lag = period as usize;
        let direct = correlation(lag).max(correlation(lag + 1));
        let prior = 0.75 + 0.25 * suhina_media::tempo::preference(bpm);
        let rank = (0.75 * quality + 0.25 * direct) * prior / (1. + 0.08 * (bpm / project).log2().abs());
        if rank > best.0 {
            best = (rank, bpm, quality);
        }
    }
    if best.2 < 0.2 {
        return None;
    }
    let rounded = best.1.round();
    let bpm = if (best.1 - rounded).abs() <= 0.2 { rounded } else { best.1 };
    Some((bpm, best.2))
}

pub(crate) fn analyse(session: &mut Session, p: &Value) -> Result<Value, CommandError> {
    let source = BeatSource::read(session, p, true)?;
    let args = Args::new(p);
    source.analyse(args.f64("around")?, args.opt_f64("lookback")?.unwrap_or(2.))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_stereo_stems_keep_their_pulse_without_an_exact_bar_count() {
        for bpm in [135., 175.] {
            let mut s = vec![0_f32; 8000 * 23 * 2];
            for n in 0..50 {
                let start = 2 * (317. + f64::from(n) * 8000. * 60. / bpm).round() as usize;
                for pair in s[start..start + 160].as_chunks_mut::<2>().0 {
                    pair.copy_from_slice(&[0.8, -0.8]);
                }
            }
            assert_eq!(pulse(&s, 2, 8000., bpm - 1.).unwrap().0, bpm);
        }
    }
    fn train(bpm: f64) -> Vec<f32> {
        let mut samples = vec![0.; 8000 * 20];
        for n in 0..50 {
            let start = (f64::from(n) * 480000. / bpm).round() as usize;
            if let Some(click) = samples.get_mut(start..start + 80) {
                click.fill(0.8);
            }
        }
        samples
    }

    #[test]
    fn octave_choices_follow_the_pulse_even_when_project_tempo_disagrees() {
        for (bpm, project) in [(128., 64.), (140., 70.), (64., 128.), (70., 140.)] {
            assert_eq!(pulse(&train(bpm), 1, 8000., project).unwrap().0, bpm);
        }
    }

    #[test]
    fn beat_grid_response_includes_source_key_and_tempo() {
        let mut samples = train(128.);
        for (i, x) in samples.iter_mut().enumerate() {
            for hz in [261.626, 329.628, 391.995] {
                *x += 0.05 * (std::f64::consts::TAU * hz * i as f64 / 8000.).sin() as f32;
            }
        }
        let mut source = BeatSource {
            data: Arc::new(AudioData { sample_rate: 8000, channels: 1, samples }),
            clip: 7,
            start: 0.,
            end: 40.,
            offset: 0.,
            mapping: Mapping::Linear { per_beat: 0.5, rate: 1. },
            tempo: 120.,
            eligible: true,
        };
        let result = source.analyse(4., 2.).unwrap();
        for field in [
            "clip",
            "project_bpm",
            "around",
            "lookback",
            "sample_rate",
            "source_bpm",
            "pulse_score",
            "can_correct",
            "pickup",
            "transients",
        ] {
            assert!(result.get(field).is_some(), "{field}");
        }
        assert_eq!(result["source_bpm"], 128.);
        assert_eq!(result["half_bpm"], 64.);
        assert_eq!(result["double_bpm"], 256.);
        assert_eq!(result["key"], "C major");
        assert_eq!(result["camelot"], "8B");
        for field in ["tempo_confidence", "key_confidence"] {
            let confidence = result[field].as_f64().unwrap();
            assert!(confidence > 0. && confidence <= 1.);
        }
        Arc::make_mut(&mut source.data).samples.fill(0.);
        let silent = source.analyse(4., 2.).unwrap();
        for field in ["source_bpm", "pulse_score", "half_bpm", "double_bpm", "key", "camelot"] {
            assert_eq!(silent.get(field), Some(&Value::Null));
        }
        assert_eq!(silent["tempo_confidence"], 0.);
        assert_eq!(silent["key_confidence"], 0.);
    }

    #[test]
    fn no_tempo_for_silence_or_one_hit() {
        let mut s = vec![0.; 80000];
        assert!(pulse(&s, 1, 8000., 120.).is_none());
        s[8000] = 1.;
        assert!(pulse(&s, 1, 8000., 120.).is_none());
    }
}
