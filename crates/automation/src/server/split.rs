// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `separation.separate` and `separation.splitBands` for an agent attached to the window. Loading
//! a model and running it takes minutes, so only short checks and the final edit run on the
//! window's thread; the model and the files are a blocking worker's (docs/spec/stem-separation.md
//! › Attached agents).

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

const RUNNING: &str = "another agent's separation is still running or stopping; try again when it has ended";

pub(super) fn is_split(id: &str) -> bool {
    matches!(id, "separation.separate" | "separation.splitBands")
}

/// Whether a tool call asks for a split, alone or as a step of a batch.
pub(super) fn requests_split(request: &CallToolRequestParams) -> bool {
    let Some(args) = &request.arguments else { return false };
    let split = |step: &Value| step["id"].as_str().is_some_and(is_split);
    match request.name.as_ref() {
        "command_run" => args.get("id").and_then(Value::as_str).is_some_and(is_split),
        "command_batch" => args.get("steps").and_then(Value::as_array).is_some_and(|steps| steps.iter().any(split)),
        _ => false,
    }
}

/// The stems go beside the project, even when no path was supplied by the caller: refuses when the
/// project is not saved or its folder may not be written.
pub(super) fn check_folder(workspace: &Workspace, session: &Session) -> Result<(), String> {
    let folder = session.source().and_then(Path::parent).ok_or("save the project before separating audio")?;
    workspace.writable_folder(folder)?;
    workspace.writable_new_folder(&folder.join("Separated").display().to_string())?;
    Ok(())
}

/// The one split an app runs for agents at a time, since a model takes gigabytes. The worker
/// holds it, so a call that was dropped keeps its turn until its worker has stopped.
struct Turn(Arc<AtomicBool>);

impl Turn {
    fn take(running: Arc<AtomicBool>) -> Result<Self, String> {
        if running.swap(true, Ordering::AcqRel) { Err(RUNNING.into()) } else { Ok(Self(running)) }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Stops the worker at its next window when the call is dropped.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

async fn work<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| format!("separation worker failed: {e}"))?
}

/// Runs `then` with `made` on a frame once project `id` neither plays nor records. The person may
/// play the project while the worker runs, and stems are added only to a stopped one; `made` is
/// dropped, and its files with it, when the call or the connection ends first.
async fn when_stopped<M: Send + 'static, T: Send + 'static>(
    app: &AppHost,
    id: ProjectId,
    made: M,
    then: impl FnOnce(&mut Session, &Workspace, M) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let mut ready = Some((made, then));
    app.poll(move |projects, cancelled| {
        if cancelled {
            ready = None;
            return Some(Err("the separation was cancelled; nothing was added".into()));
        }
        let Some(session) = projects.get(id) else {
            ready = None;
            return Some(Err("the project was closed during separation; nothing was added".into()));
        };
        if session.separation_waits() {
            return None;
        }
        // Permissions as they are now, not as they were when the split began.
        let workspace = Files::PerProject.workspace(projects, Some(id));
        let (made, then) = ready.take()?;
        Some(projects.session_mut(Some(id)).map_err(String::from).and_then(|session| then(session, &workspace, made)))
    })
    .await
}

/// One attached split, on the project `p` names or the one active now, which it keeps.
pub(super) async fn run(app: &AppHost, p: RunParams) -> Result<Value, String> {
    let RunParams { expected_target, id: command, params, project } = p;
    let running = Arc::clone(&app.splitting);
    let target = project.map(ProjectId);
    let (id, job, turn) = app
        .run(move |projects| {
            if let Some(expected) = expected_target {
                check_target(projects, target, &expected)?;
            }
            let id = target.or_else(|| projects.active()).ok_or("no project is open")?;
            let workspace = Files::PerProject.workspace(projects, Some(id));
            let params = confine(&workspace, &command, params.unwrap_or_else(|| json!({})), None)?;
            let session = projects.session_mut(Some(id)).map_err(String::from)?;
            check_folder(&workspace, session)?;
            let job = session.prepare_separation_command(&command, &params).map_err(String::from)?;
            Ok((id, job, Turn::take(running)?))
        })
        .await?;
    let stop = Arc::new(AtomicBool::new(false));
    let _stop = StopOnDrop(Arc::clone(&stop));
    let split = async {
        let cancel = Arc::clone(&stop);
        let (stems, turn) =
            work(move || Ok((job.separate(&cancel, &mut |_, _| {}).map_err(String::from)?, turn))).await?;
        // Asked again before anything is written: the clip and the folder may have changed.
        let stems = when_stopped(app, id, stems, |session, workspace, stems| {
            check_folder(workspace, session)?;
            session.check_separation(stems.job()).map_err(String::from)?;
            Ok(stems)
        })
        .await?;
        let cancel = Arc::clone(&stop);
        let (result, _turn) = work(move || Ok((stems.write(&cancel).map_err(String::from)?, turn))).await?;
        when_stopped(app, id, result, |session, _, result| session.finish_separation(result).map_err(String::from))
            .await
    };
    tokio::select! {
        biased;
        result = split => result,
        () = app.withdrawn() => Err("the connection ended during separation".into()),
    }
}
