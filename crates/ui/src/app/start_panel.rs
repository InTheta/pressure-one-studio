// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The start panel: what the window shows right of the browser while no project is open (at
//! start, as Settings › Projects and backups › Startup project › Panel says, and after the last project closes). A
//! new project, one from a template, or a recent project, found by name and listed with when it
//! was last saved; the user's cloud projects beside them, once they asked to see those; the audio
//! output at a glance; the version. Files dropped on it open as they do anywhere on the window.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use egui::{Align2, Color32, Pos2, Rect, Sense, Ui, Vec2};

use crate::app::project_dialog::{BUTTON, LINE, Lists, heading, kind, recent_name, row, row_with_icon, scrolled, stem};
use crate::kit::controls;
use crate::kit::element::{
    EDITOR_TAB, NOTICE_BAR, PROGRESS, PROGRESS_FILL, caption_ink, error_ink, hint_ink, name_ink, row_line,
};
use crate::kit::theme::{self, PAD};
use crate::kit::widgets::{self, button};

/// How wide the panel's content grows; the rest of the area stays empty around it.
const MAX_WIDTH: f32 = 820.0;
/// Below this width the audio card goes under the list instead of beside it.
const TWO_COLUMNS: f32 = 560.0;
const AUDIO_WIDTH: f32 = 240.0;
const ACTION: Vec2 = Vec2::new(132.0, 24.0);
const NOTICE_BUTTON: Vec2 = Vec2::new(150.0, 18.0);
/// The first-start card's buttons: side by side where both get their least width, else stacked.
const WELCOME_BUTTON: std::ops::RangeInclusive<f32> = 160.0..=230.0;
const WELCOME_HEIGHT: f32 = 28.0;
/// The two ways to begin.
const HEAR: &str = "Play the demo song";
const OWN: &str = "Start my own song";

/// Which list the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Recent,
    Templates,
    Cloud,
}

/// Where the sign-in stands, as far as this computer knows without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountState {
    Offline,
    /// Signed in when last checked; not checked since the app started.
    Saved,
    /// The saved sign-in could not be checked.
    Unverified,
    SignedIn,
}

impl AccountState {
    pub fn text(self) -> &'static str {
        match self {
            Self::Offline => "Sign in",
            Self::Saved => "Saved sign-in",
            Self::Unverified => "Offline",
            Self::SignedIn => "Signed in",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Offline => "Working offline. Saving and exporting need no account. Click to sign in or create one.",
            Self::Saved => "This computer was signed in. Click to check it and see your cloud projects.",
            Self::Unverified => "Could not check your saved sign-in. Local work is unaffected. Click to try again.",
            Self::SignedIn => "Click for cloud projects and Save to Cloud.",
        }
    }
}

/// What a cloud row opens.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CloudKey {
    /// A desktop copy, by its id.
    Copy(String),
    /// A web mix, by its slot and saved revision.
    Mix(u64, String),
}

/// One project kept in the cloud.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudRow {
    pub key: CloudKey,
    pub name: String,
    /// Its kind, size and date, at the row's right end.
    pub note: String,
    /// The row's name for readers: which of several copies of one name it is.
    pub label: String,
}

/// The account and its projects as the panel shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudView {
    pub state: AccountState,
    /// What a worker is doing; the rows wait for it.
    pub busy: Option<&'static str>,
    pub message: &'static str,
    /// None before a list was read.
    pub rows: Option<Vec<CloudRow>>,
    /// The storage used and its limits, when the service gave them.
    pub usage: Option<String>,
}

/// What the panel shows besides the local projects; nothing by default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extras {
    /// There is a guide to connect agents and services.
    pub connections: bool,
    /// Ask what to do first: until the guide was used or put away once.
    pub first_run: bool,
    /// None in a build without accounts.
    pub cloud: Option<CloudView>,
}

/// What the panel keeps between frames.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartState {
    /// The text the list is filtered by.
    pub search: String,
    pub tab: Tab,
}

/// What a drop on the window opens, said on the start panel and in the status bar.
pub const DROP_HINT: &str = "Drop a project (.p1proj, .suhina, .als, .flp or .dawproject) here to open it";

/// The audio output as the panel shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioSummary {
    pub device: String,
    pub sample_rate: String,
    pub buffer: String,
}

