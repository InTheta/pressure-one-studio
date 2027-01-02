// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What is dropped, chosen or pasted into the Suno view. It fills a slot of the form on this
//! computer and nothing else: the review, its confirmation and the submission stay separate.
use super::cards::share;
use super::*;
use crate::kit::element::{DROP_TARGET, accent_ink, hint_ink, name_ink, warning_ink};
use egui::{Align2, Pos2, Rect, Stroke, StrokeKind, vec2};
use panel::action;
use std::path::Path;

/// The largest file the worker takes, in bytes.
const LARGEST: u64 = 400_000_000;
/// The smallest file with any sound in it.
const SMALLEST: u64 = 45;
/// What the slots take, in the words the view and the messages share.
pub(super) const FORMATS: &str = "WAV or MP3, up to 400 MB";
const VOICE: &str = "Suno takes only voices saved in your account, not a file or a song. Make one on suno.com, then choose it under Voice.";
/// How tall the targets are while something is dragged.
const ZONE: f32 = 96.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Slot {
    Audio,
    Voice,
    Inspo,
}

const SLOTS: [(Slot, &str); 3] = [(Slot::Audio, "Audio"), (Slot::Voice, "Voice"), (Slot::Inspo, "Inspo")];

/// What is on its way into the form.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::app) enum Carried {
    /// Files on this computer, from the system, the browser or a clip that was rendered.
    Files(Vec<PathBuf>),
    /// Songs already in the Suno account: the ID and the title.
    Songs(Vec<(String, String)>),
    /// An audio clip of the arrangement, rendered to a file when it is dropped.
    Clip(String),
    /// Files the system names only once they are dropped.
    Unnamed,
    /// What cannot go to Suno, with the reason.
    Refused(String),
}

/// What a slot does with what was dropped on it.
#[derive(Debug, PartialEq)]
enum Plan {
    Upload(String),
    Source(String, String),
    References(Vec<(String, String)>),
    Render,
    Look,
}

/// What a drop did, or why it did nothing, until it is dismissed or another one comes.
struct Notice {
    text: String,
    done: bool,
    /// The form before the drop and its request after it. Undo is offered while nothing else changed.
    undo: Option<Box<(editor::Editor, bool, Value)>>,
    /// Dropped where it cannot go, and could be the source audio.
    instead: Option<Carried>,
}

#[derive(Default)]
pub(super) struct Attach {
    notice: Option<Notice>,
    /// The view, and its row of source buttons where the page has one.
    area: Option<Rect>,
    row: Option<Rect>,
    /// What is dragged and what is wrong with its file, looked up once per drag.
    checked: Option<(Carried, Option<String>)>,
    /// The slot a file was asked for.
    pick: Option<Slot>,
    wanted: bool,
}

/// Why the worker would not take this file, from its name and size. Nothing of it is read.
fn file_problem(path: &Path) -> Option<String> {
    let name = path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy());
    if path.to_str().is_none() {
        return Some(format!("{name} has a name this form cannot keep. Rename the file first."));
    }
    if !path.is_absolute() {
        return Some("Choose a file on this computer.".into());
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return Some(format!("{name} is on a network drive. Copy it to this computer first."));
    }
    let Ok(meta) = path.symlink_metadata() else {
        return Some(format!("{name} is missing or cannot be read."));
    };
    if meta.is_dir() {
        return Some(format!("{name} is a folder. Drop one {FORMATS}."));
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
    if !matches!(ext.as_str(), "WAV" | "MP3") {
        let kind = if ext.is_empty() { "has no file type".to_owned() } else { format!("is {ext}") };
        return Some(format!("{name} {kind}. Suno takes {FORMATS}."));
    }
    if !meta.is_file() {
        return Some(format!("{name} is a link. Drop the file itself."));
    }
    if meta.len() < SMALLEST {
        return Some(format!("{name} is empty."));
    }
    (meta.len() > LARGEST).then(|| format!("{name} is {} MB. Suno takes {FORMATS}.", meta.len().div_ceil(1_000_000)))
}

/// Windows names a long path with a prefix the worker does not take.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

fn problem(carried: &Carried) -> Option<String> {
    match carried {
        Carried::Files(files) => match files.as_slice() {
            [] => Some(format!("Drop one {FORMATS}.")),
            [one] => file_problem(one),
            many => Some(format!("{} files. Suno takes one {FORMATS} at a time.", many.len())),
        },
        Carried::Refused(why) => Some(why.clone()),
        _ => None,
    }
}

