// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws a file's card in the browser's Detail, Wave and Image views (`docs/spec/browser.md` ›
//! Views): its picture, its name, what is known of it and the shape of its sound. A file with no
//! picture shows its kind's icon, never one made up for it.

use std::sync::Arc;

use egui::epaint::{Mesh, RectShape};
use egui::{Align2, Color32, Painter, Pos2, Rect, TextureHandle, Vec2};

use super::results_layout::TILE_WORDS;
use super::visuals::Shape;
use super::{FileInfo, duration_text};
use crate::interaction::drop::ItemKind;
use crate::kit::theme::{self, PAD};
use crate::kit::waveform::Scale;
use crate::kit::widgets;
use crate::settings::view_settings::BrowserView;

/// The side of a picture beside words, and how round pictures are.
const ART: f32 = 30.0;
pub(super) const ROUND: f32 = 4.0;
/// The room a length takes at the right of a name in the Wave view.
const LENGTH: f32 = 38.0;

/// Where a card's parts go.
#[derive(Debug, Clone, Copy)]
pub(super) struct Parts {
    /// What lights under the pointer and when selected.
    pub(super) ground: Rect,
    pub(super) art: Rect,
    /// The button that previews it, over the picture.
    pub(super) play: Rect,
    pub(super) name: Rect,
    /// What is known of it; the Wave view has it at the right of the name.
    pub(super) facts: Rect,
    pub(super) wave: Option<Rect>,
}

/// The parts of a card at `rect`, `indent` in from its left as deep as it is in the tree.
pub(super) fn parts(view: BrowserView, rect: Rect, indent: f32) -> Parts {
    if view == BrowserView::Image {
        let art = Rect::from_min_size(rect.min, Vec2::splat(rect.width()));
        let line = |top: f32| {
            Rect::from_min_size(Pos2::new(rect.left() + 2.0, art.bottom() + top), Vec2::new(rect.width() - 4.0, 13.0))
        };
        return Parts {
            ground: rect.expand(2.0),
            art,
            // In the corner, so the picture itself is pressed to select and to drag.
            play: Rect::from_min_size(art.right_bottom() - Vec2::splat(26.0), Vec2::splat(22.0)),
            name: line(2.0),
            facts: line(TILE_WORDS - 13.0),
            wave: None,
        };
    }
    // Deep in the tree a narrow card keeps most of its width; narrow panes use a 24 pt thumbnail
    // so filenames stay readable.
    let narrow = rect.width() < 150.0;
    let pad = if narrow { 4.0 } else { PAD };
    let art_side = if narrow { 24.0 } else { ART };
    let gap = if narrow { 6.0 } else { 8.0 };
    let room = (rect.width() - 2.0 * pad - art_side - gap - 36.0).max(0.0);
    let left = rect.left() + pad + indent.min(rect.width() * 0.2).min(room);
    let art = Rect::from_min_size(Pos2::new(left, rect.center().y - art_side / 2.0), Vec2::splat(art_side));
    let (from, to) = (art.right() + gap, (rect.right() - pad).max(art.right() + gap));
    let line = |top: f32, bottom: f32| {
        Rect::from_min_max(Pos2::new(from, rect.top() + top), Pos2::new(to, rect.top() + bottom))
    };
    let (name, facts, wave) = match view {
        BrowserView::Wave => {
            let mut name = line(5.0, 19.0);
            // Keep the filename legible before spending space on the duration.
            if name.width() >= LENGTH + 52. {
                name.max.x -= LENGTH;
            }
            let facts = Rect::from_min_max(Pos2::new(name.right(), name.top()), Pos2::new(to, name.bottom()));
            (name, facts, Some(line(21.0, rect.height() - 5.0)))
        }
        _ => (line(6.0, 20.0), line(21.0, 34.0), None),
    };
    Parts { ground: rect, art, play: art, name, facts, wave }
}

/// What is known of a file, for the line under its name: its length, tempo and key, then what
/// kind of file it is.
pub(super) fn facts(info: &FileInfo, format: Option<&str>) -> String {
    let mut facts = Vec::new();
    facts.extend(info.seconds.map(duration_text).filter(|text| !text.is_empty()));
    facts.extend(info.tempo.map(tempo_text));
    facts.extend(info.key.clone());
    facts.extend(format.map(str::to_uppercase));
    facts.join(" · ")
}

