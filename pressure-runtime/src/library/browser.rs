// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Map browser scopes to the fixed set of read-only Suno routes.
use super::*;

fn route(v: &V) -> R<(&'static str, &'static str, V)> {
    let q = v["query"].as_str().unwrap_or("").trim();
    if q.len() > 4096 {
        return Err("Query too long".into());
    }
    let source = v["source"].as_str().unwrap_or("songs");
    let (tool, field) = match source {
        "songs" | "workspace" if !q.is_empty() => ("library-search", "items"),
        "songs" | "workspace" => ("library-list", "items"),
        "liked" => ("library-liked", "items"),
        "workspaces" => ("workspaces-list", "workspaces"),
        "playlists" => ("playlists-list", "playlists"),
        "albums" => ("albums-list", "albums"),
        "playlist" => ("playlists-list-clips", "items"),
        "album" => ("albums-list-clips", "items"),
        "models" => ("custom-models-list", "custom_models"),
        "voices" => ("voices-list", "voices"),
        _ => return Err("Invalid source".into()),
    };
    let mut args = json!({});
    if source != "workspaces" {
        let limit = v["limit"].as_u64().unwrap_or(50);
        if !(1..=50).contains(&limit) {
            return Err("Invalid limit".into());
        }
        args["limit"] = json!(limit);
    }
    if let Some(cursor) = v["cursor"].as_str().filter(|s| !s.is_empty()) {
        if cursor.len() > 8192 {
            return Err("Invalid cursor".into());
        }
        args["cursor"] = json!(cursor);
    }
    if !q.is_empty() && !matches!(source, "liked" | "album" | "playlist") {
        args["query"] = json!(q)
    }
    if matches!(source, "workspace" | "album" | "playlist") {
        args[if source == "workspace" { "workspace_id" } else { "id" }] = json!(uid(&v["folder_id"])?);
    }
    if matches!(source, "songs" | "workspace") {
        for key in ["liked", "downloaded", "origin", "visibility"] {
            if v[key].is_null() {
                continue;
            }
            let valid = match key {
                "origin" => matches!(v[key].as_str(), Some("upload" | "cover" | "extension" | "remaster")),
                "visibility" => matches!(v[key].as_str(), Some("public" | "private")),
                _ => v[key].is_boolean(),
            };
            if !valid {
                return Err("Invalid filter".into());
            }
            args[key] = v[key].clone();
        }
    }
    if matches!(source, "voices" | "models") && !v["collection"].is_null() {
        if !matches!(
            (source, v["collection"].as_str()),
            (_, Some("own")) | ("voices", Some("loved")) | ("models", Some("shared"))
        ) {
            return Err("Invalid collection".into());
        }
        args["collection"] = v["collection"].clone();
    }
    Ok((tool, field, args))
}

// Optional facts of a song. A field the provider leaves out, or gives in another
// shape, stays null. The day alone is kept of a timestamp.
fn day(row: &V) -> V {
    let date = row["created_at"].as_str().and_then(|s| s.get(..10)).filter(|s| {
        s.bytes().enumerate().all(|(i, c)| if matches!(i, 4 | 7) { c == b'-' } else { c.is_ascii_digit() })
    });
    json!(date)
}

// Only a plain suno.com page. The editor opens it in the person's own browser.
pub(super) fn page_link(row: &V) -> V {
    let link = row["song_url"].as_str().filter(|s| {
        s.len() <= 256
            && s.strip_prefix("https://suno.com/").is_some_and(|path| {
                !path.is_empty() && path.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'/'))
            })
    });
    json!(link)
}

fn seconds(row: &V) -> V {
    let found = [
        &row["duration_seconds"],
        &row["duration_s"],
        &row["duration"],
        &row["metadata"]["duration_s"],
        &row["metadata"]["duration"],
    ]
    .into_iter()
    .find_map(V::as_f64)
    .filter(|n| *n > 0. && *n <= 86_400.);
    json!(found)
}

// Each verified pair gets an independent local marker, even for pending splits.
pub(super) fn remember(root: &Path, audio: &str, group: &str) -> R<()> {
    let dir = root.join("SunoSplits").join(Uuid::parse_str(audio)?.to_string());
    let name = stem_group_id(group)?;
    if !dir.join(&name).exists() {
        publish(&dir, &name, b"")?;
    }
    Ok(())
}

fn known(root: &Path, id: &str) -> Vec<String> {
    let mut ids: Vec<_> = fs::read_dir(root.join("SunoSplits").join(id))
        .into_iter()
        .flatten()
        .flatten()
        .take(128)
        .filter_map(|entry| stem_group_id(entry.file_name().to_str()?).ok())
        .collect();
    ids.sort();
    ids
}

// Retain only bounded labels. Never write a provider response, signed URL or prompt.
fn label(value: &V) -> Option<String> {
    match value {
        V::Number(n) => Some(n.to_string()),
        V::String(s) if s.len() <= 192 && !s.contains(['/', '?', '#', '=', '\\']) => {
            let value = clean(s);
            (!matches!(value.as_str(), "" | "?" | "null")).then_some(value)
        }
        _ => None,
    }
}

