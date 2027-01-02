// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Full Studio workspaces. All project edits use the session command surface.
use super::*;
use crate::kit::{
    controls::{button, button_if, check_box, choice_word, note},
    widgets::{combo_box, text_area, text_input},
};
use suhina_engine::model::TrackId;

mod beats;
mod bridge;
mod calibration;
pub(super) mod composer;
mod float;
pub(crate) mod focus;
mod guide;
mod latency;
mod live_rows;
mod preview;
mod recorded_set;
mod remote;
mod session_review;
mod t3;
mod tasks;
mod threads;
use super::studio::Action;
use focus::Focus;
use tasks::{Receipt, Task};
use threads::Threads;
type Target = (u32, u64);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
enum View {
    #[default]
    Arrangement,
    Generation,
    Agents,
    Mastering,
}

#[derive(Default, Clone)]
struct TaskOptions {
    preset: Option<String>,
    custom: String,
    effort: usize,
}

const ALLOW: &str = "Allow agents to edit projects";
const ROUTER_DEFAULT: &str = "qwen/qwen3.7-flash";

fn presets<'a>(provider: &str, status: Option<&'a Value>) -> Vec<&'a str> {
    if provider == "OpenRouter" {
        return vec![ROUTER_DEFAULT, "deepseek/deepseek-v4-flash-0731", "qwen/qwen3.8-flash"];
    }
    let mut ids = vec![""];
    if let Some(models) = status.and_then(|s| s["models"][provider].as_array()) {
        for id in models.iter().filter_map(Value::as_str).take(32) {
            if !id.is_empty()
                && id.len() <= 96
                && !id.starts_with('-')
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
    }
    ids
}

fn model_label(model: Option<&str>) -> &str {
    match model {
        None => "Custom…",
        Some("") => "CLI default",
        Some(id) => id,
    }
}

impl TaskOptions {
    fn model(&self, provider: &str) -> Result<&str, &'static str> {
        let model = self.preset.as_deref().unwrap_or(&self.custom);
        let router = provider == "OpenRouter";
        if model.is_empty() && (router || self.preset.is_none()) {
            return Err("Enter a model ID.");
        }
        if model.len() > 96 {
            return Err("Use at most 96 characters.");
        }
        if model.starts_with('-')
            || !model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b) || (router && b"/:".contains(&b)))
        {
            return Err(if router {
                "Use letters, digits or . _ - / : without a leading dash."
            } else {
                "Use letters, digits or . _ - without a leading dash."
            });
        }
        Ok(model)
    }
}

const EFFORTS: [&str; 3] = ["low", "medium", "high"];
const EFFORT_FACES: [&str; 3] = ["Low effort", "Medium effort", "High effort"];

