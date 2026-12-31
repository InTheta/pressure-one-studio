// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Browser authentication uses Cloud Studio's own account forms. Only the
//! one-way challenge goes into the browser. The session stays with the worker.
use super::*;
use std::time::{Duration, Instant};

pub(super) struct Login {
    verifier: String,
    method: &'static str,
    expires: Instant,
    next: Instant,
    challenge: Option<String>,
}

impl Account {
    fn launch_browser(&mut self, method: &'static str) {
        let mut bytes = [0u8; 32];
        if getrandom::fill(&mut bytes).is_err() {
            self.message = "Could not start sign-in. Try email instead.";
            return;
        }
        use std::fmt::Write;
        let mut verifier = String::with_capacity(64);
        for b in bytes {
            let _ = write!(verifier, "{b:02x}");
        }
        let now = Instant::now();
        self.browser =
            Some(Login { verifier, method, expires: now + Duration::from_secs(300), next: now, challenge: None });
        self.message = "";
    }
    pub(super) fn cancel_browser(&mut self) {
        if let Some(flow) = self.browser.take() {
            drop(self.worker(json!({"op":"account","action":"desktop_cancel","verifier":flow.verifier})));
            self.message = "";
        }
    }
    pub(super) fn poll_browser(&mut self, ctx: &egui::Context) {
        let Some(flow) = self.browser.as_ref() else { return };
        if self.pending.is_some() {
            return;
        }
        let now = Instant::now();
        if now >= flow.expires {
            self.cancel_browser();
            self.message = "Sign-in timed out. Please try again.";
        } else if now >= flow.next {
            self.send(json!({"op":"account","action":"desktop_exchange","verifier":flow.verifier}), "");
        } else {
            ctx.request_repaint_after(flow.next.min(flow.expires) - now);
        }
    }
    pub(super) fn browser_pending(&mut self, ctx: &egui::Context, reply: &Value) {
        let Some(flow) = self.browser.as_mut() else { return };
        let Some(hash) =
            reply["challenge"].as_str().filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            self.browser = None;
            self.message = "Could not verify sign-in. Please try again.";
            return;
        };
        if flow.challenge.is_none() {
            flow.challenge = Some(hash.into());
            ctx.open_url(egui::OpenUrl::new_tab(flow.url()));
        }
        flow.next = Instant::now() + Duration::from_secs(3);
        ctx.request_repaint();
    }
    pub(super) fn draw_browser(&mut self, ui: &mut egui::Ui) {
        let Some(flow) = self.browser.as_ref() else { return };
        if let Some(hash) = &flow.challenge {
            ui.label("Approve this computer in your browser only if the codes match.");
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(hash[..8].to_ascii_uppercase()).monospace().size(25.));
            });
            ui.small("This window will update automatically. The code expires after five minutes.");
            if button(ui, "Reopen browser").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(flow.url()));
            }
        } else {
            ui.spinner();
            ui.label("Opening secure sign-in…");
        }
        if button(ui, "Cancel sign-in").clicked() {
            self.cancel_browser();
        }
    }
    pub(super) fn login_options(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let ink = egui::Color32::from_rgb(23, 28, 31);
        let google = ui.add_sized(
            [width, 36.],
            egui::Button::new(egui::RichText::new("Continue with Google").color(ink).strong())
                .fill(egui::Color32::from_rgb(245, 247, 248))
                .corner_radius(7.),
        );
        let center = google.rect.left_center() + egui::vec2(19., 0.);
        let blue = egui::Color32::from_rgb(66, 133, 244);
        for (start, end, color) in [
            (0, 47, blue),
            (47, 153, egui::Color32::from_rgb(52, 168, 83)),
            (153, 207, egui::Color32::from_rgb(251, 188, 5)),
            (207, 316, egui::Color32::from_rgb(234, 67, 53)),
        ] {
            let points = (0..=16)
                .map(|i| center + egui::Vec2::angled(((start + (end - start) * i / 16) as f32).to_radians()) * 7.)
                .collect();
            ui.painter().add(egui::Shape::line(points, egui::Stroke::new(3., color)));
        }
        ui.painter().line_segment([center, center + egui::vec2(8.5, 0.)], egui::Stroke::new(3., blue));
        if google.clicked() {
            self.launch_browser("google");
        }
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            if ui.link("Use password").clicked() {
                self.launch_browser("password");
            }
            if ui.link("Create account").clicked() {
                self.launch_browser("signup");
            }
            if ui.link("Forgot password?").clicked() {
                self.launch_browser("forgot");
            }
        });
        ui.small("These options open Cloud Studio in your browser.");
        ui.add_space(5.);
        ui.separator();
        let label = ui.label("Or sign in with email");
        let email = text_input(
            ui,
            egui::TextEdit::singleline(&mut self.email)
                .desired_width(width)
                .hint_text("you@example.com")
                .char_limit(254),
        )
        .labelled_by(label.id);
        let valid = self.email.trim().split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty());
        let send = ui
            .add_enabled_ui(valid, |ui| {
                ui.add_sized(
                    [width, 34.],
                    egui::Button::new(egui::RichText::new("Email me a code").color(ink).strong())
                        .fill(egui::Color32::from_rgb(80, 221, 170))
                        .corner_radius(7.),
                )
            })
            .inner;
        if valid && (send.clicked() || (email.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) {
            self.start("request");
        }
        ui.small("New here? Verifying your email creates your account.");
    }
}

impl Login {
    fn url(&self) -> String {
        format!(
            "https://mobile.pressureone.app/#desktop-login={}&method={}",
            self.challenge.as_deref().unwrap_or_default(),
            self.method
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_approval_reloads_cloud_projects_and_expiry_does_not_sign_in() {
        let ctx = egui::Context::default();
        let mut account = Account::default();
        account.launch_browser("google");
        account.browser.as_mut().unwrap().expires = Instant::now();
        account.poll_browser(&ctx);
        assert!(!account.session && account.browser.is_none());
        assert_eq!(account.wire.take().unwrap().0["action"], "desktop_cancel");
        account.launch_browser("google");
        account.poll_browser(&ctx);
        account.wire.take().unwrap().1.send(json!({"state":"signed_in","email":"demo@example.invalid"})).unwrap();
        account.poll(&ctx);
        assert!(account.signed_in() && account.browser.is_none());
        assert_eq!(account.wire.take().unwrap().0["action"], "cloud_list");
    }

    #[test]
    fn browser_proof_stays_local_and_cancel_stops_polling() {
        let ctx = egui::Context::default();
        for method in ["google", "password", "signup", "forgot"] {
            let mut account = Account::default();
            account.launch_browser(method);
            account.poll_browser(&ctx);
            let (request, tx) = account.wire.take().unwrap();
            assert_eq!(request["action"], "desktop_exchange");
            let proof = request["verifier"].as_str().unwrap();
            assert_eq!(proof.len(), 64);
            tx.send(json!({"state":"browser_pending","challenge":"b".repeat(64)})).unwrap();
            account.poll(&ctx);
            let url = account.browser.as_ref().unwrap().url();
            assert!(url.ends_with(&format!("&method={method}")) && !url.contains(proof));
            account.poll_browser(&ctx);
            assert!(account.wire.is_none());
            account.close();
            assert_eq!(account.wire.take().unwrap().0["action"], "desktop_cancel");
            assert!(account.browser.is_none());
        }
    }
}
