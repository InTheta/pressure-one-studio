// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Pressure mix review. See docs/spec/pressure.md.
use crate::interaction::drop::{self, BrowserItem};
use egui::{Context, Ui};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};
use suhina_session::Session;

mod clip_source;
mod cue;
mod demo;
pub(super) mod explorer;
mod master;
mod playback;
mod studio;
mod suno_view;
mod workspaces;
use studio::Page;
use workspaces::composer;
pub(crate) use workspaces::focus::{COMMAND as FOCUS, ENTRY as FOCUS_ENTRY};

fn review_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let response = crate::kit::controls::button_if(ui, label, enabled);
    studio::show_focus(ui, &response);
    response
}

fn key() -> egui::Id {
    egui::Id::unique("pressure-open")
}
pub(super) fn visible(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(key()).unwrap_or(false))
}
pub(super) fn toggle(ctx: &Context) {
    let show = !visible(ctx);
    ctx.data_mut(|d| d.insert_temp(key(), show));
}
struct Row {
    id: u64,
    name: String,
    role: &'static str,
    db: f64,
    peak: f64,
    rms: f64,
    locked: bool,
    delta: f64,
}
#[derive(Default)]
pub(super) struct Engineer {
    demo: demo::Demo,
    pub(super) browser_jump: Option<&'static str>,
    suno: Suno,
    pub(super) workspace: workspaces::Workspace,
    master: master::Master,
    assistant: master::assistant::Assistant,
    pub(super) studio_enabled: bool,
    pub(super) explorer: explorer::Explorer,
    pub(super) studio: studio::Studio,
    cue_owner: Option<((u32, u64), Option<std::path::PathBuf>)>,
    provider: usize,
    status: Option<Value>,
    checking: Option<Receiver<Result<Value, String>>>,
    request: String,
    health: Health,
    pub(super) benchmark: Option<playback::Benchmark>,
    versions: Vec<(String, Vec<f64>)>,
    identity: Option<(Option<u32>, u64)>,
    last: Option<Instant>,
    frames: VecDeque<(f64, MeterFrame)>,
    rows: Vec<Row>,
    note: String,
    peak: f64,
    consent: bool,
    waiting: Option<Receiver<Result<Value, String>>>,
}
#[derive(Default)]
struct Health {
    owner: Option<((u32, u64), &'static str, bool)>,
    baseline: Option<[u64; 4]>,
    latest: [u64; 4],
    description: String,
    worst: String,
    frames: VecDeque<u64>,
    timings: String,
}
impl Health {
    fn sample(&mut self, session: &Session, running: bool) {
        let Some(p) = session.player() else { return };
        let Some(o) = p.output_info() else { return };
        let (late, key, _) = p.plugin_misses();
        self.description = format!(
            "{} Hz   /   buffer {}   /   block {}   /   {:.1} ms",
            o.sample_rate, o.buffer_frames, o.engine_block, o.latency_ms
        );
        let mut frames = self.frames.iter().copied().collect::<Vec<_>>();
        let ui_p95 = playback::p95(&mut frames);
        self.timings = format!(
            "{} · {}\nOutput callbacks since reset ({}) · p95 {} / p99 {} / max {} µs · {} over budget\nUI work p95 {} µs (last {} frames)",
            o.host,
            o.device,
            o.callback_count,
            o.callback_p95_us,
            o.callback_p99_us,
            o.callback_max_us,
            o.callback_deadline_misses,
            ui_p95,
            frames.len()
        );
        let counts = [o.underruns, late, p.plugin_time().0, o.render_misses];
        if self.baseline.is_none() || counts.iter().zip(self.latest).any(|(x, y)| *x < y) {
            self.baseline = Some(counts);
            self.latest = counts;
        }
        if running {
            self.latest = counts;
        }
        self.worst = if late > 0 {
            suhina_session::plugin_device_name(session.project(), key).unwrap_or_default()
        } else {
            String::new()
        };
    }
    fn delta(&self) -> [u64; 4] {
        let base = self.baseline.unwrap_or(self.latest);
        std::array::from_fn(|i| self.latest[i].saturating_sub(base[i]))
    }
    fn draw(&self, ui: &mut Ui) {
        if self.description.is_empty() {
            return;
        }
        ui.small(&self.description);
        let [under, late, busy, render] = self.delta();
        let status = if under + late + busy + render == 0 { "Audio diagnostics" } else { "Check audio timing" };
        let diagnostics = ui.collapsing(status, |ui| {
            ui.label(&self.timings);
            ui.label(format!("Captured playback · {under} underruns, {render} late renders"));
            ui.label(format!("Plug-ins · {late} late, {busy} unsent"));
            let base = self.baseline.unwrap_or_default();
            ui.small(format!("Before capture · {} late, {} unsent", base[1], base[2]));
            if !self.worst.is_empty() {
                ui.small(format!("Most late blocks overall · {}", self.worst));
            }
            ui.small("Output latency includes queued mix audio. These are sampled counters.");
        });
        studio::show_focus(ui, &diagnostics.header_response);
    }
}
fn role(s: &str) -> &'static str {
    let s = s.to_lowercase();
    for (k, words) in [
        ("kick", "kick"),
        ("bass", "bass sub 808 whomp"),
        ("voice", "vocal voice spaceman hook chops"),
        ("drums", "drum amen break clap snare hat"),
        ("music", "keys chord music pad organ rhodes stab"),
    ] {
        if words.split_whitespace().any(|w| s.contains(w)) {
            return k;
        }
    }
    "other"
}
// Keep the same decibel floor and precision as mixer.levels, but avoid
// building launcher and per-channel JSON trees each time the meters move.
struct MeterFrame {
    main: suhina_engine::Level,
    tracks: Vec<(suhina_engine::model::TrackId, suhina_engine::Level)>,
}

