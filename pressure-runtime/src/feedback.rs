// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Only the reviewed fields cross the service boundary. No retries or raw error bodies.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use zeroize::Zeroizing;

const ENDPOINT: &str = "https://mobile.pressureone.app/v1/feedback";

fn numbers(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit() || c == b'.')
}

fn allowed(key: &str, value: &V) -> bool {
    let s = value.as_str().unwrap_or_default();
    match key {
        "version" => {
            // A release such as 0.1.0 or 0.1.0-beta.5, and nothing else.
            let (base, beta) = s.split_once("-beta.").unwrap_or((s, "0"));
            s.len() <= 64 && [base, beta].iter().all(|part| numbers(part))
        }
        "system_version" => s.len() <= 64 && numbers(s),
        "build" => {
            matches!(s, "debug" | "release")
                || ((7..=40).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_hexdigit()))
        }
        "system" => matches!(s, "windows" | "macos" | "linux"),
        "screen" => matches!(s, "Start" | "Session" | "Arrangement" | "Settings" | "Studio"),
        "driver" => {
            matches!(s, "ASIO" | "WASAPI" | "ALSA" | "JACK" | "CoreAudio" | "PipeWire" | "PulseAudio" | "Other")
        }
        "error" => matches!(
            s,
            "Audio output error" | "Could not open project" | "Could not save project" | "Application error"
        ),
        "sample_rate" | "buffer_size" => value.as_u64().is_some_and(|n| n > 0 && n <= 1_000_000),
        "screenshot" => value == true,
        _ => false,
    }
}

fn prepare(v: &V) -> R<(Vec<u8>, Option<Vec<u8>>)> {
    let mut body = json!({"schema":1});
    let id = v["client_id"].as_str().ok_or("invalid")?;
    if Uuid::parse_str(id).is_err() || !matches!(v["kind"].as_str(), Some("bug" | "idea")) {
        return Err("invalid".into());
    }
    body["client_id"] = json!(id);
    body["kind"] = v["kind"].clone();
    for (key, max) in [("text", 4000), ("expected", 4000), ("email", 254)] {
        let s = v[key].as_str().unwrap_or_default();
        if (key == "text" && s.trim().is_empty()) || s.chars().count() > max {
            return Err("invalid".into());
        }
        if !s.is_empty() {
            body[key] = json!(s)
        }
    }
    if v["link_account"] == true {
        body["link_account"] = json!(true)
    }
    let fields = v["include"].as_object().ok_or("invalid")?;
    if !fields.iter().all(|(k, v)| allowed(k, v)) {
        return Err("invalid".into());
    }
    body["include"] = v["include"].clone();
    let png = if body["include"]["screenshot"] == true {
        if body["kind"] != "bug" {
            return Err("invalid".into());
        }
        let data = STANDARD.decode(v["png"].as_str().ok_or("invalid")?)?;
        if data.len() > 2 * 1024 * 1024 || !data.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("invalid".into());
        }
        Some(data)
    } else {
        None
    };
    let bytes = serde_json::to_vec(&body)?;
    if bytes.len() > 65536 {
        return Err("invalid".into());
    }
    Ok((bytes, png))
}

fn post(endpoint: &str, v: &V, timeout: Duration, account: impl FnOnce() -> R<String>) -> R<V> {
    let (bytes, png) = prepare(v)?;
    let http = http_with_timeout(timeout);
    let mut request = http.post(endpoint).header("Content-Type", "application/json");
    if v["link_account"] == true {
        let token = Zeroizing::new(account().map_err(|_| "account")?);
        request = request.header("Authorization", format!("Bearer {}", token.as_str()));
    }
    let mut response = request.send(&bytes[..])?;
    if response.status().as_u16() != 201 {
        return Err("reply".into());
    }
    let reply: V = response.body_mut().with_config().limit(8192).read_json()?;
    let id = reply["id"]
        .as_str()
        .filter(|id| {
            id.starts_with("P1-")
                && id.len() == 9
                && id[3..].bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        })
        .ok_or("reply")?;
    if let Some(data) = png {
        let uploaded = reply["upload"].as_str().filter(|t| !t.is_empty()).is_some_and(|token| {
            http.post(format!("{endpoint}/{id}/screenshot"))
                .header("Content-Type", "image/png")
                .header("Authorization", format!("Bearer {token}"))
                .send(&data[..])
                .is_ok_and(|r| r.status().as_u16() == 204)
        });
        if !uploaded {
            return Ok(json!({"id":id,"error":"screenshot"}));
        }
    }
    Ok(json!({"id":id}))
}

