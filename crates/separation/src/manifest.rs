// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A model's manifest (docs/spec/stem-separation.md › Models and their licences): `manifest.json`
//! beside the model's files, data and not code. It names the architecture, the stems, the shape,
//! every file with its size and SHA-256, and the rights holder's license with where and when it
//! was read. All of it is input and hostile until [`ModelManifest::check`] has passed: the shape
//! is within the crate's limits, the license is compatible with GPL-3.0, no file lies outside
//! the model's folder, and every file holds the bytes the manifest says.

use std::collections::HashSet;
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use suhina_fs::read_plain;

use crate::shape::{ModelShape, Weighting};

/// The manifest's file name in a model's folder.
pub const MANIFEST_FILE: &str = "manifest.json";
/// The largest manifest read, in bytes.
pub const MAX_MANIFEST_BYTES: usize = 1 << 20;
/// The most files a model may have.
pub const MAX_FILES: usize = 256;
/// The longest id, in bytes.
pub const MAX_ID: usize = 64;
/// The longest name or path, in bytes.
pub const MAX_NAME: usize = 200;

/// The licenses (SPDX identifiers) a model may run under: those compatible with GPL-3.0.
pub const COMPATIBLE_LICENSES: [&str; 13] = [
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "MPL-2.0",
    "LGPL-2.1-or-later",
    "LGPL-3.0-or-later",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "AGPL-3.0-or-later",
    "CC0-1.0",
];

/// The Demucs weights. Their author states they "are not covered by the MIT license, and are
/// provided only for scientific purposes", whatever a re-upload's card says
/// (docs/research/separation-weights-licence-audit.md). Not an SPDX license and not compatible
/// with GPL-3.0: Suhina neither ships nor fetches such weights, and runs only the exports in
/// [`DEMUCS_WEIGHTS`] that a user supplies.
pub const DEMUCS_LICENSE: &str = "LicenseRef-Demucs-Weights-Scientific-Only";
/// Where the author says so.
const DEMUCS_LICENSE_URL: &str = "https://github.com/facebookresearch/demucs/issues/327#issuecomment-1134828611";
/// When it was read.
const DEMUCS_LICENSE_DATE: &str = "2026-10-13";
/// The SHA-256 of the known ONNX exports of those weights: four sources, then six.
pub(crate) const DEMUCS_WEIGHTS: [&str; 2] = [
    "d05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a",
    "82cd0479a55b6b4018b948c0bb620975f8cdc75f682f40ad1357d5eb834b438e",
];

/// Why a model cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// The manifest could not be read, or is not the JSON a manifest is.
    Unreadable(String),
    /// A value in the manifest is out of bounds.
    Invalid(String),
    /// The license is missing, incomplete or not compatible with GPL-3.0.
    License(String),
    /// A listed file is missing, outside the model's folder, or not the one the manifest names.
    File { path: String, reason: String },
    /// The manifest is sound, but this build has nothing that runs its architecture.
    Unsupported(String),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Unreadable(reason) => write!(f, "the model's manifest cannot be read: {reason}"),
            ManifestError::Invalid(reason) => write!(f, "the model's manifest is not valid: {reason}"),
            ManifestError::License(reason) => write!(f, "the model's license does not allow it to run: {reason}"),
            ManifestError::File { path, reason } => write!(f, "the model's file {path:?} is refused: {reason}"),
            ManifestError::Unsupported(reason) => write!(f, "the model cannot run in this version: {reason}"),
        }
    }
}

impl std::error::Error for ManifestError {}

/// What runs a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Architecture {
    /// An ONNX graph from samples to samples: `[1, channels, window]` in,
    /// `[1, stems, channels, window]` or `[1, stems × channels, window]` out.
    OnnxTimeDomain,
    /// An ONNX graph that masks a spectrogram. Its transform is not written yet, so such a
    /// model is refused.
    OnnxStftMask,
    /// The test backend ([`crate::BandSplitter`]), which needs `crossovers` and no files.
    BandSplitter,
}

/// One stem the model gives, in the order of its output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StemSpec {
    pub id: String,
    pub name: String,
    /// `#rrggbb`.
    pub color: String,
}

/// One of the model's files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFile {
    /// Relative to the manifest's folder, with `/` between folders.
    pub path: String,
    /// Lower-case hex.
    pub sha256: String,
    /// In bytes.
    pub size: u64,
}

