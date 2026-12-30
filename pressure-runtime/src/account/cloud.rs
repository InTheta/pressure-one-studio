// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Native cloud copies use a distinct format from the mobile mix editor.
use super::*;
pub(super) mod mixes;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
const BASE: &str = "https://mobile.pressureone.app/v1/desktop";
const LIMIT: usize = 256 * 1024 * 1024;
const CHUNK: usize = 16 * 1024 * 1024;
const MAGIC: &[u8] = b"P1COPY1\n";
type ResultOf<T> = Result<T, &'static str>;

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn limited_file(path: &Path, max: usize) -> ResultOf<Vec<u8>> {
    let mut data = Vec::new();
    let file = fs::File::open(path).map_err(|_| "missing")?;
    let meta = file.metadata().map_err(|_| "missing")?;
    if !meta.is_file() {
        return Err("missing");
    }
    if meta.len() > max as u64 {
        return Err("too_large");
    }
    file.take(max as u64 + 1).read_to_end(&mut data).map_err(|_| "missing")?;
    if data.len() as u64 != meta.len() {
        return Err("invalid_project");
    }
    Ok(data)
}

// Walk the saved document, never the contents of an arbitrary project directory.
// Opaque device state passes through. Only the native sample reference is rewritten.
fn references(doc: &mut V, resolve: &mut impl FnMut(&str) -> ResultOf<String>) -> ResultOf<()> {
    match doc {
        V::Object(obj) => {
            if obj.get("type").and_then(V::as_str) == Some("faust") {
                return Err("unsupported_media");
            }
            if let Some(source) = obj.get("file").and_then(V::as_str) {
                let path = if source.is_empty() { String::new() } else { resolve(source)? };
                obj.insert("file".into(), json!(path));
                obj.remove("absolute_file");
                obj.remove("absoluteFile");
            }
            let key = match obj.get("key").and_then(V::as_str) {
                Some("reversedFrom") => Some(("data", true)),
                Some("sample_reference") => Some(("data", false)),
                _ if obj.get("state").and_then(V::as_str).is_some_and(|s| s.starts_with("c3VoaW5hLXNhbXBs")) => {
                    Some(("state", false))
                }
                _ => None,
            };
            if let Some((field, reverse)) = key {
                let raw =
                    STANDARD.decode(obj[field].as_str().ok_or("invalid_project")?).map_err(|_| "invalid_project")?;
                let updated = if reverse {
                    let mut value: V = serde_json::from_slice(&raw).map_err(|_| "invalid_project")?;
                    let source = value["file"].as_str().ok_or("invalid_project")?;
                    value["file"] = json!(resolve(source)?);
                    value.as_object_mut().ok_or("invalid_project")?.remove("absoluteFile");
                    serde_json::to_vec(&value).map_err(|_| "invalid_project")?
                } else {
                    let text = std::str::from_utf8(&raw).map_err(|_| "unsupported_media")?;
                    let name = text
                        .strip_prefix("suhina-sample-v1\n")
                        .ok_or("unsupported_media")?
                        .split('\0')
                        .next()
                        .ok_or("invalid_project")?;
                    format!("suhina-sample-v1\n{}", resolve(name)?).into_bytes()
                };
                obj.insert(field.into(), json!(STANDARD.encode(updated)));
            }
            for value in obj.values_mut() {
                references(value, resolve)?
            }
        }
        V::Array(list) => {
            for item in list {
                references(item, resolve)?
            }
        }
        _ => {}
    }
    Ok(())
}
fn document(raw: &[u8]) -> ResultOf<V> {
    let doc: V = serde_json::from_slice(raw).map_err(|_| "invalid_project")?;
    if doc["format"] != "suhina" || !doc["version"].is_u64() || !doc["project"]["contents"].is_array() {
        return Err("invalid_project");
    }
    Ok(doc)
}

fn audio_ext(file: &Path) -> ResultOf<&'static str> {
    match file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "mp3" => Ok("mp3"),
        "wav" => Ok("wav"),
        "flac" => Ok("flac"),
        _ => Err("unsupported_media"),
    }
}

