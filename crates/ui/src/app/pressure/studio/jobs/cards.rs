// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts Create is laid out with: tabs, cards that fold, chips and wide buttons. Each is
//! painted from the kit's elements, so a theme that styles those styles these.
use super::*;
pub(super) use crate::app::pressure::workspaces::composer::{card, picker};
use crate::kit::{
    controls,
    element::{accent_ink, hint_ink, row_line, title_ink},
};
use egui::{Align2, Rect, Role, Sense, Stroke, WidgetInfo, pos2, vec2};

/// How tall a tab and a source button are. Every other control is a kit row high.
const TALL: f32 = 28.;
const TOOL: f32 = 28.;

fn font() -> egui::FontId {
    theme::ui_font(theme::TEXT_SMALL)
}

/// Which cards are folded. It outlives a switch between operations.
#[derive(Default)]
pub(super) struct Layout {
    folded: std::collections::BTreeSet<&'static str>,
    pub(super) tall_lyrics: bool,
    /// Three cards stand side by side in a tall page, so the lyrics can have more lines.
    pub(super) roomy: bool,
    pub(super) paste_references: bool,
    /// Which page of style suggestions shows.
    pub(super) styles: usize,
}

impl Layout {
    pub(super) fn open(&self, card: &str) -> bool {
        !self.folded.contains(card)
    }
    pub(super) fn flip(&mut self, card: &'static str) {
        if !self.folded.remove(card) {
            self.folded.insert(card);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Grow,
    Clear,
    Shuffle,
}

/// What was pressed in a card's title row.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Fold,
    Tool(usize),
}

fn tool(ui: &mut Ui, rect: Rect, (glyph, name, enabled): (Glyph, &str, bool)) -> bool {
    let id = ui.scope_id().with(("card-tool", name));
    let cell = widgets::cell(ui, rect, enabled);
    let response = widgets::button_area(&cell, rect, id, name);
    let el = BUTTON.attribute("kind", "entry").response(&response).enter();
    let ink = widgets::hover_face(&cell, cell.painter(), rect, &el, &response, false, 4.);
    let stroke = Stroke::new(1.4, ink);
    let at = |x, y| rect.center() + vec2(x, y);
    let line = |points: &[(f32, f32)]| {
        cell.painter().add(egui::Shape::line(points.iter().map(|&(x, y)| at(x, y)).collect(), stroke));
    };
    match glyph {
        Glyph::Grow => {
            line(&[(1., -5.), (5., -5.), (5., -1.)]);
            line(&[(-1., 5.), (-5., 5.), (-5., 1.)]);
        }
        Glyph::Clear => {
            line(&[(-5.5, -4.), (5.5, -4.)]);
            line(&[(-2., -4.), (-2., -6.), (2., -6.), (2., -4.)]);
            line(&[(-4., -4.), (-3.5, 6.), (3.5, 6.), (4., -4.)]);
        }
        Glyph::Shuffle => {
            line(&[(-6., 3.), (-3., 3.), (3., -3.), (6., -3.)]);
            line(&[(-6., -3.), (-3., -3.), (3., 3.), (6., 3.)]);
            line(&[(4., -5.), (6., -3.), (4., -1.)]);
            line(&[(4., 1.), (6., 3.), (4., 5.)]);
        }
    }
    drop(el);
    show_focus(&cell, &response);
    response.on_hover_text(name).clicked()
}

/// A card under a title row that folds it, with `tools` at the row's right end.
pub(super) fn section(
    ui: &mut Ui,
    title: &str,
    open: bool,
    tools: &[(Glyph, &str, bool)],
    body: impl FnOnce(&mut Ui),
) -> Option<Hit> {
    let id = ui.scope_id().with(("create-card", title));
    card(ui, id, false, |ui| {
        let mut hit = None;
        let (_, row) = ui.allocate_space(vec2(ui.available_width(), controls::HEIGHT));
        let tools = if open { tools } else { &[] };
        let edge = row.right() - tools.len() as f32 * TOOL;
        let mut left =
            ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(row.min, pos2(edge, row.bottom()))));
        let fold = controls::disclosure(&mut left, title, open);
        // The field in the card often has the title's name. A reader hears which one folds.
        let name = format!("{title} section");
        fold.widget_info(|| WidgetInfo::selected(Role::Button, true, open, &name));
        show_focus(&left, &fold);
        if fold.clicked() {
            hit = Some(Hit::Fold);
        }
        for (index, spec) in tools.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(edge + index as f32 * TOOL, row.top()), vec2(TOOL, row.height()));
            if tool(ui, rect, *spec) {
                hit = Some(Hit::Tool(index));
            }
        }
        if open {
            body(ui);
        }
        hit
    })
}

