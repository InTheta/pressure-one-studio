// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
mod audio;
mod browser;
mod collect;
mod cover;
pub(super) mod create;
mod insight;
mod inventory;
mod jobs;
mod manage;
mod music;
mod play;
mod schema;
mod visuals;
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::io::{BufRead, BufReader};

/// Suno is reached through Codex. Without it there is nothing to sign in to yet.
const GET_CODEX: &str = "Suno connects through Codex, which was not found on this computer. Get Codex first.";

/// Codex lists Suno without tools when it cannot open the server, whatever the cause: no network
/// and a refused sign-in look the same from here.
const UNREACHABLE: &str = "unreachable";

fn opened(tools: &V) -> R<()> {
    if tools.as_object().is_none_or(|tools| tools.is_empty()) {
        return Err(UNREACHABLE.into());
    }
    Ok(())
}

/// Why the Suno account could not be read, each with its own next step.
fn account_refused(error: &str) -> V {
    let (code, message) = match error {
        "login" => ("sign_in_required", "Sign in to Suno and check the account again."),
        "Unavailable" | "access_denied" => ("access_denied", "Check Suno account permissions in Codex."),
        UNREACHABLE => {
            (UNREACHABLE, "Suno did not answer. Check your connection first. If you are online, sign in to Suno again.")
        }
        "quota_exhausted" => ("quota_exhausted", "Check the Suno usage limit before continuing."),
        "Suno unavailable" => ("provider_missing", "Connect Suno in Codex and check the account again."),
        e if no_codex(e) => ("provider_missing", GET_CODEX),
        _ => ("account_unknown", "Could not verify Suno usage. Check the Codex connection."),
    };
    json!({"ok":false,"code":code,"message":message,"needs_login":code=="sign_in_required"})
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(96).collect()
}
fn uid(v: &V) -> R<String> {
    Ok(Uuid::parse_str(v.as_str().ok_or("Missing ID")?)?.to_string())
}
// Suno returns stemgrp_<uuid> for new splits. Older journals store bare UUIDs.
fn stem_group_id(value: &str) -> R<String> {
    if let Some(id) = value.strip_prefix("stemgrp_") {
        return Ok(format!("stemgrp_{}", Uuid::parse_str(id)?));
    }
    Ok(Uuid::parse_str(value)?.to_string())
}
fn cached_format(id: &str, format: Option<&str>) -> Option<PathBuf> {
    cached_in(&home().ok()?, id, format)
}
fn cached_in(root: &Path, id: &str, format: Option<&str>) -> Option<PathBuf> {
    let root = root.join("Suno");
    let dir = root.join(Uuid::parse_str(id).ok()?.to_string());
    if root.is_symlink()
        || dir.is_symlink()
        || dir.canonicalize().ok()?.parent() != Some(root.canonicalize().ok()?.as_path())
    {
        return None;
    }
    // Stable across directory enumerations. Prefer WAV for auto, but never substitute
    // another codec for an explicit request. Skip broken and symlinked entries.
    let mut files = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter_map(|p| {
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            if !matches!(ext.as_str(), "wav" | "mp3") || format.is_some_and(|fmt| fmt != ext) {
                return None;
            }
            Some((ext != "wav", p))
        })
        .collect::<Vec<_>>();
    files.sort();
    files.into_iter().map(|(_, path)| path).find(|path| {
        path.symlink_metadata().is_ok_and(|m| m.is_file() && (45..=400_000_000).contains(&m.len()))
            && audio::inspect(&mut json!({}), path, path.extension().and_then(|x| x.to_str())).is_ok()
    })
}
fn take(name: &str) -> &str {
    if let Some((title, part)) = name.rsplit_once('-')
        && matches!(
            part.to_ascii_lowercase().as_str(),
            "backing_vocals"
                | "backing vocals"
                | "vocals"
                | "instrumental"
                | "drums"
                | "bass"
                | "guitar"
                | "keyboard"
                | "percussion"
                | "strings"
                | "synth"
                | "fx"
                | "brass"
                | "woodwinds"
        )
    {
        return title.trim();
    }
    "Full mixes"
}
fn files() -> R<V> {
    Ok(inventory::list(&home()?))
}
fn prompt(v: &V) -> R<&str> {
    let text = v["prompt"].as_str().unwrap_or("").trim();
    if text.is_empty() || text.chars().count() > 4000 {
        return Err("Invalid prompt".into());
    }
    Ok(text)
}
fn music(r: impl Read) -> R<Vec<u8>> {
    let mut parts = Vec::new();
    let mut done = false;
    for line in BufReader::new(r.take(64_000_000)).lines() {
        let line = line?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        if data.trim() == "[DONE]" {
            done = true;
            break;
        }
        let event: V = serde_json::from_str(data)?;
        if !event["error"].is_null() {
            return Err("Stream error".into());
        }
        for choice in event["choices"].as_array().into_iter().flatten() {
            if matches!(choice["finish_reason"].as_str(), Some("length" | "error" | "content_filter")) {
                return Err("Incomplete".into());
            }
            if let Some(p) = choice["delta"]["audio"]["data"].as_str() {
                parts.push(p.to_owned())
            }
        }
    }
    if !done {
        return Err("Truncated".into());
    }
    let raw = STANDARD.decode(parts.concat()).or_else(|_| {
        let mut bytes = vec![];
        for p in parts {
            STANDARD.decode_vec(p, &mut bytes)?;
        }
        Ok::<_, base64::DecodeError>(bytes)
    })?;
    if raw.len() < 1024 || !mp3(&raw) {
        return Err("Expected MP3".into());
    }
    Ok(raw)
}
fn mp3(b: &[u8]) -> bool {
    b.starts_with(b"ID3") || matches!(b,[255,n,..] if n&224==224)
}
fn publish(dir: &Path, name: &str, raw: &[u8]) -> R<PathBuf> {
    fs::create_dir_all(dir)?;
    let target = dir.join(name);
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(raw)?;
    tmp.flush()?;
    tmp.persist_noclobber(&target)?;
    Ok(target)
}
fn fetch(tool: &str, args: V) -> R<V> {
    let temp = tempfile::tempdir()?;
    let mut cmd = command(&binary("Codex")?);
    cmd.arg("app-server").current_dir(temp.path());
    let mut proc = rpc::Peer::new(cmd)?;
    proc.request(
        "initialize",
        json!({"clientInfo":{"name":"pressure_suno","version":"2.0"},"capabilities":{"experimentalApi":true}}),
    )?;
    proc.notify("initialized", json!({}))?;
    let servers = proc.request("mcpServerStatus/list", json!({"serverName":"suno"}))?;
    let server =
        servers["data"].as_array().and_then(|a| a.iter().find(|s| s["name"] == "suno")).ok_or("Suno unavailable")?;
    if server["authStatus"] == "notLoggedIn" {
        return Err("login".into());
    }
    opened(&server["tools"])?;
    schema::require(&server["tools"], tool, &args)?;
    let t = proc.request("thread/start", json!({"ephemeral":true,"sandbox":"read-only","approvalPolicy":"never"}))?;
    let r = proc.request(
        "mcpServer/tool/call",
        json!({"threadId":t["thread"]["id"],"server":"suno","tool":tool,"arguments":args}),
    )?;
    let mut data: V = if r["structuredContent"].is_object() {
        r["structuredContent"].clone()
    } else {
        serde_json::from_str(r["content"][0]["text"].as_str().ok_or("Bad response")?)?
    };
    if tool == "account-usage" && data.is_object() {
        data["tools"] = schema::available(&server["tools"])?;
    }
    if tool == "audio-download" && data["status"] == "requires_credit" {
        return Ok(data);
    }
    if tool == "audio-download"
        && matches!(
            data["reason"].as_str(),
            Some(
                "plan_required"
                    | "format_unsupported"
                    | "no_permission"
                    | "quota_exhausted"
                    | "daily_limit_exceeded"
                    | "rate_limited"
            )
        )
    {
        return Ok(data);
    }
    if r["isError"] == true {
        return Err(match data["code"].as_str().or_else(|| data["reason"].as_str()) {
            Some("unauthorized" | "unauthenticated" | "invalid_token") => "login",
            Some("no_permission" | "forbidden" | "permission_denied") => "access_denied",
            Some("quota_exhausted" | "daily_limit_exceeded" | "rate_limited") => "quota_exhausted",
            _ => "Suno refused",
        }
        .into());
    }
    Ok(data)
}
fn download(id: &str, format: Option<&str>) -> R<jobs::ResultData> {
    use jobs::ResultData;
    if let Some(p) = cached_format(id, format) {
        return Ok(ResultData::Cached(p));
    }
    prepare(&home()?, id, format, fetch, transfer)
}
// One complete response from a provider file host. Never follows a redirect.
fn transfer(url: &str) -> R<Vec<u8>> {
    let response = http().get(url).call()?;
    let len = response.headers().get("content-length").ok_or("Size unknown")?.to_str()?.parse::<u64>()?;
    if response.status().as_u16() != 200 || !(45..=400_000_000).contains(&len) {
        return Err("Bad file".into());
    }
    let mut raw = Vec::new();
    response.into_body().into_reader().take(len + 1).read_to_end(&mut raw)?;
    if raw.len() as u64 != len {
        return Err("Incomplete audio".into());
    }
    Ok(raw)
}
fn prepare(
    root: &Path,
    id: &str,
    format: Option<&str>,
    mut read: impl FnMut(&str, V) -> R<V>,
    get: impl FnOnce(&str) -> R<Vec<u8>>,
) -> R<jobs::ResultData> {
    use jobs::ResultData;
    let song = read("audio-retrieve", json!({"id":id}))?;
    if song["status"] != "complete" {
        return Err("Not ready".into());
    }
    for fmt in ["wav", "mp3"].into_iter().filter(|f| format.is_none_or(|fmt| *f == fmt)) {
        let data = read("audio-download", json!({"id":id,"format":fmt}))?;
        if data["status"] == "requires_credit" {
            if play::paid_before(root, id) {
                return Ok(ResultData::Blocked(
                    "check_download",
                    "An unlock is already recorded. Check the Suno account or use a local export. No credit used.",
                ));
            }
            return Ok(ResultData::Blocked(
                "audio_locked",
                "One download credit unlocks the song and its stems in Suno. No credit used.",
            ));
        }
        if data["status"] == "processing" {
            return Ok(ResultData::Failed("Audio is still being prepared by Suno."));
        }
        match data["reason"].as_str() {
            Some("plan_required" | "format_unsupported") if format.is_none() && fmt == "wav" => continue,
            Some("plan_required" | "format_unsupported") => {
                return Ok(ResultData::Blocked(
                    "format_unavailable",
                    if fmt == "wav" {
                        "Suno does not offer this song as WAV on this plan. No MP3 was used instead."
                    } else {
                        "Suno does not offer this song as MP3 on this plan. No WAV was used instead."
                    },
                ));
            }
            Some("no_permission") => {
                return Ok(ResultData::Blocked("access_denied", "This account cannot download the song."));
            }
            Some("quota_exhausted" | "daily_limit_exceeded" | "rate_limited") => {
                return Ok(ResultData::Blocked("quota_exhausted", "Suno download limit reached."));
            }
            _ => {}
        }
        if data["status"] != "ok" || data["format"] != fmt {
            return Err("Refused".into());
        }
        let url = data["url"].as_str().ok_or("No URL")?;
        if !["https://suno-data-uploads.s3.amazonaws.com/", "https://cdn1.suno.ai/", "https://cdn1.suno.com/"]
            .iter()
            .any(|h| url.starts_with(h))
        {
            return Err("Unexpected host".into());
        }
        let raw = get(url)?;
        if if fmt == "wav" { !raw.starts_with(b"RIFF") || raw.get(8..12) != Some(b"WAVE") } else { !mp3(&raw) } {
            return Err("Incomplete audio".into());
        }
        let title = clean(song["title"].as_str().unwrap_or("Untitled"))
            .replace(|c: char| !c.is_alphanumeric() && !" ._-()".contains(c), "_");
        let root = root.join("Suno");
        let dir = root.join(id);
        fs::create_dir_all(&dir)?;
        if root.is_symlink() || dir.is_symlink() || dir.canonicalize()?.parent() != Some(root.canonicalize()?.as_path())
        {
            return Err("Bad folder".into());
        }
        browser::remember_details(&dir, &song);
        cover::cache(&dir, &song, Duration::from_secs(2));
        return Ok(ResultData::Audio(dir.join(format!("Suno - {title}.{fmt}")), raw));
    }
    Err("No format".into())
}
pub fn dispatch(v: &V) -> R<V> {
    let root = home()?;
    match v["op"].as_str().unwrap_or_default() {
        "studio_files" | "studio_takes" => files(),
        "suno_video_models" => visuals::models(v, &fetch("visuals-models", json!({}))?),
        "generation_quote" => jobs::preview(&root, v, fetch),
        "generation_validate" => Ok(create::validate(v)),
        "studio_save_draft" | "studio_load_draft" | "studio_save_preset" | "studio_load_preset" => {
            create::local(&root, v)
        }
        "studio_collect" => Ok(collect::dispatch(&root, v)),
        "generation_submit" | "generation_cancel" | "generation_status" | "generation_list" => jobs::dispatch(&root, v),
        "studio_lyria_draft" => {
            let id = Uuid::new_v4();
            publish(&root.join("Drafts"), &format!("{id}.txt"), prompt(v)?.as_bytes())?;
            Ok(json!({"id":id.to_string(),"sent":false,"review":"Generation > Load latest MCP draft"}))
        }
        "studio_draft" => {
            let p = fs::read_dir(root.join("Drafts"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    !p.is_symlink()
                        && p.extension().is_some_and(|e| e == "txt")
                        && p.metadata().is_ok_and(|m| m.len() <= 16000)
                })
                .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
            if let Some(p) = p {
                Ok(json!({"ok":true,"message":"Review this draft before generating.","draft":fs::read_to_string(p)?}))
            } else {
                Ok(json!({"ok":false,"message":"No drafts yet."}))
            }
        }
        "suno_login" | "suno_status" => {
            if v["op"] == "suno_login" {
                let codex = match binary("Codex") {
                    Ok(path) => path,
                    Err(e) => return Ok(account_refused(&e.to_string())),
                };
                if let Err(reason) = setup::connect_suno(&codex) {
                    let message = match reason {
                        "changed" => {
                            "A different or disabled Suno connection already exists in Codex. Review it in Codex settings. Nothing was replaced."
                        }
                        "timeout" => {
                            "Sign-in timed out. Check your Suno plan first. If still disconnected, choose Connect again and finish in your browser."
                        }
                        "login" => {
                            "Codex could not complete Suno sign-in. Open Codex, check your sign-in and allow the browser to open, then try again."
                        }
                        _ => {
                            "Could not add Suno. Check that Codex is up to date and its settings are writable, then try Connect again."
                        }
                    };
                    let code = if reason == "changed" {
                        "connection_changed"
                    } else if reason == "setup" {
                        "provider_missing"
                    } else {
                        "sign_in_required"
                    };
                    return Ok(
                        json!({"ok":false,"code":code,"message":message,"needs_login":code=="sign_in_required"}),
                    );
                }
            }
            let data = match fetch("account-usage", json!({})) {
                Ok(data) if data["suno_account"].is_object() => data,
                Ok(_) => return Ok(account_refused("")),
                Err(e) => return Ok(account_refused(&e.to_string())),
            };
            // Pricing can be unavailable even when usage succeeds. Never infer song prices
            // from sound effects or carry forward a quote from a previous account.
            let costs = if data["tools"].as_array().is_some_and(|tools| tools.iter().any(|t| t == "audio-costs")) {
                fetch("audio-costs", json!({})).unwrap_or(V::Null)
            } else {
                V::Null
            };
            let a = &data["suno_account"];
            let stems = data["features"].as_array().is_some_and(|items| items.iter().any(|i| i == "generate.stems"));
            let amount = |key: &str| a[key].as_u64().map_or_else(|| "–".to_owned(), |v| v.to_string());
            Ok(json!({
                "ok":true,
                "message":format!("{} · {} credits · {} downloads · {} visuals",a["plan"]["name"].as_str().unwrap_or("Suno"),
                    amount("credits_remaining"), amount("download_credits_remaining"), amount("visuals_credits_remaining")),
                "plan":a["plan"]["name"], "stems":stems, "features":data["features"], "tools":data["tools"],
                "allowed_models":data["allowed_models"], "credits":a["credits_remaining"],
                "downloads":a["download_credits_remaining"], "visuals":a["visuals_credits_remaining"], "costs":costs
            }))
        }
        "lyria_key" => Ok(json!({"ok":true,"configured":key().is_ok(),"writing":writing::capabilities()})),
        "suno_costs" => Ok(json!({"ok":true,"costs":fetch("audio-costs",json!({}))?})),
        "suno_thumbnail" => cover::thumbnail(v),
        "suno_catalog" => manage::catalog(v, fetch),
        "suno_review_change" | "suno_apply_change" => manage::change(&root, v, fetch),
        "suno_library" => browser::list(&root, v, fetch),
        "suno_unlock_mp3" => play::unlock(&root, v, fetch, transfer),
        "suno_local_copy" => play::local_copy(&root, v),
        "suno_play" => play::play(&root, v, fetch, transfer),
        "suno_import" => {
            let audio_id = uid(&v["audio_id"])?;
            let mut response = jobs::dispatch(
                &root,
                &json!({"op":"generation_submit","provider":"suno",
                "confirmed":true,"format":v["format"],"audio_id":audio_id,"id":Uuid::new_v4().to_string()}),
            )?;
            response["id"] = json!(audio_id);
            response["ok"] = json!(response["state"] == "complete");
            Ok(response)
        }
        "suno_analysis" | "suno_alignment" | "suno_listen" | "suno_listen_wait" => insight::read(v, fetch),
        "studio_group" | "suno_stems" => {
            let group = stem_group_id(v["group_id"].as_str().ok_or("Missing group ID")?)?;
            let source = uid(&v["audio_id"])?;
            let data = fetch("audio-stems-retrieve", json!({"id":source,"group_id":group}))?;
            browser::group(&root, &source, &group, &data)
        }
        _ => Err("Unknown operation".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn without_codex_every_suno_answer_says_to_get_it() {
        // What `binary` says on a computer without Codex.
        let error = "Could not find codex on PATH or in standard install folders.";
        for reply in [account_refused(error), play::explain(error, "Could not read this Suno page. Try again.")] {
            assert_eq!((&reply["ok"], &reply["code"]), (&json!(false), &json!("provider_missing")));
            assert_eq!((&reply["message"], &reply["needs_login"]), (&json!(GET_CODEX), &json!(false)));
        }
        for (error, code) in [
            ("login", "sign_in_required"),
            ("Suno unavailable", "provider_missing"),
            ("quota_exhausted", "quota_exhausted"),
            ("unreachable", "unreachable"),
            ("Unavailable", "access_denied"),
            ("Could not find claude on PATH or in standard install folders.", "account_unknown"),
            ("dropped", "account_unknown"),
        ] {
            assert_eq!(account_refused(error)["code"], code, "{error}");
        }
    }
    #[test]
    fn a_server_without_tools_did_not_open() {
        for tools in [json!({}), V::Null] {
            let error = opened(&tools).unwrap_err().to_string();
            let reply = account_refused(&error);
            assert_eq!((&reply["code"], &reply["needs_login"]), (&json!("unreachable"), &json!(false)));
            assert!(reply["message"].as_str().is_some_and(|m| m.contains("connection") && m.contains("sign in")));
        }
        // Tools without the one that was asked for is a question of permission.
        assert!(opened(&json!({"audio-list":{}})).is_ok());
    }
    #[test]
    fn original_takes() {
        assert_ne!(take("Bring It A1-drums"), take("Bring It A2-drums"));
        assert_eq!(take("Bring It A1-backing_vocals"), "Bring It A1");
        assert_eq!(take("Song"), "Full mixes");
    }
    #[test]
    fn preparation_never_unlocks_or_substitutes_an_explicit_format() {
        for fmt in [None, Some("wav"), Some("mp3")] {
            let mut formats = vec![];
            let result = prepare(
                Path::new("unused"),
                "fixture",
                fmt,
                |tool, args| {
                    if tool == "audio-retrieve" {
                        return Ok(json!({"status":"complete"}));
                    }
                    assert_eq!(tool, "audio-download");
                    assert!(args.get("confirm").is_none());
                    formats.push(args["format"].clone());
                    if args["format"] == "wav" {
                        return Ok(json!({"reason":"plan_required"}));
                    }
                    Ok(json!({"status":"requires_credit"}))
                },
                |_| panic!("locked audio was fetched"),
            )
            .unwrap();
            let jobs::ResultData::Blocked(code, reason) = result else { panic!("unexpected preparation") };
            assert_eq!(reason.contains("credit"), fmt != Some("wav"));
            assert_eq!(code, if fmt == Some("wav") { "format_unavailable" } else { "audio_locked" });
            assert_eq!(json!(formats), fmt.map_or_else(|| json!(["wav", "mp3"]), |f| json!([f])));
        }
    }
    #[test]
    fn transfer_takes_only_one_whole_response() {
        use std::net::TcpListener;
        let body = [7u8; 100];
        for (head, sent, whole) in [
            ("HTTP/1.1 200 OK\r\nContent-Length: 100", 100, true),
            ("HTTP/1.1 200 OK\r\nContent-Length: 100", 60, false),
            ("HTTP/1.1 200 OK", 100, false),
            ("HTTP/1.1 302 Found\r\nLocation: http://example.invalid/\r\nContent-Length: 100", 100, false),
            ("HTTP/1.1 403 Forbidden\r\nContent-Length: 100", 100, false),
        ] {
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/song.mp3", server.local_addr().unwrap());
            let served = std::thread::spawn(move || {
                let (mut peer, _) = server.accept().unwrap();
                for line in BufReader::new(peer.try_clone().unwrap()).lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                write!(peer, "{head}\r\nConnection: close\r\n\r\n").unwrap();
                peer.write_all(&body[..sent]).unwrap();
            });
            let result = transfer(&url);
            served.join().unwrap();
            assert_eq!(result.is_ok(), whole, "{head} {sent}");
            if whole {
                assert_eq!(result.unwrap(), body);
            }
        }
    }
    #[test]
    fn no_spend() {
        assert!(jobs::request(&json!({"provider":"lyria","confirmed":1})).is_err());
        assert!(music(&b"data: {}"[..]).is_err());
        assert!(uid(&json!("../file")).is_err());
    }
}