fn details(row: &mut V, data: &V) {
    for (key, aliases) in [
        ("model", &["model", "model_name", "model_id", "mv"][..]),
        ("version", &["version", "model_version", "major_model_version"][..]),
        ("take", &["take", "take_number"][..]),
    ] {
        if row[key].is_null()
            && let Some(text) =
                [data, &data["metadata"]].into_iter().find_map(|v| aliases.iter().find_map(|k| label(&v[*k])))
        {
            row[key] = json!(text);
        }
    }
}

pub(super) fn remember_details(dir: &Path, data: &V) {
    let mut metadata = json!({});
    details(&mut metadata, data);
    if metadata != json!({}) && !dir.join("details.json").exists() {
        let _ = publish(dir, "details.json", metadata.to_string().as_bytes());
    }
}

fn sidecar(path: &Path) -> Option<V> {
    let file = path.symlink_metadata().ok()?;
    if !file.is_file() || file.len() > 4096 || path.parent()?.is_symlink() {
        return None;
    }
    serde_json::from_reader(fs::File::open(path).ok()?.take(4097)).ok()
}

pub(super) fn local_title(path: &Path) -> &str {
    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Local audio");
    title.strip_prefix("Suno - ").or_else(|| title.strip_prefix("Local - ")).unwrap_or(title)
}

// Trust a saved split only when both sides of the receipt agree. A remix, a title
// suffix or a bare source_id is not evidence that this is a stem.
pub(super) fn annotate(root: &Path, id: &str, song: &mut V, provider: &V) {
    song["group_ids"] = json!(known(root, id));
    details(song, provider);
    if let Some(dir) = song["path"].as_str().and_then(|p| Path::new(p).parent())
        && let Some(meta) = sidecar(&dir.join("details.json"))
    {
        details(song, &meta);
    }
    let stored = sidecar(&root.join("StemGroups").join(format!("{id}.json")));
    for (saved, entry) in
        stored.iter().map(|entry| (true, entry)).chain([(false, provider), (false, &provider["metadata"])])
    {
        let Ok(source) = uid(&entry["source_id"]) else { continue };
        if source == id {
            continue;
        }
        let Some(part) = label(&entry["stem_type"]).or_else(|| label(&entry["part"])).filter(|part| part != id) else {
            continue;
        };
        let group = ["group", "group_id", "stem_group_id"]
            .iter()
            .find_map(|k| entry[*k].as_str().and_then(|v| stem_group_id(v).ok()));
        let Some(group) = group else { continue };
        if saved && !known(root, &source).contains(&group) {
            continue;
        }
        song["source_id"] = json!(source);
        song["part"] = json!(part);
        song["group_id"] = json!(group);
        details(song, entry);
        if let Some(title) = entry["source_title"]
            .as_str()
            .map(clean)
            .filter(|s| !s.is_empty())
            .or_else(|| cached_in(root, &source, None).map(|path| clean(local_title(&path))))
        {
            song["source_title"] = json!(title);
        }
        break;
    }
}

// A provider page can arrive in any order. Never infer a take number from its position.
pub(super) fn take_label(title: &str, id: &str, duration: &V, estimated: bool) -> String {
    let suffix = id.get(id.len().saturating_sub(8)..).unwrap_or(id);
    let time = duration
        .as_f64()
        .filter(|s| *s > 0. && *s <= 86400.)
        .map(|s| {
            let n = s.round() as u32;
            let mark = if estimated { "≈" } else { "" };
            format!(" · {mark}{}:{:02}", n / 60, n % 60)
        })
        .unwrap_or_default();
    format!("{title}{time} · #{suffix}")
}

