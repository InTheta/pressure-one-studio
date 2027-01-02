// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! The first run: hear and change music first, then the optional stem model, then connections.
//! Every page has one main action, and the guide can be left and opened again at any point.
use super::*;
use crate::app::App;
mod more;
mod pairing;
mod router;
mod service;
mod stems;
mod tour;

pub(super) const EDIT: &str = "List the tracks in this song and suggest one mix change. Do not edit anything.";

#[cfg(target_os = "macos")]
const CODEX: &str = "https://openai.com/codex/";
#[cfg(not(target_os = "macos"))]
const CODEX: &str = "https://developers.openai.com/codex/cli";
const CLAUDE: &str = "https://code.claude.com/docs/en/setup";
const OPENROUTER: &str = "https://openrouter.ai/settings/keys";
const T3: &str = "https://t3.codes/download";
const SUNO: &str = "https://suno.com/mcp";
/// The worker asks Codex for a server of this name.
const SUNO_ADD: &str = "codex mcp add suno --url https://api.suno.com/mcp";
const CLOUD_STUDIO: &str = "https://mobile.pressureone.app/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub(in crate::app) enum Page {
    #[default]
    Music,
    Stems,
    Connections,
    /// The OpenRouter key, below Connections as the two after it.
    Key,
    Splice,
    More,
}

/// The guide's steps, in order. The other pages belong to the last one.
const STEPS: [(Page, &str); 3] =
    [(Page::Music, "Music"), (Page::Stems, "Stem splitting"), (Page::Connections, "Connections")];

impl Page {
    fn step(self) -> usize {
        STEPS.iter().position(|(page, _)| *page == self).unwrap_or(STEPS.len() - 1)
    }
}

#[derive(Default)]
pub(super) struct Guide {
    open: bool,
    page: Page,
    /// The page drawn last: one that is entered again reads what it shows again.
    drawn: Option<Page>,
    line: service::Line,
    services: service::Services,
    router: router::Router,
    pairing: pairing::Pairing,
    splice: super::super::studio::Checklist,
    stems: stems::Stems,
    main: Main,
    tour: tour::Tour,
    section: Option<&'static str>,
    /// What was copied last.
    copied: Option<&'static str>,
    /// Open external MCP was pressed.
    external: bool,
}

fn click(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    // `button_if` lays out a region of its own, which does not wrap in a row.
    let response = if enabled { button(ui, label) } else { button_if(ui, label, false) };
    show_focus(ui, &response);
    response.clicked()
}

/// A page's one main action, across the page.
fn primary(ui: &mut Ui, label: &str) -> bool {
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), 30.));
    let id = ui.scope_id().with(("guide-main", label));
    let response = crate::kit::widgets::button_with_id(ui, ui.painter(), rect, id, label, label, true);
    show_focus(ui, &response);
    response.clicked()
}

/// A page's one main action, drawn under what scrolls so that it is in sight in the smallest window.
/// The page names it as it is drawn and hears of a press in the next frame.
#[derive(Default)]
struct Main {
    label: Option<&'static str>,
    /// What it does, right above it.
    note: Option<&'static str>,
    pressed: Option<&'static str>,
}

impl Main {
    fn ask(&mut self, label: &'static str) -> bool {
        self.label = Some(label);
        self.pressed.take_if(|pressed| *pressed == label).is_some()
    }

    fn draw(&mut self, ui: &mut Ui) {
        if let Some(note) = self.note {
            ui.small(note);
        }
        if let Some(label) = self.label
            && primary(ui, label)
        {
            self.pressed = Some(label);
            ui.ctx().request_repaint();
        }
    }
}

