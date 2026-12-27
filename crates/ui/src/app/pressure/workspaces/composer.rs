// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The prompt card: a request, the provider and its options, the approval and the button that
//! sends it. The mix review uses the same card.
use super::super::studio::Action;
use super::*;
use crate::kit::{element, widgets};
use egui::{Role, WidgetInfo};

/// Below this width the pickers take two rows.
const ONE_ROW: f32 = 330.;
/// Below this width the approval and the buttons take two rows.
const ACTIONS_ROW: f32 = 264.;
/// The height of an icon button.
pub(in crate::app::pressure) const ICON_ROW: f32 = 26.;
const REQUEST_LIMIT: usize = 1500;
/// The count appears once a request is this long.
const COUNT_FROM: usize = 1200;

/// The provider shared with the mix review, and what the worker last said about each one.
pub(super) struct Agent<'a> {
    pub provider: &'a mut usize,
    pub locked: bool,
    pub status: Option<&'a Value>,
}

impl Agent<'_> {
    pub(super) fn name(&self) -> &'static str {
        PROVIDERS.get(*self.provider).copied().unwrap_or("Codex")
    }
    fn ready(&self) -> bool {
        connected(self.status, self.name())
    }
    /// An older worker would run the request on the whole project.
    fn supports_focus(&self) -> bool {
        self.status.is_some_and(|v| v["focus_options"] == 1)
    }
    fn supports_options(&self) -> bool {
        let capability = if self.name() == "OpenRouter" { "router_task_options" } else { "cli_task_options" };
        self.status.is_some_and(|v| v[capability] == 1)
    }
}

pub(in crate::app::pressure) fn connected(status: Option<&Value>, name: &str) -> bool {
    status.is_some_and(|v| v[name].as_str().is_some_and(|text| text.starts_with("Connected")))
}

/// A rounded box for a request and its controls. Its edge takes the accent while the request has
/// the keys. `id` is the request's.
pub(in crate::app::pressure) fn card<R>(ui: &mut Ui, id: egui::Id, focused: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let look = element::TEXT_INPUT.look();
    let edge = if focused { look.accent() } else { look.border() };
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(egui::Stroke::new(1., edge))
        .corner_radius(8)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = egui::vec2(4., 6.);
            // Rows as tall as the icon buttons, so words and check boxes sit on their middle line.
            ui.spacing_mut().interact_size.y = ICON_ROW;
            // Two cards in one column keep their own send buttons.
            ui.push_id(id, add).inner
        })
        .inner
}

/// Starts a new line of a wrapped row when a button with `text` on it does not fit this one. A
/// button in a scope of its own (`push_id`) does not wrap by itself, and would widen the pane.
pub(in crate::app::pressure) fn wrap_for(ui: &mut Ui, text: &str) {
    let font = crate::kit::theme::ui_font(crate::kit::theme::TEXT_SMALL);
    let room = ui.available_size_before_wrap().x;
    if widgets::text_width(ui, text, font) + 16. > room && room < ui.max_rect().width() {
        ui.end_row();
    }
}

/// A state mark named `label`: filled while `on`, a ring otherwise, so it does not rely on color.
pub(in crate::app::pressure) fn state_dot(ui: &mut Ui, on: bool, label: &str) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(12., ICON_ROW), egui::Sense::hover());
    if on {
        ui.painter().circle_filled(rect.center(), 3.5, element::accent_ink());
    } else {
        ui.painter().circle_stroke(rect.center(), 3.5, egui::Stroke::new(1.5, element::error_ink()));
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
    response.on_hover_text(label);
}

/// One line of words cut to `width`, with all of them for a reader and on hover.
pub(super) fn cut_line(ui: &mut Ui, text: &str, width: f32) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width.max(1.), ICON_ROW), egui::Sense::hover());
    let font = crate::kit::theme::ui_font(crate::kit::theme::TEXT);
    let ink = ui.visuals().text_color();
    let galley = widgets::fitted(ui.painter(), text, font, ink, rect.width());
    let at = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.);
    widgets::paint_text(ui.painter(), at, galley, ink);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    response.on_hover_text(text);
}