/// Fit the visible model name to the panel and its menu to the window. Keep the
/// complete label for assistive technology and use the original index for selection.
pub(super) fn model_picker(
    ui: &mut Ui,
    name: &str,
    value: &str,
    width: f32,
    tip: &str,
    items: &[&str],
    current: Option<usize>,
) -> Option<usize> {
    let width = width.min(ui.available_width()).max(1.);
    // The Songs header lays out from the right. Keep the arrow and popup on the same
    // side as the Visuals picker, with the padding inside the allocated width.
    let (_, rect) = ui.allocate_space(vec2(width, controls::HEIGHT));
    let mut field = ui.new_child(
        egui::UiBuilder::new().id_salt(name).max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut field;
    ui.spacing_mut().button_padding = vec2(6., 2.);
    let (face, cut) = middle_cut(ui.painter(), value, &theme::ui_font(theme::TEXT), (width - 34.).max(1.));
    let menu_width = (ui.ctx().content_rect().width() - 64.).clamp(32., 360.);
    let mut picked = None;
    let combo = egui::ComboBox::from_id_salt(("create-model", name)).width(width).selected_text(face).truncate();
    let response = widgets::combo_box(ui, combo, |ui| {
        for (index, &text) in items.iter().enumerate() {
            let (short, clipped) = middle_cut(ui.painter(), text, &theme::ui_font(theme::TEXT), menu_width);
            let item = crate::kit::menu::Entry::new(&short).named(text).chosen(current == Some(index)).show(ui);
            show_focus(ui, &item);
            if item.clicked() {
                ui.close();
                if current != Some(index) {
                    picked = Some(index);
                }
            }
            if clipped {
                item.on_hover_text(text);
            }
        }
    })
    .response;
    response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), format!("{name} {value}")));
    show_focus(ui, &response);
    if cut {
        response.on_hover_text(format!("{value}\n{tip}"));
    } else {
        response.on_hover_text(tip);
    }
    picked
}

/// Tabs across the row, the open one underlined. The one clicked, if it is another one.
pub(super) fn tabs(ui: &mut Ui, tabs: &[(&str, &'static str)], current: &str) -> Option<&'static str> {
    let (_, row) = ui.allocate_space(vec2(ui.available_width(), TALL));
    ui.painter().hline(row.x_range(), row.bottom() - 0.5, theme::hairline(row_line()));
    let width = row.width() / tabs.len().max(1) as f32;
    let mut picked = None;
    for (index, &(name, key)) in tabs.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(row.left() + index as f32 * width, row.top()), vec2(width, row.height()));
        let on = key == current;
        let response = ui.interact(rect, ui.scope_id().with(("create-tab", name)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, name));
        let ink = if on || response.hovered() { title_ink() } else { hint_ink() };
        widgets::text_in(ui.painter(), rect, Align2::CENTER_CENTER, name, theme::ui_font(theme::TEXT), ink);
        if on {
            ui.painter().hline(rect.x_range(), rect.bottom() - 1., Stroke::new(2., accent_ink()));
        }
        show_focus(ui, &response);
        if response.clicked() && !on {
            picked = Some(key);
        }
    }
    picked
}

/// A button's face for a choice: the accent's while it is `on`, a plain one otherwise. Both fill the
/// same rectangle with the same words in the same place, so choosing one moves nothing.
fn face(ui: &Ui, rect: Rect, (text, name): (&str, &str), on: bool) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(("create-face", name)), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, name));
    let push = if on && ui.is_enabled() { widgets::Push::Primary } else { widgets::Push::Plain };
    widgets::push_face(ui, ui.painter(), rect, &response, (text, push), None);
    show_focus(ui, &response);
    response
}

