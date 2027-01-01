// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Only the account thread opens the saved snapshot and runs the offline exporter.
use super::*;
use std::sync::{Arc, mpsc::Sender};
use suhina_plugins::library::{Library, host_next_to_this_program, settings_folder};
use suhina_session::{ExportProgress, Projects, export_from_with_progress};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Scratch {
    fn new() -> Option<Self> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).ok()?;
        let path = std::env::temp_dir().join(format!("pressure-preview-{:032x}", u128::from_be_bytes(bytes)));
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&path).ok()?;
        Some(Self(path))
    }
}

fn library() -> Library {
    let folder = if cfg!(test) { None } else { settings_folder() };
    Library::new(folder, host_next_to_this_program())
}

fn external(d: &suhina_engine::model::Device) -> bool {
    use suhina_engine::model::DeviceKind;
    matches!(
        d.kind,
        DeviceKind::Vst3 { .. }
            | DeviceKind::Vst2 { .. }
            | DeviceKind::Clap { .. }
            | DeviceKind::Au { .. }
            | DeviceKind::Au3 { .. }
            | DeviceKind::Foreign { .. }
    )
}

pub(super) fn plugin_list(session: &Session) -> Vec<String> {
    let mut list = Vec::new();
    for c in &session.project().channels {
        for (_, d) in suhina_engine::model::walk_devices(&c.devices) {
            if external(d) {
                list.push(format!("{} on {}", d.plugin_name(), c.name));
            }
        }
    }
    list
}

fn missing(path: &Path) -> String {
    use suhina_engine::model::{DeviceKind, walk_devices};
    let Ok(project) = suhina_project_file::read_file(path) else {
        return "Could not check plug-ins before opening.".into();
    };
    let catalog = library().enabled_catalog();
    let mut names = std::collections::BTreeSet::new();
    for channel in &project.channels {
        for (_, d) in walk_devices(&channel.devices) {
            if external(d)
                && suhina_session::device_plugin(&catalog, d).is_none_or(|(found, _)| {
                    matches!(d.kind, DeviceKind::Vst3 { .. } | DeviceKind::Vst2 { .. } | DeviceKind::Clap { .. })
                        && !found.plugin.path.exists()
                })
            {
                names.insert(d.plugin_name().to_owned());
            }
        }
    }
    if names.is_empty() {
        String::new()
    } else {
        format!(
            "Missing plug-ins: {}. The project may sound different.",
            names.into_iter().collect::<Vec<_>>().join(", ")
        )
    }
}

mod bitrate;
mod transfer;

fn render(
    path: &Path,
    output: &Path,
    progress: &ExportProgress,
    tx: &Sender<Value>,
    record: impl FnOnce(&Session),
) -> Result<(), &'static str> {
    if progress.cancelled() {
        return Err("cancelled");
    }
    let missing_plugins = !missing(path).is_empty();
    let (mut session, warnings) = Session::open(path).map_err(|_| "render")?;
    let mut projects = Projects::with_library(library());
    if !warnings.is_empty() || !projects.load_audio(&mut session).is_empty() {
        return Err("audio");
    }
    record(&session);
    if missing_plugins {
        return Err("plugin");
    }
    let mut data = session.export_data();
    data.plugins = Some(projects.plugin_env());
    let wav = output.with_extension("wav");
    let result = export_from_with_progress(
        &data,
        &json!({"path":wav,"format":"wav","bitDepth":"32f","sampleRate":48000}),
        progress,
    )
    .map_err(|e| {
        if progress.cancelled() {
            "cancelled"
        } else if e.message().contains("too long") || e.message().contains("the limit is") {
            "long"
        } else {
            "render"
        }
    })?;
    if result["misses"] != 0 || !result["warnings"].as_array().is_some_and(Vec::is_empty) {
        return Err("plugin");
    }
    drop(data);
    drop(session);
    tx.send(json!({"previewStage":"encode"})).map_err(|_| "cancelled")?;
    bitrate::encode(&wav, output, progress, tx)
}

