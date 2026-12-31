// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where each result goes in the browser's List, Detail, Wave and Image views
//! (`docs/spec/browser.md` › Views).
//!
//! The browser keeps its scroll in *list units*: the row's place in the list times the List
//! view's row height. What scrolls to a row by that rule reaches it in every view, and changing
//! the view keeps the first row shown. [`ResultsLayout::offset`] and [`ResultsLayout::scroll`]
//! turn it into points of the view and back.

use std::sync::Arc;

use egui::{Pos2, Rect, Vec2};

use super::Row;
use crate::interaction::drop::ItemKind;
use crate::kit::theme::BROWSER_ROW;
use crate::settings::view_settings::BrowserView;

/// A row that is not a file's card (a folder, a heading, a device, a preset) in the views other
/// than List.
const COMPACT: f32 = 22.0;
const DETAIL: f32 = 40.0;
const WAVE: f32 = 42.0;
/// The Image view's narrowest tile, the air round the tiles, and the words under a picture.
const TILE: f32 = 68.0;
const GAP: f32 = 6.0;
pub(super) const TILE_WORDS: f32 = 28.0;

/// Whether `row` shows as a card: a file with something to show besides its name. What opens
/// stays a row except for playable songs with stems. A song with no local file is a card
/// too: it says why it has no waveform.
pub(super) fn is_card(row: &Row) -> bool {
    (!row.opens || row.song_branch())
        && (matches!(row.item.kind, ItemKind::Sample | ItemKind::Midi | ItemKind::Project)
            || super::no_local_audio(&row.item))
}

/// The results laid out for one view at one width.
#[derive(Debug, Clone)]
pub(super) struct ResultsLayout {
    rows: Arc<Vec<Row>>,
    view: BrowserView,
    width: f32,
    /// Each row's place from the top left of the results; empty for List, whose rows are a
    /// multiplication.
    places: Vec<Rect>,
    height: f32,
}

impl ResultsLayout {
    pub(super) fn new(rows: Arc<Vec<Row>>, view: BrowserView, width: f32) -> Self {
        let mut places = Vec::new();
        let mut height = rows.len() as f32 * BROWSER_ROW;
        if view != BrowserView::List {
            places.reserve_exact(rows.len());
            let room = (width - GAP * 2.0).max(1.0);
            let columns = ((room + GAP) / (TILE + GAP)).floor().max(1.0);
            let tile = ((room - GAP * (columns - 1.0)) / columns).max(1.0);
            let tile_height = tile + TILE_WORDS;
            let (mut y, mut column) = (0.0, 0.0);
            for row in rows.iter() {
                if view == BrowserView::Image && is_card(row) {
                    if column >= columns {
                        column = 0.0;
                        y += tile_height + GAP;
                    }
                    let at = Pos2::new(GAP + column * (tile + GAP), y + GAP);
                    places.push(Rect::from_min_size(at, Vec2::new(tile, tile_height)));
                    column += 1.0;
                    continue;
                }
                if column > 0.0 {
                    column = 0.0;
                    y += tile_height + GAP * 2.0;
                }
                let height = match view {
                    BrowserView::Detail if is_card(row) => DETAIL,
                    BrowserView::Wave if is_card(row) => WAVE,
                    _ => COMPACT,
                };
                places.push(Rect::from_min_size(Pos2::new(0.0, y), Vec2::new(width, height)));
                y += height;
            }
            height = if column > 0.0 { y + tile_height + GAP * 2.0 } else { y };
        }
        Self { rows, view, width, places, height }
    }

    /// Whether this is still the layout of `rows` in `view` at `width`.
    pub(super) fn fits(&self, rows: &Arc<Vec<Row>>, view: BrowserView, width: f32) -> bool {
        self.of(rows, view) && self.width == width
    }

    /// Whether this is a layout of `rows` in `view`, whatever its width.
    pub(super) fn of(&self, rows: &Arc<Vec<Row>>, view: BrowserView) -> bool {
        Arc::ptr_eq(&self.rows, rows) && self.view == view
    }

