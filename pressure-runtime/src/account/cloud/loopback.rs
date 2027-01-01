// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};

const ID: &str = "0123456789abcdef01234567";
fn request(server: &TcpListener) -> (BufReader<TcpStream>, String, u64) {
    let mut conn = BufReader::new(server.accept().unwrap().0);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert!(conn.read_line(&mut headers).unwrap() > 0);
    }
    let headers = headers.to_ascii_lowercase();
    assert!(headers.contains("authorization: bearer fixture"));
    let n =
        headers.lines().find_map(|line| line.strip_prefix("content-length: ")).map(|s| s.parse().unwrap()).unwrap_or(0);
    (conn, headers, n)
}
fn reply(mut conn: TcpStream, status: u16, value: V) {
    let body = value.to_string();
    write!(conn,"HTTP/1.1 {status} Test\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
}

#[test]
fn preview_is_bound_to_copy_owner_and_audio() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preview.mp3");
    let mut frame = vec![0; 384];
    frame[..4].copy_from_slice(&[255, 251, 148, 0]);
    let bytes = frame.repeat(3);
    fs::write(&path, &bytes).unwrap();
    let hash = digest(&bytes);
    let project = digest(b"copy");
    let v = json!({"action":"cloud_preview","id":ID,"path":path,"sha256":project,"email":"a@example.invalid"});
    assert!(verify_owner(&v, &json!({"email":"b@example.invalid"})).is_err());
    for status in [200, 404, 422, 201] {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let worker = std::thread::scope(|scope| {
            let thread = scope.spawn(|| {
                let (mut conn, h, n) = request(&server);
                assert!(h.starts_with(&format!("put /projects/{ID}/mix ")));
                for header in [
                    format!("x-project-sha256: {project}"),
                    format!("x-mix-sha256: {hash}"),
                    "content-type: audio/mpeg".into(),
                    "x-mix-seconds: 1".into(),
                ] {
                    assert!(h.contains(&header));
                }
                let mut body = Vec::new();
                conn.by_ref().take(n).read_to_end(&mut body).unwrap();
                assert_eq!(body, bytes);
                let sha = if status == 201 { "wrong" } else { &hash };
                reply(
                    conn.into_inner(),
                    if status == 201 { 200 } else { status },
                    json!({"mix":{"bytes":n,"seconds":1,"sha256":sha}}),
                );
            });
            let result = run_at(&v, "fixture", &base, dir.path());
            thread.join().unwrap();
            result
        });
        assert_eq!(worker.is_ok(), status == 200);
    }
}

#[test]
#[ignore = "local 511 MiB transfer and memory measurement"]
fn near_limit_stream() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.p1proj");
    let audio = dir.path().join("fixture.wav");
    let mut file = fs::File::create(&audio).unwrap();
    file.write_all(b"RIFF0000WAVE").unwrap();
    file.set_len(511 * 1024 * 1024).unwrap();
    drop(file);
    fs::write(
        &path,
        json!({"format":"suhina","version":34,"project":{"contents":[{"file":"fixture.wav"}]}}).to_string(),
    )
    .unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let call = |v| run_at(&v, "fixture", &base, dir.path());
    assert_eq!(call(json!({"action":"cloud_save","path":path,"maxProjectBytes":190000000})), Err("too_large"));
    let worker = std::thread::spawn(move || {
        let (mut conn, _, n) = request(&server);
        let meta: V = serde_json::from_reader(conn.by_ref().take(n)).unwrap();
        let len = meta["bytes"].as_u64().unwrap();
        println!("stage upload {len}");
        reply(conn.into_inner(), 201, json!({"id":ID}));
        let mut archive = tempfile::tempfile().unwrap();
        let mut received = 0;
        for i in 0..len.div_ceil(CHUNK as u64) {
            let (mut conn, h, n) = request(&server);
            assert!(h.starts_with(&format!("put /uploads/{ID}/{i} ")));
            received += std::io::copy(&mut conn.by_ref().take(n), &mut archive).unwrap();
            reply(
                conn.into_inner(),
                200,
                json!({"received":received,"project":{"id":ID,"bytes":len,"sha256":meta["sha256"]}}),
            );
        }
        let (conn, _, _) = request(&server);
        let mut socket = conn.into_inner();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nX-Project-Sha256: {}\r\nContent-Length: {len}\r\n\r\n",
            meta["sha256"].as_str().unwrap()
        )
        .unwrap();
        archive.rewind().unwrap();
        std::io::copy(&mut archive, &mut socket).unwrap();
        println!("stage restore");
    });
    println!("stage pack");
    let saved = call(json!({"action":"cloud_save","path":path})).unwrap();
    println!("stage download");
    let restored =
        call(json!({"action":"cloud_restore","id":ID,"bytes":saved["bytes"],"sha256":saved["sha256"]})).unwrap();
    worker.join().unwrap();
    let media = Path::new(restored["path"].as_str().unwrap()).parent().unwrap().join("Audio/0.wav");
    assert_eq!(media.metadata().unwrap().len(), 511 * 1024 * 1024);
}

