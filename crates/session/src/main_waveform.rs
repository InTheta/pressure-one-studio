// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What Main plays along the arrangement, as three frequency bands' peaks: the waveform the
//! Arrangement draws under Main (`docs/spec/arrangement-editing.md` › Main's waveform). It is an
//! offline render of the project as it is heard, solos, mutes and faders included, run on a worker
//! from a snapshot, so it costs the audio thread nothing.

use std::sync::atomic::{AtomicBool, Ordering};

use suhina_dsp::crossover::LinkwitzRiley;
use suhina_engine::{RenderInputs, RenderOptions, Renderer};

use crate::{CommandError, ExportData, Session};

/// Where the low band ends and where the high one begins, in Hz.
pub const MAIN_WAVEFORM_CROSSOVERS: (f64, f64) = (250.0, 2_500.0);
/// Peaks a beat, fewer in a project so long that they would pass [`MAX_PEAKS`].
const PEAKS_PER_BEAT: f64 = 64.0;
const MAX_PEAKS: f64 = 1_048_576.0;
const BLOCK_FRAMES: usize = 512;
/// The rate rendered at while no output is open.
const DEFAULT_RATE: u32 = 48_000;

/// The largest level of either side in one stretch of Main: of each band, and of the whole sound.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BandPeak {
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    pub full: f32,
}

impl BandPeak {
    /// The larger of the two in each band.
    pub fn max(self, other: Self) -> Self {
        Self {
            low: self.low.max(other.low),
            mid: self.mid.max(other.mid),
            high: self.high.max(other.high),
            full: self.full.max(other.full),
        }
    }
}

/// Main's peaks along the arrangement, evenly spaced in beats, so they line up with the clips
/// through tempo changes.
#[derive(Debug, Clone, PartialEq)]
pub struct MainWaveform {
    pub peaks_per_beat: f64,
    pub peaks: Vec<BandPeak>,
    /// What the render left out: plug-ins that are not installed or could not start.
    pub notices: Vec<String>,
}

impl MainWaveform {
    /// The largest peaks from beat `from` to beat `to`, silence where nothing was rendered.
    pub fn between(&self, from: f64, to: f64) -> BandPeak {
        if !(from.is_finite() && to.is_finite()) || to <= 0.0 {
            return BandPeak::default();
        }
        // A cast from a float saturates, so a beat far outside is only an empty stretch.
        let first = (from.max(0.0) * self.peaks_per_beat).floor() as usize;
        let end = ((to * self.peaks_per_beat).ceil() as usize).max(first.saturating_add(1)).min(self.peaks.len());
        self.peaks.get(first..end).unwrap_or_default().iter().copied().fold(BandPeak::default(), BandPeak::max)
    }
}

/// What the sound of Main depends on, cheap to read every frame: while it stays the same, so does
/// the waveform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainWaveformStamp {
    changes: u64,
    plugin_edits: u64,
    audio_files: usize,
    device_files: u64,
    take_solo: Option<(suhina_model::TrackId, usize)>,
    audition: Option<u64>,
    implicit_tones: bool,
}

/// A snapshot to render Main's waveform from, on any thread.
pub struct MainWaveformJob {
    data: ExportData,
    device_files: u64,
    sample_rate: u32,
}

impl std::fmt::Debug for MainWaveformJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MainWaveformJob").field("sample_rate", &self.sample_rate).finish_non_exhaustive()
    }
}

impl Session {
    /// What [`Session::main_waveform_job`] would render, to tell whether a waveform is current.
    pub fn main_waveform_stamp(&self) -> MainWaveformStamp {
        MainWaveformStamp {
            changes: self.change_count(),
            plugin_edits: self.plugins.edits.revision(),
            audio_files: self.audio.pool.files.len(),
            device_files: self.device_file_loads(),
            take_solo: self.take_solo,
            audition: self.sample_audition.as_ref().map(|a| a.token),
            implicit_tones: self.live.implicit_tones,
        }
    }

    /// A snapshot of the project as it is heard now. Plug-ins keep the state they last gave: none
    /// is asked, so this never waits for a host.
    pub fn main_waveform_job(&mut self) -> MainWaveformJob {
        let states = self.plugins.known_states();
        let mut project = match self.heard_project() {
            Some(heard) => {
                let open = std::mem::replace(&mut self.project, heard);
                let project = self.with_states(&states);
                self.project = open;
                project
            }
            None => self.with_states(&states),
        };
        // Markers are not heard; without them an edit of one leaves the snapshot equal to the last.
        project.arrangement.markers = Vec::new().into();
        let sample_rate = self.player().and_then(crate::Player::output_info).map_or(DEFAULT_RATE, |i| i.sample_rate);
        MainWaveformJob {
            data: ExportData {
                implicit_tones: self.live.implicit_tones,
                project,
                warnings: Vec::new(),
                audio: self.audio.pool.clone(),
                assets: self.device_assets().clone(),
                plugins: self.plugins.env_handle(),
                folder: None,
                trusted: self.audio.trusted.clone(),
                title: String::new(),
                frozen: self.frozen_files(),
            },
            device_files: self.device_file_loads(),
            sample_rate,
        }
    }
}