fn name_of(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// The path in pasted words: as Explorer copies one, quoted, or as a file address.
pub(in crate::app) fn pasted_files(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(|line| line.trim().trim_matches(['"', '\'']))
        .filter(|line| !line.is_empty())
        .map(|line| {
            let file = line.strip_prefix("file:///").map(|rest| rest.replace("%20", " "));
            PathBuf::from(match file {
                Some(rest) if cfg!(windows) => rest.replace('/', "\\"),
                Some(rest) => format!("/{rest}"),
                None => line.to_owned(),
            })
        })
        .collect()
}

impl Studio {
    /// Where a drop goes when it is not over a slot: a file is uploaded, a song of the account is
    /// what the new song starts from, unless the form already reworks one.
    fn default_slot(&self, carried: &Carried) -> Slot {
        match carried {
            Carried::Songs(_) if !self.jobs.editor.reworks() => Slot::Inspo,
            _ => Slot::Audio,
        }
    }

    fn plan(&self, slot: Slot, carried: &Carried, problem: Option<&str>) -> Result<Plan, String> {
        if self.upload_locked() {
            return Err("Finish the current operation first.".into());
        }
        if let Some(why) = problem {
            return Err(why.into());
        }
        match (slot, carried) {
            (Slot::Voice, _) => Err(VOICE.into()),
            (_, Carried::Refused(why)) => Err(why.clone()),
            (_, Carried::Clip(_)) => Ok(Plan::Render),
            (_, Carried::Unnamed) => Ok(Plan::Look),
            (_, Carried::Files(files)) => match files.as_slice() {
                [one] => Ok(Plan::Upload(one.to_string_lossy().into_owned())),
                _ => Err(format!("Drop one {FORMATS}.")),
            },
            (Slot::Audio, Carried::Songs(songs)) => match songs.as_slice() {
                [(id, title)] => Ok(Plan::Source(id.clone(), title.clone())),
                _ => Err("Audio takes one song. Drop several on Inspo.".into()),
            },
            (Slot::Inspo, Carried::Songs(songs)) => Ok(Plan::References(songs.clone())),
        }
    }

    /// Puts `carried` into `slot`, or where it belongs without one. Local only.
    pub(in crate::app) fn attach(&mut self, slot: Option<Slot>, carried: Carried) -> bool {
        let carried = match carried {
            Carried::Files(files) => Carried::Files(files.into_iter().map(plain).collect()),
            other => other,
        };
        let target = slot.unwrap_or_else(|| self.default_slot(&carried));
        self.jobs.attach.checked = None;
        let plan = self.plan(target, &carried, problem(&carried).as_deref());
        let before = (self.jobs.editor.clone(), self.jobs.suno);
        let done = plan.and_then(|plan| match plan {
            Plan::Upload(path) => {
                let name = name_of(&path);
                self.jobs.editor.attach_upload(&path, target == Slot::Inspo);
                Ok(if target == Slot::Inspo {
                    format!(
                        "{name} is in Inspo. Suno needs the file first: review the upload, then it becomes a reference."
                    )
                } else {
                    format!("{name} is in Audio. Nothing is sent until you review and confirm the upload.")
                })
            }
            Plan::Source(id, title) => {
                let what = self.jobs.editor.attach_source(&id, &title)?;
                Ok(format!("{title} is in Audio as {what}. It is in Suno already, so nothing is uploaded."))
            }
            Plan::References(songs) => {
                let switched = self.jobs.editor.attach_references(&songs)?;
                let what = match songs.as_slice() {
                    [(_, title)] => title.clone(),
                    many => format!("{} songs", many.len()),
                };
                let mode = if switched { " The form is on Simple, which takes references." } else { "" };
                Ok(format!("{what} in Inspo. Nothing is uploaded.{mode}"))
            }
            Plan::Render | Plan::Look => Err(format!("Drop one {FORMATS}.")),
        });
        let ok = done.is_ok();
        self.jobs.attach.notice = Some(match done {
            Ok(text) => {
                self.invalidate_job();
                self.jobs.suno = true;
                self.jobs.picker = Value::Null;
                self.status.clear();
                let undo = Some(Box::new((before.0, before.1, self.editor_request())));
                Notice { text, done: true, undo, instead: None }
            }
            Err(text) => {
                let usable = target == Slot::Voice && self.plan(Slot::Audio, &carried, None).is_ok();
                let instead = (usable && problem(&carried).is_none()).then_some(carried);
                Notice { text, done: false, undo: None, instead }
            }
        });
        ok
    }

    /// Why `slot` takes no file now, if it does not.
    pub(in crate::app) fn refuses(&self, slot: Slot) -> Option<String> {
        self.plan(slot, &Carried::Unnamed, None).err()
    }

    /// Says why nothing was attached, for what fails before there is a file.
    pub(in crate::app) fn attach_failed(&mut self, text: String) {
        self.jobs.attach.notice = Some(Notice { text, done: false, undo: None, instead: None });
    }

    fn undo_attach(&mut self) {
        let Some(undo) = self.jobs.attach.notice.take().and_then(|notice| notice.undo) else { return };
        let (editor, suno, _) = *undo;
        self.invalidate_job();
        (self.jobs.editor, self.jobs.suno) = (editor, suno);
        self.status = "The form is as it was before the drop.".into();
    }

    /// The outcome of the last drop, with the way back. Read out as it changes.
    pub(super) fn attach_notice(&mut self, ui: &mut Ui) {
        let request = self.editor_request();
        let Some(notice) = &self.jobs.attach.notice else { return };
        // A way back that would take later edits with it is no longer offered.
        let undo = notice.undo.as_ref().is_some_and(|undo| undo.2 == request);
        if notice.done && !undo {
            self.jobs.attach.notice = None;
            return;
        }
        let (text, done) = (notice.text.clone(), notice.done);
        let instead = notice.instead.is_some();
        let (mut back, mut close, mut audio) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            let words = if done { text } else { format!("Not added. {text}") };
            let said = ui.colored_label(if done { accent_ink() } else { warning_ink() }, words);
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
            if undo {
                back = action(ui, "Undo drop", None);
            }
            if instead {
                audio = action(ui, "Put it in Audio", None);
            }
            close = action(ui, "Dismiss", None);
        });
        if back {
            self.undo_attach();
        } else if audio {
            let carried = self.jobs.attach.notice.take().and_then(|notice| notice.instead);
            if let Some(carried) = carried {
                self.attach(Some(Slot::Audio), carried);
            }
        } else if close {
            self.jobs.attach.notice = None;
        }
    }

    /// Asks the window for a file for `slot`.
    pub(super) fn ask_file(&mut self, slot: Slot) {
        self.jobs.attach.pick = Some(slot);
        self.jobs.attach.wanted = true;
    }

    pub(in crate::app) fn take_file_wanted(&mut self) -> bool {
        std::mem::take(&mut self.jobs.attach.wanted)
    }

    /// The file picked for the slot that asked for it.
    pub(in crate::app) fn picked_file(&mut self, path: PathBuf) {
        let slot = self.jobs.attach.pick.take().unwrap_or(Slot::Audio);
        self.attach(Some(slot), Carried::Files(vec![path]));
    }

    /// The source buttons' row, drawn this frame.
    pub(super) fn source_row_at(&mut self, row: Option<Rect>) {
        self.jobs.attach.row = row;
    }

    pub(in crate::app) fn attach_area(&mut self, area: Option<Rect>) {
        self.jobs.attach.area = area;
    }

    pub(in crate::app) fn attach_contains(&self, at: Pos2) -> bool {
        self.jobs.attach.area.is_some_and(|area| area.contains(at))
    }

    /// The three targets over the page: along the source buttons, or under the header on a page
    /// without them.
    fn zones(&self) -> Option<[Rect; 3]> {
        let area = self.jobs.attach.area?;
        let row = self.jobs.attach.row.filter(|row| area.intersects(*row));
        let width = row.map_or(area.shrink(8.).x_range(), |row| row.x_range());
        let top =
            row.map_or(area.top() + 64., |row| row.top()).clamp(area.top(), (area.bottom() - ZONE).max(area.top()));
        let strip = Rect::from_x_y_ranges(width, top..=(top + ZONE).min(area.bottom()));
        Some([share(strip, 0, 3), share(strip, 1, 3), share(strip, 2, 3)])
    }

    pub(in crate::app) fn slot_at(&self, at: Pos2) -> Option<Slot> {
        let zones = self.zones()?;
        SLOTS.iter().zip(zones).find(|(_, rect)| rect.contains(at)).map(|((slot, _), _)| *slot)
    }

    /// What is wrong with `carried`, looked up once while it is dragged.
    fn hovered_problem(&mut self, carried: &Carried) -> Option<String> {
        if self.jobs.attach.checked.as_ref().is_none_or(|(known, _)| known != carried) {
            self.jobs.attach.checked = Some((carried.clone(), problem(carried)));
        }
        self.jobs.attach.checked.as_ref().and_then(|(_, problem)| problem.clone())
    }

    /// What a drop at `at` would do, in a few words, and whether it would do anything.
    pub(in crate::app) fn attach_hint(&mut self, at: Option<Pos2>, carried: &Carried) -> (String, bool) {
        let problem = self.hovered_problem(carried);
        let slot = at.and_then(|at| self.slot_at(at)).unwrap_or_else(|| self.default_slot(carried));
        match self.plan(slot, carried, problem.as_deref()) {
            Ok(plan) => (words(slot, &plan).into(), true),
            Err(why) => (why, false),
        }
    }

    /// The targets over the page while something is dragged, each with what it does or why it does not.
    pub(in crate::app) fn attach_targets(&mut self, ui: &Ui, carried: &Carried, at: Option<Pos2>) {
        let problem = self.hovered_problem(carried);
        let (Some(area), Some(zones)) = (self.jobs.attach.area, self.zones()) else { return };
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("suno-drop"));
        let painter = ui.ctx().layer_painter(layer).with_clip_rect(area);
        let ground = ui.visuals().panel_fill.to_opaque();
        painter.rect_filled(area, 0., ground.gamma_multiply(0.72));
        let target = DROP_TARGET.attribute("kind", "area").look().color();
        let over = at.filter(|at| area.contains(*at));
        let hot = over.and_then(|at| self.slot_at(at));
        let text = |rect: Rect, words: &str, size: f32, ink| {
            let galley = painter.layout(words.to_owned(), theme::ui_font(size), ink, rect.width());
            painter.with_clip_rect(rect.intersect(area)).galley(rect.min, galley, ink);
        };
        for ((slot, name), rect) in SLOTS.iter().zip(zones) {
            let plan = self.plan(*slot, carried, problem.as_deref());
            let (ok, on) = (plan.is_ok(), hot == Some(*slot));
            painter.rect_filled(rect, 6., ground);
            if ok {
                painter.rect_filled(rect, 6., target.gamma_multiply(if on { 0.3 } else { 0.1 }));
            }
            let edge = if ok { Stroke::new(if on { 2.5 } else { 1.5 }, target) } else { Stroke::new(1., hint_ink()) };
            painter.rect_stroke(rect, 6., edge, StrokeKind::Inside);
            let inside = rect.shrink2(vec2(10., 8.));
            text(inside, name, theme::TEXT, name_ink());
            let said = match &plan {
                Ok(plan) => words(*slot, plan).to_owned(),
                // One reason for the file is enough, on the slot it is meant for.
                Err(_) if problem.is_some() && *slot != Slot::Audio => "Not available".into(),
                Err(_) if *slot == Slot::Voice => "Not here. Suno takes voices saved in your account only.".into(),
                Err(why) => format!("Not here. {why}"),
            };
            let below = Rect::from_min_max(inside.min + vec2(0., 20.), inside.max);
            text(below, &said, theme::TEXT_SMALL, if ok { name_ink() } else { hint_ink() });
        }
        let slot = self.default_slot(carried);
        if self.plan(slot, carried, problem.as_deref()).is_ok() {
            let name = SLOTS.iter().find(|(known, _)| *known == slot).map_or("Audio", |(_, name)| name);
            let under = Pos2::new(area.center().x, zones[0].bottom() + 16.);
            let words = format!("Anywhere else goes to {name}");
            let galley = painter.layout_no_wrap(words, theme::ui_font(theme::TEXT), name_ink());
            let rect = Align2::CENTER_TOP.anchor_size(under, galley.size());
            painter.rect_filled(rect.expand(6.), 4., ground);
            painter.galley(rect.min, galley, name_ink());
        }
    }

    /// An upload made for Inspo is a song of the account now. The next form refers to it.
    pub(super) fn finish_attached_upload(&mut self, job: &mut Value) {
        if job["attach_to"] != "inspo" || !matches!(job["state"].as_str(), Some("submitted" | "ready")) {
            return;
        }
        let Some(id) = job["audio_ids"][0].as_str().map(str::to_owned) else { return };
        let title = job["attach_name"].as_str().unwrap_or("Uploaded audio").to_owned();
        if let Some(record) = job.as_object_mut() {
            record.remove("attach_to");
        }
        self.jobs.editor.forget_upload();
        let text = match self.jobs.editor.attach_references(&[(id, title.clone())]) {
            Ok(_) => format!("{title} is uploaded and in Inspo."),
            Err(why) => format!("{title} is uploaded. {why}"),
        };
        self.jobs.attach.notice = None;
        self.status = text;
    }
}

fn words(slot: Slot, plan: &Plan) -> &'static str {
    match (slot, plan) {
        (Slot::Inspo, Plan::Upload(_)) => "Upload WAV or MP3, up to 400 MB, then use it as a reference",
        (_, Plan::Upload(_)) => "Upload WAV or MP3, up to 400 MB. Reviewed first",
        (_, Plan::Source(..)) => "Rework this song. No upload needed",
        (_, Plan::References(_)) => "Start from up to ten Suno songs. No upload needed",
        (Slot::Inspo, Plan::Render) => "Render this clip, upload it, then use it as a reference",
        (_, Plan::Look) => "WAV or MP3, up to 400 MB",
        (_, Plan::Render) => "Render this clip without its track's effects and review the upload",
    }
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
