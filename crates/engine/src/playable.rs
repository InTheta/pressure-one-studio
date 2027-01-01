// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline pre-gain placement recordings. No storage, credentials or network.
use crate::{
    audio::{AudioEvent, Timing},
    stretch::StretchVoice,
    tempo::{TempoClock, frame_of},
};
use std::sync::Arc;
use suhina_model::{AudioPool, Clip, LaneData, Project, StretchMode};

pub const RATE: u32 = 48_000;
pub const PAGE: usize = 384_000;
pub const STALE: &str = "Needs an update on your desktop";

pub fn needs_recording(clip: &Clip) -> bool {
    clip.audio.warped && matches!(clip.audio.stretch, StretchMode::Smooth | StretchMode::HighQuality)
}

/// Render a single continuous voice, including the direct-reader fallback used
/// for unity stretch. Keep fades and gain envelopes in the live graph.
pub fn render(
    project: &Project,
    pool: &AudioPool,
    clip: &Clip,
    lane: usize,
    mut page: impl FnMut(&mut [f32]) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if !needs_recording(clip) || clip.ara.is_some() || !clip.audio.ara_stages.is_empty() {
        return Err(STALE);
    }
    let item = project.content(clip.content).and_then(|c| c.lanes.get(lane)).ok_or(STALE)?;
    let LaneData::Audio(region) = &item.data else { return Err(STALE) };
    let data = pool.files.get(region.pool_key().as_ref()).ok_or(STALE)?;
    let map = Arc::new(project.transport.tempo_map(f64::from(RATE)));
    let mut pos = frame_of(&map, clip.start);
    let end = frame_of(&map, clip.start + clip.length);
    if end <= pos {
        return Err(STALE);
    }
    let mut voice = StretchVoice::on_map(clip, data.clone(), &map, RATE);
    if let Some(v) = &mut voice {
        v.prepare();
        if !v.is_prepared() {
            return Err(STALE);
        }
    }
    let direct =
        AudioEvent::new(clip, data.clone(), Timing { clock: TempoClock::of(&map), sample_rate: RATE }, (1., 1.))
            .ok_or(STALE)?;
    let mut samples = vec![0.; PAGE * 2];
    while pos < end {
        let count = (end - pos).min(PAGE as u64) as usize;
        let block = &mut samples[..2 * count];
        if let Some(v) = &mut voice {
            v.render(block)
        } else {
            for (i, frame) in block.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let (l, r) = direct.raw(pos + i as u64);
                frame.copy_from_slice(&[l, r]);
            }
        }
        page(block)?;
        pos += count as u64;
    }
    Ok(())
}

/// The edit history supplies the offset in the original placement, in beats.
/// A wrapped content offset alone cannot distinguish two loop passes.
pub fn interval(
    base: &Project,
    original: &Clip,
    current: &Project,
    clip: &Clip,
    skip: f64,
) -> Result<std::ops::Range<u64>, &'static str> {
    let same = |a: f64, b: f64| (a - b).abs() < 1e-9;
    if !skip.is_finite()
        || skip < 0.
        || clip.length <= 0.
        || skip + clip.length > original.length + 1e-9
        || !needs_recording(original)
        || !needs_recording(clip)
        || original.audio.stretch != clip.audio.stretch
        || original.audio.transpose != clip.audio.transpose
        || original.audio.warp_markers != clip.audio.warp_markers
        || original.audio.warp != clip.audio.warp
        || original.loop_range != clip.loop_range
        || clip.ara.is_some()
        || !clip.audio.ara_stages.is_empty()
        || base.content(original.content).map(|c| &c.lanes) != current.content(clip.content).map(|c| &c.lanes)
    {
        return Err(STALE);
    }
    // Points past the loop end play from its start. Splits use the same
    // content offset calculation as the session editor.
    let mut expected = original.offset + skip;
    if let Some(r) = original.loop_range
        && skip > 0.
        && expected >= r.end
    {
        if original.offset >= r.end {
            expected = r.start + skip;
        }
        if expected >= r.end {
            expected = r.start + (expected - r.end).rem_euclid(r.end - r.start);
        }
    }
    if !same(expected, clip.offset) {
        return Err(STALE);
    }
    let a = base.transport.tempo_map(f64::from(RATE));
    let b = current.transport.tempo_map(f64::from(RATE));
    let at = original.start + skip;
    let from = clip.start;
    let mut edges = vec![0., clip.length];
    edges
        .extend(a.breaks().map(|x| x - at).chain(b.breaks().map(|x| x - from)).filter(|x| *x > 0. && *x < clip.length));
    edges.sort_by(f64::total_cmp);
    for w in edges.windows(2) {
        for t in [w[0], (w[0] + w[1]) * 0.5] {
            if !same(a.bpm_at(at + t), b.bpm_at(from + t)) {
                return Err(STALE);
            }
        }
    }
    let first = frame_of(&a, at).saturating_sub(frame_of(&a, original.start));
    let frames = frame_of(&b, from + clip.length).saturating_sub(frame_of(&b, from));
    let available = frame_of(&a, original.start + original.length).saturating_sub(frame_of(&a, original.start));
    // Moving by a fractional frame can lengthen the rounded interval by
    // one frame. Only that final click-guard sample may be outside the print.
    if frames == 0
        || first >= available
        || first.checked_add(frames).is_none_or(|end| end > available.saturating_add(1))
    {
        return Err(STALE);
    }
    Ok(first..first + frames)
}
