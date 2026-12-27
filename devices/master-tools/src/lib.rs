// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Stereo-linked processors for voice, drum and mix buses. Control ramps persist across blocks.
//! No buffers, locks or lookahead. Band processors mix a gain delta into the untouched signal.
//! Channels aims a processor at the whole stereo signal, or only at its mid or side part.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::{Smoother, Svf, SvfCoefficients};

const fn db(id: &'static str, name: &'static str, limits: (f64, f64), initial: f64) -> ParamInfo {
    ParamInfo::continuous(id, name, limits, initial, Unit::Decibels, Scale::Linear)
}

const fn frequency(range: (f64, f64), default: f64) -> ParamInfo {
    ParamInfo::continuous("frequency", "Frequency", range, default, Unit::Hertz, Scale::Logarithmic)
}

const fn seconds(id: &'static str, name: &'static str, default: f64) -> ParamInfo {
    ParamInfo::continuous(id, name, (0.0001, 2.0), default, Unit::Seconds, Scale::Logarithmic)
}

const MIX: ParamInfo = ParamInfo::continuous("mix", "Mix", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear);
const CHANNELS: ParamInfo = ParamInfo::choice("channels", "Channels", &["Stereo", "Mid", "Side"], 0);
const CHANNELS_INDEX: usize = 6;
const RANGE: ParamInfo = db("range", "Range", (0.0, 24.0), 6.0);

static GATE_PARAMS: [ParamInfo; 7] = [
    db("threshold", "Threshold", (-90.0, 0.0), -48.0),
    db("range", "Range", (0.0, 90.0), 50.0),
    db("hysteresis", "Hysteresis", (0.0, 18.0), 4.0),
    seconds("attack", "Attack", 0.0005),
    seconds("release", "Release", 0.10),
    MIX,
    CHANNELS,
];
static ESS_PARAMS: [ParamInfo; 7] = [
    db("threshold", "Threshold", (-70.0, 0.0), -24.0),
    RANGE,
    frequency((2000.0, 16000.0), 6500.0),
    seconds("attack", "Attack", 0.001),
    seconds("release", "Release", 0.06),
    MIX,
    CHANNELS,
];
static BASS_PARAMS: [ParamInfo; 7] = [
    db("threshold", "Threshold", (-70.0, 0.0), -18.0),
    RANGE,
    frequency((30.0, 500.0), 140.0),
    seconds("attack", "Attack", 0.012),
    seconds("release", "Release", 0.16),
    MIX,
    CHANNELS,
];
static PUNCH_PARAMS: [ParamInfo; 7] = [
    db("attackGain", "Attack Gain", (-12.0, 12.0), 3.0),
    db("body", "Body", (-12.0, 12.0), 0.0),
    db("floor", "Noise Floor", (-96.0, -18.0), -65.0),
    seconds("attack", "Fast", 0.001),
    seconds("release", "Slow", 0.05),
    MIX,
    CHANNELS,
];

pub static GATE: DeviceInfo = DeviceInfo::new("gate", "Stereo Gate", Role::Effect, &GATE_PARAMS);
pub static DE_ESSER: DeviceInfo = DeviceInfo::new("de-esser", "De-Esser", Role::Effect, &ESS_PARAMS);
pub static BASS: DeviceInfo = DeviceInfo::new("bass-control", "Bass Control", Role::Effect, &BASS_PARAMS);
pub static PUNCH: DeviceInfo = DeviceInfo::new("transient-shaper", "Transient Shaper", Role::Effect, &PUNCH_PARAMS);

#[derive(Clone, Copy)]
pub enum Mode {
    Gate,
    DeEsser,
    Bass,
    Punch,
}

pub struct Processor {
    mode: Mode,
    rate: f64,
    values: ParamBank<7>,
    ramps: [Smoother; 6],
    /// How much of the mid and of the side is processed. Both at 1 is plain stereo.
    parts: [Smoother; 2],
    filters: [Svf; 2],
    envelope: f64,
    slow: f64,
    open: bool,
    hold: u32,
    gain: f64,
    hz: f64,
}

impl Processor {
    pub fn new(mode: Mode, rate: f64) -> Result<Self, DeviceError> {
        let params = match mode {
            Mode::Gate => &GATE_PARAMS,
            Mode::Bass => &BASS_PARAMS,
            Mode::DeEsser => &ESS_PARAMS,
            Mode::Punch => &PUNCH_PARAMS,
        };
        let mut p = Self {
            mode,
            rate: check_sample_rate(rate)?,
            values: ParamBank::new(params),
            ramps: [Smoother::new(0.0, 1); 6],
            parts: [Smoother::new(1.0, 1); 2],
            filters: [Svf::default(); 2],
            envelope: 0.0,
            slow: 0.0,
            open: false,
            hold: 0,
            gain: 1.0,
            hz: 0.0,
        };
        p.reset();
        Ok(p)
    }

    fn target(&self, i: usize) -> f32 {
        let value = self.values.get(i);
        let mapped = match (self.mode, i) {
            (_, 3 | 4) => 1.0 - (-1.0 / (self.rate * value)).exp(),
            (Mode::Punch, 0..=2) | (Mode::Gate, 0) => 10.0_f64.powf(value / 20.0),
            (Mode::Gate, 1 | 2) => 10.0_f64.powf(-value / 20.0),
            _ => value,
        };
        mapped as f32
    }

