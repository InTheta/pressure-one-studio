// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Splice panel among the Browser's Collections: hands the downloaded samples to the ordinary
//! Browser, starts the installed apps and adds the scanned plug-ins. Everything it knows comes
//! from the disk and the plug-in list. It never talks to Splice.
use super::*;
use crate::browser::{Place, ResultsMode};
use crate::interaction::drop::{DropTarget, ItemKind};
use crate::interaction::{pick::PickField, status::Status};
use crate::settings::settings_view::PluginRequest;
use suhina_library::{FolderContent, FolderState, FolderStatus};

const HELP: &str = "https://support.splice.com/en/collections/19758840-splice-apps-and-plugins";
const APPS: [&str; 2] = ["Splice", "Splice Create"];

/// The system folders discovery starts from.
struct Roots {
    home: Option<PathBuf>,
    local: Option<PathBuf>,
    common: Option<PathBuf>,
}

impl Roots {
    fn system() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| local_path(p));
        let windows = |name: &str| var(name).filter(|_| cfg!(windows));
        Self {
            home: var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }),
            local: windows("LOCALAPPDATA"),
            common: windows("CommonProgramFiles"),
        }
    }
}

#[derive(Default, Debug)]
struct Found {
    samples: Option<PathBuf>,
    /// The folder Splice's preferences name, when no samples can be read there now.
    missing: Option<PathBuf>,
    exports: Option<PathBuf>,
    /// In the order of [`APPS`].
    apps: [Option<PathBuf>; 2],
    instrument: bool,
}

/// Looks on the disk only. A folder on a sleeping drive can take a while: not for the window's thread.
fn find(roots: &Roots) -> Found {
    let configured = roots.local.as_ref().and_then(|l| configured_root(&l.join("SpliceSettings/users/default")));
    let samples_there = configured.as_deref().and_then(samples);
    let missing = configured.filter(|_| samples_there.is_none());
    let home = roots.home.as_deref();
    // The Store package's own launcher is a link without a target `is_file` can follow.
    let app = |below: &str| {
        let path = roots.local.as_ref()?.join(below);
        path.symlink_metadata().is_ok_and(|m| !m.is_dir()).then_some(path)
    };
    Found {
        samples: samples_there.or_else(|| home.and_then(splice_dir)),
        missing,
        exports: home.map(|h| h.join("Music/Splice Create Exports")).filter(|p| p.is_dir()),
        apps: [app("Microsoft/WindowsApps/Splice_xpwcknj9p1bc6/splice.exe"), app("Programs/Splice/Create/Create.exe")],
        instrument: roots.common.as_deref().is_some_and(instrument_present),
    }
}

/// Whether `folder` indexes the samples below `path`.
fn holds(folder: &FolderStatus, path: &Path) -> bool {
    folder.content != FolderContent::Presets && path.starts_with(&folder.path)
}

/// The samples folder to offer: the one picked here, else the one found, else a Browser folder
/// that is named Splice or lies in one (picked in an earlier session).
fn library(folders: &[FolderStatus], picked: Option<&PathBuf>, found: Option<&PathBuf>) -> Option<PathBuf> {
    picked.or(found).cloned().or_else(|| {
        let named = |p: &Path| p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("splice"));
        folders.iter().find(|f| named(&f.path) && holds(f, &f.path)).map(|f| f.path.clone())
    })
}

/// Splice's plug-ins among those scanned and switched on.
fn plugins<'a>(all: impl Iterator<Item = &'a suhina_plugins::scan::PluginInfo>) -> Vec<BrowserItem> {
    let mut items: Vec<_> = all
        .filter(|p| p.vendor.trim().eq_ignore_ascii_case("splice") || p.name.to_lowercase().starts_with("splice "))
        .map(|p| BrowserItem {
            key: format!("plugin:{}", p.spec()),
            name: p.name.clone(),
            kind: if suhina_session::is_instrument(p) { ItemKind::Instrument } else { ItemKind::Effect },
            plugin: true,
        })
        .collect();
    items.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.key.cmp(&b.key)));
    items
}

