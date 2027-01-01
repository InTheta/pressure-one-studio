// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who has the keys: the start screen, the setup guide, a dialog or a menu open over one of them.
//! There, Tab and Shift+Tab go through the controls of the topmost one and no others, Enter and
//! Space press the one in focus, and closing it gives the focus back to what had it before. The
//! editor itself keeps its own keys ([`crate::App`]'s keymap): nothing here acts while only the
//! editor shows.

use egui::{Context, Id, Key, LayerId, Modifiers, Rect, Ui};

/// One that takes the keys, from the bottom up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Level {
    Start,
    Guide,
    /// Settings or a device's editor, which go through their controls in their own way.
    Other,
    Dialog,
    Menu,
}

/// What was drawn in the last pass, and who had the focus before each level came.
#[derive(Clone, Default)]
struct State {
    /// The pass and layer of the dialog drawn last, which is the one on top.
    dialog: Option<(u64, LayerId)>,
    guide: Option<(u64, LayerId)>,
    /// The start page's own area: its controls come before the window's bars.
    page: Option<(u64, Rect)>,
    bars: Vec<(u64, Rect)>,
    levels: Vec<(Level, Option<Id>)>,
    /// What had the focus at the start of the last frame: a dialog may take it for a field of its
    /// own in the frame it comes, before its level is known here.
    last: Option<Id>,
    /// A level that came while a control had the focus: its first control takes it.
    enter: bool,
    /// The control the keys moved to, to be scrolled into view.
    reveal: Option<Id>,
    held: bool,
    /// The title row of an egui window, which is passed over.
    title: Option<Id>,
    /// The ring's ink and the window's color around it, read where the theme is in effect.
    ring: (egui::Color32, egui::Color32),
}

fn key() -> Id {
    Id::unique("keyboard-levels")
}

fn change<R>(ctx: &Context, f: impl FnOnce(&mut State) -> R) -> R {
    let mut state = ctx.data(|d| d.get_temp::<State>(key())).unwrap_or_default();
    let out = f(&mut state);
    ctx.data_mut(|d| d.insert_temp(key(), state));
    out
}

/// A dialog draws in `ui`'s layer now. The one drawn last is on top and has the keys.
pub fn dialog(ui: &Ui) {
    let (pass, layer) = (ui.ctx().cumulative_pass_nr(), ui.layer_id());
    let new = change(ui.ctx(), |s| s.dialog.replace((pass, layer)).is_none_or(|(at, _)| at + 1 < pass));
    if new {
        // The key that opened it is used up: it does not answer the dialog as well.
        ui.ctx().input_mut(|i| {
            for key in [Key::Enter, Key::Space, Key::Escape] {
                i.consume_key(Modifiers::NONE, key);
            }
        });
    }
}

/// The setup guide draws in `ui`'s layer now.
pub fn guide(ui: &Ui) {
    let (pass, layer) = (ui.ctx().cumulative_pass_nr(), ui.layer_id());
    change(ui.ctx(), |s| s.guide = Some((pass, layer)));
}

/// As [`guide`] and [`dialog`], in an egui window: its title row, which folds and moves it, is no
/// control of ours.
pub fn window(ui: &Ui, guide: bool) {
    let title = ui.layer_id().id.with("__title_click");
    change(ui.ctx(), |s| s.title = Some(title));
    if guide { self::guide(ui) } else { dialog(ui) }
}

/// The start page's controls are in `area`.
pub fn page(ctx: &Context, area: Rect) {
    let pass = ctx.cumulative_pass_nr();
    change(ctx, |s| s.page = Some((pass, area)));
}

/// A bar over the editor whose controls may keep the focus once Tab or F6 brought it there.
pub fn bar(ctx: &Context, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    change(ctx, |s| {
        s.bars.retain(|(at, _)| *at + 1 >= pass);
        s.bars.push((pass, rect));
    });
}

/// Whether a control of the start screen, the guide, a dialog or a menu over them has the focus,
/// or all keys are theirs: the editor's are off.
pub fn held(ctx: &Context) -> bool {
    change(ctx, |s| s.held)
}

