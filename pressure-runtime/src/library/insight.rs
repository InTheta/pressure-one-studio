// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

pub(super) fn read(v: &V, call: impl FnOnce(&str, V) -> R<V>) -> R<V> {
    let waiting = v["op"] == "suno_listen_wait";
    let id = if waiting {
        create::provider_id(&v["listen_id"]).ok_or("Invalid listen ID")?.to_owned()
    } else {
        uid(&v["audio_id"])?
    };
    let mut args = json!({"id":id});
    let (tool, fields): (_, &[&str]) = match v["op"].as_str() {
        Some("suno_analysis") => {
            ("audio-analysis", &["status", "bpm", "key", "time_signature", "sections", "duration_s", "terms", "labels"])
        }
        Some("suno_alignment") => ("audio-lyrics-alignment", &["status", "words"]),
        Some("suno_listen") => {
            let question = v["question"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().count() <= 2000 && !s.contains('\0'))
                .ok_or("Enter a question of up to 2000 characters.")?;
            args["question"] = json!(question);
            ("audio-listen", &[])
        }
        Some("suno_listen_wait") => ("audio-listen-wait", &[]),
        _ => return Err("Invalid read".into()),
    };
    let result = call(tool, args)?;
    if !fields.is_empty() {
        let mut data = json!({});
        for field in fields {
            data[*field] = result[*field].clone();
        }
        return Ok(json!({"ok":true,"data":data}));
    }
    let listen_id = if waiting && result.get("id").is_none() {
        &id
    } else {
        create::provider_id(&result["id"]).ok_or("Missing listen ID")?
    };
    if waiting && listen_id != id {
        return Err("Wrong listen ID".into());
    }
    let (message, answer) = match result["status"].as_str() {
        Some("processing") => ("Suno is listening. Check the same question again.", None),
        Some("complete") => (
            "Answer ready.",
            Some(
                result["answer"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty() && s.len() <= 128 * 1024)
                    .ok_or("Missing answer")?,
            ),
        ),
        Some("error") => ("Suno could not answer this question.", None),
        _ => return Err("Unknown listen status".into()),
    };
    Ok(
        json!({"ok":result["status"]!="error","message":message,"listen_id":listen_id,"status":result["status"],"answer":answer}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn question_and_followup_are_separate_and_scoped() {
        let audio = Uuid::new_v4().to_string();
        let mut v = json!({"op":"suno_listen","audio_id":audio,"upload_path":"private"});
        assert!(read(&v, |_, _| panic!()).is_err());
        v["question"] = json!(" Describe the rhythm ");
        let r = read(&v, |tool, args| {
            assert_eq!(tool, "audio-listen");
            assert_eq!(args, json!({"id":audio,"question":"Describe the rhythm"}));
            Ok(json!({"id":"q_1","status":"processing"}))
        })
        .unwrap();
        let wait = json!({"op":"suno_listen_wait","listen_id":r["listen_id"]});
        let a = read(&wait, |tool, args| {
            assert_eq!(tool, "audio-listen-wait");
            assert_eq!(args, json!({"id":"q_1"}));
            Ok(json!({"status":"complete","answer":"Syncopated","secret":true}))
        })
        .unwrap();
        assert_eq!(a["answer"], "Syncopated");
        assert!(a.get("secret").is_none());
        assert!(read(&wait, |_, _| Ok(json!({"id":"other","status":"processing"}))).is_err());
        for (op, name, key) in
            [("suno_analysis", "audio-analysis", "labels"), ("suno_alignment", "audio-lyrics-alignment", "words")]
        {
            v["op"] = json!(op);
            let a = read(&v, |tool, args| {
                assert_eq!(tool, name);
                assert_eq!(args, json!({"id":audio}));
                Ok(json!({"status":"complete",key:[],"private":"hidden"}))
            })
            .unwrap();
            assert_eq!(a["data"][key], json!([]));
            assert!(!a.to_string().contains("hidden"));
        }
    }
}