#[test]
fn listen_checks_the_listed_mix_before_publishing() {
    let dir = tempfile::tempdir().unwrap();
    let mut frame = vec![0; 384];
    frame[..4].copy_from_slice(&[255, 251, 148, 0]);
    let bytes = frame.repeat(3);
    for ok in [false, true] {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let sha = if ok { digest(&bytes) } else { digest(b"stale") };
        let v = json!({"action":"cloud_listen","id":ID,"mix":{"sha256":sha,"bytes":bytes.len()}});
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                let (conn, h, _) = request(&server);
                assert!(h.starts_with(&format!("get /projects/{ID}/mix ")));
                let mut socket = conn.into_inner();
                write!(socket, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", bytes.len())
                    .unwrap();
                socket.write_all(&bytes).unwrap();
            });
            run_at(&v, "fixture", &base, dir.path())
        });
        if ok {
            assert_eq!(fs::read(result.unwrap()["path"].as_str().unwrap()).unwrap(), bytes);
        } else {
            assert_eq!(result, Err("digest"));
            assert!(!dir.path().join("Cloud mixes").exists());
        }
    }
}

#[test]
fn saved_snapshot_does_not_follow_later_local_edits() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("song.p1proj");
    let doc = json!({"format":"suhina","version":34,"project":{"contents":[]}});
    fs::write(&source, doc.to_string()).unwrap();
    let mut archive = tempfile::tempfile().unwrap();
    let len = pack_to(&source, &mut archive, LIMIT).unwrap();
    let hash = checksum(&mut archive).unwrap();
    fs::write(&source, "new edits").unwrap();
    let reply = preview::saved(&json!({"previewRoot":dir.path()}), ID, &mut archive, len, &hash);
    assert_eq!(fs::read_to_string(reply["snapshot"].as_str().unwrap()).unwrap(), doc.to_string());
    assert_eq!(reply["sha256"], hash);
    let reply = preview::saved(&json!({"previewRoot":source}), ID, &mut archive, len, &hash);
    assert_eq!(reply["state"], "cloud_saved");
    assert!(reply["snapshot"].is_null());
}

fn pace(start: std::time::Instant, bytes: u64) {
    let deadline = Duration::from_secs_f64(bytes as f64 / 250000.);
    std::thread::sleep(deadline.saturating_sub(start.elapsed()));
}
fn slow_read(mut conn: impl Read, n: u64) -> Vec<u8> {
    let mut buf = vec![0; n as usize];
    let start = std::time::Instant::now();
    let mut total = 0;
    for block in buf.chunks_mut(25000) {
        conn.read_exact(block).unwrap();
        total += block.len();
        pace(start, total as u64);
    }
    buf
}

#[test]
#[ignore = "real 2 Mbit/s loopback, about 135 seconds"]
fn slow_mix_upload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preview.mp3");
    let mut frame = vec![0; 768];
    frame[..4].copy_from_slice(&[255, 251, 212, 0]);
    let data = frame.repeat(32 * 1024 * 1024 / 768);
    fs::write(&path, &data).unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let (mut conn, _, n) = request(&server);
        let received = slow_read(&mut conn, n);
        assert_eq!(received, data);
        reply(
            conn.into_inner(),
            200,
            json!({"mix":{"bytes":n,"sha256":digest(&received),"seconds":(n/768*1152).div_ceil(48000)}}),
        );
    });
    let result = run_at(
        &json!({"action":"cloud_preview","path":path,"sha256":digest(b"copy"),"id":ID}),
        "fixture",
        &base,
        dir.path(),
    );
    thread.join().unwrap();
    assert_eq!(result.unwrap()["state"], "cloud_preview_saved");
}

