// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only folder navigation. Auditions use Studio's existing sample voice.
use super::*;
use std::{path::Path, sync::mpsc};

mod find;
mod panel;
mod setup;
pub(super) use panel::Panel;
pub(in crate::app::pressure) use setup::Checklist;

// Check before any filesystem access, including environment-derived fallbacks.
// Windows treats UNC shares and device namespaces as absolute paths too.
fn local_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        path.is_absolute()
            && matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
    }
    #[cfg(not(windows))]
    path.is_absolute()
}

fn samples(root: &Path) -> Option<PathBuf> {
    if !local_path(root) {
        return None;
    }
    ["Samples", "sounds"].into_iter().map(|name| root.join(name)).find(|p| p.is_dir())
}

// The desktop client keeps one local settings file per profile. Never guess which
// account is active, or inspect account state, logs or the sample database.
fn configured_root(profiles: &Path) -> Option<PathBuf> {
    use std::io::Read;
    if !local_path(profiles) {
        return None;
    }
    let mut settings = None;
    for (i, entry) in std::fs::read_dir(profiles).ok()?.take(33).enumerate() {
        if i == 32 {
            return None;
        }
        let entry = entry.ok()?;
        if entry.file_name().to_str()?.starts_with("user-") && entry.file_type().ok()?.is_dir() {
            if settings.is_some() {
                return None;
            }
            settings = Some(entry.path().join("settings.json"));
        }
    }
    let path = settings?;
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(65537).read_to_end(&mut bytes).ok()?;
    if bytes.len() > 65536 {
        return None;
    }
    let data: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let dir = data.get("splice_folder")?.as_str()?;
    let root = PathBuf::from(dir);
    local_path(&root).then_some(root)
}

fn splice_dir(home: &Path) -> Option<PathBuf> {
    samples(&home.join("Documents/Splice")).or_else(|| samples(&home.join("Splice")))
}

pub(super) fn default_splice_dir() -> Option<PathBuf> {
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
        && let Some(root) = configured_root(&PathBuf::from(local).join("SpliceSettings/users/default"))
        && let Some(dir) = samples(&root)
    {
        return Some(dir);
    }
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    splice_dir(Path::new(&std::env::var_os(home)?))
}

fn instrument_present(common: &Path) -> bool {
    local_path(common)
        && common.join("VST3/Splice/Splice INSTRUMENT.vst3/Contents/x86_64-win/Splice INSTRUMENT.vst3").is_file()
}

