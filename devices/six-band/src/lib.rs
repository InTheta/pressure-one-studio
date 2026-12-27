// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Six-Band Dynamics: six bands split by Linkwitz-Riley crossovers, each turned down or up by a
//! detector with a frequency range of its own, reading the input or a sidechain. A lookahead
//! delays the sound and not the detectors, and is reported as latency. The design, the parameters
//! and the limits are in this crate's `README.md`.

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit,
    check_sample_rate,
};
use suhina_dsp::band_dynamics::softened;
use suhina_dsp::biquad::BUTTERWORTH_Q;
use suhina_dsp::follower::AttackRelease;
use suhina_dsp::gain::{db_to_gain_f64, gain_to_db_f64};
use suhina_dsp::svf::{Svf, SvfCoefficients};
use suhina_dsp::trim_delay::TrimDelay;
use suhina_dsp::{LinkwitzRiley, Smoother};

pub const BANDS: usize = 6;
const CROSSOVERS: usize = BANDS - 1;
/// The longest lookahead, in seconds: the delay lines are made this long.
pub const MAX_LOOKAHEAD_SECONDS: f64 = 0.02;
/// How long a level change takes to arrive.
const RAMP_SECONDS: f64 = 0.02;
/// How long a crossover or detector frequency change takes to arrive.
const FREQUENCY_RAMP_SECONDS: f64 = 0.05;
/// While a frequency moves, its filters are retuned every this many frames.
const RETUNE_FRAMES: u64 = 16;
/// Levels under this count as this, in decibels.
const LEVEL_FLOOR_DB: f64 = -120.0;

/// Parameter indices, in [`INFO`] order.
pub mod param {
    /// Crossover `c` (from 0) is `CROSSOVER + c`.
    pub const CROSSOVER: usize = 0;
    pub const LOOKAHEAD: usize = 5;
    pub const MIX: usize = 6;
    pub const OUTPUT: usize = 7;
    /// The first band parameter: see [`band`].
    pub const BAND: usize = 8;
    pub const PER_BAND: usize = 11;
    pub const ON: usize = 0;
    pub const SOLO: usize = 1;
    pub const THRESHOLD: usize = 2;
    pub const RATIO: usize = 3;
    pub const RANGE: usize = 4;
    pub const ATTACK: usize = 5;
    pub const RELEASE: usize = 6;
    pub const GAIN: usize = 7;
    pub const DETECT_LOW: usize = 8;
    pub const DETECT_HIGH: usize = 9;
    pub const DETECTOR: usize = 10;
    pub(crate) const COUNT: usize = BAND + super::BANDS * PER_BAND;

    /// The index of band `band`'s (from 0) parameter `which`.
    pub const fn band(band: usize, which: usize) -> usize {
        BAND + band * PER_BAND + which
    }
}

const HERTZ: (f64, f64) = (20.0, 20_000.0);

const fn crossover(id: &'static str, name: &'static str, default: f64) -> ParamInfo {
    ParamInfo::in_group("Crossovers").continuous(id, name, HERTZ, default, Unit::Hertz, Scale::Logarithmic)
}

/// The parameter table, given each band's number and default detector range.
macro_rules! parameters {
    ($($n:literal: $low:literal, $high:literal;)*) => {
        [
            crossover("crossover1", "Crossover 1", 100.0),
            crossover("crossover2", "Crossover 2", 300.0),
            crossover("crossover3", "Crossover 3", 1_000.0),
            crossover("crossover4", "Crossover 4", 3_500.0),
            crossover("crossover5", "Crossover 5", 9_000.0),
            ParamInfo::continuous(
                "lookahead", "Lookahead", (0.0, MAX_LOOKAHEAD_SECONDS), 0.0, Unit::Seconds, Scale::Linear,
            ),
            ParamInfo::continuous("mix", "Dry/Wet", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
            ParamInfo::continuous("output", "Output", (-18.0, 18.0), 0.0, Unit::Decibels, Scale::Linear),
            $(
                ParamInfo::in_group(concat!("Band ", $n))
                    .toggle(concat!("band", $n, "On"), concat!("Band ", $n, " On"), true),
                ParamInfo::in_group(concat!("Band ", $n))
                    .toggle(concat!("band", $n, "Solo"), concat!("Band ", $n, " Solo"), false),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("band", $n, "Threshold"), concat!("Band ", $n, " Threshold"),
                    (-60.0, 0.0), -24.0, Unit::Decibels, Scale::Linear,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("band", $n, "Ratio"), concat!("Band ", $n, " Ratio"),
                    (1.0, 20.0), 1.0, Unit::None, Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("band", $n, "Range"), concat!("Band ", $n, " Range"),
                    (-24.0, 24.0), -12.0, Unit::Decibels, Scale::Linear,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("band", $n, "Attack"), concat!("Band ", $n, " Attack"),
                    (0.0001, 1.0), 0.01, Unit::Seconds, Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("band", $n, "Release"), concat!("Band ", $n, " Release"),
                    (0.005, 5.0), 0.12, Unit::Seconds, Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("band", $n, "Gain"), concat!("Band ", $n, " Gain"),
                    (-18.0, 18.0), 0.0, Unit::Decibels, Scale::Linear,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("band", $n, "DetectLow"), concat!("Band ", $n, " Detect Low"),
                    HERTZ, $low, Unit::Hertz, Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("band", $n, "DetectHigh"), concat!("Band ", $n, " Detect High"),
                    HERTZ, $high, Unit::Hertz, Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).choice(
                    concat!("band", $n, "Detector"), concat!("Band ", $n, " Detector"), &["Sidechain", "Self"], 0,
                ),
            )*
        ]
    };
}