#[test]
#[ignore = "real 2 Mbit/s loopback, about 68 seconds"]
fn slow_part_upload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.p1proj");
    let mut file = fs::File::create(dir.path().join("fixture.wav")).unwrap();
    file.write_all(b"RIFF0000WAVE").unwrap();
    file.set_len(CHUNK as u64).unwrap();
    drop(file);
    fs::write(
        &path,
        json!({"format":"suhina","version":34,"project":{"contents":[{"file":"fixture.wav"}]}}).to_string(),
    )
    .unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let (mut conn, _, n) = request(&server);
        let meta: V = serde_json::from_reader(conn.by_ref().take(n)).unwrap();
        reply(conn.into_inner(), 201, json!({"id":ID}));
        let mut total = 0;
        let mut sha = Sha256::new();
        for i in 0..2 {
            let (mut conn, h, n) = request(&server);
            assert!(h.starts_with(&format!("put /uploads/{ID}/{i} ")));
            if i == 0 {
                assert_eq!(n, CHUNK as u64);
            }
            sha.update(slow_read(&mut conn, n));
            total += n;
            reply(
                conn.into_inner(),
                200,
                json!({"received":total,"project":{"id":ID,"bytes":total,"sha256":meta["sha256"]}}),
            );
        }
        assert_eq!(meta["sha256"], format!("{:x}", sha.finalize()));
    });
    let saved = run_at(&json!({"action":"cloud_save","path":path}), "fixture", &base, dir.path());
    thread.join().unwrap();
    assert_eq!(saved.unwrap()["state"], "cloud_saved");
}

