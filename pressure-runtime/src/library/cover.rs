// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional browser artwork for a take. Only the provider response supplies URLs.
use super::*;

const LIMIT: u64 = 2 * 1024 * 1024;

pub(super) fn cache(dir: &Path, song: &V, timeout: Duration) {
    // Missing artwork must never block a song or replace the user's own cover.
    let _ = save(dir, song, |url| {
        let response = http_with_timeout(timeout).get(url).call()?;
        if response.status().as_u16() != 200 {
            return Err("No cover".into());
        }
        let mut bytes = Vec::new();
        response.into_body().into_reader().take(LIMIT + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    });
}

fn save(dir: &Path, song: &V, get: impl FnOnce(&str) -> R<Vec<u8>>) -> R<()> {
    if ["jpg", "jpeg", "png", "webp"].iter().any(|ext| dir.join(format!("cover.{ext}")).exists()) {
        return Ok(());
    }
    let url = ["cover_image_url", "cover_image_large_url"]
        .into_iter()
        .filter_map(|key| song[key].as_str())
        .find(|s| {
            ["https://cdn1.suno.ai/image_", "https://cdn1.suno.com/image_"].iter().any(|prefix| {
                s.strip_prefix(prefix).is_some_and(|tail| {
                    let name = tail.split('?').next().unwrap_or_default();
                    name.split_once('.').is_some_and(|(id, ext)| {
                        Uuid::parse_str(id).is_ok() && matches!(ext, "jpeg" | "jpg" | "png" | "webp")
                    })
                })
            })
        })
        .ok_or("No trusted artwork")?;
    let bytes = get(url)?;
    if bytes.len() as u64 > LIMIT || bytes.len() < 16 {
        return Err("Bad cover size".into());
    }
    let ext = if bytes.starts_with(&[255, 216, 255]) && bytes.ends_with(&[255, 217]) {
        "jpg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        return Err("Bad cover".into());
    };
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&bytes)?;
    tmp.persist_noclobber(dir.join(format!("cover.{ext}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_is_bounded_and_never_replaces_user_art() {
        let dir = tempfile::tempdir().unwrap();
        let song = json!({"cover_image_url":format!("https://cdn1.suno.ai/image_{}.jpeg",Uuid::new_v4())});
        for invalid in [vec![0; 50], vec![0; LIMIT as usize + 1]] {
            assert!(save(dir.path(), &song, |_| Ok(invalid)).is_err());
        }
        assert!(
            save(dir.path(), &json!({"cover_image_url":"https://cdn1.suno.ai.example.org/image_a.jpeg"}), |_| panic!())
                .is_err()
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        let bytes = b"\x89PNG\r\n\x1a\n0123456789";
        save(dir.path(), &song, |_| Ok(bytes.to_vec())).unwrap();
        save(dir.path(), &song, |_| panic!("already cached")).unwrap();
        assert_eq!(fs::read(dir.path().join("cover.png")).unwrap(), bytes);
    }
}
