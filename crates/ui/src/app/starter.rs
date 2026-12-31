// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The desktop New action. A template and project.new retain their own initial state.

use super::*;
use suhina_engine::model::{Device, DeviceKind, DeviceParam};

impl App {
    /// Build in isolation so even the first undo cannot dismantle the instruments.
    pub fn starter_session(returns: bool) -> Result<Session, suhina_session::CommandError> {
        let mut initial = Session::new(suhina_session::blank_project_with(returns));
        initial.execute("device.add", &json!({"track":1,"stock":"subtractive/glass-keys"}))?;
        initial.execute("device.addDrumKit", &json!({"track":2}))?;
        let mut project = initial.project().clone();
        for (i, name) in ["Keys", "Drums"].into_iter().enumerate() {
            project.tracks[i].name = name.into();
            project.arrangement.lanes[i].name = name.into();
            project.channels[i].name = name.into();
            project.channels[i].volume = 0.55;
        }
        let kit = project.channels[1].devices[0].as_group_mut().ok_or("Missing drum kit")?;
        // Standard drum notes plus the white keys under A S D F at the default octave.
        for (key, name, decay, noise, octave, cutoff) in [
            (36, "Kick", 0.32, false, 0., 420.),
            (38, "Snare", 0.18, true, 1., 6200.),
            (42, "Hat", 0.055, true, 1., 15500.),
            (46, "Open hat", 0.28, true, 1., 15500.),
            (60, "Kick", 0.32, false, -2., 420.),
            (62, "Snare", 0.18, true, -1., 6200.),
            (64, "Hat", 0.055, true, 0., 15500.),
            (65, "Open hat", 0.28, true, 0., 15500.),
        ] {
            let pad = &mut kit.branches[key];
            pad.name = name.into();
            let mut synth = Device::new(name, DeviceKind::Builtin("subtractive".into()));
            synth.params = [
                ("osc1_wave", 0.),
                ("osc1_oct", octave),
                ("osc1_on", if cutoff > 10000. { 0. } else { 1. }),
                ("osc1_gain", -6.),
                ("osc2_on", 0.),
                ("noise_on", if noise { 1. } else { 0. }),
                ("noise_gain", -9.),
                ("filter_freq", cutoff),
                ("env1_attack", 0.001),
                ("env1_decay", decay),
                ("env1_sustain", 0.),
                ("env1_release", decay),
            ]
            .into_iter()
            .map(|(id, value)| DeviceParam::new(id, value))
            .collect();
            pad.devices = vec![synth];
        }
        project.assign_ids().map_err(|_| "Could not assign instrument IDs")?;
        let mut session = Session::new(project);
        session.execute("track.setArm", &json!({"track":1,"armed":true}))?;
        Ok(session)
    }

    /// Called only after opening the new tab succeeded.
    pub fn starter_opened(&mut self) {
        if let Some(id) = self.projects.active() {
            self.starter_hints.push(id);
            self.auto_arm.armed.insert(id, TrackId(1));
            if !self.typing.on {
                self.toggle_typing_keys();
            }
        }
    }

    pub(super) fn starter_hint(&mut self, ui: &mut Ui) {
        self.starter_hints.retain(|id| self.projects.get(*id).is_some_and(|s| s.project().contents.is_empty()));
        if self.typing.on && self.projects.active().is_some_and(|id| self.starter_hints.contains(&id)) {
            egui::Panel::top("starter-hint").show(ui, |ui| {
                ui.label("Play the keys A to K, or drop an audio file here.");
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_engine::{AudioPool, LiveEvent, Renderer};
    use suhina_session::Player;

    #[test]
    fn starter_tracks_sound_without_samples() {
        for (track, key) in [(1, 60), (2, 36), (2, 62), (2, 64)] {
            let mut session = App::starter_session(false).unwrap();
            assert!(!session.can_undo());
            if track == 2 {
                session.execute("track.setArm", &json!({"track":1,"armed":false})).unwrap();
                session.execute("track.setArm", &json!({"track":2,"armed":true})).unwrap();
            }
            let mut renderer =
                Renderer::stopped(session.project(), &AudioPool::new(), 48000, suhina_session::devices()).unwrap();
            session.attach_player(Player::new(renderer.controller(), None));
            let mut app = App::new();
            app.set_session(session, &[]);
            app.starter_opened();
            assert!(app.typing.on);
            // The first window frame routes MIDI to the newly attached output.
            app.projects.poll_plugins();
            let mut block = [0.; 2048];
            renderer.process(&mut block);
            assert!(app.projects.live_input().send(LiveEvent::NoteOn { key, velocity: 0.8 }));
            app.follow_midi_pads(&egui::Context::default());
            assert!(app.starter_hints.is_empty());
            renderer.process(&mut block);
            assert!(block.iter().any(|x| x.abs() > 0.001), "track {track} key {key}");
            assert!(block.iter().all(|x| x.abs() < 1.));
        }
    }
}
