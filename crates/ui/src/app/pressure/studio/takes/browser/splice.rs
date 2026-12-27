// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only folder navigation. Auditions use Studio's existing sample voice.
use super::*;
use std::{path::Path, sync::mpsc};

fn splice_dir(home: &Path) -> Option<PathBuf> {
    let path = home.join("Splice").join("sounds");
    (home.is_absolute() && path.is_dir()).then_some(path)
}

pub(super) fn default_splice_dir() -> Option<PathBuf> {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    splice_dir(Path::new(&std::env::var_os(home)?))
}

struct Entry {
    path: PathBuf,
    folder: bool,
}

#[derive(Default)]
struct Listing {
    entries: Vec<Entry>,
    limited: bool,
}

fn list(path: &Path) -> std::io::Result<Listing> {
    let mut listing = Listing::default();
    for item in std::fs::read_dir(path)? {
        let item = item?;
        let kind = item.file_type()?;
        let path = item.path();
        if kind.is_dir() || (kind.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"))) {
            if listing.entries.len() >= 4096 {
                listing.limited = true;
                break;
            }
            listing.entries.push(Entry { path, folder: kind.is_dir() });
        }
    }
    listing.entries.sort_unstable_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.path.cmp(&b.path)));
    Ok(listing)
}

pub(super) struct Folder {
    root: PathBuf,
    current: PathBuf,
    pending: Option<mpsc::Receiver<std::io::Result<Listing>>>,
    listing: Option<Listing>,
}

impl Folder {
    pub(super) fn open(root: PathBuf, ctx: &egui::Context) -> Self {
        let mut folder = Self { current: root.clone(), root, pending: None, listing: None };
        folder.read(ctx);
        folder
    }

    fn read(&mut self, ctx: &egui::Context) {
        self.listing = None;
        let (tx, rx) = mpsc::channel();
        let path = self.current.clone();
        let ctx = ctx.clone();
        self.pending = std::thread::Builder::new()
            .name("splice-folder".into())
            .spawn(move || {
                let _ = tx.send(list(&path));
                ctx.request_repaint();
            })
            .ok()
            .map(|_| rx);
    }

    fn rows(&mut self, ui: &mut Ui, playing: Option<&PathBuf>) -> Option<PathBuf> {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ui.small("Reading folder…");
                    return None;
                }
                result => {
                    self.listing = result.ok().and_then(Result::ok);
                    self.pending = None;
                }
            }
        }
        let Some(listing) = &self.listing else {
            ui.small("Could not read folder. Check local sync and reopen.");
            return None;
        };
        if listing.limited {
            ui.small("Showing the first 4096 entries.");
        } else if listing.entries.is_empty() {
            ui.small("No folders or WAV files here.");
        }
        let mut selected = None;
        egui::ScrollArea::vertical().id_salt(("splice", &self.current)).max_height(155.).show_rows(
            ui,
            HEIGHT,
            listing.entries.len(),
            |ui, range| {
                for entry in listing.entries.get(range).unwrap_or_default() {
                    let on = playing == Some(&entry.path);
                    let action = if entry.folder {
                        "Open"
                    } else if on {
                        "Stop"
                    } else {
                        "Play"
                    };
                    let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                    let label = format!("{action} · {name}");
                    let r = choice(ui, &label, on).on_hover_text(&label);
                    show_focus(ui, &r);
                    if r.clicked() {
                        selected = Some((entry.path.clone(), entry.folder));
                    }
                }
            },
        );
        let (path, folder) = selected?;
        if folder {
            self.current = path;
            self.read(ui.ctx());
            None
        } else {
            Some(path)
        }
    }
}

impl Studio {
    pub(super) fn browse_splice(&mut self, ui: &mut Ui) {
        let Some(folder) = &mut self.library.splice else { return };
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            let back = button(ui, "Back to takes");
            show_focus(ui, &back);
            close = back.clicked();
            if folder.current != folder.root {
                let up = button(ui, "Up one folder");
                show_focus(ui, &up);
                if up.clicked() {
                    folder.current.pop();
                    folder.read(ui.ctx());
                }
            }
            if self.cueing.is_some() {
                let stop = button(ui, "Stop preview");
                show_focus(ui, &stop);
                if stop.clicked() {
                    self.cue = Some(None);
                }
            }
        });
        if close {
            self.stop_cue();
            self.library.splice = None;
            return;
        }
        let relative = folder.current.strip_prefix(&folder.root).unwrap_or(Path::new(""));
        ui.small(format!("Splice / sounds / {}", relative.display()));
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        if let Some(path) = folder.rows(ui, self.cueing.as_ref()) {
            self.seek_from = 0.;
            self.cue = Some((self.cueing.as_ref() != Some(&path)).then_some(path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_existing_sounds_directory_is_browsable() {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).unwrap();
        let home = std::env::temp_dir().join(format!("splice-test-{:032x}", u128::from_le_bytes(bytes)));
        fs::create_dir(&home).unwrap();
        let sounds = home.join("Splice").join("sounds");
        assert_eq!(splice_dir(&home), None);
        fs::create_dir(home.join("Splice")).unwrap();
        fs::write(&sounds, []).unwrap();
        assert_eq!(splice_dir(&home), None);
        fs::remove_file(&sounds).unwrap();
        fs::create_dir(&sounds).unwrap();
        assert_eq!(splice_dir(&home), Some(sounds.clone()));
        fs::create_dir(sounds.join("Pack")).unwrap();
        fs::write(sounds.join("A.WAV"), b"original").unwrap();
        fs::write(sounds.join("skip.txt"), []).unwrap();
        let listing = list(&sounds).unwrap();
        assert_eq!(listing.entries.len(), 2);
        assert_eq!(listing.entries[0].path, sounds.join("Pack"));
        assert_eq!(listing.entries[1].path, sounds.join("A.WAV"));
        assert_eq!(fs::read(sounds.join("A.WAV")).unwrap(), b"original");
        fs::remove_dir_all(home).unwrap();
    }
}
