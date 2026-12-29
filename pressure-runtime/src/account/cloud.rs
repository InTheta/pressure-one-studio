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
                    .send(json!({"name":name,"bytes":data.len(),"sha256":hash}).to_string().as_bytes())
                    .map_err(failed)?;
                let receipt: V = reservation.body_mut().with_config().limit(4096).read_json().map_err(failed)?;
                let id = copy_id(&receipt["id"]).ok_or("offline")?;
                let mut sent = 0;
                for (index, chunk) in data.chunks(CHUNK).enumerate() {
                    let mut res = client
                        .put(format!("{base}/uploads/{id}/{index}"))
                        .header("Authorization", &auth)
                        .header("Content-Type", "application/octet-stream")
                        .send(chunk)
                        .map_err(failed)?;
                    let ack: V = res.body_mut().with_config().limit(4096).read_json().map_err(failed)?;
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
                .send(data.as_slice())
                .map_err(failed)?;
            let result: V = res.body_mut().with_config().limit(4096).read_json().map_err(failed)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list_preserves_optional_quota_and_legacy_shape() {
        let legacy = json!({"state":"cloud_list","projects":[]});
        assert_eq!(cloud_list(json!({"projects":[]})), Ok(legacy.clone()));
        let quota = json!({"usedBytes":42,"maxBytes":1024});
        let mut expected = legacy;
        expected["quota"] = quota.clone();
        assert_eq!(cloud_list(json!({"projects":[],"quota":quota,"extra":true})), Ok(expected));
        assert_eq!(cloud_list(json!({"quota":quota})), Err("offline"));
    }

    #[test]
    fn only_matching_receipts_confirm_a_save() {
        let id = "1234567890abcdef12345678";
        let hash = digest(b"test");
        let receipt = json!({"project":{"id":id,"bytes":4,"sha256":hash}});
        assert_eq!(saved_id(&receipt, None, 4, &hash), Ok(id));
        assert_eq!(saved_id(&receipt, Some(id), 4, &hash), Err("digest"));
        for bad in [V::Null, json!("bad"), json!("ABCDEF123456789012345678")] {
            let mut wrong = receipt.clone();
            wrong["project"]["id"] = bad;
            assert_eq!(saved_id(&wrong, None, 4, &hash), Err("digest"));
        }
        assert_eq!(saved_id(&receipt, None, 5, &hash), Err("digest"));
        assert_eq!(saved_id(&receipt, None, 4, &digest(b"else")), Err("digest"));
        let mut ack = receipt;
        ack["received"] = json!(3);
        assert_eq!(saved_id(&ack, Some(id), 4, &hash), Err("digest"));
        ack["received"] = json!(4);
        assert_eq!(saved_id(&ack, Some(id), 4, &hash), Ok(id));
        assert_eq!(saved_id(&ack, Some("000000000000000000000000"), 4, &hash), Err("digest"));
    }

    #[test]
    fn missing_or_wrong_media_never_creates_a_restore() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Song.suhina");
        let doc = json!({"format":"suhina","version":34,"project":{"contents":[{"file":"loop.wav"}]}});
        fs::write(&source, doc.to_string()).unwrap();
        assert_eq!(pack(&source), Err("missing"));
        let mut data = [0; 64];
        data[..3].copy_from_slice(b"ID3");
        fs::write(dir.path().join("loop.wav"), data).unwrap();
        assert_eq!(pack(&source), Err("unsupported_media"));
        data[..4].copy_from_slice(b"RIFF");
        data[8..12].copy_from_slice(b"WAVE");
        fs::write(dir.path().join("loop.wav"), data).unwrap();
        let mut archive = pack(&source).unwrap();
        let root = dir.path().join("output");
        let block_start = archive.len() - data.len() - 5;
        assert_eq!(unpack(&root, &archive[..block_start]), Err("invalid_project"));
        archive[block_start] = 2;
        archive[block_start + 5..block_start + 8].copy_from_slice(b"ID3");
        assert_eq!(unpack(&root, &archive), Err("invalid_project"));
        assert!(!root.exists());
    }

    #[test]
    #[ignore = "requires a private local project and new archive output path"]
    fn round_trip_local_fixture() {
        let path = PathBuf::from(std::env::var_os("PRESSURE_COPY_SOURCE").unwrap());
        let output = PathBuf::from(std::env::var_os("PRESSURE_COPY_OUTPUT").unwrap());
        let data = pack(&path).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let restored = unpack(tmp.path(), &data).unwrap();
        assert_eq!(digest(&pack(&restored).unwrap()), digest(&data));
        use std::io::Write;
        fs::File::create_new(output).unwrap().write_all(&data).unwrap();
        eprintln!("archive bytes={} sha256={}", data.len(), digest(&data));
    }

    #[test]
    #[ignore = "requires Node, MONGOD and installed accounts dependencies"]
    fn multi_request_native_archive_round_trip() {
        use std::io::{BufRead, BufReader};
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut audio = vec![0; 135 * 1024 * 1024];
        audio[..4].copy_from_slice(b"RIFF");
        audio[8..12].copy_from_slice(b"WAVE");
        for (i, chunk) in audio.chunks_mut(CHUNK).enumerate() {
            *chunk.last_mut().unwrap() = i as u8;
        }
        let hash = digest(&audio);
        fs::write(dir.join("stem.wav"), audio).unwrap();
        let path = dir.join("Private.p1proj");
        let doc = json!({"format":"suhina","version":34,"project":{"contents":[{"file":"stem.wav"}]}});
        fs::write(&path, doc.to_string()).unwrap();
        let mut server = Command::new("node")
            .args(["../accounts/archive-fixture.mjs", "rust-fixture"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let base = BufReader::new(server.stdout.take().unwrap()).lines().next().unwrap().unwrap();
        assert!(base.starts_with("http://127.0.0.1:"));
        let call = |v: V| run_at(&v, "alice", &base, dir);
        let saved = call(json!({"action":"cloud_save","path":path})).unwrap();
        let list = call(json!({"action":"cloud_list"})).unwrap();
        let p = &list["projects"][0];
        assert_eq!(p["sha256"], saved["sha256"]);
        assert_eq!(p["id"], saved["id"]);
        for (sha, bytes) in [(json!(digest(b"wrong")), p["bytes"].clone()), (p["sha256"].clone(), json!(1))] {
            assert_eq!(call(json!({"action":"cloud_restore","id":p["id"],"sha256":sha,"bytes":bytes})), Err("digest"));
            assert!(!dir.join("Cloud copies").exists());
        }
        let restored = call(
            json!({"action":"cloud_restore","id":p["id"],"name":p["name"],"sha256":p["sha256"],"bytes":p["bytes"]}),
        )
        .unwrap();
        assert!(Path::new(restored["path"].as_str().unwrap()).ends_with("Private.p1proj"));
        assert_eq!(digest(&pack(Path::new(restored["path"].as_str().unwrap())).unwrap()), saved["sha256"]);
        let output = Path::new(restored["path"].as_str().unwrap()).parent().unwrap();
        assert_eq!(hash, digest(&fs::read(output.join("Audio/0.wav")).unwrap()));
        drop(server.stdin.take());
        assert!(server.wait().unwrap().success());
    }

    #[test]
    fn restored_titles_are_portable_and_cannot_choose_a_directory() {
        assert_eq!(restored_name("Switch It - Club 1.2"), "Switch It - Club 1.2.p1proj");
        for unsafe_name in ["../Song", r"C:\Song", "con", "Lpt1.wav", "COM¹", "x:stream", ".hidden", ""] {
            assert_eq!(restored_name(unsafe_name), "Restored.p1proj");
        }
    }

    #[test]
    fn accepts_zero_padded_mp3_headers_but_bounds_padding() {
        let mut data = vec![0; 360];
        assert!(!valid_audio("mp3", &data));
        data.extend([0xff, 0xfb, 0x68, 0xc0]);
        data.extend([0; 356]);
        assert!(valid_audio("mp3", &data));
        let mut too_long = vec![0; 4097];
        too_long.extend_from_slice(&data[360..]);
        assert!(!valid_audio("mp3", &too_long));
    }

    #[test]
    fn linked_flac_keeps_its_bytes_and_extension() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Mix.suhina");
        let mut audio = vec![0; 96];
        audio[..8].copy_from_slice(b"fLaC\x80\x00\x00\x22");
        fs::write(dir.path().join("bass.flac"), &audio).unwrap();
        let project = json!({"format":"suhina","version":17,"project":{"contents":[{"lanes":[{"audio":{"file":"bass.flac"}}]}],"channels":[]}});
        fs::write(&source, project.to_string()).unwrap();
        let copy = unpack(dir.path(), &pack(&source).unwrap()).unwrap();
        assert_eq!(fs::read(copy.parent().unwrap().join("Audio/0.flac")).unwrap(), audio);
    }
    #[test]
    fn copies_reopen_with_relative_media_and_do_not_replace_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Song.suhina");
        let mut audio = vec![0; 96];
        audio[..4].copy_from_slice(b"RIFF");
        audio[8..12].copy_from_slice(b"WAVE");
        fs::write(dir.path().join("track.wav"), audio.clone()).unwrap();
        let sample = STANDARD.encode(b"suhina-sample-v1\ntrack.wav\0private");
        let project = json!({"format":"suhina","version":17,"project":{"contents":[{"lanes":[{"audio":{"file":"track.wav","absolute_file":"private"}}]}],"channels":[{"devices":[{"state":sample}]}]}});
        fs::write(&source, project.to_string()).unwrap();
        let bytes = pack(&source).unwrap();
        let native = dir.path().join("Song.p1proj");
        fs::copy(&source, &native).unwrap();
        assert_eq!(pack(&native).unwrap(), bytes);
        let a = unpack(dir.path(), &bytes).unwrap();
        assert_eq!(a.file_name().unwrap(), "Restored.p1proj");
        assert_eq!(pack(&a).unwrap(), bytes);
        let b = unpack(dir.path(), &bytes).unwrap();
        assert_ne!(a, b);
        let doc = document(&fs::read(&a).unwrap()).unwrap();
        let lane = &doc["project"]["contents"][0]["lanes"][0]["audio"];
        assert_eq!(lane["file"], "Audio/0.wav");
        assert!(lane.get("absolute_file").is_none());
        assert_eq!(
            doc["project"]["channels"][0]["devices"][0]["state"],
            STANDARD.encode(b"suhina-sample-v1\nAudio/0.wav")
        );
        assert_eq!(fs::read(a.parent().unwrap().join("Audio/0.wav")).unwrap(), audio);
        assert_eq!(fs::read_to_string(source).unwrap(), project.to_string());
        assert!(unpack(dir.path(), &bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn external_files_and_untrusted_archive_paths_are_never_followed() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Song.suhina");
        let doc =
            json!({"format":"suhina","version":17,"project":{"contents":[{"file":"../elsewhere.wav"}]}}).to_string();
        fs::write(&source, &doc).unwrap();
        assert_eq!(pack(&source), Err("external_media"));
        let mut malicious = MAGIC.to_vec();
        malicious.extend_from_slice(&(doc.len() as u32).to_le_bytes());
        malicious.extend_from_slice(doc.as_bytes());
        assert_eq!(unpack(dir.path(), &malicious), Err("invalid_project"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