#[derive(Default)]
pub(in crate::app) struct Workspace {
    guide: guide::Guide,
    review: session_review::Review,
    beats: beats::Panel,
    calibration: calibration::Reading,
    latency: Option<latency::Proposal>,
    pub(super) preview_peak: Option<f32>,
    tab_ids: [Option<egui::Id>; 4],
    tab_rects: [Option<egui::Rect>; 4],
    /// The switch something dragged is held over, and since when.
    tab_hover: Option<(View, f64)>,
    /// A step of the Suno form opened the browser, which was closed.
    pub(in crate::app) browser_lent: bool,
    view: View,
    save_cloud: bool,
    goal: String,
    threads: Threads,
    external: bool,
    t3_mode: bool,
    handoff: t3::Handoff,
    details: bool,
    pub(super) scope: bool,
    nudge: bool,
    focus: Option<Focus>,
    /// What is selected in the project and can be focused: its name, and its menu parameters.
    selected_parts: Vec<(String, Value)>,
    focus_pick: Option<Value>,
    /// The F10 panel shows the prompt instead of the mix review.
    pub(super) beside: bool,
    grab_keys: bool,
    float: float::Float,
    /// The control in the panel beside the project that has the keys.
    pub(super) beside_keys: Option<egui::Id>,
    /// The workspace switch is drawn as icons (Settings › Appearance › View switch).
    icons: bool,
    copied: Option<(f64, bool)>,
    dictating: bool,
    cli_options: Option<TaskOptions>,
    level_draft: Option<(u32, String, f64)>,
    access: bool,
    /// The button that lets agents edit was pressed.
    allow: bool,
    pending_connections: usize,
    clients: usize,
    probe: Option<Receiver<Result<Value, String>>>,
    last_read: Option<(Instant, Value)>,
    grant: Option<(String, std::time::Instant)>,
    consent: bool,
    task: Option<Task>,
    target: Option<Target>,
    receipts: VecDeque<Receipt>,
    disconnect: Option<u64>,
    current: Option<Target>,
    selected: usize,
    notice: String,
    owner: Option<u32>,
}
impl Workspace {
    pub(super) fn benchmark_view(&mut self, mastering: bool, set: bool) -> bool {
        let target = if mastering { View::Mastering } else { View::Arrangement };
        if set {
            self.view = target;
        }
        self.view == target
    }
    pub(super) fn generation(&self) -> bool {
        self.view == View::Generation
    }
    pub(super) fn full(&self) -> bool {
        matches!(self.view, View::Agents | View::Mastering)
    }
    fn receive(&mut self, ui: &Ui) {
        if let Some(rx) = &self.probe {
            match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(150)),
                result => {
                    self.last_read = Some((Instant::now(), result.ok().and_then(Result::ok).unwrap_or_default()));
                    self.probe = None;
                    self.grant = None;
                }
            }
        }
        self.receive_task(ui);
    }
    fn connection_panel(&mut self, ui: &mut Ui, s: &mut Session, id: Option<u32>) {
        let title = s.source().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("Unsaved project");
        let (ready, state) = if self.preview_peak.is_some() {
            (true, "Demo session · No live agent access".to_owned())
        } else if !self.access {
            (false, "Agents cannot edit projects yet".to_owned())
        } else if self.pending_connections > 0 {
            (false, "Waiting for connection approval in the editor".to_owned())
        } else {
            let plural = if self.clients == 1 { "" } else { "s" };
            (true, format!("Editor ready · {} MCP client{plural}", self.clients))
        };
        let can_check = self.access && self.probe.is_none() && self.task.is_none() && id.is_some();
        let probe = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                composer::state_dot(ui, ready, &state);
                let width = ui.available_width() - 2. * (Action::WIDTH + 4.);
                composer::cut_line(ui, &format!("Tab {} · {title}", id.unwrap_or_default()), width);
                let probe = Action::CheckMcp.draw(ui, can_check).on_disabled_hover_text(if !self.access {
                    "Allow agents to edit projects first"
                } else {
                    "Wait for the current check or task to finish"
                });
                if Action::Connection.draw_toggle(ui, self.details).clicked() {
                    self.details ^= true;
                }
                probe
            })
            .inner;
        // Anything that needs the user is spelled out. A working connection stays behind the button.
        if self.details || !ready || self.external {
            ui.small(&state);
        }
        if !self.access && self.preview_peak.is_none() {
            let allow =
                button(ui, ALLOW).on_hover_text("The same as Settings › Agents and updates › AI agents edit projects");
            show_focus(ui, &allow);
            self.allow |= allow.clicked();
            ui.small("Each task still asks first. Undo works. You can turn this off in Settings.");
        }
        if self.external {
            if self.t3_mode {
                if self.access && self.preview_peak.is_none() {
                    self.handoff.draw(ui);
                } else {
                    self.handoff.clear_approval();
                }
            } else {
                self.copy_config(ui);
            }
        }
        if probe.clicked()
            && let Ok(info) = s.execute("project.info", &json!({}))
        {
            let mut bytes = [0; 16];
            if getrandom::fill(&mut bytes).is_err() {
                self.notice = "Could not create probe key".into();
                return;
            }
            let key = format!("{:032x}", u128::from_le_bytes(bytes));
            let payload = json!({"op":"connection_probe","task_key":key,"target":{"project":id,"identity":info["project_id"],"editor":info["editor_instance"],"source":info["source"]}});
            let (tx, rx) = channel();
            if std::thread::Builder::new()
                .name("studio-probe".into())
                .spawn(move || {
                    let _ = tx.send(review(payload));
                })
                .is_ok()
            {
                self.last_read = None;
                self.target = id.map(|tab| (tab, s.studio_identity()));
                self.probe = Some(rx);
                self.grant = Some((key, Instant::now()));
                ui.ctx().request_repaint();
            }
        }
        if self.probe.is_some() {
            ui.small("Reading local MCP…");
        } else if let Some((at, result)) = &self.last_read {
            let editor =
                if result["checked"] == true { "Tab verified" } else { "Read failed · Check approval or tab" };
            let sources = result["files"]
                .as_u64()
                .map_or_else(|| "Sources unavailable".to_string(), |n| format!("{n} local takes"));
            ui.small(format!("{editor} · {sources} · {}s ago", at.elapsed().as_secs()));
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
    }
    fn draft_current(&self, s: &Session) -> bool {
        self.level_draft.as_ref().is_none_or(|(id, name, db)| {
            live_rows::tracks(s.project()).any(|t| t.id.0 == *id && !t.mute && t.name == *name && t.db == *db)
        })
    }

    pub(super) fn reset_cli_options(&mut self) {
        self.cli_options = None;
        self.consent = false;
    }

    fn chain(&mut self, ui: &mut Ui, s: &mut Session, studio: &mut studio::Studio) {
        section_heading(ui, "Signal chain");
        let Some(main) = s.project().main_channel() else { return };
        if main.devices.is_empty() {
            ui.label("Choose a processor to add it to Main.");
        }
        self.selected = self.selected.min(main.devices.len().saturating_sub(1));
        egui::ScrollArea::vertical().id_salt("main-chain").max_height(ui.available_height() * 0.48).show(ui, |ui| {
            for (index, d) in main.devices.iter().enumerate() {
                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        if check_box(ui, "On", d.enabled).clicked() {
                            studio.insert = Some((
                                "device.setEnabled",
                                json!({"track":"main","device":index,"enabled":!d.enabled}),
                            ));
                        }
                        if choice_word(ui, &format!("{:02}   {}", index + 1, d.name), &d.name, self.selected == index)
                            .clicked()
                        {
                            self.selected = index;
                        }
                    })
                });
            }
        });
        ui.separator();
        studio.builtins(ui, TrackId::MAIN.0);
    }
    fn parameters(&mut self, ui: &mut Ui, s: &mut Session, studio: &mut studio::Studio) {
        let index = self.selected;
        section_heading(ui, "Parameters");
        live_rows::show_parameters(ui, s, index, studio);
    }
}
fn section_heading(ui: &mut Ui, title: &str) {
    ui.horizontal_wrapped(|ui| section_mark(ui, title));
}
fn section_mark(ui: &mut Ui, title: &str) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(3., 15.), egui::Sense::hover());
    ui.painter().rect_filled(r, 1., crate::kit::element::accent_ink());
    ui.strong(title);
}
fn meter(ui: &mut Ui, fraction: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(8.), 6.), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2., ui.visuals().extreme_bg_color);
    let mut active = rect;
    active.max.x = rect.min.x + rect.width() * fraction.clamp(0., 1.);
    ui.painter().rect_filled(active, 2., crate::kit::element::accent_ink());
}
mod transport;
use transport::strip;
fn workspace_columns(width: f32) -> usize {
    // Each pane needs room for its input fields, action row and gutter.
    (width / 370.).floor().clamp(1., 3.) as usize
}