    /// The height of everything listed.
    pub(super) fn height(&self) -> f32 {
        self.height
    }

    /// Row `index`'s place from the top left of the results, unscrolled.
    pub(super) fn place(&self, index: usize) -> Rect {
        if self.view == BrowserView::List {
            let top = index as f32 * BROWSER_ROW;
            return Rect::from_min_size(Pos2::new(0.0, top), Vec2::new(self.width, BROWSER_ROW));
        }
        self.places.get(index).copied().unwrap_or(Rect::ZERO)
    }

    /// The rows that show between `top` and `bottom`.
    pub(super) fn visible(&self, top: f32, bottom: f32) -> std::ops::Range<usize> {
        if self.view == BrowserView::List {
            let first = (top / BROWSER_ROW).floor().max(0.0) as usize;
            let count = ((bottom - top) / BROWSER_ROW).ceil().max(0.0) as usize + 1;
            return first.min(self.rows.len())..first.saturating_add(count).min(self.rows.len());
        }
        let first = self.places.partition_point(|place| place.bottom() <= top);
        let last = self.places.partition_point(|place| place.top() < bottom);
        first..last.max(first)
    }

    /// The points above the top edge at `scroll`, which is in list units.
    pub(super) fn offset(&self, scroll: f32) -> f32 {
        if self.view == BrowserView::List || self.places.is_empty() {
            return scroll;
        }
        let at = (scroll / BROWSER_ROW).max(0.0);
        let index = (at.floor() as usize).min(self.places.len() - 1);
        let place = self.place(index);
        self.edge(place) + (at - index as f32).clamp(0.0, 1.0) * (place.bottom() - self.edge(place))
    }

    /// Where a row begins for the scroll: a tile with the air over it, so the first one can be
    /// scrolled all the way down.
    fn edge(&self, place: Rect) -> f32 {
        if self.view == BrowserView::Image && place.left() > 0.0 { place.top() - GAP } else { place.top() }
    }

    /// The list units of `offset` points: the other way round from [`Self::offset`].
    pub(super) fn scroll(&self, offset: f32) -> f32 {
        if self.view == BrowserView::List || self.places.is_empty() {
            return offset;
        }
        let index = self.places.partition_point(|place| place.bottom() <= offset).min(self.places.len() - 1);
        let place = self.place(index);
        let edge = self.edge(place);
        let into = ((offset - edge) / (place.bottom() - edge).max(1.0)).clamp(0.0, 1.0);
        // The next row would start exactly at 1.
        (index as f32 + into.min(0.999)) * BROWSER_ROW
    }

