// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
#[ignore = "requires PRESSURE_ACCOUNTS_DIR, Node and FFmpeg"]
fn desktop_to_web_to_desktop_loopback() {
    use std::io::{BufRead, BufReader};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private-title.mp3");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=cl=stereo:r=48000",
                "-t",
                "180",
                "-b:a",
                "192k",
                "-metadata",
                "title=private-title"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let mut server = Command::new("node")
        .args([&service_fixture("desktop-mixes.test.mjs"), "rust-fixture"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(server.stdout.take().unwrap()).lines();
    let base = reader.next().unwrap().unwrap();
    assert!(base.starts_with("http://127.0.0.1:"));
    let start = std::time::Instant::now();
    let hash = preview(&json!({"path":path}))["hash"].clone();
    let call = |v: V| run(&v, "alice", &base, dir.path()).unwrap();
    assert_eq!(call(json!({"action":"mix_save","name":"Synthetic","path":path,"hash":hash}))["state"], "mix_saved");
    let mix = &call(json!({"action":"mix_list"}))["mixes"][0];
    assert!(!mix.to_string().contains("private-title"));
    let download = call(json!({"action":"mix_download","revision":mix["revision"],"slot":mix["slot"],"track":0}));
    let path = Path::new(download["path"].as_str().unwrap());
    let bytes = fs::read(path).unwrap();
    assert!(!bytes.windows(13).any(|w| w == b"private-title"));
    assert_eq!(digest(&bytes), hash);
    let arranged = call(json!({"action":"mix_download","arrange":true,"revision":mix["revision"],"slot":mix["slot"]}));
    let track = &arranged["mix"]["tracks"][0];
    assert_eq!(arranged["mix"]["unsupported"], json!([]));
    assert_eq!(track["clips"], json!([{"start":0,"offset":0,"length":track["seconds"]}]));
    let copy = Path::new(arranged["folder"].as_str().unwrap()).join(track["file"].as_str().unwrap());
    assert_eq!(digest(&fs::read(copy).unwrap()), hash);
    let first = dir.path().join("first.mp3");
    let second = dir.path().join("second.mp3");
    fs::write(&first, silence(40)).unwrap();
    fs::write(&second, silence(45)).unwrap();
    let paths = format!("{}\n{}", first.display(), second.display());
    let review = preview(&json!({"path":paths}));
    let saved = call(json!({"action":"mix_save","name":"Stems","path":paths,"hash":review["hash"]}));
    assert_eq!(saved["state"], "mix_saved");
    let list = call(json!({"action":"mix_list"}));
    let stems = list["mixes"].as_array().unwrap().iter().find(|m| m["name"] == "Stems").unwrap();
    let result =
        call(json!({"action":"mix_download","arrange":true,"revision":stems["revision"],"slot":stems["slot"]}));
    let folder = Path::new(result["folder"].as_str().unwrap());
    for (i, frames) in [40, 45].into_iter().enumerate() {
        let stem = &result["mix"]["tracks"][i];
        assert_eq!(stem["name"], format!("Stem {}", i + 1));
        assert_eq!(fs::read(folder.join(stem["file"].as_str().unwrap())).unwrap(), silence(frames));
    }
    server.stdin.as_mut().unwrap().write_all(b"web load\n").unwrap();
    assert_eq!(reader.next().unwrap().unwrap(), hash);
    println!(
        "180 s, 192 kbps, {} bytes, local desktop upload/list/download + web load {:?}",
        bytes.len(),
        start.elapsed()
    );
    assert!(server.wait().unwrap().success());
    assert!(
        Command::new("ffmpeg")
            .args(["-loglevel", "error", "-xerror", "-i"])
            .arg(path)
            .args(["-f", "null", "-"])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn web_mix_flac_keeps_its_extension_and_checks_streaminfo_and_digest() {
    use std::io::{BufRead, BufReader};
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = [0; 64];
    bytes[..8].copy_from_slice(b"fLaC\x80\0\0\x22");
    let hash = digest(&bytes);
    assert!(save(dir.path(), &bytes, "wrong", "flac").is_err());
    assert!(save(dir.path(), &bytes, &hash, "mp3").is_err());
    let mut invalid = bytes;
    invalid[7] = 33;
    assert!(save(dir.path(), &invalid, &digest(&invalid), "flac").is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        for line in BufReader::new(&stream).lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: audio/flac\r\nContent-Length: 64\r\nX-Project-Sha256: {hash}\r\n\r\n"
        )
        .unwrap();
        stream.write_all(&bytes).unwrap();
    });
    let body = json!({"action":"mix_download","slot":0,"track":0,"revision":Uuid::nil().to_string()});
    let reply = run(&body, "fixture", &base, dir.path()).unwrap();
    server.join().unwrap();
    let path = Path::new(reply["path"].as_str().unwrap());
    assert_eq!(path.extension().unwrap(), "flac");
    assert_eq!(fs::read(path).unwrap(), bytes);
}

fn silence(n: usize) -> Vec<u8> {
    let mut frame = [0; 384];
    frame[..4].copy_from_slice(&[255, 251, 148, 0]);
    frame.repeat(n)
}

#[test]
fn preview_strips_private_tags_and_rechecks_the_approved_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private.mp3");
    let audio = silence(25);
    let tagged = [b"ID3\x04\0\0\0\0\0\x07private".as_slice(), &audio, b"TAG", &[0; 125]].concat();
    fs::write(&path, tagged).unwrap();
    let mut request = json!({"action":"mix_preview","path":path});
    let preview = preview(&request);
    assert_eq!(preview["hash"], digest(&audio));
    assert!(!preview.to_string().contains("private"));
    request["action"] = json!("mix_save");
    request["name"] = json!("Example");
    request["hash"] = preview["hash"].clone();
    fs::write(&path, silence(27)).unwrap();
    assert_eq!(run(&request, "fixture", "invalid:", dir.path()), Err("mix_changed"));
}

#[test]
fn compressed_mix_caps_and_download_integrity() {
    let dir = tempfile::tempdir().unwrap();
    let limit = silence(15000);
    let start = std::time::Instant::now();
    assert_eq!(frames(&limit).unwrap().1, 360);
    let hash = digest(&limit);
    let downloaded = save(dir.path(), &limit, &hash, "mp3").unwrap();
    assert_eq!(fs::read(&downloaded).unwrap(), limit);
    println!("360s 128kbps {} bytes, scan + hash + verify + write + reread {:?}", limit.len(), start.elapsed());
    assert_ne!(save(dir.path(), &limit, &hash, "mp3").unwrap(), downloaded);
    assert_eq!(save(dir.path(), &limit, "bad", "mp3"), Err("digest"));
    assert_eq!(frames(&silence(15001)), Err("mix_limit"));
    assert_eq!(frames(&limit[1..]), Err(INVALID));
    assert_eq!(frames(&limit[..limit.len() - 1]), Err(INVALID));
    let large = dir.path().join("oversize.mp3");
    fs::File::create(&large).unwrap().set_len(BUDGET as u64 + 1).unwrap();
    assert_eq!(audio(&large), Err("mix_limit"));
}

type Reply = (u16, &'static str, String, Vec<u8>);

/// Serves `replies` (status, content type, digest, body) in order and returns the request paths.
fn serve(replies: Vec<Reply>) -> (String, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{BufRead, BufReader};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut paths = Vec::new();
        for (status, kind, hash, body) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let lines: Vec<String> =
                BufReader::new(&stream).lines().map(Result::unwrap).take_while(|l| !l.is_empty()).collect();
            paths.push(lines[0].split(' ').nth(1).unwrap().to_owned());
            write!(stream, "HTTP/1.1 {status} Fixture\r\nConnection: close\r\nContent-Type: {kind}\r\n").unwrap();
            write!(stream, "Content-Length: {}\r\nX-Project-Sha256: {hash}\r\n\r\n", body.len()).unwrap();
            stream.write_all(&body).unwrap();
        }
        paths
    });
    (base, server)
}