/// A tempo as the browser writes it, `~` before one that was detected.
pub(super) fn tempo_text(tempo: suhina_media::info::Tempo) -> String {
    let mark = if tempo.source == suhina_media::info::TempoSource::Detected { "~" } else { "" };
    format!("{mark}{} BPM", (tempo.bpm * 100.0).round() / 100.0)
}

/// The colors of a waveform: the part played, and the rest.
#[derive(Clone, Copy)]
pub(super) struct WaveInks {
    pub(super) played: Color32,
    pub(super) ahead: Color32,
}

/// Draws the picture, or the kind's icon on a ground tinted with its color.
pub(super) fn paint_art(painter: &Painter, rect: Rect, art: Option<&Arc<TextureHandle>>, plain: (ItemKind, Color32)) {
    let (kind, color) = plain;
    match art {
        Some(texture) => {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.add(RectShape::filled(rect, ROUND, Color32::WHITE).with_texture(texture.id(), uv));
        }
        None => {
            painter.rect_filled(rect, ROUND, tinted(color));
            let side = (rect.width() * 0.4).clamp(12.0, 28.0);
            let icon = Rect::from_center_size(rect.center(), Vec2::splat(side));
            super::browser_view::icon(painter, icon, kind, color.gamma_multiply(0.85));
        }
    }
}

/// A picture's ground where there is none: the browser's own, tinted.
pub(super) fn tinted(color: Color32) -> Color32 {
    super::browser_fill("window").lerp_to_gamma(color, 0.14)
}

/// The preview's button over a picture: a disc of the browser's ground, so its glyph reads on
/// any picture.
pub(super) fn paint_play(painter: &Painter, button: Rect, playing: bool, ink: Color32) {
    painter.circle_filled(button.center(), 10.0, super::browser_fill("window").gamma_multiply(0.82));
    widgets::play_glyph(painter, button.center(), playing, ink, 8.0);
}

/// Draws a file's shape as bars, `played` of the way (0 … 1) in the played color.
pub(super) fn paint_wave(painter: &Painter, rect: Rect, shape: &Shape, scale: Scale, played: f32, inks: WaveInks) {
    const PITCH: f32 = 2.5;
    const BAR: f32 = 1.5;
    let bars = (rect.width() / PITCH).floor().max(0.0) as usize;
    if bars == 0 || shape.is_empty() || !rect.is_positive() {
        return;
    }
    let half = rect.height() / 2.0;
    let mut mesh = Mesh::default();
    for bar in 0..bars {
        let from = bar * shape.len() / bars;
        let to = ((bar + 1) * shape.len() / bars).max(from + 1);
        let columns = shape.get(from..to).unwrap_or_default();
        let (low, high) = columns.iter().fold((0.0f32, 0.0f32), |(l, h), c| (l.min(c.0), h.max(c.1)));
        let (top, bottom) = (rect.center().y - scale.apply(high) * half, rect.center().y - scale.apply(low) * half);
        let x = rect.left() + bar as f32 * PITCH;
        // Silence is a line of dots.
        let bar_rect = Rect::from_min_max(
            Pos2::new(x, top.min(rect.center().y - 0.5)),
            Pos2::new(x + BAR, bottom.max(rect.center().y + 0.5)),
        );
        let done = (bar as f32 + 0.5) / (bars as f32) < played;
        mesh.add_colored_rect(bar_rect, if done { inks.played } else { inks.ahead });
    }
    painter.add(mesh);
}