impl MainWaveformJob {
    /// Whether both render the same sound: nothing needs rendering again when an edit changed
    /// only what is not heard.
    pub fn sounds_like(&self, other: &Self) -> bool {
        let files = &self.data.audio.files;
        self.sample_rate == other.sample_rate
            && self.device_files == other.device_files
            && self.data.implicit_tones == other.data.implicit_tones
            && files.len() == other.data.audio.files.len()
            && files.iter().all(|(name, data)| {
                other.data.audio.files.get(name).is_some_and(|theirs| std::sync::Arc::ptr_eq(data, theirs))
            })
            // The id counter moves on with a marker too, and is not heard either.
            && suhina_model::Project { next_id: other.data.project.next_id, ..self.data.project.clone() }
                == other.data.project
    }

    /// Renders Main and sums it up. `Ok(None)` once `cancel` is set, checked every block.
    pub fn render(&self, cancel: &AtomicBool) -> Result<Option<MainWaveform>, CommandError> {
        let stopped = || cancel.load(Ordering::Relaxed);
        if stopped() {
            return Ok(None);
        }
        let data = &self.data;
        let rate = self.sample_rate;
        // `started` stays whole until the end: dropping it ends the plug-ins' processes.
        let (frozen, started) =
            data.frozen.start(&data.project, &data.audio, data.plugins.as_deref(), rate, data.implicit_tones);
        let notices = started.notices.clone();
        let mut renderer = Renderer::build(
            &data.project,
            RenderInputs::from_audio(&data.audio, crate::devices())
                .with_assets(&data.assets)
                .with_plugins(started.plugins)
                .with_frozen(frozen),
            rate,
            RenderOptions::PLAYING,
        )
        .map_err(|e| e.to_string())?;
        renderer.set_offline(true);
        renderer.set_implicit_tones(data.implicit_tones);
        renderer.set_follow_loop(false);

        // Everything comes out this much later than its beat.
        let mut skip = renderer.latency() as usize;
        let mut left = renderer.length();
        let mut summary = Summary::new(data.project.transport.tempo_map(f64::from(rate)), rate, left);
        let mut block = [0.0f32; BLOCK_FRAMES * 2];
        while left > 0 {
            if stopped() {
                return Ok(None);
            }
            renderer.process(&mut block);
            let heard = block.as_chunks::<2>().0.get(skip.min(BLOCK_FRAMES)..).unwrap_or_default();
            skip = skip.saturating_sub(BLOCK_FRAMES);
            for frame in heard.iter().take(usize::try_from(left).unwrap_or(usize::MAX)) {
                summary.add(*frame);
            }
            left = left.saturating_sub(heard.len() as u64);
        }
        Ok(Some(summary.finish(notices)))
    }
}

/// The peaks being gathered, a frame at a time.
struct Summary {
    map: suhina_model::TempoMap,
    peaks_per_beat: f64,
    peaks: Vec<BandPeak>,
    now: BandPeak,
    frame: f64,
    /// The frame the next peak begins at.
    next: f64,
    /// Each side's crossovers, the low one and the high one.
    bands: [(LinkwitzRiley, LinkwitzRiley); 2],
}

impl Summary {
    /// For `length` frames at `rate`; `map` counts its time in those frames.
    fn new(map: suhina_model::TempoMap, rate: u32, length: u64) -> Self {
        let beats = map.beat_at(length as f64);
        let mut peaks_per_beat = PEAKS_PER_BEAT;
        while beats * peaks_per_beat > MAX_PEAKS && peaks_per_beat > 1.0 {
            peaks_per_beat /= 2.0;
        }
        let (low, high) = MAIN_WAVEFORM_CROSSOVERS;
        let side = (LinkwitzRiley::new(f64::from(rate), low), LinkwitzRiley::new(f64::from(rate), high));
        let next = map.time_at(1.0 / peaks_per_beat);
        Self { map, peaks_per_beat, peaks: Vec::new(), now: BandPeak::default(), frame: 0.0, next, bands: [side, side] }
    }

    fn add(&mut self, frame: [f32; 2]) {
        // At a very fast tempo a peak can be shorter than a frame: the ones passed over are empty.
        while self.frame >= self.next && (self.peaks.len() as f64) < MAX_PEAKS {
            self.peaks.push(std::mem::take(&mut self.now));
            self.next = self.map.time_at((self.peaks.len() + 1) as f64 / self.peaks_per_beat);
        }
        self.frame += 1.0;
        for (sample, (low, high)) in frame.into_iter().zip(&mut self.bands) {
            // A device gone wrong must not leave the filters at NaN for the rest of the song.
            let sample = if sample.is_finite() { f64::from(sample) } else { 0.0 };
            let (bass, rest) = low.split(sample);
            let (mid, treble) = high.split(rest);
            self.now = self.now.max(BandPeak {
                low: bass.abs() as f32,
                mid: mid.abs() as f32,
                high: treble.abs() as f32,
                full: sample.abs() as f32,
            });
        }
    }

    fn finish(mut self, notices: Vec<String>) -> MainWaveform {
        if self.frame > 0.0 {
            self.peaks.push(self.now);
        }
        MainWaveform { peaks_per_beat: self.peaks_per_beat, peaks: self.peaks, notices }
    }
}
