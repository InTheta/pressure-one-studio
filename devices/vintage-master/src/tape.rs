// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Vintage Tape: emphasized saturation with a hysteresis loop, then head bump, treble loss and a
//! transport whose speed can waver.

use suhina_device_api::{
    Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, check_sample_rate,
};
use suhina_dsp::gain::db_to_gain_f64;
use suhina_dsp::{DelayLine, FirstOrder, FirstOrderCoefficients, Svf, SvfCoefficients};

use crate::shared::{COLOR_LATENCY, Color, Delay, Ramps, Shelf, Tuning, db, percent, sample, sanitized};

const DRIVE: usize = 0;
const BIAS: usize = 1;
const SPEED: usize = 2;
const HEAD_BUMP: usize = 3;
const FLUTTER: usize = 4;
const OUTPUT: usize = 5;
const MIX: usize = 6;

/// Lift of the highs before saturation, and the middle of its shelf.
const EMPHASIS_DB: f64 = 6.0;
const EMPHASIS_HZ: f64 = 4_000.0;
/// Level the curve approaches.
const SATURATION: f64 = 1.5;
/// How far the play operator lets its input move before following, and its weight at no bias.
const PLAY_RADIUS: f64 = 0.05;
const PLAY_WEIGHT: f64 = 0.3;
const BUMP_Q: f64 = 0.9;
/// Delay of the transport while its speed is steady.
const TRANSPORT_SECONDS: f64 = 0.0005;
/// The two waverings of the speed: rate in Hz and the largest change of speed.
const WAVER: [(f64, f64); 2] = [(0.55, 0.0015), (7.7, 0.0008)];

/// Per speed: head bump frequency, treble loss frequency and treble loss in decibels.
const SPEEDS: [[f64; 3]; 3] = [[28.0, 7_000.0, 6.0], [55.0, 12_000.0, 4.0], [110.0, 16_000.0, 2.5]];

static PARAMS: [ParamInfo; 7] = [
    db("drive", "Drive", (-12.0, 18.0), 0.0),
    percent("bias", "Bias", 0.5),
    ParamInfo::choice("speed", "Speed", &["7.5 ips", "15 ips", "30 ips"], 1),
    db("headBump", "Head Bump", (0.0, 6.0), 1.5),
    percent("flutter", "Flutter", 0.0),
    db("output", "Output", (-24.0, 12.0), 0.0),
    percent("mix", "Dry/Wet", 1.0),
];

pub static TAPE: DeviceInfo = DeviceInfo::new("vintage-tape", "Vintage Tape", Role::Effect, &PARAMS);

/// One channel.
struct Track {
    emphasis: FirstOrder,
    color: Color,
    /// Where the play operator is, at the oversampled rate.
    play: f64,
    deemphasis: FirstOrder,
    bump: Svf,
    loss: Shelf,
    transport: DelayLine,
}

impl Track {
    fn new(rate: f64, transport_frames: usize) -> Self {
        let lift = db_to_gain_f64(EMPHASIS_DB);
        Self {
            emphasis: FirstOrder::new(FirstOrderCoefficients::high_shelf(rate, EMPHASIS_HZ, lift)),
            color: Color::new(rate),
            play: 0.0,
            deemphasis: FirstOrder::new(FirstOrderCoefficients::high_shelf(rate, EMPHASIS_HZ, 1.0 / lift)),
            bump: Svf::default(),
            loss: Shelf::default(),
            // The steady delay sits in the middle of what the wavering can reach.
            transport: DelayLine::new(transport_frames * 2),
        }
    }

    fn reset(&mut self) {
        self.emphasis.reset();
        self.color.reset();
        self.play = 0.0;
        self.deemphasis.reset();
        self.bump.reset();
        self.loss.reset();
        self.transport.clear();
    }

    /// The input as the tape and the heads leave it, before the transport.
    #[inline]
    fn magnetize(&mut self, x: f64, drive: f64, weight: f64) -> f64 {
        let play = &mut self.play;
        let hot = self.emphasis.process(x);
        let (clean, added) = self.color.process(x, hot, |v| {
            let driven = v * drive;
            *play = play.clamp(driven - PLAY_RADIUS, driven + PLAY_RADIUS);
            let lagging = driven - weight * (driven - *play);
            SATURATION * (lagging / SATURATION).tanh() / drive - v
        });
        self.loss.process(self.bump.process(clean + self.deemphasis.process(added)))
    }
}

