// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Identical deterministic stimulus for native and WebAssembly qualification only.
use suhina_device_api::{NoteEvent, ProcessContext, Role};
use suhina_device_registry::{DEVICES, create};

pub fn run(index: usize) -> Option<Vec<f32>> {
    let info = *DEVICES.get(index)?;
    let mut device = create(&info.id, 48000.0)?;
    device.prepare(48000.0).ok()?;
    for (i, p) in info.params.iter().enumerate() {
        let value = match (info.id.as_ref(), p.id.as_ref()) {
            ("utility", "gain") => -6.0,
            ("eq", "a3On" | "a3InUse") | ("dub-roll", "hold") => 1.0,
            ("eq", "a3Gain") | ("stem-eq", "low") => 6.0,
            ("bass-control", "threshold") => -60.0,
            ("clarity", "threshold") => -6.0,
            ("pitch", "pitch") => 3.0,
            _ => p.default,
        };
        device.set_param(i, value);
    }
    if let Some(source) = device.samples() {
        let sample: Vec<_> = (0..48000).map(|i| (i % 97) as f32 / 194.0 - 0.25).collect();
        source.load_sample(48000, 1, sample.into());
    }
    device.reset();
    let mut result = Vec::new();
    let mut seed = 45u32;
    let mut note = NoteEvent::On { key: 60, velocity: 0.7 };
    for i in 0..375 {
        let context = ProcessContext { tempo: 120.0, beat: (i * 128) as f64 / 24000.0, playing: true };
        if i == 250 {
            note = NoteEvent::Off { key: 60, velocity: 0.5 };
        }
        let trigger = i == 0 || i == 250;
        if info.role == Role::MidiEffect {
            let mut events = [(0, note); 256];
            let input = [(0, note)];
            let count = device.process_events(&context, 128, &input[..usize::from(trigger)], &mut events);
            for (time, event) in &events[..count] {
                result.extend(format!("{i}:{time}:{event:?}").bytes().map(f32::from));
            }
        } else {
            let mut block = [0.0; 256];
            if info.role == Role::Effect && i < 250 {
                for x in &mut block {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    *x = (seed as i32) as f32 / 4294967296.0;
                }
            } else if trigger && info.role == Role::Instrument {
                device.event(note);
            }
            // Low-mid energy above the Clarity threshold exercises its correction.
            if info.id == "clarity" && i < 250 {
                for (frame, pair) in block.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    pair.fill(if (i * 128 + frame) % 192 < 96 { 0.25 } else { -0.25 });
                }
            }
            if info.id == "match-eq" {
                device.process_keyed(&context, &[0.2; 256], &mut block);
            } else {
                device.process(&context, &mut block);
            }
            if info.id == "lfo" {
                let mut scope = [0.0; 128];
                let count = device.take_scope(&mut scope);
                result.extend_from_slice(&scope[..count]);
            } else {
                result.extend(block);
            }
        }
    }
    Some(result)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn probe_device(index: usize) -> usize {
    super::with(|bridge| {
        bridge.sound = run(index).unwrap_or_default();
        bridge.sound.as_ptr() as usize
    })
}
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn probe_length() -> usize {
    super::with(|bridge| bridge.sound.len())
}
