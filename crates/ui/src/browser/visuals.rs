// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the browser's Detail, Wave and Image views show of a file besides its name: the shape
//! of its sound and its picture (`docs/spec/browser.md` › Views).
//!
//! A worker of its own reads them, apart from the thread that reads headers and previews, so
//! neither the window nor a preview waits for a thumbnail. Each frame says which files show;
//! that list replaces the one before, so what scrolled past unread is never read. What was read
//! is kept for the last [`KEPT`] files, as a few numbers and a small texture each: the decoded
//! audio and the full pictures go as soon as they are summed up.

mod art;

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

use egui::{ColorImage, TextureHandle};
use suhina_engine::AudioData;

/// Only a visible card can start a request. Keep one worker active per window and
/// retain only small decoded textures (or a failed lookup), never the source bytes.
#[derive(Default)]
struct RemoteArt {
    busy: bool,
    entries: VecDeque<(String, Option<Arc<TextureHandle>>)>,
}

pub(crate) fn remote_art(
    ctx: &egui::Context,
    url: &str,
    read: fn(&str) -> Option<Vec<u8>>,
) -> Option<Arc<TextureHandle>> {
    let cache = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Arc<Mutex<RemoteArt>>>(egui::Id::unique("suno-thumbnail-cache")).clone()
    });
    let mut state = cache.lock().ok()?;
    if let Some((_, art)) = state.entries.iter().find(|(key, _)| key == url) {
        return art.clone();
    }
    if state.busy {
        return None;
    }
    state.busy = true;
    drop(state);
    let url = url.to_owned();
    let worker = cache.clone();
    let ctx = ctx.clone();
    if std::thread::Builder::new()
        .name("suno-art".into())
        .spawn(move || {
            let picture = read(&url)
                .and_then(|bytes| art::thumbnail(&bytes))
                .map(|image| Arc::new(ctx.load_texture("Suno thumbnail", image, egui::TextureOptions::LINEAR)));
            if let Ok(mut state) = worker.lock() {
                state.busy = false;
                if state.entries.len() >= KEPT {
                    state.entries.pop_front();
                }
                state.entries.push_back((url, picture));
            }
            ctx.request_repaint();
        })
        .is_err()
        && let Ok(mut state) = cache.lock()
    {
        state.busy = false;
    }
    None
}

/// The files whose waveform and picture are kept; more only while more show at once.
const KEPT: usize = 384;
/// The columns a file's sound is summed up in.
const COLUMNS: usize = 256;
/// Longer files are not decoded for a thumbnail: it would take hundreds of megabytes for a moment.
const LONGEST: f64 = 15.0 * 60.0;
/// The largest file decoded when its header does not say how long it is.
const LARGEST_UNKNOWN: u64 = 64 * 1024 * 1024;
/// How many folders above a file are looked in for a cover, inside its library folder.
const FOLDERS_UP: usize = 4;
/// Small decoded pictures the worker keeps, for a folder's many files with one cover.
const DECODED: usize = 16;
/// Folders whose pictures the worker remembers.
const FOLDERS: usize = 64;

/// The lowest and highest sample of each of up to [`COLUMNS`] equal stretches of a file.
pub(super) type Shape = Arc<[(f32, f32)]>;

/// What is read of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Want {
    Art,
    Wave,
}

#[derive(Debug, Clone)]
struct Job {
    path: PathBuf,
    want: Want,
    /// The library folder it is in: covers are looked for no higher.
    root: Option<PathBuf>,
    /// The key of what is known already, answered with [`Answer::Same`] when it still holds.
    known: Option<u64>,
    epoch: u64,
}