static PARAMS: [ParamInfo; param::COUNT] = parameters! {
    1: 20.0, 100.0;
    2: 100.0, 300.0;
    3: 300.0, 1_000.0;
    4: 1_000.0, 3_500.0;
    5: 3_500.0, 9_000.0;
    6: 9_000.0, 20_000.0;
};

pub static INFO: DeviceInfo = DeviceInfo::new("six-band", "Six-Band Dynamics", Role::Effect, &PARAMS);

/// Moves a smoother to `target`, at once when `settle`.
fn aim(smoother: &mut Smoother, target: f64, settle: bool) {
    if settle { smoother.reset(target as f32) } else { smoother.set_target(target as f32) }
}

/// Steps smoothers that hold log2 of hertz, and says whether their filters are due a retune at
/// stream frame `frame`: every [`RETUNE_FRAMES`] while one moves, and on the frame all arrive.
fn step_frequencies(smoothers: &mut [Smoother], frame: u64) -> bool {
    if smoothers.iter().all(Smoother::is_settled) {
        return false;
    }
    for smoother in smoothers.iter_mut() {
        smoother.next_value();
    }
    frame.is_multiple_of(RETUNE_FRAMES) || smoothers.iter().all(Smoother::is_settled)
}

fn hertz(smoother: &Smoother) -> f64 {
    f64::from(smoother.current()).exp2()
}

/// A sample as the filters take it: a non-finite one is silence.
fn finite(sample: f32) -> f64 {
    if sample.is_finite() { f64::from(sample) } else { 0.0 }
}

/// One channel's crossovers.
#[derive(Clone, Copy)]
struct Splitter {
    splits: [LinkwitzRiley; CROSSOVERS],
    /// `aligns[c]` gives the bands under crossover `c` the phase it gives the bands over it. The
    /// first is never needed: nothing is under the band it splits off.
    aligns: [LinkwitzRiley; CROSSOVERS],
}

impl Splitter {
    fn new(sample_rate: f64) -> Self {
        let crossover = LinkwitzRiley::new(sample_rate, 1_000.0);
        Self { splits: [crossover; CROSSOVERS], aligns: [crossover; CROSSOVERS] }
    }

    fn tune(&mut self, sample_rate: f64, frequencies: &[Smoother; CROSSOVERS]) {
        for ((split, align), frequency) in self.splits.iter_mut().zip(&mut self.aligns).zip(frequencies) {
            split.set_frequency(sample_rate, hertz(frequency));
            align.set_frequency(sample_rate, hertz(frequency));
        }
    }

    fn reset(&mut self) {
        self.splits.iter_mut().chain(&mut self.aligns).for_each(LinkwitzRiley::reset);
    }

    /// Splits `x`, scales each band by its gain and adds the bands up in phase. The sum so far
    /// goes through each later crossover's all-pass, which is four in all instead of one for every
    /// pair of a band and a later crossover.
    #[inline]
    fn process(&mut self, x: f64, gains: &[f64; BANDS]) -> f64 {
        let [first, middle @ .., last] = gains;
        let [first_split, splits @ ..] = &mut self.splits;
        let [_, aligns @ ..] = &mut self.aligns;
        let (low, mut rest) = first_split.split(x);
        let mut sum = low * first;
        for ((split, align), gain) in splits.iter_mut().zip(aligns).zip(middle) {
            let (band, higher) = split.split(rest);
            sum = align.allpass(sum) + band * gain;
            rest = higher;
        }
        sum + rest * last
    }
}

