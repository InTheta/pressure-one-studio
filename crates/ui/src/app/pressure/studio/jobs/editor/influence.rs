// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Leave optional sliders out of a request until the musician moves one. Auto is not zero.
use super::*;
use crate::kit::element::{caption_ink, hint_ink};
use egui::{Align2, Key, Modifiers, Pos2, Rect, Role, Sense, WidgetInfo, vec2};

/// One optional control of a request.
struct Control {
    key: &'static str,
    name: &'static str,
    /// What its two ends do.
    ends: (&'static str, &'static str),
    /// How far it goes, in the steps it is shown in.
    max: f64,
    unit: &'static str,
    /// Where the handle rests, and where the keys start from, while it is Auto.
    rest: f64,
}

const WEIRDNESS: Control = Control {
    key: "weirdness",
    name: "Weirdness",
    ends: ("Conventional", "Experimental"),
    max: 100.,
    unit: "%",
    rest: 50.,
};
const STYLE: Control = Control {
    key: "style_influence",
    name: "Style Influence",
    ends: ("Loose", "Close to your style"),
    max: 100.,
    unit: "%",
    rest: 50.,
};
const AUDIO: Control = Control {
    key: "audio_influence",
    name: "Audio Influence",
    ends: ("Free", "Close to the source"),
    max: 100.,
    unit: "%",
    rest: 50.,
};
/// Suno takes whole steps here, not a share.
const VARIETY: Control = Control {
    key: "variety",
    name: "Variety",
    ends: ("Style as written", "Style reimagined"),
    max: 4.,
    unit: "",
    rest: 2.,
};

/// Suno's names for the steps of Variety.
const STEPS: [&str; 5] = ["Off", "Normal", "High", "Extra", "Max"];

#[derive(Debug, PartialEq)]
enum Change {
    Auto,
    Set(f64),
}

/// The slider's track: a click or a drag sets it, and with the keys on it Left and Right move it by
/// one step, with Shift by ten, Home and End to its ends and Delete back to Auto.
fn track(ui: &mut Ui, control: &Control, value: Option<f64>) -> Option<Change> {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 18.));
    let id = ui.scope_id().with("influence-track");
    let response = ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let shown = value.unwrap_or(control.rest).clamp(0., control.max);
    let name = match value {
        Some(value) if control.unit.is_empty() => format!("{}: {value}", control.name),
        Some(value) => format!("{}: {value} {}", control.name, control.unit),
        None => format!("{}: Auto", control.name),
    };
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Slider, ui.is_enabled(), &name);
        info.value = value;
        info
    });
    let rail = rect.shrink2(vec2(5., 0.));
    widgets::slider_face(ui, ui.painter(), rail, &response, (shown / control.max) as f32, value.is_some());
    show_focus(ui, &response);
    if response.double_clicked() {
        return Some(Change::Auto);
    }
    let mut next = None;
    if (response.clicked() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
        && rail.width() > 0.
    {
        response.request_focus();
        next = Some(f64::from((pointer.x - rail.left()) / rail.width()).clamp(0., 1.) * control.max);
    }
    if response.has_focus() {
        ui.memory_mut(|m| {
            let filter = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
            m.set_focus_lock_filter(response.id, filter);
        });
        let coarse = if control.max > 10. { 10. } else { 1. };
        let (steps, edge, auto) = ui.input_mut(|i| {
            let mut steps = 0.;
            // With Shift first: a plain pattern also takes a key pressed with Shift.
            for (modifiers, size) in [(Modifiers::SHIFT, coarse), (Modifiers::NONE, 1.)] {
                steps += i.count_and_consume_key(modifiers, Key::ArrowRight) as f64 * size;
                steps -= i.count_and_consume_key(modifiers, Key::ArrowLeft) as f64 * size;
            }
            let home = i.consume_key(Modifiers::NONE, Key::Home).then_some(0.);
            let end = i.consume_key(Modifiers::NONE, Key::End).then_some(control.max);
            let auto = i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace);
            (steps, home.or(end), auto)
        });
        if auto {
            return value.is_some().then_some(Change::Auto);
        }
        if edge.is_some() {
            next = edge;
        } else if steps != 0. {
            next = Some(shown + steps);
        }
    }
    let next = next?.round().clamp(0., control.max);
    (Some(next) != value).then_some(Change::Set(next))
}