#[derive(Debug)]
enum Answer {
    Same,
    Wave(u64, Result<Shape, &'static str>),
    Art(u64, Option<Arc<ColorImage>>),
}

#[derive(Default)]
struct Queue {
    wanted: VecDeque<Job>,
    busy: Option<(PathBuf, Want)>,
    done: Vec<(Job, Answer)>,
    closed: bool,
}

#[derive(Default)]
struct Desk {
    queue: Mutex<Queue>,
    /// Something is wanted, or something is done.
    changed: Condvar,
}

impl Desk {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, queue: MutexGuard<'a, Queue>) -> MutexGuard<'a, Queue> {
        self.changed.wait(queue).unwrap_or_else(PoisonError::into_inner)
    }
}

/// One thing read of a file, and when it was asked for.
struct Known<T> {
    value: T,
    key: u64,
    epoch: u64,
}

#[derive(Default)]
struct Entry {
    wave: Option<Known<Result<Shape, &'static str>>>,
    art: Option<Known<Option<Arc<TextureHandle>>>>,
    /// The frame it last showed in.
    shown: u64,
}

/// The waveforms and pictures of the files that show, and the last ones that did.
#[derive(Default)]
pub(super) struct Visuals {
    entries: HashMap<PathBuf, Entry>,
    /// Every texture an entry holds, by what it was made from, so a folder's files share one.
    textures: HashMap<u64, Weak<TextureHandle>>,
    /// What this frame's rows show, in the order they do.
    asked: Vec<(PathBuf, Want)>,
    desk: Option<Arc<Desk>>,
    /// No thread could be started; the rows keep their plain icons.
    failed: bool,
    frame: u64,
    epoch: u64,
}

impl Drop for Visuals {
    fn drop(&mut self) {
        if let Some(desk) = &self.desk {
            desk.lock().closed = true;
            desk.changed.notify_all();
        }
    }
}

impl Visuals {
    /// The files may have changed: each is looked at again the next time it shows, and what is
    /// known of it shows until then.
    pub(super) fn recheck(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// The sound of `path`, or why it has no shape; `None` until it is read.
    pub(super) fn wave(&mut self, path: &Path) -> Option<Result<Shape, &'static str>> {
        self.ask(path, Want::Wave);
        self.entries.get(path)?.wave.as_ref().map(|known| known.value.clone())
    }

    /// The picture of `path`; the outer `None` until it is looked for.
    pub(super) fn art(&mut self, path: &Path) -> Option<Option<Arc<TextureHandle>>> {
        self.ask(path, Want::Art);
        self.entries.get(path)?.art.as_ref().map(|known| known.value.clone())
    }

    fn ask(&mut self, path: &Path, want: Want) {
        let frame = self.frame;
        if let Some(entry) = self.entries.get_mut(path) {
            entry.shown = frame;
        }
        self.asked.push((path.to_path_buf(), want));
    }

    /// Ends a frame's rows: hands the worker what they asked for that is not known and takes in
    /// what it has read. `roots` are the library's folders.
    pub(super) fn exchange(&mut self, ctx: &egui::Context, roots: impl FnOnce() -> Vec<PathBuf>) {
        let asked = std::mem::take(&mut self.asked);
        let mut wanted: Vec<Job> = Vec::new();
        let mut seen = HashSet::new();
        for (path, want) in asked {
            let entry = self.entries.get(&path);
            let known = match want {
                Want::Art => entry.and_then(|e| e.art.as_ref()).map(|k| (k.key, k.epoch)),
                Want::Wave => entry.and_then(|e| e.wave.as_ref()).map(|k| (k.key, k.epoch)),
            };
            if known.is_some_and(|(_, epoch)| epoch == self.epoch) || !seen.insert((path.clone(), want)) {
                continue;
            }
            wanted.push(Job { path, want, root: None, known: known.map(|(key, _)| key), epoch: self.epoch });
        }
        if self.failed || (wanted.is_empty() && self.desk.is_none()) {
            return;
        }
        if wanted.iter().any(|job| job.want == Want::Art) {
            let roots = roots();
            for job in &mut wanted {
                // The innermost of nested library folders.
                let inside = roots.iter().filter(|root| job.path.starts_with(root));
                job.root = inside.max_by_key(|root| root.components().count()).cloned();
            }
        }
        // Pictures first: they take a moment, a long file's waveform a second.
        wanted.sort_by_key(|job| job.want == Want::Wave);
        let Some(desk) = self.desk(ctx) else { return };
        let done = {
            let mut queue = desk.lock();
            let done = std::mem::take(&mut queue.done);
            wanted.retain(|job| {
                let is = |path: &PathBuf, want: Want| *path == job.path && want == job.want;
                !queue.busy.as_ref().is_some_and(|(path, want)| is(path, *want))
                    && !done.iter().any(|(done, _)| is(&done.path, done.want) && done.epoch == job.epoch)
            });
            queue.wanted = wanted.into();
            done
        };
        desk.changed.notify_all();
        if !done.is_empty() {
            // The rows drawn already did not have them.
            ctx.request_repaint();
        }
        for (job, answer) in done {
            self.take(ctx, job, answer);
        }
        self.forget();
        self.frame = self.frame.wrapping_add(1);
    }

