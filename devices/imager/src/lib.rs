// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Stereo Imager native effect. See docs/spec/mastering-dsp.md.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::MultibandImager;

static PARAMS: [ParamInfo; 7] = [
    ParamInfo::continuous("lowCrossover", "Low Crossover", (20.0, 2000.0), 120.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::continuous("highCrossover", "High Crossover", (200.0, 18000.0), 2500.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::continuous("lowWidth", "Low Width", (0.0, 2.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("midWidth", "Mid Width", (0.0, 2.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("highWidth", "High Width", (0.0, 2.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::toggle("bassMono", "Bass Mono", false),
    ParamInfo::continuous(
        "bassMonoFrequency",
        "Bass Mono Frequency",
        (20.0, 500.0),
        120.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
];

pub static INFO: DeviceInfo = DeviceInfo::new("imager", "Stereo Imager", Role::Effect, &PARAMS);

pub struct Imager {
    params: ParamBank<7>,
    dsp: MultibandImager,
}

impl Imager {
    pub fn with_rate(rate: f64) -> Result<Self, DeviceError> {
        let mut device = Self { params: ParamBank::new(&PARAMS), dsp: MultibandImager::new(check_sample_rate(rate)?) };
        device.apply();
        Ok(device)
    }

    fn apply(&mut self) {
        let p = &self.params;
        self.dsp.set_params(suhina_dsp::ImagerParams {
            low_hz: p.get(0),
            high_hz: p.get(1),
            low_width: p.get(2) as f32,
            mid_width: p.get(3) as f32,
            high_width: p.get(4) as f32,
            bass_mono: p.get(5) >= 0.5,
            bass_mono_hz: p.get(6),
        });
    }

    pub fn correlation(&self) -> f32 {
        self.dsp.correlation()
    }
}

impl Device for Imager {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }
    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        self.dsp = MultibandImager::new(check_sample_rate(rate)?);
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

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        for [l, r] in buffer.as_chunks_mut::<2>().0 {
            (*l, *r) = self.dsp.process_frame(*l, *r);
        }
    }
}