pub(super) fn list(root: &Path, v: &V, read: impl FnOnce(&str, V) -> R<V>) -> R<V> {
    if v["source"] == "local" {
        return super::play::on_disk(root, v);
    }
    let (tool, field, args) = route(v)?;
    let q =
        if args["query"].is_null() { v["query"].as_str().unwrap_or("").trim().to_lowercase() } else { String::new() };
    let asked = args["cursor"].clone();
    let data = match read(tool, args) {
        Ok(data) => data,
        Err(err) => return Ok(play::explain(&err.to_string(), "Could not read this Suno page. Try again.")),
    };
    // An empty or repeated cursor would start the list over instead of ending it.
    let next = data["next_cursor"].as_str().filter(|c| !c.is_empty() && c.len() <= 8192 && asked != **c);
    let rows = data[field].as_array().ok_or("Missing list")?;
    let mut songs = vec![];
    let mut seen = std::collections::HashSet::new();
    // Bound the whole page, even if several older downloads lack covers.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    for row in rows.iter().take(512) {
        let id = if matches!(field, "voices" | "custom_models") {
            let Some(id) = create::provider_id(&row["id"]) else { continue };
            id.to_owned()
        } else {
            let Ok(id) = uid(&row["id"]) else { continue };
            id
        };
        let title = row["title"].as_str().or_else(|| row["name"].as_str()).unwrap_or("Untitled");
        let style = row["metadata"]["style"].as_str().unwrap_or("");
        if !q.is_empty() && !title.to_lowercase().contains(&q) && !style.to_lowercase().contains(&q) {
            continue;
        }
        if field == "items" && !seen.insert(id.clone()) {
            continue;
        }
        let mut song = json!({"id":id,"title":clean(title),"status":row["status"],"can_use":row["can_use"].as_bool().unwrap_or(true),"group_ids":[],"path":null});
        if field == "items" {
            let local = cached_in(root, &id, None);
            if let Some(dir) = local.as_deref().and_then(Path::parent)
                && let Some(left) = deadline.checked_duration_since(std::time::Instant::now())
            {
                cover::cache(dir, row, left);
            }
            super::music::from_provider(&mut song, row);
            if let Some(path) = local.as_deref() {
                super::music::from_file(&mut song, path);
            }
            song["path"] = json!(local);
            annotate(root, &id, &mut song, row);
            song["style"] = json!(clean(style));
            song["created_at"] = day(row);
            song["song_url"] = page_link(row);
            if let Some(url) = cover::artwork(row) {
                song["thumbnail_url"] = json!(url);
            }
            song["duration_seconds"] = seconds(row);
            song["display_name"] = json!(take_label(&clean(title), &id, &song["duration_seconds"], false));
        }
        songs.push(song);
    }
    if field == "items" {
        let titles = rows
            .iter()
            .take(512)
            .filter_map(|r| Some((uid(&r["id"]).ok()?, clean(r["title"].as_str()?))))
            .collect::<std::collections::HashMap<_, _>>();
        for song in &mut songs {
            if let Some(title) =
                song["source_id"].as_str().and_then(|id| titles.get(id)).filter(|title| !title.is_empty())
            {
                song["source_title"] = json!(title);
            }
        }
    }
    Ok(json!({"ok":true,"message":format!("{} results",songs.len()),"songs":songs,"next_cursor":next}))
}

pub(super) fn group(root: &Path, source: &str, group: &str, data: &V) -> R<V> {
    if (!data["source_id"].is_null() && uid(&data["source_id"])? != source)
        || (!data["group_id"].is_null() && stem_group_id(data["group_id"].as_str().unwrap_or_default())? != group)
    {
        return Err("Suno returned a different split".into());
    }
    if matches!(data["status"].as_str(), Some("complete" | "pending" | "partial")) {
        remember(root, source, group)?;
    }
    let mut rows = vec![];
    for item in data["stems"].as_array().into_iter().flatten().take(24) {
        let Ok(id) = uid(&item["audio_id"]) else { continue };
        if id == source || !item["source_id"].is_null() && uid(&item["source_id"]).as_deref().ok() != Some(source) {
            continue;
        }
        if !matches!(item["status"].as_str(), None | Some("complete" | "ready")) {
            continue;
        }
        let part = ["stem_type", "part", "type", "name"].iter().find_map(|k| item[*k].as_str()).unwrap_or(&id);
        let n = label(&item["take"]).unwrap_or_else(|| "?".to_string());
        let folder = root.join("StemGroups");
        let name = format!("{id}.json");
        let mut receipt = json!({"group":group,"source_id":source,"take":n,"part":clean(part)});
        details(&mut receipt, item);
        if let Some(title) = data["source_title"].as_str().map(clean).filter(|s| !s.is_empty()) {
            receipt["source_title"] = json!(title);
        }
        if !folder.is_symlink() && !folder.join(&name).exists() {
            publish(&folder, &name, &serde_json::to_vec(&receipt)?)?;
        }
        let path = cached_in(root, &id, None);
        let mut row = json!({"title":format!("Take {n} / {part}"),"take":n,"id":id,"audio_id":id,"source_id":source,"group_id":group,"part":part,"status":item["status"],"path":path});
        details(&mut row, item);
        super::music::from_provider(&mut row, item);
        if let Some(path) = path.as_deref() {
            super::music::from_file(&mut row, path);
        }
        rows.push(row);
    }
    let missing = data["stems"].as_array().map_or(0, Vec::len).saturating_sub(rows.len());
    let status = match data["status"].as_str() {
        Some("partial") => "Partial split",
        Some("pending") => "Split pending",
        Some("error") => "Split failed",
        _ => "Split",
    };
    Ok(
        json!({"ok":!rows.is_empty(),"missing":missing,"status":data["status"],"message":format!("{status} - {} ready, {missing} unavailable. Retry if pending.",rows.len()),"songs":rows,"data":{"stems":rows,"status":data["status"]}}),
    )
}

#[cfg(test)]
#[path = "browser_tests.rs"]
mod tests;
