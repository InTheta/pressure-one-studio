// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What Main plays along the arrangement, as three frequency bands' peaks: the waveform the
//! Arrangement draws under Main (`docs/spec/arrangement-editing.md` › Main's waveform). It is an
//! offline render of the project as it is heard, solos, mutes and faders included, run on a worker
//! from a snapshot, so it costs the audio thread nothing.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use suhina_dsp::crossover::LinkwitzRiley;
use suhina_engine::{RenderInputs, RenderOptions, Renderer};
use suhina_model::{ClipId, TrackId};

use crate::{CommandError, ExportData, Session};

/// Where the low band ends and where the high one begins, in Hz.
pub const MAIN_WAVEFORM_CROSSOVERS: (f64, f64) = (250.0, 2_500.0);
/// Peaks a beat, fewer in a project so long that they would pass [`MAX_PEAKS`].
const PEAKS_PER_BEAT: f64 = 64.0;
const MAX_PEAKS: f64 = 1_048_576.0;
/// How often a render in parts gives what it has.
const PART_EVERY: std::time::Duration = std::time::Duration::from_millis(500);
const BLOCK_FRAMES: usize = 512;
const _: () = assert!(BLOCK_FRAMES <= suhina_engine::MAX_TRACK_SOUND_FRAMES);
/// The level under which a clip counts as making no sound (-80 dB).
const AUDIBLE: f32 = 1e-4;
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

/// Splits one channel into the three bands of [`MAIN_WAVEFORM_CROSSOVERS`].
#[derive(Debug, Clone, Copy)]
pub struct BandSplit {
    low: LinkwitzRiley,
    high: LinkwitzRiley,
}

impl BandSplit {
    pub fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate.max(1));
        // Below half the rate, for sound too slow to hold the high band.
        let at = |frequency: f64| LinkwitzRiley::new(rate, frequency.min(rate * 0.45));
        let (low, high) = MAIN_WAVEFORM_CROSSOVERS;
        Self { low: at(low), high: at(high) }
    }

    /// The next sample's low, middle and high part. One that is not a number is silence, so it
    /// does not stay in the filters.
    pub fn split(&mut self, sample: f32) -> [f64; 3] {
        let sample = if sample.is_finite() { f64::from(sample) } else { 0.0 };
        let (low, rest) = self.low.split(sample);
        let (mid, high) = self.high.split(rest);
        [low, mid, high]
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
    /// Each track's peaks, spaced as Main's, after its devices and before its fader; empty when
    /// only Main was asked for.
    tracks: HashMap<TrackId, Vec<BandPeak>>,
    clips: HashMap<ClipId, ClipPlace>,
}

/// Where a clip was when it was rendered.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ClipPlace {
    track: TrackId,
    start: f64,
    offset: f64,
    length: f64,
    audible: bool,
}

/// What a clip sounds like after its track's instrument and effects ([`MainWaveform::clip`]).
#[derive(Debug, Clone, Copy)]
pub struct ClipSound<'a> {
    peaks: &'a [BandPeak],
    peaks_per_beat: f64,
    place: ClipPlace,
}

impl ClipSound<'_> {
    /// The largest peaks `from` to `to` beats into the clip, whose start marker is at `offset` now:
    /// a clip moved or trimmed since the render keeps the sound it had there. Silence past where the
    /// clip was rendered.
    pub fn between(&self, from: f64, to: f64, offset: f64) -> BandPeak {
        let moved = offset - self.place.offset;
        let (from, to) = ((from + moved).max(0.0), (to + moved).min(self.place.length));
        if from >= to {
            return BandPeak::default();
        }
        peaks_between(self.peaks, self.peaks_per_beat, self.place.start + from, self.place.start + to)
    }
}

