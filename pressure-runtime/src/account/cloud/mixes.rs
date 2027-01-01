// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! A web mix is separate from a native project backup. Send only reviewed audio frames.
use super::*;

const BUDGET: usize = 10 * 1024 * 1024;
const INVALID: &str = "mix_invalid";

// Same MPEG-1 Layer III subset and frame budget as the web studio.
// Strip ID3 tags (title, artwork, comments) locally, before hashing or transmitting.
fn frames(bytes: &[u8]) -> ResultOf<(&[u8], usize)> {
    mp3_frames(bytes, 360)
}
pub(super) fn mp3_frames(mut bytes: &[u8], max_seconds: usize) -> ResultOf<(&[u8], usize)> {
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
        if samples > max_seconds * hz {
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

// Each file starts at zero in the browser. Bind the reviewed hash to
// frame boundaries too. Never send names, local paths or embedded ID3 tags.
fn payload(v: &V) -> ResultOf<(Vec<u8>, usize, &'static str)> {
    let mut paths = v["path"]
        .as_str()
        .ok_or(INVALID)?
        .lines()
        .map(|s| s.trim().trim_matches('"'))
        .filter(|s| !s.is_empty())
        .peekable();
    let first = paths.next().ok_or(INVALID)?;
    if paths.peek().is_none() {
        let (data, seconds) = audio(Path::new(first))?;
        return Ok((data, seconds, "audio/mpeg"));
    }
    let mut body = Vec::new();
    let mut total = 0;
    for (index, path) in std::iter::once(first).chain(paths).enumerate() {
        if index >= 8 {
            return Err("mix_limit");
        }
        let (data, seconds) = audio(Path::new(path))?;
        total += seconds;
        if total > 360 || body.len() + 4 + data.len() > BUDGET {
            return Err("mix_limit");
        }
        body.extend_from_slice(&u32::try_from(data.len()).map_err(|_| INVALID)?.to_le_bytes());
        body.extend_from_slice(&data);
    }
    Ok((body, total, "application/vnd.pressure.mp3-stems"))
}

pub(crate) fn preview(v: &V) -> V {
    let result = payload(v);
    match result {
        Ok((bytes, seconds, _)) => {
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

fn failed(e: ureq::Error) -> &'static str {
    match e {
        ureq::Error::StatusCode(401) => "expired",
        ureq::Error::StatusCode(404) => "mix_missing",
        ureq::Error::StatusCode(413) => "mix_limit",
        ureq::Error::StatusCode(409) => "mix_quota",
        ureq::Error::StatusCode(422) => "digest",
        ureq::Error::StatusCode(400) => INVALID,
        _ => "mix_offline",
    }
}

/// One source of a saved revision, checked against the length and digest the server sent.
fn source(client: &ureq::Agent, url: &str, auth: &str) -> ResultOf<(Vec<u8>, &'static str)> {
    let mut res = client.get(url).header("Authorization", auth).call().map_err(failed)?;
    let header = |name: &str| res.headers().get(name).and_then(|h| h.to_str().ok());
    let ext = match header("content-type") {
        Some("audio/mpeg") => "mp3",
        Some("audio/wav") => "wav",
        Some("audio/flac") => "flac",
        _ => return Err(INVALID),
    };
    let expected = header("x-project-sha256").ok_or("digest")?.to_string();
    let size = header("content-length").and_then(|h| h.parse::<usize>().ok()).ok_or("digest")?;
    if res.status().as_u16() != 200 || size > BUDGET {
        return Err("digest");
    }
    let bytes = res.body_mut().with_config().limit(BUDGET as u64).read_to_vec().map_err(failed)?;
    if bytes.len() != size || !valid_audio(ext, &bytes) || digest(&bytes) != expected {
        return Err("digest");
    }
    Ok((bytes, ext))
}

/// Every source of one saved revision in a new folder of its own, with the arrangement the editor
/// rebuilds from them. An import that fails part way leaves nothing behind.
fn arrange(client: &ureq::Agent, url: &str, auth: &str, root: &Path) -> ResultOf<V> {
    let mut res = client.get(url).header("Authorization", auth).call().map_err(|e| match e {
        ureq::Error::StatusCode(422) => "mix_unsupported",
        e => failed(e),
    })?;
    let mut mix: V = res.body_mut().with_config().limit(256 * 1024).read_json().map_err(failed)?;
    // Without this list nothing could tell the user what is left out.
    if res.status().as_u16() != 200 || !mix["unsupported"].is_array() {
        return Err("mix_offline");
    }
    let tracks = mix["tracks"].as_array_mut().filter(|t| (1..=8).contains(&t.len())).ok_or("mix_unsupported")?;
    fs::create_dir_all(root).map_err(|_| "storage")?;
    let folder = tempfile::Builder::new().prefix("Web mix-").tempdir_in(root).map_err(|_| "storage")?;
    fs::create_dir(folder.path().join("Audio")).map_err(|_| "storage")?;
    let mut total = 0;
    for (index, track) in tracks.iter_mut().enumerate() {
        let (bytes, ext) = source(client, &format!("{url}/{index}"), auth)?;
        total += bytes.len();
        if total > BUDGET {
            return Err("mix_limit");
        }
        // Names from the web never become paths.
        let file = format!("Audio/Track {}.{ext}", index + 1);
        fs::write(folder.path().join(&file), bytes).map_err(|_| "storage")?;
        track.as_object_mut().ok_or("mix_unsupported")?.insert("file".into(), json!(file));
    }
    Ok(json!({"state":"mix_arranged","folder":folder.keep(),"mix":mix}))
}
pub(super) fn run(v: &V, token: &str, base: &str, root: &Path) -> ResultOf<V> {
    let url = format!("{base}/mixes");
    let auth = format!("Bearer {token}");
    let client = http();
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
            let (data, _, content_type) = payload(v)?;
            let hash = digest(&data);
            if v["hash"] != hash {
                return Err("mix_changed");
            }
            let mut res = client
                .post(url)
                .header("Authorization", auth)
                .header("Content-Type", content_type)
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
            let revision = Uuid::parse_str(v["revision"].as_str().ok_or(INVALID)?).map_err(|_| INVALID)?;
            let url = format!("{url}/{slot}/{revision}");
            if v["arrange"] == true {
                return arrange(&client, &url, &auth, root);
            }
            let (bytes, ext) = source(&client, &format!("{url}/{}", index("track")?), &auth)?;
            Ok(json!({"state":"mix_downloaded","path":save(root,&bytes,&digest(&bytes),ext)?}))
        }
        _ => Err(INVALID),
    }
}

#[cfg(test)]
mod tests;
