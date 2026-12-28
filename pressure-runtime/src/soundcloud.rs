// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! One private track per user confirmation. No token persistence or automatic retry.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::io::{BufRead, Seek};
use std::net::TcpListener;
use url::Url;

const CALLBACK: &str = "http://127.0.0.1:49763/soundcloud";
fn credentials() -> R<keyring::Entry> {
    Ok(keyring::Entry::new("Pressure One", "soundcloud-app")?)
}

pub fn setup() -> R<()> {
    let id = valid_key(rpassword::prompt_password("SoundCloud client ID: ")?).ok_or("Invalid ID")?;
    let secret = valid_key(rpassword::prompt_password("SoundCloud client secret: ")?).ok_or("Invalid secret")?;
    credentials()?.set_password(&json!([id, secret]).to_string())?;
    Ok(())
}

fn authorize(id: &str, state: &str, verifier: &str) -> Url {
    let mut u = Url::parse("https://secure.soundcloud.com/authorize").unwrap();
    u.query_pairs_mut().extend_pairs([
        ("client_id", id),
        ("response_type", "code"),
        ("redirect_uri", CALLBACK),
        ("state", state),
        ("code_challenge_method", "S256"),
        ("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))),
    ]);
    u
}

fn callback(line: &str, state: &str) -> Option<String> {
    let target = line.strip_prefix("GET /soundcloud?")?.split_once(" HTTP/1.")?.0;
    let mut nonce = None;
    let mut code = None;
    for (key, value) in url::form_urlencoded::parse(target.as_bytes()) {
        match key.as_ref() {
            "state" if nonce.is_none() => nonce = Some(value),
            "code" if code.is_none() => code = Some(value),
            "state" | "code" | "error" => return None,
            _ => {}
        }
    }
    (nonce?.as_ref() == state && !code.as_ref()?.is_empty()).then(|| code.unwrap().into_owned())
}

fn listen(listener: TcpListener, state: &str) -> R<String> {
    listener.set_nonblocking(true)?;
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(180) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                let mut line = String::new();
                if io::BufReader::new((&stream).take(8192)).read_line(&mut line).is_ok()
                    && let Some(code) = callback(&line, state)
                {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to Pressure One to confirm your private upload.");
                    return Ok(code);
                }
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.into()),
        }
    }
    Err("Sign-in timed out".into())
}

// Only decoded samples cross the process boundary. Omit paths and embedded WAV metadata.
fn multipart(input: impl Read, rate: u32, channels: u16, frames: u64, boundary: &str) -> R<fs::File> {
    if !(8000..=384000).contains(&rate) || !matches!(channels, 1 | 2) || !(1..=100_000_000).contains(&frames) {
        return Err("Invalid render".into());
    }
    let mut file = tempfile::tempfile()?;
    for (key, value) in [("sharing", "private"), ("title", "Pressure One draft")] {
        write!(file, "--{boundary}\r\nContent-Disposition: form-data; name=\"track[{key}]\"\r\n\r\n{value}\r\n")?;
    }
    write!(
        file,
        "--{boundary}\r\nContent-Disposition: form-data; name=\"track[asset_data]\"; filename=\"draft.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
    )?;
    let size = (frames * 4 * u64::from(channels)) as u32;
    file.write_all(b"RIFF")?;
    file.write_all(&(size + 36).to_le_bytes())?;
    file.write_all(b"WAVEfmt \x10\0\0\0\x03\0")?;
    file.write_all(&channels.to_le_bytes())?;
    file.write_all(&rate.to_le_bytes())?;
    file.write_all(&(rate * 4 * u32::from(channels)).to_le_bytes())?;
    file.write_all(&(channels * 4).to_le_bytes())?;
    file.write_all(b"\x20\0data")?;
    file.write_all(&size.to_le_bytes())?;
    if io::copy(&mut input.take(u64::from(size) + 1), &mut file)? != u64::from(size) {
        return Err("Incomplete render".into());
    }
    write!(file, "\r\n--{boundary}--\r\n")?;
    file.rewind()?;
    Ok(file)
}

pub fn draft() -> R<()> {
    let [id, secret]: [String; 2] = serde_json::from_str(&credentials()?.get_password()?)?;
    let listener = TcpListener::bind("127.0.0.1:49763")?;
    let state = Uuid::new_v4().to_string();
    let verifier = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    println!("{}", authorize(&id, &state, &verifier));
    let code = listen(listener, &state)?;
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("grant_type", "authorization_code"),
            ("client_id", &id),
            ("client_secret", &secret),
            ("redirect_uri", CALLBACK),
            ("code_verifier", &verifier),
            ("code", &code),
        ])
        .finish();
    let api = http();
    let token: V = api
        .post("https://secure.soundcloud.com/oauth/token")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form)?
        .body_mut()
        .read_json()?;
    let auth = format!("OAuth {}", token["access_token"].as_str().ok_or("Sign-in failed")?);
    let me: V =
        api.get("https://api.soundcloud.com/me").header("Authorization", &auth).call()?.body_mut().read_json()?;
    let name = me["permalink"]
        .as_str()
        .filter(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)))
        .ok_or("Invalid account")?;
    println!("@{name}");
    let mut input = io::stdin().lock();
    let mut confirmation = String::new();
    input.read_line(&mut confirmation)?;
    let ("private", rate, channels, frames): (&str, u32, u16, u64) = serde_json::from_str(&confirmation)? else {
        return Err("Cancelled".into());
    };
    let boundary = Uuid::new_v4().simple().to_string();
    let body = multipart(input, rate, channels, frames, &boundary)?;
    let track: V = api
        .post("https://api.soundcloud.com/tracks")
        .header("Authorization", auth)
        .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
        .send(body)?
        .body_mut()
        .read_json()?;
    if track["sharing"] != "private" || (track["urn"].as_str().is_none() && track["id"].as_u64().is_none()) {
        return Err("Private track unconfirmed".into());
    }
    println!("private");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirects_require_matching_state_and_one_code() {
        assert_eq!(callback("GET /soundcloud?code=a%2Bb&state=s HTTP/1.1", "s").as_deref(), Some("a+b"));
        for q in ["state=x&code=z", "state=s&code=", "code=z", "state=s&code=z&code=y", "state=s&error=x&code=z"] {
            assert!(callback(&format!("GET /soundcloud?{q} HTTP/1.1"), "s").is_none());
        }
        let url = authorize("test", "state", "hidden");
        assert!(!url.as_str().contains("hidden"));
        assert!(url.as_str().contains("code_challenge_method=S256"));
    }
    #[test]
    fn private_pcm_payload_and_length_guard() {
        let mut bytes = Vec::new();
        multipart(&[0u8; 8][..], 48000, 2, 1, "bound").unwrap().read_to_end(&mut bytes).unwrap();
        let start = bytes.windows(4).position(|v| v == b"RIFF").unwrap();
        assert!(String::from_utf8_lossy(&bytes[..start]).contains("track[sharing]\"\r\n\r\nprivate"));
        let reader = hound::WavReader::new(&bytes[start..]).unwrap();
        assert_eq!(reader.duration(), 1);
        assert_eq!(reader.spec().channels, 2);
        assert!(multipart(&[0u8; 4][..], 48000, 2, 1, "bound").is_err());
    }
}
