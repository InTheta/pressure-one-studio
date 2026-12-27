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
    fn start(&mut self, id: &str) -> Result<(), String> {
        let (tx, rx) = channel();
        let run = Arc::clone(&self.run);
        let payload = json!({"op":"suno_play","audio_id":id});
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