/// Page Down and Page Up move the scroll area that `ui` is in.
pub(super) fn page_keys(ui: &mut Ui) {
    if ui.ctx().text_edit_focused() {
        return;
    }
    let pages = ui.input_mut(|i| {
        i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::PageDown) as f32
            - i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::PageUp) as f32
    });
    if pages != 0. {
        let clip = ui.clip_rect();
        ui.scroll_to_rect(clip.translate(egui::vec2(0., pages * clip.height() * 0.85)), Some(egui::Align::Min));
    }
}

fn workspace_sections(ui: &mut Ui, view: View, mut draw: impl FnMut(&mut Ui, usize)) {
    let height = ui.available_height().max(320.);
    // Scrollbar visibility can change between frames. Base the breakpoints on the viewport.
    let columns = workspace_columns(ui.available_width());
    let layout = egui::Layout::top_down(egui::Align::Min);
    ui.with_layout(layout, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8., 6.);
        egui::ScrollArea::vertical().id_salt(("studio-page", view)).auto_shrink([false, false]).show(ui, |ui| {
            page_keys(ui);
            for first in (0..3).step_by(columns) {
                if first > 0 {
                    ui.separator();
                }
                let count = columns.min(3 - first);
                let gap = ui.spacing().item_spacing.x;
                let width = ui.available_width();
                let pane = ((width - gap * (count - 1) as f32) / count as f32).max(1.);
                let origin = ui.available_rect_before_wrap().min;
                let mut used = 0_f32;
                for offset in 0..count {
                    let section = first + offset;
                    let pos = origin + egui::vec2(offset as f32 * (pane + gap), 0.);
                    // Bound nested lists to one viewport, but let forms grow the page vertically.
                    let rect = egui::Rect::from_min_size(pos, egui::vec2(pane, height));
                    let pad = if pane >= 360. { 10. } else { 6. };
                    let panel = ui.painter().add(egui::Shape::Noop);
                    let mut child = ui.new_child(
                        egui::UiBuilder::new().id_salt((view, section)).layout(layout).max_rect(rect.shrink(pad)),
                    );
                    // Only oversized single controls (e.g. a long file name) need local horizontal scrolling.
                    egui::ScrollArea::horizontal().auto_shrink([false, true]).show(&mut child, |ui| {
                        draw(ui, section);
                        if let Some(id) = ui.memory(|m| m.focused())
                            && let Some(response) = ui.ctx().read_response(id)
                            && response.gained_focus()
                            && ui.min_rect().contains(response.rect.center())
                        {
                            ui.scroll_to_rect(response.rect, None);
                        }
                    });
                    let min_height = if columns == 3 { height - gap } else { 0. };
                    let panel_height = (child.min_rect().height() + 2. * pad).max(min_height);
                    let bounds = egui::Rect::from_min_size(pos, egui::vec2(pane, panel_height));
                    let surface = ui.visuals().panel_fill;
                    let ink = ui.visuals().text_color();
                    let fill = surface.lerp_to_gamma(ink, if section == 0 { 0.055 } else { 0.035 });
                    ui.painter().set(panel, egui::Shape::rect_filled(bounds, 10., fill));
                    ui.painter().rect_stroke(
                        bounds,
                        10.,
                        egui::Stroke::new(1., surface.lerp_to_gamma(ink, 0.12)),
                        egui::StrokeKind::Inside,
                    );
                    used = used.max(panel_height);
                }
                ui.allocate_space(egui::vec2(width, used));
            }
        });
    });
}

