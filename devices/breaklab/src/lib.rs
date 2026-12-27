// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Monophonic break slicer with a note-triggered, tempo-following step sequencer.
use std::sync::Arc;
use suhina_device_api::{
    Device, DeviceError, DeviceInfo, NoteEvent, NoteExpressionKind, NoteExpressionState, NoteInstanceDevice,
    NoteInstanceDispatchError, NoteInstanceEvent, NoteInstanceId, NoteLifetimes, ParamBank, ProcessContext, Role,
    SampleSource, check_sample_rate,
};
mod fx;
mod panel;
mod params;
mod rhythm;
mod source;
pub use panel::layout;
pub use params::PARAMS;
use params::{COUNT, Key, Key::*};

pub static INFO: DeviceInfo = DeviceInfo::new("breaklab", "BreakLab", Role::Instrument, &PARAMS);

#[derive(Default)]
struct Voice {
    active: bool,
    key: u8,
    velocity: f64,
    instance: Option<NoteInstanceId>,
    expression: NoteExpressionState,
    step: usize,
    phase: f64,
    duration: f64,
    strike: usize,
    hits: usize,
    added_hits: bool,
    strike_ratio: f64,
    lo: f64,
    hi: f64,
    pos: f64,
    position_error: f64,
    reverse: bool,
    ratio: f64,
    age: f64,
    pattern: bool,
    one_shot: bool,
    audition: bool,
    looping: bool,
}

