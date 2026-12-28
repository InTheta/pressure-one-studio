// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! A web mix is separate from a native project backup. Send only reviewed audio frames.
use super::*;

const BUDGET: usize = 10 * 1024 * 1024;
const INVALID: &str = "mix_invalid";

// Same MPEG-1 Layer III subset and frame budget as site/mobile/wav.mjs.
// Strip ID3 tags (title, artwork, comments) locally, before hashing or transmitting.
fn frames(mut bytes: &[u8]) -> ResultOf<(&[u8], usize)> {
    if bytes.starts_with(b"ID3") {
        let header = bytes.get(..10).ok_or(INVALID)?;
        let mut size = 0;
        for &n in &header[6..10] {
            if n > 127 {
                return Err(INVALID);
            }
            size = size * 128 + usize::from(n);
        }
        let footer = if header[3] == 4 && header[5] & 16 != 0 { 10 } else { 0 };
        bytes = bytes.get(10 + size + footer..).ok_or(INVALID)?;
    }
    if bytes.len() >= 128 && bytes[bytes.len() - 128..].starts_with(b"TAG") {
        bytes = &bytes[..bytes.len() - 128];
    }
    let mut rest = bytes;
    let mut rate = 0;
    let mut samples = 0;
    while !rest.is_empty() {
        let h = rest.get(..4).ok_or(INVALID)?;
        let kbps = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0][usize::from(h[2] >> 4)];
        let hz = [44100, 48000, 0, 0][usize::from(h[2] >> 2 & 3)];
        if h[0] != 255 || h[1] & 254 != 250 || kbps == 0 || hz == 0 || (rate != 0 && rate != hz) {
            return Err(INVALID);
        }
        rate = hz;
        samples += 1152;
        if samples > 360 * hz {
            return Err("mix_limit");
        }
        rest = rest.get(144000 * kbps / hz + usize::from(h[2] >> 1 & 1)..).ok_or(INVALID)?;
    }
    if samples < 2304 {
        return Err(INVALID);
    }
    Ok((bytes, samples.div_ceil(rate)))
}

fn audio(path: &Path) -> ResultOf<(Vec<u8>, usize)> {
    if !path.is_absolute() || path.is_symlink() || audio_ext(path)? != "mp3" {
        return Err(INVALID);
    }
    let data = limited_file(path, BUDGET).map_err(|e| if e == "too_large" { "mix_limit" } else { INVALID })?;
    let (bare, seconds) = frames(&data)?;
    Ok((bare.to_owned(), seconds))
}

pub(crate) fn preview(v: &V) -> V {
    let result = v["path"].as_str().ok_or(INVALID).and_then(|s| audio(Path::new(s)));
    match result {
        Ok((bytes, seconds)) => {
            json!({"state":"mix_ready","seconds":seconds,"bytes":bytes.len(),"hash":digest(&bytes)})
        }
        Err(e) => json!({"error":e}),
    }
}

fn save(root: &Path, bytes: &[u8], expected: &str, ext: &str) -> ResultOf<PathBuf> {
    if bytes.len() > BUDGET || !valid_audio(ext, bytes) || digest(bytes) != expected {
        return Err("digest");
    }
    fs::create_dir_all(root).map_err(|_| "storage")?;
    let mut tmp = tempfile::Builder::new()
        .prefix("Web mix-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(root)
        .map_err(|_| "storage")?;
    tmp.write_all(bytes).map_err(|_| "storage")?;
    let (_, path) = tmp.keep().map_err(|_| "storage")?;
    Ok(path)
}

pub(super) fn run(v: &V, token: &str, base: &str, root: &Path) -> ResultOf<V> {
    let url = format!("{base}/mixes");
    let auth = format!("Bearer {token}");
    let client = http();
    let failed = |e: ureq::Error| match e {
        ureq::Error::StatusCode(401) => "expired",
        ureq::Error::StatusCode(404) => "mix_missing",
        ureq::Error::StatusCode(413) => "mix_limit",
        ureq::Error::StatusCode(409) => "mix_quota",
        ureq::Error::StatusCode(422) => "digest",
        ureq::Error::StatusCode(400) => INVALID,
        _ => "mix_offline",
    };
    match v["action"].as_str() {
        Some("mix_list") => {
            let mut res = client.get(url).header("Authorization", auth).call().map_err(failed)?;
            let rows: V = res.body_mut().with_config().limit(128 * 1024).read_json().map_err(failed)?;
            if res.status().as_u16() != 200 || !rows["mixes"].is_array() {
                return Err("mix_offline");
            }
            Ok(json!({"state":"mix_list","mixes":rows["mixes"]}))
        }
        Some("mix_save") => {
            let name = v["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| {
                    !s.is_empty()
                        && s.encode_utf16().count() <= 80
                        && !s.contains(['/', '\\'])
                        && !s.chars().any(char::is_control)
                })
                .ok_or(INVALID)?;
            let (data, _) = audio(Path::new(v["path"].as_str().ok_or(INVALID)?))?;
            let hash = digest(&data);
            if v["hash"] != hash {
                return Err("mix_changed");
            }
            let mut res = client
                .post(url)
                .header("Authorization", auth)
                .header("Content-Type", "audio/mpeg")
                .header("X-Project-Name", STANDARD.encode(name))
                .header("X-Project-Sha256", &hash)
                .send(data.as_slice())
                .map_err(failed)?;
            let result: V = res.body_mut().with_config().limit(4096).read_json().map_err(failed)?;
            if res.status().as_u16() != 201 || result["sha256"] != hash {
                return Err("digest");
            }
            Ok(json!({"state":"mix_saved"}))
        }
        Some("mix_download") => {
            let index = |key: &str| v[key].as_u64().filter(|n| *n < 8).ok_or(INVALID);
            let slot = index("slot")?;
            let track = index("track")?;
            let revision = Uuid::parse_str(v["revision"].as_str().ok_or(INVALID)?).map_err(|_| INVALID)?;
            let mut res = client
                .get(format!("{url}/{slot}/{revision}/{track}"))
                .header("Authorization", auth)
                .call()
                .map_err(failed)?;
            let ext = match res.headers().get("content-type").and_then(|h| h.to_str().ok()) {
                Some("audio/mpeg") => "mp3",
                Some("audio/wav") => "wav",
                Some("audio/flac") => "flac",
                _ => return Err(INVALID),
            };
            let expected =
                res.headers().get("x-project-sha256").and_then(|h| h.to_str().ok()).ok_or("digest")?.to_string();
            let size = res
                .headers()
                .get("content-length")
                .and_then(|h| h.to_str().ok()?.parse::<usize>().ok())
                .ok_or("digest")?;
            if res.status().as_u16() != 200 || size > BUDGET {
                return Err("digest");
            }
            let bytes = res.body_mut().with_config().limit(BUDGET as u64).read_to_vec().map_err(failed)?;
            if bytes.len() != size {
                return Err("digest");
            }
            Ok(json!({"state":"mix_downloaded","path":save(root,&bytes,&expected,ext)?}))
        }
        _ => Err(INVALID),
    }
}

#[cfg(test)]
mod tests;
