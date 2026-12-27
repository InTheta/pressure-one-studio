// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_dsp::{Biquad, Coefficients};

pub(super) struct Effects {
    filters: [Biquad; 2],
    line: Vec<[f64; 2]>,
    write: usize,
    valid: usize,
    tap: usize,
    gain: f64,
    drive: f64,
    echo: f64,
    feedback: f64,
    width: f64,
    phase: f64,
    inc: f64,
}
impl Effects {
    pub fn new(rate: f64) -> Self {
        Self {
            filters: std::array::from_fn(|_| Biquad::new(Coefficients::IDENTITY)),
            line: vec![[0.; 2]; rate as usize],
            write: 0,
            valid: 0,
            tap: 1,
            gain: 1.,
            drive: 0.,
            echo: 0.,
            feedback: 0.,
            width: 0.,
            phase: 0.,
            inc: 0.,
        }
    }
    pub fn reset(&mut self) {
        self.write = 0;
        self.valid = 0;
        self.phase = 0.;
        for filter in &mut self.filters {
            filter.reset();
        }
    }
    pub fn configure(&mut self, p: &ParamBank<COUNT>, rate: f64, bpm: f64, tone: f64, pressure: f64) {
        let get = |key: Key| p.get(key as usize);
        let hz = (get(Cutoff) * ((tone - 0.5) * 4.).exp2()).min(0.45 * rate);
        let q = 0.5 + get(Resonance).powi(2) * 10.;
        let c = match get(Filter) as u8 {
            1 => Coefficients::lowpass(rate, hz, q),
            2 => Coefficients::bandpass(rate, hz, q),
            3 => Coefficients::highpass(rate, hz, q),
            _ => Coefficients::IDENTITY,
        };
        for f in &mut self.filters {
            f.set(c);
        }
        self.gain = 10f64.powf(get(Gain) / 20.);
        self.drive = get(Drive).max(pressure);
        self.echo = get(Echo);
        self.feedback = get(Feedback) * 0.92;
        self.width = get(Width);
        self.inc = bpm / (60. * rate);
        self.tap = ((0.75 / self.inc).round() as usize).clamp(1, self.line.len());
    }
    pub fn process(&mut self, frame: [f64; 2]) -> [f32; 2] {
        let len = self.line.len();
        let delay = if self.valid >= self.tap { self.line[(self.write + len - self.tap) % len] } else { [0.; 2] };
        let pan = self.width * (1. - 4. * (self.phase - 0.5).abs());
        self.phase = (self.phase + self.inc).fract();
        let out = std::array::from_fn(|i| {
            let mut x = self.filters[i].process(frame[i]);
            if !x.is_finite() {
                self.filters[i].reset();
                x = 0.;
            }
            if self.drive > 0. {
                x += self.drive * ((x * (1. + 8. * self.drive)).tanh() - x);
            }
            x *= if i == 0 { 1. - pan.max(0.) } else { 1. + pan.min(0.) };
            self.line[self.write][i] = (x + delay[1 - i] * self.feedback).clamp(-8., 8.);
            ((x + delay[i] * self.echo) * self.gain).clamp(-16., 16.) as f32
        });
        self.write = (self.write + 1) % len;
        self.valid = (self.valid + 1).min(len);
        out
    }
}
