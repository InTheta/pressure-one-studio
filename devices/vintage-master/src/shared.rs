// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the four processors share: parameter shorthands, ramps, the color path, the transformer
//! curve and the level rider.

use suhina_device_api::{ParamInfo, Scale, Unit};
use suhina_dsp::gain::db_to_gain_f64;
use suhina_dsp::{AttackRelease, DcBlocker, DelayLine, Oversampler2x, Smoother, Svf, SvfCoefficients};

/// Ramp of every continuous control.
const RAMP_SECONDS: f64 = 0.02;
/// Delay of the color path, in frames.
pub const COLOR_LATENCY: usize = Oversampler2x::LATENCY as usize;
/// Most reduction a level rider applies.
const MAX_REDUCTION_DB: f64 = 60.0;
/// Time the slow part of the release takes to charge.
const CHARGE_SECONDS: f64 = 0.25;
/// How much slower than Release the slow part lets go.
const SLOW_RELEASE: f64 = 6.0;

pub const fn db(id: &'static str, name: &'static str, range: (f64, f64), default: f64) -> ParamInfo {
    ParamInfo::continuous(id, name, range, default, Unit::Decibels, Scale::Linear)
}

pub const fn hertz(id: &'static str, name: &'static str, range: (f64, f64), default: f64) -> ParamInfo {
    ParamInfo::continuous(id, name, range, default, Unit::Hertz, Scale::Logarithmic)
}

pub const fn seconds(id: &'static str, name: &'static str, range: (f64, f64), default: f64) -> ParamInfo {
    ParamInfo::continuous(id, name, range, default, Unit::Seconds, Scale::Logarithmic)
}

pub const fn percent(id: &'static str, name: &'static str, default: f64) -> ParamInfo {
    ParamInfo::continuous(id, name, (0.0, 1.0), default, Unit::Percent, Scale::Linear)
}

/// `frame` as numbers to work with; anything non-finite is silence.
#[inline]
pub fn sanitized(frame: [f32; 2]) -> [f64; 2] {
    frame.map(|x| if x.is_finite() { f64::from(x) } else { 0.0 })
}

/// `x` as an output sample, never infinite.
#[inline]
pub fn sample(x: f64) -> f32 {
    if x.is_finite() { x.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32 } else { 0.0 }
}

/// A set of ramped control values.
pub struct Ramps<const N: usize>([Smoother; N]);

impl<const N: usize> Ramps<N> {
    pub fn new(rate: f64, targets: [f64; N]) -> Self {
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, rate);
        Self(targets.map(|target| Smoother::new(target as f32, ramp)))
    }

    pub fn aim(&mut self, targets: [f64; N]) {
        for (ramp, target) in self.0.iter_mut().zip(targets) {
            ramp.set_target(target as f32);
        }
    }

    #[inline]
    pub fn next(&mut self) -> [f64; N] {
        self.0.each_mut().map(|ramp| f64::from(ramp.next_value()))
    }
}

/// Says when filters are due new coefficients: at the first frame, then on every frame whose
/// controls differ from the last ones used. Holding coefficients for a few frames instead would
/// turn a moving gain into steps, which are heard as a buzz.
pub struct Tuning<const N: usize>(Option<[f64; N]>);

impl<const N: usize> Tuning<N> {
    pub fn new() -> Self {
        Self(None)
    }

    #[inline]
    pub fn due(&mut self, controls: [f64; N]) -> bool {
        let moved = self.0 != Some(controls);
        self.0 = Some(controls);
        moved
    }
}

/// A stereo delay of whole frames, for a dry signal.
pub struct Delay {
    lines: [DelayLine; 2],
    frames: usize,
}

impl Delay {
    pub fn new(frames: usize) -> Self {
        Self { lines: [DelayLine::new(frames), DelayLine::new(frames)], frames }
    }

    #[inline]
    pub fn process(&mut self, frame: [f64; 2]) -> [f64; 2] {
        let mut out = [0.0; 2];
        for ((line, x), y) in self.lines.iter_mut().zip(frame).zip(&mut out) {
            *y = f64::from(line.read(self.frames));
            line.push(sample(x));
        }
        out
    }

    pub fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::clear);
    }
}

/// One channel's path through a curve: a clean copy, and separately what the curve adds to it,
/// made at twice the rate. Both leave [`COLOR_LATENCY`] frames late.
pub struct Color {
    clean: DelayLine,
    oversampler: Oversampler2x,
    dc: DcBlocker,
}

impl Color {
    pub fn new(rate: f64) -> Self {
        Self { clean: DelayLine::new(COLOR_LATENCY), oversampler: Oversampler2x::new(), dc: DcBlocker::new(rate) }
    }

