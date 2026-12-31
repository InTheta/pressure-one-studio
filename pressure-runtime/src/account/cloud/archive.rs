// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
pub(super) fn pack_to(project: &Path, out: &mut impl Write, limit: usize) -> ResultOf<usize> {
    if !project.is_absolute()
        || project.is_symlink()
        || !project.extension().is_some_and(|e| e.eq_ignore_ascii_case("suhina") || e.eq_ignore_ascii_case("p1proj"))
    {
        return Err("invalid_project");
    }
    let base = project.parent().ok_or("missing")?.canonicalize().map_err(|_| "missing")?;
    let mut doc = document(&limited_file(project, LIMIT)?)?;
    let mut seen = HashMap::<PathBuf, String>::new();
    let mut audio = Vec::new();
    let mut bytes = 0;
    references(&mut doc, &mut |name| {
        let file = Path::new(name);
        if file.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
            || name.contains(':')
        {
            return Err("external_media");
        }
        let file = base.join(file).canonicalize().map_err(|_| "missing")?;
        if !file.starts_with(&base) {
            return Err("external_media");
        }
        if let Some(saved) = seen.get(&file) {
            return Ok(saved.clone());
        }
        let ext = audio_ext(&file)?;
        let meta = file.metadata().map_err(|_| "missing")?;
        if !meta.is_file() {
            return Err("missing");
        }
        let len = meta.len();
        if len > limit as u64 || bytes + len as usize + 5 > limit || seen.len() >= 2048 {
            return Err("too_large");
        }
        bytes += len as usize + 5;
        let rel = format!("Audio/{}.{}", seen.len(), ext);
        audio.push((file.clone(), ext, len));
        seen.insert(file, rel.clone());
        Ok(rel)
    })?;
    let raw = serde_json::to_vec(&doc).map_err(|_| "invalid_project")?;
    bytes += MAGIC.len() + 4 + raw.len();
    if bytes > limit {
        return Err("too_large");
    }
    let storage = |_| "storage";
    out.write_all(MAGIC).map_err(storage)?;
    out.write_all(&(raw.len() as u32).to_le_bytes()).map_err(storage)?;
    out.write_all(&raw).map_err(storage)?;
    for (file, ext, len) in audio {
        let kind = match ext {
            "wav" => 1,
            "mp3" => 2,
            "flac" => 3,
            _ => return Err("unsupported_media"),
        };
        if file.canonicalize().map_err(|_| "missing")? != file {
            return Err("external_media");
        }
        let mut input = fs::File::open(file).map_err(|_| "missing")?;
        let mut head = vec![0; len.min(4101) as usize];
        input.read_exact(&mut head).map_err(|_| "missing")?;
        if !valid_audio(ext, &head) {
            return Err("unsupported_media");
        }
        out.write_all(&[kind]).map_err(storage)?;
        out.write_all(&(len as u32).to_le_bytes()).map_err(storage)?;
        out.write_all(&head).map_err(storage)?;
        let left = len - head.len() as u64;
        if std::io::copy(&mut input.take(left + 1), out).map_err(storage)? != left {
            return Err("invalid_project");
        }
    }
    Ok(bytes)
}

pub(super) fn checksum(file: &mut fs::File) -> ResultOf<String> {
    file.rewind().map_err(|_| "storage")?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file.take(LIMIT as u64 + 1), &mut hash).map_err(|_| "storage")?;
    file.rewind().map_err(|_| "storage")?;
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
pub(super) fn pack(path: &Path) -> ResultOf<Vec<u8>> {
    let mut out = Vec::new();
    pack_to(path, &mut out, LIMIT)?;
    Ok(out)
}

pub(super) fn local_snapshot(path: &Path) -> ResultOf<(fs::File, usize)> {
    let file = fs::File::open(path).map_err(|_| "missing")?;
    let meta = file.metadata().map_err(|_| "missing")?;
    if !meta.is_file() {
        return Err("missing");
    }
    if meta.len() > LIMIT as u64 {
        return Err("too_large");
    }
    let (file, len) = snapshot(file)?;
    if len as u64 != meta.len() {
        return Err("invalid_project");
    }
    Ok((file, len))
}

