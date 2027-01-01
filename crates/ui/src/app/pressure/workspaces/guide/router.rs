// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The OpenRouter key: how to make a safe one, saving it, its limit and expiry, and removing it.
//! Only the desktop worker receives the key, on its private input pipe.
use super::service::Ask;
use super::*;

#[derive(Default)]
pub(super) struct Router {
    value: String,
    /// The last save's outcome.
    saved: Option<bool>,
    /// What to do about a save that did not happen.
    refused: &'static str,
    /// The last `key status`.
    status: Option<Value>,
    /// Removing asks once more.
    confirm: bool,
    removed: Option<bool>,
}

/// The day of an ISO time, or the text as it is.
fn day(time: &str) -> &str {
    time.get(..10).unwrap_or(time)
}

/// Why a key was not saved, and what to do.
fn refusal(code: Option<&str>) -> &'static str {
    match code {
        Some("offline") => {
            "Not saved. OpenRouter checks a key first, and it could not be reached. Connect to the internet and try again."
        }
        Some("revoked_or_invalid") => {
            "Not saved. OpenRouter does not accept this key. It may be mistyped, deleted or expired. Create a new one."
        }
        Some("management_key") => {
            "Not saved. This is a management key, which can make other keys. Create an ordinary API key instead."
        }
        Some("limit_reached") => {
            "Not saved. This key has used up its spending limit. Raise the limit on OpenRouter or create another key."
        }
        Some("invalid_response") => "Not saved. OpenRouter gave an unexpected answer. Try again in a few minutes.",
        _ => "Not saved. Your system's credential store refused it. Unlock your keychain, then try again.",
    }
}

fn warned(v: &Value, id: &str) -> bool {
    v["warnings"].as_array().is_some_and(|w| w.iter().any(|x| x == id))
}

/// What a saved key's status says, a line each.
fn told(v: &Value) -> Vec<String> {
    if v["old"] == true {
        return vec!["This version cannot read the key's limit. Check it on OpenRouter.".into()];
    }
    if warned(v, "revoked_or_invalid") {
        return vec!["Warning: OpenRouter no longer accepts this key. Replace it below.".into()];
    }
    if warned(v, "management_key") {
        return vec![
            "Warning: this is a management key, which can make other keys. Replace it with an ordinary one.".into(),
        ];
    }
    if v["checked"] != true {
        return vec!["Saved. OpenRouter did not answer, so the limit and expiry are unknown.".into()];
    }
    let mut out = Vec::new();
    let money = |key: &str| v[key].as_f64().filter(|n| n.is_finite()).map(|n| format!("${n:.2}"));
    out.push(match (money("limit_usd"), money("remaining_usd")) {
        (Some(limit), left) => {
            let reset = v["reset"].as_str().map(|r| format!(", {r}")).unwrap_or_default();
            let left = left.map(|n| format!(" {n} left.")).unwrap_or_default();
            format!("Limit: {limit}{reset}.{left}")
        }
        _ => "Limit: none.".into(),
    });
    out.push(match v["expires_at"].as_str() {
        Some(time) => format!("Expires: {}.", day(time)),
        None => "Expires: never.".into(),
    });
    if warned(v, "limit_reached") {
        out.push("Warning: the limit is used up. Requests fail until it resets or you raise it on OpenRouter.".into());
    }
    if warned(v, "no_limit") || v["limit_usd"].is_null() {
        out.push("Warning: this key has no spending limit. Set a small monthly one on OpenRouter.".into());
    }
    if warned(v, "no_expiry") || v["expires_at"].is_null() {
        out.push("Warning: this key never expires. A key with an end date is safer.".into());
    }
    out
}