    fn part_targets(&self) -> [f32; 2] {
        match self.values.get(CHANNELS_INDEX).round() as u8 {
            1 => [1.0, 0.0],
            2 => [0.0, 1.0],
            _ => [1.0, 1.0],
        }
    }

    fn band(&mut self, input: [f64; 2], hz: f64) -> [f64; 2] {
        if !matches!(self.mode, Mode::Bass | Mode::DeEsser) {
            return input;
        }
        if self.hz != hz {
            self.hz = hz;
            let c = if matches!(self.mode, Mode::Bass) {
                SvfCoefficients::lowpass_first_order(self.rate, hz)
            } else {
                SvfCoefficients::bandpass(self.rate, hz, 1.1)
            };
            for filter in &mut self.filters {
                filter.set(c);
            }
        }
        [self.filters[0].process(input[0]), self.filters[1].process(input[1])]
    }

    fn dynamics(&mut self, peak: f64, [first, second, third, attack, release, _]: [f64; 6]) -> f64 {
        match self.mode {
            Mode::Gate => {
                if peak >= first {
                    self.open = true;
                    self.hold = (self.rate * 0.025) as u32;
                } else if self.hold > 0 {
                    self.hold -= 1;
                } else if peak < first * third {
                    self.open = false;
                }
                let target = if self.open { 1.0 } else { second };
                self.gain += (target - self.gain) * if self.open { attack } else { release };
            }
            Mode::Punch => {
                self.envelope += (peak - self.envelope) * attack;
                self.slow += (peak - self.slow) * release.min(attack);
                let onset = ((self.envelope - self.slow) / self.envelope.max(third)).clamp(0.0, 1.0);
                let active = (self.envelope / third).min(1.0);
                self.gain = 1.0 + active * (second - 1.0 + onset * (first - second));
            }
            Mode::Bass | Mode::DeEsser => {
                let level = 20.0 * peak.max(1e-12).log10();
                let cut = ((level - first) * 0.75).clamp(0.0, second);
                let target = 10.0_f64.powf(-cut / 20.0);
                self.gain += (target - self.gain) * if target < self.gain { attack } else { release };
            }
        }
        if self.envelope.abs() < 1e-25 {
            self.envelope = 0.0;
        }
        if self.slow.abs() < 1e-25 {
            self.slow = 0.0;
        }
        self.gain
    }
}

/// The part of `band` to process, as left and right, and the level its detector reads.
///
/// `max(|l|, |r|)` equals `|m| + |s|`, so the weighted level moves without a step from the
/// stereo peak to the level of one part while the weights ramp.
fn select(band: [f64; 2], [mid, side]: [f64; 2]) -> ([f64; 2], f64) {
    let [l, r] = band;
    // Plain stereo skips the matrix, whose rounding would change existing projects' output.
    if mid == 1.0 && side == 1.0 {
        return (band, l.abs().max(r.abs()));
    }
    let m = 0.5 * (l + r) * mid;
    let s = 0.5 * (l - r) * side;
    ([m + s, m - s], m.abs() + s.abs())
}

impl Device for Processor {
    fn info(&self) -> &DeviceInfo {
        match self.mode {
            Mode::Gate => &GATE,
            Mode::Bass => &BASS,
            Mode::DeEsser => &DE_ESSER,
            Mode::Punch => &PUNCH,
        }
    }
    fn prepare(&mut self, rate: f64) -> Result<(), DeviceError> {
        self.rate = check_sample_rate(rate)?;
        self.reset();
        Ok(())
    }
    fn reset(&mut self) {
        for i in 0..6 {
            self.ramps[i] = Smoother::new(self.target(i), Smoother::ramp_frames(0.01, self.rate));
        }
        self.parts = self.part_targets().map(|part| Smoother::new(part, Smoother::ramp_frames(0.01, self.rate)));
        self.filters = [Svf::default(); 2];
        self.hz = 0.0;
        self.envelope = 0.0;
        self.slow = 0.0;
        self.open = false;
        self.hold = 0;
        self.gain = if matches!(self.mode, Mode::Gate) { f64::from(self.target(1)) } else { 1.0 };
    }
    fn set_param(&mut self, index: usize, value: f64) {
        if self.values.set(index, value).is_none() {
            return;
        }
        if index == CHANNELS_INDEX {
            let targets = self.part_targets();
            for (part, target) in self.parts.iter_mut().zip(targets) {
                part.set_target(target);
            }
        } else {
            let target = self.target(index);
            if let Some(ramp) = self.ramps.get_mut(index) {
                ramp.set_target(target);
            }
        }
    }
    fn param(&self, index: usize) -> Option<f64> {
        self.values.param(index)
    }
    fn process(&mut self, _ctx: &ProcessContext, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let controls = self.ramps.each_mut().map(|s| f64::from(s.next_value()));
            let input = frame.map(|v| if v.is_finite() { f64::from(v) } else { 0.0 });
            let band = self.band(input, controls[2]);
            let parts = self.parts.each_mut().map(|s| f64::from(s.next_value()));
            let (band, peak) = select(band, parts);
            let gain = self.dynamics(peak, controls);
            for i in 0..2 {
                let out = input[i] + controls[5] * (gain - 1.0) * band[i];
                frame[i] = out.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests;
