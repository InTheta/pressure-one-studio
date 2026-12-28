// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The splash shown while Pressure One starts: the wordmark and animated EQ, drawn
//! centered in the main window over its first frames. The work that makes starting slow (the
//! browser's library, the sample map, the project to open) waits until the splash has been on
//! screen, runs once, and the splash fades out over the window that is ready.
//!
//! It is drawn inside the main window rather than in a window of its own: a second window would
//! need its own GL or wgpu context, the slowest part of starting, and one window that shrinks
//! and grows would fight the main window's remembered size and position.

use egui::{Align2, Color32, Context, Id, Rect, Sense, Ui, Vec2};

use crate::kit::motion;
use crate::kit::theme;
use crate::kit::widgets;

/// Frames the splash is drawn before the start-up work runs, so it is on screen while it does:
/// the window is made visible after its first frame.
const DRAWN_BEFORE_START: u64 = 2;
/// Seconds the splash is drawn before the start-up work runs. Frames alone are not enough: on
/// macOS the first frames are drawn before the window has come on screen, and work that blocks
/// the main thread then keeps it from coming on screen at all.
const SHOWN_BEFORE_START: f64 = 0.2;
/// Seconds the splash stays, from its first frame, before it fades out, so it is seen even where
/// starting is quick.
const SHOWN_AT_LEAST: f64 = 1.0;
/// Seconds it stays after the start-up work, counted from the first frame after it: where the
/// window comes on screen only once that work is done, the splash is still seen there.
const SHOWN_AFTER_START: f64 = 0.3;
const SLOGAN: &str = "Make music with your agent.";

#[derive(Debug, Clone)]
pub struct Splash {
    version: String,
    /// The frame it was first drawn in (`Context::cumulative_frame_nr`), and when (`InputState::time`).
    first_frame: Option<(u64, f64)>,
    /// The frame the start-up work was handed out in (`take_start`).
    start_frame: Option<u64>,
    /// When the first frame after the start-up work began.
    after_start: Option<f64>,
}

impl Splash {
    /// A splash that shows `version` (the app's `CARGO_PKG_VERSION`).
    pub fn new(version: &str) -> Self {
        Self { version: version.to_owned(), first_frame: None, start_frame: None, after_start: None }
    }

    /// Whether the start-up work runs now: true once, in the first frame after the splash has
    /// been drawn in `DRAWN_BEFORE_START` whole frames and for `SHOWN_BEFORE_START` seconds.
    /// Frames, not passes: egui may run a frame twice, and only a finished frame is on screen.
    pub fn take_start(&mut self, ctx: &Context) -> bool {
        let frame = ctx.cumulative_frame_nr();
        let now = ctx.input(|i| i.time);
        let shown = self.first_frame.is_some_and(|(first, since)| {
            frame >= first.saturating_add(DRAWN_BEFORE_START) && now - since >= SHOWN_BEFORE_START
        });
        let start = self.start_frame.is_none() && shown;
        if start {
            self.start_frame = Some(frame);
        }
        start
    }

    /// The start-up work has run, so the window is drawn under the splash.
    pub fn started(&self) -> bool {
        self.start_frame.is_some()
    }

    /// Whether it fades out now: the start-up work has run, and it has been on screen for
    /// `SHOWN_AT_LEAST` seconds and for `SHOWN_AFTER_START` seconds after that work.
    fn leaving(&self, now: f64) -> bool {
        let long_enough = self.first_frame.is_some_and(|(_, since)| now - since >= SHOWN_AT_LEAST);
        let after_start = self.after_start.is_some_and(|since| now - since >= SHOWN_AFTER_START);
        long_enough && after_start
    }

    /// Draws the splash over the whole window, above everything else. Until the start-up work
    /// has run and it has been seen long enough (`leaving`) it covers the window and keeps frames
    /// coming; then it fades out (at once with animations off). Returns false when it is gone and
    /// can be dropped.
    pub fn show(&mut self, ui: &Ui) -> bool {
        let ctx = ui.ctx();
        let now = ctx.input(|i| i.time);
        if self.after_start.is_none() && self.start_frame.is_some_and(|start| ctx.cumulative_frame_nr() > start) {
            self.after_start = Some(now);
        }
        let leaving = self.leaving(now);
        let opacity = motion::toward(ctx, Id::unique("splash-fade"), !leaving, motion::VALUE);
        if opacity <= 0.0 {
            return false;
        }
        if !leaving {
            ctx.request_repaint();
        }
        let area = ctx.content_rect();
        let id = Id::unique("splash");
        // A new area spends its first frame on an invisible sizing pass: give it its size, so the
        // splash is on screen (and read by screen readers) from its first frame.
        if egui::AreaState::load(ctx, id).is_none() {
            let state = egui::AreaState { pivot_pos: Some(area.min), size: Some(area.size()), ..Default::default() };
            let layer = egui::LayerId::new(egui::Order::Tooltip, id);
            ctx.memory_mut(|m| m.areas_mut().set_state(layer, state));
        }
        crate::kit::floating::area(ctx, id, crate::kit::floating::Kind::Own)
            .order(egui::Order::Tooltip)
            .fixed_pos(area.min)
            .show(ctx, |ui| {
                ui.set_min_size(area.size());
                self.draw(ui, area, opacity);
            });
        self.first_frame.get_or_insert((ctx.cumulative_frame_nr(), now));
        true
    }

