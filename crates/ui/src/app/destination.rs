// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Human-facing destinations only. Keep the library, backups and recovery where they are.

use super::*;
use std::{fs, io};

#[cfg(all(not(test), target_os = "windows"))]
fn music() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    // MyMusic follows the user's Known Folder relocation, including OneDrive.
    let shell = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let result = suhina_child::command(shell)
        .creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; [Environment]::GetFolderPath('MyMusic')",
        ])
        .output()
        .ok()?;
    let path = PathBuf::from(std::str::from_utf8(&result.stdout).ok()?.trim_start_matches('\u{feff}').trim());
    (result.status.success() && path.is_absolute()).then_some(path)
}

#[cfg(any(test, target_os = "linux"))]
fn xdg_music(home: &Path, dirs: &str) -> Option<PathBuf> {
    let value = dirs.lines().find_map(|line| line.trim().strip_prefix("XDG_MUSIC_DIR="))?;
    let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
    let path = value.strip_prefix("$HOME/").map_or_else(|| PathBuf::from(value), |part| home.join(part));
    (path.is_absolute() && path != home).then_some(path)
}

#[cfg(all(not(test), not(target_os = "windows")))]
fn music() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    #[cfg(target_os = "linux")]
    {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        if let Ok(text) = fs::read_to_string(config.join("user-dirs.dirs"))
            && text.lines().any(|l| l.trim().starts_with("XDG_MUSIC_DIR="))
        {
            return xdg_music(&home, &text);
        }
    }
    Some(home.join("Music"))
}

// Unit tests must never create a folder in the developer's Music library.
#[cfg(test)]
fn music() -> Option<PathBuf> {
    None
}

fn writable(path: &Path) -> io::Result<()> {
    let meta = path.metadata()?;
    if !meta.is_dir() || meta.permissions().readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // ACLs, quotas and full volumes can all defeat a permissions-only check.
    let mut random = [0; 8];
    getrandom::fill(&mut random).map_err(|_| io::ErrorKind::Other)?;
    let probe = path.join(format!(".pressure-{:016x}", u64::from_le_bytes(random)));
    let mut file = fs::File::create_new(&probe)?;
    let result = io::Write::write_all(&mut file, b"1").and_then(|_| file.sync_all());
    drop(file);
    fs::remove_file(probe)?;
    result
}

fn destination(last: Option<&Path>, music: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    if let Some(last) = last {
        return (last.is_absolute() && writable(last).is_ok()).then(|| last.to_owned());
    }
    let music = music()?;
    // A small Linux install has no Music folder yet. Its parent must exist: a relocated folder on a
    // drive that is not connected stays a question for the person.
    if !music.is_dir() {
        fs::create_dir(&music).ok()?;
    }
    let folder = music.join("Pressure One");
    if !folder.exists() {
        writable(&music).ok()?;
        fs::create_dir(&folder).ok()?;
    }
    writable(&folder).ok()?;
    Some(folder)
}

impl App {
    /// First saves and exports go to the person's Music folder. Only the desktop asks for it: an
    /// embedded or tested window keeps the folders it was given and never writes to Music.
    pub fn use_music_folder(&mut self) {
        self.music_folder = true;
    }

    /// Where the first save of a project starts: the folder set in Settings, which a save creates
    /// when it is not there yet, or else Music, or else the default projects folder.
    pub(super) fn first_save_destination(&self) -> PathBuf {
        let custom = Path::new(self.settings.projects_folder.trim());
        if !custom.as_os_str().is_empty() {
            return if custom.exists() {
                destination(Some(custom), || None).unwrap_or_default()
            } else {
                custom.to_owned()
            };
        }
        let last = self.settings.export_destination.as_ref().map(|(dir, _)| Path::new(dir));
        if last.is_none() && !self.music_folder {
            return self.projects_folder();
        }
        self.music_destination()
    }

