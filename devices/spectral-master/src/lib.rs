// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Broad-band, stereo-linked adaptive EQ. See the device README for the detector design.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::{FirstOrder, FirstOrderCoefficients, Smoother};

const HOP: u32 = 64;
const FLOOR: f64 = 1e-10;
type Bands = [f64; 5];

const fn controls(last: ParamInfo) -> [ParamInfo; 4] {
    [
        ParamInfo::continuous("amount", "Amount", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear),
        ParamInfo::continuous("range", "Range", (0.0, 12.0), 6.0, Unit::Decibels, Scale::Linear),
        ParamInfo::continuous("response", "Response", (0.03, 2.0), 0.3, Unit::Seconds, Scale::Logarithmic),
        last,
    ]
}

static SHAPE: [ParamInfo; 4] =
    controls(ParamInfo::continuous("tilt", "Tilt", (-3.0, 3.0), 0.0, Unit::Decibels, Scale::Linear));
static DETAIL: [ParamInfo; 4] =
    controls(ParamInfo::continuous("threshold", "Threshold", (-6.0, 12.0), 2.0, Unit::Decibels, Scale::Linear));

pub static MATCH_EQ: DeviceInfo = DeviceInfo::new("match-eq", "Match EQ", Role::Effect, &SHAPE);
pub static CLARITY: DeviceInfo = DeviceInfo::new("clarity", "Clarity", Role::Effect, &DETAIL);
pub static BALANCE: DeviceInfo = DeviceInfo::new("spectral-balance", "Spectral Balance", Role::Effect, &SHAPE);

#[derive(Clone, Copy)]
pub enum Mode {
    Match,
    Clarity,
    Balance,
}

struct Detector {
    filters: [[FirstOrder; 4]; 2],
    power: Bands,
}

impl Detector {
    fn new(rate: f64) -> Self {
        let scale = (rate * 0.4 / 6000.0).min(1.0);
        let bank =
            [140.0, 500.0, 1800.0, 6000.0].map(|hz| FirstOrder::new(FirstOrderCoefficients::lowpass(rate, hz * scale)));
        Self { filters: [bank; 2], power: [0.0; 5] }
    }

    fn analyse(&mut self, input: [f64; 2], alpha: f64) -> [Bands; 2] {
        let split = std::array::from_fn(|ch| {
            let x = input[ch];
            let [a, b, c, d] = self.filters[ch].each_mut().map(|f| f.process(x));
            [a, b - a, c - b, d - c, x - d]
        });
        for (i, power) in self.power.iter_mut().enumerate() {
            let energy = 0.5 * (split[0][i].powi(2) + split[1][i].powi(2));
            *power += alpha * (energy - *power);
            if *power < 1e-30 {
                *power = 0.0;
            }
        }
        split
    }
}

pub struct Processor {
    mode: Mode,
    values: ParamBank<4>,
    rate: f64,
    alpha: f64,
    main: Detector,
    reference: Detector,
    gains: [Smoother; 5],
    frames: u32,
    key_active: bool,
}

fn clean(x: f32) -> f64 {
    if x.is_finite() { f64::from(x) } else { 0.0 }
}

impl Processor {
    pub fn with_rate(mode: Mode, rate: f64) -> Result<Self, DeviceError> {
        let rate = check_sample_rate(rate)?;
        let values = ParamBank::new(if matches!(mode, Mode::Clarity) { &DETAIL } else { &SHAPE });
        let mut device = Self {
            mode,
            values,
            rate,
            alpha: 0.0,
            main: Detector::new(rate),
            reference: Detector::new(rate),
            gains: [Smoother::new(0.0, HOP); 5],
            frames: 0,
            key_active: false,
        };
        device.update_response();
        Ok(device)
    }

    fn update_response(&mut self) {
        self.alpha = 1.0 - (-1.0 / (self.rate * self.values.get(2))).exp();
    }