impl Router {
    /// Drops what was typed, from the field's undo history too.
    pub(super) fn clear(&mut self, ctx: &Context) {
        *self = Self::default();
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(egui::Id::unique("router-private-key")));
    }

    /// Whether the last change left a key stored.
    pub(super) fn saved_now(&self) -> bool {
        self.saved == Some(true)
    }

    /// Takes an answer. True when the stored key changed.
    pub(super) fn receive(&mut self, ask: &Ask, value: Value) -> bool {
        match ask {
            Ask::KeySave(_) => {
                self.saved = Some(value["saved"] == true);
                self.refused = refusal(value["refused"].as_str());
                self.removed = None;
                self.status = None;
                self.saved == Some(true)
            }
            Ask::KeyRemove => {
                self.removed = Some(value["saved"] == false);
                self.saved = None;
                self.status = Some(value);
                self.removed == Some(true)
            }
            Ask::KeyStatus => {
                self.status = Some(value);
                false
            }
            _ => false,
        }
    }

    /// Whether a key is stored, as far as the last answers say.
    fn stored(&self) -> bool {
        self.saved == Some(true)
            || self.status.as_ref().is_some_and(|v| v["saved"] == true || v["source"] == "environment")
    }

    /// Draws the page. What to ask the worker next, if anything.
    pub(super) fn show(&mut self, ui: &mut Ui, busy: Option<&Ask>, known_key: bool) -> Option<Ask> {
        let mut ask = None;
        ui.label("Lets agents use other models. OpenRouter bills each request. Codex and Claude do not need it.");
        let stored = self.stored() || (known_key && self.status.is_none() && self.removed != Some(true));
        // Once per visit and after each save: the limit is read, no model is called.
        if stored && self.status.is_none() && busy.is_none() {
            ask = Some(Ask::KeyStatus);
        }
        if stored {
            ui.separator();
            ui.strong(if self.saved == Some(true) { "Key saved on this computer" } else { "A key is saved" });
            match &self.status {
                Some(status) => {
                    for line in told(status) {
                        ui.label(line);
                    }
                }
                None => {
                    ui.label("Checking its limit…");
                }
            }
            if self.status.as_ref().is_some_and(|v| v["source"] == "environment") {
                ui.small("It comes from OPENROUTER_API_KEY, which Pressure One cannot remove.");
            } else if self.confirm {
                ui.label("Remove the key from this computer? It stays valid on OpenRouter until you delete it there.");
                ui.horizontal_wrapped(|ui| {
                    if click(ui, "Remove the key", busy.is_none()) {
                        self.confirm = false;
                        ask = Some(Ask::KeyRemove);
                    }
                    if click(ui, "Keep it", true) {
                        self.confirm = false;
                    }
                });
            } else if !self.status.as_ref().is_some_and(|v| v["old"] == true)
                && click(ui, "Remove key…", busy.is_none())
            {
                self.confirm = true;
            }
        }
        match self.removed {
            Some(true) => {
                ui.label("Key removed from this computer. Delete it on OpenRouter too if you no longer need it.");
            }
            Some(false) => {
                ui.label("The key could not be removed. Unlock your keychain and try again.");
            }
            None => {}
        }
        ui.separator();
        ui.strong(if stored { "Replace the key" } else { "Add a key" });
        ui.label("Make a key only for Pressure One, with a small monthly limit and an expiry date.");
        link(ui, "Create a key on OpenRouter ↗", OPENROUTER);
        let label = ui.label("API key");
        let field = egui::TextEdit::singleline(&mut self.value)
            .password(true)
            .id(egui::Id::unique("router-private-key"))
            .hint_text("sk-or-…")
            .desired_width(f32::INFINITY);
        let saving = matches!(busy, Some(Ask::KeySave(_)));
        let changed = ui.add_enabled_ui(!saving, |ui| text_input(ui, field).labelled_by(label.id).changed()).inner;
        if changed {
            self.saved = self.saved.filter(|ok| *ok);
        }
        let value = self.value.trim();
        let valid = value.starts_with("sk-or-")
            && (20..=512).contains(&value.len())
            && value.bytes().all(|b| b.is_ascii_graphic());
        if !value.is_empty() && !valid {
            ui.small("Paste one OpenRouter key starting with sk-or-.");
        }
        if click(ui, if saving { "Saving…" } else { "Save key on this computer" }, valid && busy.is_none()) {
            let value = value.to_owned();
            self.clear(ui.ctx());
            ask = Some(Ask::KeySave(value));
        }
        if self.saved == Some(false) {
            ui.label(self.refused);
        }
        ui.small(
            "Kept in your system's credential store. Never in projects or cloud copies. Do not paste it into a prompt.",
        );
        ask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_tells_limit_and_expiry_and_warns_when_they_are_missing() {
        let good = json!({"schema":1,"saved":true,"checked":true,"limit_usd":5,"remaining_usd":4.2,
            "reset":"monthly","expires_at":"2027-02-01T00:00:00Z","warnings":[]});
        assert_eq!(told(&good), ["Limit: $5.00, monthly. $4.20 left.", "Expires: 2027-02-01."]);
        let open = json!({"schema":1,"saved":true,"checked":true,"limit_usd":null,"expires_at":null,
            "warnings":["no_limit","no_expiry","management_key"]});
        assert_eq!(told(&open).len(), 1, "a management key is wrong whatever its limit");
        let open = json!({"schema":1,"saved":true,"checked":true,"limit_usd":null,"expires_at":null,
            "warnings":["no_limit","no_expiry"]});
        let lines = told(&open);
        assert_eq!(&lines[..2], ["Limit: none.", "Expires: never."]);
        assert_eq!(lines.iter().filter(|l| l.starts_with("Warning: ")).count(), 2);
        let spent = json!({"checked":true,"limit_usd":5,"remaining_usd":0,"reset":"monthly",
            "expires_at":"2027-02-01T00:00:00Z","warnings":["limit_reached"]});
        assert_eq!(told(&spent)[0], "Limit: $5.00, monthly. $0.00 left.");
        assert!(told(&spent)[2].contains("used up"));
        assert!(told(&json!({"checked":false,"warnings":["revoked_or_invalid"]}))[0].contains("no longer accepts"));
        assert!(told(&json!({"saved":true,"checked":false}))[0].contains("did not answer"));
        assert!(told(&json!({"old":true}))[0].contains("Check it on OpenRouter"));
    }

    #[test]
    fn a_refused_key_says_which_way_it_was_refused() {
        use super::super::service::refused;
        for (text, part) in [
            ("Key not saved. [\"offline\"]", "Connect to the internet"),
            ("Key not saved. [\"revoked_or_invalid\"]", "does not accept this key"),
            ("Key not saved. [\"management_key\"]", "ordinary API key"),
            ("Key not saved. [\"limit_reached\"]", "used up its spending limit"),
            ("Key not saved. [\"invalid_response\"]", "unexpected answer"),
            ("OpenRouter credential operation failed.", "credential store"),
            ("Error: \"Cannot save OpenRouter key\"", "credential store"),
        ] {
            assert!(refusal(refused(text)).contains(part), "{text}");
        }
    }
}
