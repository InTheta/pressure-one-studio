// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Decodes a sample from memory, as the desktop does (`core/crates/media/src/lib.rs`), and
//! draws its waveform overview.
use std::io::Cursor;
use suhina_engine::AudioData;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType, probe::Hint, well_known::FORMAT_ID_MP3};
use symphonia::core::io::{MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;

/// The longest sample the desktop decodes, in seconds.
const MAX_SECONDS: usize = 60 * 60 * 2;

/// The bytes a file needs once decoded are more than the device may use.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Memory,
    Unreadable,
}

fn unreadable<E>(_: E) -> Failure {
    Failure::Unreadable
}

fn probe<'s>(stream: MediaSourceStream<'s>, hint: &Hint) -> Result<Box<dyn FormatReader + 's>, Failure> {
    symphonia::default::get_probe()
        .probe(hint, stream, FormatOptions::default(), MetadataOptions::default())
        .map_err(unreadable)
}

/// An MP3 without a length tag is opened as a stream that cannot seek, so its end is not cut at
/// an estimate. The desktop reads it the same way.
fn open(bytes: Vec<u8>, hint: &Hint) -> Result<Box<dyn FormatReader>, Failure> {
    let format = probe(MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default()), hint)?;
    if format.format_info().format != FORMAT_ID_MP3 {
        return Ok(format);
    }
    let mut stream = format.into_inner();
    std::io::Seek::seek(&mut stream, std::io::SeekFrom::Start(0)).map_err(unreadable)?;
    probe(MediaSourceStream::new(Box::new(ReadOnlySource::new(stream)), Default::default()), hint)
}

/// The whole file as interleaved floats, taking at most `limit` bytes.
pub fn decode(bytes: Vec<u8>, extension: &str, limit: usize) -> Result<AudioData, Failure> {
    let encoded = bytes.len();
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let mut format = open(bytes, &hint)?;
    let track = format.default_track(TrackType::Audio).ok_or(Failure::Unreadable)?;
    let (id, announced) = (track.id, track.num_frames);
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or(Failure::Unreadable)?.clone();
    let sample_rate = params.sample_rate.filter(|r| (1000..=384_000).contains(r)).ok_or(Failure::Unreadable)?;
    let channels = params.channels.as_ref().map(|c| c.count()).filter(|c| (1..=32).contains(c));
    let channels = channels.ok_or(Failure::Unreadable)?;
    let longest = MAX_SECONDS.saturating_mul(sample_rate as usize).saturating_mul(channels);
    let most = longest.min(limit / size_of::<f32>());
    let announced = announced.and_then(|f| usize::try_from(f).ok()).map(|f| f.saturating_mul(channels));
    if announced.is_some_and(|n| n > most) {
        return Err(Failure::Memory);
    }
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(unreadable)?;
    let mut samples: Vec<f32> = Vec::new();
    // One allocation of the right size. A header cannot ask for more than its file could hold
    // uncompressed at one byte a sample; compressed audio grows from there.
    let expected = announced.unwrap_or(0).min(encoded.saturating_mul(if extension == "wav" { 1 } else { 12 }));
    samples.try_reserve_exact(expected).map_err(|_| Failure::Memory)?;
    let mut part: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) | Err(Error::ResetRequired) => break,
            Err(_) => return Err(Failure::Unreadable),
        };
        if packet.track_id != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                if decoded.num_planes() != channels {
                    return Err(Failure::Unreadable);
                }
                if samples.len().saturating_add(decoded.samples_interleaved()) > most {
                    return Err(Failure::Memory);
                }
                part.clear();
                decoded.copy_to_vec_interleaved(&mut part);
                samples.try_reserve(part.len()).map_err(|_| Failure::Memory)?;
                samples.extend_from_slice(&part);
            }
            // A damaged packet is skipped, as players do.
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(_) => return Err(Failure::Unreadable),
        }
    }
    if samples.is_empty() {
        return Err(Failure::Unreadable);
    }
    let channels = u16::try_from(channels).map_err(unreadable)?;
    Ok(AudioData { sample_rate, channels, samples })
}