/// Draws a MIDI file's notes, as the preview strip does.
pub(super) fn paint_notes(painter: &Painter, rect: Rect, info: &FileInfo, played: f32, inks: WaveInks) {
    let Some(notes) = info.notes.as_ref().filter(|notes| !notes.is_empty()) else { return };
    let (low, high) = notes.iter().fold((127u8, 0u8), |(low, high), note| (low.min(note.2), high.max(note.2)));
    let span = f32::from(high.saturating_sub(low).max(1));
    let beats = info.beats.max(1.0);
    let mut mesh = Mesh::default();
    // More notes than this in a strip a few points high would only be a smear.
    for (start, length, key) in notes.iter().take(2048) {
        let at = |beat: f64| rect.left() + (beat / beats).clamp(0.0, 1.0) as f32 * rect.width();
        let y = rect.bottom() - 2.0 - f32::from(key.saturating_sub(low)) / span * (rect.height() - 2.0);
        let (from, to) = (at(*start), at(start + length));
        let note = Rect::from_min_max(Pos2::new(from, y), Pos2::new((to - 0.5).max(from + 1.0), y + 1.5));
        let done = played > 0.0 && (start / beats) as f32 <= played;
        mesh.add_colored_rect(note, if done { inks.played } else { inks.ahead });
    }
    painter.add(mesh);
}

/// The Wave view's strip while the file is being read, or why it has no waveform.
pub(super) fn paint_no_wave(painter: &Painter, rect: Rect, why: Option<&str>, ink: Color32) {
    match why {
        Some(why) => widgets::text_in(painter, rect, Align2::LEFT_CENTER, why, theme::ui_font(theme::TEXT_TINY), ink),
        None => {
            painter.hline(rect.x_range(), rect.center().y, theme::hairline(ink.gamma_multiply(0.5)));
        }
    }
}

/// The four views' icons, 12 pt.
pub(super) fn paint_view_icon(painter: &Painter, center: Pos2, view: BrowserView, color: Color32) {
    let bar = |x: f32, y: f32, width: f32, height: f32| {
        painter.rect_filled(Rect::from_min_size(center + Vec2::new(x, y), Vec2::new(width, height)), 0.0, color);
    };
    match view {
        BrowserView::List => {
            for y in [-4.0, -0.5, 3.0] {
                bar(-5.0, y, 10.0, 1.0);
            }
        }
        BrowserView::Detail => {
            for y in [-4.5, 0.5] {
                bar(-5.0, y, 4.0, 4.0);
                bar(0.5, y + 0.5, 4.5, 1.0);
                bar(0.5, y + 2.5, 3.0, 1.0);
            }
        }
        BrowserView::Wave => {
            for (x, height) in [(-5.0, 3.0), (-2.75, 8.0), (-0.5, 5.0), (1.75, 9.0), (4.0, 3.0)] {
                bar(x, -height / 2.0, 1.0, height);
            }
        }
        BrowserView::Image => {
            for (x, y) in [(-4.5, -4.5), (0.5, -4.5), (-4.5, 0.5), (0.5, 0.5)] {
                bar(x, y, 4.0, 4.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_media::info::{Tempo, TempoSource};

    #[test]
    fn a_cards_parts_stay_inside_it_at_every_width() {
        for width in [68.0, 95.0, 195.0, 640.0] {
            for (view, height) in
                [(BrowserView::Detail, 40.0), (BrowserView::Wave, 42.0), (BrowserView::Image, width + TILE_WORDS)]
            {
                let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(width, height));
                for indent in [0.0, 300.0] {
                    let parts = parts(view, rect, indent);
                    for part in [parts.art, parts.play, parts.name, parts.facts].into_iter().chain(parts.wave) {
                        assert!(
                            rect.expand(0.01).contains_rect(part),
                            "{view:?} {width} {indent}: {part:?} in {rect:?}"
                        );
                    }
                    if view != BrowserView::Image {
                        assert!(parts.name.left() >= parts.art.right() && parts.name.width() > 10.0);
                    }
                }
            }
        }
    }

    #[test]
    fn facts_say_only_what_is_known() {
        assert_eq!(facts(&FileInfo::default(), Some("wav")), "WAV");
        let info = FileInfo {
            seconds: Some(2.0),
            tempo: Some(Tempo { bpm: 120.0, source: TempoSource::Detected }),
            key: Some("Am".into()),
            ..FileInfo::default()
        };
        assert_eq!(facts(&info, Some("mp3")), "0:02.0 · ~120 BPM · Am · MP3");
        assert_eq!(facts(&FileInfo::default(), None), "");
    }
}
