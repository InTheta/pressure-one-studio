// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Explicit music metadata only. Never scan style, title, lyrics or comments for musical facts.
use super::*;
use symphonia::core::{
    formats::{FormatOptions, probe::Hint},
    io::MediaSourceStream,
    meta::{MetadataOptions, RawValue, StandardTag},
};

fn key(value: &str) -> Option<&str> {
    let text = value.trim();
    let mut chars = text.chars();
    if text.len() > 16 || !matches!(chars.next()?, 'A'..='G' | 'a'..='g') {
        return None;
    }
    if matches!(chars.clone().next(), Some('#' | 'b' | '♯' | '♭')) {
        chars.next();
    }
    matches!(chars.as_str().trim_start().to_ascii_lowercase().as_str(), "" | "m" | "maj" | "major" | "min" | "minor")
        .then_some(text)
}

fn bpm(value: &str) -> Option<f64> {
    let value = value.trim();
    if value.len() > 16 || !value.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    value.parse().ok()
}

fn set_tempo(row: &mut V, value: Option<f64>) {
    if row["bpm"].is_null()
        && let Some(n) = value.filter(|n| (20.0..=400.0).contains(n))
    {
        row["bpm"] = json!(n);
    }
}

pub(super) fn from_provider(row: &mut V, source: &V) {
    for fields in [source, &source["metadata"]] {
        for field in ["bpm", "tempo"] {
            let v = &fields[field];
            set_tempo(row, v.as_f64().or_else(|| v.as_str().and_then(bpm)));
        }
        if row["musical_key"].is_null()
            && let Some(key) =
                ["musical_key", "key_signature", "key"].into_iter().find_map(|k| fields[k].as_str().and_then(key))
        {
            row["musical_key"] = json!(key);
        }
    }
}

/// Fill missing facts from an existing local download on the worker, never on the audio thread.
pub(super) fn from_file(row: &mut V, path: &Path) {
    if !row["bpm"].is_null() && !row["musical_key"].is_null() {
        return;
    }
    let Ok(file) = fs::File::open(path) else { return };
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        hint.with_extension(ext);
    }
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let Ok(mut format) =
        symphonia::default::get_probe().probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
    else {
        return;
    };
    let mut metadata = format.metadata();
    let Some(rev) = metadata.skip_to_latest() else { return };
    for tag in rev.media.tags.iter().chain(rev.per_track.iter().flat_map(|track| track.metadata.tags.iter())) {
        match &tag.std {
            Some(StandardTag::Bpm(n)) => set_tempo(row, Some(*n as f64)),
            Some(StandardTag::InitialKey(s)) if row["musical_key"].is_null() => row["musical_key"] = json!(key(s)),
            _ => {}
        }
        if let RawValue::String(text) = &tag.raw.value {
            match tag.raw.key.trim().to_ascii_uppercase().as_str() {
                "TBPM" | "BPM" | "TEMPO" | "TXXX:BPM" | "TXXX:TEMPO" => set_tempo(row, bpm(text)),
                "KEY" | "INITIALKEY" | "INITIAL KEY" | "INITIAL_KEY" | "KEY_SIGNATURE" | "MUSICAL_KEY" | "TKEY"
                | "TXXX:KEY" | "TXXX:INITIALKEY"
                    if row["musical_key"].is_null() =>
                {
                    row["musical_key"] = json!(key(text))
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_id3_tags_fill_only_missing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("prompt 99 BPM in A minor.mp3");
        let mut bytes = b"ID3\x03\0\0\0\0\0\x1cTBPM\0\0\0\x04\0\0\0".to_vec();
        bytes.extend_from_slice(b"127TKEY\0\0\0\x04\0\0\0F#m");
        let mut frame = vec![0u8; 384];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x94, 0x00]);
        for _ in 0..5 {
            bytes.extend_from_slice(&frame);
        }
        fs::write(&file, bytes).unwrap();
        let mut row = json!({});
        from_file(&mut row, &file);
        assert_eq!(row, json!({"bpm":127.0,"musical_key":"F#m"}));
        let mut existing = json!({"bpm":120});
        from_file(&mut existing, &file);
        assert_eq!(existing, json!({"bpm":120,"musical_key":"F#m"}));
    }

    #[test]
    fn prompt_text_and_malformed_values_never_become_music_facts() {
        let mut row = json!({});
        from_provider(
            &mut row,
            &json!({"style":"122 BPM C#m","bpm":"120 BPM","key":"dub in C#m","metadata":{"key":"warm","tempo":-1}}),
        );
        assert_eq!(row, json!({}));
        from_provider(
            &mut row,
            &json!({"bpm":0,"key":"bad","metadata":{"tempo":" 121.5 ","key_signature":" D♭ minor "}}),
        );
        assert_eq!(row, json!({"bpm":121.5,"musical_key":"D♭ minor"}));
        from_provider(&mut row, &json!({"bpm":88,"key":"C"}));
        assert_eq!(row, json!({"bpm":121.5,"musical_key":"D♭ minor"}));
    }
}
