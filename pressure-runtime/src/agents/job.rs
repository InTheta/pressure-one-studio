// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Public progress and cancellation live outside the private MCP scope and journal.
use super::*;

#[derive(Clone)]
pub(super) struct Job(PathBuf);

impl Job {
    pub fn open(v: &V) -> R<Self> {
        let path = PathBuf::from(v["job_dir"].as_str().ok_or("Missing task directory")?);
        let id = v["request_id"].as_str().ok_or("Missing request ID")?;
        let root = env::temp_dir();
        if id.len() != 32
            || !id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || !path.is_absolute()
            || path != root.join(format!("pressure-task-{id}"))
            || !path.symlink_metadata()?.is_dir()
            || path.canonicalize()? != root.canonicalize()?.join(format!("pressure-task-{id}"))
        {
            return Err("Invalid task directory".into());
        }
        Ok(Self(path))
    }
    pub fn cancelled(&self) -> bool {
        !self.0.is_dir() || self.0.join("cancel").try_exists().unwrap_or(true)
    }
    pub fn progress(&self, state: &str) -> R<()> {
        let name = self.0.file_name().ok_or("Missing job path")?;
        if !self.0.symlink_metadata()?.is_dir() || self.0.canonicalize()? != env::temp_dir().canonicalize()?.join(name)
        {
            return Err("Task path changed".into());
        }
        // Never open an existing progress file for writing. Replace the directory entry.
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(state.as_bytes())?;
        file.persist(self.0.join("progress"))?;
        Ok(())
    }
}

