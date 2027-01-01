// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Read user settings without connecting to MCP servers. Only splice the selected
//! server. The clients may otherwise reformat unrelated tables or JSON fields.
use super::*;
use std::ops::Range;

pub(super) fn path(client: &str) -> R<PathBuf> {
    let home = platform::user_home().ok_or("home")?;
    let file = if client == "codex" {
        env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex")).join("config.toml")
    } else {
        env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or(home).join(".claude.json")
    };
    if !file.is_absolute() {
        return Err("relative profile".into());
    }
    resolve(&file)
}

// Follow only a regular, user-owned target. Replace beside the resolved file so
// atomic writes preserve the link itself, including relative dotfile links.
pub(super) fn resolve(file: &Path) -> R<PathBuf> {
    if !file.is_symlink() {
        return Ok(file.to_owned());
    }
    let target = fs::canonicalize(file).map_err(|_| "broken link")?;
    let meta = fs::symlink_metadata(&target).map_err(|_| "broken link")?;
    if !meta.is_file() {
        return Err("link type".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // An anonymous file gets the effective user's uid even if HOME is
        // redirected. Avoid trusting user-controlled UID/HOME values.
        let uid = tempfile::tempfile().and_then(|f| f.metadata()).map_err(|_| "link owner")?.uid();
        if meta.uid() != uid || meta.nlink() != 1 || meta.mode() & 0o6022 != 0 {
            return Err("link owner".into());
        }
    }
    #[cfg(windows)]
    verify_windows_target(windows_target_probe(&target)?)?;
    Ok(target)
}

// Avoid Get-Acl module discovery, the PowerShell drive provider and localized
// owner names. Keep the canonical path intact, including a verbatim UNC prefix.
#[cfg(windows)]
fn windows_target_probe(target: &Path) -> R<Command> {
    let system = PathBuf::from(env::var_os("SystemRoot").ok_or("link probe")?).join("System32");
    if !system.is_absolute() || !target.is_absolute() {
        return Err("link probe".into());
    }
    let mut cmd = subscription_command(&system.join("WindowsPowerShell/v1.0/powershell.exe"));
    cmd.current_dir(system).env("PRESSURE_LINK_TARGET", target).args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        r#"$ErrorActionPreference='Stop'
$acl = [System.IO.File]::GetAccessControl($env:PRESSURE_LINK_TARGET)
$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
if ($acl.AreAccessRulesProtected -or !$user.Equals($acl.GetOwner($user.GetType()))) { 'denied' } else { 'owned' }"#,
    ]);
    Ok(cmd)
}

#[cfg(windows)]
fn verify_windows_target(cmd: Command) -> R<()> {
    match crate::run(cmd, "", 15).map_err(|_| "link probe")?.trim() {
        "owned" => Ok(()),
        "denied" => Err("link owner".into()),
        _ => Err("link probe".into()),
    }
}

// Exercise the actual ACL check even on Windows machines without symlink privileges.
#[cfg(all(test, windows))]
#[test]
fn windows_target_requires_own_sid_and_inherited_permissions() -> R<()> {
    let root = tempfile::tempdir()?;
    let file = root.path().join("config [É] 'linked'.toml");
    fs::write(&file, "# fixture")?;
    let target = fs::canonicalize(&file)?;
    let probe = || -> R<()> {
        let mut cmd = windows_target_probe(&target)?;
        cmd.env("PATH", root.path()).env("PSModulePath", root.path());
        verify_windows_target(cmd)
    };
    // A runner may assign new files to Administrators. Give this disposable
    // file to the calling SID and copy inherited rules before protecting it.
    let set_protected = |protected: bool| -> R<()> {
        let system = PathBuf::from(env::var_os("SystemRoot").ok_or("system")?).join("System32");
        let mut cmd = subscription_command(&system.join("WindowsPowerShell/v1.0/powershell.exe"));
        cmd.env("FIXTURE_FILE", &target).env("PROTECT", if protected { "1" } else { "0" }).args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            r#"$ErrorActionPreference='Stop'
$acl = [System.IO.File]::GetAccessControl($env:FIXTURE_FILE)
$acl.SetOwner([System.Security.Principal.WindowsIdentity]::GetCurrent().User)
$acl.SetAccessRuleProtection(($env:PROTECT -eq '1'), $true)
[System.IO.File]::SetAccessControl($env:FIXTURE_FILE, $acl)"#,
        ]);
        crate::run(cmd, "", 15)?;
        Ok(())
    };
    set_protected(false)?;
    probe()?;
    set_protected(true)?;
    assert_eq!(probe().unwrap_err().to_string(), "link owner");
    fs::remove_file(file)?;
    assert_eq!(probe().unwrap_err().to_string(), "link probe");
    Ok(())
}

