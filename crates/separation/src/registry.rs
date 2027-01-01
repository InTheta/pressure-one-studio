// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The models a user added (docs/spec/stem-separation.md › Models and their licences), each in a
//! folder of its own named by its id: `<root>/<id>/manifest.json` and the files it lists. A model
//! is checked before anything is written and its files are checked again as they are copied, so a
//! folder under its id is always a whole model. Nothing is ever downloaded.

use std::fmt;
use std::path::{Path, PathBuf};

use suhina_fs::{read_plain, write_atomic};

use crate::backend::{Backend, BackendError};
use crate::band_splitter::BandSplitter;
use crate::manifest::{
    Architecture, LicenseInfo, MANIFEST_FILE, MAX_MANIFEST_BYTES, ManifestError, ModelManifest, StemSpec, check_id,
};

/// The most folder entries [`ModelRegistry::list_models`] looks at.
pub const MAX_LISTED: usize = 1000;

/// Why the registry did not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// The id is not one a model can have, so it names no folder.
    InvalidId(String),
    /// The model cannot be used, and says why.
    Model(ManifestError),
    /// A model with this id is there already.
    AlreadyInstalled(String),
    /// No model has this id.
    NotInstalled(String),
    /// The disk refused.
    Io(String),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::InvalidId(reason) => write!(f, "the model's id {reason}"),
            RegistryError::Model(error) => error.fmt(f),
            RegistryError::AlreadyInstalled(id) => write!(f, "a model with the id {id:?} is installed already"),
            RegistryError::NotInstalled(id) => write!(f, "no model with the id {id:?} is installed"),
            RegistryError::Io(reason) => write!(f, "the model's folder could not be changed: {reason}"),
        }
    }
}

impl std::error::Error for RegistryError {}

impl From<ManifestError> for RegistryError {
    fn from(error: ManifestError) -> Self {
        RegistryError::Model(error)
    }
}

/// A model that is installed and passed every check.
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledModel {
    pub manifest: ModelManifest,
    /// The folder with its manifest and files.
    pub folder: PathBuf,
}

impl InstalledModel {
    /// The backend that runs the model; its files are checked again as it loads.
    pub fn backend(&self) -> Result<Box<dyn Backend>, BackendError> {
        self.backend_cancellable(&std::sync::atomic::AtomicBool::new(false))
    }

    /// As [`Self::backend`], checking for cancellation between preparation passes.
    pub fn backend_cancellable(
        &self,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Box<dyn Backend>, BackendError> {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(BackendError("separation canceled".into()));
        }
        let manifest = &self.manifest;
        #[cfg(feature = "onnx")]
        if manifest.architecture == Architecture::OnnxTimeDomain {
            return Ok(Box::new(crate::onnx::OnnxBackend::load_cancellable(manifest, &self.folder, cancel)?));
        }
        manifest.check(&self.folder).map_err(|e| BackendError(e.to_string()))?;
        match manifest.architecture {
            Architecture::BandSplitter => Ok(Box::new(BandSplitter::new(
                manifest.sample_rate,
                manifest.channels,
                manifest.window,
                manifest.hop,
                manifest.weighting,
                &manifest.crossovers,
            )?)),
            // `check` has refused these with a better reason.
            _ => Err(BackendError("this version of Suhina cannot run the model".into())),
        }
    }
}

/// A model's folder as the list shows it, usable or not.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelStatus {
    pub id: String,
    /// The id when the manifest cannot be read.
    pub name: String,
    pub architecture: Option<Architecture>,
    pub stems: Vec<StemSpec>,
    /// The license with its source; `None` when the manifest cannot be read.
    pub license: Option<LicenseInfo>,
    /// Why the model cannot run; `None` when it can.
    pub unavailable: Option<String>,
}

impl ModelStatus {
    pub fn usable(&self) -> bool {
        self.unavailable.is_none()
    }
}

/// The models under one folder, `<settings>/models` in the app.
#[derive(Debug, Clone)]
pub struct ModelRegistry {
    root: PathBuf,
}

impl ModelRegistry {
    /// A registry in `root`, which is made when the first model is added.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        ModelRegistry { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Metadata for the exact four-stem graph accepted by direct import.
    pub fn htdemucs_preset() -> Result<ModelManifest, RegistryError> {
        Ok(ModelManifest::parse(include_bytes!("htdemucs-4.json"))?)
    }

    /// Accepts a manifest or the pinned HTDemucs waveform graph. Copies it into the
    /// registry. A model that fails any check writes nothing. The copy is made in a folder the
    /// list does not show and renamed into place, so a failure half way leaves no model.
    pub fn add_model(&self, manifest_path: &Path) -> Result<InstalledModel, RegistryError> {
        // The bundled metadata applies to exactly one published export. Never infer a
        // model's license or source ordering from an arbitrary ONNX filename.
        let json = if manifest_path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("onnx")) {
            let preset = include_bytes!("htdemucs-4.json");
            if manifest_path.file_name() != Some(std::ffi::OsStr::new("htdemucs_fp16weights.onnx")) {
                return Err(ManifestError::Invalid(
                    "Choose htdemucs_fp16weights.onnx or a manifest.json for another model".into(),
                )
                .into());
            }
            preset.to_vec()
        } else {
            read_plain(manifest_path, MAX_MANIFEST_BYTES)
                .map_err(|e| ManifestError::Unreadable(e.message(manifest_path, MAX_MANIFEST_BYTES)))?
        };
        let manifest = ModelManifest::parse(&json)?;
        if manifest.id == "band-splitter" {
            return Err(ManifestError::Invalid("band-splitter is reserved for the built-in model".into()).into());
        }
        let source = match manifest_path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        manifest.check(source)?;
        let folder = self.root.join(&manifest.id);
        if folder.symlink_metadata().is_ok() {
            return Err(RegistryError::AlreadyInstalled(manifest.id));
        }