/// The largest of `peaks` from beat `from` to beat `to`.
fn peaks_between(peaks: &[BandPeak], per_beat: f64, from: f64, to: f64) -> BandPeak {
    if !(from.is_finite() && to.is_finite()) || to <= 0.0 {
        return BandPeak::default();
    }
    // A cast from a float saturates, so a beat far outside is only an empty stretch.
    let first = (from.max(0.0) * per_beat).floor() as usize;
    let end = ((to * per_beat).ceil() as usize).max(first.saturating_add(1)).min(peaks.len());
    peaks.get(first..end).unwrap_or_default().iter().copied().fold(BandPeak::default(), BandPeak::max)
}

impl MainWaveform {
    /// Main's peaks alone.
    pub fn new(peaks_per_beat: f64, peaks: Vec<BandPeak>, notices: Vec<String>) -> Self {
        Self { peaks_per_beat, peaks, notices, tracks: HashMap::new(), clips: HashMap::new() }
    }

    /// What `clip` sounds like, its track's instrument and effects included and the fader, mute and
    /// solo not; `None` for one the render did not have or that makes no sound.
    pub fn clip(&self, clip: ClipId) -> Option<ClipSound<'_>> {
        let place = self.clips.get(&clip).filter(|place| place.audible)?;
        Some(ClipSound { peaks: self.tracks.get(&place.track)?, peaks_per_beat: self.peaks_per_beat, place: *place })
    }

    /// The largest peaks from beat `from` to beat `to`, silence where nothing was rendered.
    pub fn between(&self, from: f64, to: f64) -> BandPeak {
        peaks_between(&self.peaks, self.peaks_per_beat, from, to)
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

impl MainWaveformStamp {
    /// A plug-in snapshot may change mid-render even when the arrangement is untouched.
    /// Finish the current pass in that case, but keep its original stamp so a refresh follows.
    pub fn same_arrangement(self, other: Self) -> bool {
        Self { plugin_edits: other.plugin_edits, ..self } == other
    }
}

#[cfg(test)]
#[test]
fn plugin_snapshot_refreshes_but_does_not_invalidate_render_progress() {
    let s = Session::new(crate::demo_project());
    let stamp = s.main_waveform_stamp();
    let observed = MainWaveformStamp { plugin_edits: stamp.plugin_edits + 1, ..stamp };
    assert_ne!(observed, stamp);
    assert!(observed.same_arrangement(stamp));
    assert!(!MainWaveformStamp { changes: stamp.changes + 1, ..observed }.same_arrangement(stamp));
    assert!(!MainWaveformStamp { audio_files: stamp.audio_files + 1, ..observed }.same_arrangement(stamp));
}

/// A snapshot to render Main's waveform from, on any thread.
pub struct MainWaveformJob {
    data: ExportData,
    device_files: u64,
    sample_rate: u32,
    /// Each track with clips is summed up too, not only Main.
    tracks: bool,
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
    /// With `tracks`, the render sums up each track as well ([`MainWaveform::clip`]).
    pub fn main_waveform_job(&mut self, tracks: bool) -> MainWaveformJob {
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
            tracks,
        }
    }
}

impl MainWaveformJob {
    /// Whether the tracks are summed up too.
    pub fn has_tracks(&self) -> bool {
        self.tracks
    }

    /// Whether `other`'s render already has all this one would give: nothing needs rendering again when an edit changed
    /// only what is not heard.
    pub fn sounds_like(&self, other: &Self) -> bool {
        let files = &self.data.audio.files;
        (other.tracks || !self.tracks)
            && self.sample_rate == other.sample_rate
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
        self.render_in_parts(cancel, |_| {})
    }

    /// [`MainWaveformJob::render`], giving `part` what there is so far, from the start on, about
    /// twice a second: a long song shows as it is rendered.
    pub fn render_in_parts(
        &self,
        cancel: &AtomicBool,
        part: impl FnMut(MainWaveform),
    ) -> Result<Option<MainWaveform>, CommandError> {
        self.render_interactive(|| cancel.load(Ordering::Relaxed), part)
    }