const TABS: [(View, &str); 4] = [
    // The editor with both its views. The switch at its right end says which one shows.
    (View::Arrangement, "Editor"),
    (View::Generation, "Suno"),
    (View::Agents, "Agents"),
    (View::Mastering, "Mastering"),
];

use super::studio::show_focus;

impl crate::app::App {
    /// Opens the Suno view, where every draft is made. The editor's panels stay as they are.
    pub(in crate::app) fn open_studio_create(&mut self, ctx: &Context, audio_id: Option<&str>) {
        self.engineer.open_workspace(ctx, View::Generation);
        if let Some(id) = audio_id {
            let _ = self.engineer.studio.create_from_browser(id, "", "create");
        }
        ctx.request_repaint();
    }

    pub(in crate::app) fn studio_navigation(&mut self, ui: &mut Ui, project: &str, timing: &str) {
        let projects = &self.projects;
        self.engineer.workspace.threads.retain(|(tab, identity)| {
            projects.get(suhina_session::ProjectId(tab)).is_some_and(|s| s.studio_identity() == identity)
        });
        self.engineer.workspace.icons = self.settings.view.view_icons;
        self.engineer.navigation(ui, project, timing);
        self.hover_workspace(ui.ctx());
        self.setup_guide(ui);
        self.show_beat_grid(ui);
        if self.engineer.workspace.take_float_click() {
            self.toggle_float_prompt(ui.ctx());
        }
        if std::mem::take(&mut self.engineer.workspace.allow) && !self.settings.agents {
            self.settings.agents = true;
            self.settings_changed = true;
        }
        if std::mem::take(&mut self.engineer.workspace.save_cloud) {
            self.save_to_cloud();
        }
        if !self.engineer.full() || self.projects.len() < 2 || self.dialog_holds_actions() {
            return;
        }
        // The normal project bar is inside the Arrangement layout. Reuse its switch command
        // and Ctrl+Tab chooser here, without adding a second close/unsaved-changes path.
        if !ui.ctx().text_edit_focused() {
            let direction = ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Tab) {
                    Some("project.previous")
                } else if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Tab) {
                    Some("project.next")
                } else {
                    None
                }
            });
            if let Some(action) = direction {
                self.do_action(action, &mut Vec::new());
            }
        }
        let mut selected = None;
        egui::Panel::top("studio-projects").min_size(42.).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
            egui::ScrollArea::horizontal().id_salt("studio-project-scroll").show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 26.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        for id in self.projects.ids() {
                            let name = self.projects.name(id).unwrap_or("Untitled");
                            let active = Some(id) == self.projects.active();
                            let label = format!("Tab {} · {name}", id.0);
                            let response =
                                choice_word(ui, &label, &label, active).on_hover_text("Switch project (Ctrl+Tab)");
                            show_focus(ui, &response);
                            if response.clicked() && !active {
                                selected = Some(id);
                            }
                        }
                    },
                );
            });
        });
        if let Some(id) = selected {
            self.run(&crate::kit::widgets::Action::new("project.switch", json!({"project":id.0})));
            self.engineer.check_task_target(self.studio_target(), self.settings.agents);
        }
    }
}

