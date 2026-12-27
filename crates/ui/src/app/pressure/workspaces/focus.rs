// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The one part of a project a live task may change, picked from a right-click menu or from what
//! is selected. The worker holds the task to it (`pressure-runtime/src/agents/focus.rs`).
use super::super::studio::Action;
use super::composer::cut_line;
use super::*;
use suhina_engine::model::{Channel, Device, DeviceKind, Project};

/// The command of the menu entries. The window runs it: no project changes.
pub(crate) const COMMAND: &str = "ui.focusAgent";
pub(crate) const ENTRY: &str = "Focus in Pressure One";

#[derive(Debug, Clone, PartialEq)]
pub(in crate::app) enum Focus {
    Track(u32),
    /// Its place in the chain, and its own id: another device can come to have the place.
    Device {
        track: u32,
        index: usize,
        id: u32,
    },
    Clips(Vec<u32>),
    Time {
        tracks: Vec<u32>,
        start: f64,
        end: f64,
    },
    Lane {
        track: u32,
        device: Option<(usize, u32)>,
        param: String,
        range: Option<(f64, f64)>,
    },
}

/// The widest name in the selection list. A longer one is cut in its middle.
const LIST_NAME: f32 = 280.;

fn list_key() -> egui::Id {
    egui::Id::unique("focus-list-item")
}

/// Whether `id` is the item of the selection list that has the keys. The list can reach past the
/// panel it was opened from, so where an item is does not say whose keys they are.
pub(in crate::app::pressure) fn list_holds(ctx: &Context, id: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<egui::Id>(list_key())) == Some(id)
}

const GONE: &str = "That part of the project is no longer there";

fn channel(project: &Project, track: u32) -> Option<&Channel> {
    project.channel_of_track(TrackId(track))
}

fn track_name(project: &Project, track: u32) -> Option<String> {
    if track == TrackId::MAIN.0 {
        return project.main_channel().map(|_| "Main".into());
    }
    live_rows::tracks(project).find(|t| t.id.0 == track).map(|t| t.name)
}

fn device(project: &Project, track: u32, index: usize) -> Option<&Device> {
    channel(project, track)?.devices.get(index).filter(|d| d.id.is_some())
}

fn builtin(device: &Device) -> Option<&'static suhina_device_api::DeviceInfo> {
    let DeviceKind::Builtin(id) = &device.kind else { return None };
    suhina_device_registry::info(id)
}

fn beats(start: f64, end: f64) -> String {
    let round = |beat: f64| (beat * 100.).round() / 100.;
    format!("beats {}–{}", round(start), round(end))
}