/// Whether the focus is on a control of a bar over the editor.
pub fn in_bar(ctx: &Context) -> bool {
    let Some(rect) = focused(ctx)
        .and_then(|id| place(ctx, id))
        .map(|(layer, rect, _)| if layer == LayerId::background() { rect } else { Rect::NOTHING })
    else {
        return false;
    };
    change(ctx, |s| s.bars.iter().any(|(_, bar)| bar.contains(rect.center())))
}

fn focused(ctx: &Context) -> Option<Id> {
    ctx.memory(|m| m.focused())
}

/// Where a control was drawn last: its layer, its place and the part of it in sight.
fn place(ctx: &Context, id: Id) -> Option<(LayerId, Rect, Rect)> {
    let of = |w: &egui::WidgetRect| (w.layer_id, w.rect, w.interact_rect);
    ctx.viewport(|v| v.this_pass.widgets.get(id).or_else(|| v.prev_pass.widgets.get(id)).map(of))
}

/// The controls of `layer` as they were drawn in the last pass, in reading order: as drawn, and
/// from left to right among neighbors on one line.
fn controls(ctx: &Context, layer: LayerId, page: Option<Rect>) -> Vec<Id> {
    let title = change(ctx, |s| s.title);
    let drawn: Vec<(Id, Rect, bool)> = ctx.viewport(|v| {
        v.prev_pass
            .widgets
            .get_layer(layer)
            .filter(|w| w.enabled && w.visible && w.sense.is_focusable() && w.rect.is_positive() && Some(w.id) != title)
            .map(|w| (w.id, w.rect, w.interact_rect.is_positive()))
            .collect()
    });
    // What is scrolled out of sight lies behind other controls, not beside them.
    let mut lines: Vec<Vec<(Id, Rect, bool)>> = Vec::new();
    for control in drawn {
        match lines.last_mut() {
            Some(line)
                if control.2 && line.iter().all(|c| c.2 && (c.1.center().y - control.1.center().y).abs() < 7.0) =>
            {
                line.push(control);
            }
            _ => lines.push(vec![control]),
        }
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    }
    let mut all: Vec<(Id, Rect, bool)> = lines.into_iter().flatten().collect();
    if let Some(page) = page {
        all.sort_by_key(|(_, rect, _)| !page.contains(rect.center()));
    }
    all.into_iter().map(|(id, ..)| id).collect()
}

/// The layer of the menu or list open on top.
fn menu(ctx: &Context) -> Option<LayerId> {
    let layers: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    layers
        .into_iter()
        .rev()
        .filter(|layer| layer.order >= egui::Order::Foreground)
        .find(|layer| !controls(ctx, *layer, None).is_empty())
}