impl crate::app::App {
    /// Something dragged and held over the Editor's or Suno's switch opens that view, so a clip, a
    /// browser row or a file can be let go there.
    fn hover_workspace(&mut self, ctx: &Context) {
        let w = &self.engineer.workspace;
        let carrying =
            self.browser.drag.is_some() || self.carrying_clip(ctx) || ctx.input(|i| !i.raw.hovered_files.is_empty());
        let over = (carrying && !self.dialog_holds_actions() && !self.settings_open)
            .then(|| self.drag_pointer(ctx))
            .flatten()
            .and_then(|at| {
                let mut tabs = TABS.iter().zip(w.tab_rects);
                tabs.find(|(_, rect)| rect.is_some_and(|rect| rect.contains(at))).map(|((view, _), _)| *view)
            })
            .filter(|view| *view != w.view && matches!(view, View::Arrangement | View::Generation));
        let Some(view) = over else {
            self.engineer.workspace.tab_hover = None;
            return;
        };
        let now = ctx.input(|i| i.time);
        let since = match w.tab_hover {
            Some((known, since)) if known == view => since,
            _ => now,
        };
        if now - since < crate::app::SWITCH_HOVER {
            self.engineer.workspace.tab_hover = Some((view, since));
            ctx.request_repaint_after(Duration::from_secs_f64(crate::app::SWITCH_HOVER / 4.));
            return;
        }
        self.engineer.workspace.tab_hover = None;
        self.engineer.open_workspace(ctx, view);
    }
}

