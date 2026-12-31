// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! A native editor decision extends one live task by one exact action. No decision
//! travels through model input, model output, a public grant file or command arguments.
use super::*;

pub(super) fn extend(tools: &mut V) {
    let string = json!({"type":"string"});
    let number = json!({"type":"number"});
    let target = json!({"anyOf":[{"type":"integer"},{"type":"string"}]});
    let more = json!([
        {"name":"audio_listen","description":"Share an excerpt only if requested. Requires separate approval and editor audio sharing.","inputSchema":{"type":"object","properties":{"recent":{"type":"boolean"},"before":number,"track":target,"clip":target,"sample":string,"reference":string,"start":number,"seconds":number},"additionalProperties":false}},
        {"name":"project_render","description":"Render a WAV from this project in an allowed folder after approval.","inputSchema":{"type":"object","properties":{"output":string,"overwrite":{"type":"boolean"},"sample_rate":{"type":"integer"},"scene":{"type":"integer"},"seconds":number,"launches":{"type":"array","items":{"type":"object","properties":{"id":string,"at":number,"params":{"type":"object"}},"required":["id","at"],"additionalProperties":false}}},"required":["output"],"additionalProperties":false}},
        {"name":"project_open","description":"Unavailable while attached, as with external MCP. The person opens the project.","inputSchema":{"type":"object","properties":{"path":string},"required":["path"],"additionalProperties":false}}
    ]);
    if let (Some(dst), Some(src)) = (tools.as_array_mut(), more.as_array()) {
        dst.extend_from_slice(src)
    }
}

// Never accept a permit as a tool argument. The owned value is consumed by dispatch.
pub(super) struct Permit(V);

impl Session {
    pub(super) fn reviews_enabled(&self) -> bool {
        self.live()
            && self.scope["review_actions"] == true
            && self.scope["focus"].is_null()
            && self.scope["task_key"].as_str().is_some_and(|s| !s.is_empty())
            && matches!(self.scope["provider"].as_str(), Some("Codex" | "Claude Code"))
    }
    fn ask_once(&mut self, id: &str, params: &V) -> R<()> {
        if !self.reviews_enabled() || !self.read || !params.is_object() || params.to_string().len() > 8192 {
            return self.stop("blocked", id, "Outside review scope".into());
        }
        let ask = json!({"request_id":self.scope["request_id"],"key":self.scope["task_key"],"nonce":Uuid::new_v4().simple().to_string(),"action":id,"params":params});
        self.progress("Awaiting approval");
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(60) {
            self.check()?;
            let response = self.execute("studio.reviewTask", &ask)?;
            if response["allow"] == true {
                self.check()?;
                let current = self.snapshot()?;
                self.guard(&current)?;
                return Ok(());
            }
            if response["waiting"] != true {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        self.stop("permission", id, "Action declined or expired".into())
    }
    pub(super) fn review_step(&mut self, a: &V) -> R<Permit> {
        let id = a["id"].as_str().ok_or("Missing command")?;
        if !a.as_object().is_some_and(|m| m.keys().all(|k| matches!(k.as_str(), "id" | "params")))
            || id == "studio.reviewTask"
            || id.is_empty()
            || id.len() > 160
            || id.chars().any(char::is_control)
        {
            return self.stop("blocked", "", "Invalid command".into());
        }
        let list = self.peer.as_mut().ok_or("Missing peer")?.call("command_list", json!({"filter":id}))?;
        if !list
            .as_array()
            .is_some_and(|specs| specs.iter().any(|s| s["id"] == id && s.get("attached_restriction").is_none()))
        {
            return self.stop("blocked", id, "Command unavailable".into());
        }
        let empty = json!({});
        self.ask_once(id, a.get("params").unwrap_or(&empty))?;
        Ok(Permit(a.clone()))
    }
    pub(super) fn reviewed(&mut self, a: &V, permit: Permit) -> R<V> {
        if permit.0 != *a {
            return self.stop("blocked", "", "Changed action".into());
        }
        let empty = json!({});
        self.forward(a["id"].as_str().ok_or("Missing command")?, a.get("params").unwrap_or(&empty), false)
    }
    pub(super) fn review_tool(&mut self, name: &str, a: &V) -> R<V> {
        if a.get("project").is_some() || a.get("expected_target").is_some() {
            return self.stop("blocked", name, "Target supplied".into());
        }
        self.ask_once(name, a)?;
        self.forward(name, a, true)
    }
    fn forward(&mut self, id: &str, p: &V, tool: bool) -> R<V> {
        self.check()?;
        let current = self.snapshot()?;
        self.guard(&current)?;
        let log = self.base.join("actions");
        let mut audit = fs::OpenOptions::new().append(true).create(true).open(&log)?;
        let count = fs::read_to_string(&log)?.lines().count();
        if count >= 12 {
            return self.stop("limit", id, "Limit reached".into());
        }
        let pending = self.base.join("pending");
        let mut marker = fs::OpenOptions::new().write(true).create_new(true).open(&pending)?;
        let mut item = json!({"provider":self.scope["provider"],"request_id":self.scope["request_id"],"project":self.scope["project"],"id":id,"outcome":"uncertain","before":[{"name":"Approved action","parameter":id,"value":"allowed once"}]});
        writeln!(marker, "{item}")?;
        drop(marker);
        self.progress("Editing");
        self.check()?;
        let mut reply = if tool {
            let mut args = p.clone();
            args["expected_target"] = self.target();
            args["project"] = self.scope["project"].clone();
            let peer = self.peer.as_mut().ok_or("Missing peer")?;
            if id == "audio_listen" {
                let out = peer.request("tools/call", json!({"name":id,"arguments":args}))?;
                if out["isError"] == true || !out["content"].is_array() {
                    return Err("Audio sharing denied".into());
                }
                out
            } else {
                peer.call(id, args)?
            }
        } else {
            self.execute(id, p)?
        };
        self.progress("Verifying");
        self.check()?;
        self.previous = Some(self.snapshot()?);
        item["outcome"] = json!("acknowledged");
        item["after"] = json!([{"value":"editor returned success"}]);
        writeln!(audit, "{item}")?;
        audit.flush()?;
        fs::remove_file(pending)?;
        if id == "audio_listen" {
            return Ok(reply);
        }
        bridge::clean(&mut reply);
        Ok(
            json!({"result":reply,"calls":count+1,"acknowledged":true,"verification":"Check the result with a fresh read."}),
        )
    }
}