/// What the user chose on the start panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartChoice {
    NewBlank,
    NewFromTemplate(PathBuf),
    Open(PathBuf),
    /// Open…: the system's dialog for a project to open.
    Browse,
    /// Settings › Audio.
    AudioSettings,
    /// Take a project off the recent list.
    Forget(PathBuf),
    /// The update line's button: Download update now, Restart now or Try again.
    Update,
    /// The update line's page (the release, or the pull request).
    UpdatePage(String),
    /// The account window, to sign in or create an account.
    SignIn,
    /// Hear and edit the demo.
    Demo,
    /// A first song of one's own.
    FirstSong,
    /// The guide that connects agents and services.
    Connections,
    /// The stem models, with the optional download.
    StemModels,
    /// Check the saved sign-in and list the cloud projects.
    CheckCloud,
    /// Download, verify and open a cloud project.
    OpenCloud(CloudKey),
}

/// The line under the actions about a newer build (`docs/spec/updates.md` › The start panel).
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    /// The button at its end.
    pub button: Option<&'static str>,
    /// How much of the download is done, 0 to 1, drawn under the text.
    pub progress: Option<f32>,
    /// The text says what went wrong.
    pub error: bool,
    /// The page *What's new* opens.
    pub page: Option<String>,
}

/// Draws the start panel in `area`; `now` dates the recent projects, `version` is the app's,
/// `notice` the line about a newer build, `extras` the cloud projects and the connections.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    area: Rect,
    state: &mut StartState,
    lists: &Lists,
    audio: &AudioSummary,
    version: &str,
    notice: Option<&Notice>,
    extras: &Extras,
    now: SystemTime,
) -> Option<StartChoice> {
    // `start-page` styles it; its buttons and fields take the sheet's `button` and `text-input`.
    // Its own background over the window's, which is the page's where the sheet gives none.
    let page = crate::kit::element::START_PAGE.enter();
    let mut styled_ui = page.ui(ui);
    let ui = &mut *styled_ui;
    ui.allocate_rect(area, Sense::hover());
    crate::kit::keys::page(ui.ctx(), area);
    let painter = ui.painter_at(area);
    // What the page holds goes in its content box, inside its border and padding (#1336).
    let area = page.paint(&painter, area).content;
    let width = (area.width() - 4.0 * PAD).min(MAX_WIDTH);
    let content = Rect::from_min_max(
        Pos2::new(area.center().x - width / 2.0, area.top() + 4.0 * PAD),
        Pos2::new(area.center().x + width / 2.0, area.bottom() - 2.0 * PAD),
    );
    if content.width() <= 0.0 || content.height() <= 0.0 {
        return None;
    }
    let mut choice = None;
    // At a first start, what to do first comes before everything else.
    let mut first = content.top();
    if extras.first_run {
        let (bottom, chosen) = welcome(ui, &painter, content.min, content.width());
        choice = chosen;
        first = bottom + PAD;
    }

    // The actions along the top, on as many lines as the width needs.
    let (mut x, mut y) = (content.left(), first);
    for (text, label, chosen) in [
        ("New project", "New project", Some(StartChoice::NewBlank)),
        ("From a template", "From a template", None),
        ("Open…", "Open a project", Some(StartChoice::Browse)),
        ("Setup guide…", "Open the setup guide", Some(StartChoice::Connections)),
        ("Stem splitting…", "Set up stem splitting", Some(StartChoice::StemModels)),
    ] {
        // The card above already starts a song, and a list with nothing in it leads nowhere.
        let absent = match &chosen {
            Some(StartChoice::Connections) => !extras.connections,
            Some(StartChoice::NewBlank) => extras.first_run,
            None => lists.templates.is_empty(),
            _ => false,
        };
        if absent {
            continue;
        }
        // Keep the project list reachable even in a short window. Short labels like Open
        // need less space than Agents and services, so five actions can share a 640 pt row.
        let width = (widgets::text_width(ui, text, theme::ui_font(theme::TEXT)) + 3.0 * PAD).clamp(80.0, ACTION.x);
        if x > content.left() && x + width > content.right() {
            (x, y) = (content.left(), y + ACTION.y + PAD);
        }
        let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, ACTION.y));
        if button(ui, &painter, rect, text, label) {
            match chosen {
                Some(chosen) => choice = Some(chosen),
                None => state.tab = Tab::Templates,
            }
        }
        x = rect.right() + PAD;
    }

    // What a drop does, right under the actions where it is read with them.
    let at = Pos2::new(content.left(), y + ACTION.y + PAD);
    let drop_hint = words(ui, &painter, at, content.width(), DROP_HINT, (theme::TEXT, caption_ink()));

    // The footer: the version.
    let footer = Rect::from_min_max(Pos2::new(content.left(), content.bottom() - LINE), content.max);
    let version = format!("Pressure One {version}");
    widgets::text_in(&painter, footer, Align2::LEFT_CENTER, &version, theme::ui_font(theme::TEXT_SMALL), hint_ink());

    // A newer build, under the actions.
    let mut top = drop_hint.bottom() + PAD;
    if let Some(notice) = notice {
        let line = Rect::from_min_size(Pos2::new(content.left(), top), Vec2::new(content.width(), ACTION.y));
        if let Some(chosen) = notice_line(ui, &painter, line, notice) {
            choice = Some(chosen);
        }
        top = line.bottom() + 2.0 * PAD;
    }

    // The list, and the audio card beside it or under it.
    let body = Rect::from_min_max(Pos2::new(content.left(), top), Pos2::new(content.right(), footer.top() - PAD));
    let audio_height = 4.0 * LINE + BUTTON.y + 3.0 * PAD;
    let (list, card) = if body.width() >= TWO_COLUMNS {
        let card = Rect::from_min_size(
            Pos2::new(body.right() - AUDIO_WIDTH, body.top()),
            Vec2::new(AUDIO_WIDTH, audio_height.min(body.height())),
        );
        (Rect::from_min_max(body.min, Pos2::new(card.left() - 2.0 * PAD, body.bottom())), card)
    } else {
        let card = Rect::from_min_max(Pos2::new(body.left(), (body.bottom() - audio_height).max(body.top())), body.max);
        (Rect::from_min_max(body.min, Pos2::new(body.right(), card.top() - PAD)), card)
    };
    if let Some(chosen) = projects(ui, list, state, lists, extras.cloud.as_ref(), now) {
        choice = Some(chosen);
    }
    if audio_card(ui, card, audio) {
        choice = Some(StartChoice::AudioSettings);
    }
    choice
}

