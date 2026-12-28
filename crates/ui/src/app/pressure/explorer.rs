// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Adapters for Studio's inventory and provider worker. The ordinary Browser owns
//! row rendering, selection, preview decoding, scrubbing and project drag.
use super::{Context, Duration, Instant, Value, json, song_file, studio::Studio};
use crate::App;
use crate::browser::{
    BrowserState, MISSING_FILE, Place, REMOTE_SONG, ResultsMode, Row, SongAccess, SongNote, StudioRows, browser_view,
};
use crate::interaction::drop::{BrowserItem, DropTarget, ItemKind};
use std::collections::{HashMap, HashSet};
mod details;
mod manage;
mod playback;
#[cfg(test)]
mod window_tests;

#[derive(Default)]
pub(in crate::app) struct Explorer {
    target: Option<(u32, u64)>,
    shown: Option<&'static str>,
    query: String,
    revision: u64,
    awaiting: Option<Value>,
    remote: Remote,
    audio_choice: Option<(String, String, bool)>,
    manage: manage::Panel,
    search_at: Option<Instant>,
    files: HashMap<String, (String, String)>,
    selection: Vec<String>,
    loaded: bool,
    local_pending: bool,
    /// The song to add to the arrangement, not play, once its audio is here.
    adding: Option<String>,
}

/// The most songs the list holds.
const MOST: usize = 2048;

#[derive(Default)]
struct Remote {
    location: String,
    folder: String,
    query: String,
    songs: Vec<Value>,
    cursor: Value,
    /// The cursors asked for so far: one that comes back would go round for ever.
    visited: HashSet<String>,
    /// Filters of a search asked for over MCP, kept for its next pages.
    filters: serde_json::Map<String, Value>,
    message: String,
    audio: String,
    group: String,
    failed: bool,
    /// Why a song did not play here, as (code, message), until it is asked for again.
    refused: HashMap<String, (String, String)>,
    /// The song whose audio is on its way.
    loading: Option<String>,
}

impl Remote {
    fn location(&self) -> &str {
        if self.location.is_empty() { "songs" } else { &self.location }
    }
    fn request(&self, next: bool) -> Value {
        let mut p = if self.group.is_empty() {
            json!({"action":"search","source":self.location(),"query":self.query})
        } else {
            json!({"action":"stems","audio_id":self.audio,"group_id":self.group})
        };
        if !self.folder.is_empty() {
            p["folder_id"] = json!(self.folder);
        }
        for (key, value) in &self.filters {
            p[key] = value.clone();
        }
        if next {
            p["cursor"] = self.cursor.clone();
        }
        p
    }
    // A previous query may finish after a new query or folder was chosen and
    // hidden. Compare the request even when the source is no longer visible.
    fn matches(&self, request: &Value) -> bool {
        self.request(!request["cursor"].is_null()) == *request
    }

    fn receive(&mut self, reply: &Value) {
        let request = &reply["request"];
        let append = !request["cursor"].is_null();
        if !append {
            self.songs.clear();
            self.cursor = Value::Null;
            self.visited.clear();
            // A fresh list asks Suno afresh: a song may have been unlocked since.
            self.refused.clear();
        }
        self.failed = reply["ok"] != true;
        if self.failed {
            self.message = reply["message"]
                .as_str()
                .or(reply["error"].as_str())
                .unwrap_or("Library unavailable. Refresh to retry.")
                .chars()
                .take(180)
                .collect();
            return;
        }
        let mut ids: HashMap<String, usize> =
            self.songs.iter().enumerate().filter_map(|(i, v)| Some((v["id"].as_str()?.to_owned(), i))).collect();
        for song in reply["songs"].as_array().into_iter().flatten() {
            let Some(id) = song["id"].as_str().filter(|s| !s.is_empty()) else { continue };
            // Pages overlap when the library changes between them. The song keeps its place, and
            // takes the local file the later page found.
            if let Some(known) = ids.get(id).and_then(|i| self.songs.get_mut(*i)) {
                if known["path"].is_null() && song["path"].is_string() {
                    known["path"] = song["path"].clone();
                }
            } else if self.songs.len() < MOST {
                ids.insert(id.to_owned(), self.songs.len());
                self.songs.push(song.clone());
            }
        }
        self.visited.extend(request["cursor"].as_str().map(str::to_owned));
        let next = reply["next_cursor"].as_str().filter(|c| !c.is_empty() && !self.visited.contains(*c));
        self.cursor = if self.songs.len() < MOST { json!(next) } else { Value::Null };
        self.message = if self.group.is_empty() {
            self.count()
        } else {
            reply["message"].as_str().unwrap_or_default().chars().take(180).collect()
        };
    }

    /// How much of the list is here. A page's own count would read as the whole library's.
    fn count(&self) -> String {
        let n = self.songs.len();
        let unit = match self.location() {
            "workspaces" => "workspace",
            "playlists" => "playlist",
            "albums" => "album",
            _ => "song",
        };
        let s = if n == 1 { "" } else { "s" };
        match (n, self.cursor.is_null()) {
            (0, false) => "No matches so far. Load more to keep looking.".into(),
            (0, true) if self.query.trim().is_empty() => format!("No {unit}s here"),
            (0, true) => format!("No {unit}s match this search"),
            (MOST.., _) => format!("Showing the first {MOST} {unit}s. Search to find others."),
            (_, false) => format!("{n} {unit}{s} loaded · more available"),
            (_, true) => format!("{n} {unit}{s} · all loaded"),
        }
    }