/// One band's detector and gain.
#[derive(Clone, Copy)]
struct Band {
    /// Detect Low and Detect High in order, as log2 of hertz.
    edges: [Smoother; 2],
    /// Each channel's high-pass and low-pass.
    filters: [[Svf; 2]; 2],
    follower: AttackRelease,
    /// The detected peak level, linear.
    level: f64,
    threshold: Smoother,
    /// `1 - 1 / Ratio`: the decibels of change for each decibel over the threshold.
    slope: Smoother,
    range: Smoother,
    gain: Smoother,
    /// 1 while the band is on, 0 while it is off.
    on: Smoother,
    /// 1 while the band is heard, 0 while others are soloed.
    heard: Smoother,
}

impl Band {
    fn new() -> Self {
        let still = Smoother::new(0.0, 1);
        Self {
            edges: [still; 2],
            filters: [[Svf::default(); 2]; 2],
            follower: AttackRelease::default(),
            level: 0.0,
            threshold: still,
            slope: still,
            range: still,
            gain: still,
            on: still,
            heard: still,
        }
    }

    fn tune(&mut self, sample_rate: f64) {
        let [low, high] = &self.edges;
        let high_pass = SvfCoefficients::highpass(sample_rate, hertz(low), BUTTERWORTH_Q);
        let low_pass = SvfCoefficients::lowpass(sample_rate, hertz(high), BUTTERWORTH_Q);
        for [first, second] in &mut self.filters {
            first.set(high_pass);
            second.set(low_pass);
        }
    }

    /// The band's gain for the frame whose detector input is `input`, as (linear gain, how much
    /// the band is heard).
    #[inline]
    fn process(&mut self, input: [f64; 2]) -> (f64, f64) {
        let mut peak = 0.0f64;
        for ([high_pass, low_pass], x) in self.filters.iter_mut().zip(input) {
            peak = peak.max(low_pass.process(high_pass.process(x)).abs());
        }
        self.level = self.follower.rise(self.level, peak);
        if self.level < 1e-15 {
            self.level = 0.0;
        }
        let over = gain_to_db_f64(self.level, LEVEL_FLOOR_DB) - f64::from(self.threshold.next_value());
        let range = f64::from(self.range.next_value());
        let change = (f64::from(self.slope.next_value()) * softened(over)).min(range.abs()).copysign(range);
        let db = (change + f64::from(self.gain.next_value())) * f64::from(self.on.next_value());
        (db_to_gain_f64(db), f64::from(self.heard.next_value()))
    }
}

pub struct SixBand {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    /// Crossovers from low to high, as log2 of hertz.
    crossovers: [Smoother; CROSSOVERS],
    splitters: [Splitter; 2],
    bands: [Band; BANDS],
    delays: [TrimDelay; 2],
    /// The delay the device runs with, in frames; it changes only when the device is built.
    lookahead: u32,
    mix: Smoother,
    output: Smoother,
    /// Frames since the last reset.
    frame: u64,
}

impl Default for SixBand {
    fn default() -> Self {
        Self::new()
    }
}

