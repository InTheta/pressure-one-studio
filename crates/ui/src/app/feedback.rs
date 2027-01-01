// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! In-memory drafts belong to the window, never to a project or its undo history.
use super::{App, Status, View};
use crate::kit::{
    controls::{button, button_if},
    widgets::{text_area, text_input},
};
use egui::{Context, Ui};
use serde_json::{Value as V, json};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Dialog {
    pub(super) open: bool,
    idea: bool,
    text: String,
    expected: String,
    email: String,
    account: bool,
    fields: Vec<(&'static str, V, bool)>,
    capture: bool,
    reviewed: bool,
    waiting: Option<(Instant, Receiver<Option<Picture>>)>,
    picture: Option<Picture>,
    texture: Option<egui::TextureHandle>,
    pending: Option<Receiver<V>>,
    attempt: Option<(V, String)>,
    failure: Option<&'static str>,
    receipt: Option<String>,
    #[cfg(test)]
    wire: Option<(V, mpsc::Sender<V>)>,
}

struct Picture {
    image: egui::ColorImage,
    png: String,
}

fn picture(image: &egui::ColorImage) -> Option<Picture> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let pixels = image.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let frame = image::RgbaImage::from_raw(image.width() as u32, image.height() as u32, pixels)?;
    let original = image::DynamicImage::ImageRgba8(frame);
    for width in [1440, 960, 640] {
        let scaled = original.thumbnail(width.min(original.width()), width.min(original.height()));
        let mut png = std::io::Cursor::new(Vec::new());
        scaled.write_to(&mut png, image::ImageFormat::Png).ok()?;
        if png.position() <= 2 * 1024 * 1024 {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [scaled.width() as usize, scaled.height() as usize],
                scaled.to_rgba8().as_raw(),
            );
            return Some(Picture { image, png: STANDARD.encode(png.into_inner()) });
        }
    }
    None
}

/// The published version, such as `0.1.0-beta.5`, or the workspace's in a local build.
fn release_version() -> &'static str {
    let published = suhina_update::version::pressure_version();
    if published.is_empty() { super::project_dialog::VERSION } else { published }
}

/// The commit this was built from, so a report names one build.
fn build() -> &'static str {
    match super::project_dialog::BUILD.rsplit_once('+') {
        Some((_, commit)) if commit.len() >= 7 && commit.bytes().all(|b| b.is_ascii_hexdigit()) => commit,
        _ if cfg!(debug_assertions) => "debug",
        _ => "release",
    }
}

fn driver(host: &str) -> &'static str {
    match host.to_ascii_lowercase().as_str() {
        "asio" => "ASIO",
        "wasapi" => "WASAPI",
        "alsa" => "ALSA",
        "jack" => "JACK",
        "coreaudio" | "core audio" => "CoreAudio",
        "pipewire" => "PipeWire",
        "pulseaudio" => "PulseAudio",
        _ => "Other",
    }
}

fn error_category(message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if lower.contains("audio") {
        "Audio output error"
    } else if lower.contains("open") {
        "Could not open project"
    } else if lower.contains("save") {
        "Could not save project"
    } else {
        "Application error"
    }
}

impl App {
    pub(super) fn open_feedback(&mut self) {
        if self.feedback.fields.is_empty() {
            let screen = if self.settings_open {
                "Settings"
            } else if self.start_panel_open() {
                "Start"
            } else if self.engineer.full() {
                "Studio"
            } else if self.shown == View::Arrangement {
                "Arrangement"
            } else {
                "Session"
            };
            let mut fields = vec![
                ("version", json!(release_version()), true),
                ("build", json!(build()), true),
                ("system", json!(std::env::consts::OS), true),
                ("screen", json!(screen), true),
            ];
            // Some platforms return an edition alongside the release. Only
            // numeric version components belong in the report.
            let version = sysinfo::System::os_version().ok().and_then(|raw| {
                let parts: Vec<_> = raw
                    .split(|c: char| !c.is_ascii_digit() && c != '.')
                    .filter(|s| s.bytes().any(|b| b.is_ascii_digit()))
                    .take(2)
                    .collect();
                (!parts.is_empty()).then(|| parts.join("."))
            });
            if let Some(version) = version.filter(|v| v.len() <= 64) {
                fields.push(("system_version", json!(version), true));
            }
            if let Some(info) = self.session().and_then(|s| s.player()).and_then(|p| p.output_info()) {
                fields.push(("driver", json!(driver(&info.host)), true));
                for (key, n) in [("sample_rate", info.sample_rate), ("buffer_size", info.buffer_frames)] {
                    if n > 0 {
                        fields.push((key, json!(n), true))
                    }
                }
            }
            if let Status::Error(message) = &self.status {
                fields.push(("error", json!(error_category(message)), true))
            }
            self.feedback.fields = fields;
        }
        self.feedback.open = true;
    }
}