impl Focus {
    /// What a menu entry's `params` name in `project` now.
    pub(in crate::app) fn from_params(params: &Value, project: &Project) -> Result<Self, &'static str> {
        let id = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        let ids = |v: &Value| v.as_array().map(|a| a.iter().filter_map(id).collect::<Vec<_>>()).unwrap_or_default();
        let span = || {
            let (start, end) = params["start"].as_f64().zip(params["end"].as_f64())?;
            (start.is_finite() && end.is_finite() && start >= 0. && end > start).then_some((start, end))
        };
        let at = |track: u32| {
            let index = params["device"].as_u64().and_then(|n| usize::try_from(n).ok())?;
            Some((index, device(project, track, index)?.id.0))
        };
        let focus = match params["kind"].as_str() {
            Some("track") => id(&params["track"]).map(Self::Track),
            Some("device") => {
                id(&params["track"]).and_then(|track| at(track).map(|(index, id)| Self::Device { track, index, id }))
            }
            Some("clips") => Some(Self::Clips(ids(&params["clips"]))),
            Some("time") => span().map(|(start, end)| Self::Time { tracks: ids(&params["tracks"]), start, end }),
            Some("lane") => id(&params["track"]).zip(params["param"].as_str()).and_then(|(track, param)| {
                let device = if params["device"].is_null() { None } else { Some(at(track)?) };
                Some(Self::Lane { track, device, param: param.to_owned(), range: span() })
            }),
            _ => None,
        };
        let focus = focus.ok_or(GONE)?;
        match &focus {
            Self::Clips(clips) if clips.len() > 256 => Err("Focus on at most 256 clips"),
            Self::Time { tracks, .. } if tracks.len() > 128 => Err("Focus on at most 128 tracks"),
            _ if focus.describe(project).is_none() => Err(GONE),
            _ => Ok(focus),
        }
    }

    /// Its name in `project` as it is now, `None` when any of it is gone or was replaced.
    pub(in crate::app) fn describe(&self, project: &Project) -> Option<String> {
        match self {
            Self::Track(track) => track_name(project, *track),
            Self::Device { track, index, id } => {
                let device = device(project, *track, *index).filter(|d| d.id.0 == *id)?;
                Some(format!("{} › {}", track_name(project, *track)?, device.name))
            }
            Self::Clips(clips) => {
                let find = |id: u32| {
                    let lanes = project.arrangement.lanes.iter();
                    lanes
                        .filter_map(|l| Some((l.track?, l)))
                        .find_map(|(track, lane)| lane.clips.iter().find(|c| c.id.0 == id).map(|clip| (track, clip)))
                };
                if let [clip] = clips[..] {
                    let (track, clip) = find(clip)?;
                    let name = project
                        .content(clip.content)
                        .map(|c| c.name.trim())
                        .filter(|n| !n.is_empty())
                        .unwrap_or("Clip");
                    return Some(format!("{} › {name}", track_name(project, track.0)?));
                }
                (!clips.is_empty() && clips.iter().all(|id| find(*id).is_some()))
                    .then(|| format!("{} clips", clips.len()))
            }
            Self::Time { tracks, start, end } => {
                let names = tracks.iter().map(|t| track_name(project, *t)).collect::<Option<Vec<_>>>()?;
                let who = match &names[..] {
                    [] => return None,
                    [one] => one.clone(),
                    many => format!("{} tracks", many.len()),
                };
                Some(format!("{who} › {}", beats(*start, *end)))
            }
            Self::Lane { track, device: at, param, range } => {
                let name = match at {
                    None => {
                        channel(project, *track)?;
                        let mut letters = param.chars();
                        letters.next().map(|c| c.to_uppercase().chain(letters).collect::<String>())?
                    }
                    Some((index, id)) => {
                        let device = device(project, *track, *index).filter(|d| d.id.0 == *id)?;
                        let known = builtin(device).and_then(|i| i.params.iter().find(|p| p.id == param.as_str()));
                        format!("{} › {}", device.name, known.map_or(param.as_str(), |p| p.name.as_ref()))
                    }
                };
                let span = range.map(|(a, b)| format!(", {}", beats(a, b))).unwrap_or_default();
                Some(format!("{} › {name} automation{span}", track_name(project, *track)?))
            }
        }
    }

    /// What a task can change here, so the limits show before anything is sent.
    fn reach(&self, project: &Project) -> &'static str {
        match self {
            Self::Track(track) if *track == TrackId::MAIN.0 => "Can change: devices on Main",
            Self::Track(_) => "Can change: level, pan, mute, solo, name, devices, clips on or off",
            Self::Device { track, index, .. } => match device(project, *track, *index).and_then(builtin) {
                Some(_) => "Can change: its parameters, on or off",
                None => "Can change: on or off. Its parameters are not shared.",
            },
            Self::Clips(_) => "Can change: these clips on or off",
            Self::Time { .. } => "Can change: clips inside this range on or off",
            Self::Lane { .. } => "Can change: points on this lane",
        }
    }

    /// The target as the worker takes it, with its `label`.
    pub(super) fn payload(&self, label: &str) -> Value {
        let on = |track: &u32| if *track == TrackId::MAIN.0 { json!("main") } else { json!(track) };
        let label: String = label.chars().take(100).collect();
        match self {
            Self::Track(track) => json!({"kind":"track","track":on(track),"label":label}),
            Self::Device { track, index, id } => {
                json!({"kind":"device","track":on(track),"device":index,"device_id":id,"label":label})
            }
            Self::Clips(clips) => json!({"kind":"clips","clips":clips,"label":label}),
            Self::Time { tracks, start, end } => {
                json!({"kind":"time","tracks":tracks,"start":start,"end":end,"label":label})
            }
            Self::Lane { track, device, param, range } => {
                let mut lane = json!({"kind":"lane","track":on(track),"param":param,"label":label});
                if let Some((index, id)) = device {
                    lane["device"] = json!(index);
                    lane["device_id"] = json!(id);
                }
                if let Some((start, end)) = range {
                    lane["start"] = json!(start);
                    lane["end"] = json!(end);
                }
                lane
            }
        }
    }
}

