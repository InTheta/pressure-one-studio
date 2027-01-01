// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Send only pages named by the desktop's manifest. Never use remote strings as paths.
use super::*;

const MAX: usize = 4 * 1024 * 1024;

fn file(dir: &Path, name: &str) -> ResultOf<Vec<u8>> {
    let path = dir.join(name);
    if path.is_symlink() {
        return Err("missing");
    }
    limited_file(&path, MAX)
}

pub(super) fn upload(v: &V, auth: &str, base: &str) -> ResultOf<V> {
    let id = copy_id(&v["id"]).ok_or("missing")?;
    let archive = v["sha256"].as_str().ok_or("digest")?;
    let dir = Path::new(v["directory"].as_str().ok_or("missing")?);
    let active = Path::new(v["transferRoot"].as_str().ok_or("missing")?).join("active");
    if !dir.is_absolute() || dir.is_symlink() || !active.is_file() {
        return Err("cancelled");
    }
    let bytes = file(dir, "playable.v1.json")?;
    let manifest: V = serde_json::from_slice(&bytes).map_err(|_| "digest")?;
    if manifest["archiveSha256"] != archive || manifest["version"] != 1 || manifest["rate"] != 48000 {
        return Err("digest");
    }
    let mut files = HashMap::new();
    let mut index = 0;
    for placement in manifest["placements"].as_array().ok_or("digest")? {
        for page in placement["pages"].as_array().ok_or("digest")? {
            let hash = page["sha256"]
                .as_str()
                .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                .ok_or("digest")?;
            files.insert(hash, (index, page["bytes"].as_u64().ok_or("digest")?));
            index += 1;
            if index > 16384 {
                return Err("digest");
            }
        }
    }
    if files.is_empty() {
        return Err("digest");
    }
    let client = http();
    let url = format!("{base}/projects/{id}/playable/v1");
    let sha = digest(&bytes);
    let send = |route: &str, mime: &str, body: &[u8]| {
        let endpoint = format!("{url}/{route}");
        for attempt in 0..=4 {
            if !active.is_file() {
                return Err("cancelled");
            }
            let request = if mime == "audio/flac" { client.put(&endpoint) } else { client.post(&endpoint) };
            let mut response = request
                .header("Authorization", auth)
                .header("X-Project-Sha256", archive)
                .header("X-Playable-Sha256", &sha)
                .header("Content-Type", mime)
                .config()
                .http_status_as_error(false)
                .build()
                .send(body)
                .map_err(|_| "offline")?;
            match response.status().as_u16() {
                401 => return Err("expired"),
                404 => return Err("missing"),
                409 => {
                    let reason: V = response.body_mut().with_config().limit(4096).read_json().map_err(|_| "offline")?;
                    return Err(match reason["error"].as_str() {
                        Some("quota") => "quota",
                        Some("conflict") => "conflict",
                        _ => "offline",
                    });
                }
                429 | 503 if attempt < 4 => {
                    let delay = response
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok())
                        .filter(|v| *v <= 120)
                        .ok_or("limit")?;
                    drop(response);
                    for _ in 0..delay * 10 {
                        if !active.is_file() {
                            return Err("cancelled");
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
                429 | 503 => return Err("limit"),
                _ => return Ok(response),
            }
        }
        Err("limit")
    };
    let mut response = send("prepare", "application/json", &bytes)?;
    if response.status().as_u16() != 200 {
        return Err("offline");
    }
    let missing: V = response.body_mut().with_config().limit(2 * 1024 * 1024).read_json().map_err(|_| "digest")?;
    for item in missing["missing"].as_array().ok_or("digest")? {
        if !active.is_file() {
            return Err("cancelled");
        }
        let hash = item.as_str().ok_or("digest")?;
        let (n, len) = files.remove(hash).ok_or("digest")?;
        let data = file(dir, &format!("{n}.flac"))?;
        if data.len() as u64 != len || !data.starts_with(b"fLaC") || digest(&data) != hash {
            return Err("digest");
        }
        let receipt = send(&format!("pages/{hash}"), "audio/flac", &data)?;
        if receipt.status().as_u16() != 204 {
            return Err("offline");
        }
    }
    if !active.is_file() {
        return Err("cancelled");
    }
    let done = send("commit", "application/octet-stream", &[])?;
    if done.status().as_u16() != 204 {
        return Err("offline");
    }
    Ok(json!({"state":"playable_saved"}))
}