    fn render(&self, view: &mut StudioRows) {
        view.location = if self.group.is_empty() { self.location().to_owned() } else { "stems".into() };
        view.more = !self.cursor.is_null();
        view.message = self.message.clone();
        let folder = matches!(self.location(), "workspaces" | "playlists" | "albums");
        let mut titles: HashMap<String, usize> = HashMap::new();
        for song in self.songs.iter().filter(|_| !folder) {
            *titles.entry(same_title(song)).or_default() += 1;
        }
        // Pages may overlap or contain distinct IDs with the same short suffix.
        let mut seen = HashSet::new();
        let mut collisions = HashSet::new();
        for label in self.songs.iter().filter_map(|s| s["display_name"].as_str()) {
            if !seen.insert(label) {
                collisions.insert(label);
            }
        }
        for song in &self.songs {
            let Some(id) = song["id"].as_str() else { continue };
            let title = song["title"].as_str().unwrap_or("Untitled");
            if !self.group.is_empty() && !title.to_lowercase().contains(&self.query.to_lowercase()) {
                continue;
            }
            let ready = song["path"].as_str().and_then(song_file);
            let refused = self.refused.get(id);
            let loading = self.loading.as_deref() == Some(id);
            use SongAccess::{Ask, NeedsCredit, Preparing, Ready, Unavailable};
            // Only Suno's own answer about this song says it needs a credit. Every other refusal
            // has its own name, and can be asked again for nothing.
            let (status, access) = match (song["status"].as_str(), refused.map(|(code, _)| code.as_str())) {
                _ if folder => ("Open", Ask),
                _ if ready.is_some() => ("Ready", Ready),
                _ if loading => ("Loading", Ask),
                (_, Some("audio_locked")) => ("Needs credit", NeedsCredit),
                (_, Some("unavailable")) => ("Unavailable", Unavailable),
                _ if song["can_use"] == false => ("Unavailable", Unavailable),
                (Some("failed" | "error" | "unavailable"), _) => ("Unavailable", Unavailable),
                (Some("processing" | "queued" | "pending" | "generating"), _) => ("Preparing", Preparing),
                (_, Some("preparing")) => ("Preparing", Ask),
                (_, Some("access_denied" | "tool_missing")) => ("No access", Ask),
                (_, Some("format_unavailable")) => ("No MP3", Ask),
                (_, Some("quota_exhausted")) => ("Limit reached", Ask),
                (_, Some("sign_in_required")) => ("Sign in", Ask),
                (_, Some("provider_missing" | "worker_missing")) => ("Not connected", Ask),
                (_, Some("check_download")) => ("Check download", Ask),
                _ => ("Remote", Ask),
            };
            let why = match (status, refused) {
                ("Ready", _) => "",
                ("Loading", _) => "Getting audio from Suno…",
                (_, Some((_, why))) => why.as_str(),
                ("Preparing", _) => "Suno is still preparing this audio",
                ("Unavailable", _) => "Unavailable on Suno · no local audio",
                _ => "On Suno · no local audio",
            };
            let prefix = if folder { "studio:folder:" } else { REMOTE_SONG };
            let mut item = ready.filter(|_| !folder).unwrap_or_else(|| heading(format!("{prefix}{id}"), title));
            item.name = match song["display_name"].as_str() {
                Some(label) if collisions.contains(label) => format!("{title} · {id}"),
                Some(label) => label.into(),
                None => title.into(),
            };
            if folder {
                view.folders.insert(item.key.clone(), id.into());
            } else {
                view.songs.insert(item.key.clone(), id.into());
                let twin = titles.get(&same_title(song)).is_some_and(|n| *n > 1);
                let note = SongNote {
                    mark: if twin { id.chars().take(8).collect() } else { String::new() },
                    facts: facts(song),
                    why: why.into(),
                    access,
                    link: song["song_url"].as_str().map(str::to_owned),
                    groups: song["group_ids"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|group| group.as_str().map(str::to_owned))
                        .collect(),
                };
                if loading {
                    view.loading = Some(item.key.clone());
                }
                view.notes.insert(item.key.clone(), note);
                if let Some(group) = song["group_ids"].get(0).and_then(Value::as_str) {
                    view.groups.insert(item.key.clone(), group.into());
                }
                if !self.group.is_empty() && item.kind == ItemKind::Sample {
                    view.stems.insert(item.key.clone(), format!("{}:{}", self.group, song["take"]));
                }
            }
            view.entries.push(row(item, 0, false, status));
        }
    }
}

fn same_title(song: &Value) -> String {
    song["title"].as_str().unwrap_or("Untitled").trim().to_lowercase()
}

/// What the library said of a song: its date, length and style, those it gave.
fn facts(song: &Value) -> String {
    let mut facts = Vec::new();
    if let Some(day) = song["created_at"].as_str().and_then(|date| date.get(..10)) {
        facts.push(day.to_owned());
    }
    if let Some(seconds) = song["duration_seconds"].as_f64().filter(|s| s.is_finite() && (0.5..=86_400.).contains(s)) {
        let whole = seconds.round() as u64;
        facts.push(format!("{}:{:02}", whole / 60, whole % 60));
    }
    if let Some(style) = song["style"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        facts.push(style.chars().take(80).collect());
    }
    facts.join(" · ")
}

fn heading(key: String, title: &str) -> BrowserItem {
    BrowserItem { key, name: title.into(), kind: ItemKind::Heading, plugin: false }
}
fn row(item: BrowserItem, depth: usize, opens: bool, status: &str) -> Row {
    Row { item, depth, opens, open: false, context: Some(status.into()), columns: None, node: None }
}

impl Explorer {
    /// Takes in what came of asking for a song's audio. Returns the file to play, if it is
    /// still wanted.
    fn played(&mut self, (id, reply, wanted): (String, Value, bool)) -> Option<String> {
        let path = reply["path"].as_str().filter(|path| reply["ok"] == true && song_file(path).is_some());
        let Some(path) = path else {
            if let Some(link) = reply["song_url"].as_str()
                && let Some(song) = self.remote.songs.iter_mut().find(|song| song["id"] == id.as_str())
            {
                song["song_url"] = json!(link);
            }
            let code = reply["code"].as_str().unwrap_or("play_failed");
            let message = reply["message"].as_str().unwrap_or("Could not get this audio from Suno. Try again.");
            self.remote.refused.insert(id, (code.into(), message.chars().take(180).collect()));
            return None;
        };
        self.remote.refused.remove(&id);
        let song = self.remote.songs.iter_mut().find(|song| song["id"] == id.as_str())?;
        song["path"] = json!(path);
        wanted.then(|| path.to_owned())
    }