/// The rights holder's license for the weights, and where it was read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LicenseInfo {
    /// One SPDX identifier.
    pub spdx: String,
    pub source_url: String,
    /// `YYYY-MM-DD`.
    pub checked_date: String,
}

/// A model, as its `manifest.json` describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelManifest {
    pub id: String,
    pub name: String,
    pub architecture: Architecture,
    pub stems: Vec<StemSpec>,
    pub sample_rate: u32,
    pub channels: usize,
    pub window: usize,
    pub hop: usize,
    pub weighting: Weighting,
    #[serde(default)]
    pub files: Vec<ModelFile>,
    /// A manifest without one still parses, so the model is listed with the reason it cannot run.
    #[serde(default)]
    pub license: LicenseInfo,
    /// What the model was trained on, as its publisher says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub training_data: Option<String>,
    /// The credit the license asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<String>,
    /// The band splitter's crossovers in hertz, one fewer than its stems.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crossovers: Vec<f64>,
}

impl ModelManifest {
    /// A manifest from its JSON. Only the form is checked; the values are [`Self::check`]'s.
    /// Known Demucs weights get their author's terms in place of what the manifest claims: the
    /// ones installed by earlier versions say MIT.
    pub fn parse(json: &[u8]) -> Result<Self, ManifestError> {
        let mut manifest: Self = serde_json::from_slice(json).map_err(|e| ManifestError::Unreadable(e.to_string()))?;
        if manifest.has_demucs_weights() {
            manifest.license = LicenseInfo {
                spdx: DEMUCS_LICENSE.into(),
                source_url: DEMUCS_LICENSE_URL.into(),
                checked_date: DEMUCS_LICENSE_DATE.into(),
            };
        }
        Ok(manifest)
    }

    fn has_demucs_weights(&self) -> bool {
        self.files.iter().any(|file| DEMUCS_WEIGHTS.contains(&file.sha256.as_str()))
    }

    /// [`Self::parse`] for the file at `path`.
    pub fn read(path: &Path) -> Result<Self, ManifestError> {
        let json = read_plain(path, MAX_MANIFEST_BYTES)
            .map_err(|e| ManifestError::Unreadable(e.message(path, MAX_MANIFEST_BYTES)))?;
        Self::parse(&json)
    }

    /// What the model takes and gives.
    pub fn shape(&self) -> ModelShape {
        ModelShape {
            sample_rate: self.sample_rate,
            channels: self.channels,
            window: self.window,
            hop: self.hop,
            weighting: self.weighting,
            stems: self.stems.len(),
        }
    }

    /// Everything, with the model's files in `folder`: the values, the license, that this build
    /// runs the architecture, and every file's bytes. Reads each file whole.
    pub fn check(&self, folder: &Path) -> Result<(), ManifestError> {
        self.check_metadata()?;
        self.check_files(folder)
    }

    pub(crate) fn check_metadata(&self) -> Result<(), ManifestError> {
        self.check_values()?;
        self.check_license()?;
        self.check_supported()
    }

    /// The ids, names, shape, stems and file list, without looking at the disk.
    pub fn check_values(&self) -> Result<(), ManifestError> {
        let bad = |reason: String| Err(ManifestError::Invalid(reason));
        check_id(&self.id).map_err(|reason| ManifestError::Invalid(format!("the model's id {reason}")))?;
        check_name(&self.name).map_err(|reason| ManifestError::Invalid(format!("the model's name {reason}")))?;
        self.shape().validate().map_err(|e| ManifestError::Invalid(e.to_string()))?;

        let mut ids = HashSet::new();
        for stem in &self.stems {
            check_id(&stem.id).map_err(|reason| ManifestError::Invalid(format!("a stem's id {reason}")))?;
            check_name(&stem.name)
                .map_err(|reason| ManifestError::Invalid(format!("the name of stem {:?} {reason}", stem.id)))?;
            if !stem.color.strip_prefix('#').is_some_and(|hex| is_hex(hex, 6)) {
                return bad(format!("the color {:?} of stem {:?} is not #rrggbb", stem.color, stem.id));
            }
            if !ids.insert(stem.id.as_str()) {
                return bad(format!("two stems have the id {:?}", stem.id));
            }
        }

        if self.files.len() > MAX_FILES {
            return bad(format!("{} files; a model has at most {MAX_FILES}", self.files.len()));
        }
        let mut paths = HashSet::new();
        for file in &self.files {
            relative_path(&file.path)?;
            // Windows and macOS keep one file for names that differ in case only.
            if !paths.insert(file.path.to_lowercase()) {
                return bad(format!("the file {:?} is listed twice", file.path));
            }
            if !is_hex(&file.sha256, 64) || file.sha256.bytes().any(|b| b.is_ascii_uppercase()) {
                return bad(format!("the sha256 of {:?} is not 64 lower-case hex digits", file.path));
            }
        }

        match self.architecture {
            Architecture::OnnxTimeDomain | Architecture::OnnxStftMask => {
                self.onnx_file()?;
            }
            Architecture::BandSplitter => {
                if self.crossovers.len().checked_add(1) != Some(self.stems.len()) {
                    return bad(format!(
                        "{} crossovers do not split into {} stems",
                        self.crossovers.len(),
                        self.stems.len()
                    ));
                }
            }
        }
        Ok(())
    }