    fn draw(&self, ui: &Ui, area: Rect, opacity: f32) {
        // Clicks on the window do nothing until it is there.
        let behind = ui.interact(area, Id::unique("splash-behind"), Sense::click_and_drag());
        let _swallowed = behind.clicked();
        let fade = |color: Color32| color.gamma_multiply(opacity);
        let painter = ui.painter_at(area);
        let night = ui.visuals().dark_mode;
        let ink = if night { Color32::from_rgb(246, 245, 238) } else { Color32::from_rgb(21, 37, 33) };
        let accent = if night { Color32::from_rgb(158, 228, 199) } else { Color32::from_rgb(16, 100, 82) };
        let paper = if night { Color32::from_rgb(16, 42, 41) } else { Color32::from_rgb(246, 245, 238) };
        painter.rect_filled(area, 0., fade(paper));
        let moving = motion::enabled(ui.ctx());
        let time =
            if moving { self.first_frame.map_or(0., |(_, start)| ui.input(|i| (i.time - start) as f32)) } else { 0. };
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| moving && area.contains(*p));
        let touch = pointer.map(|p| ((p.x - area.left()) / area.width(), 1. - (p.y - area.top()) / area.height()));
        // The website's idle spectrum. The audio device may not even be open during startup.
        for j in 0..32 {
            let k = j as f32 / 32.;
            let color = match (night, j < 12) {
                (true, true) => Color32::from_rgb(255, 226, 163),
                (true, false) => Color32::from_rgb(105, 233, 191),
                (false, true) => Color32::from_rgb(234, 121, 61),
                (false, false) => Color32::from_rgb(22, 121, 97),
            };
            let points = (0..=180)
                .map(|i| {
                    let r = i as f32 / 180.;
                    let lift = touch.map_or(0., |(x, y)| (-40. * (r - x).powi(2)).exp() * y);
                    egui::pos2(area.left() + r * area.width(), area.top() + ribbon(r, k, time, lift) * area.height())
                })
                .collect();
            painter.add(egui::Shape::line(
                points,
                egui::Stroke::new((area.width() / 1050.).clamp(0.65, 1.65), fade(color.gamma_multiply(0.66))),
            ));
        }

        let scale = (area.width() / 560.).min(area.height() / 430.).clamp(0.01, 1.35);
        let center = egui::pos2(area.center().x, area.top() + area.height() * 0.37);
        let mark = Rect::from_center_size(center - egui::vec2(0., 67. * scale), Vec2::splat(66. * scale));
        let unit = mark.width() / 44.;
        painter.rect_filled(mark, 13. * unit, fade(Color32::from_rgb(18, 74, 66)));
        for (x, y, h) in [(9., 19., 6.), (15.5, 13., 18.), (22., 8., 28.), (28.5, 15., 14.), (35., 19., 6.)] {
            let top = mark.min + egui::vec2(x, y) * unit;
            let bottom = top + egui::vec2(0., h * unit);
            let bar = Rect::from_two_pos(top, bottom).expand(1.8 * unit);
            painter.rect_filled(bar, 1.8 * unit, fade(Color32::from_rgb(255, 172, 118)));
        }
        let line = |y: f32, h: f32| {
            Rect::from_center_size(center + egui::vec2(0., y * scale), Vec2::new(area.width() * 0.95, h * scale))
        };
        let display = |size| egui::FontId::new(size * scale, egui::FontFamily::Name("pressure-display".into()));
        let title = line(5., 65.);
        widgets::text_in(&painter, title, Align2::CENTER_CENTER, "Pressure One", display(54.), fade(ink));
        name_for_readers(ui, title, "Pressure One");
        let slogan = line(53., 28.);
        widgets::text_in(&painter, slogan, Align2::CENTER_CENTER, SLOGAN, display(21.), fade(accent));
        name_for_readers(ui, slogan, SLOGAN);
        let version = line(89., 18.);
        let shown = format!("Version {}", self.version);
        widgets::text_in(&painter, version, Align2::CENTER_CENTER, &shown, theme::mono_font(12. * scale), fade(ink));
        name_for_readers(ui, version, &shown);
    }
}

// Keep the curves below the wordmark even at the strongest pointer lift.
fn ribbon(r: f32, k: f32, t: f32, lift: f32) -> f32 {
    let level = 0.22 + 0.10 * (t * 2.1 + r * 17.).sin() + 0.08 * (t + r * 30.).cos();
    let swell = (r * 10. + t * 0.76 + k * 3.7).sin() * 0.11 + (r * 18. - t * 0.54 - k * 4.2).cos() * 0.06;
    0.83 + k * 0.18 + 0.68 * swell - level * (1. - k) * 0.22 - lift * 0.055
}

/// Names a line of the splash for screen readers and tests.
fn name_for_readers(ui: &Ui, rect: Rect, label: &str) {
    let response = ui.interact(rect, Id::unique(("splash-line", label)), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
}

#[cfg(test)]
#[path = "splash_tests.rs"]
mod tests;
