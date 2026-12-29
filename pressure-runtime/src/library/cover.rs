// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional browser artwork for a take. Only the provider response supplies URLs.
use super::*;

const LIMIT: u64 = 2 * 1024 * 1024;

// The library exposes public artwork only. Never forward signed file URLs or query strings.
pub(super) fn public_url(url: &str) -> Option<&str> {
    let path = url.strip_prefix("https://cdn1.suno.ai/").or_else(|| url.strip_prefix("https://cdn1.suno.com/"))?;
    let (stem, ext) = path.strip_prefix("visual/").unwrap_or(path).split_once('.')?;
    (!stem.is_empty()
        && stem.len() <= 180
        && stem.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && matches!(ext, "jpg" | "jpeg" | "png" | "webp"))
    .then_some(url)
}

pub(super) fn artwork(song: &V) -> Option<&str> {
    ["cover_image_url", "cover_image_large_url"].into_iter().find_map(|k| song[k].as_str().and_then(public_url))
}

fn bytes(url: &str, timeout: Duration) -> R<Vec<u8>> {
    let response = http_with_timeout(timeout).get(url).call()?;
    if response.status().as_u16() != 200 {
        return Err("No cover".into());
    }
    let mut bytes = Vec::new();
    response.into_body().into_reader().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT || bytes.len() < 16 {
        return Err("Bad cover size".into());
    }
    Ok(bytes)
}

pub(super) fn thumbnail(v: &V) -> R<V> {
    let url = v["url"].as_str().and_then(public_url).ok_or("No trusted artwork")?;
    Ok(json!({"ok":true,"image":STANDARD.encode(bytes(url, Duration::from_secs(3))?)}))
}

pub(super) fn cache(dir: &Path, song: &V, timeout: Duration) {
    let _ = save(dir, song, |url| bytes(url, timeout));
}

fn save(dir: &Path, song: &V, get: impl FnOnce(&str) -> R<Vec<u8>>) -> R<()> {
    if ["jpg", "jpeg", "png", "webp"].iter().any(|ext| dir.join(format!("cover.{ext}")).exists()) {
        return Ok(());
    }
    let url = artwork(song).ok_or("No trusted artwork")?;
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