fn level(pair: [f32; 2]) -> f64 {
    let db = 20. * f64::from(pair[0].max(pair[1])).log10();
    if db.is_finite() && db >= -120. { (db * 10.).round() / 10. } else { -160. }
}

#[test]
fn captured_meter_levels_follow_the_command_precision() {
    assert_eq!(level([0., 0.]), -160.);
    assert_eq!(level([1e-8, 1e-7]), -160.);
    assert_eq!(level([0.25, 0.5]), -6.);
    assert_eq!(level([1., 0.1]), 0.);
}
fn protected(s: &mut Session, id: u64) -> bool {
    let Ok(a) = s.execute("automation.list", &json!({"track":id})) else { return true };
    a["mixer"].as_array().is_none_or(|lanes| {
        lanes.iter().any(|l| {
            l["param"] == "volume" && l["enabled"] == true && l["points"].as_array().is_some_and(|x| !x.is_empty())
        })
    })
}
// Finder starts the bundle without a shell. Discovery and launch must agree on the sibling binary.
fn studio_worker() -> std::io::Result<std::path::PathBuf> {
    let name = format!("pressure-runtime{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe().map(|exe| exe.with_file_name(name))
}

#[cfg(test)]
#[test]
fn studio_worker_uses_the_platform_executable_name() {
    let worker = studio_worker().expect("test executable");
    assert_eq!(worker.parent(), std::env::current_exe().expect("test executable").parent());
    let name = if cfg!(windows) { "pressure-runtime.exe" } else { "pressure-runtime" };
    assert_eq!(worker.file_name(), Some(std::ffi::OsStr::new(name)));
}

pub(super) fn review(payload: Value) -> Result<Value, String> {
    use std::{io::Write, process::Stdio};
    let exe = studio_worker().map_err(|_| "Could not locate Studio")?;
    let op = payload["op"].as_str().unwrap_or_default();
    let needs_router = matches!(op, "status" | "codex_login" | "claude_login")
        || (matches!(op, "" | "review" | "control" | "studio_writing" | "studio_form")
            && payload["provider"].as_str().unwrap_or("OpenRouter") == "OpenRouter");
    let mut cmd = if needs_router { suhina_child::openrouter_worker(exe) } else { suhina_child::command(exe) };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not launch reviewer")?;
    if let Some(mut pipe) = child.stdin.take() {
        let _ = pipe.write_all(payload.to_string().as_bytes());
    }
    let out = child.wait_with_output().map_err(|_| "Reviewer stopped")?;
    serde_json::from_slice(&out.stdout)
        .map_err(|_| "Review failed. Check the provider installation and sign-in.".into())
}
fn router_settings_button(ui: &mut Ui) {
    let response = crate::kit::controls::button(ui, "Set OpenRouter key…")
        .on_hover_text("Open key settings. Creating a key is separate from your Claude or Codex subscription.");
    studio::show_focus(ui, &response);
    if response.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("pressure-open-router-settings"), true));
        ui.ctx().request_repaint();
    }
}
const MIX_PROMPTS: [(&str, &str); 3] = [
    ("Balance", "Review the active tracks for level outliers. Suggest minimal fader changes and explain the tradeoff."),
    (
        "Bass and drums",
        "Compare bass and drum levels. Preserve drum attack and bass headroom. Identify checks that require listening.",
    ),
    (
        "Master plan",
        "Leave all faders unchanged. Suggest a short, conditional Main chain using EQ, Utility width, Multiband, Limiter or Ozone. Explain what to listen for before each insert.",
    ),
];

const PROVIDERS: [&str; 3] = ["Codex", "Claude Code", "OpenRouter"];

struct Song {
    id: String,
    title: String,
    item: Option<BrowserItem>,
    link: Option<String>,
}

fn song_file(raw: &str) -> Option<BrowserItem> {
    let path = std::path::Path::new(raw.trim().trim_matches('"'));
    if !path.is_absolute() || !matches!(suhina_media::info::kind_of(path), Some(suhina_media::info::FileKind::Sample)) {
        return None;
    }
    drop::system_file(path)
}

/// Whether the file at `path` is named as `format`.
fn is_format(path: impl AsRef<std::path::Path>, format: &str) -> bool {
    path.as_ref().extension().is_some_and(|e| e.eq_ignore_ascii_case(format))
}

#[derive(Default)]
struct Suno {
    songs: Vec<Song>,
    query: String,
    group: String,
    waiting: Option<Receiver<Result<Value, String>>>,
    message: String,
    needs_login: bool,
}