fn selection(path: PathBuf) -> Selection {
    let name = path.file_stem().unwrap_or_default().to_string_lossy().chars().take(80).collect();
    Selection { stems: false, paths: vec![path], name }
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

// A pack may vanish between showing its row and opening it. Only step up
// for missing paths, never for permission errors or beyond the sample root.
fn list_available(root: &Path, mut path: PathBuf) -> std::io::Result<(PathBuf, Listing)> {
    loop {
        match list(&path) {
            Ok(listing) => return Ok((path, listing)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && path != root && path.starts_with(root) => {
                if !path.pop() {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
    }
}

pub(super) struct Folder {
    root: PathBuf,
    current: PathBuf,
    selected: Option<PathBuf>,
    instrument: bool,
    pending: Option<mpsc::Receiver<std::io::Result<(PathBuf, Listing)>>>,
    recovered: bool,
    listing: Option<Listing>,
}

impl Folder {
    pub(super) fn open(root: PathBuf, ctx: &egui::Context) -> Self {
        let instrument =
            cfg!(windows) && std::env::var_os("CommonProgramFiles").is_some_and(|p| instrument_present(Path::new(&p)));
        let mut folder = Self {
            instrument,
            recovered: false,
            selected: None,
            current: root.clone(),
            root,
            pending: None,
            listing: None,
        };
        folder.read(ctx);
        folder
    }

    fn read(&mut self, ctx: &egui::Context) {
        self.selected = None;
        self.recovered = false;
        self.listing = None;
        let (tx, rx) = mpsc::channel();
        let path = self.current.clone();
        let root = self.root.clone();
        let ctx = ctx.clone();
        self.pending = std::thread::Builder::new()
            .name("splice-folder".into())
            .spawn(move || {
                let _ = tx.send(list_available(&root, path));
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
                    self.pending = None;
                    if let Ok(Ok((path, listing))) = result {
                        self.listing = Some(listing);
                        if path != self.current {
                            self.current = path;
                            self.recovered = true;
                            // Redraw the breadcrumb before offering rows from the parent.
                            ui.ctx().request_repaint();
                            return None;
                        }
                    }
                }
            }
        }
        let Some(listing) = &self.listing else {
            ui.small("Could not read folder. Check local sync.");
            let retry = button(ui, "Retry folder");
            show_focus(ui, &retry);
            if retry.clicked() {
                self.read(ui.ctx());
            }
            return None;
        };
        if self.recovered {
            ui.small("Folder disappeared. Showing the nearest available parent.");
        }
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
        let root = folder.root.file_name().unwrap_or_default().to_string_lossy();
        ui.small(format!("Splice / {root} / {}", relative.display()));
        if folder.instrument {
            ui.small("INSTRUMENT VST3 found on disk").on_hover_text("Use the plug-in browser to scan and load it.");
        }
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        if let Some(path) = folder.rows(ui, self.cueing.as_ref()) {
            folder.selected = Some(path.clone());
            self.seek_from = 0.;
            self.cue = Some((self.cueing.as_ref() != Some(&path)).then_some(path));
        }
        if let Some(path) = &folder.selected {
            ui.add(egui::Label::new(path.file_name().unwrap_or_default().to_string_lossy()).truncate());
            let ready = self.pending.is_none() && self.take_import.is_none() && self.library.staged.is_none();
            let add = button_if(ui, "Review for library", ready)
                .on_hover_text("Review a local copy before saving it as a take");
            show_focus(ui, &add);
            if add.clicked() {
                self.library.staged = Some(selection(path.clone()));
                self.library.splice = None;
                self.stop_cue();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn missing_pack_recovers_inside_root_and_retries_after_restore() {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).unwrap();
        let temp = std::env::temp_dir().join(format!("splice-retry-{:032x}", u128::from_le_bytes(bytes)));
        let root = temp.join("Samples");
        let pack = root.join("Pack");
        let loops = pack.join("Loops");
        fs::create_dir_all(&loops).unwrap();
        fs::write(temp.join("outside.wav"), []).unwrap();
        fs::write(pack.join("inside.wav"), []).unwrap();
        fs::remove_dir(&loops).unwrap();
        let (path, listing) = list_available(&root, loops.clone()).unwrap();
        assert_eq!(path, pack);
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].path, pack.join("inside.wav"));
        fs::remove_dir_all(&pack).unwrap();
        assert_eq!(list_available(&root, loops.clone()).unwrap().0, root);
        fs::remove_dir(&root).unwrap();
        assert!(matches!(list_available(&root, loops.clone()), Err(e) if e.kind() == std::io::ErrorKind::NotFound));
        fs::create_dir_all(&loops).unwrap();
        assert_eq!(list_available(&root, loops.clone()).unwrap().0, loops);
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn discovery_rejects_non_drive_paths_before_io() {
        for path in [
            r"\\server\share",
            "//server/share",
            r"\\?\UNC\server\share",
            r"\\.\C:\folder",
            r"C:relative",
            r"\rooted",
            "",
        ] {
            assert!(!local_path(Path::new(path)), "{path}");
        }
        assert!(local_path(Path::new(r"D:\Sample Packs")));
        assert!(local_path(Path::new("C:/Splice")));
    }

    #[test]
    fn relocated_library_resolves_both_sample_layouts() {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).unwrap();
        let temp = std::env::temp_dir().join(format!("splice-moved-{:032x}", u128::from_le_bytes(bytes)));
        let profile = temp.join("user-1");
        fs::create_dir_all(&profile).unwrap();
        let settings = profile.join("settings.json");
        let moved = temp.join("Custom Library");
        let discover = || configured_root(&temp).and_then(|root| samples(&root));
        let mut json = json!({"splice_folder": moved}).to_string().into_bytes();
        fs::write(&settings, &json).unwrap();
        assert_eq!(discover(), None);
        fs::create_dir_all(moved.join("sounds")).unwrap();
        assert_eq!(discover(), Some(moved.join("sounds")));
        fs::create_dir(moved.join("Samples")).unwrap();
        assert_eq!(discover(), Some(moved.join("Samples")));
        json.resize(65536, b' ');
        fs::write(&settings, &json).unwrap();
        assert_eq!(discover(), Some(moved.join("Samples")));
        json.push(b' ');
        fs::write(&settings, &json).unwrap();
        assert_eq!(discover(), None);
        fs::remove_dir_all(temp).unwrap();
    }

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
        let modern = home.join("Documents/Splice/Samples");
        fs::create_dir_all(&modern).unwrap();
        assert_eq!(splice_dir(&home), Some(modern));
        let profile = home.join("user-1");
        fs::create_dir(&profile).unwrap();
        let settings = profile.join("settings.json");
        for invalid in ["{", "{}", r#"{"splice_folder":"relative"}"#] {
            fs::write(&settings, invalid).unwrap();
            assert_eq!(configured_root(&home), None);
        }
        fs::write(&settings, json!({"splice_folder":home}).to_string()).unwrap();
        assert_eq!(configured_root(&home), Some(home.clone()));
        fs::create_dir(home.join("user-2")).unwrap();
        assert_eq!(configured_root(&home), None);
        let staged = selection(sounds.join("A.WAV"));
        assert_eq!(staged.name, "A");
        assert!(!staged.stems);
        assert_eq!(staged.paths, [sounds.join("A.WAV")]);
        let bundle = home.join("VST3/Splice/Splice INSTRUMENT.vst3/Contents/x86_64-win");
        fs::create_dir_all(&bundle).unwrap();
        assert!(!instrument_present(&home));
        fs::write(bundle.join("Splice INSTRUMENT.vst3"), []).unwrap();
        assert!(instrument_present(&home));
        fs::remove_dir_all(home).unwrap();
    }
}
