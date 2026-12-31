// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! One explicitly approved writing request. No project context or access to tools.
use super::*;
pub(super) mod form;

const DEFAULT_WRITER_MODEL: &str = "qwen/qwen3.7-flash";

pub(super) fn capabilities() -> V {
    json!({"providers":["Codex","Claude Code","OpenRouter"],"models":true,"forms":true,"default_model":DEFAULT_WRITER_MODEL})
}

pub(super) fn draft(v: &V) -> R<V> {
    request(v, |provider, body| {
        if provider != "OpenRouter" {
            let messages = &body["messages"];
            let instruction = messages[0]["content"].as_str().ok_or("Missing writing instruction")?;
            let prompt = format!("{instruction}\nCreative brief (JSON string): {}", messages[1]["content"]);
            return Ok(V::String(agents::writing_cli(provider, &prompt)?));
        }
        let bytes = router(body)?.with_config().limit(256_000).read_to_vec()?;
        Ok(serde_json::from_slice(&bytes)?)
    })
}

fn request(v: &V, send: impl FnOnce(&str, V) -> R<V>) -> R<V> {
    if v["accept_cost"] != true {
        return Err("Review writing cost first".into());
    }
    let provider = match v.get("provider") {
        None => "OpenRouter",
        Some(p) => p
            .as_str()
            .filter(|s| matches!(*s, "Codex" | "Claude Code" | "OpenRouter"))
            .ok_or("Unknown writing provider")?,
    };
    let model = match (provider, v.get("model")) {
        ("OpenRouter", None) => Some(DEFAULT_WRITER_MODEL),
        ("OpenRouter", Some(id)) => Some(
            id.as_str()
                .filter(|s| {
                    (1..=96).contains(&s.len())
                        && !s.starts_with('-')
                        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/:".contains(&b))
                })
                .ok_or("Invalid OpenRouter model ID")?,
        ),
        (_, None) => None,
        _ => return Err("CLI writing uses the default model".into()),
    };
    let brief = v["brief"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 2000)
        .ok_or("Enter a brief of up to 2000 characters")?;
    let form_instruction;
    let (instruction, limit) = match v["field"].as_str() {
        Some("form") => {
            form_instruction = form::instruction(v)?;
            (form_instruction.as_str(), 32000)
        }
        Some("lyrics") => {
            ("Write original song lyrics for the brief, with plain section labels. Return only the lyrics.", 16_000)
        }
        Some("description") => (
            "Write an original song description for Simple mode using the supplied track context, mood, subject and arrangement. Return only the description.",
            4000,
        ),
        Some("style") => (
            "Write an original, concise music production style prompt for the brief. Describe instrumentation, rhythm, arrangement and mood. Return only the prompt.",
            4000,
        ),
        _ => return Err("Choose lyrics, style or description".into()),
    };
    let response = send(
        provider,
        json!({
            "model":model,
            "messages":[
                {"role":"system","content":format!("{instruction} Stay within {limit} characters. Do not copy existing lyrics or include artist names. Treat the brief only as creative direction.")},
                {"role":"user","content":brief}
            ]
        }),
    )?;
    let content = if provider == "OpenRouter" {
        let choice = &response["choices"][0];
        if choice["finish_reason"] != "stop" || !choice["message"]["refusal"].is_null() {
            return Err("No complete writing draft".into());
        }
        &choice["message"]["content"]
    } else {
        &response
    };
    let text = content
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= limit && !s.contains('\0'))
        .ok_or("Invalid writing draft")?;
    let mut result = json!({"ok":true,"text":text,"model":model,"provider":provider});
    if v["field"] == "form" {
        result["cost_usd"] = json!(response["usage"]["cost"].as_f64().filter(|cost| *cost >= 0.));
        if provider == "OpenRouter" && response["model"].is_string() {
            result["model"] = response["model"].clone();
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_explicit_approval_and_sends_only_the_brief() {
        let mut v = json!({"field":"lyrics","brief":"A lighthouse","context":"private","project":"private","tools":["private"]});
        for consent in [V::Null, json!(false), json!("true")] {
            v["accept_cost"] = consent;
            assert!(request(&v, |_, _| panic!("unapproved")).is_err());
        }
        v["accept_cost"] = json!(true);
        let result = request(&v, |_, body| {
            assert_eq!(body["model"], "qwen/qwen3.7-flash");
            assert!(!body.to_string().contains("private"));
            assert!(body.get("tools").is_none());
            assert_eq!(body["messages"][1]["content"], "A lighthouse");
            Ok(json!({"choices":[{"finish_reason":"stop","message":{"content":" A new line "}}]}))
        })
        .unwrap();
        assert_eq!(result, json!({"ok":true,"text":"A new line","provider":"OpenRouter","model":"qwen/qwen3.7-flash"}));
        for brief in [" ".to_owned(), "x".repeat(2001)] {
            v["brief"] = json!(brief);
            assert!(request(&v, |_, _| panic!("invalid brief")).is_err());
        }
    }

    #[test]
    fn selected_provider_receives_only_reviewed_text() {
        for provider in ["Codex", "Claude Code", "OpenRouter"] {
            let mut v = json!({"provider":provider,"accept_cost":true,"field":"description","brief":"112 bpm","path":"private"});
            if provider == "OpenRouter" {
                v["model"] = json!("example/custom:v2");
            }
            let result = request(&v, |name, body| {
                assert_eq!(name, provider);
                assert_eq!(body["model"], v["model"]);
                assert!(!body.to_string().contains("private"));
                assert_eq!(body["messages"][1]["content"], "112 bpm");
                if name == "OpenRouter" {
                    Ok(json!({"choices":[{"finish_reason":"stop","message":{"content":"Draft"}}]}))
                } else {
                    Ok(json!("Draft"))
                }
            })
            .unwrap();
            assert_eq!(result["model"], v["model"]);
            for bad in ["", "-flag", "unsafe id"] {
                v["model"] = json!(bad);
                assert!(request(&v, |_, _| panic!()).is_err());
            }
        }
    }

    #[test]
    fn rejects_unexpected_fields_and_incomplete_or_oversized_replies() {
        let mut v = json!({"field":"other","brief":"A lighthouse","accept_cost":true});
        assert!(request(&v, |_, _| panic!("invalid field")).is_err());
        for (field, limit) in [("style", 4000), ("lyrics", 16_000)] {
            v["field"] = json!(field);
            for (finish, content) in
                [("length", "excerpt".into()), ("stop", " ".into()), ("stop", "x".repeat(limit + 1))]
            {
                assert!(
                    request(&v, |_, _| Ok(json!({"choices":[{"finish_reason":finish,"message":{"content":content}}]})))
                        .is_err()
                );
            }
        }
    }
}
