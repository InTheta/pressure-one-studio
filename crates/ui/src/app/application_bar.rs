// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Application identity and optional project information in independently positioned groups.

use crate::kit::{theme, widgets};
use crate::settings::view_settings::ViewSettings;
use egui::{Align2, Rect, Sense, Ui};

/// The account button: where the sign-in stands, what is under way, and its tooltip.
pub(super) struct Pill {
    pub state: super::start_panel::AccountState,
    pub busy: Option<&'static str>,
    pub hint: String,
}

/// Which of the bar's own buttons was clicked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Clicked {
    pub settings: bool,
    pub account: bool,
    pub feedback: bool,
}

/// What the button that opens the assistant says.
const ASK: &str = "Ask AI";

/// Below this width the account button is its icon alone.
const PILL_WORDS: f32 = 760.0;

/// The bar's contents in `ui`'s rect, its content box: `style_class` is the bar's element, which
/// the window entered and painted.
pub(super) fn show(
    ui: &mut Ui,
    style_class: &crate::kit::element::Entered,
    settings: ViewSettings,
    project: &str,
    timing: &str,
    account: Option<&Pill>,
) -> Clicked {
    use crate::kit::native_css::row::{self, Bar, Item};
    let mut styled_ui = style_class.ui(ui);
    let ui = &mut *styled_ui;
    let whole = ui.max_rect();
    // The window's buttons, where Suhina draws them (Windows), keep their own room at the right
    // end: they are the system's, like the title bar, and no sheet moves or hides them.
    let custom_controls = crate::kit::platform::current().draws_own_title_bar();
    let controls_width = if custom_controls { 3.0 * CONTROL_WIDTH } else { 0.0 };
    let controls =
        Rect::from_min_max(egui::pos2((whole.right() - controls_width).max(whole.left()), whole.top()), whole.max);
    // Give the project group room for its configured gaps on compact displays.
    let desk_width = if whole.width() < PILL_WORDS { 104. } else { 124. };
    let desk = Rect::from_min_max(
        egui::pos2((controls.left() - desk_width).max(whole.left()), whole.top()),
        egui::pos2(controls.left(), whole.bottom()),
    );
    let clip = style_class.input_clip(whole).intersect(ui.clip_rect());
    let row = desk.shrink2(egui::vec2(0., 3.));
    // The account, left of Settings: a cloud, a dot while signed in, and the state in words.
    let words = account.map(|pill| pill.busy.unwrap_or_else(|| pill.state.text()));
    let pill_width = match words {
        Some(words) if whole.width() >= PILL_WORDS => {
            (widgets::text_width(ui, words, theme::ui_font(theme::TEXT)) + 37.).min(170.)
        }
        Some(_) => 26.,
        None => 0.,
    };
    let pill_rect =
        Rect::from_min_max(egui::pos2((desk.left() - pill_width).max(whole.left()), row.top()), row.left_bottom());
    let report =
        Rect::from_min_max(egui::pos2(pill_rect.left() - 28., row.top()), pill_rect.left_bottom() - egui::vec2(2., 0.))
            .intersect(clip);
    let feedback = if report.is_positive() {
        let painter = ui.painter_at(report);
        let label = "Report a bug or idea";
        let button =
            widgets::button_area(ui, report, egui::Id::unique("pressure-feedback"), label).on_hover_text(label);
        let face = crate::kit::element::BUTTON.attribute("kind", "settings").response(&button).enter();
        let ink = widgets::hover_face(ui, &painter, report, &face, &button, false, 6.);
        drop(face);
        let c = report.center();
        let pen = egui::Stroke::new(1.4, ink);
        let points = [(-7., -6.), (7., -6.), (7., 4.), (0., 4.), (-4., 7.), (-4., 4.), (-7., 4.), (-7., -6.)];
        painter.add(egui::Shape::line(points.map(|(x, y)| c + egui::vec2(x, y)).to_vec(), pen));
        for x in [-3., 0., 3.] {
            painter.circle_filled(c + egui::vec2(x, -1.), 0.9, ink);
        }
        if button.has_focus() {
            painter.rect_stroke(
                report,
                6.,
                egui::Stroke::new(1.5, crate::kit::element::BUTTON.look().accent()),
                egui::StrokeKind::Inside,
            );
        }
        if button.clicked() {
            button.surrender_focus();
            true
        } else {
            false
        }
    } else {
        false
    };
    let body = Rect::from_min_max(whole.min, egui::pos2((pill_rect.left() - 30.).max(whole.left()), whole.bottom()));
    let account_clicked = match account.zip(words) {
        Some((pill, words)) if pill_rect.intersect(clip).is_positive() => {
            let name = format!("Pressure One account: {words}");
            let painter = ui.painter_at(pill_rect.intersect(clip));
            let response =
                widgets::button_area(ui, pill_rect.intersect(clip), ui.scope_id().with("pressure-account"), name)
                    .on_hover_text(&pill.hint);
            let face =
                crate::kit::element::BUTTON.id("account").attribute("kind", "settings").response(&response).enter();
            let ink = widgets::hover_face(ui, &painter, pill_rect, &face, &response, false, 6.);
            drop(face);
            let icon = Rect::from_center_size(pill_rect.left_center() + egui::vec2(14., 0.), egui::Vec2::splat(15.));
            widgets::cloud_icon(&painter, icon, ink);
            if pill.state == super::start_panel::AccountState::SignedIn {
                painter.circle_filled(icon.right_bottom() - egui::vec2(2., 3.), 2.5, crate::kit::element::accent_ink());
            }
            let text = Rect::from_min_max(egui::pos2(icon.right() + 5., pill_rect.top()), pill_rect.max);
            if text.width() > 12. {
                widgets::text_in(&painter, text, Align2::LEFT_CENTER, words, theme::ui_font(theme::TEXT), ink);
            }
            if response.has_focus() {
                let ring = egui::Stroke::new(1.5, crate::kit::element::BUTTON.look().accent());
                painter.rect_stroke(pill_rect, 6., ring, egui::StrokeKind::Inside);
            }
            response.clicked()
        }
        _ => false,
    };
    let settings_rect =
        Rect::from_min_max(row.min + egui::vec2(2., 0.), egui::pos2((row.left() + 28.).min(row.right()), row.bottom()))
            .intersect(clip);
    let prefs_clicked = if settings_rect.is_positive() {
        let painter = ui.painter_at(settings_rect);
        let prefs = widgets::button_area(ui, settings_rect, ui.scope_id().with("pressure-settings"), "Open Settings")
            .on_hover_text("Open Settings");
        let face = crate::kit::element::BUTTON.attribute("kind", "settings").response(&prefs).enter();
        let ink = widgets::hover_face(ui, &painter, settings_rect, &face, &prefs, false, 6.);
        drop(face);
        widgets::settings_icon(&painter, Rect::from_center_size(settings_rect.center(), egui::Vec2::splat(17.)), ink);
        prefs.clicked()
    } else {
        false
    };
    let button = Rect::from_min_max(row.min + egui::vec2(36., 0.), row.max - egui::vec2(6., 0.)).intersect(clip);
    if button.is_positive() {
        let painter = ui.painter_at(button);
        let response = widgets::button_area(ui, button, ui.scope_id().with("pressure-desk"), "Toggle Pressure AI")
            .on_hover_text("Ask AI about the mix, or to edit it (F10)");
        let on = super::pressure::visible(ui.ctx());
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, "Toggle Pressure AI"));
        let face = crate::kit::element::BUTTON
            .attribute("kind", "assistant")
            .attr(crate::kit::element::Checked, on)
            .response(&response)
            .enter();
        let ink = widgets::hover_face(ui, &painter, button, &face, &response, on, 8.0);
        drop(face);
        // The spark and its words, centered together in the button.
        let font = theme::ui_font(theme::TEXT);
        let (spark_width, gap) = (14., 6.);
        let width = spark_width + gap + widgets::text_width(ui, ASK, font.clone());
        let left = button.center().x - width / 2.;
        let at = egui::pos2(left + spark_width / 2., button.center().y);
        let spark = [(0., -7.), (2., -2.), (7., 0.), (2., 2.), (0., 7.), (-2., 2.), (-7., 0.), (-2., -2.)];
        painter.add(egui::Shape::closed_line(
            spark.map(|(x, y)| at + egui::vec2(x, y)).to_vec(),
            egui::Stroke::new(1.3, ink),
        ));
        let words = Rect::from_min_max(egui::pos2(left + spark_width + gap, button.top()), button.max);
        widgets::text_in(&painter, words, Align2::LEFT_CENTER, ASK, font, ink);
        if response.clicked() {
            super::pressure::toggle(ui.ctx());
        }
    }
    let drag = ui.interact(body, ui.scope_id().with("application-bar-drag"), Sense::click_and_drag());
    drag.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "Pressure application bar"));
    if custom_controls && drag.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if custom_controls && drag.double_clicked() {
        let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }
    // The bar's items in one row (#1372) across the rest: its start, its center and its end, each
    // a group. The settings say which group the app's name and the project's information go in.
    let (mut start, mut center) = (Vec::new(), Vec::new());
    // Leave room for the project and timing in compact windows.
    let app_name = if body.width() >= 480.0 { "Pressure One" } else { "Pressure" };
    if settings.app_name_centered {
        center.push(("app-name", app_name));
    } else {
        start.push(("app-name", app_name));
    }
    let info = if settings.bar_project_centered { &mut center } else { &mut start };
    if settings.bar_project_name && !project.is_empty() {
        info.push(("project-name", project));
    }
    if settings.bar_project_timing && !timing.is_empty() {
        info.push(("project-timing", timing));
    }
    let font = theme::ui_font(theme::TEXT);
    let mut items = vec![
        Item::named("group", "app-bar-start"),
        Item::named("group", "app-bar-center"),
        Item::named("group", "app-bar-end"),
    ];
    // After the first of a group, an item's text starts with a dot that sets it apart.
    let show_mark = whole.width() >= 760.;
    let mut texts = Vec::new();
    for (group, list) in [(0, &start), (1, &center)] {
        for (index, (id, text)) in list.iter().enumerate() {
            let text = if index == 0 { (*text).to_owned() } else { format!("· {text}") };
            items.push(
                Item::named("bar-item", id)
                    .width(
                        widgets::text_width(ui, &text, font.clone())
                            + if show_mark && *id == "app-name" { 23. } else { 0. },
                    )
                    .in_group(group),
            );
            texts.push((items.len() - 1, *id, text));
        }
    }
    let laid = row::row(&Bar::of(style_class, body.size()), &items).unwrap_or_default();
    // Each group's items are painted in its scope, so a rule through the group reaches them and
    // a group that hides its overflow cuts them.
    for (group_index, item) in items.iter().enumerate().take(3) {
        let (Some(id), Some(rect)) = (item.id.as_deref(), laid.at(group_index, body.min)) else { continue };
        let scope = crate::kit::element::GROUP.id(id).attribute("kind", id).enter();
        scope.paint(ui.painter(), rect);
        for (index, id, text) in texts.iter().filter(|(index, ..)| items[*index].parent == Some(group_index)) {
            let Some(rect) = laid.at(*index, body.min) else { continue };
            let item = crate::kit::element::BAR_ITEM.id(id).attribute("kind", id).enter();
            let mut content = item.paint(ui.painter(), rect).content;
            if show_mark && *id == "app-name" && content.width() >= 23. {
                let mark = egui::pos2(content.left() + 8., content.center().y);
                for (dx, height) in [(-6., 5.), (-3., 11.), (0., 16.), (3., 9.), (6., 5.)] {
                    let bar = Rect::from_center_size(mark + egui::vec2(dx, 0.), egui::vec2(2., height));
                    ui.painter().rect_filled(bar, 1., crate::kit::element::accent_ink());
                }
                content.min.x += 23.;
            }
            group(ui, content, text.clone(), item.color());
        }
    }
    let clicked = Clicked { settings: prefs_clicked, account: account_clicked, feedback };
    if !custom_controls {
        return clicked;
    }
    for (index, (label, command)) in [
        ("Minimize", egui::ViewportCommand::Minimized(true)),
        ("Maximize", egui::ViewportCommand::Maximized(!ui.input(|input| input.viewport().maximized.unwrap_or(false)))),
        ("Close", egui::ViewportCommand::Close),
    ]
    .into_iter()
    .enumerate()
    {
        // Within the bar's padding box: a button face the sheet paints must not stand past the
        // bar's overflow clip (a bar with a bottom border is a pixel shorter than its room).
        let rect = Rect::from_min_size(
            controls.min + egui::vec2(index as f32 * CONTROL_WIDTH, 0.0),
            egui::vec2(CONTROL_WIDTH, controls.height()),
        )
        .intersect(style_class.input_clip(whole));
        let kind = ["minimize", "maximize", "close"].get(index).copied().unwrap_or("");
        let id = egui::Id::unique(("window-control", label));
        let response = widgets::button_area(ui, rect, id, format!("Window {label}")).on_hover_text(label);
        // A `window-button`, not a `button`: a theme's rules for every button (its artwork, its
        // fill, its corners) leave it as the base sheet draws it, the system's own title bar look.
        let el = crate::kit::element::WINDOW_BUTTON.attribute("kind", kind).response(&response).enter();
        let hovered = widgets::hover(ui, &response);
        ui.painter().rect_filled(
            rect,
            el.radius_or(0.0),
            el.hover_fade(hovered, crate::kit::element::Look::background),
        );
        let ink = el.hover_fade(hovered, crate::kit::element::Look::color);
        // Drawn, not typed: a font's box breaks up at some scales.
        let pen = egui::Stroke::new(1., ink);
        let mark = Rect::from_center_size(rect.center().round(), egui::Vec2::splat(9.));
        match kind {
            "minimize" => {
                ui.painter().hline(mark.x_range(), mark.center().y, pen);
            }
            "maximize" => {
                ui.painter().rect_stroke(mark, 1., pen, egui::StrokeKind::Inside);
            }
            _ => {
                ui.painter().line_segment([mark.left_top(), mark.right_bottom()], pen);
                ui.painter().line_segment([mark.right_top(), mark.left_bottom()], pen);
            }
        }
        if response.clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }
    clicked
}