    /// The row an arrow key up or down goes to from `index`: the next line's nearest one.
    pub(super) fn line(&self, index: usize, down: bool) -> usize {
        let last = self.rows.len().saturating_sub(1);
        if self.view != BrowserView::Image {
            return index.saturating_add_signed(if down { 1 } else { -1 }).min(last);
        }
        let from = self.place(index);
        let same = |a: f32, b: f32| (a - b).abs() < 0.5;
        let step = |i: &usize| if down { i + 1 } else { i.wrapping_sub(1) };
        let mut line: Option<f32> = None;
        let mut best = index;
        let mut next = step(&index);
        while let Some(place) = self.places.get(next) {
            if !same(place.top(), from.top()) {
                let top = *line.get_or_insert(place.top());
                if !same(place.top(), top) {
                    break;
                }
                let away = |i: usize| (self.place(i).left() - from.left()).abs();
                if best == index || away(next) < away(best) {
                    best = next;
                }
            }
            next = step(&next);
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interaction::drop::BrowserItem;

    fn rows(kinds: &[ItemKind]) -> Arc<Vec<Row>> {
        let row = |(i, kind): (usize, &ItemKind)| Row {
            item: BrowserItem { key: i.to_string(), name: i.to_string(), kind: *kind, plugin: false },
            depth: 0,
            opens: *kind == ItemKind::Folder,
            open: true,
            context: None,
            columns: None,
            node: None,
        };
        Arc::new(kinds.iter().enumerate().map(row).collect())
    }

    const VIEWS: [BrowserView; 4] = [BrowserView::List, BrowserView::Detail, BrowserView::Wave, BrowserView::Image];

    #[test]
    fn every_view_places_each_row_once_inside_its_width() {
        let mut kinds = vec![ItemKind::Folder];
        kinds.extend([ItemKind::Sample; 7]);
        kinds.push(ItemKind::Folder);
        kinds.extend([ItemKind::Midi; 2]);
        let rows = rows(&kinds);
        for view in VIEWS {
            for width in [40.0, 95.0, 195.0, 640.0] {
                let layout = ResultsLayout::new(Arc::clone(&rows), view, width);
                let places: Vec<Rect> = (0..rows.len()).map(|i| layout.place(i)).collect();
                for (i, a) in places.iter().enumerate() {
                    assert!(a.is_positive() && a.left() >= 0.0 && a.right() <= width + 0.01, "{view:?} {width} {a:?}");
                    assert!(a.bottom() <= layout.height() + 0.01, "{view:?} {width}: {a:?} in {}", layout.height());
                    for b in places.iter().skip(i + 1) {
                        assert!(!a.shrink(0.1).intersects(b.shrink(0.1)), "{view:?} {width}: {a:?} over {b:?}");
                    }
                }
                assert_eq!(layout.visible(0.0, layout.height()), 0..rows.len());
            }
        }
    }

    #[test]
    fn scroll_in_list_units_reaches_the_same_row_in_every_view() {
        let rows = rows(&[ItemKind::Sample; 60]);
        for view in VIEWS {
            let layout = ResultsLayout::new(Arc::clone(&rows), view, 195.0);
            for index in [0, 7, 40] {
                let offset = layout.offset(index as f32 * BROWSER_ROW);
                let place = layout.place(index);
                assert_eq!(offset, layout.edge(place), "{view:?} row {index} at the top");
            }
            for offset in [0.0, 13.0, 250.5, 700.0] {
                let back = layout.offset(layout.scroll(offset));
                assert!((back - offset).abs() < 0.2, "{view:?}: {offset} came back as {back}");
            }
        }
    }

    #[test]
    fn up_and_down_move_by_lines_of_tiles() {
        let mut kinds = vec![ItemKind::Folder];
        kinds.extend([ItemKind::Sample; 5]);
        let layout = ResultsLayout::new(rows(&kinds), BrowserView::Image, 160.0);
        // Two to a line: the folder, 1 2, 3 4, 5.
        assert_eq!(layout.place(1).top(), layout.place(2).top());
        assert!(layout.place(3).top() > layout.place(2).top());
        assert_eq!([layout.line(0, true), layout.line(2, true), layout.line(4, true)], [1, 4, 5]);
        assert_eq!(
            [layout.line(5, true), layout.line(4, false), layout.line(1, false), layout.line(0, false)],
            [5, 2, 0, 0]
        );
    }

    #[test]
    fn a_remote_song_is_a_card_and_a_provider_folder_is_a_row() {
        let row = |key: &str| Row {
            item: BrowserItem { key: key.into(), name: "Same".into(), kind: ItemKind::Heading, plugin: false },
            depth: 0,
            opens: false,
            open: false,
            context: None,
            columns: None,
            node: None,
        };
        assert!(is_card(&row("studio:suno:a")) && is_card(&row("studio:missing:a")));
        assert!(!is_card(&row("studio:folder:a")) && !is_card(&row("heading")));
    }

    #[test]
    fn an_empty_list_has_no_height() {
        for view in VIEWS {
            let layout = ResultsLayout::new(Arc::default(), view, 195.0);
            assert_eq!((layout.height(), layout.visible(0.0, 100.0)), (0.0, 0..0));
            assert_eq!(layout.scroll(layout.offset(0.0)), 0.0);
        }
    }
}