pub(super) fn report(v: &V, base: &Path, cancelled: bool, result: R<String>) -> V {
    let raw = fs::read_to_string(base.join("actions"));
    let mut bad = base.join("failed").exists() || base.join("pending").exists() || !base.join("read").exists();
    // A journal that cannot be read may hold an edit that ran.
    let mut lost = false;
    let mut records = Vec::new();
    match raw {
        Ok(text) => {
            for line in text.lines() {
                match serde_json::from_str::<V>(line) {
                    Ok(item) => {
                        bad |= !matches!(item["outcome"].as_str(), Some("verified" | "acknowledged"))
                            || !item["id"].is_string()
                            || !item["before"].as_array().is_some_and(|rows| !rows.is_empty())
                            || item["before"].as_array().map(Vec::len) != item["after"].as_array().map(Vec::len)
                            || ["request_id", "provider", "project"].iter().any(|&key| item[key] != v[key]);
                        records.push(item);
                    }
                    Err(_) => lost = true,
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => lost = true,
    }
    bad |= lost;
    let pending = base.join("pending");
    if pending.exists() {
        let mut entry = fs::read(&pending)
            .ok()
            .and_then(|raw| serde_json::from_slice::<V>(&raw).ok())
            .filter(V::is_object)
            .unwrap_or_else(|| json!({}));
        entry["outcome"] = json!("uncertain");
        records.push(entry);
    }
    let concurrent = base.join("concurrent").exists() || records.iter().any(|r| r["outcome"] == "concurrent");
    bad |= concurrent;
    let error = result.as_ref().err().map(|e| cause::provider(&e.to_string()));
    let answer = result.ok().and_then(|raw| model_json(&raw).ok()).filter(V::is_object);
    let note = answer.as_ref().map(cause::note).unwrap_or_default();
    let complete =
        answer.as_ref().is_some_and(|a| a["complete"] == true && a["count"].as_u64() == Some(records.len() as u64));
    let verified = records.iter().filter(|r| r["outcome"] == "verified").count();
    let acknowledged = records.iter().filter(|r| r["outcome"] == "acknowledged").count();
    let edits = if verified == 1 { "edit" } else { "edits" };
    // An edit to the value a target already had is verified, but it is not a change.
    let changed = records.iter().filter(|r| r["outcome"] == "verified" && moved(r)).count();
    let (stopped, refused) = cause::recorded(base).unwrap_or_default();
    // The earliest step that did not happen says what the user can do about it.
    let mut cause = if cancelled {
        "cancelled"
    } else if !stopped.is_empty() {
        &stopped
    } else if concurrent {
        "changed"
    } else if let Some(error) = error {
        error
    } else if !base.join("read").exists() {
        if base.join("listed").exists() { "unused" } else { "discovery" }
    } else {
        match &answer {
            None => "answer",
            Some(_) if !records.is_empty() => "",
            Some(a) if a["count"].as_u64().is_some_and(|n| n > 0) => "unconfirmed",
            Some(a) if a["complete"] == true => "unchanged",
            Some(_) => "declined",
        }
    };
    let said = if note.is_empty() {
        String::new()
    } else {
        format!(" {} said: {note}", v["provider"].as_str().unwrap_or("The agent"))
    };
    let why = match cause {
        "" => String::new(),
        "blocked" if !refused.is_empty() => format!(" {} ({refused})", cause::explain(cause)),
        _ => format!(" {}", cause::explain(cause)),
    };
    let (status, message) = if cancelled {
        (
            "cancelled",
            format!("Cancelled. {verified} verified {edits} retained. Check any uncertain edits before retrying."),
        )
    } else if !bad && complete && !records.is_empty() {
        if acknowledged > 0 {
            (
                "acknowledged",
                format!(
                    "Editor accepted {acknowledged} individually approved actions. {verified} edits independently verified. Check the results.{said}"
                ),
            )
        } else if changed == 0 {
            cause = "unchanged";
            ("complete", format!("{}{said}", cause::explain(cause)))
        } else {
            ("complete", format!("{verified} {edits} verified against the project."))
        }
    } else if records.is_empty() && !bad && matches!(cause, "declined" | "unchanged") {
        ("read_only", format!("No edits were made.{why}{said}"))
    } else if lost || !records.is_empty() {
        (
            "partial",
            format!("Task incomplete. {verified} {edits} verified.{why}{said} Inspect the project before retrying."),
        )
    } else {
        ("failed", format!("No edits were made.{why}{said}"))
    };
    let mut actions = records.iter().map(receipt::line).collect::<Vec<_>>().join("\n");
    if concurrent {
        actions
            .push_str("\nConcurrent changes detected outside the requested edit. Check the project before continuing.");
    }
    let reads: Vec<V> = fs::read_to_string(base.join("reads"))
        .unwrap_or_default()
        .lines()
        .take(128)
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    json!({"reads":reads,"status":status,"cause":cause,"message":message,"actions":actions,"ok":status=="complete","receipts":records,
        "provider":v["provider"],"project":v["project"],"request_id":v["request_id"]})
}

/// Whether any value of a journaled edit is different from the one before it.
fn moved(record: &V) -> bool {
    let values =
        |key: &str| record[key].as_array().map(|rows| rows.iter().map(|r| r["value"].clone()).collect::<Vec<_>>());
    values("before") != values("after")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_direct_random_temp_children_are_allowed() -> R<()> {
        let id = Uuid::new_v4().simple().to_string();
        let path = env::temp_dir().join(format!("pressure-task-{id}"));
        fs::create_dir(&path)?;
        let v = json!({"request_id":id,"job_dir":path});
        let job = Job::open(&v)?;
        job.progress("Reading")?;
        assert_eq!(fs::read_to_string(path.join("progress"))?, "Reading");
        fs::write(path.join("cancel"), "")?;
        assert!(job.cancelled());
        assert!(Job::open(&json!({"request_id":id,"job_dir":path.join("nested")})).is_err());
        assert!(Job::open(&json!({"request_id":"../escape","job_dir":path})).is_err());
        fs::remove_dir_all(path)?;
        Ok(())
    }
    #[test]
    fn incomplete_cancelled_or_unreadable_tasks_cannot_claim_success() -> R<()> {
        let d = tempfile::tempdir()?;
        let base = d.path();
        let response =
            |cancelled| report(&json!({}), base, cancelled, Ok(json!({"complete":true,"count":1}).to_string()));
        fs::write(base.join("read"), "1")?;
        fs::write(
            base.join("actions"),
            json!({"id":"track.setMute","outcome":"verified","before":[{"value":false}],"after":[{"value":true}]})
                .to_string(),
        )?;
        assert_eq!(response(false)["ok"], true);
        assert_eq!(response(true)["status"], "cancelled");
        assert_eq!(
            report(&json!({}), base, false, Ok(json!({"complete":true,"count":2}).to_string()))["status"],
            "partial"
        );
        assert_eq!(report(&json!({}), base, false, Ok("Done".into()))["status"], "partial");
        fs::write(base.join("pending"), "{}")?;
        assert_eq!(response(false)["status"], "partial");
        assert_eq!(response(true)["receipts"][1]["outcome"], "uncertain");
        fs::remove_file(base.join("pending"))?;
        fs::write(base.join("failed"), "1")?;
        assert_eq!(response(false)["ok"], false);
        fs::write(base.join("actions"), "{")?;
        let unreadable = response(false);
        assert_eq!(unreadable["status"], "partial");
        assert!(!unreadable["message"].as_str().unwrap_or_default().contains("No edits"));
        Ok(())
    }
    #[test]
    fn each_way_to_make_no_edit_has_its_own_cause() -> R<()> {
        let provider = json!({"provider":"Codex"});
        let ended = |files: &[&str], result: R<String>| -> R<(V, V, String)> {
            let d = tempfile::tempdir()?;
            for name in files {
                match name.split_once('=') {
                    Some((cause, command)) => cause::record(d.path(), cause, command)?,
                    None => fs::write(d.path().join(name), "1")?,
                }
            }
            let r = report(&provider, d.path(), false, result);
            assert_eq!(r["ok"], false);
            Ok((r["status"].clone(), r["cause"].clone(), r["message"].as_str().unwrap_or_default().to_owned()))
        };
        let says = |complete: bool, count: u32| {
            Ok(json!({"complete":complete,"count":count,"note":"No \u{202e}command\n for that."}).to_string())
        };
        let both = ["listed", "read"];
        for (files, result, status, cause) in [
            (&[][..], says(false, 0), "failed", "discovery"),
            (&["listed"][..], says(true, 0), "failed", "unused"),
            (&["listed", "permission="][..], says(false, 0), "failed", "permission"),
            (&["listed", "read", "blocked=track.delete"][..], says(false, 0), "failed", "blocked"),
            (&both[..], says(false, 0), "read_only", "declined"),
            (&both[..], says(true, 0), "read_only", "unchanged"),
            (&both[..], says(true, 3), "failed", "unconfirmed"),
            (&both[..], Ok("Done".into()), "failed", "answer"),
            (&both[..], Err("Provider timeout".into()), "failed", "timeout"),
            (&[][..], Err(SIGNED_OUT.into()), "failed", "signin"),
            (&[][..], Err(r"C:\private\path".into()), "failed", "provider"),
        ] {
            let (got, why, message) = ended(files, result)?;
            assert_eq!((got, why), (json!(status), json!(cause)));
            assert!(message.starts_with("No edits were made.") && !message.contains("private"), "{message}");
            assert_eq!(message.contains("(track.delete)"), cause == "blocked", "{message}");
            if cause == "declined" {
                assert!(message.ends_with("Codex said: No command for that."), "{message}");
            }
        }
        Ok(())
    }
    #[test]
    fn an_edit_to_the_same_value_is_reported_as_no_change() -> R<()> {
        let d = tempfile::tempdir()?;
        fs::write(d.path().join("read"), "1")?;
        let row = |value: &str| json!([{"value":value}]);
        let mut item =
            json!({"id":"track.setColor","outcome":"verified","before":row("#112233"),"after":row("#112233")});
        let answer = || Ok(json!({"complete":true,"count":1}).to_string());
        fs::write(d.path().join("actions"), item.to_string())?;
        let same = report(&json!({}), d.path(), false, answer());
        assert_eq!((&same["status"], &same["cause"]), (&json!("complete"), &json!("unchanged")));
        item["after"] = row("#445566");
        fs::write(d.path().join("actions"), item.to_string())?;
        let changed = report(&json!({}), d.path(), false, answer());
        assert_eq!((&changed["status"], &changed["cause"]), (&json!("complete"), &json!("")));
        Ok(())
    }
}