pub struct BreakLab {
    rate: f64,
    tempo: f64,
    params: ParamBank<COUNT>,
    source: source::Source,
    voice: Voice,
    lives: NoteLifetimes<64>,
    fx: fx::Effects,
    bend: f64,
    wheel: f64,
    pressure: f64,
    last: [f64; 2],
    tail: [f64; 2],
    fade: f64,
}
impl BreakLab {
    pub fn with_rate(rate: f64) -> Result<Self, DeviceError> {
        let rate = check_sample_rate(rate)?;
        Ok(Self {
            rate,
            tempo: 120.,
            params: ParamBank::new(&PARAMS),
            source: Default::default(),
            voice: Default::default(),
            lives: Default::default(),
            fx: fx::Effects::new(rate),
            bend: 0.,
            wheel: 0.,
            pressure: 0.,
            last: [0.; 2],
            tail: [0.; 2],
            fade: 0.,
        })
    }
    fn get(&self, k: Key) -> f64 {
        self.params.get(k as usize)
    }
    fn finish(&mut self) {
        if let Some(id) = self.voice.instance.take() {
            self.lives.finish(id)
        }
        self.voice.active = false;
    }
    fn stop(&mut self) {
        if self.voice.read_position().is_some() {
            self.tail = self.last;
            self.fade = 1.;
        }
        self.finish();
    }
    fn start(&mut self, key: u8, velocity: f32, id: Option<NoteInstanceId>, expression: NoteExpressionState) {
        self.stop();
        let pattern = (60..=63).contains(&key);
        self.voice = Voice {
            active: true,
            key,
            velocity: f64::from(velocity),
            instance: id,
            expression,
            pattern,
            one_shot: !pattern && self.get(Playback) == 1.,
            looping: !pattern && self.get(Playback) == 2.,
            ..Default::default()
        };
        if self.source.frames == 0 {
            self.stop();
            return;
        }
        self.trigger();
    }
    fn bpm(&self) -> f64 {
        if self.get(Sync) > 0. { self.tempo } else { self.get(Bpm) }
    }
}
impl Device for BreakLab {
    fn readouts(&self) -> Option<[f32; suhina_device_api::MAX_READOUTS]> {
        let mut values = [0.; suhina_device_api::MAX_READOUTS];
        if self.voice.active && self.voice.added_hits && self.voice.hi > self.voice.lo {
            values[0] = self.voice.hits as f32;
        }
        Some(values)
    }
    fn samples(&mut self) -> Option<&mut dyn SampleSource> {
        Some(self)
    }
    fn samples_ref(&self) -> Option<&dyn SampleSource> {
        Some(self)
    }
    fn info(&self) -> &DeviceInfo {
        &INFO
    }
    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        self.rate = check_sample_rate(rate)?;
        self.fx = fx::Effects::new(rate);
        self.reset();
        Ok(())
    }
    fn reset(&mut self) {
        self.lives.finish_all();
        self.voice = Voice::default();
        self.bend = 0.;
        self.wheel = 0.;
        self.pressure = 0.;
        self.fx.reset();
        self.fade = 0.;
        self.last = [0.; 2];
        self.tail = [0.; 2];
    }
    fn param(&self, i: usize) -> Option<f64> {
        self.params.param(i)
    }
    fn set_param(&mut self, i: usize, v: f64) {
        self.params.set(i, v);
    }
    fn set_context(&mut self, ctx: &ProcessContext) {
        self.tempo = ctx.tempo_or_default();
    }
    fn note_instances(&mut self) -> Option<&mut dyn NoteInstanceDevice> {
        Some(self)
    }
    fn event(&mut self, event: NoteEvent) {
        match event {
            NoteEvent::On { key, velocity } if key < 128 && velocity.is_finite() && velocity > 0. => {
                self.start(key, velocity.min(1.), None, Default::default());
            }
            NoteEvent::On { key, .. } | NoteEvent::Off { key, .. } if self.voice.key == key && !self.voice.one_shot => {
                self.stop()
            }
            NoteEvent::PitchBend(v) if v.is_finite() => self.bend = f64::from(v.clamp(-1., 1.)),
            NoteEvent::Pressure(v) if v.is_finite() => self.pressure = f64::from(v.clamp(0., 1.)),
            NoteEvent::Controller { number: 1, value } if value.is_finite() => {
                self.wheel = f64::from(value.clamp(0., 1.))
            }
            NoteEvent::AllNotesOff => self.stop(),
            NoteEvent::Instance { id, event } => {
                let _ = NoteInstanceDevice::event(self, id, event);
            }
            _ => {}
        }
    }
    fn process(&mut self, ctx: &ProcessContext, buffer: &mut [f32]) {
        self.set_context(ctx);
        let bpm = self.bpm();
        let increment = bpm / (60. * self.rate);
        let expression = self.voice.expression;
        let pitch = self.get(Pitch) + self.bend * 12. + expression.value(NoteExpressionKind::Pitch);
        let speed = self.get(Speed) * (pitch / 12.).exp2();
        let pressure = self.pressure.max(expression.value(NoteExpressionKind::Pressure));
        let tone = expression.value(NoteExpressionKind::Timbre);
        self.fx.configure(&self.params, self.rate, bpm, tone, pressure);
        for frame in buffer.as_chunks_mut::<2>().0 {
            let dry = self.tick(increment, speed);
            // Keep successive steals bounded even when every frame starts a new note.
            self.fade = (self.fade - 1. / (self.rate * 0.002)).max(0.);
            self.last = std::array::from_fn(|i| dry[i] * (1. - self.fade) + self.tail[i] * self.fade);
            frame.copy_from_slice(&self.fx.process(self.last));
        }
    }
}
impl NoteInstanceDevice for BreakLab {
    fn event(&mut self, id: NoteInstanceId, event: NoteInstanceEvent) -> Result<(), NoteInstanceDispatchError> {
        let event = event.validated().ok_or(NoteInstanceDispatchError::InvalidEvent)?;
        match event {
            NoteInstanceEvent::On { key, velocity, expression } => {
                self.lives.admit(id)?;
                self.start(key, velocity, Some(id), expression);
            }
            _ if self.voice.instance != Some(id) => return Err(NoteInstanceDispatchError::UnknownInstance),
            NoteInstanceEvent::Expression { kind, value } => {
                self.voice.expression.set(kind, value);
            }
            NoteInstanceEvent::Off { .. } if self.voice.one_shot => {}
            _ => self.stop(),
        }
        Ok(())
    }
    fn drain_finished(&mut self, output: &mut [Option<NoteInstanceId>]) -> usize {
        self.lives.drain(output)
    }
}
#[cfg(test)]
mod tests;
