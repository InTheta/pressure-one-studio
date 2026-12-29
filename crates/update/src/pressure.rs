// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Only portable, versioned Pressure One Windows releases are eligible for installation.
use super::{Build, Phase, install};
use semver::Version;
use serde_json::Value;
use std::path::Path;

pub(super) const FEED: &str = "https://api.github.com/repos/InTheta/pressure-one-studio/releases?per_page=100";
const HOME: &str = "https://github.com/InTheta/pressure-one-studio/releases";
const PACKAGE: &str = "Pressure-One-Windows-x64.zip";
const PROGRAMS: [&str; 5] =
    ["Pressure.exe", "pressure-runtime.exe", "suhina-cli.exe", "suhina-lua-runner.exe", "suhina-plugin-host.exe"];

fn permitted(version: &Version, current: Option<&Version>) -> bool {
    version.build.is_empty()
        && (version.pre.is_empty()
            || current.is_none_or(|v| !v.pre.is_empty())
                && ["beta.", "rc."]
                    .iter()
                    .any(|prefix| version.pre.as_str().strip_prefix(prefix).is_some_and(|n| n.parse::<u32>().is_ok())))
}

pub(super) fn releases(data: &[u8], current: &str) -> Result<Phase, String> {
    let list: Vec<Value> = serde_json::from_slice(data).map_err(|_| "Invalid release list")?;
    let installed = Version::parse(current).ok();
    let (version, release) = list
        .iter()
        .filter(|r| r["draft"] == false)
        .filter_map(|r| {
            let version = Version::parse(r["tag_name"].as_str()?.strip_prefix("pressure-one-v")?).ok()?;
            (permitted(&version, installed.as_ref()) && (!version.pre.is_empty() || r["prerelease"] == false))
                .then_some((version, r))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .ok_or("No compatible Pressure One releases found")?;
    let tag = format!("pressure-one-v{version}");
    let url = format!("{HOME}/download/{tag}/{PACKAGE}");
    let Some(asset) = release["assets"].as_array().and_then(|a| a.iter().find(|v| v["name"] == PACKAGE)) else {
        return Ok(Phase::NoPackage { version: version.to_string() });
    };
    let digest = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("Missing release SHA-256")?;
    let size = asset["size"].as_u64().filter(|n| (1..=536870912).contains(n)).ok_or("Invalid package size")?;
    if asset["browser_download_url"] != url || asset["state"] != "uploaded" {
        return Err("Unexpected Pressure One asset".into());
    }
    let build = Build {
        version: version.to_string(),
        url,
        size,
        sha256: Some(digest.to_ascii_lowercase()),
        page: format!("{HOME}/tag/{tag}"),
        created: release["published_at"].as_str().unwrap_or_default().to_owned(),
        ..Build::default()
    };
    let newer = installed.is_some_and(|v| version > v).then(|| build.clone());
    Ok(Phase::Checked { newer, builds: vec![build] })
}

pub(super) fn install_zip(build: &Build, archive: &Path, dir: &Path) -> Result<(), String> {
    if archive.metadata().map_err(|e| e.to_string())?.len() != build.size
        || install::sha256(archive)?.as_str() != build.sha256.as_deref().unwrap_or_default()
    {
        return Err("Pressure One package size or SHA-256 mismatch".into());
    }
    let selected = archive.with_file_name("programs");
    std::fs::create_dir(&selected).map_err(|e| e.to_string())?;
    let mut zip =
        zip::ZipArchive::new(std::fs::File::open(archive).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    // Never unpack settings, shortcuts, DLLs or unrecognised paths from a portable archive.
    for name in PROGRAMS {
        let mut entry = zip.by_name(&format!("Pressure One/{name}")).map_err(|_| format!("Missing {name}"))?;
        if !entry.is_file() || entry.is_symlink() || !(2..=512 * 1024 * 1024).contains(&entry.size()) {
            return Err(format!("Invalid {name}"));
        }
        let mut dest = std::fs::File::create_new(selected.join(name)).map_err(|e| e.to_string())?;
        let mut magic = [0; 2];
        std::io::Read::read_exact(&mut entry, &mut magic).map_err(|e| e.to_string())?;
        if &magic != b"MZ" {
            return Err(format!("Invalid executable {name}"));
        }
        std::io::Write::write_all(&mut dest, &magic).map_err(|e| e.to_string())?;
        let size = entry.size();
        if std::io::copy(&mut std::io::Read::take(entry, size), &mut dest).map_err(|e| e.to_string())? != size - 2 {
            return Err(format!("Invalid size for {name}"));
        }
        dest.sync_all().map_err(|e| e.to_string())?;
    }
    install::replace(&selected, dir).map(|_| ())
}

// Only remove backups of our five binaries. User projects and unrelated .old files stay untouched.
pub(super) fn cleanup(dir: &Path) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    for item in files.flatten() {
        let path = item.path();
        if path.file_stem().is_some_and(|s| PROGRAMS.iter().any(|name| s.eq_ignore_ascii_case(name)))
            && path
                .extension()
                .and_then(|v| v.to_str())
                .and_then(|s| s.strip_prefix("old"))
                .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
        {
            let _removed = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn release(v: &str) -> Value {
        let tag = format!("pressure-one-v{v}");
        json!({"draft":false,"prerelease":v.contains('-'),"tag_name":tag,"assets":[{"name":PACKAGE,"state":"uploaded","size":44,"digest":format!("sha256:{}","a".repeat(64)),"browser_download_url":format!("{HOME}/download/{tag}/{PACKAGE}")}]})
    }
    #[test]
    fn numeric_order_no_downgrades_and_no_beta_for_stable() {
        let mut draft = release("3.0.0");
        draft["draft"] = json!(true);
        let data = json!([release("1.0.0-beta.2"), release("1.0.0-beta.10"), release("0.9.0"), draft]).to_string();
        for (current, want) in [
            ("0.9.0-beta.2", Some("1.0.0-beta.10")),
            ("0.8.0", Some("0.9.0")),
            ("1.0.0", None),
            ("", None),
            ("1.0.0-beta.10", None),
        ] {
            let Phase::Checked { newer, .. } = releases(data.as_bytes(), current).unwrap() else { panic!() };
            assert_eq!(newer.as_ref().map(|b| b.version.as_str()), want);
        }
    }
    #[test]
    fn reject_untrusted_assets() {
        for key in ["digest", "browser_download_url", "size", "state"] {
            let mut r = release("1.0.0");
            r["assets"][0][key] = json!("wrong");
            assert!(releases(json!([r]).to_string().as_bytes(), "0.1.0").is_err());
        }
    }
    #[test]
    #[ignore = "manual GitHub check, downloads the public Windows package to a disposable directory"]
    fn qualify_public_package() {
        let list = crate::net::get(FEED, None).unwrap();
        let Phase::Checked { newer: Some(build), .. } = releases(&list, "0.0.0-beta.1").unwrap() else { panic!() };
        let dir = std::env::temp_dir().join(format!("pressure-package-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let archive = dir.join("download");
        crate::net::download(&build.url, None, &archive, &mut |_| {}).unwrap();
        for name in PROGRAMS {
            std::fs::write(dir.join(name), b"placeholder").unwrap();
        }
        install_zip(&build, &archive, &dir).unwrap();
        for name in PROGRAMS {
            assert!(dir.join(name).metadata().unwrap().len() > 1024);
        }
        println!("Qualified {} ({} bytes)", build.version, build.size);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn update_only_own_files() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("pressure-updater-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let archive = dir.join("package");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        for name in PROGRAMS.into_iter().chain(["preferences.json", "../outside"]) {
            zip.start_file(format!("Pressure One/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"MZnew").unwrap();
        }
        zip.finish().unwrap();
        let exe = dir.join("Pressure.exe");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(dir.join("project.old"), b"mine").unwrap();
        let mut b = Build { size: archive.metadata().unwrap().len(), ..Build::default() };
        assert!(install_zip(&b, &archive, &dir).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        b.sha256 = Some(install::sha256(&archive).unwrap());
        install_zip(&b, &archive, &dir).unwrap();
        cleanup(&dir);
        assert!(!dir.join("preferences.json").exists());
        assert!(!dir.join("outside").exists());
        assert!(dir.join("project.old").exists());
        for name in PROGRAMS {
            assert_eq!(std::fs::read(dir.join(name)).unwrap(), b"MZnew");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
