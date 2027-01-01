// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional playback data. The original project and archive never contain these bindings.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::Path};
use suhina_engine::playable::{self, PAGE, RATE, STALE};
use suhina_media::write::{AudioFileSpec, AudioFormat, BitDepth, WriteMode, write_audio_file};
use suhina_model::{AudioPool, Clip, LaneData, Project};

const MAX_PAGES: usize = 16_384;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const INVALID: &str = "Invalid placement recording";
type ResultOf<T> = Result<T, &'static str>;

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Manifest {
    pub version: u8,
    pub archive_sha256: String,
    pub rate: u32,
    pub placements: Vec<Placement>,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Placement {
    pub clip: u32,
    pub lane: u32,
    pub start: u64,
    pub frames: u64,
    pub pages: Vec<Page>,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub frames: u32,
    pub bytes: u32,
    pub scale: f32,
    pub sha256: String,
}

fn hash(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(text, "{b:02x}");
    }
    text
}
fn digest_ok(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

impl Page {
    /// Check transport integrity before decoding and enforce the expected FLAC
    /// STREAMINFO dimensions even when handed a correctly hashed, hostile file.
    pub fn verify(&self, data: &[u8]) -> ResultOf<()> {
        if data.len() != self.bytes as usize
            || data.len() > MAX_BYTES
            || data.len() < 42
            || !data.starts_with(b"fLaC")
            || data[4] & 127 != 0
            || data[5..8] != [0, 0, 34]
            || hash(data) != self.sha256
        {
            return Err(INVALID);
        }
        let info = u64::from_be_bytes(data[18..26].try_into().map_err(|_| INVALID)?);
        if info >> 44 != u64::from(RATE)
            || (info >> 41) & 7 != 1
            || (info >> 36) & 31 != 23
            || info & 0xfffffffff != u64::from(self.frames)
        {
            return Err(INVALID);
        }
        Ok(())
    }
}

fn candidates(project: &Project) -> impl Iterator<Item = (&Clip, usize)> {
    project
        .arrangement
        .lanes
        .iter()
        .flat_map(|lane| lane.clips.iter())
        .filter(|clip| playable::needs_recording(clip) && clip.ara.is_none() && clip.audio.ara_stages.is_empty())
        .flat_map(move |clip| {
            project
                .content(clip.content)
                .into_iter()
                .flat_map(|content| content.lanes.iter().enumerate())
                .filter(|(_, item)| matches!(item.data, LaneData::Audio(_)))
                .map(move |(lane, _)| (clip, lane))
        })
}

fn span(project: &Project, clip: &Clip) -> (u64, u64) {
    let start = suhina_engine::frame_of_beat(project, clip.start, RATE);
    (start, suhina_engine::frame_of_beat(project, clip.start + clip.length, RATE).saturating_sub(start))
}

/// Raw stereo PCM24 estimate before FLAC compression.
pub fn estimate(project: &Project) -> u64 {
    candidates(project).fold(0u64, |total, (clip, _)| total.saturating_add(span(project, clip).1.saturating_mul(6)))
}

impl Manifest {
    /// Validate a sidecar against the immutable base, never against the edited view.
    pub fn read(data: &[u8], archive: &str, project: &Project) -> ResultOf<Self> {
        if data.len() > MAX_BYTES || !digest_ok(archive) {
            return Err(INVALID);
        }
        let value: Self = serde_json::from_slice(data).map_err(|_| INVALID)?;
        if value.version != 1 || value.rate != RATE || value.archive_sha256 != archive || value.placements.is_empty() {
            return Err(INVALID);
        }
        let eligible: std::collections::HashMap<_, _> =
            candidates(project).map(|(clip, lane)| ((clip.id.0, lane), clip)).collect();
        let mut ids = HashSet::new();
        let mut count = 0;
        for p in &value.placements {
            let key = (p.clip, p.lane as usize);
            let clip = eligible.get(&key).ok_or(INVALID)?;
            if !ids.insert(key) || p.frames == 0 || span(project, clip) != (p.start, p.frames) {
                return Err(INVALID);
            }
            let mut left = p.frames;
            for page in &p.pages {
                count += 1;
                if count > MAX_PAGES
                    || left == 0
                    || u64::from(page.frames) != left.min(PAGE as u64)
                    || !(42..=MAX_BYTES).contains(&(page.bytes as usize))
                    || !digest_ok(&page.sha256)
                    || !page.scale.is_finite()
                    || page.scale < 1.
                    || page.scale > 65536.
                {
                    return Err(INVALID);
                }
                left -= u64::from(page.frames);
            }
            if left != 0 {
                return Err(INVALID);
            }
        }
        Ok(value)
    }
}

/// The caller owns a fresh scratch directory. Write one independently decodable
/// page at a time and publish the manifest last. A cancelled attempt has no commit.
pub fn write(
    project: &Project,
    pool: &AudioPool,
    archive: &str,
    dir: &Path,
    mut cancelled: impl FnMut() -> bool,
) -> ResultOf<Option<Manifest>> {
    if !digest_ok(archive) {
        return Err(INVALID);
    }
    let mut manifest = Manifest { version: 1, archive_sha256: archive.into(), rate: RATE, placements: vec![] };
    let spec = AudioFileSpec { format: AudioFormat::Flac, depth: BitDepth::Pcm24, ..AudioFileSpec::float_wav(RATE) };
    let mut count = 0usize;
    for (clip, lane) in candidates(project) {
        let (start, frames) = span(project, clip);
        if cancelled() {
            return Err("cancelled");
        }
        if frames.div_ceil(PAGE as u64) > (MAX_PAGES - count) as u64 {
            return Err(INVALID);
        }
        let mut pages = vec![];
        playable::render(project, pool, clip, lane, |samples| {
            if cancelled() {
                return Err("cancelled");
            }
            let mut scale = 1f32;
            for x in samples.iter() {
                if !x.is_finite() || x.abs() > 65536. {
                    return Err(INVALID);
                }
                scale = scale.max(x.abs());
            }
            for x in samples.iter_mut() {
                *x /= scale;
            }
            let path = dir.join(format!("{count}.flac"));
            write_audio_file(&path, samples, &spec, WriteMode::Export { overwrite: false }).map_err(|_| "storage")?;
            let data = std::fs::read(&path).map_err(|_| "storage")?;
            let page =
                Page { frames: (samples.len() / 2) as u32, bytes: data.len() as u32, scale, sha256: hash(&data) };
            page.verify(&data)?;
            pages.push(page);
            count += 1;
            Ok(())
        })?;
        manifest.placements.push(Placement { clip: clip.id.0, lane: lane as u32, start, frames, pages });
    }
    if manifest.placements.is_empty() {
        return Ok(None);
    }
    let bytes = serde_json::to_vec(&manifest).map_err(|_| INVALID)?;
    Manifest::read(&bytes, archive, project)?;
    if cancelled() {
        return Err("cancelled");
    }
    std::fs::write(dir.join("playable.v1.json"), bytes).map_err(|_| "storage")?;
    Ok(Some(manifest))
}

impl Placement {
    /// Resolve against an immutable version and a validated clip edit. The host
    /// supplies a fresh binding on every edit, undo and redo, never on the audio thread.
    pub fn bind(
        &self,
        base: &Project,
        current: &Project,
        clip: &Clip,
        skip: f64,
        source: std::sync::Arc<dyn suhina_model::FrameSource>,
        audio: &mut AudioPool,
    ) -> ResultOf<()> {
        let lane = self.lane as usize;
        audio.recordings.remove(&(clip.id, lane));
        let original =
            base.arrangement.lanes.iter().flat_map(|l| l.clips.iter()).find(|c| c.id.0 == self.clip).ok_or(STALE)?;
        let range = playable::interval(base, original, current, clip, skip)?;
        audio.recordings.insert((clip.id, lane), suhina_model::Recording { source, first: range.start });
        Ok(())
    }
}

#[cfg(test)]
#[path = "playable_tests.rs"]
mod tests;