pub struct Tape {
    rate: f64,
    params: ParamBank<7>,
    ramps: Ramps<9>,
    tuning: Tuning<4>,
    tracks: [Track; 2],
    dry: Delay,
    transport_frames: usize,
    /// Position of each wavering in its cycle.
    phases: [f64; 2],
}

/// Drive gain, play weight, flutter, output gain, mix; then the filters' bump frequency, bump
/// gain, loss frequency and loss gain, the last two in decibels.
fn targets(params: &ParamBank<7>) -> [f64; 9] {
    let [bump_hz, loss_hz, loss_db] = SPEEDS.get(params.get(SPEED) as usize).copied().unwrap_or(SPEEDS[1]);
    let bias = params.get(BIAS);
    [
        db_to_gain_f64(params.get(DRIVE)),
        PLAY_WEIGHT * (1.0 - bias),
        params.get(FLUTTER),
        db_to_gain_f64(params.get(OUTPUT)),
        params.get(MIX),
        bump_hz,
        params.get(HEAD_BUMP),
        loss_hz,
        -loss_db * (0.5 + bias),
    ]
}

impl Tape {
    /// Made for `rate`, which has been checked.
    pub fn at(rate: f64) -> Self {
        Self::build(rate, ParamBank::new(&PARAMS))
    }

    fn build(rate: f64, params: ParamBank<7>) -> Self {
        // Two frames more than the longest wavering, for the interpolation.
        let transport_frames = (TRANSPORT_SECONDS * rate).ceil() as usize + 2;
        Self {
            rate,
            ramps: Ramps::new(rate, targets(&params)),
            tuning: Tuning::new(),
            tracks: [Track::new(rate, transport_frames), Track::new(rate, transport_frames)],
            dry: Delay::new(COLOR_LATENCY + transport_frames),
            transport_frames,
            phases: [0.0; 2],
            params,
        }
    }

    /// The transport's delay for this frame, and one step of its wavering.
    #[inline]
    fn transport_delay(&mut self, flutter: f64) -> f64 {
        let mut offset = 0.0;
        for (phase, (hz, change)) in self.phases.iter_mut().zip(WAVER) {
            // A sine delay of this amplitude changes the speed by at most `change`.
            let frames = change * self.rate / (std::f64::consts::TAU * hz);
            offset += frames * (std::f64::consts::TAU * *phase).sin();
            *phase = (*phase + hz / self.rate).fract();
        }
        self.transport_frames as f64 + flutter * offset
    }
}

impl Device for Tape {
    fn info(&self) -> &DeviceInfo {
        &TAPE
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let rate = check_sample_rate(sample_rate)?;
        *self = Self::build(rate, self.params.clone());
        Ok(())
    }

    fn reset(&mut self) {
        self.ramps = Ramps::new(self.rate, targets(&self.params));
        self.tuning = Tuning::new();
        self.tracks.iter_mut().for_each(Track::reset);
        self.dry.reset();
        self.phases = [0.0; 2];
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
        (COLOR_LATENCY + self.transport_frames) as u32
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let [drive, weight, flutter, output, mix, bump_hz, bump_db, loss_hz, loss_db] = self.ramps.next();
            if self.tuning.due([bump_hz, bump_db, loss_hz, loss_db]) {
                let bump = SvfCoefficients::bell(self.rate, bump_hz, BUMP_Q, bump_db);
                for track in &mut self.tracks {
                    track.bump.set(bump);
                    track.loss.set_high(self.rate, loss_hz, loss_db);
                }
            }
            let delay = self.transport_delay(flutter);
            let input = sanitized(*frame);
            let dry = self.dry.process(input);
            for (((out, track), x), dry) in frame.iter_mut().zip(&mut self.tracks).zip(input).zip(dry) {
                let taped = track.magnetize(x, drive, weight);
                let moved = f64::from(track.transport.read_hermite(delay));
                track.transport.push(sample(taped));
                *out = sample(dry + mix * (moved * output - dry));
            }
        }
    }
}