/// Starts `app` on its own, with none of this window's pipes or its working folder.
fn start(app: &Path) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(app);
    if let Some(folder) = app.parent() {
        command.current_dir(folder);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

#[derive(Debug, PartialEq)]
enum Request {
    Browse(PathBuf),
    Choose,
    Add(BrowserItem),
    Scan,
}

#[derive(Default)]
pub(in crate::app::pressure::studio::takes::browser) struct Panel {
    found: Option<Found>,
    finding: Option<mpsc::Receiver<Found>>,
    folders: Vec<FolderStatus>,
    plugins: Vec<BrowserItem>,
    scanning: bool,
    /// The Browser's folders when the system's dialog was asked for one.
    picking: Option<Vec<PathBuf>>,
    picked: Option<PathBuf>,
    starting: Option<(&'static str, mpsc::Receiver<std::io::Result<()>>)>,
    request: Option<Request>,
    message: String,
}

impl Panel {
    pub(in crate::app::pressure::studio::takes::browser) fn open(ctx: &egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new().name("splice-find".into()).spawn(move || {
            let _ = tx.send(find(&Roots::system()));
            ctx.request_repaint();
        });
        match started {
            Ok(_) => Self { finding: Some(rx), ..Self::default() },
            Err(_) => Self { found: Some(Found::default()), ..Self::default() },
        }
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.finding {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                answer => {
                    self.finding = None;
                    self.found = Some(answer.unwrap_or_default());
                }
            }
        }
        if let Some((name, rx)) = &self.starting {
            let result = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Ok(())) => format!("Started {name}"),
                Ok(Err(e)) => format!("Could not start {name}: {e}"),
                Err(_) => format!("Could not start {name}"),
            };
            self.message = result;
            self.starting = None;
        }
    }

    fn launch(&mut self, name: &'static str, app: PathBuf, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new().name("splice-start".into()).spawn(move || {
            let _ = tx.send(start(&app));
            ctx.request_repaint();
        });
        self.message = if started.is_ok() { format!("Starting {name}…") } else { format!("Could not start {name}") };
        self.starting = started.is_ok().then_some((name, rx));
    }

    /// Draws the panel; `true` when it was closed.
    fn draw(&mut self, ui: &mut Ui) -> bool {
        self.poll();
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Splice");
            let back = button(ui, "Back to collections");
            show_focus(ui, &back);
            close = back.clicked();
        });
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let Some(found) = &self.found else {
            ui.small("Looking for Splice on this computer…");
            return close;
        };
        if let Some(missing) = &found.missing {
            let text = format!("Splice keeps its samples in {}, which has none to read now.", missing.display());
            ui.small(text);
            ui.small("Reconnect its drive or choose the folder.");
        }
        let folder = library(&self.folders, self.picked.as_ref(), found.samples.as_ref());
        match &folder {
            Some(path) => {
                let text = path.display().to_string();
                ui.add(egui::Label::new(egui::RichText::new(&text).small()).truncate()).on_hover_text(&text);
                if self.folders.iter().any(|f| f.state == FolderState::Missing && holds(f, path)) {
                    ui.small("This folder is not available. Reconnect its drive or choose another.");
                }
            }
            None if found.missing.is_none() => {
                ui.small("No downloaded samples found. Download one in Splice, or choose its folder.");
            }
            None => {}
        }
        let listed = |path: &Path| self.folders.iter().any(|f| holds(f, path));
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(path) = &folder {
                let (label, help) = if listed(path) {
                    ("Browse samples", "Search, preview and drag the downloaded samples in the Browser")
                } else {
                    ("Add samples to Browser", "Lists this folder in the Browser to search, preview and drag from")
                };
                let r = button(ui, label).on_hover_text(help);
                show_focus(ui, &r);
                if r.clicked() {
                    request = Some(Request::Browse(path.clone()));
                }
            }
            if let Some(path) = &found.exports {
                let r =
                    button(ui, "Create exports").on_hover_text("Lists Music / Splice Create Exports in the Browser");
                show_focus(ui, &r);
                if r.clicked() {
                    request = Some(Request::Browse(path.clone()));
                }
            }
            let r = button(ui, "Choose folder…").on_hover_text("Adds another folder of samples to the Browser");
            show_focus(ui, &r);
            if r.clicked() {
                request = Some(Request::Choose);
            }
        });
        let mut launch = None;
        ui.horizontal_wrapped(|ui| {
            for (name, app) in APPS.into_iter().zip(&found.apps) {
                let Some(app) = app else { continue };
                let r = button_if(ui, &format!("Open {name}"), self.starting.is_none());
                show_focus(ui, &r);
                if r.clicked() {
                    launch = Some((name, app.clone()));
                }
            }
            let r = button(ui, "Splice help")
                .on_hover_text("Opens Splice's page on its apps and plug-ins in your web browser");
            show_focus(ui, &r);
            if r.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(HELP));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for item in &self.plugins {
                let r = button(ui, &format!("Add {}", item.name)).on_hover_text("Adds the plug-in on a new track");
                show_focus(ui, &r);
                if r.clicked() {
                    request = Some(Request::Add(item.clone()));
                }
            }
            if found.instrument && !self.plugins.iter().any(|p| p.name.eq_ignore_ascii_case("Splice INSTRUMENT")) {
                let r = button_if(ui, "Scan for INSTRUMENT", !self.scanning)
                    .on_hover_text("Reads new plug-ins. If it stays away, check Settings, Plug-ins.")
                    .on_disabled_hover_text("A plug-in scan is running");
                show_focus(ui, &r);
                if r.clicked() {
                    request = Some(Request::Scan);
                }
            }
        });
        ui.small("Search the catalog and download in Splice. Downloads show up here.");
        if let Some((name, app)) = launch {
            self.launch(name, app, ui.ctx());
        }
        if request.is_some() {
            self.request = request;
        }
        close
    }
}

