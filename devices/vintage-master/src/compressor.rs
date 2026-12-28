// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Vintage Compressor: linked averaging detection, a ratio that grows with level, two-speed
//! release and transformer color.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::biquad::BUTTERWORTH_Q;
use suhina_dsp::gain::db_to_gain_f64;
use suhina_dsp::{Biquad, Coefficients, OnePole};

use crate::shared::{
    COLOR_LATENCY, Color, Delay, Ramps, Rider, db, hertz, percent, sample, sanitized, seconds, transformer,
    wanted_reduction,
};

const THRESHOLD: usize = 0;
const RATIO: usize = 1;
const ATTACK: usize = 2;
const RELEASE: usize = 3;
const PROGRAM: usize = 4;
const HIGH_PASS: usize = 5;
const COLOR: usize = 6;
const MAKEUP: usize = 7;
const MIX: usize = 8;

/// Averaging time of the detector.
const DETECTOR_SECONDS: f64 = 0.005;
const KNEE_DB: f64 = 6.0;

static PARAMS: [ParamInfo; 9] = [
    db("threshold", "Threshold", (-48.0, 0.0), -18.0),
    ParamInfo::continuous("ratio", "Ratio", (1.0, 10.0), 2.0, Unit::None, Scale::Logarithmic),
    seconds("attack", "Attack", (0.0005, 0.1), 0.02),
    seconds("release", "Release", (0.03, 2.0), 0.2),
    percent("program", "Program Release", 0.5),
    hertz("sidechainHighPass", "Side-Chain High-Pass", (20.0, 500.0), 60.0),
    percent("color", "Color", 0.1),
    db("makeup", "Makeup", (-12.0, 24.0), 0.0),
    percent("mix", "Dry/Wet", 1.0),
];

pub static COMPRESSOR: DeviceInfo = DeviceInfo::new("vintage-compressor", "Vintage Compressor", Role::Effect, &PARAMS);

pub struct Compressor {
    rate: f64,
    params: ParamBank<9>,
    ramps: Ramps<6>,
    high_pass: [Biquad; 2],
    power: OnePole,
    rider: Rider,
    color: [Color; 2],
    dry: Delay,
}

/// Threshold, slope, program release, color, makeup gain and mix.
fn targets(params: &ParamBank<9>) -> [f64; 6] {
    [
        params.get(THRESHOLD),
        1.0 - 1.0 / params.get(RATIO).max(1.0),
        params.get(PROGRAM),
        params.get(COLOR),
        db_to_gain_f64(params.get(MAKEUP)),
        params.get(MIX),
    ]
}

impl Compressor {
    /// Made for `rate`, which has been checked.
    pub fn at(rate: f64) -> Self {
        Self::build(rate, ParamBank::new(&PARAMS))
    }

    fn build(rate: f64, params: ParamBank<9>) -> Self {
        let mut device = Self {
            rate,
            ramps: Ramps::new(rate, targets(&params)),
            high_pass: [Biquad::default(); 2],
            power: OnePole::new(DETECTOR_SECONDS, rate),
            rider: Rider::new(params.get(ATTACK), params.get(RELEASE), rate),
            color: [Color::new(rate), Color::new(rate)],
            dry: Delay::new(COLOR_LATENCY),
            params,
        };
        device.reset();
        device
    }

    fn tune_high_pass(&mut self) {
        let c = Coefficients::highpass(self.rate, self.params.get(HIGH_PASS), BUTTERWORTH_Q);
        self.high_pass.iter_mut().for_each(|filter| filter.set(c));
    }
}

impl Device for Compressor {
    fn info(&self) -> &DeviceInfo {
        &COMPRESSOR
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let rate = check_sample_rate(sample_rate)?;
        *self = Self::build(rate, self.params.clone());
        Ok(())
    }

    fn reset(&mut self) {
        self.ramps = Ramps::new(self.rate, targets(&self.params));
        self.high_pass.iter_mut().for_each(Biquad::reset);
        self.tune_high_pass();
        self.power.reset(0.0);
        self.rider.reset();
        self.color.iter_mut().for_each(Color::reset);
        self.dry.reset();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_none() {
            return;
        }
        match index {
            ATTACK | RELEASE => self.rider.tune(self.params.get(ATTACK), self.params.get(RELEASE), self.rate),
            HIGH_PASS => self.tune_high_pass(),
            _ => self.ramps.aim(targets(&self.params)),
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        COLOR_LATENCY as u32
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let [threshold, slope, program, color, makeup, mix] = self.ramps.next();
            let input = sanitized(*frame);
            let mut power = 0.0f64;
            for (filter, x) in self.high_pass.iter_mut().zip(input) {
                let heard = filter.process(x);
                power = power.max(heard * heard);
            }
            // Twice the mean square, so a sine reads its peak; the limit keeps broken input from
            // holding the level up long after it ends.
            let level = 10.0 * (2.0 * self.power.process(power.min(1e6))).max(1e-20).log10();
            let reduction = self.rider.step(wanted_reduction(level - threshold, KNEE_DB, slope), program);
            let gain = db_to_gain_f64(-reduction);
            let dry = self.dry.process(input);
            for (((out, path), x), dry) in frame.iter_mut().zip(&mut self.color).zip(input).zip(dry) {
                let x = x * gain;
                let (clean, added) = path.process(x, x, |v| transformer(v, color));
                *out = sample(dry + mix * ((clean + added) * makeup - dry));
            }
        }
    }
}