    pub(super) fn music_destination(&self) -> PathBuf {
        let last = self.settings.export_destination.as_ref().map(|(dir, _)| Path::new(dir));
        destination(last, || self.music_folder.then(music).flatten()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_needs_a_writable_folder_and_preserves_unicode() {
        let root = std::env::temp_dir().join(format!("pressure-音楽-{}", std::process::id()));
        assert_eq!(xdg_music(&root, r#"XDG_MUSIC_DIR="$HOME/Musique""#), Some(root.join("Musique")));
        assert_eq!(xdg_music(&root, r#"XDG_MUSIC_DIR="$HOME/""#), None);
        assert!(destination(None, || Some(root.join("missing drive/Music"))).is_none());
        assert!(!root.exists());
        let folder = destination(None, || Some(root.clone())).unwrap();
        assert_eq!(folder, root.join("Pressure One"));
        assert_eq!(destination(Some(&folder), || None), Some(folder.clone()));
        let mut app = App::new();
        app.projects.add(Session::new(suhina_session::blank_project()), Some("Été 東京".into())).unwrap();
        app.open_export();
        let form = app.export_dialog.take().unwrap();
        assert!(form.path.ends_with("Été 東京.wav"));
        assert_eq!(form.depth, 1);
        let audio = folder.join("Été 東京.flac");
        let (tx, rx) = std::sync::mpsc::channel();
        app.export_project = Some((app.projects.active().unwrap(), "Été 東京".into()));
        app.export = Some(rx);
        tx.send(Ok(json!({"path":audio}))).unwrap();
        app.poll_export(&egui::Context::default());
        assert_eq!(app.export_receipt, Some(audio));
        let (settings, _) = crate::settings::Settings::from_text(&app.settings.to_text());
        assert_eq!(settings.export_destination, app.settings.export_destination);
        app.open_export();
        let form = app.export_dialog.as_mut().unwrap();
        assert!(Path::new(&form.path).starts_with(&folder));
        assert!(form.path.ends_with(".flac"));
        form.overwrite = true;
        form.accept_pick(&folder.join("別.wav"));
        assert!(!form.overwrite);
        app.save_active(false);
        assert_eq!(app.save_prompt.as_ref().unwrap().folder, folder.display().to_string());
        let original = folder.metadata().unwrap().permissions();
        let mut locked = original.clone();
        locked.set_readonly(true);
        fs::set_permissions(&folder, locked).unwrap();
        assert!(destination(Some(&folder), || None).is_none());
        fs::set_permissions(&folder, original).unwrap();
        fs::remove_dir(folder).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn export_receipt_exposes_the_file_and_both_actions() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut app = App::new();
        let path = std::env::temp_dir().join("This is a long name for a song in a narrow window.wav");
        app.export_receipt = Some(path.clone());
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(290., 240.))
            .build_ui_state(|ui, app: &mut App| app.show_export_receipt(ui), app);
        harness.run();
        harness.get_by_label("Exported This is a long name for a song in a narrow window.wav");
        harness.get_by_label("Play").click();
        harness.run();
        assert_eq!(harness.state_mut().take_export_play_request(), Some(path.clone()));
        harness.get_by_label("Show in folder").click();
        harness.run();
        assert_eq!(harness.state_mut().take_reveal_request(), Some(path));
    }

    #[test]
    fn full_disk_keeps_export_form_for_retry() {
        let mut app = App::new();
        app.set_session(Session::new(suhina_session::blank_project()), &[]);
        app.open_export();
        let (tx, rx) = std::sync::mpsc::channel();
        app.export_project = Some((app.projects.active().unwrap(), "曲".into()));
        app.export = Some(rx);
        let error = io::Error::from(io::ErrorKind::StorageFull).to_string();
        tx.send(Err(error.clone())).unwrap();
        app.poll_export(&egui::Context::default());
        assert!(matches!(app.status,Status::Error(ref s) if s.contains(&error)));
        assert!(!app.export_dialog.unwrap().busy);
        assert!(app.export_receipt.is_none());
    }
}