    fn rebuild(&mut self, state: &mut BrowserState, studio: &Studio) {
        let view = &mut state.studio;
        view.entries.clear();
        view.songs.clear();
        view.groups.clear();
        view.notes.clear();
        view.loading = None;
        view.folders.clear();
        view.stems.clear();
        view.more = false;
        view.loading_more = false;
        self.files.clear();
        if self.shown == Some("suno") {
            self.remote.loading = studio.play_wanted().map(str::to_owned);
            self.remote.render(view);
            view.loading_more = self.awaiting.as_ref().is_some_and(|p| p["cursor"].is_string());
            if view.loading_more && self.search_at.is_none() {
                view.message = format!("{} loaded · loading more…", self.remote.songs.len());
            } else if self.awaiting.is_some() || self.search_at.is_some() {
                view.message = "Searching Suno…".into();
            }
        } else {
            let query = self.query.trim().to_lowercase();
            let mut last = String::new();
            let mut header = None;
            let mut count = 0;
            for (take, file, name, mix, source, filename, available) in studio.browser_files() {
                if (self.shown == Some("lyria") && source != "Lyria")
                    || (self.shown == Some("collections") && source != "Local")
                {
                    continue;
                }
                if !query.is_empty()
                    && !name.to_lowercase().contains(&query)
                    && !filename.to_lowercase().contains(&query)
                {
                    continue;
                }
                let group = format!("studio:take:{take}");
                if take != last {
                    let kind = if mix { "Full mix" } else { "Stems" };
                    if !query.is_empty() || source.is_empty() {
                        state.open.insert(group.clone());
                    }
                    header = Some(view.entries.len());
                    view.entries.push(row(heading(group, &name), 0, true, kind));
                    last = take.clone();
                    count += 1;
                }
                let ready = available.is_some();
                let item = available.unwrap_or_else(|| heading(format!("{MISSING_FILE}{file}"), &filename));
                if ready {
                    self.files.insert(item.key.clone(), (take.clone(), file));
                    if !mix {
                        view.stems.insert(item.key.clone(), take);
                    }
                } else if let Some(parent) = header.and_then(|i| view.entries.get_mut(i)) {
                    parent.context = Some(if mix { "Missing" } else { "Partial" }.into());
                }
                view.entries.push(row(item, 1, false, if ready { &source } else { "Unavailable" }));
            }
            view.message = if studio.browser_pending() {
                "Reading local audio…".into()
            } else if count == 0 && !studio.browser_message().is_empty() {
                studio.browser_message().chars().take(160).collect()
            } else {
                format!("{count} {} · Ctrl-click to select stems", if count == 1 { "take" } else { "takes" })
            };
        }
        if view.entries.is_empty() && !state.selected.is_empty() && self.awaiting.is_none() && !studio.browser_pending()
        {
            state.select(Vec::new());
        }
        if self.shown == Some("suno") {
            self.keep_selection(state);
        }
        state.invalidate_studio_rows();
    }

    /// Keeps the same songs selected as their rows become files, and lets go of those a finished
    /// list no longer has, so nothing out of sight is added or played. Starts no preview.
    fn keep_selection(&self, state: &mut BrowserState) {
        let settled = self.awaiting.is_none() && self.search_at.is_none();
        let view = &state.studio;
        state.selected.retain_mut(|item| {
            if view.entries.iter().any(|r| r.item.key == item.key) {
                return true;
            }
            let id = item.key.strip_prefix(REMOTE_SONG);
            let row =
                view.entries.iter().find(|r| id.is_some() && view.songs.get(&r.item.key).map(String::as_str) == id);
            match row {
                Some(row) => item.clone_from(&row.item),
                None => return !settled,
            }
            true
        });
    }

    fn submit(&mut self, studio: &mut Studio, ctx: &Context, next: bool) -> Result<(), String> {
        if next && self.remote.cursor.is_null() {
            return Err("No next page".into());
        }
        let p = self.remote.request(next);
        studio.generation("studio.generationLibrary", &p, ctx)?;
        self.awaiting = Some(p);
        self.search_at = None;
        Ok(())
    }

    fn sync_selection(&mut self, state: &BrowserState, studio: &mut Studio) -> Result<(), String> {
        if self.selection.iter().eq(state.selected.iter().map(|i| &i.key)) {
            return Ok(());
        }
        if state.selected.is_empty() && self.selection.iter().any(|key| self.files.contains_key(key)) {
            studio.take_command("studio.select", &json!({"files":[]}))?;
        }
        self.selection = state.selected.iter().map(|i| i.key.clone()).collect();
        let mut rows = self.selection.iter().filter_map(|k| self.files.get(k));
        let Some((take, file)) = rows.next() else { return Ok(()) };
        let files: Vec<_> = std::iter::once(file).chain(rows.filter(|(t, _)| t == take).map(|(_, id)| id)).collect();
        studio.take_command("studio.take", &json!({"take":take}))?;
        studio.take_command("studio.select", &json!({"files":files}))?;
        Ok(())
    }
}

