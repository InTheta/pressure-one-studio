// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use zeroize::Zeroizing;

const ENDPOINT: &str = "https://openrouter.ai/api/v1/key";
const ADVICE: &str = "Use a separate Pressure One key with a small monthly limit and an expiry.";

pub(crate) fn local() -> Result<(Zeroizing<String>, &'static str), &'static str> {
    let mut source = "environment";
    let mut failure = "not_saved";
    let key = resolve_key(
        || {
            let e = entry().inspect_err(|_| failure = "store_unavailable")?;
            let bytes = e.get_secret().inspect_err(|e| {
                failure = if matches!(e, keyring::Error::NoEntry) { "not_saved" } else { "store_unavailable" }
            })?;
            if std::str::from_utf8(&bytes).ok().and_then(router_secret).is_none() {
                drop(Zeroizing::new(bytes));
                failure = "invalid_key";
                return Err("invalid key".into());
            }
            source = "store";
            Ok(bytes)
        },
        env::var("OPENROUTER_API_KEY").ok(),
        cfg!(windows),
    )
    .map_err(|_| failure)?;
    let key = Zeroizing::new(key);
    if router_secret(&key).is_none() {
        return Err("invalid_key");
    }
    Ok((key, source))
}

fn report(source: &str, warning: &str) -> V {
    let warnings: Vec<_> = (!warning.is_empty()).then_some(warning).into_iter().collect();
    json!({"schema":1,"source":source,"saved":source=="store","checked":false,
        "limit_usd":null,"remaining_usd":null,"reset":null,"expires_at":null,"warnings":warnings})
}
fn check(endpoint: &str, k: &str, source: &str) -> V {
    let mut response = match http_with_timeout(Duration::from_secs(10))
        .get(endpoint)
        .header("Authorization", format!("Bearer {k}"))
        .call()
    {
        Ok(r) if r.status().as_u16() == 200 => r,
        Err(ureq::Error::StatusCode(401 | 403)) => return report(source, "revoked_or_invalid"),
        _ => return report(source, "offline"),
    };
    let Ok(body) = response.body_mut().with_config().limit(65536).read_json::<V>() else {
        return report(source, "invalid_response");
    };
    let d = &body["data"];
    let mut out = report(source, "");
    if d["is_management_key"] == true || d["is_provisioning_key"] == true {
        out["checked"] = json!(true);
        out["warnings"] = json!(["management_key"]);
        return out;
    }
    if d["is_management_key"] != false || !matches!(d["is_provisioning_key"], V::Null | V::Bool(false)) {
        return report(source, "invalid_response");
    }
    for (field, key) in [("limit", "limit_usd"), ("limit_remaining", "remaining_usd")] {
        match d.get(field) {
            Some(v @ (V::Null | V::Number(_))) => out[key] = v.clone(),
            _ => return report(source, "invalid_response"),
        }
    }
    if let Some(reset @ ("daily" | "weekly" | "monthly")) = d["limit_reset"].as_str() {
        out["reset"] = json!(reset)
    }
    if let Some(date) = d["expires_at"]
        .as_str()
        .filter(|s| s.len() <= 40 && s.contains('T') && s.bytes().all(|b| b.is_ascii_digit() || b"-TZ:.+".contains(&b)))
    {
        out["expires_at"] = json!(date)
    }
    out["checked"] = json!(true);
    if out["remaining_usd"].as_f64() == Some(0.0) {
        out["warnings"] = json!(["limit_reached"])
    }
    for (key, w) in [("limit_usd", "no_limit"), ("expires_at", "no_expiry")] {
        if out[key].is_null() {
            out["warnings"].as_array_mut().unwrap().push(json!(w))
        }
    }
    out
}
fn usable(v: &V) -> bool {
    v["checked"] == true
        && v["warnings"].as_array().is_some_and(|ws| ws.iter().all(|w| w == "no_limit" || w == "no_expiry"))
}

pub(crate) fn verified() -> R<Zeroizing<String>> {
    let (k, source) = local()?;
    if !usable(&check(ENDPOINT, &k, source)) {
        return Err("Cannot verify an ordinary OpenRouter API key".into());
    }
    Ok(k)
}

fn store(e: &keyring::Entry, k: &str) -> R<()> {
    e.set_secret(k.as_bytes()).map_err(|_| "Cannot save key")?;
    let read = Zeroizing::new(e.get_secret().map_err(|_| "Cannot read saved key")?);
    if read.as_slice() != k.as_bytes() {
        return Err("Cannot verify saved key".into());
    }
    Ok(())
}
fn remove(e: &keyring::Entry) -> R<()> {
    match e.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => (),
        _ => return Err("Cannot delete key".into()),
    }
    match e.get_secret() {
        Err(keyring::Error::NoEntry) => Ok(()),
        Ok(bytes) => {
            drop(Zeroizing::new(bytes));
            Err("Key still present".into())
        }
        _ => Err("Cannot verify removal".into()),
    }
}