impl Suno {
    fn receive_songs(&mut self, v: &Value) {
        if v["ok"] != true {
            if self.needs_login {
                self.songs.clear();
            }
            return;
        }
        if let Some(rows) = v["songs"].as_array() {
            self.songs = rows
                .iter()
                .take(24)
                .filter_map(|row| {
                    let id = row["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 64)?;
                    Some(Song {
                        id: id.into(),
                        title: row["title"].as_str()?.chars().take(120).collect(),
                        item: row["path"].as_str().and_then(song_file),
                        link: None,
                    })
                })
                .collect();
            if !self.songs.is_empty() {
                self.message = "Prepare audio, then add it at bar 1 or drag its title to a track.".into();
            }
        } else if let Some(path) = v["path"].as_str()
            && let Some(song) = self.songs.iter_mut().find(|s| v["id"].as_str() == Some(&s.id))
        {
            song.item = song_file(path);
            if song.item.is_none() {
                self.message = "Unsupported audio. Link a local WAV or MP3.".into();
            }
        }
    }

    fn request(&mut self, ui: &Ui, payload: Value) {
        let (tx, rx) = channel();
        let message = match payload["op"].as_str() {
            Some("suno_login") => "Complete sign-in in your browser…",
            Some("suno_import") => "Preparing audio… You can keep editing.",
            _ => "Contacting Suno…",
        };
        if std::thread::Builder::new()
            .name("pressure-suno".into())
            .spawn(move || {
                let _ = tx.send(review(payload));
            })
            .is_err()
        {
            self.message = "Could not start the Suno helper.".into();
            return;
        }
        self.waiting = Some(rx);
        self.message = message.into();
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(rx) = &self.waiting else { return };
        match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return;
            }
            Ok(Ok(v)) if v["ok"].is_boolean() && v["message"].as_str().is_some_and(|s| !s.trim().is_empty()) => {
                self.message = v["message"].as_str().unwrap_or_default().chars().take(4096).collect();
                self.needs_login = v["needs_login"] == true && v["ok"] == false;
                self.receive_songs(&v);
            }
            _ => {
                self.message = "Suno is unavailable. Check the Pressure launcher and try again.".into();
                self.needs_login = false;
            }
        }
        self.waiting = None;
    }

    fn draw(&mut self, ui: &mut Ui, drag: &mut Option<Vec<BrowserItem>>, studio: &mut studio::Studio) {
        use crate::kit::{controls::button_if, widgets::text_input};
        use studio::Action;
        self.poll(ui.ctx());
        ui.small("Uses Codex OAuth. No project data is sent or credits spent.");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            let width = (ui.available_width() - Action::WIDTH - 9.).max(24.);
            let response = text_input(
                ui,
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search songs")
                    .char_limit(200)
                    .desired_width(width),
            );
            let ready = self.waiting.is_none() && !self.query.trim().is_empty();
            let reason = if self.waiting.is_some() { "Request in progress" } else { "Enter a song title" };
            if Action::Search.draw(ui, ready).on_disabled_hover_text(reason).clicked()
                || (ready && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                self.request(ui, json!({"op":"suno_library","query":self.query.trim()}));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, op) in
                [("Check usage", "suno_status"), ("Recent songs", "suno_library"), ("Sign in to Suno", "suno_login")]
            {
                if op == "suno_login" && !self.needs_login {
                    continue;
                }
                if button_if(ui, label, self.waiting.is_none()).clicked() {
                    self.request(ui, json!({"op":op}));
                }
            }
        });
        egui::ScrollArea::vertical().id_salt("suno-results").show(ui, |ui| {
            ui.label(&self.message);
            let mut prepare = None;
            let mut group = None;
            crate::kit::widgets::text_input(
                ui,
                egui::TextEdit::singleline(&mut self.group)
                    .hint_text("Existing stem group ID (optional)")
                    .char_limit(36),
            );
            for song in &mut self.songs {
                ui.push_id(&song.id, |ui| {
                    ui.separator();
                    if let Some(item) = &song.item {
                        let response = ui
                            .add(egui::Label::new(format!("Drag  ·  {}", song.title)).wrap().sense(egui::Sense::drag()))
                            .on_hover_cursor(egui::CursorIcon::Grab)
                            .on_hover_text(&item.name);
                        if response.drag_started_by(egui::PointerButton::Primary) {
                            *drag = Some(vec![item.clone()]);
                        }
                    } else {
                        ui.label(&song.title);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.;
                        if let Some(item) = &song.item
                            && Action::Add.draw(ui, true).clicked()
                        {
                            studio.add = Some(vec![item.clone()]);
                        }
                        if !self.group.trim().is_empty()
                            && button_if(ui, "Load stems", self.waiting.is_none()).clicked()
                        {
                            group = Some(song.id.clone());
                        }
                        if song.item.is_none() && button_if(ui, "Prepare", self.waiting.is_none()).clicked() {
                            prepare = Some(song.id.clone());
                        }
                        if Action::Link
                            .draw(ui, self.waiting.is_none())
                            .on_disabled_hover_text("Request in progress")
                            .clicked()
                        {
                            song.link = if song.link.is_some() { None } else { Some(String::new()) };
                        }
                    });
                    if let Some(text) = &mut song.link {
                        text_input(
                            ui,
                            egui::TextEdit::singleline(text).hint_text("Paste full audio file path").char_limit(4096),
                        );
                        if button_if(ui, "Use file", !text.trim().is_empty()).clicked() {
                            if let Some(item) = song_file(text)
                                .filter(|_| std::path::Path::new(text.trim().trim_matches('"')).is_file())
                            {
                                song.item = Some(item);
                                song.link = None;
                                self.message =
                                    "Linked for this list. Add at bar 1 or drag the title onto a track.".into();
                            } else {
                                self.message = "Choose an existing audio file with its full path.".into();
                            }
                        }
                    }
                });
            }
            if let Some(id) = group {
                self.request(ui, json!({"op":"studio_group","audio_id":id,"group_id":self.group.trim()}));
            }
            if let Some(id) = prepare {
                studio.job_action(ui, "studio.generationDraft", json!({"provider":"suno","audio_id":id}));
                studio.page = studio::Page::Create;
                self.message = "Review the unlocked audio in Create audio.".into();
            }
        });
    }
}

impl Engineer {
    pub(super) fn demo_tab(&self, target: (u32, u64)) -> bool {
        self.demo.was_staged(target)
    }

    /// A Save As changes the source even while the demo tab remains open.
    pub(super) fn is_staged_demo(&self, id: u32, session: &Session, path: &std::path::Path) -> bool {
        self.demo.staged(id, session, path)
    }

