// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Main's waveform under its row, colored by what it is made of: red where the bass is loudest,
//! green for the middle, blue for the treble (`docs/spec/arrangement-editing.md` › Main's
//! waveform). The app renders it on a worker; this draws the last one it has.

use std::sync::Arc;

use egui::epaint::{Mesh, Vertex};
use suhina_session::{BandPeak, MainWaveform, MainWaveformJob, MainWaveformStamp};

use super::*;
use crate::arrangement::timeline::MarkerFlag;
use crate::kit::waveform::bands;

const HEIGHT: f32 = 48.0;

/// Main's waveform lane: whether it shows, and the last waveform rendered for this project.
#[derive(Debug, Default)]
pub struct MainWaveformLane {
    pub open: bool,
    pub(crate) shown: Option<Arc<MainWaveform>>,
    /// What `shown` was rendered from, and the state of the project it is current for.
    pub(crate) source: Option<Arc<MainWaveformJob>>,
    pub(crate) stamp: Option<MainWaveformStamp>,
    /// The tracks were rendered too, for the clips.
    pub(crate) has_tracks: bool,
    /// `shown` is what the project sounds like now.
    pub(crate) current: bool,
    pub(crate) paused: bool,
    pub(crate) error: Option<String>,
}

impl MainWaveformLane {
    /// The height it takes under Main's row, the line before it included; 0 while it is closed.
    pub(super) fn height(&self) -> f32 {
        if self.open { HEIGHT + 1.0 } else { 0.0 }
    }

    /// The waveform it draws, when one was rendered.
    pub fn waveform(&self) -> Option<&MainWaveform> {
        self.shown.as_deref()
    }

    /// What its header says about the waveform.
    fn status(&self) -> &'static str {
        match (&self.error, &self.shown, self.current) {
            (Some(_), _, true) => "Could not render",
            (_, Some(waveform), true) if !waveform.notices.is_empty() => "Plug-in problems",
            (_, Some(_), true) => "Up to date",
            (_, _, false) if self.paused => "Paused for playback",
            (_, Some(_), false) => "Updating…",
            _ => "Rendering…",
        }
    }
}

/// The color of a stretch of sound: its bands' colors mixed by their levels, at full brightness.
fn band_color(peak: BandPeak) -> Color32 {
    let Some(mixed) = bands::mix(bands::squares(peak), bands::COLORS) else { return bands::COLORS[1] };
    let [r, g, b, _] = mixed.to_array();
    let most = f32::from(r.max(g).max(b)).max(1.0);
    let part = |value: u8| (f32::from(value) / most * 255.0).round() as u8;
    Color32::from_rgb(part(r), part(g), part(b))
}

/// What the lane is drawn on: a dark plate tinted by the theme's `panel`.
/// The bands' bright colors were lost on a light theme's panel.
fn lane_ground(panel: Color32) -> Color32 {
    bands::plate(panel.to_opaque(), false)
}

/// Where the lane is and which beats it shows.
pub(super) struct LanePlace {
    pub(super) time: Rect,
    pub(super) header: Rect,
    pub(super) scroll_x: f32,
    pub(super) beat_width: f32,
}