    fn take(&mut self, ctx: &egui::Context, job: Job, answer: Answer) {
        let entry = self.entries.entry(job.path).or_insert_with(|| Entry { shown: self.frame, ..Entry::default() });
        match answer {
            Answer::Same => match job.want {
                Want::Art => {
                    if let Some(art) = &mut entry.art {
                        art.epoch = job.epoch;
                    }
                }
                Want::Wave => {
                    if let Some(wave) = &mut entry.wave {
                        wave.epoch = job.epoch;
                    }
                }
            },
            Answer::Wave(key, value) => entry.wave = Some(Known { value, key, epoch: job.epoch }),
            Answer::Art(key, picture) => {
                let shared = self.textures.get(&key).and_then(Weak::upgrade);
                let value = shared.or_else(|| {
                    let name = format!("browser-art-{key:x}");
                    let picture = Arc::new(ctx.load_texture(name, picture?, egui::TextureOptions::LINEAR));
                    self.textures.insert(key, Arc::downgrade(&picture));
                    Some(picture)
                });
                entry.art = Some(Known { value, key, epoch: job.epoch });
            }
        }
    }

    /// Lets go of the files that showed longest ago, never of one that shows.
    fn forget(&mut self) {
        if self.entries.len() > KEPT {
            let mut shown: Vec<u64> = self.entries.values().map(|entry| entry.shown).collect();
            shown.sort_unstable();
            let oldest = shown.get(shown.len() - KEPT).copied().unwrap_or(0).min(self.frame);
            // Files from a single frame share a timestamp. Bound ties too, except
            // for currently visible rows, which must survive this paint.
            let newer = shown.partition_point(|&frame| frame <= oldest);
            let mut ties = KEPT.saturating_sub(shown.len() - newer);
            self.entries.retain(|_, entry| {
                if entry.shown >= self.frame || entry.shown > oldest {
                    true
                } else if entry.shown == oldest && ties > 0 {
                    ties -= 1;
                    true
                } else {
                    false
                }
            });
        }
        self.textures.retain(|_, texture| texture.strong_count() > 0);
    }

    fn desk(&mut self, ctx: &egui::Context) -> Option<Arc<Desk>> {
        if self.desk.is_none() {
            let desk = Arc::new(Desk::default());
            let (theirs, ctx) = (Arc::clone(&desk), ctx.clone());
            let started =
                std::thread::Builder::new().name("suhina-browser-visuals".into()).spawn(move || work(&theirs, &ctx));
            self.failed = started.is_err();
            self.desk = started.is_ok().then_some(desk);
        }
        self.desk.clone()
    }

    /// Waits until the worker has read everything asked for, for tests: the next frame shows it.
    pub(super) fn settle(&self) {
        let Some(desk) = &self.desk else { return };
        let mut queue = desk.lock();
        while queue.busy.is_some() || !queue.wanted.is_empty() {
            queue = desk.wait(queue);
        }
    }
}

fn work(desk: &Desk, ctx: &egui::Context) {
    let mut reader = Reader::default();
    let mut queue = desk.lock();
    loop {
        if queue.closed {
            return;
        }
        let Some(job) = queue.wanted.pop_front() else {
            queue = desk.wait(queue);
            continue;
        };
        queue.busy = Some((job.path.clone(), job.want));
        drop(queue);
        let answer = reader.answer(&job);
        queue = desk.lock();
        queue.busy = None;
        queue.done.push((job, answer));
        desk.changed.notify_all();
        if !queue.closed {
            // Not under the lock: the window may be waiting for it with egui's own held.
            drop(queue);
            ctx.request_repaint();
            queue = desk.lock();
        }
    }
}

/// What the worker keeps between files.
#[derive(Default)]
struct Reader {
    epoch: u64,
    folders: HashMap<PathBuf, Vec<(String, PathBuf)>>,
    decoded: VecDeque<(u64, Option<Arc<ColorImage>>)>,
}

/// Tells one state of the file at `path` from another, with `kind` for what was read of it.
fn stamp(path: &Path, kind: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    (path, kind).hash(&mut hasher);
    if let Ok(data) = std::fs::metadata(path) {
        (data.len(), data.modified().ok()).hash(&mut hasher);
    }
    hasher.finish()
}

impl Reader {
    fn answer(&mut self, job: &Job) -> Answer {
        if job.epoch != self.epoch {
            self.epoch = job.epoch;
            self.folders.clear();
        }
        match job.want {
            Want::Wave => {
                let key = stamp(&job.path, "wave");
                if job.known == Some(key) { Answer::Same } else { Answer::Wave(key, wave(&job.path)) }
            }
            Want::Art => self.art(job),
        }
    }

