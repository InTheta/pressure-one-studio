// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Application identity and optional project information in independently positioned groups.

use crate::kit::{theme, widgets};
use crate::settings::view_settings::ViewSettings;
use egui::{Align2, Rect, Sense, Ui};

/// The bar's contents in `ui`'s rect, its content box: `style_class` is the bar's element, which
/// the window entered and painted.
pub(super) fn show(
    ui: &mut Ui,
    style_class: &crate::kit::element::Entered,
    settings: ViewSettings,
    project: &str,
    timing: &str,
    _source: Option<&std::path::Path>,
) -> bool {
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
    let desk = Rect::from_min_max(
        egui::pos2((controls.left() - 112.0).max(whole.left()), whole.top()),
        egui::pos2(controls.left(), whole.bottom()),
    );
    let body = Rect::from_min_max(whole.min, egui::pos2(desk.left(), whole.bottom()));
    let clip = style_class.input_clip(whole).intersect(ui.clip_rect());
    let row = desk.shrink2(egui::vec2(0., 3.));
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
            .on_hover_text("Show or hide the mix engineer (F10)");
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
        // The spark and its key, centered together in the button.
        let font = theme::mono_font(theme::TEXT);
        let (spark_width, gap) = (14., 6.);
        let width = spark_width + gap + widgets::text_width(ui, "F10", font.clone());
        let left = button.center().x - width / 2.;
        let at = egui::pos2(left + spark_width / 2., button.center().y);
        let spark = [(0., -7.), (2., -2.), (7., 0.), (2., 2.), (0., 7.), (-2., 2.), (-7., 0.), (-2., -2.)];
        painter.add(egui::Shape::closed_line(
            spark.map(|(x, y)| at + egui::vec2(x, y)).to_vec(),
            egui::Stroke::new(1.3, ink),
        ));
        let shortcut = Rect::from_min_max(egui::pos2(left + spark_width + gap, button.top()), button.max);
        widgets::text_in(&painter, shortcut, Align2::LEFT_CENTER, "F10", font, ink);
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
    if !custom_controls {
        return prefs_clicked;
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
    prefs_clicked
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
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn title_actions_share_vertical_bounds_and_respect_the_clip() {
        for scale in [1., 1.25, 1.5] {
            for clipped in [false, true] {
                let mut h = Harness::builder()
                    .allow_missing_glyphs()
                    .with_pixels_per_point(scale)
                    .with_size((360., 48.))
                    .build_ui(move |ui| {
                        if clipped {
                            let mut rect = ui.max_rect();
                            rect.max.x = rect.left() + 24.;
                            ui.set_clip_rect(rect);
                        }
                        let bar = crate::kit::element::APPLICATION_BAR.enter();
                        show(ui, &bar, ViewSettings::default(), "Project", "120 BPM", None);
                    });
                h.run();
                if clipped {
                    assert!(h.query_by_label("Open Settings").is_none());
                    assert!(h.query_by_label("Toggle Pressure AI").is_none());
                } else {
                    let prefs = h.get_by_label("Open Settings").rect();
                    let ai = h.get_by_label("Toggle Pressure AI").rect();
                    assert_eq!(prefs.y_range(), ai.y_range());
                    assert!(prefs.right() < ai.left());
                }
            }
        }
    }

    /// Settings is a cog, drawn from its artwork, centered in its button; the mix engineer's spark
    /// and key are centered in theirs.
    #[test]
    fn the_title_actions_draw_a_cog_and_a_centered_key() {
        let mut h = Harness::builder().allow_missing_glyphs().with_size((640., 48.)).build_ui(|ui| {
            let bar = crate::kit::element::APPLICATION_BAR.enter();
            show(ui, &bar, ViewSettings::default(), "Project", "120 BPM", None);
        });
        h.run();
        let (prefs, ai) = (h.get_by_label("Open Settings").rect(), h.get_by_label("Toggle Pressure AI").rect());
        let shapes = &h.output().shapes;
        let cog = shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.brush.is_some() && rect.rect != prefs && prefs.contains_rect(rect.rect) => {
                Some(rect.rect)
            }
            _ => None,
        });
        let cog = cog.expect("the cog's artwork");
        assert_eq!(cog.width(), cog.height());
        assert!((cog.center() - prefs.center()).length() < 0.6, "{cog:?} in {prefs:?}");
        // By its points: with no theme in this window, a path in no color has no bounds.
        let spark = shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Path(path) => Some(Rect::from_points(&path.points)).filter(|rect| ai.contains_rect(*rect)),
            _ => None,
        });
        let key = shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "F10" => {
                Some(text.galley.rect.translate(text.pos.to_vec2()))
            }
            _ => None,
        });
        let both = spark.expect("the spark").union(key.expect("the key"));
        assert!((both.center().x - ai.center().x).abs() < 2., "{both:?} in {ai:?}");
    }

    /// The window's buttons are in the bar only where Suhina draws the title bar (Windows); where
    /// the system draws one, they are the system's.
    #[test]
    fn native_decorations_do_not_duplicate_window_buttons() {
        use crate::kit::platform::{self, Platform};
        for system in [Platform::Windows, Platform::MacOs, Platform::Linux] {
            platform::with(system, || {
                let mut harness = Harness::builder().allow_missing_glyphs().with_size((640.0, 28.0)).build_ui(|ui| {
                    let bar = crate::kit::element::APPLICATION_BAR.enter();
                    show(ui, &bar, ViewSettings::default(), "Project", "120 BPM", None);
                });
                harness.run();
                assert!(harness.query_by_label("Open Settings").is_some());
                assert!(harness.query_by_label("Toggle Pressure AI").is_some());
                for label in ["Window Minimize", "Window Maximize", "Window Close"] {
                    assert_eq!(
                        harness.query_by_label(label).is_some(),
                        system == Platform::Windows,
                        "{label} on {system:?}"
                    );
                }
            });
        }
    }

    /// The bar's items lie in one CSS row (#1372): its padding moves them, `display: none` takes
    /// one away, and the window's buttons stay whatever the sheet says.
    #[test]
    fn the_bar_s_items_follow_the_sheet() {
        let painted = |css: &str| {
            crate::kit::native_css::set_user_sheet(Some(css.into()));
            let mut harness = Harness::builder().allow_missing_glyphs().with_size((640.0, 28.0)).build_ui(|ui| {
                let _frame = crate::kit::native_css::frame(ui);
                let bar = crate::kit::element::APPLICATION_BAR.enter();
                let settings = ViewSettings {
                    app_name_centered: false,
                    bar_project_centered: false,
                    bar_project_name: true,
                    bar_project_timing: true,
                    ..ViewSettings::default()
                };
                show(ui, &bar, settings, "Project", "120 BPM", None);
            });
            harness.run();
            harness.run();
            let texts: Vec<_> = harness
                .output()
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some((text.galley.text().to_owned(), text.pos.x)),
                    _ => None,
                })
                .collect();
            let close = harness.query_by_label("Window Close").is_some();
            crate::kit::native_css::set_user_sheet(None);
            (texts, close)
        };
        let x = |texts: &[(String, f32)], text: &str| texts.iter().find(|(t, _)| t.contains(text)).map(|(_, x)| *x);
        let (plain, _) = painted("");
        let (padded, _) = painted("application-bar { padding-left: 30px; }");
        assert_eq!(x(&padded, "Pressure").zip(x(&plain, "Pressure")).map(|(a, b)| a - b), Some(22.0));
        let (spaced, _) = painted("application-bar group { gap: 14px; }");
        // Each item after the first of a group: the project's name, then its timing.
        let gap = |texts: &[(String, f32)]| x(texts, "120 BPM").zip(x(texts, "Project")).map(|(a, b)| a - b);
        assert_eq!(gap(&spaced).zip(gap(&plain)).map(|(a, b)| a - b), Some(10.0));
        let (hidden, close) = painted("#project-name { display: none; } bar-item { display: none; }");
        assert!(x(&plain, "Project").is_some() && x(&hidden, "Project").is_none());
        assert_eq!(
            close,
            crate::kit::platform::current().draws_own_title_bar(),
            "the window's buttons are not the sheet's"
        );
    }

    /// The color the bar's text containing `text` is painted in, under `css`.
    fn ink_of(css: &str, text: &str) -> Option<egui::Color32> {
        crate::kit::native_css::set_user_sheet(Some(css.into()));
        let mut harness = Harness::builder().allow_missing_glyphs().with_size((640.0, 28.0)).build_ui(|ui| {
            let _frame = crate::kit::native_css::frame(ui);
            let bar = crate::kit::element::APPLICATION_BAR.enter();
            let settings = ViewSettings { app_name_centered: false, ..ViewSettings::default() };
            show(ui, &bar, settings, "Project", "120 BPM", None);
        });
        harness.run();
        harness.run();
        let ink = harness.output().shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(shape) if shape.galley.text().contains(text) => {
                shape.galley.job.sections.first().map(|section| section.format.color)
            }
            _ => None,
        });
        crate::kit::native_css::set_user_sheet(None);
        ink
    }

    /// The items are painted in their group's scope: a rule through the group reaches them, and an
    /// item's own `color` wins even when a rule gives the bar the same one.
    #[test]
    fn a_rule_through_a_group_reaches_its_items() {
        let red = egui::Color32::from_rgb(255, 0, 0);
        let plain = ink_of("", "Pressure").unwrap();
        assert_ne!(plain, red);
        assert_eq!(ink_of("#app-bar-start > bar-item { color: #ff0000; }", "Pressure"), Some(red));
        assert_eq!(ink_of("application-bar, #app-name { color: #ff0000; }", "Pressure"), Some(red));
    }
}