/// A drop-down named "`name` `value`" that shows `face`. The index picked, if it is another one.
pub(in crate::app::pressure) fn picker(
    ui: &mut Ui,
    (name, value, face): (&str, &str, &str),
    width: f32,
    tip: &str,
    items: &[&str],
    current: Option<usize>,
) -> Option<usize> {
    let mut picked = None;
    // A cut label takes the room it is offered, not the field's width: offer just that.
    let size = egui::vec2(width.max(1.), ui.spacing().interact_size.y);
    let (_, rect) = ui.allocate_space(size);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut field = ui.new_child(egui::UiBuilder::new().id_salt(name).max_rect(rect).layout(layout));
    // The combo's inner padding is part of the allocated row, even when the label is cut.
    field.spacing_mut().button_padding = egui::vec2(6., 2.);
    let ui = &mut field;
    let combo = combo_box(
        ui,
        egui::ComboBox::from_id_salt(("agent-picker", name)).width(width).selected_text(face).truncate(),
        |ui| {
            for (index, text) in items.iter().enumerate() {
                let item = crate::kit::menu::item(ui, text, current == Some(index));
                show_focus(ui, &item);
                if item.clicked() {
                    ui.close();
                    if current != Some(index) {
                        picked = Some(index);
                    }
                }
            }
        },
    )
    .response;
    combo.widget_info(|| WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), format!("{name} {value}")));
    show_focus(ui, &combo);
    combo.on_hover_text(tip);
    picked
}

impl Workspace {
    fn pick_provider(&mut self, ui: &mut Ui, agent: &mut Agent, width: f32) {
        let name = agent.name();
        let picked = ui
            .add_enabled_ui(!agent.locked, |ui| {
                picker(ui, ("Provider", name, name), width, "Provider", &PROVIDERS, Some(*agent.provider))
            })
            .inner;
        if let Some(index) = picked {
            *agent.provider = index;
            self.reset_cli_options();
        }
    }

    fn pick_effort(&mut self, ui: &mut Ui, width: f32) {
        let Some(options) = &mut self.cli_options else { return };
        let effort = EFFORTS.get(options.effort).copied().unwrap_or_default();
        let face = EFFORT_FACES.get(options.effort).copied().unwrap_or_default();
        if let Some(index) = picker(
            ui,
            ("Live reasoning", effort, face),
            width,
            "Reasoning effort",
            &["Low", "Medium", "High"],
            Some(options.effort),
        ) {
            options.effort = index;
            self.consent = false;
        }
    }

    fn pick_model(&mut self, ui: &mut Ui, name: &str, width: f32) {
        let Some(options) = &mut self.cli_options else { return };
        let choices: Vec<_> = presets(name).iter().copied().map(Some).chain([None]).collect();
        let labels: Vec<_> = choices.iter().map(|preset| model_label(*preset)).collect();
        let shown = model_label(options.preset);
        let tip = format!("{shown} · Availability and cost depend on your account.");
        let current = choices.iter().position(|preset| *preset == options.preset);
        if let Some(preset) =
            picker(ui, ("Live model", shown, shown), width, &tip, &labels, current).and_then(|index| choices.get(index))
        {
            options.preset = *preset;
            self.consent = false;
        }
    }

    /// The provider, and its model and effort when the worker takes them.
    pub(super) fn task_options(&mut self, ui: &mut Ui, agent: &mut Agent) {
        let supported = agent.supports_options();
        if !supported && self.cli_options.is_some() {
            self.reset_cli_options();
        }
        if supported && self.cli_options.is_none() {
            self.consent = false;
            self.cli_options =
                Some(TaskOptions { preset: presets(agent.name()).first().copied(), ..Default::default() });
        }
        let width = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        if !supported {
            ui.horizontal(|ui| self.pick_provider(ui, agent, width.min(130.)));
            if agent.name() == "OpenRouter" {
                ui.small(format!("{ROUTER_DEFAULT} · default reasoning"));
            }
            return;
        }
        if width >= ONE_ROW {
            ui.horizontal(|ui| {
                self.pick_provider(ui, agent, 104.);
                self.pick_model(ui, agent.name(), width - 104. - 112. - 2. * gap);
                self.pick_effort(ui, 112.);
            });
        } else {
            ui.horizontal(|ui| {
                let half = ((width - gap) / 2.).max(1.);
                self.pick_provider(ui, agent, half);
                self.pick_effort(ui, half);
            });
            ui.horizontal(|ui| self.pick_model(ui, agent.name(), width));
        }
        // A provider picked in this frame has no options until the next one.
        let Some(options) = &mut self.cli_options else { return };
        if options.preset.is_none() {
            let field = text_input(
                ui,
                egui::TextEdit::singleline(&mut options.custom)
                    .desired_width(ui.available_width())
                    .hint_text("Custom model ID"),
            );
            field.widget_info(|| WidgetInfo::labeled(Role::TextInput, ui.is_enabled(), "Custom model ID"));
            show_focus(ui, &field);
            if field.changed() {
                self.consent = false;
            }
        }
        if let Err(error) = options.model(agent.name()) {
            ui.label(error);
        }
    }