impl Engineer {
    pub(in crate::app) fn studio_keyboard(&self, ctx: &Context) -> bool {
        self.studio_enabled
            && (self.full()
                || self.creating()
                || ctx.memory(|m| m.focused()).is_some_and(|id| {
                    self.workspace.tab_ids.contains(&Some(id)) || self.workspace.beside_keys == Some(id)
                }))
    }

    /// A person hears and edits the demo where every project is edited. An agent's request opens the
    /// mastering `review`, which its next commands act on.
    pub(super) fn show_demo(&mut self, ctx: &Context, review: bool) {
        if review {
            self.open_workspace(ctx, View::Mastering);
        } else {
            self.show_arrangement();
        }
        self.studio.refresh_plugins = false;
    }
    fn open_workspace(&mut self, ctx: &Context, page: View) {
        if visible(ctx) {
            toggle(ctx);
        }
        self.workspace.view = page;
        self.workspace.consent = false;
        if page == View::Mastering {
            self.studio.refresh_plugins = true;
            self.studio.filter.clear();
        }
    }
    pub(in crate::app) fn connection_state(&mut self, enabled: bool, pending: usize, clients: usize) {
        self.studio.editor_access(enabled, pending);
        let w = &mut self.workspace;
        w.access = enabled;
        w.pending_connections = pending;
        w.clients = clients;
        if !enabled {
            w.grant = None;
            w.consent = false;
            w.last_read = None;
        }
    }
    pub(in crate::app) fn consume_task(&mut self, key: &str, active: Option<Target>, connection: u64) -> bool {
        let w = &mut self.workspace;
        if (w.task.is_some() || w.probe.is_some())
            && w.target.is_some()
            && w.target == active
            && w.grant.take_if(|(expected, issued)| expected == key && issued.elapsed().as_secs() < 220).is_some()
        {
            if let Some(task) = &mut w.task {
                task.connection = Some(connection);
            }
            true
        } else {
            false
        }
    }

