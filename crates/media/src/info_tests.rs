// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn kinds_come_from_extensions_without_regard_to_case() {
    assert_eq!(kind_of(Path::new("a/Kick.WAV")), Some(FileKind::Sample));
    assert_eq!(kind_of(Path::new("x.aiff")), Some(FileKind::Sample));
    assert_eq!(kind_of(Path::new("groove.MID")), Some(FileKind::Midi));
    assert_eq!(kind_of(Path::new("bank.syx")), Some(FileKind::Preset));
    assert_eq!(kind_of(Path::new("Bass.fm-synth.preset.suhina")), Some(FileKind::Preset));
    assert_eq!(kind_of(Path::new("song.suhina")), Some(FileKind::Project));
    assert_eq!(kind_of(Path::new("old song.SUHINA")), Some(FileKind::Project));
    assert_eq!(kind_of(Path::new("set.als")), Some(FileKind::Project));
    assert_eq!(kind_of(Path::new("set.FLP")), Some(FileKind::Project));
    assert_eq!(kind_of(Path::new("effects/gain.SD")), Some(FileKind::Effect));
    assert_eq!(kind_of(Path::new("Bass.fxp")), Some(FileKind::PluginPreset));
    assert_eq!(kind_of(Path::new("Bank.FXB")), Some(FileKind::PluginPreset));
    assert_eq!(kind_of(Path::new("Lead.vstpreset")), Some(FileKind::PluginPreset));
    assert_eq!(kind_of(Path::new("Lead.SerumPreset")), Some(FileKind::PluginPreset));
    assert_eq!(kind_of(Path::new("readme.txt")), None);
    assert_eq!(kind_of(Path::new("noextension")), None);
    for kind in [
        FileKind::Sample,
        FileKind::Midi,
        FileKind::Preset,
        FileKind::Project,
        FileKind::Effect,
        FileKind::PluginPreset,
    ] {
        assert_eq!(FileKind::parse(kind.name()), Some(kind));
    }
}

#[test]
fn tempo_is_read_next_to_bpm_in_a_name() {
    assert_eq!(tempo_from_name("kick_128bpm"), Some(128.0));
    assert_eq!(tempo_from_name("BPM 90 loop"), Some(90.0));
    assert_eq!(tempo_from_name("Loop 120 BPM Am"), Some(120.0));
    assert_eq!(tempo_from_name("break-87.5bpm"), Some(87.5));
    assert_eq!(tempo_from_name("bpm"), None);
    assert_eq!(tempo_from_name("120 loop"), None);
    assert_eq!(tempo_from_name("9999bpm"), None);
    assert_eq!(tempo_from_name("bpm bpm 100bpm"), Some(100.0));
}

#[test]
fn keys_are_read_from_words_but_not_lone_letters() {
    assert_eq!(key_from_name("Bass Am 120bpm").as_deref(), Some("Am"));
    assert_eq!(key_from_name("pad_C#m_long").as_deref(), Some("C#m"));
    assert_eq!(key_from_name("lead-Fmin").as_deref(), Some("Fm"));
    assert_eq!(key_from_name("Ebmaj7 chord").as_deref(), None);
    assert_eq!(key_from_name("chord Ebmaj").as_deref(), Some("Eb"));
    assert_eq!(key_from_name("stab G#").as_deref(), Some("G#"));
    assert_eq!(key_from_name("Bb minor arp").as_deref(), Some("Bbm"));
    assert_eq!(key_from_name("C major scale").as_deref(), Some("C"));
    assert_eq!(key_from_name("Snare A"), None);
    assert_eq!(key_from_name("Drums"), None);
    assert_eq!(key_from_name(""), None);
}

#[test]
fn tags_give_tempo_and_key() {
    use symphonia::core::meta::RawTag;
    let tags = vec![
        Tag::new(RawTag::new("TEMPO", RawValue::String(std::sync::Arc::new("126".into())))),
        Tag::new(RawTag::new("INITIALKEY", RawValue::String(std::sync::Arc::new("F# minor".into())))),
    ];
    assert_eq!(tempo_and_key_from_tags(&tags), (Some(126.0), Some("F#m".into())));
    let silly = vec![Tag::new(RawTag::new("BPM", RawValue::Float(f64::NAN)))];
    assert_eq!(tempo_and_key_from_tags(&silly), (None, None));
}

