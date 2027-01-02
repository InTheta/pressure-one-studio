// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The first minutes, one step at a time, in a row over the project: hear it, change it, undo it.
//! Each step does what the editor's own control does and says where that control is.
use super::*;
use crate::app::{NewProject, Status, pressure::demo};
use crate::kit::widgets::Action as Run;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Night Signal.
    Demo,
    /// The person's own song.
    Song,
    /// The demo split into stems.
    Stems,
}

/// The demo track that plays the melody.
const MELODY: &str = "Signal";

#[derive(Default)]
pub(super) struct Tour {
    pub(super) kind: Option<Kind>,
    /// The project it is about. None while that one is still opening.
    target: Option<Target>,
    /// The tab shown when a new project was asked for: the tour starts in the next one.
    before: Option<Target>,
    heard: bool,
    /// Play once the project and its sound output are there: the press that opened it asked for it.
    play: bool,
    edited: bool,
    /// The melody was out in the frame before.
    muted: bool,
    /// An undo brought the melody back.
    melody_back: bool,
    /// How many undo steps the project had made when the tour began.
    made: u64,
    beat: Option<Receiver<Result<PathBuf, String>>>,
    error: Option<String>,
}

/// The step shown, as it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Fill,
    Listen,
    Edit,
    Done,
    Stems,
}

impl Tour {
    pub(super) fn begin(&mut self, kind: Kind, before: Option<Target>) {
        *self = Self { kind: Some(kind), before, play: kind == Kind::Demo, ..Self::default() };
    }

    fn follow(&mut self, target: Target, made: u64) {
        (self.target, self.made) = (Some(target), made);
    }

    /// The stems of the demo are on the timeline of `target`.
    pub(super) fn after_split(&mut self, target: Target) {
        self.begin(Kind::Stems, None);
        self.target = Some(target);
    }

    pub(super) fn step(&self, empty: bool) -> Option<Step> {
        self.target?;
        Some(match self.kind? {
            Kind::Stems => Step::Stems,
            Kind::Song if empty => Step::Fill,
            _ if !self.heard => Step::Listen,
            Kind::Demo if !self.edited => Step::Edit,
            _ => Step::Done,
        })
    }
}

/// What a press in the row asks for.
enum Press {
    Beat,
    Browser,
    Play,
    Stop,
    Audio,
    Heard,
    Mastering,
    Mute,
    Undo,
    Redo,
    Extras,
    Close,
}

impl App {
    /// The guide's first choice: Night Signal in a tab, with the row that leads through it.
    pub(super) fn start_demo_tour(&mut self) {
        self.engineer.demo.error = None;
        // Open already: go back to it instead of making another.
        if let Some(owner) = self.engineer.demo.owner
            && self.projects.get(suhina_session::ProjectId(owner.0)).is_some_and(|s| s.studio_identity() == owner.1)
        {
            if self.studio_target() != Some(owner) {
                self.run(&Run::new("project.switch", json!({"project": owner.0})));
            }
            self.show_only_the_tracks();
            self.engineer.workspace.guide.tour.begin(Kind::Demo, None);
            self.demo_tour_ready();
            return;
        }
        self.show_only_the_tracks();
        self.engineer.workspace.guide.tour.begin(Kind::Demo, None);
        self.request_night_signal();
    }

    /// The timeline with every track in sight. The panel under it opens with a double-clicked clip,
    /// the mixer with its button.
    pub(super) fn show_only_the_tracks(&mut self) {
        self.engineer.show_arrangement();
        self.shown = crate::app::View::Arrangement;
        self.detail_open = false;
        self.editor_closed = false;
        self.mixer_visible = Some(false);
    }

    /// The guide's other choice: a new song, or the empty one already on screen.
    pub(super) fn start_song_tour(&mut self) {
        let before = self.studio_target();
        let here = self.session().is_some_and(|s| empty(s) && !s.has_unsaved_changes() && s.source().is_none());
        let tour = &mut self.engineer.workspace.guide.tour;
        if here {
            tour.begin(Kind::Song, None);
        } else {
            tour.begin(Kind::Song, before);
            self.new_request = Some(NewProject::Blank { returns: self.settings.view.new_returns });
        }
        self.show_only_the_tracks();
    }