impl App {
    /// Project-checked Studio commands and the Browser share file IDs. Reflect
    /// the selection without re-dispatching a command or restarting a preview.
    pub(in crate::app) fn reflect_studio_selection(&mut self, reply: &Value) {
        if !self.studio_browser_visible()
            || self.browser.studio_source() == Some("suno")
            || self.engineer.explorer.target != self.studio_target()
            || self.engineer.studio.browser_pending()
        {
            return;
        }
        let Some(take) = reply["take"].as_str() else { return };
        let Some(selected) = reply["selected"].as_array() else { return };
        let e = &mut self.engineer.explorer;
        let state = &mut self.browser;
        let group = format!("studio:take:{take}");
        state.open.insert(group.clone());
        state.invalidate_studio_rows();
        let items: Vec<_> = state
            .studio
            .entries
            .iter()
            .filter(|r| {
                e.files.get(&r.item.key).is_some_and(|(parent, id)| {
                    parent == take && selected.iter().any(|v| v.as_str() == Some(id.as_str()))
                })
            })
            .map(|r| r.item.clone())
            .collect();
        e.selection = items.iter().map(|item| item.key.clone()).collect();
        state.select(items);
        state.selection_changed = false;
        if state.refresh_rows(&mut self.projects).is_ok() {
            let key = e.selection.first().unwrap_or(&group);
            if let Some(i) = state.rows().iter().position(|r| r.item.key == *key) {
                state.scroll = i as f32 * crate::kit::theme::BROWSER_ROW;
            }
        }
    }

    pub(in crate::app) fn studio_browser_visible(&self) -> bool {
        self.settings.browser_open && self.browser.studio_source().is_some()
    }

    pub(in crate::app) fn placement_panel(&mut self, ui: &mut egui::Ui, area: egui::Rect, inside: &mut egui::Rect) {
        if self.engineer.studio_enabled && self.browser.studio_source() == Some("suno") {
            let selected = self
                .browser
                .selected
                .first()
                .filter(|_| self.browser.selected.len() == 1)
                .and_then(|item| Some((self.browser.studio.songs.get(&item.key)?.as_str(), item.name.as_str())));
            self.engineer.explorer.manage.show(ui, area, inside, selected);
            details::show(ui, area, inside, &mut self.browser);
            return;
        }
        if !self.engineer.studio_enabled
            || !matches!(self.browser.studio_source(), Some("takes" | "lyria" | "collections"))
            || self.engineer.studio.has_staged_files()
            || self.engineer.explorer.target != self.studio_target()
            || !self.engineer.studio.matches_selection(&self.browser.selected)
        {
            return;
        }
        let Some(session) = self.projects.active().and_then(|id| self.projects.get(id)) else { return };
        let mut region = *inside;
        let height = if region.width() < 270. { 139. } else { 110. };
        region.max.y = region.min.y + f32::min(height, region.height().max(0.) * 0.4);
        let mut add = false;
        let studio = &mut self.engineer.studio;
        ui.scope_builder(egui::UiBuilder::new().max_rect(region), |ui| {
            ui.shrink_clip_rect(area.intersect(region));
            egui::ScrollArea::vertical().id_salt("arrange-stems").show(ui, |ui| {
                add = studio.place_selection(ui, session, self.pending_drop.is_none());
            });
        });
        inside.min.y = region.bottom();
        if add {
            let params = studio
                .take_command("studio.state", &json!({}))
                .map(|state| json!({"review":state["review"],"start":studio.insert_beat}));
            match params.and_then(|params| studio.take_command("studio.import", &params)) {
                Ok(_) => {
                    self.browser.select(Vec::new());
                    self.browser.stop_preview = true;
                }
                Err(error) => self.browser.studio.message = error,
            }
        }
    }