        std::fs::create_dir_all(&self.root).map_err(|e| io(&self.root, &e))?;
        // One name per model, so what a crash left behind goes with the next try.
        let staging = self.root.join(format!(".adding-{}", manifest.id));
        clear(&staging)?;
        let copied = copy_model(&manifest, &json, source, &staging)
            .and_then(|()| std::fs::rename(&staging, &folder).map_err(|e| io(&folder, &e)));
        if let Err(error) = copied {
            let _gone = clear(&staging);
            return Err(error);
        }
        Ok(InstalledModel { manifest, folder })
    }

    /// Deletes the model with this id and its files. It leaves the list in one step, before its
    /// files are deleted; when a file is in use and the folder cannot move, it stays whole.
    pub fn remove_model(&self, id: &str) -> Result<(), RegistryError> {
        let folder = self.folder(id)?;
        let removing = self.root.join(format!(".removing-{id}"));
        clear(&removing)?;
        std::fs::rename(&folder, &removing).map_err(|e| io(&folder, &e))?;
        clear(&removing)
    }

    /// The model with this id, after every check.
    pub fn model(&self, id: &str) -> Result<InstalledModel, RegistryError> {
        let folder = self.folder(id)?;
        let manifest = read_installed(&folder, id)?;
        manifest.check(&folder)?;
        Ok(InstalledModel { manifest, folder })
    }

    /// Every model by id, with the reason for each that cannot run. This reads every file whole
    /// to check it, which takes a while for large models: not a call for a frame of the window.
    pub fn list_models(&self) -> Vec<ModelStatus> {
        let Ok(listing) = std::fs::read_dir(&self.root) else { return Vec::new() };
        let mut models: Vec<ModelStatus> = listing
            .take(MAX_LISTED)
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.'))
            .map(|id| self.status(id))
            .collect();
        models.sort_by(|a, b| a.id.cmp(&b.id));
        models
    }

    fn status(&self, id: String) -> ModelStatus {
        let folder = self.root.join(&id);
        match read_installed(&folder, &id) {
            Ok(manifest) => ModelStatus {
                unavailable: manifest.check(&folder).err().map(|e| e.to_string()),
                id,
                name: manifest.name,
                architecture: Some(manifest.architecture),
                stems: manifest.stems,
                license: Some(manifest.license),
            },
            Err(error) => ModelStatus {
                name: id.clone(),
                id,
                architecture: None,
                stems: Vec::new(),
                license: None,
                unavailable: Some(error.to_string()),
            },
        }
    }

    /// The folder of the installed model `id`: never a path out of the root, nor a link.
    fn folder(&self, id: &str) -> Result<PathBuf, RegistryError> {
        check_id(id).map_err(RegistryError::InvalidId)?;
        let folder = self.root.join(id);
        match folder.symlink_metadata() {
            Ok(info) if info.is_dir() => Ok(folder),
            Ok(_) => Err(RegistryError::Io(format!("{} is not a folder", folder.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(RegistryError::NotInstalled(id.to_owned())),
            Err(e) => Err(io(&folder, &e)),
        }
    }
}

/// The manifest in `folder`, which must be the one of the model `id`.
fn read_installed(folder: &Path, id: &str) -> Result<ModelManifest, ManifestError> {
    let manifest = ModelManifest::read(&folder.join(MANIFEST_FILE))?;
    if manifest.id != id {
        return Err(ManifestError::Invalid(format!("it is for the model {:?}, not {id:?}", manifest.id)));
    }
    Ok(manifest)
}

/// Writes the manifest's own bytes and every file, checked as it is copied, into the new folder
/// `into`.
fn copy_model(manifest: &ModelManifest, json: &[u8], source: &Path, into: &Path) -> Result<(), RegistryError> {
    std::fs::create_dir(into).map_err(|e| io(into, &e))?;
    for file in &manifest.files {
        // `check` has passed: the path is relative, with no way out.
        let target = into.join(&file.path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
        }
        let mut out = std::fs::File::create_new(&target).map_err(|e| io(&target, &e))?;
        file.copy_checked(source, &mut out)?;
        out.sync_all().map_err(|e| io(&target, &e))?;
    }
    let target = into.join(MANIFEST_FILE);
    write_atomic(&target, json).map_err(|e| io(&target, &e))
}

/// Deletes `folder` if it is there.
fn clear(folder: &Path) -> Result<(), RegistryError> {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(folder, &e)),
        _ => Ok(()),
    }
}

fn io(path: &Path, error: &std::io::Error) -> RegistryError {
    RegistryError::Io(format!("{} ({error})", path.display()))
}
