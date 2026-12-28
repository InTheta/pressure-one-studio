// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Upload only the immutable, single-render measurement, after an explicit account check.
use super::*;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;

enum Event {
    Browser(String),
    Account(String, Sender<()>),
    Done(&'static str),
}

#[derive(Default)]
pub(super) struct Draft {
    events: Option<Receiver<Event>>,
    account: Option<(String, Sender<()>)>,
    message: &'static str,
}

impl Draft {
    pub(super) fn show(&mut self, ui: &mut Ui, data: &Analysis, locked: bool) {
        let Some(audio) = &data.render else { return };
        if let Some(rx) = &self.events {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
            match rx.try_recv() {
                Ok(Event::Browser(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
                Ok(Event::Account(name, tx)) => self.account = Some((name, tx)),
                Ok(Event::Done(message)) => *self = Self { message, ..Self::default() },
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    *self =
                        Self { message: "Worker disconnected. Check SoundCloud before retrying.", ..Self::default() }
                }
                Err(_) => {}
            }
        }
        if self.events.is_none() && button_if(ui, "Sign in to SoundCloud…", !locked).clicked() {
            let (tx, rx) = channel();
            let (audio, rate, channels) = (audio.clone(), data.rate, data.delivery_channels);
            self.events = Some(rx);
            self.message = "Finish sign-in in your browser. No audio sent yet.";
            std::thread::spawn(move || {
                let mut approved = false;
                let message = match run(&tx, audio, rate, channels, &mut approved) {
                    Ok(()) => "Private track created. Check SoundCloud for processing status.",
                    Err(_) if approved => "Upload unconfirmed. Check SoundCloud before retrying.",
                    Err(_) => "No upload. Check pressure-runtime soundcloud-setup, sign-in and loopback port 49763.",
                };
                let _ = tx.send(Event::Done(message));
            });
        }
        if let Some((account, tx)) = &self.account {
            ui.label(format!(
                "Send the prepared arrangement snapshot to {account} as “Pressure One draft”? This creates a private track."
            ));
            if button_if(ui, "Upload private track", !locked).clicked() {
                if tx.send(()).is_err() {
                    *self = Self { message: "Confirmation expired. Sign in again.", ..Self::default() };
                    return;
                }
                self.account = None;
                self.message = "Uploading. Check SoundCloud before repeating this action.";
            } else if button(ui, "Cancel upload").clicked() {
                *self = Self::default();
            }
        } else if !self.message.is_empty() {
            ui.small(self.message);
        }
    }
}

fn run(events: &Sender<Event>, audio: Arc<Audio>, rate: u32, channels: u16, approved: &mut bool) -> Result<(), ()> {
    let path = std::env::current_exe()
        .map_err(|_| ())?
        .with_file_name(format!("pressure-runtime{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .arg("soundcloud-draft")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ())?;
    let mut lines = BufReader::new(child.stdout.take().ok_or(())?).lines();
    let mut next = || lines.next().and_then(Result::ok).ok_or(());
    let mut stdin = child.stdin.take();
    let result = (|| {
        let url = next()?;
        if !url.starts_with("https://secure.soundcloud.com/authorize?") {
            return Err(());
        }
        events.send(Event::Browser(url)).map_err(|_| ())?;
        let name = next()?;
        if !name.starts_with('@') {
            return Err(());
        }
        let (tx, rx) = channel();
        events.send(Event::Account(name, tx)).map_err(|_| ())?;
        rx.recv_timeout(Duration::from_secs(300)).map_err(|_| ())?;
        *approved = true;
        let mut writer = BufWriter::new(stdin.take().ok_or(())?);
        writeln!(writer, "{}", json!(["private", rate, channels, audio.len()])).map_err(|_| ())?;
        for frame in audio.iter() {
            for sample in &frame[..usize::from(channels)] {
                writer.write_all(&sample.to_le_bytes()).map_err(|_| ())?;
            }
        }
        writer.flush().map_err(|_| ())?;
        drop(writer);
        if next()? == "private" { Ok(()) } else { Err(()) }
    })();
    drop(stdin);
    let status = child.wait().map_err(|_| ())?;
    result.and(if status.success() { Ok(()) } else { Err(()) })
}