impl Workspace {
    /// Scopes the next request. An approval given for another scope does not carry over.
    pub(super) fn set_focus(&mut self, focus: Option<Focus>) {
        if self.focus != focus {
            self.focus = focus;
            self.level_draft = None;
            self.consent = false;
            self.nudge = false;
        }
    }

    pub(super) fn focus_stale(&self, s: &Session) -> bool {
        self.focus.as_ref().is_some_and(|f| f.describe(s.project()).is_none())
    }

    /// The focus as a removable chip, with what a task can change there.
    pub(super) fn focus_chip(&mut self, ui: &mut Ui, s: &Session) {
        let Some(focus) = &self.focus else {
            ui.small(format!(
                "Whole project. Right-click a track, clip or device and choose {ENTRY} to limit the task."
            ));
            return;
        };
        let label = focus.describe(s.project());
        let words = label.as_ref().map_or_else(|| "Focus is gone".to_owned(), |l| format!("Focus: {l}"));
        let mut remove = false;
        ui.horizontal(|ui| {
            composer::state_dot(ui, label.is_some(), if label.is_some() { "Focused" } else { "Focus is gone" });
            let width = ui.available_width() - Action::WIDTH - ui.spacing().item_spacing.x;
            cut_line(ui, &words, width);
            remove = Action::ClearFocus.draw(ui, self.task.is_none()).clicked();
        });
        if label.is_some() {
            ui.small(focus.reach(s.project()));
        } else {
            ui.label("The target was removed or replaced. Pick it again, or remove the focus to work on the project.");
            self.consent = false;
        }
        if remove {
            self.set_focus(None);
        }
    }

    /// The button that focuses what is selected in the project: a list, since a clip, a device and
    /// a track can be selected at once. Opened from the keyboard, the list takes the keys: Up,
    /// Down, Home and End move in it, and Escape gives them back to the button. After a pick they
    /// go to the request ([`crate::app::App::focus_agent`]).
    pub(super) fn focus_picker(&mut self, ui: &mut Ui) {
        let ready = self.task.is_none() && !self.selected_parts.is_empty();
        let button = Action::Focus
            .draw(ui, ready)
            .on_disabled_hover_text("Select a track, a clip, a device or a time range first");
        let opened = button.id.with("opened-by-keys");
        let within = button.id.with("keys-in-list");
        let shown = egui::Popup::menu(&button).show(|ui| {
            let mut to = ui.data_mut(|d| d.remove_temp::<bool>(opened)).map(|_| 0);
            let last = self.selected_parts.len().saturating_sub(1);
            let mut items = Vec::new();
            let font = crate::kit::theme::ui_font(crate::kit::theme::TEXT);
            let room = LIST_NAME.min(ui.ctx().content_rect().width() - 80.).max(1.);
            for (index, (label, params)) in self.selected_parts.iter().enumerate() {
                let (face, cut) = crate::kit::table::middle_cut(ui.painter(), label, &font, room);
                let mut item = crate::kit::menu::Entry::new(&face).chosen(false).named(label).show(ui);
                if cut {
                    item = item.on_hover_text(label);
                }
                show_focus(ui, &item);
                if item.has_focus() {
                    let keys = egui::EventFilter { vertical_arrows: true, ..Default::default() };
                    ui.memory_mut(|m| m.set_focus_lock_filter(item.id, keys));
                    let pressed = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
                    if pressed(egui::Key::ArrowDown) {
                        to = Some(if index == last { 0 } else { index + 1 });
                    } else if pressed(egui::Key::ArrowUp) {
                        to = Some(index.checked_sub(1).unwrap_or(last));
                    } else if pressed(egui::Key::Home) {
                        to = Some(0);
                    } else if pressed(egui::Key::End) {
                        to = Some(last);
                    }
                }
                if item.clicked() {
                    self.focus_pick = Some(params.clone());
                    ui.close();
                }
                items.push(item);
            }
            if let Some(item) = to.and_then(|index| items.get(index)) {
                item.request_focus();
            }
            // Escape takes the keys from the item before the list closes, and leaves them nowhere.
            // Only another control that has them means they left the list.
            if let Some(focused) = ui.memory(|m| m.focused()) {
                let inside = items.iter().any(|item| item.id == focused);
                ui.data_mut(|d| {
                    d.insert_temp(within, inside);
                    if inside {
                        d.insert_temp(list_key(), focused);
                    }
                });
            }
        });
        let open = shown.is_some();
        if button.clicked()
            && button.has_focus()
            && egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&button))
        {
            // The list takes the keys once it is laid out, in the next frame.
            ui.data_mut(|d| d.insert_temp(opened, true));
            ui.ctx().request_repaint();
        }
        // A pick does so at once, so the request can take them from the button in the next frame.
        if (!open || self.focus_pick.is_some()) && ui.data_mut(|d| d.remove_temp::<bool>(within)) == Some(true) {
            button.request_focus();
        }
    }
}

