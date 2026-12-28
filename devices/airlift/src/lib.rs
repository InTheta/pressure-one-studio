// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! AirLift FX. A pair of seeded, time-reversed rooms and two cross-channel
//! tempo throws. All four paths stay warm for automated mode changes.

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit,
    check_sample_rate,
};
use suhina_dsp::Convolver;

pub mod param {
    pub const EFFECT: usize = 0;
    pub const AMOUNT: usize = 1;
    pub const BYPASS: usize = 2;
}

static PARAMS: [ParamInfo; 3] = [
    ParamInfo::choice("effect", "Effect", &["Reverse", "Halo", "Throw", "Flutter"], 0),
    ParamInfo::continuous("amount", "Amount", (0.0, 1.0), 0.34, Unit::Percent, Scale::Linear),
    ParamInfo::toggle("bypass", "Bypass", false),
];

pub static INFO: DeviceInfo = DeviceInfo::new("airlift", "AirLift FX", Role::Effect, &PARAMS);

// The original reads the last complete block before feeding the next sample.
// Stage whole blocks even if automation splits the host buffer into single frames.
const BLOCK: usize = 512;

// Finish the exponential fade below -200 dB. Otherwise a muted path can
// leak tiny echoes into dry silence and eventually run at subnormal gains.
fn approach(value: &mut f64, target: f64, step: f64) {
    *value += step * (target - *value);
    if (*value - target).abs() < 1e-10 {
        *value = target;
    }
}

struct Room {
    forward: Convolver,
    backward: Convolver,
    input: [f32; BLOCK],
    halo: [f32; BLOCK],
    reverse: [f32; BLOCK],
    low: f64,
    high: f64,
}