    fn art(&mut self, job: &Job) -> Answer {
        let (key, encoded) = match art::embedded(&job.path) {
            Some(bytes) => (stamp(&job.path, "tag"), Some(bytes)),
            None => match self.cover(&job.path, job.root.as_deref()) {
                Some(path) => {
                    let key = stamp(&path, "picture");
                    let decoded = self.decoded.iter().find(|(known, _)| *known == key).map(|(_, p)| p.clone());
                    if let Some(picture) = decoded.filter(|_| job.known != Some(key)) {
                        return Answer::Art(key, picture);
                    }
                    (key, if job.known == Some(key) { None } else { art::picture_file(&path) })
                }
                None => (stamp(&job.path, "none"), None),
            },
        };
        if job.known == Some(key) {
            return Answer::Same;
        }
        let picture = encoded.and_then(|bytes| art::thumbnail(&bytes)).map(Arc::new);
        if self.decoded.len() >= DECODED {
            self.decoded.pop_front();
        }
        self.decoded.push_back((key, picture.clone()));
        Answer::Art(key, picture)
    }

    /// The picture file that goes with `path`, looked for upwards as far as `root`.
    fn cover(&mut self, path: &Path, root: Option<&Path>) -> Option<PathBuf> {
        let stem = path.file_stem()?.to_str()?;
        let own = path.parent()?;
        if let Some(found) = art::beside(stem, self.pictures(own)) {
            return Some(found.to_path_buf());
        }
        let root = root?;
        own.ancestors()
            .skip(1)
            .take(FOLDERS_UP)
            .take_while(|folder| folder.starts_with(root))
            .find_map(|folder| art::cover(self.pictures(folder)).map(Path::to_path_buf))
    }

    fn pictures(&mut self, folder: &Path) -> &[(String, PathBuf)] {
        if self.folders.len() >= FOLDERS && !self.folders.contains_key(folder) {
            self.folders.clear();
        }
        self.folders.entry(folder.to_path_buf()).or_insert_with(|| art::pictures(folder))
    }
}

fn wave(path: &Path) -> Result<Shape, &'static str> {
    let info = suhina_media::info::sample_info(path).map_err(|_| "Cannot be read")?;
    let long = match info.duration_seconds {
        Some(seconds) => seconds > LONGEST,
        None => std::fs::metadata(path).map_or(true, |data| data.len() > LARGEST_UNKNOWN),
    };
    if long {
        return Err("Too long to draw");
    }
    let data = suhina_media::decode_file(path).map_err(|_| "Cannot be read")?;
    let shape = shape(&data);
    if shape.is_empty() { Err("No audio") } else { Ok(shape) }
}

/// The lowest and highest sample of every channel together, over the whole file.
fn shape(data: &AudioData) -> Shape {
    let channels = usize::from(data.channels.max(1));
    let frames = data.samples.len() / channels;
    let columns = frames.min(COLUMNS);
    (0..columns)
        .map(|column| {
            let at = |column: usize| (column as u128 * frames as u128 / columns as u128) as usize * channels;
            let samples = data.samples.get(at(column)..at(column + 1)).unwrap_or_default();
            samples
                .iter()
                .filter(|s| s.is_finite())
                .fold((0.0f32, 0.0f32), |(low, high), s| (low.min(*s), high.max(*s)))
        })
        .collect()
}

#[cfg(test)]
#[path = "visuals_tests.rs"]
mod tests;