/// Its name, its value as a field, the way back to Auto, and the track. `reason` says why it
/// cannot be set. A value that is already there can always be removed.
fn row(ui: &mut Ui, operation: &str, control: &Control, value: Option<f64>, reason: Option<&str>) -> Option<Change> {
    let mut change = None;
    ui.push_id(control.key, |ui| {
        ui.spacing_mut().item_spacing.y = 1.;
        ui.horizontal_wrapped(|ui| {
            help::named(ui, control.name, help::text(operation, control.key));
            if control.unit.is_empty()
                && let Some(step) = value.and_then(|value| STEPS.get(value as usize))
            {
                crate::kit::controls::note(ui, step);
            }
            if ui.available_size_before_wrap().x < 106. {
                ui.end_row();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let Some(mut number) = value else {
                    crate::kit::controls::note(ui, if reason.is_some() { "Unavailable" } else { "Auto" });
                    return;
                };
                let auto = crate::kit::controls::button_named(ui, "Auto", &format!("Set {} to Auto", control.name))
                    .on_hover_text("Leave this out of the request, so Suno decides");
                show_focus(ui, &auto);
                if auto.clicked() {
                    change = Some(Change::Auto);
                }
                ui.add_enabled_ui(reason.is_none(), |ui| {
                    let drag = egui::DragValue::new(&mut number).speed(0.5).range(0.0..=control.max).max_decimals(0);
                    let field = widgets::number_input(ui, None, drag.suffix(control.unit));
                    let name = format!("{} value", control.name);
                    field.widget_info(|| WidgetInfo::labeled(Role::SpinButton, ui.is_enabled(), &name));
                    if field.changed() && number.is_finite() {
                        change = Some(Change::Set(number.round().clamp(0., control.max)));
                    }
                });
            });
        });
        let moved = ui.add_enabled_ui(reason.is_none(), |ui| track(ui, control, value)).inner;
        change = change.take().or(moved);
        let (_, ends) = ui.allocate_space(vec2(ui.available_width(), 13.));
        let font = theme::ui_font(theme::TEXT_SMALL);
        let words = |rect: Rect, align, text: &str, ink| {
            widgets::text_in(ui.painter(), rect, align, text, font.clone(), ink);
        };
        if let Some(reason) = reason {
            words(ends, Align2::LEFT_CENTER, reason, caption_ink());
        } else {
            let half = ends.center().x;
            words(
                Rect::from_min_max(ends.min, Pos2::new(half - 2., ends.bottom())),
                Align2::LEFT_CENTER,
                control.ends.0,
                hint_ink(),
            );
            words(
                Rect::from_min_max(Pos2::new(half - 10., ends.top()), ends.max),
                Align2::RIGHT_CENTER,
                control.ends.1,
                hint_ink(),
            );
        }
    });
    change
}

/// The sliders of a song request. `granted` is what the account offers and `source` whether the
/// request has audio to follow.
pub(super) fn influences(ui: &mut Ui, settings: &mut Value, operation: &str, granted: bool, source: bool) {
    let mut controls = settings["controls"].clone();
    for control in [&WEIRDNESS, &STYLE, &AUDIO, &VARIETY] {
        let share = control.max > 10.;
        let value = controls[control.key].as_f64().map(|v| if share { (v * 100.).round() } else { v });
        let reason = if share && !granted {
            Some("Not in your Suno plan")
        } else if control.key == AUDIO.key && !source {
            Some("Choose a voice or rework a song")
        } else {
            None
        };
        match row(ui, operation, control, value, reason) {
            Some(Change::Set(v)) => {
                controls[control.key] = if share { json!(v / 100.) } else { json!(v as u64) };
            }
            Some(Change::Auto) => {
                if let Some(values) = controls.as_object_mut() {
                    values.remove(control.key);
                }
            }
            None => (),
        }
    }
    if controls.as_object().is_some_and(|o| !o.is_empty()) {
        settings["controls"] = controls;
    } else if let Some(o) = settings.as_object_mut() {
        o.remove("controls");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    fn sliders(settings: Value, granted: bool, source: bool) -> Harness<'static, Value> {
        Harness::builder()
            .allow_missing_glyphs()
            .with_size(vec2(230., 320.))
            .build_ui_state(move |ui, v: &mut Value| influences(ui, v, "cover", granted, source), settings)
    }

    #[test]
    fn the_keys_move_a_slider_and_give_it_back_to_suno() {
        let mut h = sliders(json!({}), true, true);
        h.run();
        assert_eq!(h.state(), &json!({}));
        h.get_by_label("Weirdness: Auto").focus();
        h.run();
        h.key_press(Key::ArrowRight);
        h.run();
        assert_eq!(h.state()["controls"], json!({"weirdness":0.51}));
        h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
        h.run();
        assert_eq!(h.state()["controls"], json!({"weirdness":0.41}));
        h.key_press(Key::Home);
        h.run();
        assert_eq!(h.state()["controls"], json!({"weirdness":0.0}), "zero is a value, not Auto");
        h.key_press(Key::Delete);
        h.run();
        assert_eq!(h.state(), &json!({}));
    }

    #[test]
    fn variety_is_a_whole_step_and_the_rest_are_fractions() {
        let mut h = sliders(json!({"controls":{"variety":3,"style_influence":1.0}}), true, false);
        h.run();
        h.get_by_label("Style Influence: 100 %");
        h.get_by_label("Variety: 3").focus();
        h.run();
        h.key_press(Key::ArrowRight);
        h.key_press(Key::ArrowRight);
        h.run();
        assert_eq!(h.state()["controls"], json!({"variety":4,"style_influence":1.0}));
        assert!(h.state()["controls"]["variety"].is_u64());
        assert!(h.get_by_label("Audio Influence: Auto").accesskit_node().is_disabled());
    }

    #[test]
    fn a_value_the_account_lost_can_still_be_removed() {
        let mut h = sliders(json!({"controls":{"weirdness":0.2,"variety":0}}), false, true);
        h.run();
        assert!(h.get_by_label("Weirdness: 20 %").accesskit_node().is_disabled());
        assert!(!h.get_by_label("Variety: 0").accesskit_node().is_disabled());
        h.get_by_label("Set Weirdness to Auto").click();
        h.run();
        assert_eq!(h.state()["controls"], json!({"variety":0}));
    }
}