/// The main action among others in a row, as wide as its words.
fn primary_word(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    if !enabled {
        return click(ui, label, false);
    }
    let font = crate::kit::theme::ui_font(crate::kit::theme::TEXT_SMALL);
    let width = crate::kit::widgets::text_width(ui, label, font) + 28.;
    let (_, rect) = ui.allocate_space(egui::vec2(width, crate::kit::controls::HEIGHT));
    let id = ui.scope_id().with(("guide-main", label));
    let response = crate::kit::widgets::button_with_id(ui, ui.painter(), rect, id, label, label, true);
    show_focus(ui, &response);
    response.clicked()
}

/// A button that opens an official page, and only when it is pressed.
fn link(ui: &mut Ui, label: &str, url: &str) {
    let response = button(ui, label).on_hover_text(url);
    show_focus(ui, &response);
    if response.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

/// What the guide's window asks of the app once it is drawn.
enum Go {
    Demo,
    Song,
    Splice,
    SunoSongs,
    Split,
    Models,
    /// The agents' page: the in-app prompt for a provider, or the external one.
    Prompt(&'static str),
    External,
    Leave,
}

impl Engineer {
    pub(in crate::app) fn guide_open(&self) -> bool {
        self.studio_enabled && self.workspace.guide.open
    }
}

impl Workspace {
    pub(in crate::app::pressure) fn setup_agent(&mut self, name: &str) {
        self.guide.show(if name == "OpenRouter" { Page::Key } else { Page::Connections });
    }
}

impl Guide {
    pub(super) fn launcher(&mut self, ui: &mut Ui) {
        if click(ui, "Setup guide", true) {
            self.show(Page::Music);
        }
    }

    fn show(&mut self, page: Page) {
        self.open = true;
        self.page = page;
    }

    /// The first page: two ways to begin. Neither needs an account.
    fn music(&mut self, ui: &mut Ui, loading: bool, error: Option<&str>) -> Option<Go> {
        let mut go = None;
        ui.label("What would you like to do first? You need no account for either.");
        ui.add_space(4.);
        if loading {
            ui.label("Making Night Signal on this computer…");
            return None;
        }
        if let Some(error) = error {
            ui.label(error);
        }
        if self.main.ask("Play the demo song") {
            go = Some(Go::Demo);
        }
        self.main.note = Some("The demo song has six tracks, made on this computer. You can change it with one click.");
        if click(ui, "Start my own song", true) {
            go = Some(Go::Song);
        }
        ui.small("Add a starter beat or your own audio files.");
        go
    }

    fn body(&mut self, ui: &mut Ui, facts: &Facts) -> Option<Go> {
        match self.page {
            Page::Music => self.music(ui, facts.loading, facts.error.as_deref()),
            Page::Stems => match self.stems.page(ui, &mut self.main)? {
                stems::Next::Connections => {
                    self.page = Page::Connections;
                    None
                }
                stems::Next::Split => Some(Go::Split),
                stems::Next::Models => Some(Go::Models),
            },
            Page::Connections => {
                use service::Want;
                let want = self.connections(ui, facts.splice);
                ui.separator();
                if click(ui, "More ways to connect…", true) {
                    self.page = Page::More;
                }
                match want? {
                    Want::Prompt(name) => Some(Go::Prompt(name)),
                    Want::SunoSongs => Some(Go::SunoSongs),
                    Want::Splice if facts.splice => Some(Go::Splice),
                    want => {
                        self.section = Some(more::SUNO_SECTION);
                        self.page = match want {
                            Want::Key => Page::Key,
                            Want::Splice => Page::Splice,
                            _ => Page::More,
                        };
                        None
                    }
                }
            }
            Page::Key => {
                let saved = self.services.state("OpenRouter") == service::State::Ready;
                if let Some(ask) = self.router.show(ui, self.line.asked(), saved) {
                    let ctx = ui.ctx().clone();
                    self.line.send(ask, self.services.engine(), &ctx);
                }
                None
            }
            Page::Splice => {
                self.splice.draw(ui, &facts.plugins);
                let mut go = None;
                ui.horizontal_wrapped(|ui| {
                    if click(ui, "Open Splice in Browser", true) {
                        go = Some(Go::Splice);
                    }
                    if click(ui, "Check Splice again", true) {
                        self.splice.again();
                    }
                });
                go
            }
            Page::More => {
                self.more(ui, facts.access, facts.accounts);
                std::mem::take(&mut self.external).then_some(Go::External)
            }
        }
    }

    /// The steps as a row: where one is, and a way to the others.
    fn steps(&mut self, ui: &mut Ui) {
        let at = self.page.step();
        ui.horizontal_wrapped(|ui| {
            for (i, (page, title)) in STEPS.into_iter().enumerate() {
                let words = format!("{} {title}", i + 1);
                let name = format!("Step {} of {}: {title}", i + 1, STEPS.len());
                let response = choice_word(ui, &words, &name, i == at);
                show_focus(ui, &response);
                if response.clicked() {
                    self.page = page;
                }
            }
        });
        meter(ui, (at + 1) as f32 / STEPS.len() as f32);
    }

    /// Back, on, and out. The page's main action is its own.
    fn footer(&mut self, ui: &mut Ui) -> bool {
        let mut leave = false;
        ui.horizontal_wrapped(|ui| {
            let back = match self.page {
                Page::Music => None,
                Page::Stems => Some(Page::Music),
                Page::Connections => Some(Page::Stems),
                _ => Some(Page::Connections),
            };
            if let Some(page) = back
                && click(ui, "Back", true)
            {
                if self.page == Page::Key {
                    self.router.clear(ui.ctx());
                }
                self.page = page;
            }
            match self.page {
                Page::Music => {
                    if click(ui, "Set up extras", true) {
                        self.page = Page::Stems;
                    }
                }
                Page::Stems => {
                    if click(ui, "Skip", true) {
                        self.page = Page::Connections;
                    }
                }
                _ => {}
            }
            leave = click(ui, if self.page.step() == STEPS.len() - 1 { "Done" } else { "Close guide" }, true);
        });
        leave
    }

    /// Takes the worker's answer. True when the stored OpenRouter key changed.
    fn poll(&mut self, ctx: &Context) -> bool {
        let Some((ask, value)) = self.line.poll(ctx) else { return false };
        let changed = self.router.receive(&ask, value.clone());
        self.services.receive(&ask, value);
        // What a sign-in or a key changed is read again from its source.
        let again = changed
            || (matches!(ask, service::Ask::SignIn(_) | service::Ask::Install(_) | service::Ask::Register(_))
                && self.services.engine());
        if again {
            self.line.send(service::Ask::Check, self.services.engine(), ctx);
        }
        changed
    }

    /// Closed: the next opening starts afresh. A download, a split and the steps go on.
    fn reset(&mut self, ctx: &Context) {
        self.open = false;
        self.drawn = None;
        self.page = Page::Music;
        self.main = Main::default();
        self.section = None;
        self.copied = None;
        self.router.clear(ctx);
        self.services.forget();
        self.splice.again();
    }
}

/// What the pages read from the app.
struct Facts {
    loading: bool,
    error: Option<String>,
    access: bool,
    accounts: bool,
    /// A folder of Splice samples is in the Browser.
    splice: bool,
    plugins: Vec<BrowserItem>,
}

impl App {
    pub(in crate::app) fn open_router_settings(&mut self) {
        if self.studio_enabled() {
            self.engineer.workspace.setup_agent("OpenRouter");
        }
    }

    fn open_guide(&mut self, page: Page) -> bool {
        let open = self.studio_enabled() && !self.dialog_holds_actions();
        if open {
            self.engineer.workspace.guide.show(page);
        }
        open
    }

    /// The guide's connections, from the menu or the account window.
    pub(in crate::app) fn open_connections(&mut self) {
        self.open_guide(Page::Connections);
    }

    /// The steps that connect Suno for the first time, from the Browser.
    pub(in crate::app) fn open_suno_steps(&mut self) {
        if self.open_guide(Page::More) {
            self.engineer.workspace.guide.section = Some(more::SUNO_SECTION);
        }
    }

    /// The guide from its beginning, from the start panel.
    pub(in crate::app) fn open_setup_guide(&mut self) {
        self.open_guide(Page::Music);
    }

    /// Help › Open Night Signal demo.
    pub(in crate::app) fn open_night_signal(&mut self) {
        if self.studio_enabled() && !self.engineer.demo.busy() {
            self.start_demo_tour();
        }
    }

    /// Stem splitting from the start panel: the guide's step, or the models' own window without one.
    pub(in crate::app) fn open_stem_setup(&mut self) {
        if !self.open_guide(Page::Stems) {
            self.open_separation(None);
        }
    }

    /// Whether to ask what to do first: until the guide was used or put away once.
    pub(in crate::app) fn first_run(&self) -> bool {
        self.studio_enabled() && !self.settings.studio_guide_seen
    }

    /// The first choice, from the start panel or the guide.
    pub(in crate::app) fn first_choice(&mut self, demo: bool) {
        self.guide_seen();
        if demo {
            self.start_demo_tour();
        } else {
            self.start_song_tour();
        }
    }

    fn guide_seen(&mut self) {
        if !self.settings.studio_guide_seen {
            self.settings.studio_guide_seen = true;
            self.settings_changed = true;
        }
    }

    /// The guide while no project is open. The start panel holds its invitation.
    pub(in crate::app) fn start_guide(&mut self, ui: &mut Ui) {
        self.setup_guide(ui);
    }

    fn show_audio_settings(&mut self) {
        self.page.search.clear();
        self.page.page = crate::settings::settings_view::Page::Audio;
        self.settings_open = true;
    }

    pub(super) fn setup_guide(&mut self, ui: &mut Ui) {
        if !self.studio_enabled() {
            return;
        }
        let ctx = ui.ctx().clone();
        // Work under way goes on behind a dialog too.
        if self.engineer.workspace.guide.poll(&ctx) {
            self.engineer.status = None;
            self.engineer.checking = None;
            let saved = self.engineer.workspace.guide.router.saved_now();
            self.engineer.studio.router_key(saved);
        }
        self.poll_stems(&ctx);
        self.poll_tour(&ctx);
        if self.dialog_holds_actions() {
            return;
        }
        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("pressure-open-router-settings"))).unwrap_or(false) {
            self.open_router_settings();
        }
        let project = self.session().is_some();
        let arrangement = self.engineer.workspace.view == View::Arrangement;
        let mut go = None;
        if self.first_run() && !self.engineer.workspace.guide.open && arrangement && project {
            egui::Panel::top("studio-setup-invite").min_size(34.).show(ui, |ui| {
                crate::kit::keys::bar(ui.ctx(), ui.max_rect());
                ui.horizontal_wrapped(|ui| {
                    if primary_word(ui, "Play the demo song", true) {
                        go = Some(Go::Demo);
                    }
                    if click(ui, "Start my own song", true) {
                        go = Some(Go::Song);
                    }
                    if click(ui, "Not now", true) {
                        go = Some(Go::Leave);
                    }
                    if ui.available_width() > 270. {
                        ui.small("No account needed. Setup guide stays above.");
                    }
                });
            });
        }
        if self.engineer.workspace.guide.open {
            go = self.guide_window(&ctx).or(go);
        } else {
            self.stem_strip(ui);
            self.tour_strip(ui);
        }
        if let Some(go) = go {
            self.leave_guide(go, &ctx);
        }
    }

    fn guide_window(&mut self, ctx: &Context) -> Option<Go> {
        let page = self.engineer.workspace.guide.page;
        let facts = Facts {
            loading: self.engineer.demo.busy() || self.engineer.demo.requested,
            error: self.engineer.demo.error.clone(),
            access: self.settings.agents,
            accounts: crate::app::account::enabled(),
            splice: page == Page::Connections && self.splice_listed(),
            plugins: if page == Page::Splice { self.splice_plugins() } else { Vec::new() },
        };
        let guide = &mut self.engineer.workspace.guide;
        if guide.drawn.replace(page) != Some(page) && page == Page::Stems {
            guide.stems.recheck();
        }
        let room = ctx.content_rect();
        let width = (room.width() - 48.).clamp(150., 440.);
        // At the right, under the bars: the menus and the track names stay in sight.
        let tall = (room.height() - 222.).clamp(52., 340.) + 222.;
        let top = (room.height() - tall).clamp(0., 96.);
        let corner = egui::pos2((room.right() - width - 32.).max(room.left()), room.top() + top);
        let (mut open, mut go) = (true, None);
        egui::Window::new("Pressure One setup")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(corner)
            .default_width(width)
            .show(ctx, |ui| {
                crate::kit::keys::window(ui, true);
                ui.set_width(width);
                guide.steps(ui);
                let had_main = guide.main.label.take().is_some();
                // Two lines in the narrowest window.
                let note = if guide.main.note.take().is_some() { 40. } else { 0. };
                egui::ScrollArea::vertical()
                    .id_salt(("setup-page", guide.page))
                    // The buttons below stay where they are while a check fills in.
                    .auto_shrink([false, false])
                    .max_height((room.height() - if had_main { 222. } else { 185. }).clamp(52., 340.) - note)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 7.;
                        go = guide.body(ui, &facts);
                        crate::kit::keys::reveal(ui);
                    });
                guide.main.draw(ui);
                ui.separator();
                if guide.footer(ui) {
                    go = Some(Go::Leave);
                }
            });
        let escape =
            !ctx.text_edit_focused() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if !open || escape { Some(Go::Leave) } else { go }
    }

    fn leave_guide(&mut self, go: Go, ctx: &Context) {
        self.engineer.workspace.guide.reset(ctx);
        self.guide_seen();
        let browse = matches!(go, Go::Splice | Go::SunoSongs);
        // These need a project to show in.
        if (browse || matches!(go, Go::Prompt(_) | Go::External)) && self.session().is_none() {
            self.new_request = Some(crate::app::NewProject::Blank { returns: self.settings.view.new_returns });
        }
        match go {
            Go::Demo => self.first_choice(true),
            Go::Song => self.first_choice(false),
            Go::Splice | Go::SunoSongs => {
                let place = if matches!(go, Go::Splice) { "splice" } else { "suno" };
                self.engineer.workspace.view = View::Arrangement;
                self.set_browser_open(true);
                self.browser.place = Some(crate::browser::Place::Studio(place));
            }
            Go::Split => self.split_demo(ctx),
            Go::Models => self.open_separation(None),
            Go::Prompt(name) => {
                if let Some(at) = PROVIDERS.iter().position(|n| *n == name) {
                    self.engineer.provider = at;
                }
                if self.engineer.workspace.goal.trim().is_empty() {
                    self.engineer.workspace.goal = EDIT.into();
                }
                self.show_agents(false, ctx);
            }
            Go::External => self.show_agents(true, ctx),
            Go::Leave => {}
        }
        ctx.request_repaint();
    }

    fn show_agents(&mut self, external: bool, ctx: &Context) {
        self.engineer.workspace.switch_mode(external, false);
        self.engineer.open_workspace(ctx, View::Agents);
    }

    /// Whether the Browser lists a folder of Splice samples already.
    fn splice_listed(&mut self) -> bool {
        let chosen = std::path::PathBuf::from(&self.settings.splice_folder);
        chosen.is_absolute()
            && self
                .projects
                .file_library_mut()
                .folders()
                .iter()
                .any(|f| chosen.starts_with(&f.path) && f.state != suhina_library::FolderState::Missing)
    }
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
