// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::{ParamKind, Unit};
use suhina_device_sdk::{builtin::Layout, ui::*};

fn add(ui: &mut DeviceUi, page: u8, index: Option<usize>, bounds: [f32; 4], caption: &str) {
    let spec = index.and_then(|i| PARAMS.get(i));
    let mut x = spec.map(|p| UiBinding::new(p.id.to_string()));
    let mut y = None;
    let mut gesture = UiGesture::Drag;
    let widget = match spec {
        None if caption == "Waveform" => {
            gesture = UiGesture::Position;
            Widget::SampleWaveform
        }
        None => Widget::Label { label: caption.into() },
        Some(p) => match p.kind {
            ParamKind::Choice(_) => {
                gesture = UiGesture::Menu;
                Widget::Menu
            }
            ParamKind::Toggle => {
                gesture = UiGesture::Toggle;
                Widget::Button { label: p.name.to_string(), off_label: None, indicator: true }
            }
            _ => {
                y = x.take();
                if let Some(binding) = &mut y {
                    binding.logarithmic = matches!(p.id.as_ref(), "speed" | "cutoff");
                }
                Widget::Dial {
                    label: caption.into(),
                    decimals: if matches!(p.kind, ParamKind::Integer) { 0 } else { 2 },
                    format: match p.unit {
                        Unit::Percent => TextFormat::Percent,
                        Unit::Hertz => TextFormat::Frequency,
                        Unit::Decibels => TextFormat::Decibels,
                        _ => TextFormat::Number,
                    },
                    image: None,
                    readout: None,
                }
            }
        },
    };
    let name = spec.map_or_else(|| caption.into(), |p| p.name.to_string());
    ui.controls.push(CustomControl {
        id: format!("breaklab_{}", ui.controls.len()),
        name: name.clone(),
        tooltip: name,
        bounds,
        widget: Some(widget),
        gesture,
        x,
        y,
        drawing: vec![],
        active_when: None,
        visible_when: (page < 5).then(|| {
            UiValue::Expression(Box::new(UiExpression::Equal {
                a: UiValue::parameter("page", false),
                b: f32::from(page).into(),
            }))
        }),
    });
}
pub fn layout() -> Layout {
    let mut ui = DeviceUi {
        size: [900., 168.],
        viewport_size: Some([900., 168.]),
        hidden_parameters: PARAMS.iter().map(|p| p.id.to_string()).collect(),
        ..DeviceUi::default()
    };
    add(&mut ui, 5, Some(Page as usize), [0., 0., 112., 24.], "Page");
    add(
        &mut ui,
        5,
        None,
        [120., 0., 555., 24.],
        "Root+  Pads      60  Pattern      61  Jungle      62  Vocal      63  Fill",
    );
    for hits in 2..=16 {
        add(&mut ui, 5, None, [679., 0., 219., 24.], &format!("Hits raised to {hits}"));
        if let Some(c) = ui.controls.last_mut() {
            c.visible_when = Some(UiValue::Expression(Box::new(UiExpression::Equal {
                a: UiValue::Expression(Box::new(UiExpression::Readout { index: 0 })),
                b: (hits as f32).into(),
            })));
        }
    }
    add(&mut ui, 0, None, [0., 28., 900., 80.], "Waveform");
    let mut row = |page: u8, top: f32, keys: &[Key]| {
        let w = 900. / keys.len() as f32;
        for (i, k) in keys.iter().enumerate() {
            let index = *k as usize;
            let label = &PARAMS[index].name;
            let x = i as f32 * w;
            if matches!(PARAMS[index].kind, ParamKind::Choice(_)) {
                add(&mut ui, page, None, [x, top, w - 4., 18.], label);
                add(&mut ui, page, Some(index), [x, top + 20., w - 4., 25.], label);
            } else {
                add(&mut ui, page, Some(index), [x, top, w - 4., 54.], label);
            }
        }
    };
    row(0, 112., &[Playback, SliceBy, Sensitivity, Start, End, Root, Sync, Bpm, Fit]);
    row(2, 38., &[Style, Bars, Seed, Variation, Fill, Swing]);
    row(2, 104., &[Speed, Ramp, Pitch, Reverse, Stutter, Chop]);
    row(3, 38., &[Filter, Cutoff, Resonance, Drive]);
    row(3, 104., &[Echo, Feedback, Width, Gain]);
    row(4, 30., &[Grid, Meter, Kick, Snare, StrikePitch]);
    add(
        &mut ui,
        4,
        None,
        [0., 88., 900., 22.],
        "Triplets play 2 + 1 hits per pair without swing. Higher Hits, Stutter or style rolls take priority.",
    );
    add(
        &mut ui,
        4,
        None,
        [0., 112., 900., 22.],
        "Kick and snare alternate on quarter notes outside Vocal. Zero keeps the step. Pitch per hit is in semitones.",
    );
    add(
        &mut ui,
        4,
        None,
        [0., 136., 900., 22.],
        "Pattern meter uses the first 16, 14 or 10 steps. The project meter stays unchanged.",
    );
    for i in 0..16 {
        let x = 60. + 52.5 * i as f32;
        add(&mut ui, 1, None, [x, 28., 51., 17.], &format!("{:02}", i + 1));
        for (top, key) in [(47., Step01), (108., Roll01)] {
            add(&mut ui, 1, Some(key as usize + i), [x, top, 51., 55.], "");
        }
    }
    add(&mut ui, 1, None, [0., 52., 58., 28.], "Slice");
    add(&mut ui, 1, None, [0., 113., 58., 28.], "Hits");
    Layout { ui: Some(ui), ..Default::default() }
}