    /// That the license is there, says where and when it was read, and is one of
    /// [`COMPATIBLE_LICENSES`], or [`DEMUCS_LICENSE`] on the exact weights it was given for.
    pub fn check_license(&self) -> Result<(), ManifestError> {
        let bad = |reason: String| Err(ManifestError::License(reason));
        let LicenseInfo { spdx, source_url, checked_date } = &self.license;
        if spdx.trim().is_empty() {
            return bad("the manifest names no license, so the weights may not be used".into());
        }
        let user_supplied = spdx == DEMUCS_LICENSE && self.has_demucs_weights();
        if !user_supplied && !COMPATIBLE_LICENSES.contains(&spdx.as_str()) {
            return bad(format!("{spdx:?} is not a license compatible with GPL-3.0 that Suhina accepts"));
        }
        let host = source_url.strip_prefix("https://").or_else(|| source_url.strip_prefix("http://"));
        if !host.is_some_and(|h| !h.is_empty() && !h.starts_with('/'))
            || source_url.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return bad(format!("its source {source_url:?} is not a web address"));
        }
        if !is_date(checked_date) {
            return bad(format!("the date it was checked, {checked_date:?}, is not a YYYY-MM-DD date"));
        }
        Ok(())
    }

    /// That this build has a backend for the architecture.
    pub fn check_supported(&self) -> Result<(), ManifestError> {
        match self.architecture {
            Architecture::BandSplitter => Ok(()),
            Architecture::OnnxTimeDomain if cfg!(feature = "onnx") => Ok(()),
            Architecture::OnnxTimeDomain => {
                Err(ManifestError::Unsupported("it was built without the ONNX runtime".into()))
            }
            Architecture::OnnxStftMask => Err(ManifestError::Unsupported(
                "models that work on a spectrogram (onnx_stft_mask) are not supported yet".into(),
            )),
        }
    }

    /// That every listed file is a plain file inside `folder` with the size and SHA-256 listed.
    pub fn check_files(&self, folder: &Path) -> Result<(), ManifestError> {
        self.files.iter().try_for_each(|file| file.copy_checked(folder, &mut std::io::sink()))
    }

    /// The one listed file that is the ONNX graph; any others hold weights it refers to.
    pub fn onnx_file(&self) -> Result<&ModelFile, ManifestError> {
        let mut graphs = self.files.iter().filter(|f| f.path.to_ascii_lowercase().ends_with(".onnx"));
        match (graphs.next(), graphs.next()) {
            (Some(file), None) => Ok(file),
            (None, _) => Err(ManifestError::Invalid("it lists no .onnx file".into())),
            (Some(_), Some(_)) => Err(ManifestError::Invalid("it lists more than one .onnx file".into())),
        }
    }
}

impl ModelFile {
    fn refused(&self, reason: impl Into<String>) -> ManifestError {
        ManifestError::File { path: self.path.clone(), reason: reason.into() }
    }

