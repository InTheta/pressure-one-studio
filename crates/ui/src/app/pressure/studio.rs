// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Staging and Main inserts for the Pressure workspace.
use super::{BrowserItem, Duration, Receiver, Session, Ui, Value, channel, is_format, json, review, song_file};
use crate::kit::{
    controls::{HEIGHT, button, button_if, check_box, choice, choice_word},
    element::{BUTTON, Checked, LABEL},
    table::middle_cut,
    theme, widgets,
    widgets::{text_area, text_input},
};
use std::{collections::BTreeMap, path::PathBuf, time::SystemTime};

mod context;
mod jobs;
mod takes;
mod waves;
pub(in crate::app) use context::Context;
#[cfg(test)]
pub(in crate::app) use jobs::WORKERS;
pub(in crate::app) use jobs::{Carried, Slot, pasted_files};
pub(super) use takes::Checklist;
use takes::{Take, TakeFile};

type TakeImport = (Vec<BrowserItem>, Vec<(u64, SystemTime)>);

/// Keep custom controls visible when keyboard focus moves inside nested lists.
pub(super) fn show_focus(ui: &Ui, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            3.,
            egui::Stroke::new(1.5, BUTTON.look().accent()),
            egui::StrokeKind::Inside,
        );
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Add,
    Refresh,
    RefreshProvider,
    ClearDraft,
    Search,
    Link,
    Dictate,
    Send,
    Cancel,
    NewIdea,
    Rename,
    CheckMcp,
    Connection,
    Scope,
    Measure,
    Focus,
    ClearFocus,
    /// Moves the floating prompt to the side panel.
    Dock,
    /// Closes the floating prompt.
    Dismiss,
}