pub(super) fn read(p: &Path) -> R<Option<String>> {
    match fs::symlink_metadata(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Ok(m) if m.is_file() && m.len() <= 16 * 1024 * 1024 => Ok(Some(fs::read_to_string(p)?)),
        _ => Err("unsafe profile".into()),
    }
}
pub(super) fn save(p: &Path, old: Option<&str>, new: &str) -> R<()> {
    let dir = p.parent().ok_or("profile")?;
    fs::create_dir_all(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(new.as_bytes())?;
    f.as_file().sync_all()?;
    if read(p)?.as_deref() != old {
        return Err("concurrent change".into());
    }
    if old.is_none() {
        f.persist_noclobber(p)?;
    } else {
        let permissions = fs::metadata(p)?.permissions();
        if permissions.readonly() {
            return Err("read only".into());
        }
        #[cfg(unix)]
        f.as_file().set_permissions(permissions)?;
        f.persist(p)?;
    }
    Ok(())
}

// Input has already passed serde_json validation. Keep exact byte offsets,
// including escaped property names, and refuse ambiguous duplicate keys.
fn member(s: &str, name: &str) -> R<Option<(Range<usize>, Range<usize>)>> {
    let mut pos = s.find('{').ok_or("object")? + 1;
    let mut found = None;
    let mut seen = std::collections::HashSet::new();
    loop {
        pos = s.len() - s[pos..].trim_start().len();
        if s[pos..].starts_with('}') {
            return Ok(found);
        }
        let start = pos;
        let mut keys = serde_json::Deserializer::from_str(&s[pos..]).into_iter::<String>();
        let key = keys.next().ok_or("key")??;
        if !seen.insert(key.clone()) {
            return Err("duplicate".into());
        }
        pos += keys.byte_offset();
        pos += s[pos..].find(':').ok_or("colon")? + 1;
        pos = s.len() - s[pos..].trim_start().len();
        let mut values = serde_json::Deserializer::from_str(&s[pos..]).into_iter::<V>();
        values.next().ok_or("value")??;
        let end = pos + values.byte_offset();
        if key == name {
            found = Some((start..end, pos..end))
        }
        pos = s.len() - s[end..].trim_start().len();
        if s[pos..].starts_with(',') {
            pos += 1;
        }
    }
}

pub(super) struct Profile<'a> {
    pub text: &'a str,
    pub value: Option<V>,
    range: Option<Range<usize>>,
    object: Option<Range<usize>>,
    claude: bool,
}

impl<'a> Profile<'a> {
    pub fn parse(client: &str, s: &'a str, name: &str) -> R<Self> {
        let claude = client == "claude";
        let mut p = Self { text: s, claude, value: None, range: None, object: None };
        if claude {
            let root = serde_json::from_str::<V>(s)?;
            if !root.is_object() {
                return Err("root".into());
            }
            if let Some((_, obj)) = member(s, "mcpServers")? {
                if !root["mcpServers"].is_object() {
                    return Err("servers".into());
                }
                if let Some((whole, val)) = member(&s[obj.clone()], name)? {
                    let raw = &s[obj.clone()][val];
                    if !raw.starts_with('{') {
                        return Err("server".into());
                    }
                    member(raw, "command")?;
                    p.value = Some(root["mcpServers"][name].clone());
                    p.range = Some(obj.start + whole.start..obj.start + whole.end);
                }
                p.object = Some(obj);
            }
        } else {
            let doc = toml_edit::Document::parse(s)?;
            if let Some(servers) = doc.get("mcp_servers") {
                let servers = servers.as_table_like().ok_or("servers")?;
                if let Some(item) = servers.get(name) {
                    let table = item.as_table_like().ok_or("server")?;
                    let mut v = json!({});
                    for (key, field) in table.iter() {
                        v[key] = if let Some(string) = field.as_str() {
                            json!(string)
                        } else if let Some(b) = field.as_bool() {
                            json!(b)
                        } else if let Some(n) = field.as_integer() {
                            json!(n)
                        } else if let Some(a) = field.as_array() {
                            json!(a.iter().map(|i| i.as_str()).collect::<Vec<_>>())
                        } else if field.as_table_like().is_some_and(|t| t.is_empty()) {
                            json!({})
                        } else {
                            V::Null
                        };
                    }
                    p.value = Some(v);
                    if item.is_table() {
                        // toml_edit gives the header span, not the body.
                        // Include every field so even a later argument edit
                        // invalidates ownership before undo.
                        let mut range = item.span().ok_or("table span")?;
                        for (_, field) in table.iter() {
                            range.end = range.end.max(field.span().ok_or("field span")?.end);
                        }
                        p.range = Some(range)
                    }
                }
            }
        }
        Ok(p)
    }
    pub fn raw(&self) -> R<&str> {
        Ok(&self.text[self.range.clone().ok_or("missing entry")?])
    }
    pub fn has_container(&self) -> bool {
        self.object.is_some()
    }
    pub fn insert(&self, raw: &str) -> R<String> {
        if self.value.is_some() {
            return Err("occupied".into());
        }
        let mut text = self.text.to_owned();
        if self.claude {
            let obj = self.object.clone().unwrap_or(0..text.len());
            let pos = obj.start + text[obj.clone()].find('{').ok_or("root")? + 1;
            let comma = if text[pos..].trim_start().starts_with('}') { "" } else { "," };
            let new = if self.object.is_some() { raw.to_owned() } else { format!(r#""mcpServers":{{{raw}}}"#) };
            text.insert_str(pos, &format!("{new}{comma}"));
        } else {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n')
            }
            text.push_str(raw);
            text.push('\n');
        }
        Ok(text)
    }
    pub fn remove(&self, created_container: bool, added_newline: bool) -> R<String> {
        let mut range = self.range.clone().ok_or("missing")?;
        let mut text = self.text.to_owned();
        if self.claude {
            if created_container
                && let Some((field, obj)) = member(&text, "mcpServers")?
                && serde_json::from_str::<V>(&text[obj])?.as_object().is_some_and(|o| o.len() == 1)
            {
                range = field;
            }
            if text[range.end..].trim_start().starts_with(',') {
                let comma = range.end + text[range.end..].find(',').ok_or("comma")?;
                text.remove(comma);
            } else if text[..range.start].trim_end().ends_with(',') {
                text.replace_range(range.clone(), "");
                text.remove(text[..range.start].rfind(',').ok_or("comma")?);
                return Ok(text);
            }
        } else {
            if text[range.end..].starts_with('\n') {
                range.end += 1;
            }
            if added_newline && range.end == text.len() && text[..range.start].ends_with('\n') {
                range.start -= 1;
            }
        }
        text.replace_range(range, "");
        Ok(text)
    }
}
