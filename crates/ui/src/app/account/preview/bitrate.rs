// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Choose from the encoder's stereo CBR rates accepted by the cloud reader.
//! Below 112 kbps the bundled encoder resamples 48 kHz input to 32 kHz or
//! lower. Both the worker and service require MPEG-1 at 44.1 or 48 kHz.
use super::*;
use suhina_media::write::{
    AudioFileSpec, AudioFormat, Mp3Rate, WriteMode, read_float_wav, write_audio_file_with_progress,
};

const LIMIT: u64 = 32 * 1024 * 1024;
const RATES: [u32; 6] = [256, 224, 192, 160, 128, 112];

// Only skip rates whose payload alone would already overflow. The actual
// encoder, including the LAME header and final padding, decides close calls.
fn candidates(frames: u64) -> impl Iterator<Item = u32> {
    RATES.into_iter().filter(move |&rate| frames.saturating_mul(u64::from(rate)) <= LIMIT * 384)
}

pub(super) fn encode(
    wav: &Path,
    out: &Path,
    progress: &ExportProgress,
    tx: &Sender<Value>,
) -> Result<(), &'static str> {
    let size = wav.metadata().map_err(|_| "render")?.len();
    if candidates(size.saturating_sub(4096) / 8).next().is_none() {
        return Err("long");
    }
    let mut samples = Vec::new();
    samples.try_reserve_exact((size / 4) as usize).map_err(|_| "render")?;
    let rate = read_float_wav(wav, &mut |block| {
        samples.extend_from_slice(block);
        !progress.cancelled()
    })
    .map_err(|_| "render")?;
    if progress.cancelled() {
        return Err("cancelled");
    }
    if rate != 48000 {
        return Err("render");
    }
    for rate in candidates((samples.len() / 2) as u64) {
        let mut spec = AudioFileSpec::float_wav(48000);
        spec.format = AudioFormat::Mp3;
        spec.mp3_rate = Mp3Rate::Cbr(rate);
        let mut reported = 0.;
        let mut report = |fraction: f32| {
            if fraction - reported >= 0.02 {
                let _ = tx.send(json!({"previewStage":"encode","fraction":fraction}));
                reported = fraction;
            }
        };
        write_audio_file_with_progress(
            out,
            &samples,
            &spec,
            WriteMode::Export { overwrite: false },
            &mut report,
            &|| progress.cancelled(),
        )
        .map_err(|_| if progress.cancelled() { "cancelled" } else { "render" })?;
        if out.metadata().map_err(|_| "render")?.len() <= LIMIT {
            return Ok(());
        }
        std::fs::remove_file(out).map_err(|_| "render")?;
    }
    Err("long")
}

#[test]
fn whole_second_boundaries_include_encoder_padding() {
    for (i, (rate, seconds)) in RATES.into_iter().zip([1048u64, 1198, 1398, 1677, 2097, 2396]).enumerate() {
        assert_eq!(candidates(seconds * 48000).next(), Some(rate));
        assert_eq!(candidates((seconds + 1) * 48000).next(), RATES.get(i + 1).copied());
    }
}
