// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Gets one remote song's audio for the browser to play. One worker runs at a time; only the
//! last song asked for starts, however many were clicked while it ran.
use super::*;
use std::sync::Arc;

type Run = Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync>;

pub(super) struct Play {
    worker: Option<(String, Receiver<Result<Value, String>>)>,
    wanted: Option<String>,
    run: Run,
}

impl Default for Play {
    fn default() -> Self {
        Self { worker: None, wanted: None, run: Arc::new(review) }
    }
}

/// A finished request: the song's ID, the worker's reply, and whether it is still wanted, which
/// it is not once another song, or none, was asked for since.
type Played = (String, Value, bool);

impl Play {
    /// What the library's pages go through too, so a test answers both.
    pub(super) fn runner(&self) -> Run {
        Arc::clone(&self.run)
    }

    fn start(&mut self, id: &str) -> Result<(), String> {
        self.launch(id, json!({"op":"suno_play","audio_id":id}))
    }

    fn launch(&mut self, id: &str, payload: Value) -> Result<(), String> {
        let (tx, rx) = channel();
        let run = Arc::clone(&self.run);

        std::thread::Builder::new()
            .name("studio-suno-play".into())
            .spawn(move || {
                let _ = tx.send(run(payload));
            })
            .map_err(|_| "Could not start Studio worker")?;
        self.worker = Some((id.to_owned(), rx));
        Ok(())
    }

    fn poll(&mut self) -> Option<Played> {
        use std::sync::mpsc::TryRecvError;
        let (id, rx) = self.worker.take()?;
        let reply = match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                self.worker = Some((id, rx));
                return None;
            }
            Ok(Ok(reply)) if reply["ok"].is_boolean() => reply,
            Ok(Err(e)) if e == "Could not launch reviewer" || e == "Could not locate Studio" => {
                json!({"ok":false,"code":"worker_missing","message":"Cannot start pressure-runtime. Restore the matching Studio package."})
            }
            _ => json!({"ok":false,"code":"play_failed","message":"The worker stopped before replying. Try again."}),
        };
        let wanted = self.wanted.as_deref() == Some(id.as_str());
        if wanted {
            self.wanted = None;
        } else if let Some(next) = self.wanted.clone()
            && self.start(&next).is_err()
        {
            self.wanted = None;
        }
        Some((id, reply, wanted))
    }
}

impl Studio {
    /// Asks for the audio of the song `id`. Free: the worker never confirms a credit.
    pub(in crate::app) fn request_play(&mut self, id: &str) -> Result<(), String> {
        if self.destination.is_none() || self.take_preview {
            return Err("Select a live project".into());
        }
        let play = &mut self.jobs.play;
        if play.worker.is_none() {
            play.start(id)?;
        }
        play.wanted = Some(id.to_owned());
        Ok(())
    }

    /// Explicit file choices and credit decisions are never queued or replayed.
    pub(in crate::app) fn play_choice(&mut self, id: &str, source: Option<&std::path::Path>) -> Result<(), String> {
        if self.destination.is_none() || self.take_preview || self.jobs.play.worker.is_some() {
            return Err("Wait for the current preview and select a live project".into());
        }
        let request = match source {
            Some(path) => json!({"op":"suno_local_copy","audio_id":id,"source":path}),
            None => json!({"op":"suno_unlock_mp3","audio_id":id,"approved_song":id,"download_credits":1}),
        };
        self.jobs.play.launch(id, request)?;
        self.jobs.play.wanted = Some(id.to_owned());
        Ok(())
    }

    /// The local file a finished download in Create left for a listed song, as (ID, path). A cover
    /// or a split names its source song too, and is not that song's audio.
    pub(in crate::app) fn prepared_song(&self) -> Option<(&str, &str)> {
        let job = self.jobs.current.as_ref()?;
        (job["provider"] == "suno"
            && job["state"] == "complete"
            && job["operation"].is_null()
            && job["suno"].is_null()
            && job["prompt"].is_null())
        .then_some((job["audio_id"].as_str()?, job["path"].as_str()?))
    }

    /// The song whose audio is on its way.
    pub(in crate::app) fn play_wanted(&self) -> Option<&str> {
        self.jobs.play.wanted.as_deref()
    }

    /// Nothing plays when the running request ends. Audio it finds is still listed.
    pub(in crate::app) fn cancel_play(&mut self) {
        self.jobs.play.wanted = None;
    }

    pub(in crate::app) fn poll_play(&mut self, ctx: &egui::Context) -> Option<Played> {
        let done = self.jobs.play.poll();
        if self.jobs.play.worker.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        done
    }

    #[cfg(test)]
    pub(in crate::app) fn play_with(&mut self, run: impl Fn(Value) -> Result<Value, String> + Send + Sync + 'static) {
        self.jobs.play.run = Arc::new(run);
    }
}