fn pack(project: &Path) -> ResultOf<Vec<u8>> {
    if !project.is_absolute()
        || project.is_symlink()
        || !project.extension().is_some_and(|e| e.eq_ignore_ascii_case("suhina") || e.eq_ignore_ascii_case("p1proj"))
    {
        return Err("invalid_project");
    }
    let base = project.parent().ok_or("missing")?.canonicalize().map_err(|_| "missing")?;
    let mut doc = document(&limited_file(project, LIMIT)?)?;
    let mut seen = HashMap::<PathBuf, String>::new();
    let mut audio = Vec::new();
    references(&mut doc, &mut |name| {
        let file = Path::new(name);
        if file.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
            || name.contains(':')
        {
            return Err("external_media");
        }
        let file = base.join(file).canonicalize().map_err(|_| "missing")?;
        if !file.starts_with(&base) {
            return Err("external_media");
        }
        if let Some(saved) = seen.get(&file) {
            return Ok(saved.clone());
        }
        let ext = audio_ext(&file)?;
        let data = limited_file(&file, LIMIT - audio.len())?;
        if !valid_audio(ext, &data) {
            return Err("unsupported_media");
        }
        if audio.len() + data.len() + 5 > LIMIT || seen.len() >= 2048 {
            return Err("too_large");
        }
        let rel = format!("Audio/{}.{}", seen.len(), ext);
        audio.push(match ext {
            "wav" => 1,
            "mp3" => 2,
            "flac" => 3,
            _ => return Err("unsupported_media"),
        });
        audio.extend_from_slice(&(data.len() as u32).to_le_bytes());
        audio.extend_from_slice(&data);
        seen.insert(file, rel.clone());
        Ok(rel)
    })?;
    let raw = serde_json::to_vec(&doc).map_err(|_| "invalid_project")?;
    if MAGIC.len() + 4 + raw.len() + audio.len() > LIMIT {
        return Err("too_large");
    }
    let mut archive = MAGIC.to_vec();
    archive.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    archive.extend_from_slice(&raw);
    archive.extend(audio);
    Ok(archive)
}
fn valid_audio(ext: &str, data: &[u8]) -> bool {
    data.len() > 44
        && match ext {
            "wav" => data.starts_with(b"RIFF") && &data[8..12] == b"WAVE",
            "mp3" => {
                // Some sample libraries pad the start with zeros. Inspect the first
                // non-padding header, but keep every original byte for restoration.
                let offset = data.iter().take(4097).position(|&b| b != 0).unwrap_or(data.len());
                let head = &data[offset..];
                head.starts_with(b"ID3") || (head.len() >= 4 && head[0] == 255 && head[1] & 0xe0 == 0xe0)
            }
            "flac" => data.starts_with(b"fLaC") && data[4] & 0x7f == 0 && data[5..8] == [0, 0, 34],
            _ => false,
        }
}
fn block<'a>(bytes: &mut &'a [u8]) -> ResultOf<&'a [u8]> {
    let (size, rest) = bytes.split_at_checked(4).ok_or("invalid_project")?;
    let size = u32::from_le_bytes(size.try_into().map_err(|_| "invalid_project")?) as usize;
    let (payload, next) = rest.split_at_checked(size).ok_or("invalid_project")?;
    *bytes = next;
    Ok(payload)
}