impl Action {
    pub(super) const WIDTH: f32 = 30.;

    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Add => ("Add to arrangement", "Add to arrangement, one new track per file, warp off"),
            Self::Refresh => ("Refresh", "Refresh local takes"),
            Self::RefreshProvider => ("Refresh provider status", "Refresh provider status"),
            Self::ClearDraft => ("Clear draft", "Clear draft"),
            Self::Search => ("Search", "Search Suno songs"),
            Self::Link => ("Link file", "Show or hide the local audio file path"),
            Self::Dictate => ("Dictate prompt", "Focus prompt for Windows voice typing (Win+H) or dictation"),
            Self::Send => ("Send request", "Send request"),
            Self::Cancel => ("Cancel task", "Stop future edits. Completed edits stay."),
            Self::NewIdea => {
                ("New idea", "Start another prompt thread for this project. Threads last until the project closes.")
            }
            Self::Rename => ("Rename thread", "Rename the open thread"),
            Self::CheckMcp => (
                "Check local MCP",
                "Check local MCP. Reads this tab and local takes once, with no provider call or edits.",
            ),
            Self::Connection => ("Connection details", "Show or hide the editor's connection details"),
            Self::Scope => ("Task scope and data", "Show or hide what is shared and what a task may change"),
            Self::Focus => ("Focus on selection", "Limit the next task to what is selected"),
            Self::ClearFocus => ("Remove focus", "Remove the focus and work on the whole project"),
            Self::Dock => {
                ("Open in side panel", "Continue this draft in the side panel, with threads and task history")
            }
            Self::Dismiss => ("Close agent prompt", "Close the floating prompt (Esc). The draft stays."),
            Self::Measure => ("Measure again", "Discard these readings and measure again"),
        }
    }

    pub(super) fn draw(self, ui: &mut Ui, enabled: bool) -> egui::Response {
        let (label, hint) = self.words();
        self.paint(ui, enabled, false, (label, hint))
    }

    /// [`Self::draw`] with a name that says who it is for ("Run with Codex").
    pub(super) fn draw_named(self, ui: &mut Ui, enabled: bool, label: &str, hint: &str) -> egui::Response {
        self.paint(ui, enabled, false, (label, hint))
    }

    /// A button that shows and hides details, selected for a reader while they are `open`.
    pub(super) fn draw_toggle(self, ui: &mut Ui, open: bool) -> egui::Response {
        let (label, hint) = self.words();
        let response = self.paint(ui, true, open, (label, hint));
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), open, label));
        response
    }

    fn paint(self, ui: &mut Ui, enabled: bool, open: bool, (label, hint): (&str, &str)) -> egui::Response {
        // Its own words, not `label`: the button keeps the keys when the provider in its name changes.
        let id = ui.scope_id().with(("source-action", self.words().0));
        let (_, rect) = ui.allocate_space(egui::vec2(Self::WIDTH, 26.));
        let cell = widgets::cell(ui, rect, enabled);
        let response = widgets::button_area(&cell, rect, id, label);
        let painter = cell.painter();
        // Only a request that can go out stands forward.
        let primary = matches!(self, Self::Send) && cell.is_enabled();
        let mut el = None;
        let ink = if primary {
            widgets::push_face(&cell, painter, rect, &response, ("", widgets::Push::Primary), None);
            LABEL.attribute("kind", "inverse").look().color()
        } else {
            let el = el.insert(BUTTON.attribute("kind", "push").response(&response).attr(Checked, open).enter());
            widgets::hover_face(&cell, painter, rect, el, &response, open, 4.)
        };
        let stroke = egui::Stroke::new(1.6, ink);
        let point = |x, y| rect.center() + egui::vec2(x, y);
        let line = |x, y, u, v| {
            painter.line_segment([point(x, y), point(u, v)], stroke);
        };
        match self {
            Self::Add => {
                line(-7., -5., 4., -5.);
                line(-7., 0., -1., 0.);
                line(-7., 5., -3., 5.);
                line(1., 3., 8., 3.);
                line(4.5, -0.5, 4.5, 6.5);
            }
            Self::ClearDraft | Self::ClearFocus | Self::Dismiss => {
                line(-5., -5., 5., 5.);
                line(-5., 5., 5., -5.);
            }
            Self::Refresh | Self::RefreshProvider | Self::Measure => {
                let arc = (0..=24)
                    .map(|i| {
                        let angle = i as f32 * 0.22;
                        point(5.5 * angle.cos(), 5.5 * angle.sin())
                    })
                    .collect();
                painter.add(egui::Shape::line(arc, stroke));
                line(0., -2., 4., -4.);
                line(4., -4., 3., -8.);
            }
            Self::Search => {
                painter.circle_stroke(point(-1.5, -1.5), 4.5, stroke);
                line(2., 2., 6., 6.);
            }
            Self::Link => {
                for sign in [-1., 1.] {
                    let points = [(0., -4.), (2., -6.), (5., -6.), (6., -5.), (6., -2.), (3., 1.), (1., 1.)];
                    painter.add(egui::Shape::line(points.map(|(x, y)| point(sign * x, sign * y)).to_vec(), stroke));
                }
                line(-2., 2., 2., -2.);
            }
            Self::Dictate => {
                let capsule = egui::Rect::from_center_size(point(0., -3.5), egui::vec2(5., 9.));
                painter.rect_stroke(capsule, 2.5, stroke, egui::StrokeKind::Middle);
                let cradle = (0..=12)
                    .map(|i| {
                        let angle = i as f32 * std::f32::consts::PI / 12.;
                        point(5.5 * angle.cos(), -1.5 + 5.5 * angle.sin())
                    })
                    .collect();
                painter.add(egui::Shape::line(cradle, stroke));
                line(0., 4., 0., 7.);
                line(-3., 7., 3., 7.);
            }
            Self::Send => {
                line(0., 6., 0., -5.);
                painter.add(egui::Shape::line(vec![point(-4.5, -1.), point(0., -5.5), point(4.5, -1.)], stroke));
            }
            Self::Cancel => {
                // Ringed, so it is not read as the transport's stop.
                painter.circle_stroke(rect.center(), 7., stroke);
                painter.rect_filled(egui::Rect::from_center_size(rect.center(), egui::vec2(5., 5.)), 0.5, ink);
            }
            Self::NewIdea => {
                line(-5., 0., 5., 0.);
                line(0., -5., 0., 5.);
            }
            Self::Rename => {
                let outline = [(-5.5, 5.5), (-4.5, 1.5), (3., -6.), (6., -3.), (-1.5, 4.5)];
                painter.add(egui::Shape::closed_line(outline.map(|(x, y)| point(x, y)).to_vec(), stroke));
            }
            Self::CheckMcp => {
                let pulse = [(-7.5, 0.), (-3.5, 0.), (-1., -5.5), (2., 5.5), (4., 0.), (7.5, 0.)];
                painter.add(egui::Shape::line(pulse.map(|(x, y)| point(x, y)).to_vec(), stroke));
            }
            Self::Focus => {
                painter.circle_stroke(rect.center(), 5., stroke);
                for (x, y) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
                    line(3. * x, 3. * y, 7.5 * x, 7.5 * y);
                }
            }
            Self::Dock => {
                let window = egui::Rect::from_center_size(rect.center(), egui::vec2(14., 11.));
                painter.rect_stroke(window, 1.5, stroke, egui::StrokeKind::Middle);
                line(2., -5.5, 2., 5.5);
            }
            Self::Connection => widgets::chevron(painter, rect.center(), open, ink),
            Self::Scope => {
                painter.circle_stroke(rect.center(), 6.5, stroke);
                painter.circle_filled(point(0., -3.), 1., ink);
                line(0., -0.5, 0., 3.5);
            }
        }
        drop(el);
        show_focus(ui, &response);
        response.on_hover_text(hint)
    }
}