/// Words painted at `at`, wrapped to `width`, at least a line tall, and read out by screen readers.
fn words(ui: &Ui, painter: &egui::Painter, at: Pos2, width: f32, text: &str, (size, ink): (f32, Color32)) -> Rect {
    let galley = painter.layout(text.to_owned(), theme::ui_font(size), ink, width);
    let rect = Rect::from_min_size(at, Vec2::new(width, galley.size().y.max(LINE)));
    ui.interact(rect, egui::Id::unique(("start-words", text)), Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    widgets::paint_text(painter, Pos2::new(at.x, rect.center().y - galley.size().y / 2.0), galley, ink);
    rect
}

/// The first choice: hear the demo, or start a song. Accounts come later and are never asked for
/// here. The card's bottom edge, and what was chosen.
fn welcome(ui: &Ui, painter: &egui::Painter, at: Pos2, width: f32) -> (f32, Option<StartChoice>) {
    let inner = width - 2.0 * PAD;
    // The card goes under its words, which say how tall it is.
    let (fill, edge) = (painter.add(egui::Shape::Noop), painter.add(egui::Shape::Noop));
    let mut y = at.y + PAD;
    let mut say = |text: &str, look: (f32, Color32)| {
        y = words(ui, painter, Pos2::new(at.x + PAD, y), inner, text, look).bottom();
    };
    say("Hear some music first", (theme::TEXT, name_ink()));
    say("Six tracks, made on this computer. No account needed.", (theme::TEXT_SMALL, caption_ink()));
    y += PAD;
    let half = (inner - PAD) / 2.0;
    let side_by_side = half >= *WELCOME_BUTTON.start();
    let size = Vec2::new(if side_by_side { half } else { inner }.min(*WELCOME_BUTTON.end()), WELCOME_HEIGHT);
    let first = Rect::from_min_size(Pos2::new(at.x + PAD, y), size);
    let step = if side_by_side { Vec2::new(size.x + PAD, 0.0) } else { Vec2::new(0.0, size.y + PAD) };
    let second = first.translate(step);
    let card = Rect::from_min_max(at, Pos2::new(at.x + width, second.bottom() + PAD));
    let surface = crate::kit::style_class::surface_or(crate::kit::element::app_fill("panel"));
    painter.set(fill, egui::Shape::rect_filled(card, 0.0, surface));
    let line = theme::hairline(row_line());
    painter.set(edge, egui::Shape::rect_stroke(card, 0.0, line, egui::StrokeKind::Inside));
    let mut choice = None;
    let id = |name: &str| egui::Id::unique(("start-first", name));
    if widgets::button_with_id(ui, painter, first, id("demo"), HEAR, HEAR, true).clicked() {
        choice = Some(StartChoice::Demo);
    }
    if widgets::button_with_id(ui, painter, second, id("song"), OWN, OWN, false).clicked() {
        choice = Some(StartChoice::FirstSong);
    }
    (card.bottom(), choice)
}

/// The update line: its text, a progress bar while downloading, and its buttons on the right.
pub(crate) fn notice_line(ui: &Ui, painter: &egui::Painter, line: Rect, notice: &Notice) -> Option<StartChoice> {
    let mut choice = None;
    painter.rect_filled(line, 0.0, crate::kit::style_class::surface_or(crate::kit::element::app_fill("panel")));
    let edge = if notice.error { error_ink() } else { NOTICE_BAR.look().accent() };
    painter.rect_filled(Rect::from_min_size(line.min, Vec2::new(3.0, line.height())), 0.0, edge);
    let mut right = line.right() - PAD;
    if let Some(text) = notice.button {
        let rect = Rect::from_min_size(
            Pos2::new(right - NOTICE_BUTTON.x, line.center().y - NOTICE_BUTTON.y / 2.0),
            NOTICE_BUTTON,
        );
        if button(ui, painter, rect, text, text) {
            choice = Some(StartChoice::Update);
        }
        right = rect.left() - PAD;
    }
    if let Some(page) = &notice.page {
        let rect = Rect::from_min_size(Pos2::new(right - BUTTON.x, line.center().y - BUTTON.y / 2.0), BUTTON);
        if button(ui, painter, rect, "What's new", "What's new in the new version") {
            choice = Some(StartChoice::UpdatePage(page.clone()));
        }
        right = rect.left() - PAD;
    }
    let text = Rect::from_min_max(Pos2::new(line.left() + 3.0 + PAD, line.top()), Pos2::new(right, line.bottom()));
    let color = if notice.error { error_ink() } else { name_ink() };
    widgets::text_in(painter, text, Align2::LEFT_CENTER, &notice.text, theme::ui_font(theme::TEXT), color);
    if let Some(part) = notice.progress {
        let bar = Rect::from_min_size(Pos2::new(text.left(), line.bottom() - 4.0), Vec2::new(text.width(), 2.0));
        let track = PROGRESS.enter();
        painter.rect_filled(bar, 0.0, track.background());
        painter.rect_filled(
            Rect::from_min_size(bar.min, Vec2::new(bar.width() * part, bar.height())),
            0.0,
            PROGRESS_FILL.enter().background(),
        );
        drop(track);
    }
    choice
}

/// The Recent, Templates and Cloud tabs, the search field and the list.
fn projects(
    ui: &mut Ui,
    area: Rect,
    state: &mut StartState,
    lists: &Lists,
    cloud: Option<&CloudView>,
    now: SystemTime,
) -> Option<StartChoice> {
    if area.height() < 3.0 * LINE {
        return None;
    }
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0.0, crate::kit::style_class::surface_or(crate::kit::element::app_fill("panel")));
    painter.rect_stroke(area, 0.0, theme::hairline(row_line()), egui::StrokeKind::Inside);
    let inner = area.shrink(PAD);
    let mut choice = None;

    // Tabs on the left, the search field on the right.
    let mut x = inner.left();
    for (text, tab) in [("Recent", Tab::Recent), ("Templates", Tab::Templates), ("Cloud", Tab::Cloud)] {
        if (tab == Tab::Cloud && cloud.is_none())
            || (tab == Tab::Templates && lists.templates.is_empty() && state.tab != tab)
        {
            continue;
        }
        let font = theme::ui_font(theme::TEXT);
        let w = widgets::text_width(ui, text, font.clone()) + 2.0 * PAD;
        let rect = Rect::from_min_size(Pos2::new(x, inner.top()), Vec2::new(w, LINE));
        let response =
            widgets::button_area(ui, rect, egui::Id::unique(("start-tab", text)), format!("{text} projects"));
        let on = state.tab == tab;
        // An `editor-tab[kind="start"]` (`[checked]` for the one shown), `#tab-recent` and
        // `#tab-templates`: its ink, and its `accent-color` under the one shown.
        let el = EDITOR_TAB
            .id(&format!("tab-{}", text.to_lowercase()))
            .attribute("kind", "start")
            .response(&response)
            .attr(crate::kit::element::Checked, on)
            .enter();
        widgets::text_in(&painter, rect, Align2::CENTER_CENTER, text, font, el.color());
        if on {
            painter.hline(rect.x_range(), rect.bottom() - 1.0, egui::Stroke::new(2.0, el.accent()));
        }
        if response.clicked() {
            state.tab = tab;
            // Asking for the cloud projects is what checks a saved sign-in; nothing does before.
            if tab == Tab::Cloud
                && cloud.is_some_and(|c| c.busy.is_none() && c.rows.is_none() && c.state != AccountState::Offline)
            {
                choice = Some(StartChoice::CheckCloud);
            }
        }
        x = rect.right() + PAD;
    }
    let search_width = (inner.right() - x - PAD).min(200.0);
    let mut submit = false;
    if search_width > 60.0 {
        let field =
            Rect::from_min_size(Pos2::new(inner.right() - search_width, inner.top()), Vec2::new(search_width, LINE));
        let edit = crate::kit::widgets::text_input_at(
            ui,
            field,
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("Name or folder")
                .font(theme::ui_font(theme::TEXT_SMALL)),
        );
        submit = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        edit.on_hover_text("Search by name, folder or extension. Press Enter to open a single match.")
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search projects"));
    }
    let top = inner.top() + LINE + PAD;
    painter.hline(inner.x_range(), top - PAD / 2.0, theme::hairline(row_line()));
    let list = Rect::from_min_max(Pos2::new(inner.left(), top), inner.max);
    let small = theme::ui_font(theme::TEXT_SMALL);
    let hint = hint_ink();
    let search = state.search.trim().to_lowercase().replace('\\', "/");
    let matches = |text: &str| {
        let text = text.to_lowercase().replace('\\', "/");
        search.split_whitespace().all(|term| text.contains(term))
    };
    let found = |path: &Path| matches(&path.to_string_lossy());
    let submit = submit && !search.is_empty();
    let remote: Vec<&CloudRow> =
        cloud.and_then(|c| c.rows.as_ref()).into_iter().flatten().filter(|row| matches(&row.name)).collect();

    match state.tab {
        Tab::Recent => {
            let rows: Vec<(&PathBuf, Option<SystemTime>)> = lists
                .recent
                .iter()
                .enumerate()
                .filter(|(_, p)| found(p))
                .map(|(i, p)| (p, lists.saved.get(i).copied().flatten()))
                .collect();
            if rows.is_empty() && remote.is_empty() {
                let text = if lists.recent.is_empty() {
                    "No projects yet: start a new one, or drop a project here"
                } else {
                    "No recent projects match"
                };
                let empty = Rect::from_min_size(list.min, Vec2::new(list.width(), LINE));
                widgets::text_in(&painter, empty, Align2::LEFT_CENTER, text, small, hint);
            } else {
                if submit
                    && remote.is_empty()
                    && let [(path, _)] = rows.as_slice()
                {
                    choice = Some(StartChoice::Open((*path).clone()));
                }
                scrolled(ui, list, "start-recent", |ui| {
                    for (path, saved) in rows {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::hover());
                        let painter = ui.painter().clone();
                        let entry = recent_name(path, &lists.recent);
                        let label = format!("Open {}", entry.label());
                        let note = match saved {
                            Some(time) => format!("{} · {}", entry.folder, ago(now, time)),
                            None => entry.folder,
                        };
                        let response = row(ui, &painter, r, path, (&entry.title, &note), (&label, hint))
                            .on_hover_text(path.display().to_string());
                        if response.clicked() {
                            choice = Some(StartChoice::Open(path.clone()));
                        }
                        response.context_menu(|ui| {
                            if crate::kit::menu::entry(ui, "Remove from list", None, true).clicked() {
                                choice = Some(StartChoice::Forget(path.clone()));
                                ui.close();
                            }
                        });
                    }
                    // Beside the local ones, once they were asked for.
                    if let Some(cloud) = cloud.filter(|_| !remote.is_empty()) {
                        choice = cloud_rows(ui, cloud, &remote).or(choice.take());
                    }
                });
            }
        }
        Tab::Cloud => {
            let Some(cloud) = cloud else { return choice };
            scrolled(ui, list, "start-cloud", |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                choice = cloud_tab(ui, cloud, &remote).or(choice.take());
            });
        }
        Tab::Templates => {
            let rows: Vec<&PathBuf> = lists.templates.iter().filter(|p| found(p)).collect();
            let note = Rect::from_min_max(Pos2::new(list.left(), list.bottom() - LINE), list.max);
            let folder = format!(
                "Templates in {}; the folder is set in Settings › Projects and backups",
                lists.templates_folder
            );
            widgets::text_in(&painter, note, Align2::LEFT_CENTER, &folder, small.clone(), hint);
            let list = Rect::from_min_max(list.min, Pos2::new(list.right(), note.top() - 4.0));
            if rows.is_empty() {
                let text = if lists.templates.is_empty() {
                    "No templates yet: File › Save as template"
                } else {
                    "No templates match"
                };
                let empty = Rect::from_min_size(list.min, Vec2::new(list.width(), LINE));
                widgets::text_in(&painter, empty, Align2::LEFT_CENTER, text, small, hint);
            } else {
                if submit && let [path] = rows.as_slice() {
                    choice = Some(StartChoice::NewFromTemplate((*path).clone()));
                }
                scrolled(ui, list, "start-templates", |ui| {
                    for path in rows {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::hover());
                        let painter = ui.painter().clone();
                        let label = format!("Start from {}", stem(path));
                        if row(ui, &painter, r, path, (&stem(path), &kind(path)), (&label, hint)).clicked() {
                            choice = Some(StartChoice::NewFromTemplate(path.clone()));
                        }
                    }
                });
            }
        }
    }
    choice
}