#[test]
fn explicit_metadata_skips_prompts_and_invalid_first_values() {
    use symphonia::core::meta::RawTag;
    let tag = |key: &str, value: &str| Tag::new(RawTag::new(key, RawValue::String(std::sync::Arc::new(value.into()))));
    let mut tags =
        vec![tag("comment", "124 BPM F#m"), tag("lyrics", "124 BPM"), tag("TBPM", "0"), tag("TKEY", "dub in C#m")];
    assert_eq!(tempo_and_key_from_tags(&tags), (None, None));
    tags.extend([tag("TXXX:BPM", "127.5 bpm"), tag("initial key", "d♭ minor")]);
    assert_eq!(tempo_and_key_from_tags(&tags), (Some(127.5), Some("Dbm".into())));
    assert_eq!(normalize_key("AM").as_deref(), Some("A"));
}

fn wav_with_chunks(dir: &Path, name: &str, extra: &[u8]) -> std::path::PathBuf {
    let mut data = Vec::new();
    data.extend_from_slice(b"fmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes()); // PCM
    data.extend_from_slice(&1u16.to_le_bytes()); // mono
    data.extend_from_slice(&8000u32.to_le_bytes());
    data.extend_from_slice(&16000u32.to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&16u16.to_le_bytes());
    data.extend_from_slice(extra);
    data.extend_from_slice(b"data");
    data.extend_from_slice(&16000u32.to_le_bytes());
    data.extend(std::iter::repeat_n(0u8, 16000));
    let mut file = b"RIFF".to_vec();
    file.extend_from_slice(&(u32::try_from(data.len() + 4).unwrap_or(0)).to_le_bytes());
    file.extend_from_slice(b"WAVE");
    file.extend_from_slice(&data);
    let path = dir.join(name);
    std::fs::write(&path, file).unwrap();
    path
}

fn acid(flags: u32, root: u16, tempo: f32) -> Vec<u8> {
    let mut chunk = b"acid".to_vec();
    chunk.extend_from_slice(&24u32.to_le_bytes());
    chunk.extend_from_slice(&flags.to_le_bytes());
    chunk.extend_from_slice(&root.to_le_bytes());
    chunk.extend_from_slice(&[0u8; 14]);
    chunk.extend_from_slice(&tempo.to_le_bytes());
    chunk
}

#[test]
fn a_wav_files_acid_chunk_gives_tempo_and_root() {
    let dir = std::env::temp_dir().join(format!("suhina-info-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = wav_with_chunks(&dir, "loop.wav", &acid(2, 57, 97.0));
    let info = sample_info(&path).unwrap();
    assert_eq!(info.tempo, Some(Tempo { bpm: 97.0, source: TempoSource::Metadata }));
    assert_eq!(info.key.as_deref(), Some("A"));
    assert_eq!((info.sample_rate, info.channels), (Some(8000), Some(1)));
    assert!((info.duration_seconds.unwrap_or(0.0) - 1.0).abs() < 1e-6);

    // A one-shot has no tempo; the name is used instead.
    let path = wav_with_chunks(&dir, "hit 140bpm.wav", &acid(1, 60, 97.0));
    assert_eq!(sample_info(&path).unwrap().tempo, Some(Tempo { bpm: 140.0, source: TempoSource::Name }));

    // A chunk claiming to be huge ends the search instead of reading past the file.
    let mut bogus = b"junk".to_vec();
    bogus.extend_from_slice(&u32::MAX.to_le_bytes());
    let path = wav_with_chunks(&dir, "bogus.wav", &bogus);
    assert_eq!(read_acid(&path).unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_is_not_audio_is_an_error() {
    let dir = std::env::temp_dir().join(format!("suhina-info-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("noise.wav");
    std::fs::write(&path, b"RIFF\x04\x00\x00\x00WAVE").unwrap();
    assert!(sample_info(&path).is_err());
    assert!(sample_info(&dir.join("missing.wav")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