pub(super) fn process(
    mut request: Value,
    progress: Option<Arc<ExportProgress>>,
    tx: &Sender<Value>,
    mut review: impl FnMut(Value) -> Result<Value, String>,
) -> Value {
    if request["action"] == "cloud_restore" {
        let mut reply = transfer::download(request, progress, tx, review);
        if reply["state"] == "cloud_restored"
            && let Some(path) = reply["path"].as_str()
        {
            reply["missingPlugins"] = json!(missing(Path::new(path)));
        }
        return reply;
    }
    let scratch = progress.as_ref().and_then(|_| Scratch::new());
    if let Some(dir) = &scratch {
        request["previewRoot"] = json!(dir.0);
    }
    let playable = request["playableV1"] == true;
    let email = request["email"].clone();
    let mut reply = review(request).unwrap_or_default();
    if reply["state"] == "copy_imported"
        && let Some(path) = reply["path"].as_str()
    {
        reply["missingPlugins"] = json!(missing(Path::new(path)));
    }
    if reply["state"] == "cloud_saved"
        && let (Some(dir), Some(progress), Some(path)) = (scratch, progress, reply["snapshot"].as_str())
    {
        let path = Path::new(path);
        let out = dir.0.join("preview.mp3");
        if !path.starts_with(&dir.0) || tx.send(json!({"previewStage":"render"})).is_err() {
            return reply;
        }
        let mut recorded = Ok(false);
        let result = render(path, &out, &progress, tx, |session| {
            if playable && suhina_session::playable::estimate(session.project()) != 0 {
                let _ = tx.send(json!({"previewStage":"placements"}));
                recorded = suhina_session::playable::write(
                    session.project(),
                    session.audio(),
                    reply["sha256"].as_str().unwrap_or_default(),
                    &dir.0,
                    || progress.cancelled(),
                )
                .map(|v| v.is_some());
                let _ = tx.send(json!({"previewStage":"render"}));
            }
        });
        if let Err(reason) = result {
            reply["previewError"] = json!(reason);
        } else if progress.cancelled() || tx.send(json!({"previewStage":"upload"})).is_err() {
            reply["previewError"] = json!("cancelled");
        } else {
            let upload = json!({"op":"account","action":"cloud_preview","email":email,"id":reply["id"],"sha256":reply["sha256"],"path":out});
            let receipt = review(upload).unwrap_or_default();
            reply["preview"] = json!(receipt["state"] == "cloud_preview_saved");
            if reply["preview"] != true {
                reply["previewError"] = json!("cloud");
            }
            reply["ownerChanged"] = json!(matches!(receipt["error"].as_str(), Some("expired" | "changed_account")));
        }
        if recorded != Ok(false) {
            let mut ok = false;
            if recorded == Ok(true) && reply["ownerChanged"] != true && !progress.cancelled() {
                let _ = tx.send(json!({"previewStage":"pages"}));
                let upload = json!({"op":"account","action":"cloud_playable","email":email,"id":reply["id"],"sha256":reply["sha256"],"directory":dir.0});
                let receipt = transfer::download(upload, Some(progress.clone()), tx, review);
                ok = receipt["state"] == "playable_saved";
                if !ok {
                    reply["playableError"] = receipt["error"].clone();
                }
                if matches!(receipt["error"].as_str(), Some("expired" | "changed_account")) {
                    reply["ownerChanged"] = json!(true);
                }
            }
            reply["playable"] = json!(ok);
        }
    }
    reply
}

#[cfg(test)]
#[test]
fn cancelled_preview_never_exports() {
    let dir = Scratch::new().unwrap();
    let out = dir.0.join("preview.mp3");
    let progress = ExportProgress::default();
    progress.cancel();
    assert_eq!(render(&dir.0.join("absent.p1proj"), &out, &progress, &channel().0, |_| {}), Err("cancelled"));
    assert!(!out.exists());
}