    pub(super) fn draft_level(&mut self, track: u32, name: String, db: f64) {
        self.level_draft = Some((track, name, db));
        self.goal = format!(
            "Lower track ID {track} by 1 dB relative to its current level. Verify the new level. Leave everything else unchanged."
        );
        self.consent = false;
    }

    fn suggestions(&mut self, ui: &mut Ui, s: &Session) {
        if !self.goal.trim().is_empty() || self.task.is_some() {
            return;
        }
        let only = match &self.focus {
            None => None,
            Some(Focus::Track(track)) => Some(*track),
            Some(_) => return,
        };
        ui.horizontal_wrapped(|ui| {
            let mut choices: Vec<_> = live_rows::tracks(s.project())
                .filter(|t| !t.mute && t.db > -149. && only.is_none_or(|track| t.id.0 == track))
                .collect();
            if let Some(index) = choices.iter().position(|t| Some(t.id) == s.selected_track()) {
                choices[..=index].rotate_right(1);
            }
            for track in choices.into_iter().take(4) {
                let title: String = track.name.chars().take(21).collect();
                let face = format!("−1 dB · {title}");
                wrap_for(ui, &face);
                ui.push_id(track.id.0, |ui| {
                    let b = button(ui, &face).on_hover_text("Draft a level change for this track");
                    show_focus(ui, &b);
                    if b.clicked() {
                        self.draft_level(track.id.0, track.name, track.db);
                    }
                });
            }
        });
    }