/// Draws the lane, its header, and `markers` as faint lines and bands over it.
pub(super) fn lane(
    ui: &Ui,
    painter: &egui::Painter,
    place: &LanePlace,
    state: &MainWaveformLane,
    markers: &[MarkerFlag],
) {
    let time = place.time;
    let inside = painter.with_clip_rect(time.intersect(painter.clip_rect()));
    let ground = lane_ground(panel_surface());
    inside.rect_filled(time, 0.0, ground);
    if let Some(waveform) = &state.shown {
        // Faint while the project has moved on from it.
        let opacity = if state.current { 1.0 } else { 0.45 };
        inside.add(egui::Shape::mesh(waveform_mesh(waveform, place, ui.pixels_per_point(), opacity)));
    }
    let x_of = |beat: f64| time.left() + (beat * f64::from(place.beat_width)) as f32 - place.scroll_x;
    for marker in markers {
        let ink = marker.color.map_or_else(|| crate::kit::element::MARKER.look().border(), rgb);
        // A light theme's own marker color is dark, as a deep one from the palette is.
        let ink = crate::kit::selection::readable(ink, ground);
        let x = x_of(marker.beat).round() + 0.5;
        if marker.length > 0.0 {
            let span = egui::Rangef::new(x, x_of(marker.beat + marker.length)).intersection(time.x_range());
            if span.span() > 0.0 {
                inside.rect_filled(Rect::from_x_y_ranges(span, time.y_range()), 0.0, ink.gamma_multiply(0.1));
            }
        }
        if time.x_range().contains(x) {
            inside.vline(x, time.y_range(), theme::hairline(ink.gamma_multiply(0.55)));
        }
    }

    // Its header: what it is, the bands' colors named, and how the render is doing.
    let header = place.header;
    let painter = painter.with_clip_rect(header.intersect(painter.clip_rect()));
    painter.rect_filled(header, 0.0, panel_surface());
    let status = state.status();
    let response = ui.interact(painter.clip_rect(), Id::unique("main-waveform-header"), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("Main RGB waveform: {status}")));
    let mut help =
        String::from("What Main plays, solos and mutes included: red below 250 Hz, green up to 2.5 kHz, blue above it");
    for note in state.error.iter().chain(state.shown.iter().flat_map(|w| &w.notices)) {
        help.push('\n');
        help.push_str(note);
    }
    response.on_hover_text(help);
    let label = crate::kit::element::LABEL.look();
    let (ink, faint) = (label.color_or(crate::kit::element::value_ink()), crate::kit::element::hint_ink());
    let inner = Rect::from_min_max(
        Pos2::new(header.left() + COLOR_BAND + PAD, header.top() + 4.0),
        Pos2::new(header.right() - PAD, header.bottom() - 4.0),
    );
    let (top, bottom) = inner.split_top_bottom_at_fraction(0.5);
    let small = theme::ui_font(theme::TEXT_SMALL);
    widgets::text_in(&painter, top, Align2::LEFT_CENTER, "RGB waveform", small.clone(), ink);
    let mut x = inner.left();
    for (name, color) in ["Low", "Mid", "High"].into_iter().zip(bands::COLORS) {
        painter.circle_filled(Pos2::new(x + 3.0, bottom.center().y), 3.0, color);
        let width = widgets::text_width(ui, name, small.clone());
        let words = Rect::from_min_size(Pos2::new(x + 9.0, bottom.top()), Vec2::new(width + 1.0, bottom.height()));
        widgets::text_in(&painter, words, Align2::LEFT_CENTER, name, small.clone(), faint);
        x = words.right() + 8.0;
    }
    let room = Rect::from_min_max(Pos2::new(x, bottom.top()), bottom.max);
    if status != "Up to date" && widgets::text_width(ui, status, small.clone()) <= room.width() {
        widgets::text_in(&painter, room, Align2::RIGHT_CENTER, status, small, faint);
    }
}