/// The Cloud tab: the way to sign in, or the projects with what opening and saving them means.
fn cloud_tab(ui: &mut Ui, cloud: &CloudView, rows: &[&CloudRow]) -> Option<StartChoice> {
    let mut choice = None;
    if let Some(busy) = cloud.busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(busy);
        });
    } else if !cloud.message.is_empty() {
        ui.label(cloud.message);
    }
    match cloud.state {
        AccountState::Offline => {
            ui.label("Sign in to see projects from your other computers. Local projects stay under Recent.");
            if cloud.busy.is_none() && controls::button(ui, "Sign in or create account").clicked() {
                choice = Some(StartChoice::SignIn);
            }
            return choice;
        }
        AccountState::Saved | AccountState::Unverified => {
            if cloud.busy.is_none() && controls::button(ui, "Check saved sign-in").clicked() {
                choice = Some(StartChoice::CheckCloud);
            }
            return choice;
        }
        AccountState::SignedIn => {}
    }
    if let Some(usage) = &cloud.usage {
        ui.small(usage);
    }
    if cloud.busy.is_none() && controls::button_named(ui, "Refresh", "Refresh cloud projects").clicked() {
        choice = Some(StartChoice::CheckCloud);
    }
    match &cloud.rows {
        Some(all) if all.is_empty() => {
            ui.label("No cloud projects yet. Open a project, then choose File › Save to Cloud.");
        }
        Some(_) if rows.is_empty() => {
            ui.label("No cloud projects match");
        }
        _ => {}
    }
    choice = cloud_rows(ui, cloud, rows).or(choice);
    ui.small("Open downloads a separate copy to this computer. Save keeps later edits here only. Use File › Save to Cloud to upload them as a new copy.");
    ui.small("Desktop copies are archived projects and need the same plug-ins. The browser shows them read-only. Web mixes list what they leave out before they open.");
    ui.small("Only open projects you trust. They can load plug-ins.");
    choice
}