/// How wide each of the window's buttons is, in points: the system's own width on Windows.
const CONTROL_WIDTH: f32 = 46.0;

/// `text` in `rect`, on one line, cut short with an ellipsis when it does not fit.
fn group(ui: &Ui, rect: Rect, text: String, color: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple(text, theme::ui_font(theme::TEXT), color, rect.width().max(0.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = ui.painter().layout_job(job);
    let position = Align2::LEFT_CENTER.align_size_within_rect(galley.size(), rect).min;
    widgets::paint_text(&ui.painter().with_clip_rect(rect), position, galley, color);
}

/// The Windows custom title bar keeps all eight native resize directions.
pub(super) fn resize_edges(ui: &Ui) {
    if !crate::kit::platform::current().draws_own_title_bar()
        || ui.input(|input| input.viewport().maximized.unwrap_or(false))
    {
        return;
    }
    let Some(position) = ui.input(|input| input.pointer.hover_pos()) else { return };
    let rect = ui.max_rect();
    if !rect.contains(position) {
        return;
    }
    use egui::{CursorIcon as C, ResizeDirection as D};
    let left = position.x < rect.left() + 5.0;
    let right = position.x > rect.right() - 5.0;
    let top = position.y < rect.top() + 5.0;
    let bottom = position.y > rect.bottom() - 5.0;
    let edge = match (left, right, top, bottom) {
        (true, _, true, _) => Some((D::NorthWest, C::ResizeNwSe)),
        (_, true, true, _) => Some((D::NorthEast, C::ResizeNeSw)),
        (true, _, _, true) => Some((D::SouthWest, C::ResizeNeSw)),
        (_, true, _, true) => Some((D::SouthEast, C::ResizeNwSe)),
        (true, _, _, _) => Some((D::West, C::ResizeHorizontal)),
        (_, true, _, _) => Some((D::East, C::ResizeHorizontal)),
        (_, _, true, _) => Some((D::North, C::ResizeVertical)),
        (_, _, _, true) => Some((D::South, C::ResizeVertical)),
        _ => None,
    };
    if let Some((direction, cursor)) = edge {
        ui.ctx().set_cursor_icon(cursor);
        if ui.input(|input| input.pointer.primary_pressed()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
        }
    }
}

#[cfg(test)]
#[path = "application_bar_tests.rs"]
mod tests;