    /// Render offline with a checkpoint before setup and between audio blocks.
    /// The worker may wait at the checkpoint during playback. Returning true cancels.
    pub fn render_interactive(
        &self,
        stopped: impl Fn() -> bool,
        part: impl FnMut(MainWaveform),
    ) -> Result<Option<MainWaveform>, CommandError> {
        self.render_with_tap(stopped, part, |_, _, _| {})
    }

    /// Estimate the arrangement's post-fader Main key, with the same routing as its waveform.
    pub fn main_key(&self, cancel: &AtomicBool) -> Result<Option<suhina_media::KeyEstimate>, CommandError> {
        Ok(self.main_music(cancel)?.key)
    }

    /// Preserve adjacent beats and avoid artificial discontinuities through pitch windows.
    /// Keep one continuous passage near the middle, capped at 24 seconds and 12M samples.
    pub fn main_music(&self, cancel: &AtomicBool) -> Result<crate::MusicEstimate, CommandError> {
        let mut samples = Vec::new();
        let width = (u64::from(self.sample_rate) * 24).min(6_000_000);
        let waveform = self.render_with_tap(
            || cancel.load(Ordering::Relaxed),
            |_| {},
            |offset, total, frames| {
                let start = total.saturating_sub(width) / 2;
                let a = start.saturating_sub(offset).min(frames.len() as u64) as usize;
                let b = (start + width).saturating_sub(offset).min(frames.len() as u64) as usize;
                samples.extend_from_slice(frames[a..b].as_flattened());
            },
        )?;
        let Some(waveform) = waveform else { return Ok(crate::MusicEstimate::default()) };
        if !waveform.notices.is_empty() {
            return Err("Main render omitted plug-ins".to_owned().into());
        }
        Ok(crate::MusicEstimate::analyse(&samples, self.sample_rate, 2))
    }

    fn render_with_tap(
        &self,
        stopped: impl Fn() -> bool,
        mut part: impl FnMut(MainWaveform),
        mut tap: impl FnMut(u64, u64, &[[f32; 2]]),
    ) -> Result<Option<MainWaveform>, CommandError> {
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
        let total = renderer.length();
        let mut left = total;
        let empty = Summary::new(data.project.transport.tempo_map(f64::from(rate)), rate, left);
        let mut summary = empty.clone();
        // The tracks with clips, each with how many of its frames come before the first beat.
        let mut tracks: HashMap<TrackId, (Option<usize>, Summary)> = HashMap::new();
        if self.tracks {
            renderer.keep_track_sounds();
            let lanes = data.project.arrangement.lanes.iter().filter(|lane| !lane.clips.is_empty());
            tracks.extend(lanes.filter_map(|lane| Some((lane.track?, (None, empty.clone())))));
        }
        let mut block = [0.0f32; BLOCK_FRAMES * 2];
        let mut given = std::time::Instant::now();
        while left > 0 {
            if stopped() {
                return Ok(None);
            }
            if given.elapsed() >= PART_EVERY {
                part(self.waveform(summary.clone(), tracks.clone(), notices.clone()));
                given = std::time::Instant::now();
            }
            renderer.process(&mut block);
            let heard = block.as_chunks::<2>().0.get(skip.min(BLOCK_FRAMES)..).unwrap_or_default();
            skip = skip.saturating_sub(BLOCK_FRAMES);
            let heard = heard.get(..usize::try_from(left).unwrap_or(usize::MAX)).unwrap_or(heard);
            tap(total - left, total, heard);
            summary.add(heard);
            for (track, late, sound) in renderer.track_sounds(BLOCK_FRAMES) {
                let Some((skip, summary)) = tracks.get_mut(&track) else { continue };
                let skip = skip.get_or_insert(late as usize);
                summary.add(sound.as_chunks::<2>().0.get((*skip).min(BLOCK_FRAMES)..).unwrap_or_default());
                *skip = skip.saturating_sub(BLOCK_FRAMES);
            }
            left = left.saturating_sub(heard.len() as u64);
        }
        Ok(Some(self.waveform(summary, tracks, notices)))
    }

