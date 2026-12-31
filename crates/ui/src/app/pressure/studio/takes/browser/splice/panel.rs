// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Browser's Splice place: hands the downloaded samples to the ordinary Browser, starts the
//! installed apps, adds the scanned plug-ins and says what is left to install. Everything it knows
//! comes from the disk and the plug-in list. It never talks to Splice.
use super::find::{APPS, Found, looking, start};
use super::*;
use crate::browser::{Place, ResultsMode};
use crate::interaction::drop::{DropTarget, ItemKind};
use crate::interaction::{pick::PickField, status::Status};
use crate::settings::settings_view::PluginRequest;
use suhina_library::{FolderContent, FolderState, FolderStatus};

/// Whether `folder` indexes the samples below `path`.
fn holds(folder: &FolderStatus, path: &Path) -> bool {
    folder.content != FolderContent::Presets && path.starts_with(&folder.path)
}

/// The samples folder to offer: the one chosen before while it can be read, else the one found.
fn library(folders: &[FolderStatus], chosen: Option<&PathBuf>, found: Option<&PathBuf>) -> Option<PathBuf> {
    let ready = chosen.filter(|p| folders.iter().any(|f| holds(f, p) && f.state != FolderState::Missing));
    ready.or(found).or(chosen).cloned()
}

/// Splice's plug-ins among those scanned and switched on.
pub(super) fn plugins<'a>(all: impl Iterator<Item = &'a suhina_plugins::scan::PluginInfo>) -> Vec<BrowserItem> {
    let mut items: Vec<_> = all
        .filter(|p| {
            p.vendor.trim().eq_ignore_ascii_case("splice")
                || p.name.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("splice "))
                || setup::same(&p.name, setup::BRIDGE)
                || setup::same(&p.name, setup::INSTRUMENT)
        })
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

#[derive(Debug, PartialEq)]
enum Request {
    Browse { path: PathBuf, remember: bool },
    Exports(PathBuf),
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
    /// The samples show under the panel: it keeps to its buttons.
    compact: bool,
    /// The folder kept in the settings.
    chosen: Option<PathBuf>,
    /// The Browser's folders when the system's dialog was asked for one.
    picking: Option<Vec<PathBuf>>,
    starting: Option<(&'static str, mpsc::Receiver<std::io::Result<()>>)>,
    request: Option<Request>,
    setup: bool,
    message: String,
    /// How tall its contents were in the last frame.
    height: f32,
}

impl Panel {
    fn open(ctx: &egui::Context) -> Self {
        let finding = looking(ctx);
        let found = finding.is_none().then(Found::default);
        Self { found, finding, ..Self::default() }
    }

    fn folder(&self) -> Option<PathBuf> {
        library(&self.folders, self.chosen.as_ref(), self.found.as_ref()?.samples.as_ref())
    }

    /// The Browser lists the folder, and it cannot be read now.
    fn away(&self, path: &Path) -> bool {
        self.folders.iter().any(|f| f.state == FolderState::Missing && holds(f, path))
    }

    /// No sample is in the folder: what the Browser counted, else what the look on the disk said.
    fn bare(&self, found: &Found, path: &Path) -> bool {
        match self.folders.iter().find(|f| holds(f, path)) {
            Some(f) => f.path == path && f.state == FolderState::Idle && f.files == 0,
            None => found.empty && found.samples.as_deref() == Some(path),
        }
    }

