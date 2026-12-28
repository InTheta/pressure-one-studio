// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! True Peak Maximizer native effect. See docs/spec/mastering-dsp.md.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::TruePeakMaximizer;

static PARAMS: [ParamInfo; 4] = [
    ParamInfo::continuous("threshold", "Threshold", (-30.0, 0.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("ceiling", "Ceiling (dBTP)", (-6.0, 0.0), -1.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("release", "Release", (0.001, 2.0), 0.05, Unit::Seconds, Scale::Logarithmic),
    ParamInfo::continuous("character", "Character", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
];

pub static INFO: DeviceInfo = DeviceInfo::new("maximizer", "True Peak Maximizer", Role::Effect, &PARAMS);

pub struct Maximizer {
    params: ParamBank<4>,
    dsp: TruePeakMaximizer,
}

impl Maximizer {
    pub fn with_rate(rate: f64) -> Result<Self, DeviceError> {
        let mut device =
            Self { params: ParamBank::new(&PARAMS), dsp: TruePeakMaximizer::new(check_sample_rate(rate)?) };
        device.apply();
        Ok(device)
    }

    fn apply(&mut self) {
        let p = &self.params;
        // The host stores times in seconds. The detector takes milliseconds.
        self.dsp.set_params(p.get(0) as f32, p.get(1) as f32, (p.get(2) * 1000.0) as f32, p.get(3) as f32);
    }

    pub fn gain_reduction_db(&self) -> f32 {
        self.dsp.gain_reduction_db()
    }
}

impl Device for Maximizer {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }
    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        self.dsp = TruePeakMaximizer::new(check_sample_rate(rate)?);
        self.apply();
        Ok(())
    }
    fn reset(&mut self) {
        self.dsp.reset();
    }
    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_some() {
            self.apply();
        }
    }
    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }
    fn latency(&self) -> u32 {
        self.dsp.latency_frames() as u32
    }
    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        for [l, r] in buffer.as_chunks_mut::<2>().0 {
            (*l, *r) = self.dsp.process_frame(*l, *r);
        }
    }
}