    /// The delayed `x`, and `added` of the oversampled `hot` (usually `x` itself).
    #[inline]
    pub fn process(&mut self, x: f64, hot: f64, added: impl FnMut(f64) -> f64) -> (f64, f64) {
        let clean = f64::from(self.clean.read(COLOR_LATENCY));
        self.clean.push(sample(x));
        let added = self.oversampler.process(hot, added);
        (clean, self.dc.process(added))
    }

    pub fn reset(&mut self) {
        self.clean.clear();
        self.oversampler.reset();
        self.dc.reset();
    }
}

/// A first-order shelf, half way in decibels at its frequency. It is a mix of its input and a
/// low-pass whose state is a level in the signal, so it can move while sound passes without the
/// bumps a direct-form shelf makes.
#[derive(Default)]
pub struct Shelf {
    lowpass: Svf,
    /// Gain of the input and of the low-passed input.
    mix: [f64; 2],
}

impl Shelf {
    /// The low-pass of a shelf at `hz` whose corner the shelf's gain moves by `factor`.
    fn tune(&mut self, rate: f64, hz: f64, factor: f64) {
        let turn = std::f64::consts::PI / rate;
        let corner = (factor * (turn * hz.min(0.49 * rate)).tan()).atan() / turn;
        self.lowpass.set(SvfCoefficients::lowpass_first_order(rate, corner));
    }

    /// Boosts or cuts `gain_db` below `hz`.
    pub fn set_low(&mut self, rate: f64, hz: f64, gain_db: f64) {
        self.tune(rate, hz, db_to_gain_f64(-0.5 * gain_db));
        self.mix = [1.0, db_to_gain_f64(gain_db) - 1.0];
    }

    /// Boosts or cuts `gain_db` above `hz`.
    pub fn set_high(&mut self, rate: f64, hz: f64, gain_db: f64) {
        self.tune(rate, hz, db_to_gain_f64(0.5 * gain_db));
        let gain = db_to_gain_f64(gain_db);
        self.mix = [gain, 1.0 - gain];
    }

    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        self.mix[0] * x + self.mix[1] * self.lowpass.process(x)
    }

    pub fn reset(&mut self) {
        self.lowpass.reset();
    }
}

/// What the transformer curve adds to `x`, for `amount` 0 to 1 (README › Transformer curve).
#[inline]
pub fn transformer(x: f64, amount: f64) -> f64 {
    /// `tanh(0.25)`, the curve's offset.
    const TANH_OFFSET: f64 = 0.244_918_662_403_709_13;
    let gain = 0.5 + amount;
    let shaped = ((gain * x + 0.25).tanh() - TANH_OFFSET) / (gain * (1.0 - TANH_OFFSET * TANH_OFFSET));
    amount * (shaped - x)
}

/// Reduction wanted `over` decibels above the threshold: gentle at first, then toward `slope`.
#[inline]
pub fn wanted_reduction(over: f64, knee: f64, slope: f64) -> f64 {
    if over > 0.0 { slope * over * over / (over + knee) } else { 0.0 }
}

/// A gain reduction with a fast release and a slow one that sustained reduction charges.
pub struct Rider {
    fast: AttackRelease,
    slow: AttackRelease,
    reduction: f64,
    charge: f64,
}

impl Rider {
    pub fn new(attack: f64, release: f64, rate: f64) -> Self {
        let mut rider =
            Self { fast: AttackRelease::default(), slow: AttackRelease::default(), reduction: 0.0, charge: 0.0 };
        rider.tune(attack, release, rate);
        rider
    }

    /// New times; the reduction carries on from where it is.
    pub fn tune(&mut self, attack: f64, release: f64, rate: f64) {
        self.fast = AttackRelease::new(attack, release, rate);
        self.slow = AttackRelease::new(CHARGE_SECONDS, release * SLOW_RELEASE, rate);
    }

    /// The reduction to apply now, in decibels, keeping `program` (0 to 1) of the slow part.
    #[inline]
    pub fn step(&mut self, wanted: f64, program: f64) -> f64 {
        let settle = |x: f64| if x > 1e-9 { x.min(MAX_REDUCTION_DB) } else { 0.0 };
        self.reduction = settle(self.fast.rise(self.reduction, wanted.min(MAX_REDUCTION_DB)));
        self.charge = settle(self.slow.rise(self.charge, self.reduction));
        self.reduction.max(self.charge * program)
    }

    pub fn reset(&mut self) {
        self.reduction = 0.0;
        self.charge = 0.0;
    }
}
