// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::app::pressure::studio::show_focus;
use crate::kit::controls::note;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Target {
    #[default]
    Streaming,
    Apple,
    Club,
}

impl Target {
    fn settings(self) -> (&'static str, f64, f64) {
        match self {
            Self::Streaming => ("Streaming", -14., -1.),
            Self::Apple => ("Apple", -16., -1.),
            Self::Club => ("Club", -9., -0.3),
        }
    }

    fn check(self, source: &Value, rate: u32, channels: u16) -> Preflight {
        let (_, lufs, ceiling) = self.settings();
        Preflight {
            peak_ok: source["true_peak_dbtp"].as_f64().map(|peak| peak <= ceiling),
            delta: source["integrated_lufs"].as_f64().map(|level| level - lufs),
            format_ok: matches!(rate, 44100 | 48000) && channels == 2,
        }
    }
}

struct Preflight {
    peak_ok: Option<bool>,
    delta: Option<f64>,
    format_ok: bool,
}

pub(super) fn show(ui: &mut Ui, source: &Value, rate: u32, channels: u16, pair: bool, suggest: bool) {
    ui.separator();
    note(ui, if pair { "Delivery preflight · B (aligned)" } else { "Delivery preflight · WAV" });
    let id = ui.make_persistent_id("delivery-target");
    let mut selected = ui.data(|d| d.get_temp::<Target>(id)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        for target in [Target::Streaming, Target::Apple, Target::Club] {
            let (name, lufs, peak) = target.settings();
            let label = format!("{name} delivery · {lufs} LUFS / ≤ {peak:.1} dBTP");
            let r = choice_word(ui, name, &label, selected == target).on_hover_text(label);
            show_focus(ui, &r);
            if r.clicked() {
                selected = target;
                ui.data_mut(|d| d.insert_temp(id, target));
            }
        }
    });
    let (_, lufs, peak) = selected.settings();
    let report = selected.check(source, rate, channels);
    note(ui, &format!("Target {lufs} LUFS / ≤ {peak:.1} dBTP"));
    note(
        ui,
        match report.peak_ok {
            Some(true) => "True peak · Pass",
            Some(false) => "True peak · Warn: clip risk",
            None => "True peak · Warn: unavailable",
        },
    );
    if suggest && report.peak_ok == Some(false) {
        note(ui, &format!("Lower the limiter ceiling to {peak:.1} dBTP or below, then export and measure again."));
    } else if suggest && report.delta.is_some_and(|db| db.abs() > 1.) {
        note(ui, "Compare at matched loudness before adjusting gain. Recheck true peak after any boost.");
    }
    let delta = report.delta.map_or_else(|| "Warn: unavailable".into(), |db| format!("{db:+.1} dB"));
    note(ui, &format!("Integrated · {delta}"));
    let layout = if channels == 2 { "stereo" } else { "mono" };
    let status = if report.format_ok { "Pass" } else { "Warn" };
    let format = note(ui, &format!("{rate} Hz {layout} · {status}"));
    if !report.format_ok {
        format.on_hover_text("Use 44.1 or 48 kHz stereo");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_compare_unrounded_peaks_and_signed_loudness() {
        for (target, ceiling, delta) in
            [(Target::Streaming, -1., 0.), (Target::Apple, -1., 2.), (Target::Club, -0.3, -5.)]
        {
            for (peak, pass) in [(ceiling - 0.01, true), (ceiling, true), (ceiling + 0.05, false)] {
                let source = json!({"true_peak_dbtp":peak, "integrated_lufs": -14.});
                let report = target.check(&source, 48000, 2);
                assert_eq!(report.peak_ok, Some(pass));
                assert_eq!(report.delta, Some(delta));
            }
        }
    }

    #[test]
    fn format_checks_original_channels_and_missing_levels_stay_unknown() {
        for (rate, channels, ok) in
            [(44100, 2, true), (48000, 2, true), (48000, 1, false), (22050, 2, false), (96000, 2, false)]
        {
            let report = Target::Streaming.check(&json!({}), rate, channels);
            assert_eq!(report.format_ok, ok);
            assert_eq!(report.delta, None);
            assert_eq!(report.peak_ok, None);
        }
    }
}