pub(super) fn snapshot(source: impl Read) -> ResultOf<(fs::File, usize)> {
    let mut file = tempfile::tempfile().map_err(|_| "storage")?;
    let n = std::io::copy(&mut source.take(LIMIT as u64 + 1), &mut file).map_err(|_| "storage")?;
    if n > LIMIT as u64 {
        return Err("too_large");
    }
    file.rewind().map_err(|_| "storage")?;
    Ok((file, n as usize))
}

fn length(input: &mut impl Read) -> ResultOf<usize> {
    let mut n = [0; 4];
    input.read_exact(&mut n).map_err(|_| "invalid_project")?;
    Ok(u32::from_le_bytes(n) as usize)
}

// Check the complete index and every reference before publishing any files.
// Input is a private snapshot so verification and extraction see identical bytes.
pub(super) fn restore(root: &Path, input: &mut (impl Read + Seek), len: usize, name: &str) -> ResultOf<PathBuf> {
    restore_checked(root, input, len, name, || Ok(()))
}

pub(super) fn restore_checked(
    root: &Path,
    input: &mut (impl Read + Seek),
    len: usize,
    name: &str,
    check: impl Fn() -> ResultOf<()>,
) -> ResultOf<PathBuf> {
    use std::io::SeekFrom;
    let invalid = |_| "invalid_project";
    if len > LIMIT {
        return Err("too_large");
    }
    let mut magic = [0; 8];
    input.read_exact(&mut magic).map_err(invalid)?;
    if magic != MAGIC {
        return Err("invalid_project");
    }
    let n = length(input)?;
    if n + 12 > len {
        return Err("invalid_project");
    }
    let mut raw = Vec::new();
    input.take(n as u64).read_to_end(&mut raw).map_err(invalid)?;
    let mut doc = document(&raw)?;
    drop(raw);
    let mut files = HashMap::new();
    let mut pos = 12 + n;
    while pos < len {
        if files.len() >= 2048 {
            return Err("invalid_project");
        }
        let mut kind = [0];
        input.read_exact(&mut kind).map_err(invalid)?;
        let ext = match kind[0] {
            1 => "wav",
            2 => "mp3",
            3 => "flac",
            _ => return Err("invalid_project"),
        };
        let bytes = length(input)?;
        pos += 5;
        if bytes > len.saturating_sub(pos) {
            return Err("invalid_project");
        }
        let mut head = vec![0; bytes.min(4101)];
        input.read_exact(&mut head).map_err(invalid)?;
        if !valid_audio(ext, &head) {
            return Err("invalid_project");
        }
        files.insert(format!("Audio/{}.{}", files.len(), ext), (pos, bytes));
        pos += bytes;
        input.seek(SeekFrom::Start(pos as u64)).map_err(invalid)?;
    }
    references(&mut doc, &mut |name| files.contains_key(name).then(|| name.to_owned()).ok_or("invalid_project"))?;
    let storage = |_| "storage";
    fs::create_dir_all(root).map_err(storage)?;
    let folder = tempfile::Builder::new().prefix("Cloud-").tempdir_in(root).map_err(storage)?;
    fs::create_dir(folder.path().join("Audio")).map_err(storage)?;
    for (file, (offset, bytes)) in files {
        check()?;
        input.seek(SeekFrom::Start(offset as u64)).map_err(storage)?;
        let mut out = fs::File::create_new(folder.path().join(file)).map_err(storage)?;
        if std::io::copy(&mut input.take(bytes as u64), &mut out).map_err(storage)? != bytes as u64 {
            return Err("storage");
        }
    }
    let path = folder.path().join(restored_name(name));
    fs::write(&path, serde_json::to_vec(&doc).map_err(|_| "invalid_project")?).map_err(storage)?;
    check()?;
    let _ = folder.keep();
    Ok(path)
}
