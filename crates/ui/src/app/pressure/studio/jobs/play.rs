// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Gets one remote song's audio for the browser to play. One worker runs at a time; only the
//! last song asked for starts, however many were clicked while it ran.
use super::*;
use std::sync::Arc;

type Run = Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync>;

/// A song's ID and the file type asked for. None is any local copy, else an MP3.
type Wanted = (String, Option<&'static str>);

pub(super) struct Play {
    worker: Option<(Wanted, Receiver<Result<Value, String>>)>,
    wanted: Option<Wanted>,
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

    fn start(&mut self, wanted: Wanted) -> Result<(), String> {
        let mut request = json!({"op":"suno_play","audio_id":wanted.0});
        if let Some(format) = wanted.1 {
            request["format"] = json!(format);
        }
        self.launch(wanted, request)
    }

    fn launch(&mut self, wanted: Wanted, payload: Value) -> Result<(), String> {
        let (tx, rx) = channel();
        let run = Arc::clone(&self.run);

        std::thread::Builder::new()
            .name("studio-suno-play".into())
            .spawn(move || {
                let _ = tx.send(run(payload));
            })
            .map_err(|_| "Could not start Studio worker")?;
        self.worker = Some((wanted, rx));
        Ok(())
    }

    fn poll(&mut self) -> Option<Played> {
        use std::sync::mpsc::TryRecvError;
        let (asked, rx) = self.worker.take()?;
        let mut reply = match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                self.worker = Some((asked, rx));
                return None;
            }
            Ok(Ok(reply)) if reply["ok"].is_boolean() => reply,
            Ok(Err(e)) if e == "Could not launch reviewer" || e == "Could not locate Studio" => {
                json!({"ok":false,"code":"worker_missing","message":"Cannot start pressure-runtime. Restore the matching Studio package."})
            }
            _ => json!({"ok":false,"code":"play_failed","message":"The worker stopped before replying. Try again."}),
        };
        // A worker from an older package does not know the choice and would hand back any copy.
        if let Some(format) = asked.1
            && reply["ok"] == true
            && !reply["path"].as_str().is_some_and(|path| is_format(path, format))
        {
            reply = json!({"ok":false,"code":"format_unavailable","format":format,
                "message":format!("Suno's audio did not arrive as {}. The other type was not used.", format.to_uppercase())});
        }
        let wanted = self.wanted.as_ref() == Some(&asked);
        if wanted {
            self.wanted = None;
        } else if let Some(next) = self.wanted.clone()
            && self.start(next).is_err()
        {
            self.wanted = None;
        }
        Some((asked.0, reply, wanted))
    }
}

impl Studio {
    /// Asks for the audio of the song `id`, in `format` when one was chosen. Free: the worker
    /// never confirms a credit.
    pub(in crate::app) fn request_play(&mut self, id: &str, format: Option<&'static str>) -> Result<(), String> {
        if self.destination.is_none() || self.take_preview {
            return Err("Select a live project".into());
        }
        let play = &mut self.jobs.play;
        let wanted = (id.to_owned(), format);
        if play.worker.is_none() {
            play.start(wanted.clone())?;
        }
        play.wanted = Some(wanted);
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
        self.jobs.play.launch((id.to_owned(), None), request)?;
        self.jobs.play.wanted = Some((id.to_owned(), None));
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
        self.jobs.play.wanted.as_ref().map(|(id, _)| id.as_str())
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