/// The waveform in `place`: a column a screen pixel wide each, as tall as the largest peak in it
/// (0 dBFS fills the lane).
fn waveform_mesh(waveform: &MainWaveform, place: &LanePlace, pixels_per_point: f32, opacity: f32) -> Mesh {
    let mut mesh = Mesh::default();
    if place.beat_width <= 0.0 {
        return mesh;
    }
    let step = 1.0 / pixels_per_point.max(0.5);
    let columns = (place.time.width() / step).ceil().clamp(0.0, 16_384.0) as u16;
    let beat_of = |offset: f32| f64::from((offset + place.scroll_x) / place.beat_width);
    let (middle, half) = (place.time.center().y, place.time.height() / 2.0 - 2.0);
    for column in 0..columns {
        let left = f32::from(column) * step;
        let peak = waveform.between(beat_of(left), beat_of(left + step));
        if peak.full <= 1e-4 {
            continue;
        }
        let color = band_color(peak).gamma_multiply(opacity);
        let reach = (peak.full.min(1.0) * half).max(step / 2.0);
        let (x0, x1) = (place.time.left() + left, place.time.left() + left + step);
        let first = mesh.vertices.len() as u32;
        for (x, y) in [(x0, middle - reach), (x1, middle - reach), (x1, middle + reach), (x0, middle + reach)] {
            mesh.vertices.push(Vertex { pos: Pos2::new(x, y), uv: egui::epaint::WHITE_UV, color });
        }
        mesh.indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    mesh
}

/// The switch of Main's waveform lane; whether it was clicked.
pub(super) fn waveform_button(ui: &Ui, painter: &egui::Painter, rect: Rect, on: bool) -> bool {
    let help = "Main's waveform, colored by low, middle and high frequencies";
    let (clicked, ink) = switch(ui, painter, rect, on, "main-waveform", "Toggle Main RGB waveform", help);
    // Bars about a middle line, as the lane draws them.
    let c = rect.center();
    for (dx, half) in [(-5.0, 1.5), (-2.5, 4.0), (0.0, 2.5), (2.5, 5.0), (5.0, 2.0)] {
        painter.vline(c.x + dx, c.y - half..=c.y + half, Stroke::new(1.3, ink));
    }
    clicked
}

/// The glyph of the corner's Resize all: three tracks, and an arrow up and down beside them.
pub(super) fn resize_all_glyph(painter: &egui::Painter, center: Pos2, ink: Color32) {
    let stroke = Stroke::new(1.3, ink);
    for dy in [-5.0, 0.0, 5.0] {
        painter.hline(center.x - 7.0..=center.x - 0.5, center.y + dy, stroke);
    }
    let x = center.x + 4.5;
    painter.vline(x, center.y - 5.5..=center.y + 5.5, stroke);
    for (tip, back) in [(-6.0, 2.8), (6.0, -2.8)] {
        let tip = Pos2::new(x, center.y + tip);
        painter.add(egui::Shape::line(vec![tip + Vec2::new(-2.8, back), tip, tip + Vec2::new(2.8, back)], stroke));
    }
}

/// The switch of RGB waveforms on audio clips; whether it was clicked.
pub(super) fn clips_button(ui: &Ui, painter: &egui::Painter, rect: Rect, on: bool) -> bool {
    let help = "clips' low, middle and high frequencies in red, green and blue";
    let (clicked, ink) = switch(ui, painter, rect, on, "clip-rgb", "Toggle RGB clip waveforms", help);
    // A bar a band, over the line they stand on.
    let c = rect.center();
    for (dx, height) in [(-4.0, 9.0), (0.0, 6.0), (4.0, 3.5)] {
        painter.vline(c.x + dx, c.y + 3.0 - height..=c.y + 3.0, Stroke::new(2.0, ink));
    }
    painter.hline(c.x - 5.5..=c.x + 5.5, c.y + 5.0, Stroke::new(1.0, ink));
    clicked
}

/// The switch of the marker row; whether it was clicked.
pub(super) fn markers_button(ui: &Ui, painter: &egui::Painter, rect: Rect, on: bool) -> bool {
    let help = "the markers under the ruler";
    let (clicked, ink) = switch(ui, painter, rect, on, "timeline-markers", "Toggle timeline markers", help);
    // A flag on its pole.
    let c = rect.center();
    painter.vline(c.x - 3.5, c.y - 5.0..=c.y + 5.5, Stroke::new(1.3, ink));
    let flag = vec![c + Vec2::new(-3.5, -5.0), c + Vec2::new(4.5, -2.5), c + Vec2::new(-3.5, 0.5)];
    painter.add(egui::Shape::convex_polygon(flag, ink, Stroke::NONE));
    clicked
}

/// A lit switch with a glyph its caller draws in the ink returned: its face, its ring while it has
/// the keys, its name and its tooltip.
fn switch(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    on: bool,
    id: &'static str,
    label: &str,
    help: &str,
) -> (bool, Color32) {
    let response = widgets::button_area(ui, rect, Id::unique(("arrangement-switch", id)), label);
    let widgets::Lit { el, toggle, lit } = widgets::lit_toggle_kind(
        ui,
        &response,
        crate::kit::element::BUTTON.id(id),
        &[crate::kit::element::Checked],
        on,
        "lanes",
    );
    let (fill, ink) = toggle.at(lit);
    widgets::toggle_face(painter, rect, &el, &response, fill, toggle.image(lit));
    drop(el);
    let verb = if on { "Hide" } else { "Show" };
    (response.on_hover_text(format!("{verb} {help}")).clicked(), ink)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stretch_takes_the_color_of_its_loudest_band() {
        let peak = |low, mid, high| band_color(BandPeak { low, mid, high, full: 1.0 });
        let [r, g, b, _] = peak(0.8, 0.02, 0.0).to_array();
        assert!(r > g && r > b, "bass is red: {r} {g} {b}");
        let [r, g, b, _] = peak(0.02, 0.5, 0.02).to_array();
        assert!(g > r && g > b, "the middle is green: {r} {g} {b}");
        let [r, g, b, _] = peak(0.0, 0.02, 0.3).to_array();
        assert!(b > r && b > g, "treble is blue: {r} {g} {b}");
        // Nothing, or a value gone wrong, is still a color.
        assert_eq!(peak(0.0, 0.0, 0.0), bands::COLORS[1]);
        assert_eq!(peak(f32::INFINITY, 0.0, 0.0), bands::COLORS[1]);
    }

    #[test]
    fn every_band_reads_on_the_lane_whatever_the_themes_panel() {
        let peak = |low, mid, high| BandPeak { low, mid, high, full: 1.0 };
        let sounds = [peak(1.0, 0.0, 0.0), peak(0.0, 1.0, 0.0), peak(0.0, 0.0, 1.0), peak(1.0, 0.7, 0.45)];
        for panel in [Color32::WHITE, Color32::from_rgb(243, 246, 244), Color32::from_rgb(16, 17, 20), Color32::BLACK] {
            for sound in sounds {
                let contrast = theme::text_contrast(band_color(sound), lane_ground(panel));
                assert!(contrast >= 3.0, "{sound:?} on {panel:?}: {contrast}");
            }
        }
    }

    #[test]
    fn the_mesh_draws_only_where_there_is_sound() {
        let loud = BandPeak { low: 0.5, mid: 0.0, high: 0.0, full: 0.5 };
        let waveform = MainWaveform::new(1.0, vec![BandPeak::default(), loud, BandPeak::default()], Vec::new());
        let time = Rect::from_min_size(Pos2::ZERO, Vec2::new(40.0, 48.0));
        let place = LanePlace { time, header: time, scroll_x: 0.0, beat_width: 8.0 };
        let mesh = waveform_mesh(&waveform, &place, 1.0, 1.0);
        assert_eq!(mesh.vertices.len(), 4 * 8, "eight columns, the second beat");
        assert!(mesh.vertices.iter().all(|v| (8.0..=16.0).contains(&v.pos.x)));
        assert!(mesh.vertices.iter().all(|v| (v.pos.y - 24.0).abs() == 11.0), "half of the lane's reach");
    }
}
