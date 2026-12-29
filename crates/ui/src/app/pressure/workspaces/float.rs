// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The agent prompt floating over the timeline: the same card, draft, focus and approval as the
//! side panel, one at a time. It lies on the track lanes only, so the headers, the ruler, Main
//! and the returns stay free, and opens in the side panel where the lanes have no room for it.
use super::super::studio::Action;
use super::*;
use crate::app::App;
use crate::kit::floating;

const WIDTH: f32 = 480.;
const MARGIN: f32 = 12.;
const PAD: i8 = 8;
/// The lanes it needs: the pickers on one row, and a focused request in full.
const LEAST: egui::Vec2 = egui::vec2(400., 256.);
const NAME: &str = "Agent prompt";
const KEY: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F10);

#[derive(Default)]
pub(super) struct Float {
    open: bool,
    /// Asked for since the last frame: it goes to the side panel if there is no room.
    opening: bool,
    /// The lanes it was drawn on in the last frame.
    shown: Option<egui::Rect>,
    clicked: bool,
}

impl Workspace {
    /// Whether the floating prompt is on screen.
    pub(super) fn floating(&self) -> bool {
        self.float.shown.is_some() && self.view == View::Arrangement
    }

    pub(super) fn float_launcher(&mut self, ui: &mut Ui) {
        let tip = format!("Ask an agent over the timeline ({})", crate::settings::keymap::shown("Ctrl+F10"));
        let choice = choice_word(ui, NAME, NAME, self.float.open).on_hover_text(tip);
        show_focus(ui, &choice);
        self.float.clicked |= choice.clicked();
    }

    pub(super) fn take_float_click(&mut self) -> bool {
        std::mem::take(&mut self.float.clicked)
    }

    /// Enter, Space and the arrows belong to a control in `ui`, not to the project's shortcuts.
    pub(in crate::app::pressure) fn hold_keys(&mut self, ui: &Ui) {
        self.beside_keys = ui.memory(|m| m.focused()).filter(|id| {
            let rect = ui.ctx().read_response(*id).map(|r| r.rect);
            rect.is_some_and(|r| ui.min_rect().contains(r.center())) || composer::list_holds(ui.ctx(), *id)
        });
    }

    /// Closes it and keeps the draft. An approval does not outlive what showed it.
    fn dismiss_float(&mut self, ctx: &Context) {
        self.float = Float::default();
        self.consent = false;
        if let Some(id) = self.beside_keys.take() {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        ctx.request_repaint();
    }

    /// Continues in the side panel's Prompt tab.
    fn dock_float(&mut self, ctx: &Context) {
        self.float = Float::default();
        self.beside = true;
        self.grab_keys = !self.external;
        if !visible(ctx) {
            toggle(ctx);
        }
        ctx.request_repaint();
    }

    /// How the running task or the last one of this thread stands, on a line or two.
    fn float_outcome(&self, ui: &mut Ui, target: Option<Target>) {
        if !self.notice.is_empty() {
            ui.small(&self.notice);
        }
        if let Some((title, detail)) = self.outcome(target) {
            composer::cut_line(ui, &title, ui.available_width());
            if let Some(detail) = detail {
                ui.small(detail);
            }
        }
    }
}

impl Engineer {
    fn float_card(&mut self, ui: &mut Ui, s: &mut Session, id: Option<u32>) {
        let (mut dock, mut close) = (false, false);
        ui.horizontal_top(|ui| {
            let gap = ui.spacing().item_spacing.x;
            let status = ui.available_width() - 2. * (Action::WIDTH + gap);
            ui.allocate_ui_with_layout(
                egui::vec2(status.max(1.), composer::ICON_ROW),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(status.max(1.));
                    self.status_row(ui, true);
                },
            );
            dock = Action::Dock.draw(ui, true).clicked();
            close = Action::Dismiss.draw(ui, true).clicked();
        });
        let provider = self.prompt_card(ui, s, id, true);
        self.workspace.scope_note(ui, provider);
        self.workspace.float_outcome(ui, id.map(|tab| (tab, s.studio_identity())));
        self.workspace.hold_keys(ui);
        // T3 Code and MCP prompts have controls of their own in the panel.
        if dock || self.workspace.external {
            self.workspace.dock_float(ui.ctx());
        } else if close {
            self.workspace.dismiss_float(ui.ctx());
        }
    }
}