// The label comes from another machine. Never interpret it as a path.
fn restored_name(label: &str) -> String {
    let name = label.trim();
    let base = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device = matches!(base.as_str(), "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix).is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        });
    if base.is_empty()
        || device
        || name.len() > 200
        || name.ends_with('.')
        || name.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
    {
        return "Restored.p1proj".into();
    }
    format!("{name}.p1proj")
}

#[cfg(test)]
fn unpack(root: &Path, archive: &[u8]) -> ResultOf<PathBuf> {
    unpack_named(root, archive, "")
}

fn unpack_named(root: &Path, archive: &[u8], name: &str) -> ResultOf<PathBuf> {
    if archive.len() > LIMIT {
        return Err("too_large");
    }
    let mut rest = archive.strip_prefix(MAGIC).ok_or("invalid_project")?;
    let mut doc = document(block(&mut rest)?)?;
    let mut files = HashMap::new();
    while let Some((&kind, next)) = rest.split_first() {
        if files.len() >= 2048 {
            return Err("invalid_project");
        }
        let ext = match kind {
            1 => "wav",
            2 => "mp3",
            3 => "flac",
            _ => return Err("invalid_project"),
        };
        rest = next;
        let data = block(&mut rest)?;
        if !valid_audio(ext, data) {
            return Err("invalid_project");
        }
        files.insert(format!("Audio/{}.{}", files.len(), ext), data);
    }
    references(&mut doc, &mut |name| files.contains_key(name).then(|| name.to_owned()).ok_or("invalid_project"))?;
    fs::create_dir_all(root).map_err(|_| "storage")?;
    let folder = tempfile::Builder::new().prefix("Cloud-").tempdir_in(root).map_err(|_| "storage")?;
    fs::create_dir(folder.path().join("Audio")).map_err(|_| "storage")?;
    for (file, data) in files {
        fs::write(folder.path().join(file), data).map_err(|_| "storage")?;
    }
    let path = folder.path().join(restored_name(name));
    fs::write(&path, serde_json::to_vec(&doc).map_err(|_| "invalid_project")?).map_err(|_| "storage")?;
    let _ = folder.keep();
    Ok(path)
}

/// Explicit local file operations only. Never exposed through the provider or MCP dispatcher.
pub(crate) fn transfer(args: &[String]) -> R<()> {
    use std::io::Write;
    let [action, source, destination] = args else {
        return Err("Use copy-pack PROJECT NEW.p1copy or copy-restore ARCHIVE SHA256".into());
    };
    let source = Path::new(source).canonicalize()?;
    let result = match action.as_str() {
        "copy-pack" => {
            let out = Path::new(destination);
            if !out.extension().is_some_and(|s| s.eq_ignore_ascii_case("p1copy")) {
                return Err("Choose a new .p1copy file".into());
            }
            let bytes = pack(&source)?;
            let mut tmp = tempfile::NamedTempFile::new_in(
                out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")),
            )?;
            tmp.write_all(&bytes)?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(out)?;
            json!({"bytes":bytes.len(),"sha256":digest(&bytes)})
        }
        "copy-restore" => {
            let bytes = limited_file(&source, LIMIT)?;
            if digest(&bytes) != *destination {
                return Err("Archive checksum mismatch".into());
            }
            let name = source.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let path = unpack_named(&home()?.join("Cloud copies"), &bytes, name)?;
            json!({"path":path,"bytes":bytes.len(),"sha256":destination})
        }
        _ => return Err("Unknown transfer command".into()),
    };
    println!("{result}");
    Ok(())
}

/// Local, explicit unpack only. Never load a session or resolve a plug-in here.
pub(super) fn import_copy(v: &V, root: &Path) -> ResultOf<V> {
    let source = Path::new(v["path"].as_str().ok_or("invalid_project")?);
    if v["trusted"] != true || !source.extension().is_some_and(|s| s.eq_ignore_ascii_case("p1copy")) {
        return Err("invalid_project");
    }
    let bytes = limited_file(source, LIMIT)?;
    let name = source.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let path = unpack_named(&root.join("Cloud copies"), &bytes, name)?;
    Ok(json!({"state":"copy_imported","path":path}))
}

fn run(v: &V, token: &str) -> ResultOf<V> {
    run_at(v, token, BASE, &home().map_err(|_| "storage")?)
}

fn copy_id(value: &V) -> Option<&str> {
    value.as_str().filter(|id| id.len() == 24 && id.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')))
}

fn saved_id<'a>(receipt: &'a V, expected: Option<&str>, bytes: usize, hash: &str) -> ResultOf<&'a str> {
    let project = &receipt["project"];
    let id = copy_id(&project["id"]).ok_or("digest")?;
    if project["bytes"] != bytes
        || project["sha256"] != hash
        || expected.is_some_and(|reserved| reserved != id || receipt["received"] != bytes)
    {
        return Err("digest");
    }
    Ok(id)
}

