// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The ruler controls transport independently of the fixed clip editing grid.
use super::*;
use suhina_engine::model::Meter;

pub(crate) fn step(width: f32, bar: f64, triplet: bool) -> f64 {
    let chosen = crate::interaction::timeline_grid::adaptive_step(14., triplet, width, bar);
    if chosen > 1. { bar } else { chosen.min(bar) }
}

pub(crate) fn position(meter: &Meter, raw: f64, width: f32, choice: PianoGrid, free: bool) -> (f64, f64) {
    let raw = if raw.is_finite() { raw.max(0.) } else { 0. };
    let here = meter.position(raw);
    let spacing = step(width, here.bar_beats, choice.triplet);
    let grid = TimelineGrid { step: spacing, bar_beats: here.bar_beats, snaps: choice.snap };
    let beat = if free || !choice.snap {
        ruler_beat(raw, grid, true)
    } else if spacing >= here.bar_beats {
        here.bar_start
    } else {
        here.bar_start + grid.place(raw - here.bar_start, false, false)
    };
    (beat, spacing)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ruler_follows_zoom_even_with_fixed_clip_grid() {
        let meter = suhina_session::blank_project().transport.meter();
        let choice = PianoGrid::from_value("1 bar");
        for (w, step, snapped) in
            [(8., 4., 4.), (16., 1., 7.), (32., 0.5, 6.5), (64., 0.25, 6.75), (128., 0.125, 6.625)]
        {
            assert_eq!(position(&meter, 6.67, w, choice, false), (snapped, step));
        }
        assert_eq!(position(&meter, 6.67, 8., choice, true).0, 6.67);
        assert_eq!(position(&meter, 6.67, 8., choice.toggle_snap(), false).0, 6.67);
        assert_eq!(position(&meter, -2., 128., choice, false).0, 0.);
        assert_eq!(position(&meter, 0.34, 48., choice.toggle_triplet(), false).0, 1. / 3.);
    }
}