    /// Ties a tour that waits for the demo to the tab it opened in.
    fn demo_tour_ready(&mut self) {
        let made = self.session().map(|s| s.undo_steps().1);
        let owner = self.engineer.demo.owner.filter(|o| Some(*o) == self.studio_target());
        if let (Some(target), Some(made)) = (owner, made) {
            self.engineer.workspace.guide.tour.follow(target, made);
        }
    }

    pub(super) fn poll_tour(&mut self, ctx: &Context) {
        let target = self.studio_target();
        // A demo that could not be made goes back to the choice, which says why.
        let tour = &self.engineer.workspace.guide.tour;
        if tour.kind == Some(Kind::Demo) && tour.target.is_none() && self.engineer.demo.error.is_some() {
            self.engineer.workspace.guide.tour = Tour::default();
            self.engineer.workspace.guide.show(Page::Music);
            return;
        }
        let tour = &self.engineer.workspace.guide.tour;
        match (tour.kind, tour.target) {
            (Some(Kind::Demo), None) => self.demo_tour_ready(),
            (Some(Kind::Song), None) if self.new_request.is_none() && target.is_some() && target != tour.before => {
                let made = self.session().map_or(0, |s| s.undo_steps().1);
                if let Some(target) = target {
                    self.engineer.workspace.guide.tour.follow(target, made);
                }
            }
            _ => {}
        }
        // A closed project ends its tour.
        if let Some((id, identity)) = self.engineer.workspace.guide.tour.target
            && self.projects.get(suhina_session::ProjectId(id)).is_none_or(|s| s.studio_identity() != identity)
        {
            self.engineer.workspace.guide.tour = Tour::default();
        }
        // The press that asked for the demo asked to hear it.
        let tour = &self.engineer.workspace.guide.tour;
        if tour.play
            && tour.target.is_some()
            && tour.target == self.studio_target()
            && !self.settings_open
            && let Some(player) = self.session().and_then(Session::player)
        {
            let running = player.monitor().running();
            self.engineer.workspace.guide.tour.play = false;
            if !running {
                self.run(&Run::new("transport.play", json!({})));
            }
        }
        let Some(rx) = &self.engineer.workspace.guide.tour.beat else { return };
        let made = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            result => result.unwrap_or_else(|_| Err("The beat could not be made. Try again.".into())),
        };
        self.engineer.workspace.guide.tour.beat = None;
        if let Err(error) = made.and_then(|path| self.place_beat(&path)) {
            self.engineer.workspace.guide.tour.error = Some(error);
        }
    }

    fn place_beat(&mut self, path: &std::path::Path) -> Result<(), String> {
        let id = self.engineer.workspace.guide.tour.target.ok_or("The song was closed")?.0;
        let session = self.projects.session_mut(Some(suhina_session::ProjectId(id))).map_err(|e| e.to_string())?;
        let mut run = |id: &str, params: Value| session.execute(id, &params).map(drop).map_err(|e| e.to_string());
        // The beat was made at this tempo. The song is empty, so nothing else moves.
        run("transport.setTempo", json!({"bpm":132}))?;
        run("clip.addFiles", json!({"paths":[path],"separate":true,"requireAll":true,"start":0,"warp":"off"}))?;
        self.revision += 1;
        self.status = Status::Done("Added a starter beat".into());
        Ok(())
    }

    /// The row over the project, while its project is the one shown in Arrangement.
    pub(super) fn tour_strip(&mut self, ui: &mut Ui) {
        if self.engineer.workspace.view != View::Arrangement {
            return;
        }
        let tour = &self.engineer.workspace.guide.tour;
        if tour.kind == Some(Kind::Demo) && tour.target.is_none() {
            egui::Panel::top("studio-first-steps").show(ui, |ui| {
                ui.label("Making Night Signal on this computer…");
            });
            return;
        }
        let target = self.studio_target();
        let Some(session) = self.session() else { return };
        let (made, playing) = (session.undo_steps().1, session.player().is_some_and(|p| p.monitor().running()));
        let (sound, undo, redo) = (session.player().is_some(), session.can_undo(), session.can_redo());
        let nothing = empty(session);
        let muted = melody_muted(session);
        let instruments = nothing && has_instrument(session);
        let ready = self.typing.on && instruments;
        let tour = &mut self.engineer.workspace.guide.tour;
        if tour.target.is_none() || tour.target != target {
            return;
        }
        // An edit made by hand leaves nothing to redo, so only an undo counts.
        tour.melody_back = redo && !muted && (tour.muted || tour.melody_back);
        tour.muted = muted;
        let (back, melody) = (redo && !muted, tour.melody_back);
        tour.heard |= playing;
        tour.edited |= tour.heard && made > tour.made;
        let Some(step) = tour.step(nothing) else { return };
        let of = match (tour.kind, step) {
            (_, Step::Stems) => String::new(),
            (Some(Kind::Song), Step::Fill) | (Some(Kind::Demo), Step::Listen) => "Step 1 of 3. ".into(),
            (Some(Kind::Song), Step::Listen) | (_, Step::Edit) => "Step 2 of 3. ".into(),
            _ => "Step 3 of 3. ".to_owned(),
        };
        let demo = tour.kind == Some(Kind::Demo);
        let making = tour.beat.is_some();
        let error = tour.error.clone();
        let mut press = None;
        egui::Panel::top("studio-first-steps").min_size(34.).show(ui, |ui| {
            crate::kit::keys::bar(ui.ctx(), ui.max_rect());
            let mut act = |ui: &mut Ui, label: &str, main: bool, on: bool, what: Press| {
                let pressed = if main { primary_word(ui, label, on) } else { click(ui, label, on) };
                if pressed {
                    press = Some(what);
                }
            };
            let text = match step {
                Step::Fill if ready => "Your song is ready. Play the keys A to K, or add a beat to start from.",
                Step::Fill if instruments => {
                    "Your instruments are ready. Add a starter beat or drop in your own audio files."
                }
                Step::Fill => "Your song is empty. Add a beat to start from, or drop in your own audio files.",
                Step::Listen if !sound => {
                    "No sound output is open, so nothing can be heard yet. Choose your speakers or headphones."
                }
                Step::Listen if demo => "Press Play. Space does the same.",
                Step::Listen => "Now listen. Space plays and stops too.",
                Step::Edit => "This is Night Signal. Space stops and plays it. Now change it: take the melody out.",
                Step::Done if demo && back && melody => "The melody is back.",
                Step::Done if demo && back => "Your change is undone.",
                Step::Done if demo => "You edited a song. Undo takes the last change back.",
                Step::Done => "That is a start. Drag in more sounds from the Browser, then save it from the File menu.",
                Step::Stems if redo && !undo => "The split is undone. The mix plays as before.",
                Step::Stems => "One mix is now four tracks: drums, bass, other and vocals. Mute one to hear the rest.",
            };
            ui.label(format!("{of}{text}"));
            if let Some(error) = &error {
                ui.label(error);
            }
            ui.horizontal_wrapped(|ui| {
                match step {
                    Step::Fill => {
                        act(
                            ui,
                            if making { "Adding a beat…" } else { "Add a starter beat" },
                            true,
                            !making,
                            Press::Beat,
                        );
                        act(ui, "Open Browser", false, true, Press::Browser);
                    }
                    Step::Listen if !sound => {
                        act(ui, "Choose audio output…", true, true, Press::Audio);
                        act(ui, "Go on without sound", false, true, Press::Heard);
                    }
                    Step::Listen => {
                        act(ui, if demo { "Play Night Signal" } else { "Play my song" }, true, true, Press::Play)
                    }
                    Step::Edit => act(ui, "Mute the melody", true, true, Press::Mute),
                    Step::Done => {
                        // The edit is put back first. Then the way on is the main action.
                        let first = demo && undo && !back;
                        if first {
                            act(ui, "Undo my edit", true, true, Press::Undo);
                        }
                        act(ui, "Set up extras", !first, true, Press::Extras);
                        if demo {
                            act(ui, "Take the 2-minute mastering tour", false, true, Press::Mastering);
                        } else {
                            act(ui, "Open Browser", false, true, Press::Browser);
                        }
                    }
                    Step::Stems => {
                        // Off only without a sound output. While it plays it stops, which the undo needs.
                        if playing {
                            act(ui, "Stop the stems", true, true, Press::Stop);
                        } else {
                            act(ui, "Play the stems", true, sound, Press::Play);
                        }
                        if redo && !undo {
                            act(ui, "Redo split", false, true, Press::Redo);
                        } else {
                            act(ui, "Undo split", false, undo && !playing, Press::Undo);
                        }
                    }
                }
                act(
                    ui,
                    if matches!(step, Step::Done | Step::Stems) { "Done" } else { "Skip the steps" },
                    false,
                    true,
                    Press::Close,
                );
            });
        });
        let Some(press) = press else { return };
        self.engineer.workspace.guide.tour.error = None;
        match press {
            Press::Beat => self.make_beat(),
            Press::Browser => self.set_browser_open(true),
            Press::Play => self.run(&Run::new("transport.play", json!({}))),
            Press::Stop => self.run(&Run::new("transport.stop", json!({}))),
            Press::Audio => self.show_audio_settings(),
            Press::Mastering => {
                self.engineer.workspace.guide.tour = Tour::default();
                self.engineer.open_workspace(ui.ctx(), View::Mastering);
            }
            Press::Heard => self.engineer.workspace.guide.tour.heard = true,
            Press::Mute => self.run(&Run::new("track.setMute", json!({"tracks":[MELODY],"mute":true}))),
            Press::Undo => self.run(&Run::new("edit.undo", json!({}))),
            Press::Redo => self.run(&Run::new("edit.redo", json!({}))),
            Press::Extras => {
                self.engineer.workspace.guide.tour = Tour::default();
                self.engineer.workspace.guide.show(Page::Stems);
            }
            Press::Close => self.engineer.workspace.guide.tour = Tour::default(),
        }
        ui.ctx().request_repaint();
    }

    fn make_beat(&mut self) {
        let root = self.demo_root();
        let ctx = self.frame_ctx.clone();
        let tour = &mut self.engineer.workspace.guide.tour;
        let root = match root {
            Ok(root) => root,
            Err(error) => {
                tour.error = Some(error);
                return;
            }
        };
        let (tx, rx) = channel();
        // A thread that cannot start drops its end, which reads as a failure.
        let _ = std::thread::Builder::new().name("starter-beat".into()).spawn(move || {
            let _ = tx.send(demo::prepare_beat(&root));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        tour.beat = Some(rx);
    }

    #[cfg(test)]
    pub(super) fn wait_beat(&mut self) {
        // The window may have taken it up already.
        let Some(rx) = self.engineer.workspace.guide.tour.beat.take() else { return };
        let result = rx.recv().unwrap();
        let (tx, rx) = channel();
        tx.send(result).unwrap();
        self.engineer.workspace.guide.tour.beat = Some(rx);
    }
}

/// Whether the demo plays without its melody.
fn melody_muted(session: &Session) -> bool {
    let p = session.project();
    let track = p.tracks.iter().find(|t| t.name == MELODY);
    track.and_then(|t| t.channel).and_then(|c| p.channel(c)).is_some_and(|c| c.mute)
}

/// Whether a track that plays notes has something to play them with.
fn has_instrument(session: &Session) -> bool {
    let p = session.project();
    let mut tracks = p.tracks.iter().filter(|t| t.content.notes);
    tracks.any(|t| {
        t.channel
            .and_then(|c| p.channel(c))
            .is_some_and(|c| (0..c.devices.len()).any(|i| session.device_is_instrument(t.id, &[i]) == Some(true)))
    })
}

/// Whether nothing is in the song yet, on the timeline or in a slot.
fn empty(session: &Session) -> bool {
    let p = session.project();
    p.arrangement.lanes.iter().all(|l| l.clips.is_empty())
        && p.launcher.columns.iter().flat_map(|c| &c.slots).all(|s| s.clip.is_none())
}