impl App {
    pub(super) fn poll_cloud_audio(&mut self, ctx: &egui::Context) {
        use crate::browser::browser_view;
        let cloud = &mut self.account.cloud;
        if std::mem::take(&mut cloud.stop_audio)
            && let Some(key) = cloud.playing.take()
            && self.browser.preview_active_for(&key)
        {
            browser_view::stop_preview(&mut self.browser, &mut self.projects);
        }
        if let Some(path) = cloud.audio.take()
            && self.account.open
        {
            if browser_view::can_preview(&self.projects).is_err() {
                self.account.message = "No audio output is available for this preview.";
                return;
            }
            cloud.playing = Some(path.display().to_string());
            browser_view::preview_sample(&mut self.browser, &mut self.projects, path, 0.);
        }
        if let Some(key) = &cloud.playing {
            if self.browser.preview_active_for(key)
                && browser_view::poll_preview(ctx, &mut self.browser, &mut self.projects, self.settings.preview_volume)
                    .is_err()
            {
                self.account.message = "Could not play the downloaded preview.";
            }
            if !self.browser.preview_active_for(key) {
                cloud.playing = None;
            }
        }
    }
}

#[test]
fn preview_uses_snapshot_and_failure_preserves_save() {
    let (tx, rx) = channel();
    let progress = Arc::new(ExportProgress::default());
    let mut upload = false;
    let reply =
        process(json!({"action":"cloud_save","email":"owner@example.invalid"}), Some(progress), &tx, |request| {
            if request["action"] == "cloud_save" {
                let snapshot = Path::new(request["previewRoot"].as_str().unwrap()).join("snapshot.p1proj");
                let mut demo = suhina_session::demo_project();
                for lane in &mut demo.arrangement.lanes {
                    lane.clips.truncate(1);
                    if let Some(clip) = lane.clips.first_mut() {
                        clip.start = 0.;
                        clip.length = 2.;
                    }
                }
                let mut session = Session::new(demo);
                session.execute("device.add", &json!({"track":2,"id":"subtractive"})).unwrap();
                session.save(&snapshot, false).unwrap();
                return Ok(json!({"state":"cloud_saved","id":"test","sha256":"saved","snapshot":snapshot}));
            }
            assert_eq!(request["action"], "cloud_preview");
            assert_eq!(request["email"], "owner@example.invalid");
            assert_eq!(request["sha256"], "saved");
            assert!(std::fs::metadata(request["path"].as_str().unwrap()).unwrap().len() > 1024);
            upload = true;
            Ok(json!({"error":"changed_account"}))
        });
    assert_eq!(reply["state"], "cloud_saved");
    assert!(upload);
    assert_eq!(reply["ownerChanged"], true);
    assert_eq!(reply["preview"], false);
    assert!(rx.try_iter().count() >= 3);
}

#[test]
fn cancelled_after_save_skips_the_preview_request() {
    let (tx, rx) = channel();
    let progress = Arc::new(ExportProgress::default());
    let mut calls = 0;
    let result = process(json!({"action":"cloud_save"}), Some(progress.clone()), &tx, |v| {
        calls += 1;
        progress.cancel();
        let snapshot = Path::new(v["previewRoot"].as_str().unwrap()).join("project.p1proj");
        Ok(json!({"state":"cloud_saved","snapshot":snapshot}))
    });
    assert_eq!(result["previewError"], "cancelled");
    assert_eq!(calls, 1);
    assert_eq!(result["state"], "cloud_saved");
    assert_eq!(rx.try_iter().count(), 1);
}

#[test]
fn missing_device_is_named_without_loading_it() {
    let scratch = Scratch::new().unwrap();
    let path = scratch.0.join("missing.p1proj");
    let mut session = Session::new(suhina_session::demo_project());
    session.execute("device.add", &json!({"track":2,"id":"subtractive"})).unwrap();
    let mut project = session.project().clone();
    let device = project.channels.iter_mut().flat_map(|c| c.devices.iter_mut()).next().unwrap();
    device.kind = suhina_engine::model::DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() };
    device.name = "Fixture Synth".into();
    suhina_project_file::write_file(&path, &project).unwrap();
    assert!(missing(&path).contains("Fixture Synth"));
}

#[cfg(test)]
mod freeze;
