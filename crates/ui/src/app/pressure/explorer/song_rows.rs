// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Suno rows keep the provider ID for actions and use human labels for the browser.
use super::{HashMap, HashSet, StudioRows, Value};
use crate::browser::SUNO_BRANCH;

fn text<'a>(song: &'a Value, field: &str, id: &str) -> Option<&'a str> {
    song[field].as_str().map(str::trim).filter(|s| !s.is_empty() && *s != id)
}

pub(super) fn title<'a>(song: &'a Value, id: &str) -> &'a str {
    // Older workers use the audio ID as the last resort for an unnamed stem.
    text(song, "title", id)
        .filter(|name| name.rsplit_once(" / ").is_none_or(|(_, part)| part != id))
        .or_else(|| text(song, "part", id))
        .unwrap_or("Untitled")
}

pub(super) fn parent<'a>(song: &'a Value, id: &str) -> Option<&'a str> {
    // An extension, cover or remix can also cite another recording. Only a named
    // stem with its own source relationship belongs in a disclosure.
    text(song, "part", id)?;
    text(song, "source_id", id)
}

pub(super) fn metadata(song: &Value, id: &str, source: Option<&str>) -> String {
    let mut lines = vec![format!("Song ID {id}")];
    for (field, label) in [("model", "Model"), ("version", "Version"), ("part", "Stem"), ("source_title", "From")] {
        if let Some(value) = text(song, field, id) {
            lines.push(format!("{label} {}", value.chars().take(112).collect::<String>()));
        }
    }
    if let Some(parent) = source {
        lines.push(format!("Source ID {parent}"));
    }
    if let Some(split) = text(song, "group_id", id) {
        lines.push(format!("Split ID {split}"));
    }
    if let Some(take) = song["take"].as_u64().or_else(|| song["take"].as_str()?.parse().ok()) {
        lines.push(format!("Take {take}"));
    }
    lines.join("\n")
}

/// Build the tree from all loaded pages, keeping the order within each sibling list.
/// A missing parent must never hide a result (especially a search for a stem).
pub(super) fn organize(view: &mut StudioRows) {
    let roots: HashSet<_> = view
        .entries
        .iter()
        .filter_map(|r| {
            let key = &r.item.key;
            if view.notes.get(key)?.parent.is_none() { view.songs.get(key) } else { None }
        })
        .collect();
    let mut children = HashMap::<_, Vec<_>>::new();
    let mut top = Vec::new();
    for mut entry in std::mem::take(&mut view.entries) {
        let key = &entry.item.key;
        if let Some(id) = view.notes.get(key).and_then(|n| n.parent.as_ref()).filter(|id| roots.contains(id)) {
            entry.depth = 1;
            children.entry(id.clone()).or_default().push(entry);
        } else {
            top.push(entry);
        }
    }

    for mut entry in top {
        let key = &entry.item.key;
        if let Some(id) = view.songs.get(key)
            && let Some(parts) = children.remove(id)
        {
            entry.opens = true;
            entry.node = Some(format!("{SUNO_BRANCH}{id}"));
            if let Some(note) = view.notes.get_mut(key) {
                let count = parts.len();
                let unit = if count == 1 { "stem" } else { "stems" };
                note.metadata.push_str(&format!("\n{count} linked {unit} loaded"));
            }
            view.entries.push(entry);
            view.entries.extend(parts);
        } else {
            view.entries.push(entry);
        }
    }

    // Ordinals are visual only and local to siblings. No title ever identifies
    // a parent, selects a version or determines a download or a drag.
    let mut first = HashMap::<_, (&str, usize)>::new();
    for entry in &view.entries {
        let key = &entry.item.key;
        let Some(note) = view.notes.get(key) else { continue };
        let family = if entry.depth == 0 { None } else { note.parent.clone() };
        let (original, n) = first.entry((family, entry.item.name.trim().to_lowercase())).or_insert((key, 0));
        *n += 1;
        if *n == 2
            && let Some(note) = view.notes.get_mut(*original)
        {
            note.mark = "Version 1".into();
        }
        if *n >= 2
            && let Some(note) = view.notes.get_mut(key)
        {
            note.mark = format!("Version {n}");
        }
    }
}