    pub(super) fn for_desktop() -> Self {
        let enabled = std::env::var_os("PRESSURE_STUDIO").is_some() || studio_worker().is_ok_and(|p| p.is_file());
        Self {
            studio_enabled: enabled,
            benchmark: enabled.then(playback::Benchmark::from_env).flatten(),
            ..Self::default()
        }
    }
    fn reset_capture(&mut self, key: Option<(Option<u32>, u64)>) {
        let same_tab = self.identity.map(|i| i.0) == key.map(|i| i.0);
        *self = Self {
            master: if same_tab { std::mem::take(&mut self.master) } else { Default::default() },
            assistant: if same_tab { std::mem::take(&mut self.assistant) } else { Default::default() },
            identity: key,
            benchmark: self.benchmark.take(),
            demo: std::mem::take(&mut self.demo),
            explorer: std::mem::take(&mut self.explorer),
            studio: std::mem::take(&mut self.studio),
            cue_owner: self.cue_owner.take(),
            workspace: std::mem::take(&mut self.workspace),
            studio_enabled: self.studio_enabled,
            suno: std::mem::take(&mut self.suno),
            provider: self.provider,
            status: self.status.take(),
            checking: self.checking.take(),
            ..Self::default()
        };
    }
    fn poll_status(&mut self, ui: &Ui) {
        let Some(rx) = &self.checking else { return };
        match rx.try_recv() {
            Ok(Ok(v)) => {
                self.status = Some(v);
                self.checking = None;
            }
            Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.status = Some(json!({}));
                self.checking = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(200)),
        }
    }

    fn providers(&mut self, ui: &mut Ui) {
        self.poll_status(ui);
        ui.horizontal_wrapped(|ui| {
            for (i, name) in PROVIDERS.iter().enumerate() {
                let choice = ui
                    .add_enabled_ui(self.waiting.is_none(), |ui| {
                        crate::kit::controls::choice_word(ui, name, name, self.provider == i)
                    })
                    .inner;
                studio::show_focus(ui, &choice);
                if choice.clicked() && self.provider != i {
                    self.workspace.reset_cli_options();
                    self.provider = i;
                    self.consent = false;
                }
            }
        });
        self.status_row(ui, false);
    }

    /// Whether the chosen provider is signed in. A problem is always spelled out. `scope` adds the
    /// button that shows what a live task shares and may change.
    fn status_row(&mut self, ui: &mut Ui, scope: bool) {
        let name = PROVIDERS.get(self.provider).copied().unwrap_or("Codex");
        let ready = composer::connected(self.status.as_ref(), name);
        let message = self.status.as_ref().map(|v| v[name].as_str().unwrap_or("Unavailable").to_owned());
        let mut check = self.checking.is_none() && self.status.is_none();
        ui.horizontal(|ui| {
            ui.set_min_height(composer::ICON_ROW);
            ui.spacing_mut().item_spacing.x = 4.;
            let state = match &message {
                None => "Checking sign-in…".to_owned(),
                Some(_) if ready => format!("{name} connected"),
                Some(_) => format!("{name} not connected"),
            };
            composer::state_dot(ui, ready, message.as_deref().unwrap_or(&state));
            crate::kit::controls::note(ui, &state);
            if self.checking.is_none() {
                check |= studio::Action::RefreshProvider.draw(ui, true).clicked();
            }
            if scope && studio::Action::Scope.draw_toggle(ui, self.workspace.scope).clicked() {
                self.workspace.scope ^= true;
            }
        });
        if !ready && let Some(message) = message {
            if name == "OpenRouter" {
                router_settings_button(ui);
            } else {
                // The worker's own "Check … login" cannot tell a missing app from a missing sign-in.
                if message.starts_with("Check ") && message.ends_with("login") {
                    ui.small(format!("{name} is not installed on this computer, or not signed in."));
                } else {
                    ui.small(message);
                }
                if crate::kit::controls::button(ui, &format!("Set up {name}…")).clicked() {
                    self.workspace.setup_agent(name);
                }
            }
        }
        if check {
            let (tx, rx) = channel();
            if std::thread::Builder::new()
                .name("pressure-status".into())
                .spawn(move || {
                    let _ = tx.send(review(json!({"op":"status"})));
                })
                .is_ok()
            {
                self.checking = Some(rx);
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
        }
    }

    fn poll(&mut self, s: &mut Session) {
        if !self.rows.is_empty() || self.last.is_some_and(|t| t.elapsed() < Duration::from_millis(125)) {
            return;
        }
        self.last = Some(Instant::now());
        let Some(player) = s.player() else { return };
        let monitor = player.monitor();
        let running = monitor.running();
        if self.frames.is_empty() {
            self.health.baseline = None;
        }
        self.health.sample(s, running);
        if !running {
            return;
        }
        let b = monitor.beat();
        if let Some((prev, _)) = self.frames.back() {
            if *prev == b {
                return;
            }
            if b < *prev || b - *prev > 5. {
                self.frames.clear();
                self.health.baseline = Some(self.health.latest);
            }
        }
        let meters = player.meter_monitor();
        if self.frames.len() >= 224 {
            self.frames.pop_front();
        }
        self.frames.push_back((b, MeterFrame { main: meters.main(), tracks: meters.tracks() }));
    }
    fn analyze(&mut self, s: &mut Session) {
        let Ok(ts) = s.execute("project.tracks", &json!({})) else { return };
        let Some(tracks) = ts.as_array() else { return };
        let solo = tracks.iter().any(|t| t["solo"] == true);
        self.peak = self.frames.iter().map(|(_, m)| level(m.main.peak)).fold(-160., f64::max);
        for t in tracks {
            let (Some(id), Some(db), Some(name)) = (t["id"].as_u64(), t["volume_db"].as_f64(), t["name"].as_str())
            else {
                continue;
            };
            if t["mute"] == true {
                continue;
            }
            let mut values = Vec::new();
            let mut peak: f64 = -160.;
            for (_, m) in &self.frames {
                if let Some((_, v)) = m.tracks.iter().find(|(track, _)| u64::from(track.0) == id) {
                    peak = peak.max(level(v.peak));
                    let x = level(v.rms);
                    if x > -70. {
                        values.push(x);
                    }
                }
            }
            if values.len() < 3 {
                continue;
            }
            values.sort_by(f64::total_cmp);
            let Some(&rms) = values.get(values.len() * 4 / 5) else { continue };
            let locked = solo || t["role"] != "regular" || t["frozen"] == true || protected(s, id);
            self.rows.push(Row { id, name: name.into(), role: role(name), db, peak, rms, locked, delta: 0. });
        }
        self.rows.sort_by(|a, b| b.rms.total_cmp(&a.rms));
        let kick = self.rows.iter().find(|r| r.role == "kick").map(|r| r.rms);
        let bass = self.rows.iter().find(|r| r.role == "bass").map(|r| r.rms);
        let gap = bass.zip(kick).map(|(b, k)| b - k);
        self.note = if self.rows.is_empty() {
            "No sustained signal. Play a louder section.".into()
        } else if solo {
            "Solo active. Changes locked.".into()
        } else {
            for r in &mut self.rows {
                if !r.locked && r.db >= -148. {
                    r.delta = if r.peak > -0.8 {
                        -1.5
                    } else if r.role == "bass" && Some(r.rms) == bass && gap.is_some_and(|g| g > 2.) {
                        -1.
                    } else {
                        0.
                    };
                }
            }
            gap.map_or_else(
                || "Check peaks above −0.8 dBFS.".into(),
                |g| format!("Bass vs kick {g:+.1} dB. Check peaks above −0.8 dBFS."),
            )
        };
    }
    fn payload(&self, provider: &str, tracks: Vec<Value>) -> Value {
        json!({"provider":provider,"request":self.request,"sample_peak":self.peak,"tracks":tracks})
    }
    fn trim(&mut self) {
        let Some((name, amount)) = self.request.trim().rsplit_once(' ') else {
            self.note = "Use track name followed by signed dB, e.g. Sub Clean -0.5".into();
            return;
        };
        let Ok(amount) = amount.parse::<f64>() else {
            self.note = "Use a number from -2 to +2.".into();
            return;
        };
        let mut found = self.rows.iter_mut().filter(|r| r.name.eq_ignore_ascii_case(name.trim()));
        let Some(row) = found.next() else {
            self.note = "Choose an active track by its full name.".into();
            return;
        };
        if found.next().is_some()
            || row.locked
            || !(-2.0..=2.0).contains(&amount)
            || !(-150.0..=6.0).contains(&(row.db + amount))
            || amount > 0.0 && self.peak > -0.8
        {
            self.note = "Ambiguous, protected or unsafe trim. No change.".into();
            return;
        }
        row.delta = amount;
        self.note = format!("Staged {} {amount:+.2} dB. Review before applying.", row.name);
    }
    fn receive(&mut self, reply: Value) {
        if let Some(err) = reply["error"].as_str() {
            self.note = err.chars().take(300).collect();
            return;
        }

        let Some(changes) = reply["changes"].as_object() else {
            self.note = "No valid model response.".into();
            return;
        };
        if changes.iter().any(|(k, v)| {
            !self.rows.iter().any(|r| !r.locked && r.id.to_string() == *k) || !v.as_f64().is_some_and(|d| d.abs() <= 2.)
        }) {
            self.note = "Rejected unsafe proposal.".into();
            return;
        }
        for r in &mut self.rows {
            r.delta = changes.get(&r.id.to_string()).and_then(Value::as_f64).unwrap_or(0.).min(if self.peak > -0.8 {
                0.
            } else {
                2.
            });
        }
        self.note = reply["comment"].as_str().unwrap_or("Model review").chars().take(320).collect();
    }
    fn audition(&self, s: &mut Session, b: bool) -> Result<(), String> {
        if !b {
            return s.execute("track.endPreviewMix", &json!({})).map(|_| ()).map_err(|e| e.to_string());
        }
        if self.identity.is_some_and(|(_, rev)| rev != s.change_count()) {
            return Err("Session changed. Measure again.".into());
        }
        let mut ids = Vec::new();
        let mut values = Vec::new();
        for r in self.rows.iter().filter(|r| r.delta != 0.) {
            if r.locked || protected(s, r.id) {
                return Err("Protected channel".into());
            }
            ids.push(r.id);
            values.push(r.delta);
        }
        s.execute("track.previewMix", &json!({"tracks":ids,"values":values})).map(|_| ()).map_err(|e| e.to_string())
    }
    fn remember(&mut self) {
        let trims: Vec<_> = self.rows.iter().map(|r| r.delta).collect();
        if self.versions.iter().any(|(_, v)| *v == trims) {
            return;
        }
        if self.versions.len() >= 4 {
            self.versions.remove(0);
        }
        self.versions.push((self.note.clone(), trims));
    }
    fn compare_controls(&mut self, ui: &mut Ui, s: &mut Session, count: usize) -> bool {
        let b = s.comparing_mix();
        let mut done = false;
        ui.horizontal_wrapped(|ui| {
            let original = crate::kit::controls::choice_word(ui, "A   Original", "A   Original", !b);
            studio::show_focus(ui, &original);
            if original.clicked()
                && b
                && let Err(err) = self.audition(s, false)
            {
                self.note = err;
            }
            let preview = ui
                .add_enabled_ui(count > 0, |ui| crate::kit::controls::choice_word(ui, "B   Preview", "B   Preview", b))
                .inner;
            studio::show_focus(ui, &preview);
            if preview.clicked()
                && !b
                && let Err(err) = self.audition(s, true)
            {
                self.note = err;
            }
        });
        if b {
            ui.strong("Hearing B · project still on A");
            ui.small("Switch to A to adjust. Hiding the panel or editing restores A.");
        } else {
            ui.small("Live fader comparison · no loudness matching");
        }
        ui.horizontal_wrapped(|ui| {
            if review_button(ui, &format!("Apply ({count})"), count > 0).clicked() {
                match self.apply(s) {
                    Ok(()) => done = true,
                    Err(err) => self.note = err,
                }
            }
            if review_button(ui, "Discard", count > 0).clicked() {
                match self.audition(s, false) {
                    Ok(()) => {
                        for r in &mut self.rows {
                            r.delta = 0.;
                        }
                        self.note = "Original mix restored.".into();
                    }
                    Err(err) => self.note = err,
                }
            }
            if review_button(ui, "Pin mix", count > 0)
                .on_hover_text("Keep up to four variations for this capture")
                .clicked()
            {
                self.remember();
            }
        });
        if !self.versions.is_empty() {
            ui.horizontal_wrapped(|ui| {
                crate::kit::controls::note(ui, "Recall");
                for (i, (label, v)) in self.versions.iter().enumerate() {
                    if review_button(ui, &format!("Mix {}", i + 1), !b).on_hover_text(label).clicked() {
                        for (r, delta) in self.rows.iter_mut().zip(v) {
                            r.delta = *delta;
                        }
                        self.note = label.clone();
                    }
                }
            });
            ui.small("Pins reset on edit or new measurement.");
        }
        done
    }
    fn apply(&self, s: &mut Session) -> Result<(), String> {
        let ts = s.execute("project.tracks", &json!({})).map_err(|e| e.to_string())?;
        let tracks = ts.as_array().ok_or("Missing tracks")?;
        let mut ids = vec![];
        let mut values = vec![];
        for r in self.rows.iter().filter(|r| r.delta != 0.) {
            let db = r.db + r.delta;
            if r.locked
                || r.delta.abs() > 2.
                || !(-150.0..=6.).contains(&db)
                || protected(s, r.id)
                || tracks.iter().any(|t| t["solo"] == true)
                || !tracks.iter().any(|t| {
                    t["id"] == r.id
                        && t["volume_db"] == r.db
                        && t["mute"] == false
                        && t["role"] == "regular"
                        && t["frozen"] != true
                })
            {
                return Err("Protected or changed channel. Measure again.".into());
            }
            ids.push(r.id);
            values.push(db);
        }
        if ids.is_empty() {
            return Err("No changes".into());
        }
        s.execute("track.setMixerValues", &json!({"tracks":ids,"values":values,"control":"volume"}))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        s: &mut Session,
        id: Option<u32>,
        drag: &mut Option<Vec<BrowserItem>>,
    ) -> bool {
        let key = Some((id, s.change_count()));
        if self.identity != key {
            self.reset_capture(key);
        }
        self.poll(s);
        if let Some(answer) = self.waiting.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(v) => Some(v),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err("Provider disconnected".into())),
        }) {
            self.waiting = None;
            match answer {
                Ok(v) => self.receive(v),
                Err(e) => self.note = e,
            }
        }
        if self.workspace.full() {
            return self.full_page(ui, s, id);
        }
        let mut applied = false;
        let max = (ui.available_width() * 0.55).clamp(210., 680.);
        egui::Panel::right("pressure-review").default_size(430.).min_size(210.).max_size(max).resizable(true).show(
            ui,
            |ui| {
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    ui.heading("Pressure");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Hide").clicked() {
                            toggle(ui.ctx());
                        }
                    });
                });
                let comparing = s.comparing_mix() || s.arrangement_versions().1.is_some();
                ui.horizontal(|ui| {
                    for (label, beside) in [("Prompt", true), ("Review", false)] {
                        let on = self.workspace.beside == beside;
                        let tab = crate::kit::controls::choice_word(ui, label, label, on);
                        studio::show_focus(ui, &tab);
                        if tab.clicked() {
                            self.workspace.beside = beside;
                        }
                    }
                });
                ui.separator();
                // A comparison has to be left before the project can change, from Review.
                if self.workspace.beside && !comparing {
                    egui::ScrollArea::vertical().id_salt("prompt-beside").auto_shrink([false, false]).show(ui, |ui| {
                        self.agent_column(ui, s, id);
                    });
                    // Enter and Space belong to a button here, not to the project's shortcuts.
                    self.workspace.hold_keys(ui);
                    return;
                }
                {
                    let (slots, heard) = s.arrangement_versions();
                    ui.separator();
                    ui.strong("Arrangement versions");
                    ui.small("Save the project to keep A/B · Exports use Current");
                    for (index, (label, count)) in ["A", "B"].into_iter().zip(slots).enumerate() {
                        ui.horizontal(|ui| {
                            let caption = count.map_or_else(|| label.into(), |n| format!("{label}   {n} clips"));
                            if ui
                                .add_enabled(count.is_some(), egui::Button::selectable(heard == Some(index), caption))
                                .clicked()
                                && let Err(e) = s.execute("arrangement.auditionVersion", &json!({"slot":label}))
                            {
                                self.note = e.to_string();
                            }
                            let replace = count.is_some();
                            let button = if replace { "Replace" } else { "Capture" };
                            if ui.add_enabled(!s.comparing_mix(), egui::Button::new(button)).clicked() {
                                match s.execute("arrangement.captureVersion", &json!({"slot":label,"replace":replace}))
                                {
                                    Ok(_) => {
                                        applied = true;
                                        self.note = format!("Captured {label}. Save to keep it.");
                                    }
                                    Err(e) => self.note = e.to_string(),
                                }
                            }
                            if heard == Some(index)
                                && ui
                                    .button("Restore")
                                    .on_hover_text("Make this arrangement Current. Undo to go back.")
                                    .clicked()
                            {
                                match s.execute("arrangement.restoreVersion", &json!({"slot":label})) {
                                    Ok(_) => {
                                        applied = true;
                                        self.note = format!("Restored {label} to Current.");
                                    }
                                    Err(e) => self.note = e.to_string(),
                                }
                            }
                        });
                    }
                    if heard.is_some() {
                        if ui.button("Return to Current").clicked()
                            && let Err(e) = s.execute("arrangement.auditionVersion", &json!({"slot":"Current"}))
                        {
                            self.note = e.to_string();
                        }
                        ui.label(&self.note);
                        return;
                    }
                }
                if s.comparing_mix() {
                    self.studio.page = Page::Agents;
                }
                self.studio.tabs(ui, s.comparing_mix());
                if self.studio_enabled
                    && let Some(place) = match self.studio.page {
                        Page::Suno => Some("suno"),
                        Page::Stems => Some("takes"),
                        Page::Create => Some("create"),
                        _ => None,
                    }
                {
                    self.browser_jump = Some(place);
                    self.studio.page = Page::Agents;
                    return;
                }
                self.suno.poll(ui.ctx());
                match self.studio.page {
                    Page::Suno => return self.suno.draw(ui, drag, &mut self.studio),
                    Page::Stems | Page::Create | Page::Master => return self.studio.draw(ui, s),
                    Page::Agents => {}
                }
                applied = self.mix_review(ui, s, key, true);
            },
        );
        applied
    }
    fn mix_request(&mut self, ui: &mut Ui, provider: &'static str) {
        let ready = composer::connected(self.status.as_ref(), provider);
        let request_id = ui.scope_id().with("mix-request");
        let focused = ui.memory(|m| m.has_focus(request_id));
        let mut ask = false;
        composer::card(ui, request_id, focused, |ui| {
            let request = crate::kit::widgets::text_area(
                ui,
                egui::TextEdit::multiline(&mut self.request)
                    .id(request_id)
                    .desired_rows(2)
                    .desired_width(ui.available_width())
                    .char_limit(500)
                    .hint_text("Sub Clean -0.5, or ask about the kick and bass"),
            );
            request.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), "Mix request"));
            if request.changed() {
                self.consent = false;
            }
            if review_button(ui, "Stage local trim", true)
                .on_hover_text("Full track name followed by a signed dB amount. Stays on this computer.")
                .clicked()
            {
                self.trim();
            }
            ui.horizontal(|ui| {
                let consent = crate::kit::controls::check_box(ui, "Allow mix review", self.consent);
                studio::show_focus(ui, &consent);
                if consent.clicked() {
                    self.consent = !self.consent;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = format!("Ask {provider}");
                    let reason = if ready { "Select Allow mix review first" } else { "Connect the provider first" };
                    ask = studio::Action::Send
                        .draw_named(ui, self.consent && ready, &label, &label)
                        .on_disabled_hover_text(reason)
                        .clicked();
                });
            });
        });
        ui.small(format!("Sends request, IDs, roles and levels to {provider} · Uses plan or credits"));
        if ask {
            let tracks: Vec<_> = self
                .rows
                .iter()
                .map(|r| json!({"id":r.id,"role":r.role,"protected":r.locked,"rms":r.rms,"peak":r.peak}))
                .collect();
            let payload = self.payload(provider, tracks);
            let (tx, rx) = channel();
            self.consent = false;
            if std::thread::Builder::new()
                .name("pressure-review".into())
                .spawn(move || {
                    let _ = tx.send(review(payload));
                })
                .is_ok()
            {
                self.waiting = Some(rx);
            } else {
                self.note = "Could not start reviewer.".into();
            }
        }
    }
    fn mix_review(&mut self, ui: &mut Ui, s: &mut Session, key: Option<(Option<u32>, u64)>, choose: bool) -> bool {
        let mut applied = false;
        if choose {
            self.providers(ui);
        }
        let provider = PROVIDERS.get(self.provider).copied().unwrap_or("Codex");
        if self.studio_enabled {
            applied |= self.workspace.review_session(ui, s);
        }
        self.health.draw(ui);
        let again = !s.comparing_mix() && self.waiting.is_none() && !self.frames.is_empty();
        let mut measure = false;
        ui.horizontal(|ui| {
            let beats = match (self.frames.front(), self.frames.back()) {
                (Some((a, _)), Some((b, _))) => format!(" · beats {a:.1} – {b:.1}"),
                _ => String::new(),
            };
            crate::kit::controls::note(ui, &format!("{} readings{beats}", self.frames.len()));
            measure = again && studio::Action::Measure.draw(ui, true).clicked();
        });
        if self.rows.is_empty() {
            ui.label("Play a section, then review its levels. Audio stays on this computer.");
            if review_button(ui, "Analyze playback", self.frames.len() >= 6).clicked() {
                self.analyze(s);
            }
        } else {
            ui.label(format!("Main sample peak  {:.1} dBFS", self.peak));
            if self.peak >= 0. && !master::blocked(s) {
                ui.small("Possible clipping. Trim the mix, replay the loudest passage and check delivery true peak.");
            }
        }
        if measure {
            self.reset_capture(key);
        }
        if !self.note.is_empty() {
            ui.label(&self.note);
        }
        if self.rows.is_empty() {
            return applied;
        }
        ui.separator();
        if self.waiting.is_some() {
            ui.label(format!("Reviewing with {provider}…"));
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        } else {
            ui.add_enabled_ui(!s.comparing_mix(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (label, task) in MIX_PROMPTS {
                        if review_button(ui, label, true).clicked() {
                            self.request = task.into();
                            self.consent = false;
                        }
                    }
                });
                self.mix_request(ui, provider);
            });
            let count = self.rows.iter().filter(|r| r.delta != 0.).count();
            applied |= self.compare_controls(ui, s, count);
            ui.small("Drag dB to adjust. Ctrl+Z undoes the group.");
        }
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for r in &mut self.rows {
                ui.push_id(r.id, |ui| {
                    ui.strong(&r.name);
                    if r.delta != 0. {
                        ui.small(format!("{:.2} → {:.2} dB", r.db, r.db + r.delta));
                    }
                    ui.horizontal_wrapped(|ui| {
                        crate::kit::controls::note(ui, &format!("{:.1} RMS   {:.1} peak", r.rms, r.peak));
                        if r.locked {
                            crate::kit::controls::note(ui, "Protected");
                        } else {
                            let delta = ui
                                .add_enabled_ui(!s.comparing_mix() && self.waiting.is_none(), |ui| {
                                    crate::kit::widgets::number_input(
                                        ui,
                                        None,
                                        egui::DragValue::new(&mut r.delta)
                                            .speed(0.1)
                                            .range(-2.0..=2.0)
                                            .fixed_decimals(1)
                                            .suffix(" dB"),
                                    )
                                })
                                .inner;
                            studio::show_focus(ui, &delta);
                        }
                    });
                    ui.separator();
                });
            }
        });
        applied
    }
}