pub(crate) fn run(args: &[String], private: bool) -> R<i32> {
    if !private
        && args.first().is_some_and(|x| x == "status")
        && (args.len() == 1 || args.len() == 2 && args[1] == "--json")
    {
        let v = match local() {
            Ok((k, source)) => check(ENDPOINT, &k, source),
            Err(w) => report("store", w),
        };
        let mut v = v;
        if v["warnings"][0] == "not_saved" || v["warnings"][0] == "store_unavailable" {
            v["saved"] = json!(false)
        }
        if args.len() == 2 {
            println!("{v}")
        } else {
            println!(
                "OpenRouter ({}) saved {}, checked {}. Limit USD {}, remaining USD {}, reset {}, expiry {}. Warnings {}. {ADVICE}",
                v["source"],
                v["saved"],
                v["checked"],
                v["limit_usd"],
                v["remaining_usd"],
                v["reset"],
                v["expires_at"],
                v["warnings"]
            )
        }
        return Ok(if usable(&v) {
            0
        } else if v["warnings"][0] == "offline"
            || v["warnings"][0] == "invalid_response"
            || v["warnings"][0] == "store_unavailable"
        {
            1
        } else {
            2
        });
    }
    if !private && args == ["remove"] {
        remove(&entry()?)?;
        println!("No key in the system store. This does not revoke a key at OpenRouter.");
        if env::var_os("OPENROUTER_API_KEY").is_some() {
            println!("OPENROUTER_API_KEY remains set.");
            return Ok(2);
        }
        return Ok(0);
    }
    if !args.is_empty() {
        return Err("Use key, key status [--json] or key remove".into());
    }
    let mut input = Zeroizing::new(String::new());
    if private {
        io::stdin().take(513).read_to_string(&mut input)?;
    } else {
        eprintln!("{ADVICE}");
        *input = rpassword::prompt_password("OpenRouter API key (hidden): ")?;
    }
    let k = router_secret(&input).ok_or("Invalid OpenRouter key")?;
    let v = check(ENDPOINT, k, "store");
    if !usable(&v) {
        eprintln!("Key not saved. {}", v["warnings"]);
        return Ok(1);
    }
    store(&entry()?, k)?;
    if !private && v["warnings"] != json!([]) {
        eprintln!("Warnings {}. {ADVICE}", v["warnings"])
    }
    println!("saved");
    Ok(0)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn metadata_only() -> R<()> {
        let planted = Uuid::new_v4().to_string();
        for (code, data, expected) in [
            (
                200,
                json!({"limit":5,"limit_remaining":4.2,"limit_reset":"monthly","is_management_key":false,"expires_at":"2028-01-01T00:00:00Z","label":planted}),
                json!([]),
            ),
            (
                200,
                json!({"limit":null,"limit_remaining":null,"is_management_key":false,"expires_at":planted,"limit_reset":planted}),
                json!(["no_limit", "no_expiry"]),
            ),
            (
                200,
                json!({"limit":5,"limit_remaining":0,"expires_at":"2029-12-01T00:00:00Z","is_management_key":false}),
                json!(["limit_reached"]),
            ),
            (200, json!({"is_management_key":true}), json!(["management_key"])),
            (200, json!({"is_provisioning_key":true}), json!(["management_key"])),
            (200, json!({"label":planted}), json!(["invalid_response"])),
            (401, json!({"error":planted}), json!(["revoked_or_invalid"])),
        ] {
            let server = TcpListener::bind("127.0.0.1:0")?;
            let endpoint = format!("http://{}/api/v1/key", server.local_addr()?);
            let token = planted.clone();
            let join = std::thread::spawn(move || {
                let (mut stream, _) = server.accept().unwrap();
                let mut bytes = Vec::new();
                while !bytes.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    bytes.push(byte[0]);
                }
                let req = String::from_utf8(bytes).unwrap();
                assert!(req.starts_with("GET /api/v1/key "));
                assert!(req.contains(&format!("Bearer {token}")));
                let body = json!({"data":data}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            });
            let v = check(&endpoint, &planted, "environment");
            join.join().unwrap();
            assert!(!v.to_string().contains(&planted));
            assert_eq!(v["warnings"], expected);
            if expected == json!([]) {
                assert_eq!(v["remaining_usd"], 4.2);
                assert_eq!(v["reset"], "monthly");
            }
            assert_eq!(usable(&v), expected == json!([]) || expected[0] == "no_limit");
            assert_eq!(check(&endpoint, &planted, "store")["warnings"][0], "offline");
        }
        Ok(())
    }
    #[test]
    #[ignore = "uses a unique temporary entry in the system store"]
    fn native_store() -> R<()> {
        let name = format!("pressure-setup-test-{}", Uuid::new_v4());
        #[cfg(windows)]
        let entry = keyring::Entry::new_with_target(&name, &name, "fixture")?;
        #[cfg(not(windows))]
        let entry = keyring::Entry::new(&name, "fixture")?;
        let result = store(&entry, &Uuid::new_v4().to_string());
        remove(&entry)?;
        result
    }
}