    fn waveform(
        &self,
        summary: Summary,
        tracks: HashMap<TrackId, (Option<usize>, Summary)>,
        notices: Vec<String>,
    ) -> MainWaveform {
        let peaks_per_beat = summary.peaks_per_beat;
        let tracks: HashMap<TrackId, Vec<BandPeak>> =
            tracks.into_iter().map(|(track, (_, summary))| (track, summary.finish())).collect();
        let mut clips = HashMap::new();
        for lane in &self.data.project.arrangement.lanes {
            let Some((track, peaks)) = lane.track.and_then(|t| Some((t, tracks.get(&t)?))) else { continue };
            for clip in &lane.clips {
                let (start, length) = (clip.start, clip.length);
                let audible = peaks_between(peaks, peaks_per_beat, start, start + length).full > AUDIBLE;
                clips.insert(clip.id, ClipPlace { track, start, offset: clip.offset, length, audible });
            }
        }
        MainWaveform { peaks_per_beat, peaks: summary.finish(), notices, tracks, clips }
    }
}

/// The peaks being gathered, a block at a time.
#[derive(Clone)]
struct Summary {
    map: suhina_model::TempoMap,
    peaks_per_beat: f64,
    peaks: Vec<BandPeak>,
    now: BandPeak,
    frame: f64,
    /// The frame the next peak begins at.
    next: f64,
    sides: [BandSplit; 2],
    /// How many frames have been silent on end, and after how many the filters have rung out.
    quiet: usize,
    settled: usize,
}

impl Summary {
    /// For `length` frames at `rate`; `map` counts its time in those frames.
    fn new(map: suhina_model::TempoMap, rate: u32, length: u64) -> Self {
        let beats = map.beat_at(length as f64);
        let mut peaks_per_beat = PEAKS_PER_BEAT;
        while beats * peaks_per_beat > MAX_PEAKS && peaks_per_beat > 1.0 {
            peaks_per_beat /= 2.0;
        }
        let next = map.time_at(1.0 / peaks_per_beat);
        Self {
            map,
            peaks_per_beat,
            peaks: Vec::new(),
            now: BandPeak::default(),
            frame: 0.0,
            next,
            sides: [BandSplit::new(rate); 2],
            quiet: 0,
            settled: rate as usize / 10,
        }
    }

    fn add(&mut self, frames: &[[f32; 2]]) {
        let silent = frames.iter().all(|[l, r]| l.abs() < 1e-7 && r.abs() < 1e-7);
        self.quiet = if silent { self.quiet.saturating_add(frames.len()) } else { 0 };
        // Most tracks rest most of the time: nothing to filter there.
        let rests = self.quiet > self.settled;
        // Both sides alike are filtered once; the other side's filters follow when they differ.
        let mono = frames.iter().all(|[l, r]| l.to_bits() == r.to_bits());
        for frame in frames {
            // At a very fast tempo a peak can be shorter than a frame: the ones passed over are empty.
            while self.frame >= self.next && (self.peaks.len() as f64) < MAX_PEAKS {
                self.peaks.push(std::mem::take(&mut self.now));
                self.next = self.map.time_at((self.peaks.len() + 1) as f64 / self.peaks_per_beat);
            }
            self.frame += 1.0;
            if rests {
                continue;
            }
            for (sample, side) in frame.iter().zip(&mut self.sides).take(if mono { 1 } else { 2 }) {
                let [low, mid, high] = side.split(*sample).map(|band| band.abs() as f32);
                let full = if sample.is_finite() { sample.abs() } else { 0.0 };
                self.now = self.now.max(BandPeak { low, mid, high, full });
            }
        }
        if mono {
            let [left, right] = &mut self.sides;
            *right = *left;
        }
    }

    fn finish(mut self) -> Vec<BandPeak> {
        if self.frame > 0.0 {
            self.peaks.push(self.now);
        }
        self.peaks
    }
}
