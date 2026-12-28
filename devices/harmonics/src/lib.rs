// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Parallel band saturation and stereo-linked onset enhancement. See the device README.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::{
    FirstOrder, FirstOrderCoefficients, IirOversampler2x, Smoother, follower::approach, gain::db_to_gain_f64,
    shape::Curve, time_constant,
};

const fn amount(id: &'static str, name: &'static str, default: f64) -> ParamInfo {
    ParamInfo::continuous(id, name, (0.0, 1.0), default, Unit::Percent, Scale::Linear)
}

const MIX: ParamInfo = amount("mix", "Mix", 1.0);
static BANDS: [ParamInfo; 5] = [
    amount("low", "Low", 0.1),
    amount("mid", "Mid", 0.3),
    amount("high", "High", 0.4),
    ParamInfo::continuous("drive", "Drive", (0.0, 30.0), 12.0, Unit::Decibels, Scale::Linear),
    MIX,
];
static ONSET: [ParamInfo; 5] = [
    ParamInfo::continuous("boost", "Boost", (0.0, 12.0), 3.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("floor", "Floor", (-72.0, 0.0), -30.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("attack", "Attack", (0.001, 0.1), 0.015, Unit::Seconds, Scale::Logarithmic),
    ParamInfo::continuous("release", "Release", (0.01, 1.0), 0.08, Unit::Seconds, Scale::Logarithmic),
    MIX,
];

pub static EXCITER: DeviceInfo = DeviceInfo::new("exciter", "Exciter", Role::Effect, &BANDS);
pub static UNLIMITER: DeviceInfo = DeviceInfo::new("unlimiter", "Unlimiter", Role::Effect, &ONSET);

#[derive(Clone, Copy)]
pub enum Mode {
    Exciter,
    Unlimiter,
}

struct Channel {
    lower: FirstOrder,
    upper: FirstOrder,
    shapers: [IirOversampler2x; 3],
}

impl Channel {
    fn new(rate: f64) -> Self {
        Self {
            lower: FirstOrder::new(FirstOrderCoefficients::lowpass(rate, 200.0)),
            upper: FirstOrder::new(FirstOrderCoefficients::lowpass(rate, 3000.0)),
            shapers: std::array::from_fn(|_| IirOversampler2x::new()),
        }
    }

    fn excite(&mut self, x: f64, [low, mid, high, drive, mix]: [f64; 5]) -> f64 {
        let bass = self.lower.process(x);
        let body = self.upper.process(x);
        let bands = [bass, body - bass, x - body];
        let mut delta = 0.0;
        for ((filter, band), amount) in self.shapers.iter_mut().zip(bands).zip([low, mid, high]) {
            // Keep all filters warm even when a band is muted.
            delta += amount * filter.process(band, |v| Curve::Soft.apply(v * drive) / drive - v);
        }
        x + mix * delta
    }
}

pub struct Processor {
    mode: Mode,
    rate: f64,
    params: ParamBank<5>,
    controls: [Smoother; 5],
    channels: [Channel; 2],
    hold: u32,
    fast: f64,
    slow: f64,
}

impl Processor {
    pub fn with_rate(mode: Mode, rate: f64) -> Result<Self, DeviceError> {
        let rate = check_sample_rate(rate)?;
        let params = ParamBank::new(match mode {
            Mode::Exciter => &BANDS,
            Mode::Unlimiter => &ONSET,
        });
        let mut result = Self {
            mode,
            rate,
            params,
            controls: [Smoother::new(0.0, Smoother::ramp_frames(0.005, rate)); 5],
            channels: std::array::from_fn(|_| Channel::new(rate)),
            hold: 0,
            fast: 0.0,
            slow: 0.0,
        };
        result.update(true);
        Ok(result)
    }

    fn update(&mut self, snap: bool) {
        let p = &self.params;
        let values = match self.mode {
            Mode::Exciter => [p.get(0), p.get(1), p.get(2), db_to_gain_f64(p.get(3)), p.get(4)],
            Mode::Unlimiter => [
                db_to_gain_f64(p.get(0)) - 1.0,
                db_to_gain_f64(p.get(1)),
                time_constant(p.get(2), self.rate),
                time_constant(p.get(3), self.rate),
                p.get(4),
            ],
        };
        for (control, value) in self.controls.iter_mut().zip(values) {
            if snap {
                control.reset(value as f32);
            } else {
                control.set_target(value as f32);
            }
        }
    }

    fn onset_gain(&mut self, peak: f64, [boost, floor, attack, release, mix]: [f64; 5]) -> f64 {
        // Hold across a bass half-cycle. Both followers must see the same
        // peak envelope or a sustained sine looks like a series of attacks.
        if peak >= self.fast {
            self.fast = peak;
            self.hold = (0.012 * self.rate).ceil() as u32;
        } else if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.fast = approach(self.fast, peak, release);
        }
        self.slow = approach(self.slow, self.fast, if self.fast > self.slow { attack } else { release });
        let contrast = (self.fast - self.slow).max(0.0) / self.fast.max(floor);
        1.0 + mix * boost * contrast
    }
}

impl Device for Processor {
    fn info(&self) -> &DeviceInfo {
        match self.mode {
            Mode::Exciter => &EXCITER,
            Mode::Unlimiter => &UNLIMITER,
        }
    }

    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        self.rate = check_sample_rate(rate)?;
        self.controls = [Smoother::new(0.0, Smoother::ramp_frames(0.005, rate)); 5];
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.channels = std::array::from_fn(|_| Channel::new(self.rate));
        self.hold = 0;
        self.fast = 0.0;
        self.slow = 0.0;
        self.update(true);
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_some() {
            self.update(false);
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, _: &ProcessContext, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let input = frame.map(|s| if s.is_finite() { f64::from(s) } else { 0.0 });
            let controls = self.controls.each_mut().map(|c| f64::from(c.next_value()));
            let result = match self.mode {
                Mode::Exciter => {
                    let [left, right] = &mut self.channels;
                    [left.excite(input[0], controls), right.excite(input[1], controls)]
                }
                Mode::Unlimiter => {
                    let gain = self.onset_gain(input[0].abs().max(input[1].abs()), controls);
                    input.map(|s| s * gain)
                }
            };
            *frame = result.map(|s| s.clamp(f32::MIN as f64, f32::MAX as f64) as f32);
        }
    }
}

#[cfg(test)]
mod tests;
