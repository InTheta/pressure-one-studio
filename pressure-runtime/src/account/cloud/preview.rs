// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
const MAX: usize = 32 * 1024 * 1024;

// Render exactly the bytes acknowledged by the service, even if the original
// changes during upload. The requesting UI owns and removes this scratch folder.
pub(super) fn saved(v: &V, id: &str, data: &mut fs::File, len: usize, hash: &str) -> V {
    let snapshot =
        v["previewRoot"].as_str().map(Path::new).filter(|p| p.is_absolute() && p.is_dir() && !p.is_symlink()).and_then(
            |root| {
                data.rewind().ok()?;
                restore(root, data, len, "Preview").ok()
            },
        );
    json!({"state":"cloud_saved","id":id,"bytes":len,"sha256":hash,"snapshot":snapshot})
}

pub(super) fn run(v: &V, auth: &str, base: &str, root: &Path) -> ResultOf<V> {
    let id = copy_id(&v["id"]).ok_or("missing")?;
    let url = format!("{base}/projects/{id}/mix");
    let client = http();
    if v["action"] == "cloud_listen" {
        let mut res = client.get(url).header("Authorization", auth).call().map_err(|_| "missing")?;
        let data = res.body_mut().with_config().limit(MAX as u64).read_to_vec().map_err(|_| "digest")?;
        if v["mix"]["bytes"] != data.len() || v["mix"]["sha256"] != digest(&data) {
            return Err("digest");
        }
        mixes::mp3_frames(&data, 10000)?;
        let folder = root.join("Cloud mixes");
        fs::create_dir_all(&folder).map_err(|_| "storage")?;
        let mut file =
            tempfile::Builder::new().prefix("Preview-").suffix(".mp3").tempfile_in(folder).map_err(|_| "storage")?;
        file.write_all(&data).map_err(|_| "storage")?;
        let (_, path) = file.keep().map_err(|_| "storage")?;
        return Ok(json!({"state":"cloud_audio","path":path}));
    }
    let project =
        v["sha256"].as_str().filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).ok_or("digest")?;
    let path = Path::new(v["path"].as_str().ok_or("missing")?);
    if !path.is_absolute() || path.is_symlink() || audio_ext(path)? != "mp3" {
        return Err("unsupported_media");
    }
    let data = limited_file(path, MAX)?;
    let (mp3, seconds) = mixes::mp3_frames(&data, 10000)?;
    let hash = digest(mp3);
    let mut res = client
        .put(url)
        .header("Authorization", auth)
        .header("Content-Type", "audio/mpeg")
        .header("X-Mix-Sha256", &hash)
        .header("X-Project-Sha256", project)
        .header("X-Mix-Seconds", seconds.to_string())
        .send(mp3)
        .map_err(|_| "preview_missing")?;
    if res.status().as_u16() != 200 {
        return Err("preview_missing");
    }
    let reply: V = res.body_mut().with_config().limit(8192).read_json().map_err(|_| "digest")?;
    let mix = &reply["mix"];
    if mix["sha256"] != hash || mix["bytes"] != mp3.len() || mix["seconds"].as_f64() != Some(seconds as f64) {
        return Err("digest");
    }
    Ok(json!({"state":"cloud_preview_saved"}))
}