    fn correction(&self) -> Bands {
        let source = self.main.power;
        let total: f64 = source.iter().sum();
        if total < FLOOR {
            return [0.0; 5];
        }
        let shape = self.values.get(3);
        if matches!(self.mode, Mode::Clarity) {
            let excess = (10.0 * (source[1].max(FLOOR) / source[3].max(FLOOR)).log10() - shape).max(0.0);
            let cut = (0.5 * excess).min(self.values.get(1));
            return [0.0, -cut, -0.25 * cut, 0.5 * cut, 0.0];
        }
        let mut target = if matches!(self.mode, Mode::Match) {
            if !self.key_active || self.reference.power.iter().sum::<f64>() < FLOOR {
                return [0.0; 5];
            }
            self.reference.power
        } else {
            [1.0; 5]
        };
        for (i, weight) in target.iter_mut().enumerate() {
            *weight *= 10.0_f64.powf(shape * (i as f64 - 2.0) / 10.0);
        }
        let sum: f64 = target.iter().sum();
        std::array::from_fn(|i| {
            let share = source[i] / total;
            let db = 10.0 * ((target[i] / sum).max(1e-8) / share.max(1e-8)).log10();
            // Fade boosts below one percent of the input's measured energy.
            if db > 0.0 { db * (100.0 * share).min(1.0) } else { db }
        })
    }

    fn run(&mut self, key: &[f32], buffer: &mut [f32]) {
        let mut keys = key.as_chunks::<2>().0.iter();
        for frame in buffer.as_chunks_mut::<2>().0 {
            let input = frame.map(clean);
            let bands = self.main.analyse(input, self.alpha);
            if matches!(self.mode, Mode::Match) {
                let reference = keys.next().map_or([0.0; 2], |v| v.map(clean));
                self.key_active |= reference.iter().any(|v| v.abs() > 1e-5);
                self.reference.analyse(reference, self.alpha);
            }
            self.frames += 1;
            if self.frames == HOP {
                let range = self.values.get(1);
                let amount = self.values.get(0);
                let db = self.correction();
                // A routed reference can contain rests. Fade the last correction
                // over Response instead of snapping dry on the first silent hop.
                let release = matches!(self.mode, Mode::Match) && !self.key_active && !key.is_empty();
                let decay = (1.0 - self.alpha).powi(HOP as i32) as f32;
                for (gain, change) in self.gains.iter_mut().zip(db) {
                    let target = if release && amount > 0.0 && range > 0.0 {
                        let next = gain.target() * decay;
                        if next.abs() < 1e-7 { 0.0 } else { next }
                    } else {
                        (10.0_f64.powf(amount * change.clamp(-range, range) / 20.0) - 1.0) as f32
                    };
                    gain.set_target(target);
                }
                self.frames = 0;
                self.key_active = false;
            }
            let delta = self.gains.each_mut().map(|g| f64::from(g.next_value()));
            for ch in 0..2 {
                let out = input[ch] + bands[ch].iter().zip(delta).map(|(x, g)| x * g).sum::<f64>();
                frame[ch] = out.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32;
            }
        }
    }
}

impl Device for Processor {
    fn info(&self) -> &DeviceInfo {
        match self.mode {
            Mode::Match => &MATCH_EQ,
            Mode::Clarity => &CLARITY,
            Mode::Balance => &BALANCE,
        }
    }
    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        self.rate = check_sample_rate(rate)?;
        self.reset();
        Ok(())
    }
    fn reset(&mut self) {
        self.main = Detector::new(self.rate);
        self.reference = Detector::new(self.rate);
        self.gains = [Smoother::new(0.0, HOP); 5];
        self.frames = 0;
        self.key_active = false;
        self.update_response();
    }
    fn set_param(&mut self, index: usize, value: f64) {
        if self.values.set(index, value).is_some() && index == 2 {
            self.update_response();
        }
    }
    fn param(&self, index: usize) -> Option<f64> {
        self.values.param(index)
    }
    fn process(&mut self, _: &ProcessContext, buffer: &mut [f32]) {
        self.run(&[], buffer);
    }
    fn process_keyed(&mut self, _: &ProcessContext, key: &[f32], buffer: &mut [f32]) {
        self.run(key, buffer);
    }
}

#[cfg(test)]
mod tests;
