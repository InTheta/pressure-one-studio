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