/// A choice as wide as its words, for a wrapped row: a suggestion that is added by a click and
/// marked while it is there, or one of a few settings.
pub(super) fn chip(ui: &mut Ui, text: &str, name: &str, on: bool) -> egui::Response {
    let width = (widgets::text_width(ui, text, font()) + 18.).min(ui.max_rect().width()).ceil();
    let (_, rect) = ui.allocate_space(vec2(width, controls::HEIGHT));
    let response = face(ui, rect, (text, name), on);
    if widgets::text_width(ui, text, font()) + 18. > rect.width() { response.on_hover_text(text) } else { response }
}

/// A row of choices, one of them chosen, each named "`name`: words". The value clicked, if it is
/// another one.
pub(super) fn switch<T: Copy + PartialEq>(ui: &mut Ui, name: &str, options: &[(&str, T)], current: T) -> Option<T> {
    let widths = options.iter().map(|(text, _)| (widgets::text_width(ui, text, font()) + 18.).ceil());
    let widths: Vec<_> = widths.collect();
    let width = widths.iter().sum::<f32>() + widths.len().saturating_sub(1) as f32;
    let (_, row) = ui.allocate_space(vec2(width, controls::HEIGHT));
    let (mut x, mut picked) = (row.left(), None);
    for ((text, value), width) in options.iter().zip(widths) {
        let rect = Rect::from_min_size(pos2(x, row.top()), vec2(width, row.height()));
        x += width + 1.;
        let on = *value == current;
        if face(ui, rect, (text, &format!("{name}: {text}")), on).clicked() && !on {
            picked = Some(*value);
        }
    }
    picked
}

/// `count` equal buttons share the row: the rectangle of number `index`.
pub(super) fn share(row: Rect, index: usize, count: usize) -> Rect {
    let width = (row.width() - 2. * (count.max(1) - 1) as f32) / count.max(1) as f32;
    Rect::from_min_size(pos2(row.left() + index as f32 * (width + 2.), row.top()), vec2(width, row.height()))
}

/// The row that source buttons share.
pub(super) fn source_row(ui: &mut Ui) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), TALL)).1
}

/// A button that adds a source, marked while one is chosen.
pub(super) fn source(ui: &mut Ui, rect: Rect, name: &str, on: bool, disabled: Option<&str>) -> egui::Response {
    let cell = widgets::cell(ui, rect, disabled.is_none());
    let response = face(&cell, rect, (name, name), on);
    // Omit the decorative mark when it would collide with the centered label.
    if rect.width() < widgets::text_width(ui, name, font()) + 40. {
        return response.on_disabled_hover_text(disabled.unwrap_or_default());
    }
    // The mark has a place of its own, so the name stays where it is.
    let (at, on) = (pos2(rect.left() + 14., rect.center().y), on && disabled.is_none());
    let look =
        if on { LABEL.attribute("kind", "inverse") } else { BUTTON.attribute("kind", "push").response(&response) };
    let stroke = Stroke::new(1.4, look.look().color());
    let lines: &[[(f32, f32); 2]] = if on {
        &[[(-4., 0.), (-1., 3.)], [(-1., 3.), (4., -3.)]]
    } else {
        &[[(-4., 0.), (4., 0.)], [(0., -4.), (0., 4.)]]
    };
    for [(x, y), (u, v)] in lines {
        cell.painter().line_segment([at + vec2(*x, *y), at + vec2(*u, *v)], stroke);
    }
    response.on_disabled_hover_text(disabled.unwrap_or_default())
}