fn cloud_list(projects: V) -> ResultOf<V> {
    if !projects["projects"].is_array() {
        return Err("offline");
    }
    let mut result = json!({"state":"cloud_list","projects":projects["projects"]});
    if let Some(quota) = projects.get("quota") {
        result["quota"] = quota.clone();
    }
    Ok(result)
}

/// Keep provider details out of the UI. Admission errors apply only to uploads.
fn upload_reply(res: &mut ureq::http::Response<ureq::Body>) -> ResultOf<V> {
    let status = res.status().as_u16();
    let body: V = res.body_mut().with_config().limit(4096).read_json().unwrap_or_default();
    match status {
        200..=299 if body.is_object() => Ok(body),
        401 => Err("expired"),
        404 => Err("missing"),
        413 => Err("file_too_large"),
        422 => Err("digest"),
        429 => Err("upload_rate_limit"),
        409 => Err(match body["error"].as_str() {
            Some("copy_count_limit") => "copy_count_limit",
            Some("storage_limit") => "storage_limit",
            Some("file_too_large") => "file_too_large",
            Some("upload_rate_limit") => "upload_rate_limit",
            Some("quota") => "quota",
            _ => "upload_conflict",
        }),
        _ => Err("offline"),
    }
}

fn run_at(v: &V, token: &str, base: &str, root: &Path) -> ResultOf<V> {
    let auth = format!("Bearer {token}");
    let client = http();
    let failed = |e: ureq::Error| {
        #[cfg(test)]
        if base.starts_with("http://127.0.0.1:") {
            eprintln!("loopback error: {e}");
        }
        match e {
            ureq::Error::StatusCode(401) => "expired",
            ureq::Error::StatusCode(404) => "missing",
            ureq::Error::StatusCode(413) => "too_large",
            ureq::Error::StatusCode(409) => "quota",
            ureq::Error::StatusCode(422) => "digest",
            _ => "offline",
        }
    };
    match v["action"].as_str() {
        Some("mix_list" | "mix_save" | "mix_download") => mixes::run(v, token, base, &root.join("Cloud mixes")),
        Some("cloud_list") => {
            let mut res =
                client.get(format!("{base}/projects")).header("Authorization", auth).call().map_err(failed)?;
            let projects: V = res.body_mut().with_config().limit(256 * 1024).read_json().map_err(failed)?;
            cloud_list(projects)
        }
        Some("cloud_delete") => {
            let id = copy_id(&v["id"]).ok_or("missing")?;
            if v["confirmed"] != true || token.is_empty() {
                return Err("forbidden");
            }
            let mut res = client.delete(format!("{base}/projects/{id}")).header("Authorization", auth).call().map_err(
                |error| match error {
                    ureq::Error::StatusCode(401) => "expired",
                    ureq::Error::StatusCode(403) => "forbidden",
                    ureq::Error::StatusCode(404) => "missing",
                    ureq::Error::StatusCode(429) => "limit",
                    _ => "delete_unknown",
                },
            )?;
            if res.status().as_u16() != 200 {
                return Err("delete_unknown");
            }
            let receipt: V =
                res.body_mut().with_config().limit(256 * 1024).read_json().map_err(|_| "delete_unknown")?;
            if receipt["deleted"] != id
                || !receipt["quota"].is_object()
                || !receipt["projects"]
                    .as_array()
                    .is_some_and(|rows| rows.iter().all(|p| copy_id(&p["id"]).is_some_and(|other| other != id)))
            {
                return Err("delete_unknown");
            }
            let mut reply = cloud_list(receipt)?;
            reply["state"] = json!("cloud_deleted");
            Ok(reply)
        }
        Some("cloud_save") => {
            let path = Path::new(v["path"].as_str().ok_or("missing")?);
            let name = path.file_stem().and_then(|s| s.to_str()).ok_or("invalid_project")?;
            let data = pack(path)?;
            let hash = digest(&data);
            if data.len() > CHUNK {
                let mut reservation = client
                    .post(format!("{base}/uploads"))
                    .header("Authorization", &auth)
                    .header("Content-Type", "application/json")
                    .config()
                    .http_status_as_error(false)
                    .build()
                    .send(json!({"name":name,"bytes":data.len(),"sha256":hash}).to_string().as_bytes())
                    .map_err(failed)?;
                let receipt: V = upload_reply(&mut reservation)?;
                let id = copy_id(&receipt["id"]).ok_or("offline")?;
                let mut sent = 0;
                for (index, chunk) in data.chunks(CHUNK).enumerate() {
                    let mut res = client
                        .put(format!("{base}/uploads/{id}/{index}"))
                        .header("Authorization", &auth)
                        .header("Content-Type", "application/octet-stream")
                        .config()
                        .http_status_as_error(false)
                        .build()
                        .send(chunk)
                        .map_err(failed)?;
                    let ack: V = upload_reply(&mut res)?;
                    sent += chunk.len();
                    if sent == data.len() {
                        saved_id(&ack, Some(id), sent, &hash)?;
                        return Ok(json!({"state":"cloud_saved","id":id,"bytes":sent,"sha256":hash}));
                    }
                    if ack["received"] != sent {
                        return Err("digest");
                    }
                }
                return Err("offline");
            }
            let mut res = client
                .post(format!("{base}/save"))
                .header("Authorization", auth)
                .header("Content-Type", "application/octet-stream")
                .header("X-Project-Name", STANDARD.encode(name))
                .header("X-Project-Sha256", &hash)
                .config()
                .http_status_as_error(false)
                .build()
                .send(data.as_slice())
                .map_err(failed)?;
            let result: V = upload_reply(&mut res)?;
            if res.status().as_u16() != 201 {
                return Err("digest");
            }
            let id = saved_id(&result, None, data.len(), &hash)?;
            Ok(json!({"state":"cloud_saved","id":id}))
        }
        Some("cloud_restore") => {
            let id = v["id"]
                .as_str()
                .filter(|s| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or("missing")?;
            let mut res =
                client.get(format!("{base}/projects/{id}")).header("Authorization", auth).call().map_err(failed)?;
            let expected =
                res.headers().get("x-project-sha256").and_then(|h| h.to_str().ok()).ok_or("digest")?.to_string();
            let bytes = res.body_mut().with_config().limit(LIMIT as u64).read_to_vec().map_err(failed)?;
            if digest(&bytes) != expected
                || v.get("sha256").is_some_and(|h| h != &expected)
                || v.get("bytes").is_some_and(|n| n != &json!(bytes.len()))
            {
                return Err("digest");
            }
            let path = unpack_named(&root.join("Cloud copies"), &bytes, v["name"].as_str().unwrap_or_default())?;
            Ok(json!({"state":"cloud_restored","path":path,"bytes":bytes.len(),"sha256":expected}))
        }
        _ => Err("invalid_project"),
    }
}
pub(super) fn dispatch(v: &V, token: &str) -> V {
    run(v, token).unwrap_or_else(|error| json!({"error":error}))
}

/// A script from the hosted service, which is not in this repository. The ignored end-to-end
/// tests run it from the checkout that PRESSURE_ACCOUNTS_DIR names.
#[cfg(test)]
fn service_fixture(name: &str) -> String {
    let dir = std::env::var("PRESSURE_ACCOUNTS_DIR").expect("set PRESSURE_ACCOUNTS_DIR to the accounts folder");
    Path::new(&dir).join(name).to_string_lossy().into_owned()
}

#[cfg(test)]
#[path = "cloud_tests.rs"]
mod tests;
