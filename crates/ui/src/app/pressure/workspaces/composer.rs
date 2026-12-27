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
/// The widest suggestion, so a long track name leaves room for others.
const SUGGESTION: f32 = 200.;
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
/// the keys and the field's hover edge under the pointer. A click beside the controls goes to the
/// request. `id` is the request's.
pub(in crate::app::pressure) fn card<R>(ui: &mut Ui, id: egui::Id, focused: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    // It takes clicks but not the keys: Tab goes from control to control.
    let area = egui::UiBuilder::new().id_salt((id, "card")).sense(egui::Sense::CLICK);
    ui.scope_builder(area, |ui| {
        let area = ui.response();
        let hot = ui.is_enabled() && area.contains_pointer();
        let edge = if focused {
            element::TEXT_INPUT.look().accent()
        } else {
            element::TEXT_INPUT.builder().pointer(hot, false, false).look().border()
        };
        let inner = egui::Frame::new()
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
            .inner;
        // After the request is drawn, which lets go of the keys on a click elsewhere.
        if ui.is_enabled() && area.clicked() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        inner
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
/// Opened from the keyboard, its list starts on the current choice and gives the keys back.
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
    let opened = ui.scope_id().with("opened-by-keys");
    let within = ui.scope_id().with("keys-in-list");
    let shown = combo_box(
        ui,
        egui::ComboBox::from_id_salt(("agent-picker", name)).width(width).selected_text(face).truncate(),
        |ui| {
            let start = ui.data_mut(|d| d.remove_temp::<bool>(opened)).is_some();
            let mut keys = false;
            for (index, text) in items.iter().enumerate() {
                let item = crate::kit::menu::item(ui, text, current == Some(index));
                if start && index == current.unwrap_or(0) {
                    item.request_focus();
                }
                keys |= item.has_focus();
                show_focus(ui, &item);
                if item.clicked() {
                    ui.close();
                    if current != Some(index) {
                        picked = Some(index);
                    }
                }
            }
            if keys {
                ui.data_mut(|d| d.insert_temp(within, true));
            }
        },
    );
    let (open, combo) = (shown.inner.is_some(), shown.response);
    // The list takes them once it is laid out, in the next frame.
    if combo.clicked() && combo.has_focus() && egui::Popup::is_id_open(ui.ctx(), combo.id.with("popup")) {
        ui.data_mut(|d| d.insert_temp(opened, true));
        ui.ctx().request_repaint();
    }
    // A pick or Escape closed the list the keys were in.
    if (!open || picked.is_some()) && ui.data_mut(|d| d.remove_temp::<bool>(within)).is_some() {
        combo.request_focus();
    }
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
                picker(
                    ui,
                    ("Provider", name, name),
                    width,
                    &format!("Provider · {name}"),
                    &PROVIDERS,
                    Some(*agent.provider),
                )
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
            &format!("Reasoning effort · {effort}"),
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
            // Beside a track of the same name, the ID the draft names tells them apart.
            let names: Vec<_> = choices.iter().map(|t| t.name.clone()).collect();
            let font = crate::kit::theme::ui_font(crate::kit::theme::TEXT_SMALL);
            const ACTION: &str = "−1 dB · ";
            for track in choices.into_iter().take(4) {
                let twin = names.iter().filter(|n| **n == track.name).count() > 1;
                let id = if twin { format!(" (ID {})", track.id.0) } else { String::new() };
                let full = format!("{ACTION}{}{id}", track.name);
                // Cut in the middle: long names often differ at their end.
                let taken = 16. + widgets::text_width(ui, &format!("{ACTION}{id}"), font.clone());
                let room = (ui.max_rect().width().min(SUGGESTION) - taken).max(1.);
                let (name, _) = crate::kit::table::middle_cut(ui.painter(), &track.name, &font, room);
                let face = format!("{ACTION}{name}{id}");
                wrap_for(ui, &face);
                ui.push_id(track.id.0, |ui| {
                    let b = crate::kit::controls::button_named(ui, &face, &full)
                        .on_hover_text(format!("{full}\nDrafts a level change. Nothing is sent."));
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
            // How to narrow a task is said while the request is empty. A draft keeps the scope alone.
            if self.focus.is_none() && !self.goal.trim().is_empty() {
                ui.small("Whole project").on_hover_text(format!(
                    "Right-click a track, clip or device and choose {} to limit the task.",
                    focus::ENTRY
                ));
            } else {
                self.focus_chip(ui, s);
            }
            let request = text_area(
                ui,
                egui::TextEdit::multiline(&mut self.goal)
                    .id(request_id)
                    .desired_width(ui.available_width())
                    .desired_rows(2)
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
            let clearable = !self.goal.is_empty() && self.task.is_none();
            let (mut dictate, mut cleared, mut dead) = (false, false, false);
            let mut blocked = None;
            // From left to right as they look, so Tab ends on the button that sends.
            let mut actions = |ui: &mut Ui, w: &mut Self| {
                if counted {
                    note(ui, &format!("{count} / {REQUEST_LIMIT}"));
                }
                w.focus_picker(ui);
                dictate = Action::Dictate.draw(ui, true).clicked();
                if clearable && Action::ClearDraft.draw(ui, true).clicked() {
                    keep_for_undo(ui, request_id, &w.goal);
                    w.level_draft = None;
                    w.goal.clear();
                    w.consent = false;
                    cleared = true;
                }
                blocked = w.blocked(s, id, agent, stale);
                let name = format!("Run with {}", agent.name());
                let tip = format!("{name} ({})", crate::settings::keymap::shown("Ctrl+Enter"));
                let send = Action::Send
                    .draw_named(ui, blocked.is_none(), &name, &tip)
                    .on_disabled_hover_text(blocked.unwrap_or_default());
                run = blocked.is_none() && (send.clicked() || submit);
                dead = blocked.is_some()
                    && ui.rect_contains_pointer(send.rect)
                    && ui.input(|i| i.pointer.primary_clicked());
            };
            let gap = ui.spacing().item_spacing.x;
            let buttons = if clearable { 4. } else { 3. };
            let counter = if counted { 70. } else { 0. };
            let taken = buttons * (Action::WIDTH + gap) - gap + counter;
            let mut at_right = |ui: &mut Ui, w: &mut Self| {
                let space = (ui.available_width() - taken).max(0.);
                ui.add_space(space);
                actions(ui, w);
            };
            if ui.available_width() < ACTIONS_ROW + counter {
                self.approval(ui, agent.name());
                ui.horizontal(|ui| at_right(ui, self));
            } else {
                ui.horizontal(|ui| {
                    self.approval(ui, agent.name());
                    at_right(ui, self);
                });
            }
            self.nudge = blocked.is_some() && (self.nudge || submit || dead);
            let outdated = self.focus.is_some() && agent.ready() && !agent.supports_focus();
            if let Some(reason) = blocked.filter(|_| self.nudge || s.comparing_mix() || outdated) {
                ui.small(reason);
            }
            // The clear button goes with the draft, and would take the keys with it.
            if dictate || cleared {
                request.request_focus();
                self.dictating = dictate;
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

/// Ctrl+Z in the request brings `text` back, however it came there.
fn keep_for_undo(ui: &Ui, request: egui::Id, text: &str) {
    let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), request) else { return };
    let end = egui::text::CCursor::new(text.chars().count());
    let mut undoer = state.undoer();
    undoer.add_undo(&(egui::text::CCursorRange::one(end), text.to_owned()));
    state.set_undoer(undoer);
    state.store(ui.ctx(), request);
}

fn task_scope(name: &str) -> String {
    format!(
        "{name} receives your request, track and device names, levels and clip timing. Only this project can change, by 12 edits at most. Cancel stops future edits and keeps completed ones."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    type State = (Workspace, Session, usize);

    fn harness(goal: &str, width: f32) -> Harness<'static, State> {
        let status = json!({"Codex":"Connected","Claude Code":"Connected","OpenRouter":"Connected",
            "cli_task_options":1,"router_task_options":1,"focus_options":1});
        let mut h = Harness::builder().allow_missing_glyphs().with_size((width, 420.)).build_ui_state(
            move |ui, (w, s, provider): &mut State| {
                w.control(ui, s, Some(1), &mut Agent { provider, locked: false, status: Some(&status) });
            },
            (
                Workspace {
                    access: true,
                    goal: goal.into(),
                    selected_parts: vec![("Bass".into(), json!({"kind":"track","track":1}))],
                    ..Default::default()
                },
                Session::new(suhina_session::blank_project()),
                0,
            ),
        );
        h.run();
        h
    }

    #[test]
    fn tab_goes_through_the_card_as_it_looks_and_ends_on_send() {
        for width in [242., 480.] {
            let mut h = harness("Check faders", width);
            h.state_mut().0.consent = true;
            h.get_by_label("Allow this task").focus();
            h.run();
            let mut left = f32::NEG_INFINITY;
            for label in ["Focus on selection", "Dictate prompt", "Clear draft", "Run with Codex"] {
                h.key_press(egui::Key::Tab);
                h.run();
                let node = h.get_by_label(label);
                let rect = node.rect();
                assert!(node.is_focused(), "{width} {label}");
                assert!(rect.left() > left && rect.right() <= width, "{width} {label} {rect:?}");
                left = rect.left();
            }
        }
    }

    #[test]
    fn a_click_beside_the_controls_writes_and_a_dead_send_says_why() {
        const REASON: &str = "Select Allow this task to authorize this request";
        let mut h = harness("Check faders", 480.);
        let at = h.get_by_label("Run with Codex").rect().center();
        let bare = egui::pos2(h.get_by_label("Allow this task").rect().right() + 40., at.y);
        let click = |h: &mut Harness<'static, State>, at: egui::Pos2| {
            h.hover_at(at);
            h.step();
            h.drag_at(at);
            h.step();
            h.drop_at(at);
            h.run();
        };
        click(&mut h, bare);
        assert!(h.get_by_label("Live edit request").is_focused());
        assert!(h.query_by_label(REASON).is_none());
        click(&mut h, at);
        h.get_by_label(REASON);
        let w = &h.state().0;
        assert!(w.task.is_none() && !w.consent && w.goal == "Check faders");
    }

    #[test]
    fn clearing_keeps_the_keys_and_undo_brings_the_draft_back_unapproved() {
        let mut h = harness("", 480.);
        h.get_by_label("Live edit request").focus();
        h.run();
        h.get_by_label("Live edit request").type_text("Check faders");
        h.run();
        h.state_mut().0.consent = true;
        h.get_by_label("Clear draft").focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert!(h.state().0.goal.is_empty() && h.get_by_label("Live edit request").is_focused());
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run();
        assert!(h.state().0.goal == "Check faders" && !h.state().0.consent);
    }

    #[test]
    fn a_picker_works_from_the_keyboard_and_gives_the_keys_back() {
        let mut h = harness("", 480.);
        h.get_by_label("Live reasoning low").focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert!(h.get_by_label("Low").is_focused(), "the current choice");
        h.key_press(egui::Key::ArrowDown);
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(h.state().0.cli_options.as_ref().unwrap().effort, 1);
        assert!(h.get_by_label("Live reasoning medium").is_focused());
        h.key_press(egui::Key::Enter);
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(h.query_by_label("High").is_none() && h.get_by_label("Live reasoning medium").is_focused());
    }

    #[test]
    fn long_suggestions_stay_inside_and_name_their_own_track_in_full() {
        let long = |end: &str| format!("{} {end}", "WIDE MASTER VOCAL DOUBLE WMWM".repeat(2));
        for scale in [1., 1.25, 1.5] {
            for width in [242., 310., 480.] {
                let mut h = harness("", width);
                h.set_pixels_per_point(scale);
                let mut session = Session::new(crate::demo::demo_project());
                let ids: Vec<_> = live_rows::tracks(session.project()).take(4).map(|t| t.id.0).collect();
                for (id, name) in ids.iter().zip([long("left"), long("right"), "Twin".into(), "Twin".into()]) {
                    session.execute("track.rename", &json!({"track":id,"name":name})).unwrap();
                }
                h.state_mut().1 = session;
                h.run();
                let labels = [
                    format!("−1 dB · {}", long("left")),
                    format!("−1 dB · {}", long("right")),
                    format!("−1 dB · Twin (ID {})", ids[2]),
                    format!("−1 dB · Twin (ID {})", ids[3]),
                ];
                for label in &labels {
                    let rect = h.get_by_label(label).rect();
                    assert!(rect.left() >= 0. && rect.right() <= width, "{scale} {width} {rect:?}");
                }
                assert!(h.get_by_label("Run with Codex").rect().right() <= width);
                h.state_mut().0.consent = true;
                h.get_by_label(&labels[1]).click();
                h.run();
                let w = &h.state().0;
                assert_eq!(w.level_draft.as_ref().map(|d| (d.0, d.1.clone())), Some((ids[1], long("right"))));
                assert!(!w.consent && w.goal.contains(&format!("track ID {} ", ids[1])));
            }
        }
    }
}