impl SixBand {
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// The same, made for `sample_rate`; fails for a rate a device cannot run at. Allocates.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(Self::at)
    }

    fn delay_line(sample_rate: f64) -> TrimDelay {
        TrimDelay::new(sample_rate, MAX_LOOKAHEAD_SECONDS)
    }

    /// Everything for `sample_rate`, which has been checked.
    fn at(sample_rate: f64) -> Self {
        let mut device = Self {
            sample_rate,
            params: ParamBank::new(&PARAMS),
            crossovers: [Smoother::new(0.0, 1); CROSSOVERS],
            splitters: [Splitter::new(sample_rate); 2],
            bands: [Band::new(); BANDS],
            delays: [Self::delay_line(sample_rate), Self::delay_line(sample_rate)],
            lookahead: 0,
            mix: Smoother::new(1.0, 1),
            output: Smoother::new(0.0, 1),
            frame: 0,
        };
        device.set_ramps();
        device.latch_lookahead();
        device.reset();
        device
    }

    fn set_ramps(&mut self) {
        let level = Smoother::ramp_frames(RAMP_SECONDS, self.sample_rate);
        let frequency = Smoother::ramp_frames(FREQUENCY_RAMP_SECONDS, self.sample_rate);
        for smoother in &mut self.crossovers {
            smoother.set_ramp(frequency);
        }
        for band in &mut self.bands {
            for smoother in &mut band.edges {
                smoother.set_ramp(frequency);
            }
            let Band { threshold, slope, range, gain, on, heard, .. } = band;
            for smoother in [threshold, slope, range, gain, on, heard] {
                smoother.set_ramp(level);
            }
        }
        self.mix.set_ramp(level);
        self.output.set_ramp(level);
    }

    /// Takes the Lookahead as the delay to run with. The host compensates the latency it read
    /// when the device was built, so only building the device may call this.
    fn latch_lookahead(&mut self) {
        self.lookahead = (self.params.get(param::LOOKAHEAD) * self.sample_rate).round() as u32;
        for delay in &mut self.delays {
            delay.set_frames(f64::from(self.lookahead));
        }
    }

    /// Hands every value to what uses it, at once when `settle` and smoothed otherwise.
    fn apply(&mut self, settle: bool) {
        let params = &self.params;
        let mut frequencies = [0.0; CROSSOVERS];
        for (c, frequency) in frequencies.iter_mut().enumerate() {
            *frequency = params.get(param::CROSSOVER + c).log2();
        }
        frequencies.sort_unstable_by(f64::total_cmp);
        for (smoother, frequency) in self.crossovers.iter_mut().zip(frequencies) {
            aim(smoother, frequency, settle);
        }
        let any_solo = (0..BANDS).any(|b| params.on(param::band(b, param::SOLO)));
        for (b, band) in self.bands.iter_mut().enumerate() {
            let value = |which| params.get(param::band(b, which));
            let on = |which| params.on(param::band(b, which));
            let (low, high) = (value(param::DETECT_LOW).log2(), value(param::DETECT_HIGH).log2());
            let [low_edge, high_edge] = &mut band.edges;
            aim(low_edge, low.min(high), settle);
            aim(high_edge, low.max(high), settle);
            aim(&mut band.threshold, value(param::THRESHOLD), settle);
            aim(&mut band.slope, 1.0 - 1.0 / value(param::RATIO).max(1.0), settle);
            aim(&mut band.range, value(param::RANGE), settle);
            aim(&mut band.gain, value(param::GAIN), settle);
            aim(&mut band.on, if on(param::ON) { 1.0 } else { 0.0 }, settle);
            aim(&mut band.heard, if !any_solo || on(param::SOLO) { 1.0 } else { 0.0 }, settle);
            band.follower = AttackRelease::new(value(param::ATTACK), value(param::RELEASE), self.sample_rate);
        }
        aim(&mut self.mix, params.get(param::MIX), settle);
        aim(&mut self.output, params.get(param::OUTPUT), settle);
    }

    fn render(&mut self, key: Option<&[f32]>, buffer: &mut [f32]) {
        let mut reads_key = [false; BANDS];
        for (b, reads) in reads_key.iter_mut().enumerate() {
            *reads = key.is_some() && !self.params.on(param::band(b, param::DETECTOR));
        }
        let mut keys = key.unwrap_or_default().as_chunks::<2>().0.iter();
        for frame in buffer.as_chunks_mut::<2>().0 {
            if step_frequencies(&mut self.crossovers, self.frame) {
                for splitter in &mut self.splitters {
                    splitter.tune(self.sample_rate, &self.crossovers);
                }
            }
            let input = frame.map(finite);
            let key = keys.next().map_or([0.0; 2], |pair| pair.map(finite));
            let mix = f64::from(self.mix.next_value());
            let output = db_to_gain_f64(f64::from(self.output.next_value()));
            let mut gains = [0.0; BANDS];
            for ((band, gain), reads_key) in self.bands.iter_mut().zip(&mut gains).zip(reads_key) {
                if step_frequencies(&mut band.edges, self.frame) {
                    band.tune(self.sample_rate);
                }
                let (change, heard) = band.process(if reads_key { key } else { input });
                // The dry signal of the mix is the band itself, so the two are in phase.
                *gain = heard * (1.0 + (change * output - 1.0) * mix);
            }
            for (((sample, x), delay), splitter) in
                frame.iter_mut().zip(input).zip(&mut self.delays).zip(&mut self.splitters)
            {
                let y = splitter.process(delay.process(x), &gains);
                *sample = y.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32;
            }
            self.frame = self.frame.wrapping_add(1);
        }
    }
}

impl Device for SixBand {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn built(&mut self) {
        self.latch_lookahead();
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        self.sample_rate = check_sample_rate(sample_rate)?;
        self.delays = [Self::delay_line(self.sample_rate), Self::delay_line(self.sample_rate)];
        self.set_ramps();
        self.latch_lookahead();
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.apply(true);
        for splitter in &mut self.splitters {
            splitter.tune(self.sample_rate, &self.crossovers);
            splitter.reset();
        }
        for band in &mut self.bands {
            band.tune(self.sample_rate);
            band.filters.iter_mut().flatten().for_each(Svf::reset);
            band.level = 0.0;
        }
        self.delays.iter_mut().for_each(TrimDelay::reset);
        self.frame = 0;
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_some() {
            self.apply(false);
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        self.lookahead
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        self.render(None, buffer);
    }

    fn process_keyed(&mut self, _context: &ProcessContext, key: &[f32], buffer: &mut [f32]) {
        self.render(Some(key), buffer);
    }
}

#[cfg(test)]
mod tests;