impl crate::app::App {
    /// Opens the prompt on what `params` name, beside the project unless Agents is already open.
    pub(in crate::app) fn focus_agent(&mut self, params: &Value) {
        let Some(session) = self.session() else { return };
        match Focus::from_params(params, session.project()) {
            Ok(focus) => {
                self.engineer.check_task_target(self.studio_target(), self.settings.agents);
                let w = &mut self.engineer.workspace;
                w.set_focus(Some(focus));
                w.external = false;
                w.beside = true;
                w.grab_keys = true;
                if w.view != View::Agents {
                    w.view = View::Arrangement;
                    if let Some(ctx) = self.frame_ctx.clone().filter(|ctx| !visible(ctx)) {
                        toggle(&ctx);
                    }
                }
            }
            Err(message) => self.status = crate::app::Status::Hint(message.into()),
        }
    }

    /// Runs the pick of the last frame and lists what can be focused now.
    pub(in crate::app) fn follow_focus(&mut self) {
        if let Some(params) = self.engineer.workspace.focus_pick.take() {
            self.focus_agent(&params);
        }
        let parts = self.selected_parts();
        let context = self.session().map(|s| super::super::studio::Context::read(s.project(), &parts));
        self.engineer.studio.context = context;
        self.engineer.studio.observe_writers(self.engineer.status.as_ref());
        self.engineer.workspace.selected_parts = parts;
    }

    fn selected_parts(&self) -> Vec<(String, Value)> {
        let Some(session) = self.session() else { return Vec::new() };
        let mut parts = Vec::new();
        if self.shown == crate::app::View::Arrangement {
            if let Some(t) = self.arrangement.time_selection() {
                let tracks: Vec<_> = t.tracks.iter().map(|t| t.0).collect();
                parts.push(json!({"kind":"time","tracks":tracks,"start":t.start,"end":t.end}));
            }
            let clips: Vec<_> = self.arrangement.selected_clips().iter().map(|(_, clip)| clip.0).collect();
            if !clips.is_empty() {
                parts.push(json!({"kind":"clips","clips":clips}));
            }
        }
        if let Some((track, at)) = &self.selected_device {
            parts.push(json!({"kind":"device","track":track.0,"device":at.value()}));
        }
        parts.extend(self.selected_tracks().iter().take(1).map(|t| json!({"kind":"track","track":t.0})));
        parts
            .into_iter()
            .filter_map(|params| {
                let label = Focus::from_params(&params, session.project()).ok()?.describe(session.project())?;
                Some((label, params))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "focus_tests.rs"]
mod tests;
