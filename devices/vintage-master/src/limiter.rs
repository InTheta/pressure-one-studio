// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Vintage Limiter: a level rider with two-speed release and transformer color, into the shared
//! lookahead true-peak stage, which holds the ceiling.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, check_sample_rate,
};
use suhina_dsp::TruePeakMaximizer;
use suhina_dsp::gain::db_to_gain_f64;

use crate::shared::{
    COLOR_LATENCY, Color, Ramps, Rider, db, percent, sample, sanitized, seconds, transformer, wanted_reduction,
};

const DRIVE: usize = 0;
const CEILING: usize = 1;
const RELEASE: usize = 2;
const PROGRAM: usize = 3;
const COLOR: usize = 4;

const ATTACK_SECONDS: f64 = 0.001;
/// How far under the ceiling the rider starts, and its knee.
const KNEE_DB: f64 = 3.0;

static PARAMS: [ParamInfo; 5] = [
    db("drive", "Drive", (0.0, 24.0), 0.0),
    db("ceiling", "Ceiling (dBTP)", (-6.0, 0.0), -1.0),
    seconds("release", "Release", (0.01, 1.0), 0.08),
    percent("program", "Program Release", 0.5),
    percent("color", "Color", 0.0),
];

pub static LIMITER: DeviceInfo = DeviceInfo::new("vintage-limiter", "Vintage Limiter", Role::Effect, &PARAMS);

pub struct Limiter {
    rate: f64,
    params: ParamBank<5>,
    ramps: Ramps<4>,
    rider: Rider,
    color: [Color; 2],
    guard: TruePeakMaximizer,
}

/// Drive gain, ceiling in decibels, program release and color.
fn targets(params: &ParamBank<5>) -> [f64; 4] {
    [db_to_gain_f64(params.get(DRIVE)), params.get(CEILING), params.get(PROGRAM), params.get(COLOR)]
}

impl Limiter {
    /// Made for `rate`, which has been checked.
    pub fn at(rate: f64) -> Self {
        Self::build(rate, ParamBank::new(&PARAMS))
    }

    fn build(rate: f64, params: ParamBank<5>) -> Self {
        let mut device = Self {
            rate,
            ramps: Ramps::new(rate, targets(&params)),
            rider: Rider::new(ATTACK_SECONDS, params.get(RELEASE), rate),
            color: [Color::new(rate), Color::new(rate)],
            guard: TruePeakMaximizer::new(rate),
            params,
        };
        device.aim_guard();
        device
    }

    /// The guard with its threshold at the ceiling adds no drive of its own.
    fn aim_guard(&mut self) {
        let ceiling = self.params.get(CEILING) as f32;
        self.guard.set_params(ceiling, ceiling, (self.params.get(RELEASE) * 1_000.0) as f32, 0.0);
    }
}

impl Device for Limiter {
    fn info(&self) -> &DeviceInfo {
        &LIMITER
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let rate = check_sample_rate(sample_rate)?;
        *self = Self::build(rate, self.params.clone());
        Ok(())
    }

    fn reset(&mut self) {
        self.ramps = Ramps::new(self.rate, targets(&self.params));
        self.rider.reset();
        self.color.iter_mut().for_each(Color::reset);
        self.guard.reset();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_none() {
            return;
        }
        if index == RELEASE {
            self.rider.tune(ATTACK_SECONDS, self.params.get(RELEASE), self.rate);
        }
        if matches!(index, RELEASE | CEILING) {
            self.aim_guard();
        }
        self.ramps.aim(targets(&self.params));
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        (COLOR_LATENCY + self.guard.latency_frames()) as u32
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let [drive, ceiling, program, color] = self.ramps.next();
            let input = sanitized(*frame).map(|x| x * drive);
            let peak = input[0].abs().max(input[1].abs()).clamp(1e-10, 1e6);
            let over = 20.0 * peak.log10() - (ceiling - KNEE_DB);
            let gain = db_to_gain_f64(-self.rider.step(wanted_reduction(over, KNEE_DB, 1.0), program));
            let mut colored = [0.0f32; 2];
            for ((out, path), x) in colored.iter_mut().zip(&mut self.color).zip(input) {
                let x = x * gain;
                let (clean, added) = path.process(x, x, |v| transformer(v, color));
                *out = sample(clean + added);
            }
            (frame[0], frame[1]) = self.guard.process_frame(colored[0], colored[1]);
        }
    }
}