/// A workspace's switch as an icon, named `name` and selected while `on`.
pub(super) fn page_icon(ui: &mut Ui, name: &str, on: bool) -> egui::Response {
    let (_, rect) = ui.allocate_space(egui::vec2(34., 26.));
    let response = ui.interact(rect, ui.scope_id().with(("workspace", name)), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, name));
    let el = BUTTON.attribute("kind", "entry").attr(Checked, on).response(&response).enter();
    let painter = ui.painter();
    let ink = widgets::hover_face(ui, painter, rect, &el, &response, on, 7.);
    let stroke = egui::Stroke::new(1.6, ink);
    let point = |x, y| rect.center() + egui::vec2(x, y);
    let bar = |x: f32, y: f32, w: f32| {
        painter.rect_filled(egui::Rect::from_min_size(point(x, y), egui::vec2(w, 3.)), 1., ink);
    };
    match name {
        // The window with its side panel: the editor, whichever of its views shows.
        "Editor" => {
            let frame = egui::Rect::from_center_size(rect.center(), egui::vec2(16., 13.));
            painter.rect_stroke(frame, 2., stroke, egui::StrokeKind::Middle);
            painter.line_segment([point(-3., -6.5), point(-3., 6.5)], stroke);
            bar(0., -3., 5.);
            bar(0., 1., 3.);
        }
        // A spark.
        "Suno view" => {
            let star = (0..8).map(|i| {
                let angle = i as f32 * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
                let radius = if i % 2 == 0 { 7.5 } else { 2.6 };
                point(radius * angle.cos(), radius * angle.sin())
            });
            painter.add(egui::Shape::closed_line(star.collect(), stroke));
        }
        // A speech bubble.
        "Agents" => {
            let bubble = [(-7., -6.), (7., -6.), (7., 3.), (0., 3.), (-3.5, 6.5), (-3.5, 3.), (-7., 3.)];
            painter.add(egui::Shape::closed_line(bubble.map(|(x, y)| point(x, y)).to_vec(), stroke));
        }
        // Faders.
        _ => {
            for (x, y) in [(-6., 2.), (0., -3.), (6., 0.)] {
                painter.line_segment([point(x, -7.), point(x, 7.)], egui::Stroke::new(1.2, ink));
                painter.rect_filled(egui::Rect::from_center_size(point(x, y), egui::vec2(5., 3.5)), 1., ink);
            }
        }
    }
    drop(el);
    response
}

#[derive(Default, Copy, Clone, PartialEq, Eq)]
pub(super) enum Page {
    Stems,
    Suno,
    Create,
    #[default]
    Agents,
    Master,
}