impl App {
    /// Its shortcut, and Escape while one of its controls has the keys. Escape closes a list first.
    pub(in crate::app) fn float_prompt_keys(&mut self, ctx: &Context) {
        if self.engineer.studio_enabled && !self.dialog_holds_actions() && ctx.input_mut(|i| i.consume_shortcut(&KEY)) {
            self.toggle_float_prompt(ctx);
        }
        let w = &mut self.engineer.workspace;
        if w.floating()
            && w.beside_keys.is_some()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            w.dismiss_float(ctx);
        }
    }

    pub(super) fn toggle_float_prompt(&mut self, ctx: &Context) {
        let Some(session) = self.session() else { return };
        // The panel holds the comparison, and closing it would end it.
        if session.comparing_mix() || session.arrangement_versions().1.is_some() {
            self.status = crate::app::Status::Hint("Return to Current before prompting an agent".into());
            return;
        }
        let w = &mut self.engineer.workspace;
        if w.view == View::Agents {
            w.grab_keys = !w.external;
            return;
        }
        if w.float.open {
            w.dismiss_float(ctx);
            return;
        }
        w.view = View::Arrangement;
        w.float = Float { open: true, opening: true, ..Default::default() };
        w.notice.clear();
        if visible(ctx) {
            toggle(ctx);
        }
        ctx.request_repaint();
    }

    /// Draws it at the bottom right of the track lanes, clear of the buttons under the last track that
    /// add one. `covered` while a dialog or a drag needs them.
    pub(in crate::app) fn float_prompt(&mut self, ctx: &Context, covered: bool) {
        let room = self.arrangement.lanes_room.take();
        let w = &mut self.engineer.workspace;
        let was_shown = std::mem::take(&mut w.float.shown);
        if !w.float.open {
            return;
        }
        if visible(ctx) {
            // The panel opened meanwhile (F10, a focus): one prompt at a time, on its tab.
            w.beside |= was_shown.is_some();
            w.float = Float::default();
            return;
        }
        if covered || w.view != View::Arrangement {
            return;
        }
        let room = room.filter(|r| r.width() >= LEAST.x && r.height() >= LEAST.y);
        let Some(room) = room.filter(|_| !w.external) else {
            if w.float.opening {
                w.dock_float(ctx);
            }
            return;
        };
        let opened = std::mem::take(&mut w.float.opening);
        w.float.shown = Some(room);
        let id = self.projects.active().map(|p| p.0);
        let Ok(session) = self.projects.session_mut(None) else { return };
        let engineer = &mut self.engineer;
        let inner = WIDTH.min(room.width() - 2. * MARGIN) - 2. * f32::from(PAD);
        let height = room.height() - 2. * MARGIN - 2. * f32::from(PAD);
        floating::area(ctx, egui::Id::unique("float-prompt"), floating::Kind::Own)
            .order(egui::Order::Middle)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(room.max - egui::Vec2::splat(MARGIN))
            .show(ctx, |ui| {
                let fill = ui.visuals().panel_fill.to_opaque();
                egui::Frame::popup(ui.style()).fill(fill).inner_margin(PAD).show(ui, |ui| {
                    ui.set_width(inner);
                    // A long request scrolls instead of growing over the ruler.
                    egui::ScrollArea::vertical()
                        .id_salt("float-prompt-scroll")
                        .max_height(height)
                        .show(ui, |ui| engineer.float_card(ui, session, id));
                });
            });
        if opened {
            // In the next frame: the click that opened it would take the keys away again.
            self.engineer.workspace.grab_keys = true;
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
#[path = "float_tests.rs"]
mod tests;
