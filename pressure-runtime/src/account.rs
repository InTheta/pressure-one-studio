// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional desktop identity. Only the worker handles the session token.
use super::*;
pub(crate) mod cloud;

fn service(mut body: V) -> R<V> {
    let token = body.as_object_mut().ok_or("Invalid body")?.remove("token");
    let mut request = http()
        .post("https://mobile.pressureone.app/v1/account")
        .config()
        .timeout_global(Some(Duration::from_secs(12)))
        .build();
    if let Some(token) = token.as_ref().and_then(V::as_str) {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let mut response = request.send_json(body)?;
    if response.status().as_u16() != 200 {
        return Err("Account service unavailable".into());
    }
    Ok(response.body_mut().with_config().limit(4096).read_json()?)
}

fn public_reply(reply: &V) -> V {
    match reply["error"].as_str() {
        Some(e @ ("code" | "limit" | "email" | "expired")) => json!({"error":e}),
        _ => json!({"error":"offline"}),
    }
}

fn verify_owner(input: &V, status: &V) -> Result<(), V> {
    let Some(email) = status["email"].as_str() else { return Err(public_reply(status)) };
    if status.get("error").is_some()
        || !input["email"].as_str().is_some_and(|s| !email.is_empty() && s.eq_ignore_ascii_case(email))
    {
        return Err(json!({"error":"changed_account"}));
    }
    Ok(())
}

fn desktop_verifier(input: &V) -> R<&str> {
    input["verifier"]
        .as_str()
        .filter(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)))
        .ok_or_else(|| "Invalid sign-in request".into())
}

fn browser_reply(reply: &V, verifier: &str, entry: &keyring::Entry) -> R<V> {
    use sha2::{Digest, Sha256};
    match reply["error"].as_str() {
        Some("pending") => {
            return Ok(
                json!({"state":"browser_pending","challenge":format!("{:x}",Sha256::digest(verifier.as_bytes()))}),
            );
        }
        Some("expired" | "cancelled") => return Ok(json!({"error":"browser_expired"})),
        Some(_) => return Ok(public_reply(reply)),
        None => {}
    }
    let email = reply["email"].as_str().filter(|s| !s.is_empty()).ok_or("Missing account")?;
    let token = reply["token"].as_str().filter(|s| !s.is_empty()).ok_or("Missing session")?;
    if entry.set_password(token).is_err() {
        let _ = service(json!({"action":"logout","token":token}));
        return Ok(json!({"error":"storage"}));
    }
    Ok(json!({"state":"signed_in","email":email}))
}

fn run(input: &V) -> R<V> {
    if input["action"] == "import_copy" {
        return Ok(cloud::import_copy(input, &home()?).unwrap_or_else(|error| json!({"error":error})));
    }
    if input["action"] == "mix_preview" {
        return Ok(cloud::mixes::preview(input));
    }
    let entry = keyring::Entry::new("Pressure One", "desktop-account")?;
    let action = input["action"].as_str().ok_or("Invalid action")?;
    match action {
        "desktop_exchange" | "desktop_cancel" => {
            let verifier = desktop_verifier(input)?;
            let reply = service(json!({"action":action,"verifier":verifier}))?;
            if action == "desktop_cancel" {
                return Ok(json!({"state":"guest"}));
            }
            browser_reply(&reply, verifier, &entry)
        }
        "cloud_playable" | "cloud_list" | "cloud_delete" | "cloud_preview" | "cloud_listen" | "cloud_save"
        | "cloud_restore" | "mix_list" | "mix_save" | "mix_download" => {
            let token = match entry.get_password() {
                Ok(token) => token,
                Err(keyring::Error::NoEntry) => return Ok(json!({"error":"expired"})),
                Err(_) => return Ok(json!({"error":"storage"})),
            };
            let status = service(json!({"action":"status","token":token}))?;
            if let Err(reply) = verify_owner(input, &status) {
                return Ok(reply);
            }
            Ok(cloud::dispatch(input, &token))
        }
        "status" | "logout" => {
            let token = match entry.get_password() {
                Ok(token) => token,
                Err(keyring::Error::NoEntry) => return Ok(json!({"state":"guest"})),
                Err(_) => return Ok(json!({"error":"storage"})),
            };
            let body = json!({"action":action,"token":token});
            if action == "logout" {
                entry.delete_credential()?;
                return Ok(if service(body).is_ok_and(|v| v["ok"] == true) {
                    json!({"state":"guest"})
                } else {
                    json!({"state":"local_logout"})
                });
            }
            let reply = service(body)?;
            if reply["error"] == "expired" {
                entry.delete_credential()?;
                return Ok(json!({"state":"guest"}));
            }
            if let Some(email) = reply["email"].as_str() {
                return Ok(json!({"state":"signed_in","email":email}));
            }
            Ok(json!({"error":"unverified"}))
        }
        "request" | "verify" => {
            let email = input["email"].as_str().ok_or("Missing email")?.trim();
            let reply = service(json!({"action":action,"email":email,"code":input["code"]}))?;
            if action == "request" && reply["ok"] == true {
                return Ok(json!({"state":"sent"}));
            }
            if action == "verify"
                && let Some(token) = reply["token"].as_str()
            {
                if entry.set_password(token).is_err() {
                    let _ = service(json!({"action":"logout","token":token}));
                    return Ok(json!({"error":"storage"}));
                }
                return Ok(json!({"state":"signed_in","email":email}));
            }
            Ok(public_reply(&reply))
        }
        _ => Err("Unsupported action".into()),
    }
}

pub(super) fn dispatch(input: &V) -> V {
    run(input).unwrap_or_else(|_| json!({"error":if input["action"]=="status" {"unverified"} else {"offline"}}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sign_in_proofs_are_validated_before_network_access() {
        for v in ["".to_owned(), "a".repeat(63), "A".repeat(64), "g".repeat(64)] {
            assert!(desktop_verifier(&json!({"verifier":v})).is_err());
        }
        let proof = "a".repeat(64);
        assert_eq!(desktop_verifier(&json!({"verifier":proof})).unwrap(), proof);
    }
    #[test]
    fn stale_or_missing_identity_cannot_authorize_a_delete() {
        let input = json!({"action":"cloud_delete","email":"a@example.invalid"});
        assert!(verify_owner(&input, &json!({"email":"A@example.invalid"})).is_ok());
        for status in [json!({}), json!({"error":"expired"}), json!({"email":"b@example.invalid"}), json!({"email":""})]
        {
            assert!(verify_owner(&input, &status).is_err());
        }
    }

    #[test]
    fn provider_details_never_reach_the_editor() {
        for error in ["code", "limit", "email", "expired", "unknown"] {
            let reply = public_reply(&json!({"error":error,"token":"private","message":"private"}));
            assert!(!reply.to_string().contains("private"));
        }
    }
}