fn new_id() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let n = u128::from_be_bytes(bytes);
    let hex = format!("{n:032x}");
    Some(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

fn encoded(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char)
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

impl Dialog {
    fn report(&self) -> V {
        let mut fields = json!({});
        for (key, value, on) in &self.fields {
            if *on {
                fields[*key] = value.clone()
            }
        }
        let mut v = json!({"op":"feedback","kind":if self.idea{"idea"}else{"bug"},"text":self.text,"include":fields});
        if !self.expected.is_empty() {
            v["expected"] = json!(self.expected)
        }
        if !self.email.is_empty() {
            v["email"] = json!(self.email)
        }
        if self.account {
            v["link_account"] = json!(true)
        }
        if self.capture
            && !self.idea
            && let Some(pic) = &self.picture
        {
            v["include"]["screenshot"] = json!(true);
            v["png"] = json!(pic.png);
        }
        v
    }
    fn public_text(&self) -> String {
        let mut body = self.text.clone();
        if !self.expected.is_empty() {
            body.push_str("\n\nExpected\n");
            body.push_str(&self.expected)
        }
        for (key, value, on) in &self.fields {
            if *on {
                body.push_str(&format!("\n{key}: {value}"))
            }
        }
        if !self.email.trim().is_empty() {
            body = body.replace(self.email.trim(), "[email removed]")
        }
        body
    }
    fn send(&mut self) {
        if self.pending.is_some()
            || self.receipt.is_some()
            || self.text.trim().is_empty()
            || self.capture && (!self.reviewed || self.picture.is_none())
        {
            return;
        }
        let mut payload = self.report();
        if self.attempt.as_ref().is_none_or(|(v, _)| *v != payload) {
            let Some(id) = new_id() else {
                self.failure = Some("Could not prepare this report.");
                return;
            };
            self.attempt = Some((payload.clone(), id));
        }
        let Some((_, id)) = &self.attempt else { return };
        payload["client_id"] = json!(id);
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.failure = None;
        #[cfg(test)]
        {
            self.wire = Some((payload, tx));
        }
        #[cfg(not(test))]
        let _ = std::thread::Builder::new().name("feedback".into()).spawn(move || {
            let _ = tx.send(super::pressure::review(payload).unwrap_or_default());
        });
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(rx) = &self.pending {
            let reply = match rx.try_recv() {
                Ok(v) => v,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                Err(_) => V::Null,
            };
            self.pending = None;
            if let Some(id) = reply["id"].as_str() {
                let note = if reply["error"] == "screenshot" { " Screenshot upload failed." } else { "" };
                self.receipt = Some(format!("Report received · {id}.{note}"));
            } else {
                self.failure = Some(match reply["error"].as_str() {
                    Some("missing") => {
                        "Not sent. Reports from the app are not switched on yet. Copy your report or post it on GitHub."
                    }
                    Some("limited") => "Not sent. Too many reports. Try again later.",
                    Some("timeout") => "Delivery unconfirmed. The request timed out. You can retry safely.",
                    Some("account") => "Not sent. Sign in again or untick Include my account.",
                    Some("service" | "invalid") => "Not sent. Check the fields and try again.",
                    _ => "Not sent. Check your internet connection and try again.",
                });
            }
        }
    }

    pub(super) fn show(&mut self, ctx: &Context, signed_in: bool) {
        self.poll(ctx);
        if !self.open {
            return;
        }
        if !signed_in {
            self.account = false
        }
        if self.capture && self.picture.is_none() {
            if let Some((start, rx)) = self.waiting.take() {
                match rx.try_recv() {
                    Ok(Some(pic)) => {
                        self.texture =
                            Some(ctx.load_texture("Feedback preview", pic.image.clone(), Default::default()));
                        self.picture = Some(pic);
                    }
                    Err(TryRecvError::Empty) if start.elapsed() < Duration::from_secs(8) => {
                        ctx.request_repaint_after(Duration::from_millis(70));
                        self.waiting = Some((start, rx));
                    }
                    _ => {
                        self.capture = false;
                        self.failure = Some("Window capture unavailable. Review the report without an image.")
                    }
                }
            } else {
                let (tx, rx) = mpsc::channel();
                self.waiting = Some((Instant::now(), rx));
                ctx.request_screenshot(move |image| {
                    let _ = std::thread::Builder::new().name("feedback-preview".into()).spawn(move || {
                        let _ = tx.send(picture(&image));
                    });
                });
                ctx.request_repaint();
                return;
            }
        }
        let size = ctx.content_rect().size();
        let modal = crate::kit::floating::modal(ctx, egui::Id::unique("report-feedback")).show(ctx, |ui| {
            crate::kit::keys::dialog(ui);
            ui.set_width((size.x - 56.).clamp(180., 490.));
            ui.horizontal(|ui| {
                ui.heading("Report a bug or idea");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Close").clicked() {
                        self.open = false;
                    }
                });
            });
            ui.separator();
            if let Some(note) = &self.receipt {
                ui.label(note);
                if button(ui, "Done").clicked() {
                    *self = Self::default()
                }
                return;
            }
            egui::ScrollArea::vertical().max_height((size.y - 120.).max(100.)).show(ui, |ui| {
                ui.add_enabled_ui(self.pending.is_none(), |ui| self.form(ui, signed_in));
                crate::kit::keys::reveal(ui);
            });
            ui.separator();
            if self.pending.is_some() {
                ui.label("Sending report…");
                ctx.request_repaint();
            } else if self.receipt.is_none() {
                let valid =
                    !self.text.trim().is_empty() && (!self.capture || (self.reviewed && self.picture.is_some()));
                let label = if self.failure.is_some() { "Try again" } else { "Send report" };
                if button_if(ui, label, valid).clicked() {
                    self.send();
                    ctx.request_repaint();
                }
            }
        });
        if modal.should_close() {
            self.open = false
        }
    }

    fn form(&mut self, ui: &mut Ui, signed_in: bool) {
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.idea, false, "Bug");
            ui.radio_value(&mut self.idea, true, "Idea");
        });
        ui.add_space(3.);
        let field = |ui: &mut Ui, label: &str, text: &mut String, rows: usize| {
            let caption = ui.label(label);
            egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .stroke(egui::Stroke::new(1., crate::kit::element::TEXT_INPUT.look().border()))
                .corner_radius(5)
                .inner_margin(5)
                .show(ui, |ui| {
                    let response = if rows == 1 {
                        text_input(ui, egui::TextEdit::singleline(text).desired_width(f32::INFINITY).char_limit(254))
                    } else {
                        text_area(
                            ui,
                            egui::TextEdit::multiline(text)
                                .desired_rows(rows)
                                .desired_width(f32::INFINITY)
                                .char_limit(4000),
                        )
                    };
                    response.labelled_by(caption.id);
                });
        };
        field(ui, if self.idea { "What would make this better?" } else { "What happened?" }, &mut self.text, 4);
        ui.weak(format!("Required · {} / 4,000 characters", self.text.chars().count()));
        field(ui, "What did you expect? (optional)", &mut self.expected, 2);
        field(ui, "Reply email (optional)", &mut self.email, 1);
        ui.add_space(6.);
        ui.strong("What we include");
        ui.weak("Sent privately and kept for 180 days. No audio or project files.");
        ui.horizontal_wrapped(|ui| {
            for (key, value, on) in &mut self.fields {
                let display = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
                ui.checkbox(on, format!("{} · {display}", key.replace('_', " ")));
            }
        });
        if signed_in {
            ui.checkbox(&mut self.account, "Include my account");
        }
        if self.idea {
            self.capture = false
        } else {
            ui.checkbox(&mut self.capture, "Include a screenshot of this window");
            ui.weak("Check the preview for song names and other private details.");
        }
        if !self.capture {
            self.reviewed = false;
            self.texture = None;
            self.picture = None;
            self.waiting = None
        }
        if self.waiting.is_some() {
            ui.label("Preparing window preview…");
        }
        if let Some(tex) = &self.texture {
            ui.add(
                egui::Image::new(tex).fit_to_exact_size(
                    tex.resolution_vec2() * (ui.available_width() / tex.resolution_vec2().x).min(1.),
                ),
            );
            ui.checkbox(&mut self.reviewed, "I reviewed this screenshot for private details");
        }
        if let Some(message) = self.failure {
            ui.separator();
            ui.strong(message);
            ui.label("GitHub issues are public. Review the draft there before posting. Your reply email and screenshot are omitted.");
            ui.horizontal_wrapped(|ui| {
                if button(ui, "Copy report").clicked() {
                    ui.ctx().copy_text(self.public_text())
                }
                if button(ui, "Open on GitHub").clicked() {
                    let title = if self.idea { "Idea" } else { "Bug" };
                    let url = format!(
                        "https://github.com/InTheta/pressure-one-studio/issues/new?title={title}&body={}",
                        encoded(&self.public_text())
                    );
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn feedback_failure_keeps_draft_and_deduplicates_retries() {
        let mut dialog = Dialog {
            text: "The demo stopped.".into(),
            email: "test@example.invalid".into(),
            open: true,
            ..Default::default()
        };
        dialog.send();
        let (payload, tx) = dialog.wire.take().unwrap();
        assert!(payload.get("link_account").is_none());
        dialog.send();
        assert!(dialog.wire.is_none());
        tx.send(json!({"error":"timeout"})).unwrap();
        dialog.poll(&Context::default());
        assert!(dialog.failure.unwrap().contains("timed out"));
        dialog.open = false;
        assert_eq!(dialog.text, "The demo stopped.");
        assert!(!dialog.public_text().contains("test@example.invalid"));
        dialog.open = true;
        dialog.send();
        let (retry, tx) = dialog.wire.take().unwrap();
        assert_eq!(payload, retry);
        tx.send(json!({"id":"P1-ABCDEF"})).unwrap();
        dialog.poll(&Context::default());
        dialog.send();
        assert!(dialog.wire.is_none());
    }

    #[test]
    fn feedback_window_only_after_opt_in() {
        let mut dialog = Dialog::default();
        assert!(dialog.report().get("png").is_none());
        dialog.picture = picture(&egui::ColorImage::filled([16, 16], egui::Color32::BLACK));
        assert!(dialog.report().get("png").is_none());
        dialog.capture = true;
        assert_eq!(dialog.report()["include"]["screenshot"], true);
        dialog.idea = true;
        assert!(dialog.report().get("png").is_none());
        for private in ["C:\\Private\\sample.wav", "email@example.com", "Private Song", "sk-or-secret", "Bearer token"]
        {
            assert_eq!(driver(private), "Other");
            assert_eq!(error_category(private), "Application error");
        }
    }

    #[test]
    fn feedback_typing_holds_shortcuts_until_close() {
        use suhina_engine::{AudioPool, Renderer};
        use suhina_session::{Player, Session, blank_project};
        let project = blank_project();
        let mut renderer = Renderer::stopped(&project, &AudioPool::new(), 48000, suhina_session::devices()).unwrap();
        let mut session = Session::new(project);
        session.attach_player(Player::new(renderer.controller(), None));
        let mut app = App::new();
        app.set_session(session, &[]);
        app.open_feedback();
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size((920., 760.))
            .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
        h.run_steps(5);
        assert!(h.state().dialog_holds_actions());
        h.get_by_label("What happened?").focus();
        h.run_steps(2);
        h.key_press(egui::Key::Space);
        h.key_press(egui::Key::R);
        h.get_by_label("What happened?").type_text("demo report");
        h.run_steps(6);
        renderer.process(&mut [0.; 2048]);
        assert!(h.state().feedback.text.contains("demo report"));
        assert!(!h.state().session().unwrap().player().unwrap().monitor().running());
        assert!(!h.state().session().unwrap().has_unsaved_changes());
        h.get_by_label("Close").click();
        h.run_steps(4);
        assert!(!h.state().dialog_holds_actions());
        h.key_press(egui::Key::Space);
        h.run_steps(4);
        renderer.process(&mut [0.; 2048]);
        assert!(h.state().session().unwrap().player().unwrap().monitor().running());
    }

    #[test]
    fn feedback_start_keyboard_narrow() {
        let builder = Harness::builder();
        let builder = if std::env::var_os("PRESSURE_FEEDBACK_SHOT").is_some() { builder.wgpu() } else { builder };
        let mut h = builder
            .allow_missing_glyphs()
            .with_size((640., 720.))
            .build_ui_state(|ui, app: &mut App| app.ui(ui), App::new());
        crate::kit::theme::install(&h.ctx);
        h.run_steps(4);
        if let Some(out) = std::env::var_os("PRESSURE_FEEDBACK_SHOT") {
            h.render().unwrap().save(std::path::PathBuf::from(out).with_file_name("start.png")).unwrap();
        }
        h.get_by_label("Report a bug or idea").focus();
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(5);
        assert!(h.state().feedback.open);
        h.state_mut().feedback.text = "The demo stopped when I switched views.".into();
        h.run_steps(4);
        for label in ["Bug", "Idea", "Send report", "Include a screenshot of this window", "Close"] {
            let rect = h.get_by_label(label).rect();
            assert!(rect.left() >= 0. && rect.right() <= 640., "{label}");
        }
        if let Some(out) = std::env::var_os("PRESSURE_FEEDBACK_SHOT") {
            h.render().unwrap().save(out).unwrap()
        }
        h.get_by_label("Close").click();
        h.run_steps(3);
        assert!(!h.state().feedback.open);
        h.get_by_label("Report a bug or idea").click();
        h.run_steps(4);
        assert_eq!(h.state().feedback.text, "The demo stopped when I switched views.");
        h.get_by_label("Send report").click();
        h.run_steps(4);
        let (_, tx) = h.state_mut().feedback.wire.take().unwrap();
        tx.send(json!({"error":"missing"})).unwrap();
        h.run_steps(5);
        for label in ["Try again", "Copy report", "Open on GitHub"] {
            assert!(h.get_by_label(label).rect().right() <= 640.);
        }
        if let Some(out) = std::env::var_os("PRESSURE_FEEDBACK_SHOT") {
            h.render().unwrap().save(std::path::PathBuf::from(out).with_file_name("unavailable.png")).unwrap();
        }
    }
}