#[cfg(test)]
mod suno_tests {
    use super::*;

    #[test]
    fn demo_destination_only_prompts_for_the_original_staging_file() {
        let session = Session::new(suhina_session::blank_project());
        let mut engineer = Engineer::default();
        engineer.demo.owner = Some((7, session.studio_identity()));
        let staged = std::path::Path::new("Pressure Demos/Night Signal abc/Night Signal.p1proj");
        assert!(engineer.is_staged_demo(7, &session, staged));
        assert!(!engineer.is_staged_demo(8, &session, staged));
        assert!(!engineer.is_staged_demo(7, &session, std::path::Path::new("Music/Pressure One/Night Signal.p1proj")));
    }

    #[test]
    fn suno_drag_starts_a_browser_audio_drop() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut panel = Suno::default();
        let path = std::env::temp_dir().join("drag.wav");
        panel.receive_songs(&json!({"ok":true,"songs":[{"title":"Orbit","id":"test","path":path}]}));
        let mut h = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(314., 640.)).build_ui_state(
            |ui, state: &mut (Suno, Option<Vec<BrowserItem>>, studio::Studio)| {
                state.0.draw(ui, &mut state.1, &mut state.2);
            },
            (panel, None, studio::Studio::default()),
        );
        h.run();
        assert!(h.get_by_label("Search").rect().right() <= 314.);
        h.get_by_label("Add to arrangement").click();
        h.run();
        assert_eq!(h.state().2.add, Some(vec![drop::system_file(&path).unwrap()]));
        assert!(h.state().1.is_none());
        let at = h.get_by_label("Drag  ·  Orbit").rect().center();
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.step();
        h.hover_at(at + egui::vec2(-32., 16.));
        h.step();
        assert_eq!(h.state().1, Some(vec![drop::system_file(&path).unwrap()]));
    }

    #[test]
    fn suno_audio_drag_uses_the_selected_local_file() {
        let mut panel = Suno::default();
        let file = std::env::temp_dir().join("pressure-song.wav");
        panel.receive_songs(&json!({"ok":true,"songs":[{"title":"Twin","id":"one"},{"title":"Twin","id":"two"}]}));
        panel.receive_songs(&json!({"ok":true,"id":"two","path":file}));
        assert!(panel.songs[0].item.is_none());
        assert_eq!(panel.songs[1].item, drop::system_file(&file));
        assert!(panel.songs[1].item.is_some());
        assert!(song_file("relative.wav").is_none());
        assert!(song_file("https://example.com/file.wav").is_none());
        assert!(song_file(&file.with_extension("dsp").to_string_lossy()).is_none());
    }

    #[test]
    fn suno_preserves_pending_request_across_capture_reset() {
        let mut engineer = Engineer::default();
        let (tx, rx) = channel();
        engineer.suno.waiting = Some(rx);
        engineer.reset_capture(Some((None, 1)));
        let ctx = Context::default();
        engineer.suno.poll(&ctx);
        assert!(engineer.suno.waiting.is_some());
        tx.send(Ok(json!({"ok":true, "message":"First\nSecond"}))).unwrap();
        engineer.suno.poll(&ctx);
        assert_eq!(engineer.suno.message, "First\nSecond");
        assert!(!engineer.suno.needs_login);
        assert!(engineer.suno.waiting.is_none());
    }

    #[test]
    fn suno_offers_login_only_on_explicit_auth_failure() {
        let mut suno = Suno::default();
        for (reply, expected) in [
            (json!({"ok":false,"needs_login":true,"message":"Sign in"}), true),
            (json!({"needs_login":true}), false),
            (json!({"ok":false,"message":"Offline"}), false),
        ] {
            let (tx, rx) = channel();
            suno.waiting = Some(rx);
            tx.send(Ok(reply)).unwrap();
            suno.poll(&Context::default());
            assert_eq!(suno.needs_login, expected);
            assert!(!suno.message.is_empty());
        }
    }
}