impl Room {
    fn new(length: usize, mut seed: u32) -> Self {
        let mut ir = vec![0.0; length];
        let scale = (24.0 / length as f32).sqrt();
        for (i, tap) in ir.iter_mut().enumerate() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let t = i as f32 / length as f32;
            *tap = (seed as f32 / 2_147_483_648.0 - 1.0)
                * (-4.0 * t).exp()
                * (240.0 * t).min(1.0)
                * (80.0 * (1.0 - t)).min(1.0)
                * scale;
        }
        let mut forward = Convolver::default();
        let mut backward = Convolver::default();
        // Fixed, non-empty partitions at every supported rate.
        let _ = forward.init(&ir);
        ir.reverse();
        let _ = backward.init(&ir);
        Self { forward, backward, input: [0.0; BLOCK], halo: [0.0; BLOCK], reverse: [0.0; BLOCK], low: 0.0, high: 0.0 }
    }

    fn reset(&mut self) {
        self.low = 0.0;
        self.high = 0.0;
        self.forward.reset();
        self.backward.reset();
        self.halo.fill(0.0);
        self.reverse.fill(0.0);
        self.input.fill(0.0);
    }

    fn feed(&mut self, pos: usize, x: f64, lo: f64, hi: f64) {
        self.low += lo * (x - self.low);
        self.high += hi * (x - self.low - self.high);
        // A decaying pole can stick at a nonzero subnormal indefinitely.
        // Clear only state far below the f32 room input, leaving queued tails intact.
        if self.low.is_subnormal() {
            self.low = 0.0;
        }
        if self.high.is_subnormal() {
            self.high = 0.0;
        }
        self.input[pos] = self.high as f32;
        if pos + 1 == BLOCK {
            self.forward.process(&self.input, &mut self.halo);
            self.backward.process(&self.input, &mut self.reverse);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Frame {
    dry: [f32; 2],
    halo: [f32; 2],
}

pub struct AirLift {
    rate: f64,
    params: ParamBank<3>,
    rooms: [Room; 2],
    ring: Vec<Frame>,
    at: usize,
    pos: usize,
    look: usize,
    bpm: f64,
    lo: f64,
    hi: f64,
    smooth: f64,
    weight: [f64; 4],
    gain: f64,
    fresh: bool,
}

impl Default for AirLift {
    fn default() -> Self {
        Self::new()
    }
}

impl AirLift {
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }
    pub fn with_rate(rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(rate).map(Self::at)
    }

    fn at(rate: f64) -> Self {
        let look = (rate * 0.7).round() as usize;
        // Longest read is the third dotted eighth at 40 BPM.
        let longest = 3 * (rate * 45.0 / 40.0).round() as usize;
        // Retain the six decimal places used for the original filter coefficients.
        let pole = |hz: f64| 1.0 - (-(6_283_185.0 / 1_000_000.0) * hz / rate).exp();
        Self {
            rate,
            params: ParamBank::new(&PARAMS),
            rooms: [Room::new(look, 17423), Room::new(look, 22137)],
            ring: vec![Frame::default(); look + BLOCK + longest + 1],
            at: 0,
            pos: 0,
            look,
            bpm: 120.0,
            lo: pole(220.0),
            hi: pole(8500.0),
            smooth: 1.0 - (-1.0 / (rate * 0.006)).exp(),
            weight: [0.0; 4],
            gain: 0.0,
            fresh: true,
        }
    }

    fn back(&self, frames: usize) -> Frame {
        self.ring[if self.at >= frames { self.at - frames } else { self.at + self.ring.len() - frames }]
    }
}

impl Device for AirLift {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        if rate != self.rate {
            let mut next = Self::with_rate(rate)?;
            next.params = self.params.clone();
            *self = next;
        } else {
            self.reset();
        }
        Ok(())
    }

    fn reset(&mut self) {
        for room in &mut self.rooms {
            room.reset();
        }
        self.ring.fill(Frame::default());
        self.at = 0;
        self.pos = 0;
        self.bpm = 120.0;
        self.fresh = true;
    }

    fn set_param(&mut self, index: usize, value: f64) {
        self.params.set(index, value);
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        (self.look + BLOCK) as u32
    }

    fn process(&mut self, ctx: &ProcessContext, buffer: &mut [f32]) {
        let bpm = if (40.0..=400.0).contains(&ctx.tempo) {
            self.bpm = ctx.tempo.round();
            ctx.tempo
        } else {
            self.bpm
        };
        let delay = (self.rate * 45.0 / bpm).round() as usize;
        let tick = delay / 3;
        let lat = self.latency() as usize;
        let mode = self.params.get(param::EFFECT) as usize;
        let gain = if self.params.get(param::BYPASS) >= 0.5 { 0.0 } else { self.params.get(param::AMOUNT) };
        for frame in buffer.as_chunks_mut::<2>().0 {
            let step = if self.fresh { 1.0 } else { self.smooth };
            self.fresh = false;
            approach(&mut self.gain, gain, step);
            for (i, w) in self.weight.iter_mut().enumerate() {
                approach(w, f64::from(i == mode), step);
            }
            let dry = frame.map(|x| if x.is_finite() { x } else { 0.0 });
            self.ring[self.at] = Frame { dry, halo: self.rooms.each_ref().map(|r| r.halo[self.pos]) };
            let delayed = self.back(lat).dry;
            let halo = self.back(self.look).halo;
            for k in 0..2 {
                let tap = |offset| f64::from(self.back(lat + offset).dry[1 - k]);
                let throw = tap(delay) * [0.88, 0.56][k] + tap(2 * delay) * [0.24, 0.56][k] + tap(3 * delay) * 0.23;
                let flutter = tap(tick) * 0.78 + tap(2 * tick) * 0.53 + tap(3 * tick) * 0.30 + tap(4 * tick) * 0.19;
                let room = &mut self.rooms[k];
                let [a, b, c, d] = self.weight;
                let wet = a * f64::from(room.reverse[self.pos]) + b * f64::from(halo[k]) + c * throw + d * flutter;
                room.feed(self.pos, f64::from(dry[k]), self.lo, self.hi);
                frame[k] = (f64::from(delayed[k]) + self.gain * wet.tanh()) as f32;
            }
            self.pos = (self.pos + 1) % BLOCK;
            self.at = (self.at + 1) % self.ring.len();
        }
    }
}

#[cfg(test)]
mod tests;
