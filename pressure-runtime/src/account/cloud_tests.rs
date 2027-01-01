// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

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
#[ignore = "requires PRESSURE_ACCOUNTS_DIR, Node and MONGOD"]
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
        .args([&service_fixture("archive-fixture.mjs"), "rust-fixture"])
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
    let restored =
        call(json!({"action":"cloud_restore","id":p["id"],"name":p["name"],"sha256":p["sha256"],"bytes":p["bytes"]}))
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
    assert_eq!(doc["project"]["channels"][0]["devices"][0]["state"], STANDARD.encode(b"suhina-sample-v1\nAudio/0.wav"));
    assert_eq!(fs::read(a.parent().unwrap().join("Audio/0.wav")).unwrap(), audio);
    assert_eq!(fs::read_to_string(source).unwrap(), project.to_string());
    assert!(unpack(dir.path(), &bytes[..bytes.len() - 1]).is_err());
}

#[test]
fn external_files_and_untrusted_archive_paths_are_never_followed() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Song.suhina");
    let doc = json!({"format":"suhina","version":17,"project":{"contents":[{"file":"../elsewhere.wav"}]}}).to_string();
    fs::write(&source, &doc).unwrap();
    assert_eq!(pack(&source), Err("external_media"));
    let mut malicious = MAGIC.to_vec();
    malicious.extend_from_slice(&(doc.len() as u32).to_le_bytes());
    malicious.extend_from_slice(doc.as_bytes());
    assert_eq!(unpack(dir.path(), &malicious), Err("invalid_project"));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn explicit_import_is_local_fresh_and_non_destructive() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Song.p1proj");
    let original = json!({"format":"suhina","version":34,"project":{"contents":[]}}).to_string();
    fs::write(&source, &original).unwrap();
    let archive = dir.path().join("Song.P1COPY");
    let bytes = pack(&source).unwrap();
    fs::write(&archive, &bytes).unwrap();
    let mut request = json!({"path":archive});
    assert_eq!(import_copy(&request, dir.path()), Err("invalid_project"));
    assert!(!dir.path().join("Cloud copies").exists());
    request["trusted"] = json!(true);
    let restored = || import_copy(&request, dir.path()).unwrap()["path"].as_str().unwrap().to_owned();
    let first = restored();
    let second = restored();
    assert_ne!(first, second);
    assert_eq!(fs::read_to_string(first).unwrap(), original);
    assert_eq!(fs::read_to_string(source).unwrap(), original);
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    fs::write(archive, b"bad").unwrap();
    assert_eq!(import_copy(&request, dir.path()), Err("invalid_project"));
}

#[test]
fn deletion_needs_an_exact_authenticated_receipt() {
    use std::io::{BufRead, BufReader, Write};
    let dir = tempfile::tempdir().unwrap();
    let id = "1234567890abcdef12345678";
    let mut request = json!({"action":"cloud_delete","id":id});
    let run = |req: &V, token: &str, base: &str| run_at(req, token, base, dir.path());
    assert_eq!(run(&request, "test", ""), Err("forbidden"));
    request["confirmed"] = json!(true);
    assert_eq!(run(&request, "", ""), Err("forbidden"));
    assert_eq!(run(&json!({"action":"cloud_delete","id":"../other","confirmed":true}), "test", ""), Err("missing"));
    for (status, deleted, expected) in [
        (200, id, None),
        (200, "other", Some("delete_unknown")),
        (404, id, Some("missing")),
        (401, id, Some("expired")),
        (503, id, Some("delete_unknown")),
    ] {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut lines = BufReader::new(&stream).lines().map(Result::unwrap);
            assert_eq!(lines.next().unwrap(), format!("DELETE /projects/{id} HTTP/1.1"));
            assert!(
                lines
                    .take_while(|line| !line.is_empty())
                    .any(|line| line.eq_ignore_ascii_case("Authorization: Bearer test"))
            );
            let body = json!({"deleted":deleted,"projects":[],"quota":{"usedBytes":0}}).to_string();
            write!(stream,"HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        });
        let result = run(&request, "test", &url);
        thread.join().unwrap();
        if let Some(error) = expected {
            assert_eq!(result, Err(error));
        } else {
            assert_eq!(result.unwrap(), json!({"state":"cloud_deleted","projects":[],"quota":{"usedBytes":0}}));
        }
    }
}

#[test]
fn upload_admission_only_reports_known_codes() {
    for code in ["copy_count_limit", "storage_limit", "file_too_large", "upload_rate_limit", "private"] {
        let body = json!({"error":code}).to_string();
        let mut reply = ureq::http::Response::builder().status(409).body(ureq::Body::builder().data(body)).unwrap();
        assert_eq!(upload_reply(&mut reply), Err(if code == "private" { "upload_conflict" } else { code }));
    }
}

#[path = "cloud/loopback.rs"]
mod loopback;
