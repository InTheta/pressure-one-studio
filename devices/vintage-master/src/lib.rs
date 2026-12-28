// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Four stereo mastering processors with a vintage character: a program-dependent compressor, an
//! EQ whose boosts and cuts overlap, a colored true-peak limiter and a tape stage with
//! hysteresis. All are original designs, described in this crate's `README.md`.

mod compressor;
mod eq;
mod limiter;
mod shared;
mod tape;

pub use compressor::COMPRESSOR;
pub use eq::EQ;
pub use limiter::LIMITER;
pub use tape::TAPE;

use suhina_device_api::{Device, DeviceError, DeviceInfo, ProcessContext, check_sample_rate};

/// Which of the four processors a [`Processor`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Compressor,
    Eq,
    Limiter,
    Tape,
}

/// One of the four processors. The choice is made once, when it is built.
pub struct Processor(Box<dyn Device>);

impl Processor {
    /// The `mode` processor made for `rate`; fails for a rate a device cannot run at. Allocates.
    pub fn with_rate(mode: Mode, rate: f64) -> Result<Self, DeviceError> {
        let rate = check_sample_rate(rate)?;
        Ok(Self(match mode {
            Mode::Compressor => Box::new(compressor::Compressor::at(rate)),
            Mode::Eq => Box::new(eq::Eq::at(rate)),
            Mode::Limiter => Box::new(limiter::Limiter::at(rate)),
            Mode::Tape => Box::new(tape::Tape::at(rate)),
        }))
    }
}

impl Device for Processor {
    fn info(&self) -> &DeviceInfo {
        self.0.info()
    }
    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        self.0.prepare(sample_rate)
    }
    fn reset(&mut self) {
        self.0.reset();
    }
    fn set_param(&mut self, index: usize, value: f64) {
        self.0.set_param(index, value);
    }
    fn param(&self, index: usize) -> Option<f64> {
        self.0.param(index)
    }
    fn latency(&self) -> u32 {
        self.0.latency()
    }
    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        self.0.process(context, buffer);
    }
}

#[cfg(test)]
mod tests;