fn classify(error: &dyn std::error::Error) -> &'static str {
    match error.to_string().as_str() {
        "invalid" => "invalid",
        "account" => "account",
        _ => "offline",
    }
}
fn send(endpoint: &str, v: &V, timeout: Duration, account: impl FnOnce() -> R<String>) -> V {
    post(endpoint, v, timeout, account).unwrap_or_else(|e| {
        let code = match e.downcast_ref::<ureq::Error>() {
            Some(ureq::Error::StatusCode(401)) => "account",
            Some(ureq::Error::StatusCode(404)) => "missing",
            Some(ureq::Error::StatusCode(429)) => "limited",
            Some(ureq::Error::Timeout(_)) => "timeout",
            Some(ureq::Error::StatusCode(_)) => "service",
            _ => classify(e.as_ref()),
        };
        json!({"error":code})
    })
}
pub(super) fn submit(v: &V) -> V {
    send(ENDPOINT, v, Duration::from_secs(15), || {
        Ok(keyring::Entry::new("Pressure One", "desktop-account")?.get_password()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    fn report() -> V {
        json!({"client_id":Uuid::new_v4().to_string(),"kind":"bug","text":"Demo","include":{"system":"windows","sample_rate":48000}})
    }
    #[test]
    fn a_release_version_passes_and_other_text_does_not() {
        for (version, ok) in
            [("0.1.0", true), ("0.1.0-beta.5", true), ("0.1.0-rc", false), ("beta.5", false), ("", false)]
        {
            assert_eq!(allowed("version", &json!(version)), ok, "{version}");
        }
    }

    #[test]
    fn diagnostics_are_closed() {
        for planted in ["C:\\Private\\demo.wav", "someone@example.org", "My hidden song", "sk-or-key", "Bearer secret"]
        {
            let mut v = report();
            v["other"] = json!(planted);
            assert!(!String::from_utf8(prepare(&v).unwrap().0).unwrap().contains(planted));
            for key in ["error", "screen", "version", "driver", "system", "build", "sample_rate", "raw"] {
                let mut bad = v.clone();
                bad["include"][key] = json!(planted);
                assert!(prepare(&bad).is_err());
            }
        }
    }

    #[test]
    fn loopback_feedback() -> R<()> {
        use std::io::{BufRead, BufReader};
        for code in [201, 404, 429, 408] {
            let listener = TcpListener::bind("127.0.0.1:0")?;
            let endpoint = format!("http://{}/v1/feedback", listener.local_addr()?);
            let mut v = report();
            if code == 201 {
                v["link_account"] = json!(true);
                v["include"]["screenshot"] = json!(true);
                v["png"] = json!(STANDARD.encode(b"\x89PNG\r\n\x1a\nfixture"));
            }
            let server = std::thread::spawn(move || {
                for upload in [false, true] {
                    let (mut stream, _) = listener.accept().unwrap();
                    if code == 408 {
                        std::thread::sleep(Duration::from_millis(500));
                        break;
                    }
                    let mut r = BufReader::new(&stream);
                    let mut head = String::new();
                    while !head.ends_with("\r\n\r\n") {
                        assert!(r.read_line(&mut head).unwrap() > 0)
                    }
                    let head = head.to_ascii_lowercase();
                    let len = head.lines().find_map(|l| l.strip_prefix("content-length: ")).unwrap().parse().unwrap();
                    let mut body = vec![0; len];
                    r.read_exact(&mut body).unwrap();
                    if upload {
                        assert!(head.starts_with("post /v1/feedback/p1-abcdef/screenshot "));
                        assert!(head.contains("bearer single-use") && !head.contains("account-only"));
                        assert!(body.starts_with(b"\x89PNG"));
                        write!(stream, "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").unwrap();
                    } else {
                        assert!(head.starts_with("post /v1/feedback "));
                        assert_eq!(head.contains("bearer account-only"), code == 201);
                        let data: V = serde_json::from_slice(&body).unwrap();
                        assert_eq!(data["link_account"] == true, code == 201);
                        assert!(data.get("png").is_none());
                        let reply = r#"{"id":"P1-ABCDEF","upload":"single-use"}"#;
                        write!(
                            stream,
                            "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                            reply.len()
                        )
                        .unwrap();
                    }
                    if code != 201 {
                        break;
                    }
                }
            });
            let out = send(
                &endpoint,
                &v,
                if code == 408 { Duration::from_millis(200) } else { Duration::from_secs(8) },
                || {
                    assert_eq!(code, 201);
                    Ok("account-only".into())
                },
            );
            server.join().unwrap();
            assert_eq!(
                send(&endpoint, &report(), Duration::from_secs(3), || panic!("anonymous report"))["error"],
                "offline"
            );
            assert_eq!(
                out,
                match code {
                    201 => json!({"id":"P1-ABCDEF"}),
                    404 => json!({"error":"missing"}),
                    429 => json!({"error":"limited"}),
                    _ => json!({"error":"timeout"}),
                }
            );
        }
        Ok(())
    }
}
