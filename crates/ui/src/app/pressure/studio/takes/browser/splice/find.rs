// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where Splice's samples, apps and plug-ins are on Windows, macOS and Linux. It looks at folder
//! names, and at the folder the desktop app's preferences name. Never at accounts or databases.
//! The system is a value, so every layout is tested on every system.
use super::*;

pub(super) const APPS: [&str; 2] = ["Splice", "Splice Create"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Os {
    Windows,
    Mac,
    Linux,
}

impl Os {
    pub(super) const HERE: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(target_os = "macos") {
        Self::Mac
    } else {
        Self::Linux
    };
}

/// The folders discovery starts from.
pub(super) struct Roots {
    pub(super) os: Os,
    pub(super) home: Option<PathBuf>,
    /// The home folder's synced copy (`OneDrive`), where Windows may keep Documents and Music.
    pub(super) synced: Option<PathBuf>,
    /// Each user's app data: `LOCALAPPDATA`, or the Library's Application Support.
    pub(super) local: Option<PathBuf>,
    /// Where apps are for every user.
    pub(super) programs: Option<PathBuf>,
    /// The folders `VST3` folders are in.
    pub(super) plugins: Vec<PathBuf>,
    /// Drives, and folders that hold mounted ones.
    pub(super) drives: Vec<PathBuf>,
}

impl Roots {
    pub(super) fn system() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| local_path(p));
        match Os::HERE {
            Os::Windows => Self {
                os: Os::Windows,
                home: var("USERPROFILE"),
                synced: var("OneDrive"),
                local: var("LOCALAPPDATA"),
                programs: var("ProgramFiles"),
                plugins: var("CommonProgramFiles").into_iter().collect(),
                drives: ('C'..='Z').map(|drive| PathBuf::from(format!("{drive}:\\"))).collect(),
            },
            Os::Mac => {
                let home = var("HOME");
                let below = |path: &str| home.as_ref().map(|h| h.join(path));
                Self {
                    os: Os::Mac,
                    synced: None,
                    local: below("Library/Application Support"),
                    programs: Some("/Applications".into()),
                    plugins: std::iter::once(PathBuf::from("/Library/Audio/Plug-Ins"))
                        .chain(below("Library/Audio/Plug-Ins"))
                        .collect(),
                    drives: folders(Path::new("/Volumes")),
                    home,
                }
            }
            Os::Linux => {
                let mut drives = folders(Path::new("/mnt"));
                for shared in ["/media", "/run/media"] {
                    // Mounted for everyone, or below a folder of each user's own.
                    for folder in folders(Path::new(shared)) {
                        drives.extend(folders(&folder));
                        drives.push(folder);
                    }
                }
                Self {
                    os: Os::Linux,
                    home: var("HOME"),
                    synced: None,
                    local: None,
                    programs: None,
                    plugins: Vec::new(),
                    drives,
                }
            }
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Found {
    pub(super) samples: Option<PathBuf>,
    /// That folder holds no sample yet.
    pub(super) empty: bool,
    /// The folder Splice's preferences name, when no samples can be read there now.
    pub(super) missing: Option<PathBuf>,
    pub(super) exports: Option<PathBuf>,
    /// In the order of [`APPS`].
    pub(super) apps: [Option<PathBuf>; 2],
    pub(super) instrument: bool,
    pub(super) bridge: bool,
}

/// The folders in `path`, few enough to look through.
fn folders(path: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(path) else { return Vec::new() };
    let mut out: Vec<_> = entries
        .take(256)
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with(['.', '$']))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// Whether a sample lies in `root`, some folders down. Stops at the first, and after 4096 entries.
fn has_audio(root: &Path) -> bool {
    let mut left = 4096_usize;
    let mut pending = vec![(root.to_path_buf(), 0)];
    while let Some((folder, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        for entry in entries.flatten() {
            if left == 0 {
                return false;
            }
            left -= 1;
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_file()
                && suhina_media::info::kind_of(&entry.path()) == Some(suhina_media::info::FileKind::Sample)
            {
                return true;
            }
            if kind.is_dir() && depth < 5 {
                pending.push((entry.path(), depth + 1));
            }
        }
    }
    false
}

/// A migration can leave an empty Samples folder next to a populated sounds folder.
fn layouts(root: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    [root.join("Samples"), root.join("sounds")].into_iter().filter(|p| p.is_dir())
}

fn beside(base: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    [base.join("Splice"), base.join("splice")].into_iter().flat_map(|p| layouts(&p))
}

/// The first of the usual places with samples in it, else the first that is there but empty (true). Later
/// places are read only when the ones before have none: some systems ask the person about each.
fn search(roots: &Roots, configured: Vec<PathBuf>) -> (Option<PathBuf>, bool) {
    let homes = || roots.home.iter().chain(&roots.synced);
    let below = |names: &'static [&'static str]| homes().flat_map(move |h| names.iter().map(move |n| h.join(n)));
    // Splice's own defaults: Documents on Windows, the home folder on macOS.
    let mut usual: Vec<PathBuf> = homes().cloned().chain(below(&["Documents"])).collect();
    if roots.os == Os::Windows {
        usual.rotate_left(homes().count());
    }
    // Live's own Splice browser puts its downloads straight into the User Library.
    let live = below(&["Documents/Ableton/User Library/Samples/Splice", "Music/Ableton/User Library/Samples/Splice"])
        .filter(|p| p.is_dir());
    let drives = roots.drives.iter().flat_map(|drive| {
        // The folder itself, or one inside another, as `D:\Samples\Splice` is.
        beside(drive).chain(folders(drive).into_iter().flat_map(|f| beside(&f)))
    });
    let places = configured
        .into_iter()
        .chain(usual.iter().flat_map(|b| beside(b)))
        .chain(below(&["Music"]).flat_map(|b| beside(&b)))
        .chain(live)
        .chain(drives);
    let mut empty = None;
    for place in places {
        if has_audio(&place) {
            return (Some(place), false);
        }
        empty.get_or_insert(place);
    }
    let any = empty.is_some();
    (empty, any)
}

/// An app bundle of Splice's in `folder`, by what its own description says.
fn bundle(folder: &Path, names: &[&str]) -> Option<PathBuf> {
    use std::io::Read;
    names.iter().map(|name| folder.join(name)).find(|app| {
        let mut bytes = Vec::new();
        let read = std::fs::File::open(app.join("Contents/Info.plist"));
        read.is_ok_and(|file| file.take(65536).read_to_end(&mut bytes).is_ok())
            && bytes.windows(11).any(|w| w == b"com.splice.")
    })
}

fn apps(roots: &Roots) -> [Option<PathBuf>; 2] {
    // The Store package's own launcher is a link without a target `is_file` can follow.
    let file = |root: &Option<PathBuf>, below: &str| {
        let path = root.as_ref()?.join(below);
        path.symlink_metadata().is_ok_and(|m| !m.is_dir()).then_some(path)
    };
    match roots.os {
        Os::Windows => [
            file(&roots.local, "Microsoft/WindowsApps/Splice_xpwcknj9p1bc6/splice.exe"),
            file(&roots.local, "Programs/Splice/Create/Create.exe")
                .or_else(|| file(&roots.programs, "Splice/Create/Create.exe")),
        ],
        Os::Mac => {
            let own = roots.home.as_ref().map(|h| h.join("Applications"));
            let app = |names: &[&str]| roots.programs.iter().chain(&own).find_map(|folder| bundle(folder, names));
            [app(&["Splice.app"]), app(&["Splice Create.app", "Create.app"])]
        }
        // Splice lists Windows and macOS only.
        Os::Linux => [None, None],
    }
}

/// Looks on the disk only. A folder on a sleeping drive can take a while: not for the window's thread.
pub(super) fn find(roots: &Roots) -> Found {
    let configured = roots.local.as_ref().and_then(|local| {
        ["SpliceSettings", "com.splice.Splice"]
            .iter()
            .find_map(|name| configured_root(&local.join(name).join("users/default")))
    });
    let there: Vec<_> = configured.iter().flat_map(|root| layouts(root)).collect();
    let missing = configured.filter(|_| there.is_empty());
    let plugin = |name: &str| {
        let vst3 = roots.plugins.iter().map(|p| p.join("VST3"));
        vst3.flat_map(|p| [p.join("Splice").join(name), p.join(name)]).any(|p| p.exists())
    };
    let synced = roots.synced.iter();
    // One way to write a path, as the Browser keeps it.
    let plain = |path: PathBuf| std::path::absolute(&path).unwrap_or(path);
    let (samples, empty) = search(roots, there);
    Found {
        samples: samples.map(plain),
        empty,
        missing,
        exports: roots
            .home
            .iter()
            .chain(synced)
            .map(|h| h.join("Music/Splice Create Exports"))
            .find(|p| p.is_dir())
            .map(plain),
        apps: apps(roots),
        instrument: plugin("Splice INSTRUMENT.vst3"),
        bridge: plugin("SpliceBridge.vst3") || plugin("Splice Bridge.vst3"),
    }
}

/// Starts looking on a thread of its own; `None` when it could not be started.
pub(super) fn looking(ctx: &egui::Context) -> Option<mpsc::Receiver<Found>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    let started = std::thread::Builder::new().name("splice-find".into()).spawn(move || {
        let _ = tx.send(find(&Roots::system()));
        ctx.request_repaint();
    });
    started.ok().map(|_| rx)
}

/// Starts `app` on its own, with none of this window's pipes or its working folder.
pub(super) fn start(app: &Path) -> std::io::Result<()> {
    use std::process::Stdio;
    let mut command = if Os::HERE == Os::Mac {
        let mut open = suhina_child::command("/usr/bin/open");
        open.arg(app);
        open
    } else {
        suhina_child::command(app)
    };
    if let Some(folder) = app.parent() {
        command.current_dir(folder);
    }
    // Another company's app gets no key of ours.
    command.env_remove("OPENROUTER_API_KEY");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
