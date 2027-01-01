// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

/// Remaps a copied clip's stage inputs through `map`, copying any input content not yet in the
/// project (from `available`, or from the project when the copy stays in it) to a content of its
/// own. The caller puts the clip's new content id in `map` before calling, so a stage that reads
/// the clip's own content follows it.
pub(crate) fn remap_stage_inputs(
    project: &mut Project,
    clip: &mut Clip,
    available: &[ClipContent],
    map: &mut std::collections::BTreeMap<ContentId, ContentId>,
) -> Result<(), CommandError> {
    for stage in &mut clip.audio.ara_stages {
        if let Some(&id) = map.get(&stage.input) {
            stage.input = id;
            continue;
        }
        let source = available
            .iter()
            .find(|c| c.id == stage.input)
            .or_else(|| project.content(stage.input))
            .cloned()
            .ok_or("a copied clip's ARA stage input is missing")?;
        let id = crate::commands::new_content_id(project)?;
        project.contents.push(ClipContent { id, linked: false, ..source });
        map.insert(stage.input, id);
        stage.input = id;
    }
    Ok(())
}

/// The clip hosts an ARA edit names: its live owner and the hosts of its printed stages, with
/// their names and kinds so a copy on another track or project can make matching hosts there.
pub(crate) fn host_devices(project: &Project, clips: &[Clip]) -> Vec<(DeviceId, String, suhina_model::DeviceKind)> {
    let mut ids: Vec<DeviceId> = Vec::new();
    for clip in clips {
        if let Some(id) = clip.ara.filter(|id| id.is_some())
            && !ids.contains(&id)
        {
            ids.push(id);
        }
        for stage in &clip.audio.ara_stages {
            if !ids.contains(&stage.host) {
                ids.push(stage.host);
            }
        }
    }
    ids.into_iter()
        .filter_map(|id| project.all_devices().find(|d| d.id == id).map(|d| (id, d.name.clone(), d.kind.clone())))
        .collect()
}

/// Removes a clip's ARA editing for a copy that starts on another track without edits: its
/// source goes back to the audio before the first printed stage, and its stages and live owner
/// are dropped.
pub(crate) fn strip_edits(clip: &mut Clip) {
    if clip.ara.is_none() && clip.audio.ara_stages.is_empty() {
        return;
    }
    if let Some(first) = clip.audio.ara_stages.first() {
        clip.content = first.input;
        clip.offset = 0.0;
        clip.loop_range = None;
    }
    clip.audio.ara_stages.clear();
    clip.ara = None;
}