impl Studio {
    pub(in crate::app) fn splice_open(&self) -> bool {
        self.library.panel.is_some()
    }

    pub(in crate::app::pressure::studio::takes::browser) fn splice_panel(&mut self, ui: &mut Ui) {
        if self.library.panel.as_mut().is_some_and(|panel| panel.draw(ui)) {
            self.library.panel = None;
        }
    }
}

impl App {
    /// Tells an open Splice panel what the Browser and the plug-in list hold, and does what it asked
    /// for in the frame before.
    pub(in crate::app) fn sync_splice(&mut self) {
        let Some(panel) = &mut self.engineer.studio.library.panel else { return };
        panel.folders = self.projects.file_library_mut().folders();
        panel.plugins = plugins(self.projects.plugin_env().catalog.plugins());
        panel.scanning = self.scan.is_some();
        // The desktop shows the dialog as it takes the request: by now it was answered or closed.
        if self.pick_request.is_none()
            && let Some(before) = panel.picking.take()
        {
            self.browser.new_folder_content = FolderContent::All;
            if let Some(new) = panel.folders.iter().find(|f| !before.contains(&f.path)) {
                panel.picked = Some(new.path.clone());
                panel.request = Some(Request::Browse(new.path.clone()));
            }
        }
        match panel.request.take() {
            None => {}
            Some(Request::Browse(path)) => {
                if let Err(error) = self.browse_splice_folder(path)
                    && let Some(panel) = &mut self.engineer.studio.library.panel
                {
                    panel.message = error;
                }
            }
            Some(Request::Choose) => {
                panel.picking = Some(panel.folders.iter().map(|f| f.path.clone()).collect());
                self.browser.new_folder_content = FolderContent::Samples;
                self.ask_pick(PickField::BrowserFolder);
            }
            // A new track, so nothing that plays now is replaced.
            Some(Request::Add(item)) => {
                self.drop_items(&[item], DropTarget::NewTracks { beat: None, scene: None }, false);
            }
            Some(Request::Scan) => self.plugin_request(PluginRequest::Scan { all: false }),
        }
    }

    /// Shows `folder` as the Browser's place, listing it there first when no folder holds it.
    fn browse_splice_folder(&mut self, folder: PathBuf) -> Result<(), String> {
        if !self.projects.file_library_mut().folders().iter().any(|f| holds(f, &folder)) {
            let params = json!({"folder": folder.display().to_string(), "content": FolderContent::Samples.name()});
            self.projects.execute("library.addFolder", &params).map_err(|e| e.message().to_owned())?;
            self.browser.relist();
            self.status = Status::Done(format!("Added {} to the browser", folder.display()));
        }
        self.engineer.studio.library.panel = None;
        let browser = &mut self.browser;
        browser.place = Some(Place::Folder(folder));
        browser.mode = ResultsMode::List;
        browser.category = suhina_session::Category::All;
        // Puts back what the Browser searched for before Collections, which is not this folder's.
        browser.switch_source();
        browser.search.clear();
        browser.tag_filter.clear();
        browser.select(Vec::new());
        browser.scroll = 0.;
        browser.focus_search = true;
        Ok(())
    }
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