    pub(in crate::app) fn prepare_explorer(&mut self, ctx: &Context) {
        self.browser.studio.enabled = self.engineer.studio_enabled;
        if !self.engineer.studio_enabled {
            return;
        }
        let target = self.studio_target();
        let e = &mut self.engineer.explorer;
        let state = &mut self.browser;
        let studio = &mut self.engineer.studio;
        if e.target != target {
            *e = Explorer { target, ..Default::default() };
            state.studio.saved.retain(|source, _| source.is_none());
            if state.studio_source().is_some() {
                state.select(Vec::new());
                state.studio.focus = None;
                state.studio.action = None;
                state.drag = None;
                state.stop_preview = true;
                state.search.clear();
                if state.studio_source() == Some("suno") {
                    e.remote.message = "Refresh to load this project's library".into();
                }
            }
        }
        state.switch_source();
        // Splice has a panel and a folder, no rows from the library worker.
        let shown = state.studio_source().filter(|source| *source != "splice");
        let changed = e.shown != shown;
        e.shown = shown;
        if shown != Some("suno") {
            e.search_at = None;
        }
        let mut dirty = changed;
        // Audio on its way plays only while its row is still the one selected.
        if let Some(id) = studio.play_wanted()
            && (shown != Some("suno")
                || !matches!(state.selected.as_slice(), [one] if one.key == format!("{REMOTE_SONG}{id}")))
        {
            studio.cancel_play();
            e.adding = None;
            dirty = true;
        }
        let mut play = None;
        if let Some(done) = studio.poll_play(ctx) {
            let (id, wanted) = (done.0.clone(), done.2);
            play = e.played(done).map(|path| (path, e.adding.as_ref() == Some(&id)));
            if wanted {
                e.adding = None;
            }
            dirty = true;
        }
        // Audio prepared in Create is the listed song's too: no credit is asked for it again.
        if let Some((id, path)) = studio.prepared_song()
            && let Some(song) = e.remote.songs.iter_mut().find(|song| song["id"] == id && song["path"].is_null())
            && song_file(path).is_some()
        {
            song["path"] = json!(path);
            e.remote.refused.remove(id);
            dirty = true;
        }
        if let Some(reply) = studio.take_library_update() {
            let wanted = e.awaiting.take();
            let request = &reply["request"];
            if wanted.as_ref() == Some(request) {
                if e.remote.matches(request)
                    && e.search_at.is_none()
                    && (shown != Some("suno") || e.remote.query == state.search)
                {
                    e.remote.receive(&reply);
                }
            } else if wanted.is_none()
                && shown == Some("suno")
                && e.search_at.is_none()
                && request["cursor"].is_string()
                && e.remote.request(true) == *request
            {
                // The next page of the list on screen, asked for over MCP.
                e.remote.receive(&reply);
            } else if wanted.is_none() && shown == Some("suno") && e.search_at.is_none() {
                e.remote = Remote {
                    filters: request
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter(|(key, _)| {
                            matches!(key.as_str(), "limit" | "liked" | "downloaded" | "visibility" | "origin")
                        })
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect(),
                    query: request["query"].as_str().unwrap_or_default().into(),
                    location: request["source"].as_str().unwrap_or("songs").into(),
                    folder: request["folder_id"].as_str().unwrap_or_default().into(),
                    group: request["group_id"].as_str().unwrap_or_default().into(),
                    audio: request["audio_id"].as_str().unwrap_or_default().into(),
                    ..Default::default()
                };
                state.search.clone_from(&e.remote.query);
                e.remote.receive(&reply);
            }
            dirty = true;
        }
        let Some(source) = shown else {
            e.search_at = None;
            return;
        };
        if changed {
            e.selection.clear();
        }
        if source == "suno" {
            if state.search != e.remote.query || (changed && e.remote.message.is_empty() && e.awaiting.is_none()) {
                state.select(Vec::new());
                state.scroll = 0.;
                e.remote.query.clone_from(&state.search);
                if e.remote.group.is_empty() {
                    e.remote.message.clear();
                    e.remote.songs.clear();
                }
                e.remote.cursor = Value::Null;
                e.search_at = e
                    .remote
                    .group
                    .is_empty()
                    .then(|| Instant::now() + Duration::from_millis(if changed { 0 } else { 350 }));
                dirty = true;
            }
            if let Some(when) = e.search_at
                && e.awaiting.is_none()
            {
                let wait = when.saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    if let Err(error) = e.submit(studio, ctx, false) {
                        e.search_at = None;
                        e.remote.failed = true;
                        e.remote.message = error;
                    }
                    dirty = true;
                } else {
                    ctx.request_repaint_after(wait);
                }
            }
        } else {
            if !e.loaded
                && studio.browser_revision() == 0
                && !studio.browser_pending()
                && let Err(error) = studio.refresh_browser(ctx)
            {
                state.studio.message = error;
            }
            e.loaded = true;
            if e.revision != studio.browser_revision() {
                e.selection.clear();
            }
            dirty |= e.revision != studio.browser_revision()
                || e.local_pending != studio.browser_pending()
                || state.search != e.query;
            e.revision = studio.browser_revision();
            e.local_pending = studio.browser_pending();
        }
        if dirty {
            e.query.clone_from(&state.search);
            e.rebuild(state, studio);
            ctx.request_repaint();
        }
        match play {
            Some((path, true)) => self.add_fetched(&path),
            Some((path, false)) => self.play_fetched(&path),
            None => {}
        }
    }

    /// Selects the local file a remote song's row became and plays it.
    fn play_fetched(&mut self, path: &str) {
        let row = self.browser.studio.entries.iter().find(|r| r.item.path().as_deref() == Some(path.as_ref()));
        let Some(item) = row.map(|r| r.item.clone()) else { return };
        self.browser.select(vec![item]);
        // The selection itself starts nothing: Auto may be off, and this plays either way.
        self.browser.selection_changed = false;
        match browser_view::can_preview(&self.projects) {
            Ok(()) => browser_view::preview_sample(&mut self.browser, &mut self.projects, path.into(), 0.),
            Err(why) => self.browser.studio.message = why,
        }
    }

    /// Adds a listed local file on a new track, where playback starts. One undo takes it back.
    fn add_fetched(&mut self, path: &str) {
        let row = self.browser.studio.entries.iter().find(|r| r.item.path().as_deref() == Some(path.as_ref()));
        let Some(item) = row.map(|r| r.item.clone()) else { return };
        let beat = self.session().and_then(|s| s.player()).map_or(0., |p| p.monitor().start_beat());
        self.drop_items(&[item], DropTarget::NewTracks { beat: Some(beat), scene: None }, false);
    }

    /// Adds the song at `key`. One with no local file is asked for first, never with a credit.
    fn add_song(&mut self, key: &str, song: &str) -> Result<(), String> {
        let row = self.browser.studio.entries.iter().find(|r| r.item.key == key);
        if let Some(path) = row.and_then(|r| r.item.path()) {
            self.add_fetched(&path.to_string_lossy());
            return Ok(());
        }
        if self.engineer.studio.play_wanted() != Some(song) {
            self.listen_remote(key, song)?;
        }
        self.engineer.explorer.adding = Some(song.to_owned());
        Ok(())
    }

    /// Plays the remote song at `key`, or stops waiting for it.
    fn listen_remote(&mut self, key: &str, song: &str) -> Result<(), String> {
        self.engineer.explorer.adding = None;
        let studio = &mut self.engineer.studio;
        if studio.play_wanted() == Some(song) {
            studio.cancel_play();
        } else {
            let row = self.browser.studio.entries.iter().find(|r| r.item.key == key);
            let item = row.map(|r| r.item.clone()).ok_or("Choose a listed song")?;
            browser_view::can_preview(&self.projects)?;
            studio.request_play(song)?;
            self.engineer.explorer.remote.refused.remove(song);
            self.browser.select(vec![item]);
            self.browser.selection_changed = false;
            browser_view::stop_preview(&mut self.browser, &mut self.projects);
        }
        self.engineer.explorer.rebuild(&mut self.browser, &self.engineer.studio);
        Ok(())
    }

    pub(in crate::app) fn finish_explorer(&mut self, ctx: &Context) {
        let Some(source) = self.browser.studio_source().filter(|source| *source != "splice") else { return };
        if self.engineer.explorer.shown != Some(source) {
            ctx.request_repaint();
            return;
        }
        if let Some((action, key)) = self.browser.studio.action.take() {
            if action == "details" {
                let item = self.browser.studio.entries.iter().find(|r| r.item.key == key).map(|r| r.item.clone());
                if let Some(item) = item {
                    if self.browser.selected.iter().map(|s| &s.key).ne([&key]) {
                        self.browser.select(vec![item]);
                        // Reading about a song does not start it.
                        self.browser.selection_changed = false;
                    }
                    self.browser.studio.details = true;
                }
                ctx.request_repaint();
                return;
            }
            let view = &self.browser.studio;
            let song = view.songs.get(&key).cloned().unwrap_or_default();
            let title =
                view.entries.iter().find(|r| r.item.key == key).map(|r| r.item.name.clone()).unwrap_or_default();
            let result = match action {
                "play" => self.listen_remote(&key, &song),
                "add" => self.add_song(&key, &song),
                "local_copy" | "unlock" if !song.is_empty() => {
                    self.engineer.explorer.audio_choice = Some((song, title, action == "unlock"));
                    Ok(())
                }
                "suno" => match view.notes.get(&key).and_then(|note| note.link.as_ref()) {
                    Some(link) => {
                        ctx.open_url(egui::OpenUrl::new_tab(link));
                        Ok(())
                    }
                    None => Err("Suno gave no page for this song".into()),
                },
                "refresh" | "next" => self
                    .explorer_command("studio.browser.open", &json!({"source":source,"next":action=="next"}))
                    .map(|_| ()),
                "songs" | "local" | "liked" | "workspaces" | "albums" | "playlists" | "folder" => {
                    let location = if action == "folder" { view.location.trim_end_matches('s') } else { action };
                    let p = json!({"source":"suno","location":location,"folder_id":view.folders.get(&key),"query":""});
                    self.explorer_command("studio.browser.open", &p).map(|_| ())
                }
                "stems" if self.engineer.explorer.awaiting.is_some() => Err("Wait for the current page".into()),
                "stems" => {
                    let e = &mut self.engineer.explorer;
                    let group = view.groups.get(&key).cloned().unwrap_or_default();
                    e.remote = Remote { audio: song, group, ..Default::default() };
                    self.browser.search.clear();
                    self.browser.select(Vec::new());
                    self.browser.scroll = 0.;
                    let result = e.submit(&mut self.engineer.studio, ctx, false);
                    e.rebuild(&mut self.browser, &self.engineer.studio);
                    result
                }
                _ => self
                    .engineer
                    .studio
                    .create_from_browser(&song, &title, action)
                    .map(|_| self.open_studio_create(ctx, None)),
            };
            if let Err(error) = result {
                self.browser.studio.message = error;
            }
            ctx.request_repaint();
        } else if let Err(error) = self.engineer.explorer.sync_selection(&self.browser, &mut self.engineer.studio) {
            self.browser.studio.message = error;
        }
    }

    pub(in crate::app) fn explorer_command(&mut self, id: &str, p: &Value) -> Result<Value, String> {
        let ctx = self.frame_ctx.clone().unwrap_or_default();
        if id == "studio.browser.open" {
            let source = match p["source"].as_str() {
                Some("native") => None,
                Some("closed") => {
                    self.set_browser_open(false);
                    return Ok(json!({"open":false}));
                }
                Some("suno") => Some("suno"),
                Some("takes") => Some("takes"),
                Some("lyria") => Some("lyria"),
                Some("collections") => Some("collections"),
                _ => return Err("Unknown browser source".into()),
            };
            let location = p["location"].as_str();
            let folder = p["folder_id"].as_str().unwrap_or_default();
            if let Some(place) = location
                && (!matches!(
                    place,
                    "songs"
                        | "local"
                        | "liked"
                        | "workspaces"
                        | "albums"
                        | "playlists"
                        | "workspace"
                        | "playlist"
                        | "album"
                ) || (matches!(place, "workspace" | "playlist" | "album") && folder.is_empty()))
            {
                return Err("Choose a valid Suno location and folder".into());
            }
            let next = p["next"] == true;
            if next && (p.get("location").is_some() || p.get("query").is_some() || p.get("folder_id").is_some()) {
                return Err("Request the next page without changing the search".into());
            }
            if next && (source != Some("suno") || self.engineer.explorer.remote.cursor.is_null()) {
                return Err("No next page".into());
            }
            self.set_browser_open(true);
            self.browser.place = source.map(Place::Studio);
            self.browser.mode = ResultsMode::List;
            self.browser.switch_source();
            if !next && (p["location"].is_string() || p["query"].is_string()) {
                self.browser.scroll = 0.;
                self.browser.select(Vec::new());
            }
            if let Some(query) = p["query"].as_str() {
                self.browser.search = query.chars().take(300).collect();
            }
            if source == Some("suno") {
                let target = self.studio_target();
                let e = &mut self.engineer.explorer;
                if e.target != target {
                    *e = Explorer { target, ..Default::default() };
                }
                if e.awaiting.is_some() && next {
                    return Err("Wait for the current page".into());
                }
                if !next {
                    if let Some(place) = location {
                        e.remote = Remote { location: place.into(), folder: folder.into(), ..Default::default() };
                    }
                    e.remote.query.clone_from(&self.browser.search);
                    e.remote.songs.clear();
                    e.remote.cursor = Value::Null;
                    e.remote.message.clear();
                }
                e.shown = source;
                if e.awaiting.is_some() {
                    e.search_at = Some(Instant::now());
                } else {
                    e.submit(&mut self.engineer.studio, &ctx, next)?;
                }
                e.rebuild(&mut self.browser, &self.engineer.studio);
            } else if source.is_some() && !self.engineer.studio.browser_pending() {
                self.engineer.studio.refresh_browser(&ctx)?;
            }
        } else if !matches!(id, "studio.browser.list" | "studio.browser.select") {
            return Err("Unknown browser command".into());
        }
        if id != "studio.browser.list" || !(self.dialog_holds_actions() || self.settings_open) {
            self.prepare_explorer(&ctx);
        }
        let state = &mut self.browser;
        let Some(source) = state.studio_source() else {
            return Ok(json!({"open":self.settings.browser_open,"source":"native"}));
        };
        let e = &mut self.engineer.explorer;
        let mut rows = Vec::new();
        let mut selected = None;
        let mut parent = None;
        for (i, r) in state.studio.entries.iter().enumerate() {
            let key = &r.item.key;
            let local = e.files.get(key);
            let remote = state.studio.songs.get(key).or_else(|| state.studio.folders.get(key));
            let row_id = local.map(|(_, file)| file.as_str()).or_else(|| remote.map(String::as_str)).unwrap_or(key);
            if r.opens {
                parent = Some(key.clone());
            }
            if id == "studio.browser.select" && p["id"] == row_id {
                selected = Some((i, r.item.clone(), parent.clone()));
            }
            rows.push(json!({"id":row_id,"name":r.item.name,"status":r.context,"depth":r.depth,
                "available":r.item.kind==ItemKind::Sample,"take":local.map(|(take,_)|take),
                "group_id":state.studio.groups.get(key),"selected":state.selected.iter().any(|s|s.key==*key)}));
        }
        if id == "studio.browser.select" {
            let (index, item, parent) = selected.ok_or("Choose a listed browser ID")?;
            if let Some(group) = parent {
                state.open.insert(group);
                state.invalidate_studio_rows();
            }
            state.select(vec![item.clone()]);
            state.refresh_rows(&mut self.projects)?;
            if let Some(i) = state.rows().iter().position(|r| r.item.key == item.key) {
                state.scroll = i as f32 * crate::kit::theme::BROWSER_ROW;
            }
            e.sync_selection(state, &mut self.engineer.studio)?;
            for (i, r) in rows.iter_mut().enumerate() {
                r["selected"] = json!(i == index);
            }
        }
        let pending = if source == "suno" {
            e.awaiting.is_some() || e.search_at.is_some()
        } else {
            self.engineer.studio.browser_pending()
        };
        let error = if source == "suno" && e.remote.failed && !pending {
            let text = e.remote.message.as_str();
            Some(if text.contains(['/', '\\']) { "See Studio for details" } else { text })
        } else {
            None
        };
        Ok(
            json!({"source":source,"open":self.settings.browser_open,"location":state.studio.location,"query":state.search,
            "rows":rows,"more":state.studio.more,"pending":pending,"error":error,
            "group_id":(source=="suno"&&!e.remote.group.is_empty()).then_some(&e.remote.group),
            "folder_id":(source=="suno"&&!e.remote.folder.is_empty()).then_some(&e.remote.folder)}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_search_text_and_selection_never_become_a_provider_query() {
        let mut b = BrowserState::default();
        let sample = heading("local".into(), "Private");
        b.search = "private folder".into();
        b.selected = vec![sample.clone()];
        b.scroll = 42.;
        b.place = Some(Place::Studio("suno"));
        b.switch_source();
        assert!(b.search.is_empty() && b.selected.is_empty());
        b.search = "provider query".into();
        b.place = None;
        b.switch_source();
        assert_eq!(b.search, "private folder");
        assert_eq!(b.selected, vec![sample]);
        assert_eq!(b.scroll, 42.);
        b.place = Some(Place::Studio("suno"));
        b.switch_source();
        assert_eq!(b.search, "provider query");
    }

    #[test]
    fn pages_deduplicate_ids_and_preserve_duplicate_titles_without_inventing_local_files() {
        let mut remote = Remote::default();
        remote.receive(
            &json!({"ok":true,"songs":[{"id":"a","title":"Same","group_ids":["group"]}],"next_cursor":"next"}),
        );
        let page = remote.request(true);
        assert_eq!(page["cursor"], "next");
        remote.receive(&json!({"ok":true,"request":page,"songs":[{"id":"a","title":"Same"},{"id":"b","title":"Same","path":"relative.wav"}]}));
        let mut view = StudioRows::default();
        remote.render(&mut view);
        assert_eq!(view.songs.len(), 2);
        assert_eq!(view.groups["studio:suno:a"], "group");
        assert!(!view.more);
        assert!(view.entries.iter().all(|r| r.item.path().is_none()));
    }

    #[test]
    fn every_page_is_reached_and_counted_and_no_cursor_repeats() {
        let mut remote = Remote::default();
        let page = |start: usize| {
            let end = (start + 50).min(814);
            let songs: Vec<_> = (start..end).map(|n| json!({"id":format!("song-{n}"),"title":"Same"})).collect();
            (songs, if end < 814 { json!(end.to_string()) } else { json!("") })
        };
        let mut request = remote.request(false);
        let mut pages = 0;
        loop {
            let start = request["cursor"].as_str().map_or(0, |c| c.parse().unwrap());
            let (songs, next) = page(start);
            remote.receive(&json!({"ok":true,"request":request,"songs":songs,"next_cursor":next}));
            pages += 1;
            if pages == 1 {
                assert_eq!(remote.message, "50 songs loaded · more available");
            }
            if remote.cursor.is_null() {
                break;
            }
            request = remote.request(true);
        }
        assert_eq!((pages, remote.songs.len()), (17, 814));
        assert_eq!(remote.message, "814 songs · all loaded");

        // A provider that goes back to an earlier page does not keep the list open for ever.
        let mut remote = Remote::default();
        for (n, next) in ["a", "b", "a"].into_iter().enumerate() {
            let request = remote.request(n > 0);
            remote.receive(&json!({"ok":true,"request":request,"songs":[{"id":n.to_string()}],"next_cursor":next}));
        }
        assert!(remote.cursor.is_null());
        assert_eq!(remote.songs.len(), 3);
    }

    #[test]
    fn a_failed_page_keeps_the_list_and_its_place_and_an_empty_one_keeps_looking() {
        let mut remote = Remote { location: "liked".into(), query: "rare".into(), ..Default::default() };
        remote.receive(&json!({"ok":true,"request":remote.request(false),"songs":[],"next_cursor":"a"}));
        assert_eq!(remote.message, "No matches so far. Load more to keep looking.");
        let page = remote.request(true);
        remote.receive(&json!({"ok":true,"request":page,"songs":[{"id":"one"}],"next_cursor":"b"}));
        let page = remote.request(true);
        remote.receive(&json!({"ok":false,"request":page,"message":"Sign in to Suno and try again."}));
        assert_eq!((remote.songs.len(), &remote.cursor), (1, &json!("b")));
        assert_eq!(remote.request(true), page, "the same page can be asked for again");
        // A song listed twice takes the file the later page found.
        let local = std::env::temp_dir().join("one.wav");
        remote.receive(&json!({"ok":true,"request":page,"songs":[{"id":"one","path":local}]}));
        assert_eq!(remote.songs.len(), 1);
        assert_eq!(remote.songs[0]["path"], json!(local));
        assert_eq!(remote.message, "1 song · all loaded");
    }

    #[test]
    fn only_sunos_own_answer_says_a_song_needs_a_credit() {
        for (code, status, access) in [
            ("audio_locked", "Needs credit", SongAccess::NeedsCredit),
            ("unavailable", "Unavailable", SongAccess::Unavailable),
            ("access_denied", "No access", SongAccess::Ask),
            ("tool_missing", "No access", SongAccess::Ask),
            ("quota_exhausted", "Limit reached", SongAccess::Ask),
            ("sign_in_required", "Sign in", SongAccess::Ask),
            ("provider_missing", "Not connected", SongAccess::Ask),
            ("check_download", "Check download", SongAccess::Ask),
            ("suno_failed", "Remote", SongAccess::Ask),
        ] {
            let mut remote = Remote::default();
            remote.receive(&json!({"ok":true,"songs":[{"id":"a","title":"One"}]}));
            remote.refused.insert("a".into(), (code.into(), "Why".into()));
            let mut view = StudioRows::default();
            remote.render(&mut view);
            assert_eq!(view.entries[0].context.as_deref(), Some(status));
            let note = &view.notes["studio:suno:a"];
            assert_eq!((note.access, note.why.as_str()), (access, "Why"));
            let actions: Vec<_> = view.listen_actions("studio:suno:a").iter().map(|a| a.0).collect();
            assert_eq!(actions.contains(&"unlock"), code == "audio_locked", "{code}");
            assert_eq!(actions.contains(&"add"), access == SongAccess::Ask, "{code}");
            assert!(actions.contains(&"local_copy"), "{code}: a file the person has always works");
        }
    }

    #[test]
    fn remote_labels_disambiguate_suffix_collisions_across_pages() {
        let mut remote = Remote::default();
        remote.receive(&json!({"ok":true,"songs":[{"id":"a","title":"Twin","display_name":"Twin · #12345678"}],"next_cursor":"next"}));
        let mut view = StudioRows::default();
        remote.render(&mut view);
        assert_eq!(view.entries[0].item.name, "Twin · #12345678");
        let page = remote.request(true);
        remote.receive(
            &json!({"ok":true,"request":page,"songs":[{"id":"b","title":"Twin","display_name":"Twin · #12345678"}]}),
        );
        let mut view = StudioRows::default();
        remote.render(&mut view);
        assert_eq!(view.entries[0].item.name, "Twin · a");
        assert_eq!(view.entries[1].item.name, "Twin · b");
        assert_eq!(view.songs["studio:suno:b"], "b");
    }

    #[test]
    fn only_one_take_can_be_dragged_as_a_stem_group() {
        let mut b = BrowserState::default();
        b.place = Some(Place::Studio("takes"));
        b.switch_source();
        let stem =
            |key: &str| BrowserItem { key: key.into(), name: "Same".into(), kind: ItemKind::Sample, plugin: false };
        let (a, bass, c, mix) = (stem("a"), stem("bass"), stem("c"), stem("mix"));
        b.studio.stems =
            HashMap::from([("a".into(), "one".into()), ("bass".into(), "one".into()), ("c".into(), "two".into())]);
        assert!(b.studio_group(&[a.clone(), bass.clone()]));
        assert!(!b.studio_group(&[a.clone(), c.clone()]));
        b.select(vec![a.clone(), bass, c.clone()]);
        assert_eq!(b.selected, vec![c]);
        b.select(vec![a, mix.clone()]);
        assert_eq!(b.selected, vec![mix]);
        assert!(!b.studio_group(&b.selected));
    }

    #[test]
    fn a_late_reply_belongs_only_to_its_original_search_and_folder() {
        let mut remote =
            Remote { location: "album".into(), folder: "a".into(), query: "old".into(), ..Default::default() };
        let req = remote.request(false);
        assert!(remote.matches(&req));
        remote.query = "new".into();
        assert!(!remote.matches(&req));
        remote.query = "old".into();
        remote.folder = "b".into();
        assert!(!remote.matches(&req));
    }

    #[test]
    fn split_discovery_uses_both_identifiers_and_stays_read_only() {
        let r = Remote { audio: "song".into(), group: "group".into(), ..Default::default() };
        assert_eq!(r.request(false), json!({"action":"stems","audio_id":"song","group_id":"group"}));
    }
}