    fn listed(&self, path: &Path) -> bool {
        self.folders.iter().any(|f| holds(f, path))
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

    /// What was found of the samples, in words.
    fn samples(&self, ui: &mut Ui, found: &Found, folder: Option<&PathBuf>) {
        if let Some(missing) = &found.missing {
            ui.small(format!("Splice keeps its samples in {}, which cannot be read now.", missing.display()));
            ui.small("Reconnect its drive or choose the folder.");
        }
        let Some(path) = folder else {
            if found.missing.is_none() {
                ui.small("No downloaded samples found. Download one in Splice, or choose the folder they are in.");
            }
            return;
        };
        if !self.compact {
            let text = path.display().to_string();
            ui.add(egui::Label::new(egui::RichText::new(&text).small()).truncate()).on_hover_text(&text);
        }
        if self.away(path) {
            ui.small("This folder is not available. Reconnect its drive or choose another.");
        } else if self.bare(found, path) {
            ui.small("No samples in this folder yet. Download one in Splice, or choose another folder.");
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        self.poll();
        if !self.compact {
            ui.strong("Splice");
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let Some(found) = &self.found else {
            ui.small("Looking for Splice on this computer…");
            return;
        };
        let folder = self.folder();
        self.samples(ui, found, folder.as_ref());
        let mut request = None;
        let mut launch = None;
        let mut setup = self.setup;
        let press = |ui: &mut Ui, label: &str, help: &str, enabled: bool| {
            // `button_if` lays out a region of its own, which does not wrap.
            let r = if enabled { button(ui, label) } else { button_if(ui, label, false) }.on_hover_text(help);
            show_focus(ui, &r);
            r.clicked()
        };
        ui.horizontal_wrapped(|ui| {
            if let Some(path) = folder.filter(|path| !self.compact && !self.away(path)) {
                let (label, help) = if self.listed(&path) {
                    ("Browse samples", "Search, preview and drag the downloaded samples")
                } else {
                    ("Add samples to Browser", "Lists this folder in the Browser to search, preview and drag from")
                };
                if press(ui, label, help, true) {
                    request = Some(Request::Browse { path, remember: true });
                }
            }
            if press(ui, "Choose folder…", "Use another folder of downloaded samples", true) {
                request = Some(Request::Choose);
            }
            if let Some(path) = &found.exports
                && press(ui, "Create exports", "Lists Music / Splice Create Exports in the Browser", true)
            {
                request = Some(Request::Exports(path.clone()));
            }
            for (name, app) in APPS.into_iter().zip(&found.apps) {
                if let Some(app) = app
                    && press(ui, &format!("Open {name}"), "Starts the installed app", self.starting.is_none())
                {
                    launch = Some((name, app.clone()));
                }
            }
            for item in &self.plugins {
                if press(ui, &format!("Add {}", item.name), "Adds the plug-in on a new track", true) {
                    request = Some(Request::Add(item.clone()));
                }
            }
            let unread = |name: &str| !self.plugins.iter().any(|p| setup::same(&p.name, name));
            if (found.instrument && unread(setup::INSTRUMENT)) || (found.bridge && unread(setup::BRIDGE)) {
                let help = "Reads new plug-ins. If they stay away, check Settings, Plug-ins.";
                if press(ui, "Scan for Splice plug-ins", help, !self.scanning) {
                    request = Some(Request::Scan);
                }
            }
            let r = crate::kit::controls::disclosure(ui, "What to install", setup);
            show_focus(ui, &r);
            if r.clicked() {
                setup = !setup;
            }
        });
        if setup {
            setup::parts(ui, found, &self.plugins);
        }
        self.setup = setup;
        if let Some((name, app)) = launch {
            self.launch(name, app, ui.ctx());
        }
        if request.is_some() {
            self.request = request;
        }
    }
}

impl App {
    /// Draws the Splice panel over the Browser's rows while its place, or its samples, show.
    pub(in crate::app) fn splice_tools(&mut self, ui: &mut Ui, area: egui::Rect, inside: &mut egui::Rect) {
        self.sync_splice(ui.ctx());
        let Some(panel) = &mut self.engineer.studio.library.panel else { return };
        let mut tools = *inside;
        let most = inside.height().max(0.) * if panel.setup { 0.7 } else { 0.5 };
        tools.max.y = tools.min.y + panel.height.clamp(26., most.max(26.));
        ui.scope_builder(egui::UiBuilder::new().max_rect(tools), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(area).intersect(tools));
            let shown = egui::ScrollArea::vertical().id_salt("splice-tools").show(ui, |ui| {
                ui.set_width(ui.available_width());
                panel.draw(ui);
            });
            let height = shown.content_size.y + 4.;
            if (height - panel.height).abs() > 0.5 {
                panel.height = height;
                ui.ctx().request_repaint();
            }
        });
        inside.min.y = tools.bottom();
    }

    /// Splice's scanned plug-ins, for the setup guide.
    pub(in crate::app::pressure) fn splice_plugins(&mut self) -> Vec<BrowserItem> {
        plugins(self.projects.plugin_env().catalog.plugins())
    }

    /// Tells an open panel what the Browser and the plug-in list hold, and does what it asked for in
    /// the frame before.
    fn sync_splice(&mut self, ctx: &egui::Context) {
        let place = self.browser.studio_source() == Some("splice");
        let samples =
            matches!(&self.browser.place, Some(Place::Folder(f)) if self.browser.studio.splice.as_ref() == Some(f));
        if !self.engineer.studio_enabled || !(place || samples) {
            self.engineer.studio.library.panel = None;
            return;
        }
        if place && self.browser.studio.action.take().is_some_and(|(action, _)| action == "refresh") {
            self.engineer.studio.library.panel = None;
        }
        let listed = self.splice_plugins();
        let panel = self.engineer.studio.library.panel.get_or_insert_with(|| Panel::open(ctx));
        panel.poll();
        panel.folders = self.projects.file_library_mut().folders();
        panel.plugins = listed;
        panel.scanning = self.scan.is_some();
        panel.compact = samples;
        panel.chosen = Some(PathBuf::from(&self.settings.splice_folder)).filter(|p| p.is_absolute());
        // The desktop shows the dialog as it takes the request: by now it was answered or closed.
        if self.pick_request.is_none()
            && let Some(before) = panel.picking.take()
        {
            self.browser.new_folder_content = FolderContent::All;
            if let Some(new) = panel.folders.iter().find(|f| !before.contains(&f.path)) {
                panel.request = Some(Request::Browse { path: new.path.clone(), remember: true });
            }
        }
        // Once the Browser lists the samples, its Splice place is that folder.
        if place
            && panel.request.is_none()
            && panel.picking.is_none()
            && let Some(folder) = panel.folder().filter(|f| panel.listed(f))
        {
            // A disconnected drive can return. Opening an indexed fallback must not
            // replace the folder the person chose.
            panel.request = Some(Request::Browse { path: folder, remember: panel.chosen.is_none() });
        }
        if place {
            let text = match (&panel.found, panel.folder()) {
                (None, _) => "Looking for Splice…",
                (_, Some(_)) => "Add the samples to see them here",
                _ => "No samples yet",
            };
            if self.browser.studio.message != text {
                self.browser.studio.message = text.into();
            }
        }
        match panel.request.take() {
            None => {}
            Some(Request::Browse { path, remember }) => match self.browse_splice_folder(path.clone()) {
                Ok(()) => {
                    self.browser.studio.splice = Some(path.clone());
                    let text = path.display().to_string();
                    if remember && self.settings.splice_folder != text {
                        self.settings.splice_folder = text;
                        self.settings_changed = true;
                    }
                    if let Some(panel) = &mut self.engineer.studio.library.panel {
                        panel.compact = true;
                        panel.message.clear();
                    }
                }
                Err(error) => self.splice_message(error),
            },
            Some(Request::Exports(path)) => match self.browse_splice_folder(path) {
                Ok(()) => self.engineer.studio.library.panel = None,
                Err(error) => self.splice_message(error),
            },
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

    fn splice_message(&mut self, text: String) {
        if let Some(panel) = &mut self.engineer.studio.library.panel {
            panel.message = text;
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
        let browser = &mut self.browser;
        browser.place = Some(Place::Folder(folder));
        browser.mode = ResultsMode::List;
        browser.category = suhina_session::Category::All;
        // Puts back what the Browser searched for before Splice, which is not this folder's.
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
pub(super) mod tests;