    /// Where the file is in `folder`, links followed: a plain file that is really inside it.
    pub fn locate(&self, folder: &Path) -> Result<PathBuf, ManifestError> {
        let relative = relative_path(&self.path)?;
        let folder =
            folder.canonicalize().map_err(|e| self.refused(format!("the model's folder cannot be opened ({e})")))?;
        let path = folder.join(relative).canonicalize().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => self.refused("it is missing"),
            _ => self.refused(format!("it cannot be opened ({e})")),
        })?;
        if !path.starts_with(&folder) {
            return Err(self.refused("it is a link to a place outside the model's folder"));
        }
        if !path.is_file() {
            return Err(self.refused("it is not a file"));
        }
        Ok(path)
    }

    /// Reads the file in `folder` into `out` and checks what was read, so the bytes checked are
    /// the bytes written. On an error `out` holds a part that must not be used.
    pub(crate) fn copy_checked(&self, folder: &Path, out: &mut dyn Write) -> Result<(), ManifestError> {
        let unreadable = |e: std::io::Error| self.refused(format!("it cannot be read ({e})"));
        let file = std::fs::File::open(self.locate(folder)?).map_err(unreadable)?;
        let found = file.metadata().map_err(unreadable)?.len();
        let wrong_size = |found: u64| self.refused(format!("it is {found} bytes and the manifest says {}", self.size));
        if found != self.size {
            return Err(wrong_size(found));
        }
        // One byte past the size shows a file that grew since; no more than that is read.
        let mut input = file.take(self.size.saturating_add(1));
        let mut hasher = Sha256::new();
        let mut read = 0u64;
        let mut buffer = vec![0u8; 1 << 16];
        loop {
            let n = match input.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(unreadable(e)),
            };
            let bytes = buffer.get(..n).unwrap_or_default();
            hasher.update(bytes);
            out.write_all(bytes).map_err(|e| self.refused(format!("it cannot be copied ({e})")))?;
            read = read.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
        }
        if read != self.size {
            return Err(wrong_size(read));
        }
        let sum: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if sum != self.sha256 {
            return Err(self.refused(format!("its SHA-256 is {sum} and the manifest says {}", self.sha256)));
        }
        Ok(())
    }
}

/// Whether `id` can name a model or a stem, and so a folder on every system: lower-case letters,
/// digits, `-` and `_`, starting with a letter or digit. The error reads after "the id".
pub(crate) fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_ID {
        return Err(format!("must have 1 to {MAX_ID} characters"));
    }
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if !id.bytes().all(|b| plain(b) || b == b'-' || b == b'_') || !id.bytes().next().is_some_and(plain) {
        return Err(format!("{id:?} must be lower-case letters, digits, - and _, starting with a letter or digit"));
    }
    if is_reserved(id) {
        return Err(format!("{id:?} is a name Windows keeps for itself"));
    }
    Ok(())
}

fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("is empty".into());
    }
    if name.len() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(format!("is longer than {MAX_NAME} bytes or has control characters"));
    }
    Ok(())
}

/// A listed path as one under the model's folder. What any system reads as a way out, a drive, a
/// stream or a device is refused on all of them, so a manifest means the same everywhere.
fn relative_path(path: &str) -> Result<PathBuf, ManifestError> {
    let bad = |reason: &str| Err(ManifestError::File { path: path.to_owned(), reason: reason.to_owned() });
    if path.is_empty() || path.len() > MAX_NAME {
        return bad("its path is empty or too long");
    }
    if path.chars().any(|c| c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return bad("its path has a character that is not allowed");
    }
    if path.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return bad("its path must lead to a place inside the model's folder");
    }
    if path.split('/').any(|part| part.ends_with(['.', ' ']) || is_reserved(part)) {
        return bad("its path has a name Windows cannot keep");
    }
    if path.split('/').next().is_some_and(|first| first.eq_ignore_ascii_case(MANIFEST_FILE)) {
        return bad("the manifest cannot list itself");
    }
    Ok(path.split('/').collect())
}

/// Whether Windows opens a device for a file of this name, whatever its extension.
fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']) || ["¹", "²", "³"].contains(&n))
    };
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt")
}

fn is_hex(text: &str, digits: usize) -> bool {
    text.len() == digits && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether `text` is a day of the calendar as `YYYY-MM-DD`.
fn is_date(text: &str) -> bool {
    let [y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2] = text.as_bytes() else { return false };
    if ![y1, y2, y3, y4, m1, m2, d1, d2].iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let number = |digits: &[&u8]| digits.iter().fold(0u32, |n, d| n * 10 + u32::from(**d - b'0'));
    let (year, month, day) = (number(&[y1, y2, y3, y4]), number(&[m1, m2]), number(&[d1, d2]));
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=days).contains(&day)
}
