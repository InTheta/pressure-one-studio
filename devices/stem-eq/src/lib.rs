// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Stem balance and broad tone controls for the local split workflow. See README.md.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::{Smoother, Svf, SvfCoefficients};

const fn db(id: &'static str, name: &'static str, min: f64) -> ParamInfo {
    ParamInfo::continuous(id, name, (min, 12.0), 0.0, Unit::Decibels, Scale::Linear)
}

static PARAMS: [ParamInfo; 4] = [
    db("level", "Level", -24.0),
    db("low", "Low 150 Hz", -12.0),
    db("mid", "Mid 1.5 kHz", -12.0),
    db("high", "High 7 kHz", -12.0),
];
pub static INFO: DeviceInfo = DeviceInfo::new("stem-eq", "Stem EQ", Role::Effect, &PARAMS);

pub struct StemEq {
    rate: f64,
    params: ParamBank<4>,
    ramps: [Smoother; 4],
    filters: [[Svf; 3]; 2],
    gain: f64,
}

impl StemEq {
    pub fn with_rate(rate: f64) -> Result<Self, DeviceError> {
        let mut device = Self {
            rate: check_sample_rate(rate)?,
            params: ParamBank::new(&PARAMS),
            ramps: [Smoother::new(0.0, 1); 4],
            filters: Default::default(),
            gain: 1.0,
        };
        device.reset();
        Ok(device)
    }

    fn retune(&mut self) {
        let [level, low, mid, high] = self.ramps.each_ref().map(|s| f64::from(s.current()));
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let coefficients = [
            SvfCoefficients::low_shelf(self.rate, 150.0, q, low),
            SvfCoefficients::bell(self.rate, 1500.0, 0.9, mid),
            SvfCoefficients::high_shelf(self.rate, 7000.0, q, high),
        ];
        for side in &mut self.filters {
            for (filter, c) in side.iter_mut().zip(coefficients) {
                filter.set(c);
            }
        }
        self.gain = 10f64.powf(level / 20.0);
    }
}
impl Device for StemEq {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }
    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        self.rate = check_sample_rate(rate)?;
        self.reset();
        Ok(())
    }
    fn reset(&mut self) {
        self.filters = Default::default();
        self.ramps =
            std::array::from_fn(|i| Smoother::new(self.params.get(i) as f32, Smoother::ramp_frames(0.01, self.rate)));
        self.retune();
    }
    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_some()
            && let Some(s) = self.ramps.get_mut(index)
        {
            s.set_target(self.params.get(index) as f32);
        }
    }
    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }
    fn process(&mut self, _: &ProcessContext, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            if !self.ramps.iter().all(Smoother::is_settled) {
                for ramp in &mut self.ramps {
                    ramp.next_value();
                }
                self.retune();
            }
            for (sample, filters) in frame.iter_mut().zip(&mut self.filters) {
                let mut x = if sample.is_finite() { f64::from(*sample) } else { 0.0 };
                for filter in filters {
                    x = filter.process(x);
                }
                *sample = (x * self.gain).clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flat_is_exact_and_rebalance_is_independent_of_block_size() {
        for rate in [44100.0, 48000.0, 96000.0] {
            let mut d = StemEq::with_rate(rate).unwrap();
            let tone: Vec<_> = (0..4096).flat_map(|i| [(i as f32 * 0.23).sin(), 0.0]).collect();
            let mut flat = tone.clone();
            d.process(&ProcessContext::default(), &mut flat);
            assert!(flat == tone);
            let mut whole = tone.clone();
            d.set_param(0, -6.0);
            d.process(&ProcessContext::default(), &mut whole);
            let mut split = tone.clone();
            d.set_param(0, 0.0);
            d.reset();
            d.set_param(0, -6.0);
            for block in split.chunks_mut(114) {
                d.process(&ProcessContext::default(), block);
            }
            assert!(whole == split);
            assert!(whole.iter().zip(&tone).skip(2000).all(|(a, b)| (a - b * 0.5011872).abs() < 1e-6));
        }
    }

    #[test]
    fn tone_controls_boost_their_own_region() {
        for (i, hz) in [(1, 35.0), (2, 1500.0), (3, 16000.0)] {
            let mut d = StemEq::with_rate(48000.0).unwrap();
            d.set_param(i, 6.0);
            d.reset();
            let mut signal: Vec<_> = (0..12000)
                .flat_map(|n| [((n as f64) * hz * std::f64::consts::TAU / 48000.0).sin() as f32, 0.0])
                .collect();
            d.process(&ProcessContext::default(), &mut signal);
            let power = signal.iter().skip(12000).map(|x| x * x).sum::<f32>() / 6000.0;
            assert!((1.75..2.1).contains(&power), "{hz} Hz power {power}");
            assert!(signal.iter().skip(1).step_by(2).all(|s| *s == 0.0));
        }
    }
}