fn download_case(cancel: bool, stalled: bool, real: bool) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.p1proj");
    let mut file = fs::File::create(dir.path().join("fixture.wav")).unwrap();
    file.write_all(b"RIFF0000WAVE").unwrap();
    file.set_len(if real && !stalled { 92 * 1024 * 1024 } else { 256 * 1024 }).unwrap();
    drop(file);
    fs::write(
        &path,
        json!({"format":"suhina","version":34,"project":{"contents":[{"file":"fixture.wav"}]}}).to_string(),
    )
    .unwrap();
    let data = pack(&path).unwrap();
    let sha = digest(&data);
    fs::write(dir.path().join("active"), []).unwrap();
    let v = json!({"action":"cloud_restore","id":ID,"bytes":data.len(),"sha256":sha,"transferRoot":dir.path()});
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let root = dir.path().to_owned();
    let thread = std::thread::spawn(move || {
        let (conn, _, _) = request(&server);
        let mut socket = conn.into_inner();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nX-Project-Sha256: {sha}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            data.len()
        )
        .unwrap();
        let start = std::time::Instant::now();
        let mut sent = 0;
        for chunk in data.chunks(25000) {
            socket.write_all(chunk).unwrap();
            sent += chunk.len();
            if sent >= 150000 && (stalled || cancel) {
                if cancel {
                    fs::remove_file(root.join("active")).unwrap();
                }
                std::thread::sleep(if real { Duration::from_secs(62) } else { Duration::from_millis(750) });
                return;
            }
            if real {
                pace(start, sent as u64);
            } else {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
    let start = std::time::Instant::now();
    let result = download::fetch(
        &v,
        "Bearer fixture".into(),
        &base,
        dir.path(),
        if real { Duration::from_secs(60) } else { Duration::from_millis(400) },
    );
    let elapsed = start.elapsed();
    thread.join().unwrap();
    if cancel || stalled {
        assert_eq!(result, Err(if cancel { "cancelled" } else { "stalled" }));
        assert!(!dir.path().join("Cloud copies").exists());
    } else {
        assert_eq!(result.unwrap()["state"], "cloud_restored");
        assert!(elapsed > if real { Duration::from_secs(360) } else { Duration::from_millis(400) });
        let log = fs::read(dir.path().join("received")).unwrap();
        assert_eq!(u64::from_le_bytes(log[log.len() - 8..].try_into().unwrap()), v["bytes"].as_u64().unwrap());
    }
}

#[test]
fn progress_resets_stall_deadline() {
    download_case(false, false, false);
}
#[test]
fn stalled_body_is_discarded() {
    download_case(false, true, false);
}
#[test]
fn cancellation_drops_staged_download() {
    download_case(true, false, false);
}
#[test]
#[ignore = "real 60 second stall"]
fn slow_stalled_download() {
    download_case(false, true, true);
}
#[test]
#[ignore = "real 2 Mbit/s loopback, longer than the old 360 second deadline"]
fn slow_download() {
    download_case(false, false, true);
}

#[test]
fn playable_pages_are_resumable_and_do_not_commit_a_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let page = b"fLaCfixture";
    let sha = digest(page);
    let archive = digest(b"copy");
    let manifest=json!({"version":1,"rate":48000,"archiveSha256":archive,"placements":[{"pages":[{"sha256":sha,"bytes":page.len()}]}]}).to_string();
    fs::write(dir.path().join("playable.v1.json"), &manifest).unwrap();
    fs::write(dir.path().join("active"), []).unwrap();
    let v =
        json!({"action":"cloud_playable","id":ID,"sha256":archive,"directory":dir.path(),"transferRoot":dir.path()});
    for case in ["old", "bad", "send", "reuse", "conflict", "quota", "retry"] {
        fs::write(dir.path().join("0.flac"), if case == "bad" { b"fLaCinvalid".as_slice() } else { page.as_slice() })
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let result = std::thread::scope(|scope| {
            let fake = scope.spawn(|| {
                let (mut input, h, n) = request(&listener);
                assert!(h.starts_with(&format!("post /projects/{ID}/playable/v1/prepare ")));
                assert!(h.contains(&format!("x-project-sha256: {archive}")));
                assert!(h.contains(&format!("x-playable-sha256: {}", digest(manifest.as_bytes()))));
                let mut bytes = vec![0; n as usize];
                input.read_exact(&mut bytes).unwrap();
                assert_eq!(bytes, manifest.as_bytes());
                if matches!(case, "conflict" | "quota") {
                    reply(input.into_inner(), 409, json!({"error":case}));
                    return;
                }
                if case == "retry" {
                    write!(
                        input.into_inner(),
                        "HTTP/1.1 429 Busy\r\nRetry-After: 0\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                    )
                    .unwrap();
                    let (mut retried, head, len) = request(&listener);
                    assert_eq!(head, h);
                    assert_eq!(n, len);
                    retried.read_exact(&mut bytes).unwrap();
                    assert_eq!(bytes, manifest.as_bytes());
                    input = retried;
                }
                if case == "old" {
                    reply(input.into_inner(), 404, json!({}));
                    return;
                }
                reply(
                    input.into_inner(),
                    200,
                    if case == "reuse" { json!({"missing":[]}) } else { json!({"missing":[sha]}) },
                );
                if case == "bad" {
                    return;
                }
                if matches!(case, "send" | "retry") {
                    let (mut input, h, n) = request(&listener);
                    assert!(h.starts_with(&format!("put /projects/{ID}/playable/v1/pages/{sha} ")));
                    let mut data = vec![0; n as usize];
                    input.read_exact(&mut data).unwrap();
                    assert_eq!(data, page);
                    write!(input.into_inner(), "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").unwrap();
                }
                let (input, h, _) = request(&listener);
                assert!(h.starts_with(&format!("post /projects/{ID}/playable/v1/commit ")));
                write!(input.into_inner(), "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").unwrap();
            });
            let result = run_at(&v, "fixture", &base, dir.path());
            fake.join().unwrap();
            result
        });
        match case {
            "conflict" | "quota" => assert_eq!(result.unwrap_err(), case),
            "old" => assert_eq!(result.unwrap_err(), "missing"),
            "bad" => assert_eq!(result.unwrap_err(), "digest"),
            _ => assert_eq!(result.unwrap()["state"], "playable_saved"),
        }
    }
    fs::remove_file(dir.path().join("active")).unwrap();
    assert_eq!(run_at(&v, "fixture", "http://127.0.0.1:0", dir.path()).unwrap_err(), "cancelled");
}
