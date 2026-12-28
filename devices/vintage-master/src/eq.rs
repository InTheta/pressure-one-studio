// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Vintage EQ: overlapping low shelves, a wide high bell, a high shelf cut and transformer color.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, check_sample_rate,
};
use suhina_dsp::gain::db_to_gain_f64;
use suhina_dsp::{Svf, SvfCoefficients};

use crate::shared::{
    COLOR_LATENCY, Color, Delay, Ramps, Shelf, Tuning, db, hertz, percent, sample, sanitized, transformer,
};

/// How far above Low Frequency the attenuation shelf sits.
const LOW_CUT_RATIO: f64 = 2.5;
/// Q of the high bell at width 0 and at width 1.
const Q_RANGE: (f64, f64) = (2.5, 0.4);
/// The first eight parameters shape the filters.
const TONE: usize = 8;
const COLOR: usize = 8;
const OUTPUT: usize = 9;
const MIX: usize = 10;

static PARAMS: [ParamInfo; 11] = [
    hertz("lowFrequency", "Low Frequency", (20.0, 200.0), 60.0),
    db("lowBoost", "Low Boost", (0.0, 12.0), 0.0),
    db("lowCut", "Low Attenuation", (0.0, 12.0), 0.0),
    hertz("highFrequency", "High Frequency", (2_000.0, 16_000.0), 8_000.0),
    db("highBoost", "High Boost", (0.0, 12.0), 0.0),
    percent("highWidth", "High Width", 0.5),
    hertz("highCutFrequency", "High Attenuation Frequency", (4_000.0, 20_000.0), 10_000.0),
    db("highCut", "High Attenuation", (0.0, 12.0), 0.0),
    percent("color", "Color", 0.0),
    db("output", "Output", (-24.0, 12.0), 0.0),
    percent("mix", "Dry/Wet", 1.0),
];

pub static EQ: DeviceInfo = DeviceInfo::new("vintage-eq", "Vintage EQ", Role::Effect, &PARAMS);

/// One channel's filters.
#[derive(Default)]
struct Tone {
    low_boost: Shelf,
    low_cut: Shelf,
    high_boost: Svf,
    high_cut: Shelf,
}

pub struct Eq {
    rate: f64,
    params: ParamBank<11>,
    ramps: Ramps<11>,
    tuning: Tuning<TONE>,
    tone: [Tone; 2],
    color: [Color; 2],
    dry: Delay,
}

/// Every parameter as it is, but Output as a gain.
fn targets(params: &ParamBank<11>) -> [f64; 11] {
    let mut targets = *params.values();
    targets[OUTPUT] = db_to_gain_f64(targets[OUTPUT]);
    targets
}

impl Eq {
    /// Made for `rate`, which has been checked.
    pub fn at(rate: f64) -> Self {
        Self::build(rate, ParamBank::new(&PARAMS))
    }

    fn build(rate: f64, params: ParamBank<11>) -> Self {
        Self {
            rate,
            ramps: Ramps::new(rate, targets(&params)),
            tuning: Tuning::new(),
            tone: Default::default(),
            color: [Color::new(rate), Color::new(rate)],
            dry: Delay::new(COLOR_LATENCY),
            params,
        }
    }

    fn tune(&mut self, [low_hz, low_boost, low_cut, high_hz, high_boost, width, cut_hz, high_cut]: [f64; TONE]) {
        let rate = self.rate;
        let q = Q_RANGE.0 * (Q_RANGE.1 / Q_RANGE.0).powf(width);
        let high_boost = SvfCoefficients::bell(rate, high_hz, q, high_boost);
        for tone in &mut self.tone {
            tone.low_boost.set_low(rate, low_hz, low_boost);
            tone.low_cut.set_low(rate, low_hz * LOW_CUT_RATIO, -low_cut);
            tone.high_boost.set(high_boost);
            tone.high_cut.set_high(rate, cut_hz, -high_cut);
        }
    }
}

impl Device for Eq {
    fn info(&self) -> &DeviceInfo {
        &EQ
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let rate = check_sample_rate(sample_rate)?;
        *self = Self::build(rate, self.params.clone());
        Ok(())
    }

    fn reset(&mut self) {
        self.ramps = Ramps::new(self.rate, targets(&self.params));
        self.tuning = Tuning::new();
        self.tone = Default::default();
        self.color.iter_mut().for_each(Color::reset);
        self.dry.reset();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_some() {
            self.ramps.aim(targets(&self.params));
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
            let controls = self.ramps.next();
            let mut shape = [0.0; TONE];
            shape.iter_mut().zip(controls).for_each(|(to, from)| *to = from);
            if self.tuning.due(shape) {
                self.tune(shape);
            }
            let (color, output, mix) = (controls[COLOR], controls[OUTPUT], controls[MIX]);
            let input = sanitized(*frame);
            let dry = self.dry.process(input);
            for ((((out, tone), path), x), dry) in
                frame.iter_mut().zip(&mut self.tone).zip(&mut self.color).zip(input).zip(dry)
            {
                let x = tone.low_cut.process(tone.low_boost.process(x));
                let x = tone.high_cut.process(tone.high_boost.process(x));
                let (clean, added) = path.process(x, x, |v| transformer(v, color));
                *out = sample(dry + mix * ((clean + added) * output - dry));
            }
        }
    }
}