/// The rows of the projects kept in the cloud, each behind a cloud. They wait while a worker runs.
fn cloud_rows(ui: &mut Ui, cloud: &CloudView, rows: &[&CloudRow]) -> Option<StartChoice> {
    let mut choice = None;
    let hint = hint_ink();
    ui.add_enabled_ui(cloud.busy.is_none(), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for entry in rows {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::hover());
            let painter = ui.painter().clone();
            let names = (entry.name.as_str(), entry.note.as_str());
            let hover = match entry.key {
                CloudKey::Copy(_) => "Download, check and open in a new tab",
                CloudKey::Mix(..) => "Download as a new project, then review what it leaves out",
            };
            let response =
                row_with_icon(ui, &painter, r, &entry.key, names, (&entry.label, hint), Some(widgets::cloud_icon))
                    .on_hover_text(format!("{}\n{hover}", entry.label));
            if response.clicked() {
                choice = Some(StartChoice::OpenCloud(entry.key.clone()));
            }
        }
    });
    choice
}

/// The output device, rate and buffer, and a button to Settings › Audio; true when it is clicked.
fn audio_card(ui: &Ui, area: Rect, audio: &AudioSummary) -> bool {
    if area.height() < 3.0 * LINE {
        return false;
    }
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0.0, crate::kit::style_class::surface_or(crate::kit::element::app_fill("panel")));
    painter.rect_stroke(area, 0.0, theme::hairline(row_line()), egui::StrokeKind::Inside);
    let inner = area.shrink(PAD);
    heading(&painter, Rect::from_min_size(inner.min, Vec2::new(inner.width(), 0.0)), "Audio");
    let small = theme::ui_font(theme::TEXT_SMALL);
    let mut y = inner.top() + LINE;
    // In a short window the button keeps its place and the rows that would run under it go.
    let settings_top = (y + 3.0 * LINE + PAD).min(inner.bottom() - BUTTON.y);
    let (caption, ink) = (caption_ink(), name_ink());
    for (name, value) in [("Output", &audio.device), ("Sample rate", &audio.sample_rate), ("Buffer", &audio.buffer)] {
        if y + LINE > settings_top {
            break;
        }
        let r = Rect::from_min_size(Pos2::new(inner.left(), y), Vec2::new(inner.width(), LINE));
        widgets::text_in(&painter, r, Align2::LEFT_CENTER, name, small.clone(), caption);
        let value_rect = Rect::from_min_max(Pos2::new(r.left() + 76.0, r.top()), r.max);
        widgets::text_in(&painter, value_rect, Align2::LEFT_CENTER, value, small.clone(), ink);
        y += LINE;
    }
    let settings = Rect::from_min_size(Pos2::new(inner.left(), settings_top), Vec2::new(BUTTON.x + 24.0, BUTTON.y));
    button(ui, &painter, settings, "Audio settings…", "Audio settings")
}

/// How long ago `then` was, in words: "Just now", "5 minutes ago", "Yesterday", "3 weeks ago".
pub fn ago(now: SystemTime, then: SystemTime) -> String {
    let seconds = now.duration_since(then).unwrap_or(Duration::ZERO).as_secs();
    let (minute, hour, day) = (60, 3600, 86_400);
    let count = |n: u64, one: &str, many: &str| if n == 1 { one.to_string() } else { format!("{n} {many} ago") };
    match seconds {
        s if s < minute => "Just now".into(),
        s if s < hour => count(s / minute, "A minute ago", "minutes"),
        s if s < day => count(s / hour, "An hour ago", "hours"),
        s if s < 2 * day => "Yesterday".into(),
        s if s < 7 * day => count(s / day, "Yesterday", "days"),
        s if s < 30 * day => count(s / (7 * day), "Last week", "weeks"),
        s if s < 365 * day => count(s / (30 * day), "Last month", "months"),
        s => count(s / (365 * day), "Last year", "years"),
    }
}

#[cfg(test)]
#[path = "start_panel_tests.rs"]
mod tests;