    pub(super) fn mastering_open(&self) -> bool {
        self.workspace.view == View::Mastering
    }
    pub(in crate::app) fn creating(&self) -> bool {
        self.studio_enabled && self.workspace.generation()
    }
    pub(in crate::app) fn full(&self) -> bool {
        self.workspace.full()
    }
    pub(in crate::app) fn show_arrangement(&mut self) {
        self.workspace.view = View::Arrangement;
        self.workspace.consent = false;
    }
    pub(in crate::app) fn navigation(&mut self, ui: &mut Ui, project: &str, timing: &str) {
        if !self.studio_enabled {
            return;
        }
        let task_row = self.workspace.task.is_some() && ui.available_width() < 810.;
        egui::Panel::top("studio-nav").min_size(if task_row { 72. } else { 42. }).show(ui, |ui| {
            crate::kit::keys::bar(ui.ctx(), ui.max_rect());
            ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
            egui::ScrollArea::horizontal().id_salt("studio-tabs").show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 26.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        let mut focus = None;
                        if !ui.ctx().text_edit_focused() {
                            let current = ui
                                .memory(|m| m.focused())
                                .and_then(|id| self.workspace.tab_ids.iter().position(|entry| *entry == Some(id)));
                            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F6)) {
                                focus = Some(self.workspace.view);
                            } else if let Some(index) = current {
                                let (left, right) = ui.input_mut(|i| {
                                    (
                                        i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                                        i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
                                    )
                                });
                                if left != 0 || right != 0 {
                                    let next =
                                        (index + TABS.len() + right % TABS.len() - left % TABS.len()) % TABS.len();
                                    if let Some(&(page, _)) = TABS.get(next) {
                                        focus = Some(page);
                                        self.open_workspace(ui.ctx(), page);
                                    }
                                }
                            }
                        }
                        for (index, (page, title)) in TABS.into_iter().enumerate() {
                            let on = self.workspace.view == page;
                            // The browser and the form have a "Suno" of their own.
                            let name = if page == View::Generation { "Suno view" } else { title };
                            let response = if self.workspace.icons {
                                super::studio::page_icon(ui, name, on)
                            } else {
                                choice_word(ui, title, name, on)
                            }
                            .on_hover_text(if page == View::Generation {
                                format!("{title} · the whole song form (F7) · F6 focuses workspaces")
                            } else {
                                format!("{title} · F6 focuses workspaces, Left and Right switch them")
                            });
                            if let Some(id) = self.workspace.tab_ids.get_mut(index) {
                                *id = Some(response.id);
                            }
                            if let Some(rect) = self.workspace.tab_rects.get_mut(index) {
                                *rect = Some(response.rect);
                            }
                            if focus == Some(page) {
                                response.request_focus();
                            }
                            if response.has_focus() {
                                ui.memory_mut(|m| {
                                    m.set_focus_lock_filter(
                                        response.id,
                                        egui::EventFilter { horizontal_arrows: true, ..Default::default() },
                                    )
                                });
                            }
                            show_focus(ui, &response);
                            if response.clicked() {
                                self.open_workspace(ui.ctx(), page);
                            }
                        }
                        if self.workspace.view == View::Arrangement {
                            self.workspace.float_launcher(ui);
                            let grid = choice_word(ui, "Beat grid", "Beat grid", self.workspace.beats.open)
                                .on_hover_text("Review attacks before splitting stems");
                            show_focus(ui, &grid);
                            if grid.clicked() {
                                self.workspace.beats.open ^= true;
                            }
                        }
                        self.workspace.guide.launcher(ui);
                        if crate::app::account::enabled() {
                            let save = choice_word(ui, "Save to Cloud", "Save to Cloud", false)
                                .on_hover_text("Review the saved project, then upload a separate cloud copy");
                            show_focus(ui, &save);
                            self.workspace.save_cloud |= save.clicked();
                        }
                        if !task_row {
                            self.workspace.task_button(ui);
                        }
                        if ui.available_width() > 180. {
                            ui.separator();
                            ui.small(timing);
                            let rect = ui.available_rect_before_wrap();
                            crate::kit::widgets::text_in(
                                ui.painter(),
                                rect,
                                egui::Align2::LEFT_CENTER,
                                project,
                                crate::kit::theme::ui_font(crate::kit::theme::TEXT),
                                ui.visuals().strong_text_color(),
                            );
                            ui.allocate_rect(rect, egui::Sense::hover()).on_hover_text(project);
                        }
                    },
                );
            });
            if task_row {
                ui.horizontal(|ui| self.workspace.task_button(ui));
            }
        });
    }
    /// The prompt and everything about it, in Agents and beside the project.
    pub(super) fn agent_column(&mut self, ui: &mut Ui, s: &mut Session, id: Option<u32>) {
        self.workspace.mode_bar(ui);
        self.workspace.connection_panel(ui, s, id);
        if self.workspace.external {
            ui.separator();
            self.workspace.task_panel(ui, id.map(|tab| (tab, s.studio_identity())));
            return;
        }
        self.thread_bar(ui);
        let name = self.prompt_card(ui, s, id, false);
        self.status_row(ui, true);
        self.workspace.scope_note(ui, name);
        self.workspace.task_panel(ui, id.map(|tab| (tab, s.studio_identity())));
    }
    /// The request and what sends it, wherever it is drawn. The provider it goes to.
    fn prompt_card(&mut self, ui: &mut Ui, s: &mut Session, id: Option<u32>, compact: bool) -> &'static str {
        self.poll_status(ui);
        let provider = self.provider;
        let mut agent = composer::Agent {
            provider: &mut self.provider,
            locked: self.waiting.is_some(),
            status: self.status.as_ref(),
            compact,
        };
        self.workspace.control(ui, s, id, &mut agent);
        let name = agent.name();
        if self.provider != provider {
            self.consent = false;
        }
        name
    }
    pub(super) fn full_page(&mut self, ui: &mut Ui, s: &mut Session, id: Option<u32>) -> bool {
        if self.workspace.owner != id {
            self.workspace.owner = id;
            self.workspace.probe = None;
            self.workspace.last_read = None;
            self.workspace.grant = None;
            self.workspace.selected = 0;
            self.workspace.consent = false;
            self.workspace.notice.clear();
            self.studio.notice.clear();
        }
        let mut changed = strip(ui, s, &mut self.workspace);
        if s.arrangement_versions().1.is_some() {
            ui.label("Return to Current in F10 to resume editing.");
            return changed;
        }
        ui.add_space(6.);
        let view = self.workspace.view;
        let demo = self.demo.active(id, s);
        workspace_sections(ui, view, |ui, section| match (view, section) {
            (View::Mastering, 0) if demo => {
                self.assistant.poll(s, &mut self.master);
                changed |= self.assistant.demo_panel(ui, s, &mut self.master);
                ui.small("All audio and analysis stay on this computer.");
            }
            (View::Mastering, 1) if demo => {
                let position = if self.assistant.locked() {
                    self.master.cursor() * 132. / (60. * 64.)
                } else {
                    s.player().map_or(0., |p| p.monitor().beat() / 64.)
                };
                self.demo.stems(ui, position as f32);
            }
            (View::Mastering, 2) if demo => {
                ui.heading("Listening notes");
                ui.label("Listen for the space between the kick and the bass. Then follow the hi-hats as the groove changes.");
                ui.separator();
                ui.strong("What changes");
                ui.label("The preview cuts 2 dB at 200 Hz and lifts the high shelf by 3 dB at 5 kHz.");
                ui.label("Both sides play at matched loudness. The level correction stays out of the saved mix.");
                ui.separator();
                ui.heading("Main");
                if let Some(main) = s.project().main_channel() {
                    if main.devices.is_empty() {
                        ui.label("Original · no processing");
                    }
                    for d in &main.devices {
                        ui.label(&d.name);
                    }
                }
                ui.small("Original music · CC0 · synthesized locally");
            }
            (View::Agents, 0) => {
                self.agent_column(ui, s, id);
            }
            (View::Agents, 1) => {
                section_heading(ui, "Project tracks");
                egui::ScrollArea::vertical().id_salt("studio-tracks").show(ui, |ui| {
                    for track in live_rows::tracks(s.project()) {
                        ui.horizontal(|ui| {
                            composer::cut_line(ui, &track.name, ui.available_width() - 72.);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                note(ui, &format!("{:.1} dB", track.db));
                            });
                        })
                        .response
                        .on_hover_text(format!("Track {} · Fader level", track.id.0));
                        meter(ui, ((track.db + 60.) / 66.) as f32);
                        let plural = if track.clips == 1 { "" } else { "s" };
                        let mute = if track.mute { " · Muted" } else { "" };
                        let solo = if track.solo { " · Solo" } else { "" };
                        ui.small(format!("{} clip{plural}{mute}{solo}", track.clips));
                        ui.separator();
                    }
                });
            }
            (View::Agents, 2) => {
                section_heading(ui, "Mix review");
                changed |= self.mix_review(ui, s, self.identity, false);
            }
            (View::Mastering, 0) => {
                self.assistant.poll(s, &mut self.master);
                self.workspace.audio_panel(ui, s, id);
                self.master.panel(ui, s, self.assistant.locked());
                self.workspace.chain(ui, s, &mut self.studio);
            }
            (View::Mastering, 1) => {
                self.workspace.parameters(ui, s, &mut self.studio);
            }
            (View::Mastering, 2) => {
                changed |= self.assistant.panel(ui, s, &mut self.master);
                section_heading(ui, "Plug-in library");
                self.health.draw(ui);
                self.studio.hosted(ui, TrackId::MAIN.0);
            }
            _ => {}
        });
        changed
    }
}

#[cfg(test)]
#[path = "workspaces_tests.rs"]
mod tests;