    /// Why the request cannot be sent, `None` when it can.
    fn blocked(&self, s: &Session, id: Option<u32>, agent: &Agent, stale: bool) -> Option<&'static str> {
        if self.task.is_some() || self.probe.is_some() {
            Some("Wait for the current check or task to finish")
        } else if !self.access {
            Some("Enable AI agents in Settings")
        } else if !agent.ready() {
            Some("Connect the selected provider first")
        } else if id.is_none() || s.comparing_mix() {
            Some("Return to the current project before editing")
        } else if self.focus_stale(s) {
            Some("Pick the focus again or remove it")
        } else if self.focus.is_some() && !agent.supports_focus() {
            Some("Update pressure-runtime to send a focus, or remove it")
        } else if let Some(error) = self.cli_options.as_ref().and_then(|o| o.model(agent.name()).err()) {
            Some(error)
        } else if stale {
            Some("Review the changed track first")
        } else if self.goal.trim().is_empty() {
            Some("Describe an edit to this project")
        } else if !self.consent {
            Some("Select Allow this task to authorize this request")
        } else {
            None
        }
    }

    pub(super) fn control(&mut self, ui: &mut Ui, s: &mut Session, id: Option<u32>, agent: &mut Agent) {
        self.suggestions(ui, s);
        let request_id = ui.scope_id().with("live-request");
        let focused = ui.memory(|m| m.has_focus(request_id));
        // Taken before the text area draws, so the shortcut never types a line break.
        let submit = focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let mut run = false;
        card(ui, request_id, focused, |ui| {
            self.focus_chip(ui, s);
            let request = text_area(
                ui,
                egui::TextEdit::multiline(&mut self.goal)
                    .id(request_id)
                    .desired_width(ui.available_width())
                    .desired_rows(3)
                    .char_limit(REQUEST_LIMIT)
                    .hint_text("Lower Bass by 1 dB and leave other tracks unchanged"),
            );
            request.widget_info(|| WidgetInfo::labeled(Role::TextInput, ui.is_enabled(), "Live edit request"));
            if std::mem::take(&mut self.grab_keys) {
                request.request_focus();
            }
            if request.changed() {
                self.consent = false;
                self.level_draft = None;
                self.dictating = false;
                self.nudge = false;
            }
            if self.dictating {
                ui.small("Press Win+H, or your system's dictation shortcut, to speak");
            }
            let stale = !self.draft_current(s);
            if let Some((id, track, db)) = &self.level_draft {
                ui.small(format!("{track} (ID {id})   {db:.2} → {:.2} dB", db - 1.));
                if stale {
                    self.consent = false;
                    ui.label("The track changed. Clear this draft and pick the track again.");
                }
            }
            ui.add_enabled_ui(self.task.is_none(), |ui| self.task_options(ui, agent));
            let count = self.goal.chars().count();
            let counted = count >= COUNT_FROM;
            let mut dictate = false;
            let mut blocked = None;
            let mut actions = |ui: &mut Ui, w: &mut Self| {
                blocked = w.blocked(s, id, agent, stale);
                let name = format!("Run with {}", agent.name());
                let tip = format!("{name} ({})", crate::settings::keymap::shown("Ctrl+Enter"));
                let send = Action::Send
                    .draw_named(ui, blocked.is_none(), &name, &tip)
                    .on_disabled_hover_text(blocked.unwrap_or_default());
                run = blocked.is_none() && (send.clicked() || submit);
                if !w.goal.is_empty() && w.task.is_none() && Action::ClearDraft.draw(ui, true).clicked() {
                    w.level_draft = None;
                    w.goal.clear();
                    w.consent = false;
                    run = false;
                }
                dictate = Action::Dictate.draw(ui, true).clicked();
                w.focus_picker(ui);
                if counted {
                    note(ui, &format!("{count} / {REQUEST_LIMIT}"));
                }
            };
            let right = egui::Layout::right_to_left(egui::Align::Center);
            if ui.available_width() < ACTIONS_ROW + if counted { 70. } else { 0. } {
                self.approval(ui, agent.name());
                let size = egui::vec2(ui.available_width(), ICON_ROW);
                ui.allocate_ui_with_layout(size, right, |ui| actions(ui, self));
            } else {
                ui.horizontal(|ui| {
                    self.approval(ui, agent.name());
                    ui.with_layout(right, |ui| actions(ui, self));
                });
            }
            self.nudge = blocked.is_some() && (self.nudge || submit);
            let outdated = self.focus.is_some() && agent.ready() && !agent.supports_focus();
            if let Some(reason) = blocked.filter(|_| self.nudge || s.comparing_mix() || outdated) {
                ui.small(reason);
            }
            if dictate {
                request.request_focus();
                self.dictating = true;
            }
        });
        if run {
            self.consent = false;
            if let Some(tab) = id {
                match self.start_task(s, tab, agent.name()) {
                    Ok(()) => ui.ctx().request_repaint(),
                    Err(error) => self.notice = error,
                }
            }
        }
    }

    fn approval(&mut self, ui: &mut Ui, name: &str) {
        let consent = check_box(ui, "Allow this task", self.consent);
        show_focus(ui, &consent);
        if consent.clicked() {
            self.consent = !self.consent;
        }
        consent.on_hover_text(task_scope(name));
    }

    /// What the approval covers: always who receives the data and what it costs, the rest on
    /// request.
    pub(super) fn scope_note(&self, ui: &mut Ui, name: &str) {
        ui.small(format!("Sends mix data to {name} · Uses plan or credits"));
        if self.scope {
            ui.small(task_scope(name));
            if self.focus.is_some() {
                ui.small(
                    "A focus limits what can change. The project's tracks and clips are still shared to place it.",
                );
            }
        }
    }
}

fn task_scope(name: &str) -> String {
    format!(
        "{name} receives your request, track and device names, levels and clip timing. Only this project can change, by 12 edits at most. Cancel stops future edits and keeps completed ones."
    )
}