/// At the start of a frame: moves the focus for Tab, and gives it back when something closed.
/// `start`: no project is open. `guide`: the setup guide is open, also under a dialog. `free`:
/// another part of the window (Settings, a device's editor) keeps the keys.
pub fn begin(ctx: &Context, start: bool, guide: bool, free: bool) {
    let pass = ctx.cumulative_pass_nr();
    let mut state = change(ctx, |s| s.clone());
    let recent = |at: u64| at + 1 >= pass;
    let dialog = state.dialog.filter(|(at, _)| recent(*at)).map(|(_, layer)| layer);
    let guide_layer = state.guide.filter(|(at, _)| recent(*at)).map(|(_, layer)| layer);
    let mut levels = Vec::new();
    if start {
        levels.push(Level::Start);
    }
    if guide {
        levels.push(Level::Guide);
    }
    if free && !levels.is_empty() {
        levels.push(Level::Other);
    }
    if dialog.is_some() {
        levels.push(Level::Dialog);
    }
    let open = egui::Popup::is_any_open(ctx);
    if open && levels.last().is_some_and(|level| *level != Level::Other) {
        levels.push(Level::Menu);
    }
    let same = state.levels.iter().zip(&levels).take_while(|(a, b)| a.0 == **b).count();
    let mut back = None;
    while state.levels.len() > same {
        back = state.levels.pop().and_then(|(_, before)| before);
    }
    if let Some(id) = back {
        ctx.memory_mut(|m| m.request_focus(id));
        state.enter = false;
    }
    for level in levels.iter().skip(same) {
        // A dialog opened from a menu goes back to where the menu was opened.
        let before = back.or(state.last);
        state.enter |= before.is_some();
        state.levels.push((*level, before));
    }
    let top = state.levels.last().map(|(level, _)| *level);
    let layer = match top {
        None | Some(Level::Other) => None,
        Some(Level::Start) => Some(LayerId::background()),
        Some(Level::Guide) => guide_layer,
        Some(Level::Dialog) => dialog,
        Some(Level::Menu) => menu(ctx),
    };
    let now = focused(ctx);
    let inside = now.and_then(|id| place(ctx, id)).is_some_and(|(at, ..)| Some(at) == layer);
    // A guide beside the editor leaves the editor its keys until Tab goes into it.
    let beside = top == Some(Level::Guide) && !start;
    if let Some(layer) = layer
        && !(beside && now.is_some() && !inside && !state.enter)
    {
        // Ours from here on: egui's own Tab and arrows would leave for what is behind.
        let typing = ctx.text_edit_focused();
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        if let Some(id) = now.filter(|_| !inside) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        // With Shift first: without it, the press counts with Shift held too.
        let (mut back, mut on) = ctx.input_mut(|i| {
            (i.count_and_consume_key(Modifiers::SHIFT, Key::Tab), i.count_and_consume_key(Modifiers::NONE, Key::Tab))
        });
        if top == Some(Level::Menu) && !typing {
            ctx.input_mut(|i| {
                on += i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown);
                back += i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp);
            });
        }
        let page = state.page.filter(|(at, _)| recent(*at) && top == Some(Level::Start)).map(|(_, rect)| rect);
        let all = controls(ctx, layer, page);
        // The first control of a dialog is its Close button: start with what it asks.
        let skip = usize::from(top != Some(Level::Menu) && top != Some(Level::Start) && all.len() > 1);
        let enter = state.enter && !inside && on == 0 && back == 0;
        if !all.is_empty() && (on > 0 || back > 0 || enter) {
            let n = all.len();
            let at = all.iter().position(|id| Some(*id) == now);
            let next = match at {
                Some(at) => (at + on % n + n - back % n) % n,
                None if back > 0 => n - 1,
                None => skip.min(n - 1),
            };
            let id = all.get(next).copied();
            if let Some(id) = id {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            state.reveal = id;
            state.enter = false;
        }
        // Escape belongs to the menu alone, not to what it is open over as well.
        if top == Some(Level::Menu) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            egui::Popup::close_all(ctx);
        }
    }
    let focus_inside = focused(ctx).and_then(|id| place(ctx, id)).is_some_and(|(at, ..)| Some(at) == layer);
    state.held = !matches!(top, None | Some(Level::Other)) && (!beside || focus_inside);
    state.last = focused(ctx);
    state.ring = (crate::kit::element::accent_ink(), crate::kit::element::app_fill("window"));
    change(ctx, |s| *s = state);
}

/// In what scrolls, after its controls: brings the one the keys moved to into view.
pub fn reveal(ui: &Ui) {
    let Some(id) = change(ui.ctx(), |s| s.reveal) else { return };
    if let Some((layer, rect, _)) = place(ui.ctx(), id)
        && layer == ui.layer_id()
        && ui.min_rect().contains(rect.center())
    {
        ui.scroll_to_rect(rect.expand(6.0), None);
        change(ui.ctx(), |s| s.reveal = None);
    }
}

/// After everything else: a ring around the control in focus, two points wide with the window's
/// color on either side, so it shows on a filled button too.
pub fn ring(ctx: &Context) {
    if !held(ctx) && !in_bar(ctx) {
        return;
    }
    let Some((_, rect, seen)) = focused(ctx).and_then(|id| place(ctx, id)) else { return };
    if !seen.is_positive() {
        return;
    }
    let painter = ctx
        .layer_painter(LayerId::new(egui::Order::Tooltip, Id::unique("keyboard-ring")))
        .with_clip_rect(seen.expand(5.0));
    let (ink, around) = change(ctx, |s| s.ring);
    for (gap, width, color) in [(1.5, 5.0, around), (1.5, 2.0, ink)] {
        painter.rect_stroke(rect.expand(gap), 5.0, egui::Stroke::new(width, color), egui::StrokeKind::Middle);
    }
}