#[test]
fn an_arrangement_brings_every_verified_source_or_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let revision = Uuid::nil().to_string();
    let request = json!({"action":"mix_download","arrange":true,"slot":3,"revision":revision});
    let mix = json!({"name":"../Song","unsupported":["returns"],
        "tracks":[{"name":"..\\Drums"},{"name":"Bass","file":"C:/x"}]});
    let manifest = || (200, "application/json", String::new(), mix.to_string().into_bytes());
    let audio = |n| (200, "audio/mpeg", digest(&silence(n)), silence(n));

    let (base, server) = serve(vec![manifest(), audio(25), audio(30)]);
    let first = run(&request, "fixture", &base, dir.path()).unwrap();
    let url = format!("/mixes/3/{revision}");
    assert_eq!(server.join().unwrap(), [url.clone(), format!("{url}/0"), format!("{url}/1")]);
    assert_eq!(first["state"], "mix_arranged");
    assert_eq!(first["mix"]["unsupported"], json!(["returns"]));
    let folder = Path::new(first["folder"].as_str().unwrap());
    assert_eq!(folder.parent().unwrap(), dir.path());
    for (index, frames) in [(0, 25), (1, 30)] {
        let file = first["mix"]["tracks"][index]["file"].as_str().unwrap();
        assert_eq!(file, format!("Audio/Track {}.mp3", index + 1));
        assert_eq!(fs::read(folder.join(file)).unwrap(), silence(frames));
    }

    // The same revision again goes beside the first copy, never over it.
    let (base, server) = serve(vec![manifest(), audio(25), audio(30)]);
    assert_ne!(run(&request, "fixture", &base, dir.path()).unwrap()["folder"], first["folder"]);
    server.join().unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);

    let damaged = (200, "audio/mpeg", digest(b"other"), silence(30));
    let changed = (404, "application/json", String::new(), Vec::new());
    for (last, error) in [(damaged, "digest"), (changed, "mix_missing")] {
        let (base, server) = serve(vec![manifest(), audio(25), last]);
        assert_eq!(run(&request, "fixture", &base, dir.path()), Err(error));
        server.join().unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
    let (base, server) = serve(vec![(422, "application/json", String::new(), Vec::new())]);
    assert_eq!(run(&request, "fixture", &base, dir.path()), Err("mix_unsupported"));
    server.join().unwrap();
}