/// The one button a page is for, across the row it is given.
pub(super) fn main_action(ui: &mut Ui, text: &str, disabled: Option<&str>) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), controls::HEIGHT));
    let cell = widgets::cell(ui, rect, disabled.is_none());
    let id = ui.scope_id().with(("create-main", text));
    let push = if disabled.is_none() { widgets::Push::Primary } else { widgets::Push::Plain };
    let response = widgets::labeled_button(&cell, cell.painter(), rect, id, (text, text), push);
    show_focus(&cell, &response);
    response.on_disabled_hover_text(disabled.unwrap_or_default()).clicked()
}

/// Whether `term` is one of the comma-separated terms of `text`.
pub(super) fn has_term(text: &str, term: &str) -> bool {
    text.split(',').any(|t| t.trim().eq_ignore_ascii_case(term))
}

/// Adds `term` to the comma-separated `text`, or takes it out when it is there.
pub(super) fn flip_term(text: &str, term: &str) -> String {
    if has_term(text, term) {
        let kept = text.split(',').map(str::trim).filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case(term));
        return kept.collect::<Vec<_>>().join(", ");
    }
    let text = text.trim().trim_end_matches(',');
    if text.is_empty() { term.to_owned() } else { format!("{text}, {term}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn a_control_keeps_its_rectangle_in_every_state_and_scale() {
        for scale in [1., 1.25, 1.5] {
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_size(vec2(240., 160.))
                .with_pixels_per_point(scale)
                .build_ui_state(
                    |ui, (on, enabled): &mut (bool, bool)| {
                        let off = (!*enabled).then_some("Off");
                        let row = source_row(ui);
                        source(ui, share(row, 0, 2), "Audio", *on, off);
                        source(ui, share(row, 1, 2), "Voice", false, off);
                        ui.add_enabled_ui(*enabled, |ui| {
                            chip(ui, "ambient", "ambient", *on);
                            switch(ui, "Mode", &[("Simple", false), ("Advanced", true)], *on);
                        });
                        main_action(ui, "Review draft", off);
                    },
                    (false, true),
                );
            let names = ["Audio", "Voice", "ambient", "Mode: Simple", "Mode: Advanced", "Review draft"];
            h.run();
            let rects = |h: &Harness<'_, (bool, bool)>| names.map(|name| h.get_by_label(name).rect());
            let before = rects(&h);
            assert_eq!(before[0].height(), before[1].height());
            for i in 3..6 {
                assert_eq!(before[i].height(), before[2].height(), "{}", names[i]);
            }
            for state in [(true, true), (true, false), (false, false)] {
                *h.state_mut() = state;
                h.run();
                assert_eq!(rects(&h), before, "{state:?} at {scale}");
            }
            *h.state_mut() = (false, true);
            h.get_by_label("ambient").hover();
            h.run();
            assert_eq!(rects(&h), before, "hovered at {scale}");
        }
    }

    #[test]
    fn a_term_is_added_once_and_removed_whole() {
        assert_eq!(flip_term("", "ambient"), "ambient");
        assert_eq!(flip_term("deep house,", "124 BPM"), "deep house, 124 BPM");
        assert_eq!(flip_term("Deep House, 124 BPM", "deep house"), "124 BPM");
        // Part of a longer term is not that term.
        assert!(!has_term("deep house revival", "deep house"));
    }

    #[test]
    fn equal_buttons_fill_the_row_without_overlapping() {
        let row = Rect::from_min_size(pos2(4., 0.), vec2(230., 30.));
        assert_eq!(share(row, 0, 3).left(), row.left());
        assert!((share(row, 2, 3).right() - row.right()).abs() < 0.01);
        assert!(share(row, 0, 3).right() < share(row, 1, 3).left());
    }
}
