// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Resonant four-pole low-pass with a driven input and feedback around all four stages.
//! The two channels share controls, never filter history. No lookahead or block buffering.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::Smoother;

static PARAMS: [ParamInfo; 4] = [
    ParamInfo::continuous("cutoff", "Cutoff", (20.0, 20_000.0), 4_000.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::continuous("resonance", "Resonance", (0.0, 1.0), 0.15, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("drive", "Drive", (0.0, 24.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("mix", "Mix", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
];

pub static INFO: DeviceInfo = DeviceInfo::new("vintage-filter", "Vintage Filter", Role::Effect, &PARAMS);

#[derive(Default, Clone, Copy)]
struct Ladder {
    memory: [f64; 4],
}

impl Ladder {
    fn tick(&mut self, x: f64, g: f64, k: f64) -> f64 {
        // With trapezoidal integrators the current output is g^4 * u + history.
        // Solve u = tanh(x - k * output) before advancing any state. In argument
        // space the derivative is >= 1. Start at zero for the smaller slopes,
        // and at the saturated bound for strong input. Iterations are bounded.
        let history = self.memory.iter().fold(0.0, |v, state| g * v + (1.0 - g) * state);
        let a = x - k * history;
        let b = k * g.powi(4);
        let mut z = a.signum() * (a.abs() - b).max(0.0);
        for _ in 0..5 {
            let y = z.tanh();
            let residual = z + b * y - a;
            if residual.abs() < 1e-10 {
                break;
            }
            z -= residual / (1.0 + b * (1.0 - y * y));
        }
        let mut input = z.tanh();
        for state in &mut self.memory {
            let step = (input - *state) * g;
            input = *state + step;
            *state = input + step;
            if state.abs() < 1e-25 {
                *state = 0.0;
            }
        }
        input
    }
}

pub struct VintageFilter {
    rate: f64,
    params: ParamBank<4>,
    smooth: [Smoother; 4],
    channels: [Ladder; 2],
}

impl VintageFilter {
    pub fn with_rate(rate: f64) -> Result<Self, DeviceError> {
        let mut device = Self {
            rate: check_sample_rate(rate)?,
            params: ParamBank::new(&PARAMS),
            smooth: [Smoother::new(0.0, 1); 4],
            channels: [Ladder::default(); 2],
        };
        device.reset();
        Ok(device)
    }

    fn target(&self, index: usize) -> f32 {
        let value = self.params.get(index);
        match index {
            0 => value.log2() as f32,
            2 => 10.0_f64.powf(value / 20.0) as f32,
            _ => value as f32,
        }
    }
}

impl Device for VintageFilter {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        self.rate = check_sample_rate(rate)?;
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.channels = [Ladder::default(); 2];
        for i in 0..4 {
            self.smooth[i] = Smoother::new(self.target(i), Smoother::ramp_frames(0.015, self.rate));
        }
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_some() {
            let target = self.target(index);
            self.smooth[index].set_target(target);
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, _ctx: &ProcessContext, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let [log_hz, resonance, drive, mix] = self.smooth.each_mut().map(|s| f64::from(s.next_value()));
            let hz = log_hz.exp2().min(self.rate * 0.45);
            let w = (std::f64::consts::PI * hz / self.rate).tan();
            let g = w / (1.0 + w);
            // Keep feedback below the small-signal oscillation threshold of four.
            let feedback = 3.85 * resonance;
            for (sample, side) in frame.iter_mut().zip(&mut self.channels) {
                let dry = if sample.is_finite() { f64::from(*sample) } else { 0.0 };
                let wet = side.tick(dry * drive, g, feedback) * (1.0 + 0.5 * feedback) / drive.sqrt();
                *sample = ((1.0 - mix) * dry + mix * wet) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests;