#[derive(Default)]
pub(in crate::app) struct Studio {
    pub(super) page: Page,
    pub(in crate::app) add: Option<Vec<BrowserItem>>,
    pub(in crate::app) take_import: Option<TakeImport>,
    pub(in crate::app) insert_beat: f64,
    pub(in crate::app) cue: Option<Option<PathBuf>>,
    pub(in crate::app) cueing: Option<PathBuf>,
    pub(in crate::app) seek_from: f64,
    pub(in crate::app) cue_seconds: f64,
    waves: waves::Waves,
    take_review: Option<(String, Value)>,
    take_preview: bool,
    pub(super) destination: Option<(u32, u64)>,
    destination_name: String,
    pub(in crate::app) insert: Option<(&'static str, Value)>,
    pub(in crate::app) refresh_plugins: bool,
    pub(in crate::app) notice: String,
    effects: Vec<(String, String)>,
    pub(super) filter: String,
    library: takes::Library,
    takes: BTreeMap<Take, Vec<TakeFile>>,
    active: Take,
    jobs: jobs::Jobs,
    drafts: jobs::drafts::Drafts,
    pub(super) reveal_brief: bool,
    /// What the open project says about its music, read again each frame.
    pub(super) context: Option<Context>,
    prompt: String,
    confirmed: bool,
    pending: Option<Receiver<Result<Value, String>>>,
    loaded: bool,
    revision: u64,
    status: String,
}
impl Studio {
    pub(super) fn tabs(&mut self, ui: &mut Ui, locked: bool) {
        ui.add_enabled_ui(!locked, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (label, page) in [
                    ("Stems", Page::Stems),
                    ("Suno", Page::Suno),
                    ("Create", Page::Create),
                    ("Agents", Page::Agents),
                    ("Master", Page::Master),
                ] {
                    let tab = choice_word(ui, label, label, self.page == page)
                        .on_disabled_hover_text("Return to the current mix to switch pages");
                    show_focus(ui, &tab);
                    if tab.clicked() {
                        if page != Page::Stems {
                            self.stop_cue();
                        }
                        self.page = page;
                        self.confirmed = false;
                        self.notice.clear();
                        if page == Page::Master {
                            self.refresh_plugins = true;
                            self.filter = "Ozone".into();
                        }
                    }
                }
            })
        });
        ui.separator();
        self.poll(ui);
    }
    pub(in crate::app) fn poll(&mut self, ui: &mut Ui) {
        self.poll_jobs(ui.ctx());
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(v)) => {
                    self.pending = None;
                    self.receive(&v);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(150)),
                _ => {
                    self.pending = None;
                    self.status = "Provider disconnected. Check usage before retrying.".into();
                }
            }
        }
    }
    pub(in crate::app) fn browser_pending(&self) -> bool {
        self.pending.is_some()
    }
    pub(in crate::app) fn browser_message(&self) -> &str {
        &self.status
    }
    pub(in crate::app) fn refresh_browser(&mut self, ctx: &egui::Context) -> Result<(), String> {
        if self.pending.is_some() || self.take_preview || self.take_import.is_some() {
            return Err("Wait for the current library operation".into());
        }
        self.submit_ctx(ctx, json!({"op":"studio_files"}));
        self.pending.as_ref().map(|_| ()).ok_or_else(|| self.status.clone())
    }
    fn submit(&mut self, ui: &Ui, payload: Value) {
        self.submit_ctx(ui.ctx(), payload);
    }
    fn submit_ctx(&mut self, ctx: &egui::Context, payload: Value) {
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("studio-source".into())
            .spawn(move || {
                let _ = tx.send(review(payload));
            })
            .is_ok()
        {
            self.pending = Some(rx);
            self.status = "Working in the background...".into();
            ctx.request_repaint();
        } else {
            self.status = "Could not start worker.".into();
        }
    }
    fn receive(&mut self, v: &Value) {
        self.status = v["message"].as_str().or(v["error"].as_str()).unwrap_or("No reply").chars().take(300).collect();
        if v["ok"] != true {
            return;
        }
        if let Some(text) = v["draft"].as_str() {
            self.confirmed = false;
            self.invalidate_job();
            self.prompt = text.chars().take(4000).collect();
        }
        if let Some(rows) = v["files"].as_array() {
            self.load_takes(rows, v["select"].as_str());
            self.loaded = true;
        }
    }
    pub(in crate::app) fn plugins(&mut self, v: Option<Value>) {
        self.effects = v
            .iter()
            .flat_map(|x| x["plugins"].as_array())
            .flatten()
            .filter(|e| e["enabled"] == true && e["type"] == "effect")
            .filter_map(|e| Some((e["name"].as_str()?.to_owned(), e["spec"].as_str()?.to_owned())))
            .collect();
        self.effects.sort();
    }
    pub(super) fn draw(&mut self, ui: &mut Ui, s: &Session) {
        match self.page {
            Page::Master => self.master(ui, s),
            Page::Stems => self.stems(ui),
            Page::Create => self.create(ui),
            _ => {}
        }
    }
    pub(super) fn create(&mut self, ui: &mut Ui) {
        self.job_panel(ui);
    }
    fn master(&mut self, ui: &mut Ui, s: &Session) {
        let Some(main) = s.project().main_channel() else {
            ui.label("No Main channel.");
            return;
        };
        let track = suhina_engine::model::TrackId::MAIN.0;
        ui.strong("Main / signal order");
        ui.small("Appends one effect. Existing devices stay active.");
        for (i, d) in main.devices.iter().enumerate() {
            ui.label(format!("{}   {}", i + 1, d.name));
        }
        ui.separator();
        self.builtins(ui, track);
        self.hosted(ui, track);
    }
    pub(super) fn builtins(&mut self, ui: &mut Ui, track: u32) {
        ui.strong("Add a built-in effect");
        for (section, ids) in [
            ("Tone", &["eq", "stem-eq", "match-eq", "clarity", "spectral-balance"][..]),
            (
                "Dynamics",
                &[
                    "compressor",
                    "multiband",
                    "six-band",
                    "de-esser",
                    "bass-control",
                    "transient-shaper",
                    "gate",
                    "unlimiter",
                ][..],
            ),
            ("Colour", &["exciter", "vintage-filter", "vintage-compressor", "vintage-eq", "vintage-tape"][..]),
            ("Width & output", &["utility", "imager", "limiter", "maximizer", "vintage-limiter"][..]),
        ] {
            ui.small(section);
            ui.horizontal_wrapped(|ui| {
                for &id in ids {
                    let Some(info) = suhina_device_registry::info(id) else { continue };
                    let response = button(ui, &info.name);
                    show_focus(ui, &response);
                    if response.clicked() {
                        self.insert = Some(("device.add", json!({"track":track,"id":id})));
                    }
                    response.on_hover_text(match id {
                        "six-band" => {
                            "Set each detector range, then route an optional sidechain. Lookahead adds delay."
                        }
                        "match-eq" => "Route a reference to the sidechain and play both together.",
                        "stem-eq" => "Adjust one source after separation. On Main this affects the whole mix.",
                        "clarity" => "Reduce low-mid buildup as the spectrum changes.",
                        "spectral-balance" => "Move five broad bands toward a target slope.",
                        "exciter" => "Add saturation independently to lows, mids and highs.",
                        "unlimiter" => "Lift surviving attacks. Leave headroom for peaks.",
                        "imager" => "Set width by band and centre low frequencies.",
                        "utility" => "Adjust width and centre the bass.",
                        "limiter" => "Catch sample peaks at the end of the chain.",
                        "maximizer" => "Limit peaks with oversampled detection and lookahead.",
                        "vintage-limiter" => "Limit the output with a coloured response.",
                        "vintage-tape" => "Add tape saturation and memory.",
                        "vintage-compressor" => "Compress with programme-dependent timing.",
                        "vintage-eq" => "Combine overlapping boosts and cuts.",
                        "vintage-filter" => "Sweep a resonant four-pole low-pass with drive.",
                        "gate" => "Attenuate quiet passages with linked detection.",
                        "transient-shaper" => "Balance attack and body.",
                        "bass-control" => "Tame bass peaks below a crossover.",
                        "de-esser" => "Soften sharp consonants in a frequency band.",
                        "multiband" => "Apply dynamics and Mid/Side gain in three bands.",
                        "compressor" => "Control dynamics with an optional sidechain.",
                        _ => "Shape tone by frequency.",
                    });
                }
            });
        }
        ui.label(&self.notice);
        ui.separator();
    }
    pub(super) fn hosted(&mut self, ui: &mut Ui, track: u32) {
        ui.strong("Installed effects");
        text_input(
            ui,
            egui::TextEdit::singleline(&mut self.filter).hint_text("Search scanned effects").char_limit(128),
        );
        let query = self.filter.to_lowercase();
        egui::ScrollArea::vertical().id_salt("master-effects").show(ui, |ui| {
            let mut found = false;
            for (name, spec) in self.effects.iter().filter(|(n, _)| n.to_lowercase().contains(&query)) {
                found = true;
                ui.push_id(spec, |ui| {
                    let (id, rect) = ui.allocate_space(egui::vec2(ui.available_width(), HEIGHT));
                    let insert = widgets::button_with_id(ui, ui.painter(), rect, id, name, name, false)
                        .on_hover_text(format!("{name}\n{spec}"));
                    show_focus(ui, &insert);
                    if insert.clicked() {
                        self.insert = Some(("device.addPlugin", json!({"track":track,"plugin":spec})));
                    }
                });
            }
            if !found {
                ui.label("No matches. Check plug-in settings or clear the search.");
            }
        });
    }
}

#[cfg(test)]
#[test]
fn mastering_palette_routes_the_new_devices_to_the_chosen_track() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(440., 900.)).build_ui_state(
        |ui, studio: &mut Studio| {
            crate::kit::theme::install(ui.ctx());
            studio.builtins(ui, 7);
        },
        Studio::default(),
    );
    h.run();
    for id in [
        "stem-eq",
        "six-band",
        "match-eq",
        "clarity",
        "spectral-balance",
        "exciter",
        "unlimiter",
        "vintage-compressor",
        "vintage-eq",
        "vintage-limiter",
        "vintage-tape",
    ] {
        let info = suhina_device_registry::info(id).unwrap();
        h.get_by_label(&info.name).click();
        h.run();
        assert_eq!(h.state_mut().insert.take(), Some(("device.add", json!({"track":7,"id":id}))));
    }
}