/// Frames in one column of the overview.
pub const COLUMN: usize = 128;
// The desktop's frequency colors: the low, middle and high inks, how much each band counts, and
// where the bands split.
const INKS: [[f32; 3]; 3] = [[109., 42., 38.], [26., 77., 57.], [38., 63., 112.]];
const WEIGHTS: [f32; 3] = [1.0, 1.96, 4.84];

/// Four bytes for each [`COLUMN`] frames: the square root of the peak from 0 to 255, then the
/// red, green and blue of its frequency color.
pub fn overview(audio: &AudioData) -> Vec<u8> {
    let channels = usize::from(audio.channels.max(1));
    let coefficient = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / audio.sample_rate as f32).exp();
    let (slow, fast) = (coefficient(250.0), coefficient(2500.0));
    let (mut low, mut low2, mut mid, mut mid2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut out = Vec::with_capacity((audio.frames() / COLUMN + 1) * 4);
    for column in audio.samples.chunks(COLUMN * channels) {
        let mut peak = 0.0f32;
        let mut bands = [0.0f32; 3];
        for frame in column.chunks(channels) {
            // The bands come from both sides together, which is half the work of one each.
            let (left, right) = (frame.first().copied().unwrap_or(0.0), frame.get(1).copied());
            let right = right.unwrap_or(left);
            peak = peak.max(left.abs()).max(right.abs());
            let sample = (left + right) * 0.5;
            low += slow * (sample - low);
            low2 += slow * (low - low2);
            let rest = sample - low2;
            mid += fast * (rest - mid);
            mid2 += fast * (mid - mid2);
            for (band, value) in bands.iter_mut().zip([low2, mid2, rest - mid2]) {
                *band += value * value;
            }
        }
        for state in [&mut low, &mut low2, &mut mid, &mut mid2] {
            // A sample that is not a number must not blank the rest of the overview.
            if !state.is_finite() {
                *state = 0.0;
            }
        }
        for (band, weight) in bands.iter_mut().zip(WEIGHTS) {
            *band *= weight;
        }
        let all: f32 = bands.iter().sum();
        out.push((peak.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8);
        for color in 0..3 {
            let mixed: f32 = bands.iter().zip(INKS).map(|(share, ink)| share * ink[color]).sum();
            out.push(if all > 0.0 && all.is_finite() { (mixed / all) as u8 } else { INKS[0][color] as u8 });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let size = samples.len() as u32 * 2;
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend((36 + size).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(channels.to_le_bytes());
        out.extend(rate.to_le_bytes());
        out.extend((rate * u32::from(channels) * 2).to_le_bytes());
        out.extend((channels * 2).to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend(size.to_le_bytes());
        samples.iter().for_each(|s| out.extend(s.to_le_bytes()));
        out
    }

    #[test]
    fn a_wav_decodes_and_a_small_budget_refuses_it() {
        let bytes = wav(48_000, 2, &[16384; 960]);
        let audio = decode(bytes.clone(), "wav", 1 << 20);
        assert!(audio.as_ref().is_ok_and(|a| a.frames() == 480 && a.samples.iter().all(|s| *s == 0.5)));
        assert_eq!(decode(bytes, "wav", 100).err(), Some(Failure::Memory));
        assert_eq!(decode(vec![0; 200], "wav", 1 << 20).err(), Some(Failure::Unreadable));
    }

    #[test]
    fn the_overview_has_a_peak_and_a_color_for_each_column() {
        let audio = AudioData { sample_rate: 48_000, channels: 1, samples: vec![0.25; COLUMN + 1] };
        let columns = overview(&audio);
        assert_eq!(columns.len(), 8);
        assert_eq!((columns[0], columns[4]), (128, 128));
    }
}
