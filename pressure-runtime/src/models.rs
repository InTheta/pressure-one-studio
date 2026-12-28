// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Read only model identifiers from local CLI catalogs. Do not look at auth, settings or history.
use super::*;
use std::collections::BTreeSet;

fn root(variable: &str, fallback: &str) -> Option<PathBuf> {
    match env::var_os(variable) {
        Some(dir) if !dir.is_empty() => Path::new(&dir).is_absolute().then(|| PathBuf::from(dir)),
        _ => Some(platform::user_home()?.join(fallback)),
    }
}

fn catalog(file: &Path, claude: bool) -> Option<Vec<String>> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let meta = fs::symlink_metadata(file).ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let data: V = serde_json::from_reader(fs::File::open(file).ok()?.take(LIMIT)).ok()?;
    let list = if claude {
        if data["catalog"]["surface"] != "cc" {
            return None;
        }
        data["catalog"]["config"]["models"].as_array()?
    } else {
        data["models"].as_array()?
    };
    let mut seen = BTreeSet::new();
    Some(
        list.iter()
            .filter_map(|m| {
                if m["disabled"] == true {
                    return None;
                }
                let id = if claude {
                    if !matches!(m["section"].as_str(), Some("main" | "overflow")) {
                        return None;
                    }
                    m["id"].as_str()?
                } else {
                    if m["visibility"] != "list" {
                        return None;
                    }
                    m["slug"].as_str()?
                };
                (!id.is_empty()
                    && id.len() <= 96
                    && !id.starts_with('-')
                    && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && seen.insert(id))
                .then(|| id.to_owned())
            })
            .take(32)
            .collect(),
    )
}

fn claude_models(dir: &Path) -> Option<Vec<String>> {
    let latest = fs::read_dir(dir)
        .ok()?
        .flatten()
        .take(128)
        .filter(|entry| {
            entry.path().extension().is_some_and(|e| e == "json") && entry.file_type().is_ok_and(|kind| kind.is_file())
        })
        .max_by_key(|entry| entry.metadata().and_then(|m| m.modified()).ok())?;
    catalog(&latest.path(), true)
}

pub(super) fn discover() -> V {
    let codex = root("CODEX_HOME", ".codex").and_then(|dir| catalog(&dir.join("models_cache.json"), false));
    let claude = root("CLAUDE_CONFIG_DIR", ".claude").and_then(|dir| claude_models(&dir.join("cache/model-catalog")));
    json!({"Codex":codex.unwrap_or_default(),"Claude Code":claude.unwrap_or_default()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_visible_safe_ids_are_offered_in_catalog_order() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("catalog.json");
        fs::write(&path,json!({"models":[{"slug":"gpt-new","visibility":"list"},{"slug":"hidden","visibility":"hide"},
        {"slug":"gpt-new","visibility":"list"},{"slug":"--help","visibility":"list"},{"slug":"bad id","visibility":"list"},
        {"slug":"gpt-alt","visibility":"list"}]}).to_string()).unwrap();
        assert_eq!(catalog(&path, false).unwrap(), ["gpt-new", "gpt-alt"]);
        fs::write(
            &path,
            json!({"catalog":{"surface":"cc","config":{"models":[
        {"id":"claude-opus-new","section":"main"},{"id":"claude-old","section":"deprecated"},
        {"id":"locked","section":"main","disabled":true},{"id":"claude-alt","section":"overflow"}]}}})
            .to_string(),
        )
        .unwrap();
        assert_eq!(claude_models(tmp.path()).unwrap(), ["claude-opus-new", "claude-alt"]);
        fs::write(&path, "{").unwrap();
        assert!(claude_models(tmp.path()).is_none());
    }
}
