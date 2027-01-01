// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Manifests, the registry and the ONNX backend, on models written here: no weights of anyone's.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::manifest::{COMPATIBLE_LICENSES, DEMUCS_LICENSE, DEMUCS_WEIGHTS, MANIFEST_FILE, ManifestError};
use crate::*;

/// A folder of its own for one test, deleted at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("suhina-separation-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    /// Writes a manifest and gives its path.
    fn manifest(&self, manifest: &ModelManifest) -> PathBuf {
        let path = self.0.join(MANIFEST_FILE);
        std::fs::write(&path, serde_json::to_vec_pretty(manifest).unwrap()).unwrap();
        path
    }

    /// Writes a file and gives its entry for the manifest.
    fn file(&self, path: &str, bytes: &[u8]) -> ModelFile {
        let target = self.0.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, bytes).unwrap();
        entry(path, bytes)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn entry(path: &str, bytes: &[u8]) -> ModelFile {
    let sha256 = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    ModelFile { path: path.into(), sha256, size: bytes.len() as u64 }
}

fn stems(count: usize) -> Vec<StemSpec> {
    (0..count)
        .map(|i| StemSpec { id: format!("stem-{i}"), name: format!("Stem {i}"), color: "#40a0ff".into() })
        .collect()
}

/// A two-stem band splitter, which needs no ONNX runtime, with the given files.
fn splitter(files: Vec<ModelFile>) -> ModelManifest {
    ModelManifest {
        id: "test-model".into(),
        name: "Test model".into(),
        architecture: Architecture::BandSplitter,
        stems: stems(2),
        sample_rate: 8000,
        channels: 2,
        window: 64,
        hop: 48,
        weighting: Weighting::Triangle,
        files,
        license: LicenseInfo {
            spdx: "MIT".into(),
            source_url: "https://example.invalid/model/LICENSE".into(),
            checked_date: "2026-12-27".into(),
        },
        training_data: Some("none: written by hand".into()),
        credit: None,
        crossovers: vec![500.0],
    }
}

/// What `check` says about [`splitter`] after `change`, with no files.
fn refusal(change: impl FnOnce(&mut ModelManifest)) -> ManifestError {
    let mut manifest = splitter(Vec::new());
    change(&mut manifest);
    manifest.check(&std::env::temp_dir()).unwrap_err()
}

/// Adds the model in `source` to an empty registry, which must refuse it and write nothing.
fn refused_by_registry(source: &Folder, manifest: &ModelManifest) -> RegistryError {
    let root = source.0.join("models");
    let error = ModelRegistry::new(&root).add_model(&source.manifest(manifest)).unwrap_err();
    assert!(!root.exists(), "a refused model writes nothing");
    error
}

// ---- the manifest ----

#[test]
fn a_manifest_reads_back_as_written_and_passes() {
    let folder = Folder::new("reads-back");
    let manifest = splitter(vec![folder.file("weights/a.bin", b"abc")]);
    // The digest is the published one for "abc", so the check is not only against itself.
    assert_eq!(manifest.files[0].sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let read = ModelManifest::read(&folder.manifest(&manifest)).unwrap();
    assert_eq!(read, manifest);
    assert_eq!(read.check(&folder.0), Ok(()));
}

#[test]
fn json_that_is_no_manifest_is_refused() {
    let valid = serde_json::to_value(splitter(Vec::new())).unwrap();
    let mut unknown = valid.clone();
    unknown["architecture"] = "roformer".into();
    let error = ModelManifest::parse(unknown.to_string().as_bytes()).unwrap_err();
    assert!(error.to_string().contains("roformer"), "{error}");

    let mut negative = valid.clone();
    negative["window"] = (-1).into();
    let mut no_stems = valid;
    no_stems.as_object_mut().unwrap().remove("stems");
    for json in [negative.to_string(), no_stems.to_string(), "[]".into(), String::new(), "[".repeat(100_000)] {
        assert!(matches!(ModelManifest::parse(json.as_bytes()), Err(ManifestError::Unreadable(_))));
    }
    assert!(matches!(ModelManifest::read(Path::new("no-such-manifest.json")), Err(ManifestError::Unreadable(_))));
}

#[test]
fn values_out_of_bounds_are_refused() {
    let changes: [fn(&mut ModelManifest); 18] = [
        |m| m.sample_rate = 7999,
        |m| m.channels = 0,
        |m| m.channels = 3,
        |m| m.window = 8,
        |m| m.window = usize::MAX,
        |m| m.hop = 0,
        |m| m.hop = 65,
        |m| m.stems = stems(0),
        |m| m.stems = stems(17),
        |m| m.stems = stems(3),
        |m| m.stems[1].id = "stem-0".into(),
        |m| m.stems[0].color = "blue".into(),
        |m| m.stems[0].name = " ".into(),
        |m| m.name = String::new(),
        |m| m.id = "../evil".into(),
        |m| m.id = "nul".into(),
        |m| m.architecture = Architecture::OnnxTimeDomain,
        |m| m.files = vec![entry("a.bin", b"a"), entry("A.bin", b"a")],
    ];
    for (i, change) in changes.into_iter().enumerate() {
        let error = refusal(change);
        assert!(matches!(error, ManifestError::Invalid(_)), "change {i}: {error}");
    }
    let error = refusal(|m| {
        m.files = vec![ModelFile { sha256: entry("a", b"a").sha256.to_uppercase(), ..entry("a", b"a") }];
    });
    assert!(error.to_string().contains("lower-case"), "{error}");
}

#[test]
fn only_licenses_compatible_with_the_gpl_pass() {
    for spdx in COMPATIBLE_LICENSES {
        let mut manifest = splitter(Vec::new());
        manifest.license.spdx = spdx.into();
        assert_eq!(manifest.check_license(), Ok(()), "{spdx}");
    }
    for spdx in ["CC-BY-NC-4.0", "GPL-2.0-only", "proprietary", "mit", "MIT OR CC-BY-NC-4.0"] {
        let error = refusal(|m| m.license.spdx = spdx.into());
        assert!(matches!(&error, ManifestError::License(reason) if reason.contains(spdx)), "{error}");
    }
    let changes: [fn(&mut LicenseInfo); 7] = [
        |l| *l = LicenseInfo::default(),
        |l| l.spdx = "  ".into(),
        |l| l.source_url = String::new(),
        |l| l.source_url = "file:///etc/passwd".into(),
        |l| l.checked_date = String::new(),
        |l| l.checked_date = "2026-02-29".into(),
        |l| l.checked_date = "27/12/2026".into(),
    ];
    for change in changes {
        assert!(matches!(refusal(|m| change(&mut m.license)), ManifestError::License(_)));
    }
}

#[test]
fn a_path_out_of_the_folder_is_refused_even_when_the_file_is_there() {
    let folder = Folder::new("traversal");
    let secret = folder.file("secret", b"secret");
    let model = folder.0.join("model");
    std::fs::create_dir(&model).unwrap();
    let absolute = folder.0.join("secret").to_string_lossy().into_owned();
    let paths = ["../secret", "a/../../secret", "..\\secret", "/secret", "C:/secret", "C:secret", "./secret", "a//b"];
    let odd = ["", "nul", "com1.bin", "a.bin:stream", "a.", "manifest.json", "a\0b"];
    for path in paths.into_iter().chain(odd).chain([absolute.as_str()]) {
        let error = splitter(vec![ModelFile { path: path.into(), ..secret.clone() }]).check(&model).unwrap_err();
        assert!(matches!(&error, ManifestError::File { path: named, .. } if named == path), "{path:?}: {error}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_refused() {
    let folder = Folder::new("link");
    let secret = folder.file("secret", b"secret");
    let model = folder.0.join("model");
    std::fs::create_dir(&model).unwrap();
    std::os::unix::fs::symlink("../secret", model.join("secret")).unwrap();
    let error = splitter(vec![secret]).check(&model).unwrap_err();
    assert!(error.to_string().contains("outside"), "{error}");
}

// ---- the registry ----

#[test]
fn a_model_is_added_listed_and_removed() {
    let source = Folder::new("roundtrip");
    let manifest = splitter(vec![source.file("weights/a.bin", b"abc"), source.file("b.bin", &[7; 100_000])]);
    let path = source.manifest(&manifest);
    source.file("not-listed.txt", b"stays behind");
    let registry = ModelRegistry::new(source.0.join("settings/models"));
    assert_eq!(registry.list_models(), []);

    let added = registry.add_model(&path).unwrap();
    assert_eq!(added.folder, registry.root().join("test-model"));
    assert_eq!(std::fs::read(added.folder.join("weights/a.bin")).unwrap(), b"abc");
    assert!(!added.folder.join("not-listed.txt").exists());
    assert_eq!(std::fs::read_dir(registry.root()).unwrap().count(), 1, "no folder of the copy is left");
    assert_eq!(registry.model("test-model").unwrap(), added);
    assert_eq!(added.backend().unwrap().shape(), &manifest.shape());

    let expected = ModelStatus {
        id: "test-model".into(),
        name: "Test model".into(),
        architecture: Some(Architecture::BandSplitter),
        stems: stems(2),
        license: Some(manifest.license.clone()),
        unavailable: None,
    };
    assert!(expected.usable());
    assert_eq!(registry.list_models(), [expected]);
    assert_eq!(registry.add_model(&path), Err(RegistryError::AlreadyInstalled("test-model".into())));

    registry.remove_model("test-model").unwrap();
    assert_eq!(registry.list_models(), []);
    assert_eq!(std::fs::read_dir(registry.root()).unwrap().count(), 0);
    assert_eq!(registry.remove_model("test-model"), Err(RegistryError::NotInstalled("test-model".into())));
    assert!(source.0.join("b.bin").exists(), "the user's own files stay");
}

#[test]
fn a_refused_model_writes_nothing_and_names_the_reason() {
    let source = Folder::new("refused");
    let good = source.file("weights.bin", b"weights");

    let error = refused_by_registry(&source, &splitter(vec![good.clone(), entry("gone.bin", b"")]));
    assert!(error.to_string().contains("gone.bin") && error.to_string().contains("missing"), "{error}");

    let other = ModelFile { sha256: entry("", b"other").sha256, ..good.clone() };
    let error = refused_by_registry(&source, &splitter(vec![other]));
    assert!(error.to_string().contains("weights.bin") && error.to_string().contains("SHA-256"), "{error}");

    let error = refused_by_registry(&source, &splitter(vec![ModelFile { size: 8, ..good.clone() }]));
    assert!(error.to_string().contains("weights.bin") && error.to_string().contains("7 bytes"), "{error}");

    let error = refused_by_registry(&source, &splitter(vec![ModelFile { path: "../secret".into(), ..good.clone() }]));
    assert!(error.to_string().contains("../secret"), "{error}");

    let mut manifest = splitter(vec![good.clone()]);
    manifest.license.spdx = "CC-BY-NC-4.0".into();
    let error = refused_by_registry(&source, &manifest);
    assert!(error.to_string().contains("CC-BY-NC-4.0"), "{error}");
    manifest.license = LicenseInfo::default();
    let error = refused_by_registry(&source, &manifest);
    assert!(error.to_string().contains("names no license"), "{error}");

    let mut manifest = splitter(vec![source.file("model.onnx", b"onnx")]);
    manifest.architecture = Architecture::OnnxStftMask;
    let error = refused_by_registry(&source, &manifest);
    assert!(matches!(error, RegistryError::Model(ManifestError::Unsupported(_))), "{error}");
}

#[test]
fn models_that_went_bad_are_listed_with_the_reason() {
    let source = Folder::new("went-bad");
    let registry = ModelRegistry::new(source.0.join("models"));
    let mut manifest = splitter(vec![source.file("weights.bin", b"weights")]);
    let added = registry.add_model(&source.manifest(&manifest)).unwrap();
    std::fs::write(added.folder.join("weights.bin"), b"changed").unwrap();

    // Folders someone put there by hand.
    let by_hand = |id: &str, json: &[u8]| {
        std::fs::create_dir(registry.root().join(id)).unwrap();
        std::fs::write(registry.root().join(id).join(MANIFEST_FILE), json).unwrap();
    };
    by_hand("broken", b"{");
    by_hand("renamed", &serde_json::to_vec(&manifest).unwrap());
    manifest.id = "for-research".into();
    manifest.license.spdx = "CC-BY-NC-4.0".into();
    by_hand("for-research", &serde_json::to_vec(&manifest).unwrap());

    let list = registry.list_models();
    let reasons: Vec<(&str, &str)> =
        list.iter().map(|m| (m.id.as_str(), m.unavailable.as_deref().unwrap_or_default())).collect();
    let [broken, research, renamed, changed] = reasons[..] else { panic!("{reasons:?}") };
    assert!(broken.0 == "broken" && broken.1.contains("cannot be read"), "{broken:?}");
    assert!(research.0 == "for-research" && research.1.contains("CC-BY-NC-4.0"), "{research:?}");
    assert!(renamed.0 == "renamed" && renamed.1.contains("test-model"), "{renamed:?}");
    assert!(changed.0 == "test-model" && changed.1.contains("weights.bin"), "{changed:?}");
    assert_eq!(list[1].license.as_ref().unwrap().source_url, "https://example.invalid/model/LICENSE");
    assert_eq!(list[1].stems.len(), 2);
    assert!(matches!(registry.model("test-model"), Err(RegistryError::Model(ManifestError::File { .. }))));
    assert!(added.backend().is_err());
}

#[test]
fn an_id_that_is_a_path_removes_nothing() {
    let folder = Folder::new("remove");
    folder.file("keep/file", b"keep");
    let registry = ModelRegistry::new(folder.0.join("models"));
    std::fs::create_dir(registry.root()).unwrap();
    for id in ["../keep", "..", ".", "", "a/b", "a\\b", "C:", "/", ".adding-a", "Keep", "nul"] {
        assert!(matches!(registry.remove_model(id), Err(RegistryError::InvalidId(_))), "{id:?}");
    }
    assert!(folder.0.join("keep/file").exists());
}

// ---- the ONNX backend ----

#[cfg(feature = "onnx")]
mod onnx {
    use std::sync::atomic::AtomicBool;

    use prost::Message;
    use tract_onnx::pb::{self, attribute_proto::AttributeType, tensor_proto::DataType};

    use super::*;

    const WINDOW: usize = 64;

    /// A dimension: a size, or a name for one the graph leaves open.
    #[derive(Clone, Copy)]
    enum Dim {
        Is(usize),
        Named(&'static str),
    }
    use Dim::{Is, Named};

    fn value(name: &str, dims: &[Dim]) -> pb::ValueInfoProto {
        use pb::tensor_shape_proto::{Dimension, dimension::Value};
        let dim = dims
            .iter()
            .map(|d| Dimension {
                value: Some(match d {
                    Is(n) => Value::DimValue(*n as i64),
                    Named(n) => Value::DimParam((*n).into()),
                }),
                ..Default::default()
            })
            .collect();
        let tensor =
            pb::type_proto::Tensor { elem_type: DataType::Float as i32, shape: Some(pb::TensorShapeProto { dim }) };
        pb::ValueInfoProto {
            name: name.into(),
            r#type: Some(pb::TypeProto {
                value: Some(pb::type_proto::Value::TensorType(tensor)),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn floats(name: &str, dims: &[i64], data: &[f32]) -> pb::TensorProto {
        pb::TensorProto {
            name: name.into(),
            dims: dims.to_vec(),
            data_type: DataType::Float as i32,
            float_data: data.to_vec(),
            ..Default::default()
        }
    }

    fn node(op: &str, inputs: &[&str], output: &str, attribute: Vec<pb::AttributeProto>) -> pb::NodeProto {
        pb::NodeProto {
            op_type: op.into(),
            input: inputs.iter().map(|s| (*s).into()).collect(),
            output: vec![output.into()],
            attribute,
            ..Default::default()
        }
    }

    fn model(graph: pb::GraphProto) -> pb::ModelProto {
        pb::ModelProto {
            ir_version: 6,
            opset_import: vec![pb::OperatorSetIdProto { version: 11, ..Default::default() }],
            graph: Some(graph),
            ..Default::default()
        }
    }

    /// `[1, C, W]` to `[1, S, C, W]`: stem `s` is the input times `gains[s]`.
    fn gains(input: &[Dim], gains: &[f32]) -> pb::ModelProto {
        let axes = pb::AttributeProto {
            name: "axes".into(),
            r#type: AttributeType::Ints as i32,
            ints: vec![1],
            ..Default::default()
        };
        model(pb::GraphProto {
            name: "gains".into(),
            node: vec![
                node("Unsqueeze", &["mix"], "one", vec![axes]),
                node("Mul", &["one", "gains"], "stems", Vec::new()),
            ],
            initializer: vec![floats("gains", &[1, gains.len() as i64, 1, 1], gains)],
            input: vec![value("mix", input)],
            output: vec![value("stems", &[])],
            ..Default::default()
        })
    }

    /// `[1, 2, W]` to `[1, 4, W]` by a convolution one frame wide: the first stem is a quarter
    /// of the input, the second the rest with its sides swapped.
    fn convolution(window: usize) -> pb::ModelProto {
        let weights = [0.25, 0.0, 0.0, 0.25, 0.0, 0.75, 0.75, 0.0];
        model(pb::GraphProto {
            name: "convolution".into(),
            node: vec![node("Conv", &["mix", "weights"], "stems", Vec::new())],
            initializer: vec![floats("weights", &[4, 2, 1], &weights)],
            input: vec![value("mix", &[Is(1), Is(2), Is(window)])],
            output: vec![value("stems", &[])],
            ..Default::default()
        })
    }

    const STEREO: [Dim; 3] = [Is(1), Is(2), Is(WINDOW)];

    /// Writes `graph` with a manifest of `stem_count` stems.
    fn written(name: &str, graph: &pb::ModelProto, stem_count: usize) -> (Folder, ModelManifest) {
        let folder = Folder::new(name);
        let mut manifest = splitter(vec![folder.file("model.onnx", &graph.encode_to_vec())]);
        manifest.architecture = Architecture::OnnxTimeDomain;
        manifest.crossovers.clear();
        manifest.stems = stems(stem_count);
        (folder, manifest)
    }

    fn load_error(name: &str, graph: &pb::ModelProto) -> String {
        let (folder, manifest) = written(name, graph, 2);
        OnnxBackend::load(&manifest, &folder.0).unwrap_err().to_string()
    }

    /// Two different sides, longer than one window and not a whole number of them.
    fn source() -> Audio {
        let side = |k: usize| (0..1000).map(|i| ((i * k) % 101) as f32 / 101.0 - 0.5).collect();
        Audio::new(8000, vec![side(7), side(13)]).unwrap()
    }

    fn separated(backend: &mut dyn Backend) -> Result<Separated, Error> {
        separate(&source(), backend, &AtomicBool::new(false), &mut |_| {})
    }

    fn assert_scaled(stem: &Audio, channel: usize, from: &[f32], gain: f32) {
        assert_eq!(stem.frames(), from.len());
        for (i, (s, x)) in stem.channels()[channel].iter().zip(from).enumerate() {
            assert!((s - gain * x).abs() < 1e-6, "channel {channel} frame {i}: {s} is not {gain} × {x}");
        }
    }

    #[test]
    fn cancelled_preparation_never_opens_a_backend_or_changes_the_model() {
        let (folder, manifest) = written("onnx-cancel", &gains(&STEREO, &[0.25, 0.75]), 2);
        let registry = ModelRegistry::new(folder.0.join("models"));
        let model = registry.add_model(&folder.manifest(&manifest)).unwrap();
        let cancel = AtomicBool::new(true);
        assert!(
            matches!(model.backend_cancellable(&cancel), Err(BackendError(message)) if message.contains("canceled"))
        );
        cancel.store(false, Ordering::Relaxed);
        assert!(model.backend_cancellable(&cancel).is_ok());
        assert_eq!(std::fs::read_dir(&model.folder).unwrap().count(), 2);
    }

    #[test]
    fn a_model_added_to_the_registry_separates() {
        let (folder, manifest) = written("onnx-end-to-end", &gains(&STEREO, &[0.25, 0.75]), 2);
        let registry = ModelRegistry::new(folder.0.join("models"));
        registry.add_model(&folder.manifest(&manifest)).unwrap();
        assert!(registry.list_models()[0].usable());
        let mut backend = registry.model("test-model").unwrap().backend().unwrap();
        let out = separated(backend.as_mut()).unwrap();
        assert_eq!(out.stems.len(), 2);
        for (stem, gain) in out.stems.iter().zip([0.25, 0.75]) {
            for (c, side) in source().channels().iter().enumerate() {
                assert_scaled(stem, c, side, gain);
            }
        }
        assert_eq!(separated(backend.as_mut()).unwrap(), out, "the same run twice is the same to the bit");
    }

    #[test]
    fn stems_and_channels_in_one_dimension_come_out_in_order() {
        let (folder, manifest) = written("onnx-conv", &convolution(WINDOW), 2);
        let out = separated(&mut OnnxBackend::load(&manifest, &folder.0).unwrap()).unwrap();
        let source = source();
        let [left, right] = source.channels() else { panic!("the source is stereo") };
        assert_scaled(&out.stems[0], 0, left, 0.25);
        assert_scaled(&out.stems[0], 1, right, 0.25);
        assert_scaled(&out.stems[1], 0, right, 0.75);
        assert_scaled(&out.stems[1], 1, left, 0.75);
    }

    #[test]
    fn any_number_of_threads_gives_the_same_output_to_the_bit() {
        let window = 1 << 16;
        let (folder, mut manifest) = written("onnx-threads", &convolution(window), 2);
        (manifest.window, manifest.hop) = (window, window);
        let mut backend = OnnxBackend::load(&manifest, &folder.0).unwrap();
        assert!((1..=8).contains(&backend.threads()));
        let input: Vec<f32> = (0..2 * window).map(|i| ((i * 7919) % 2003) as f32 / 2003.0 - 0.5).collect();
        let mut run = |threads: usize| {
            backend = OnnxBackend::load(&manifest, &folder.0).unwrap().with_threads(threads);
            assert_eq!(backend.threads(), threads.max(1));
            let mut output = vec![0.0; 4 * window];
            backend.run(&input, &mut output).unwrap();
            output
        };
        let one = run(1);
        assert_eq!(one[0], 0.25 * input[0]);
        for threads in [0, 2, 3, 8] {
            assert!(run(threads).iter().zip(&one).all(|(a, b)| a.to_bits() == b.to_bits()), "{threads} threads");
        }
    }

    #[test]
    fn the_fixture_is_the_graph_written_here() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let graph = convolution(4096).encode_to_vec();
        let mut manifest = splitter(vec![entry("two-stem.onnx", &graph)]);
        manifest.id = "two-stem".into();
        manifest.name = "Two-stem fixture".into();
        manifest.architecture = Architecture::OnnxTimeDomain;
        manifest.crossovers.clear();
        (manifest.window, manifest.hop) = (4096, 3072);
        for (stem, name) in manifest.stems.iter_mut().zip(["Quarter", "Swapped"]) {
            stem.name = name.into();
        }
        manifest.license.spdx = "CC0-1.0".into();
        manifest.license.source_url = "https://creativecommons.org/publicdomain/zero/1.0/".into();
        if std::env::var_os("SUHINA_BLESS").is_some() {
            std::fs::write(folder.join("two-stem.onnx"), &graph).unwrap();
            std::fs::write(folder.join(MANIFEST_FILE), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
        }
        assert_eq!(std::fs::read(folder.join("two-stem.onnx")).unwrap(), graph);
        assert_eq!(ModelManifest::read(&folder.join(MANIFEST_FILE)).unwrap(), manifest);
        OnnxBackend::load(&manifest, &folder).unwrap();
    }

    #[test]
    fn open_dimensions_take_the_manifests_sizes() {
        let open = [Named("batch"), Is(2), Named("frames")];
        let (folder, manifest) = written("onnx-open", &gains(&open, &[1.0, 0.5]), 2);
        let out = separated(&mut OnnxBackend::load(&manifest, &folder.0).unwrap()).unwrap();
        assert_scaled(&out.stems[1], 0, &source().channels()[0], 0.5);
    }

    #[test]
    fn a_graph_of_another_size_than_the_manifest_is_refused() {
        let (folder, manifest) = written("onnx-stems", &gains(&STEREO, &[0.25, 0.75]), 3);
        let error = OnnxBackend::load(&manifest, &folder.0).unwrap_err().to_string();
        assert!(error.contains("3 stems"), "{error}");

        for (name, dims) in [
            ("onnx-mono", vec![Is(1), Is(1), Is(WINDOW)]),
            ("onnx-window", vec![Is(1), Is(2), Is(WINDOW * 2)]),
            ("onnx-rank", vec![Is(2), Is(WINDOW)]),
            ("onnx-one-name", vec![Is(1), Named("n"), Named("n")]),
        ] {
            let error = load_error(name, &gains(&dims, &[0.25, 0.75]));
            assert!(error.contains("the graph takes"), "{name}: {error}");
        }
    }

    #[test]
    fn a_window_of_another_size_and_a_value_that_is_no_number_are_errors() {
        let (folder, manifest) = written("onnx-nan", &gains(&STEREO, &[1.0, f32::NAN]), 2);
        let mut backend = OnnxBackend::load(&manifest, &folder.0).unwrap();
        assert!(backend.run(&[0.0; 3], &mut [0.0; 3]).is_err());
        let error = separated(&mut backend).unwrap_err();
        assert!(matches!(&error, Error::Backend { window: 0, error } if error.0.contains("finite")), "{error}");
    }

    #[test]
    fn files_that_are_no_usable_graph_are_errors() {
        let folder = Folder::new("onnx-garbage");
        for bytes in [&b"not a graph"[..], b"", &[0xff; 4096]] {
            let mut manifest = splitter(vec![folder.file("model.onnx", bytes)]);
            manifest.architecture = Architecture::OnnxTimeDomain;
            assert!(OnnxBackend::load(&manifest, &folder.0).is_err());
        }
        let mut unknown = gains(&STEREO, &[1.0, 1.0]);
        unknown.graph.as_mut().unwrap().node[1].op_type = "NoSuchOperator".into();
        assert!(load_error("onnx-operator", &unknown).contains("could not load"));
        let mut open_end = gains(&STEREO, &[1.0, 1.0]);
        open_end.graph.as_mut().unwrap().node[0].input[0] = "nowhere".into();
        assert!(load_error("onnx-open-end", &open_end).contains("nowhere"));
    }

    /// The runtime indexes a map by the output's name, which panics when no node gives it.
    #[test]
    fn a_graph_the_runtime_panics_on_is_an_error() {
        let mut graph = gains(&STEREO, &[1.0, 1.0]);
        graph.graph.as_mut().unwrap().output[0].name = "nowhere".into();
        let error = load_error("onnx-panic", &graph);
        assert!(error.contains("does not support"), "{error}");
    }

    #[test]
    fn weights_in_other_files_are_read_only_when_the_manifest_lists_them() {
        let external = |location: &str| {
            let mut graph = gains(&STEREO, &[0.0, 0.0]);
            let tensor = &mut graph.graph.as_mut().unwrap().initializer[0];
            tensor.float_data.clear();
            tensor.data_location = Some(pb::tensor_proto::DataLocation::External as i32);
            tensor.external_data = vec![pb::StringStringEntryProto { key: "location".into(), value: location.into() }];
            graph
        };
        let weights: Vec<u8> = [0.25f32, 0.75].iter().flat_map(|g| g.to_le_bytes()).collect();

        let (folder, mut manifest) = written("onnx-external", &external("gains.bin"), 2);
        let listed = folder.file("gains.bin", &weights);
        let error = OnnxBackend::load(&manifest, &folder.0).unwrap_err().to_string();
        assert!(error.contains("gains.bin") && error.contains("does not list"), "{error}");
        manifest.files.push(listed);
        let out = separated(&mut OnnxBackend::load(&manifest, &folder.0).unwrap()).unwrap();
        assert_scaled(&out.stems[1], 0, &source().channels()[0], 0.75);

        for location in ["../gains.bin", "/gains.bin"] {
            assert!(load_error("onnx-external-out", &external(location)).contains("does not list"), "{location}");
        }
    }

    #[test]
    fn a_model_that_may_not_run_is_not_loaded() {
        let (folder, mut manifest) = written("onnx-license", &gains(&STEREO, &[1.0, 1.0]), 2);
        manifest.license.spdx = "CC-BY-NC-4.0".into();
        assert!(OnnxBackend::load(&manifest, &folder.0).unwrap_err().0.contains("CC-BY-NC-4.0"));
        manifest.license.spdx = "MIT".into();
        manifest.architecture = Architecture::OnnxStftMask;
        assert!(OnnxBackend::load(&manifest, &folder.0).unwrap_err().0.contains("spectrogram"));
        std::fs::write(folder.0.join("model.onnx"), b"changed").unwrap();
        manifest.architecture = Architecture::OnnxTimeDomain;
        assert!(OnnxBackend::load(&manifest, &folder.0).unwrap_err().0.contains("model.onnx"));
    }
}

#[test]
fn htdemucs_preset_checks_the_published_graph_before_installing() {
    let m = ModelManifest::parse(include_bytes!("htdemucs-4.json")).unwrap();
    m.check_values().unwrap();
    assert_eq!(m.architecture, Architecture::OnnxTimeDomain);
    assert_eq!((m.sample_rate, m.channels, m.window, m.hop), (44_100, 2, 343_980, 257_985));
    assert_eq!(m.stems.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["drums", "bass", "other", "vocals"]);
    let source = Folder::new("htdemucs-preset");
    let registry = ModelRegistry::new(source.0.join("models"));
    let graph = source.0.join("htdemucs_fp16weights.onnx");
    std::fs::write(&graph, b"not a model").unwrap();
    let error = registry.add_model(&graph).unwrap_err();
    #[cfg(feature = "onnx")]
    assert!(matches!(error, RegistryError::Model(ManifestError::File { .. })), "{error}");
    #[cfg(not(feature = "onnx"))]
    assert!(matches!(error, RegistryError::Model(ManifestError::Unsupported(_))), "{error}");
    assert!(registry.add_model(&source.0.join("unrecognized.onnx")).is_err());
    assert!(!registry.root().exists());
}

#[test]
fn demucs_weights_carry_their_authors_terms_and_never_mit() {
    let json = include_str!("htdemucs-4.json");
    let shipped: serde_json::Value = serde_json::from_str(json).unwrap();
    let preset = ModelManifest::parse(json.as_bytes()).unwrap();
    // The file itself says what `parse` enforces.
    assert_eq!(shipped["license"], serde_json::to_value(&preset.license).unwrap());
    assert_eq!(preset.license.spdx, DEMUCS_LICENSE);
    assert!(preset.license.source_url.contains("facebookresearch/demucs/issues/327"));
    assert_eq!(preset.files[0].sha256, DEMUCS_WEIGHTS[0]);
    assert_eq!(preset.check_license(), Ok(()));

    // A manifest an earlier version installed, or a user wrote, still says MIT.
    let folder = Folder::new("demucs-license");
    let registry = ModelRegistry::new(folder.0.join("models"));
    for (id, sha256) in [("htdemucs-4", DEMUCS_WEIGHTS[0]), ("six", DEMUCS_WEIGHTS[1])] {
        let mut old = preset.clone();
        old.id = id.into();
        old.files[0].sha256 = sha256.into();
        old.license.spdx = "MIT".into();
        let installed = registry.root().join(id);
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::write(installed.join(MANIFEST_FILE), serde_json::to_vec(&old).unwrap()).unwrap();
        let read = ModelManifest::read(&installed.join(MANIFEST_FILE)).unwrap();
        assert_eq!(read.license, preset.license);
        assert_eq!(read.check_license(), Ok(()), "an installed copy keeps running");
    }
    for model in registry.list_models() {
        assert_eq!(model.license, Some(preset.license.clone()));
        // The license passes: only the graph itself is missing here.
        #[cfg(feature = "onnx")]
        assert!(model.unavailable.unwrap().contains("missing"));
    }

    // The terms open no door for other weights.
    let error = refusal(|m| m.license = preset.license.clone());
    assert!(matches!(&error, ManifestError::License(reason) if reason.contains(DEMUCS_LICENSE)), "{error}");
}

#[test]
fn failed_local_replacements_leave_the_installed_model_usable() {
    let source = Folder::new("preserve-installed");
    let registry = ModelRegistry::new(source.0.join("models"));
    let preset = ModelManifest::parse(include_bytes!("htdemucs-4.json")).unwrap();
    // Occupy the same id with a runnable, self-authored model. No graph or inference needed.
    let mut original = splitter(vec![source.file("data.bin", b"original")]);
    original.id = preset.id;
    let installed = registry.add_model(&source.manifest(&original)).unwrap();
    let listing = registry.list_models();
    let check_original = || {
        assert_eq!(std::fs::read_dir(registry.root()).unwrap().count(), 1);
        assert_eq!(registry.list_models(), listing);
        let current = registry.model(&original.id).unwrap();
        assert_eq!(current, installed);
        assert_eq!(std::fs::read(current.folder.join("data.bin")).unwrap(), b"original");
        assert_eq!(current.backend().unwrap().shape(), &original.shape());
    };

    let graph = source.0.join(&preset.files[0].path);
    let error = registry.add_model(&graph).unwrap_err();
    #[cfg(feature = "onnx")]
    assert!(
        error.to_string().contains("missing") && error.to_string().contains("htdemucs_fp16weights.onnx"),
        "{error}"
    );
    #[cfg(not(feature = "onnx"))]
    assert!(matches!(error, RegistryError::Model(ManifestError::Unsupported(_))), "{error}");
    check_original();

    // Exercise the same digest check with eight bytes, without allocating a full-size graph.
    let path = source.manifest(&original);
    source.file("data.bin", b"modified");
    let error = registry.add_model(&path).unwrap_err();
    assert!(error.to_string().contains("SHA-256") && error.to_string().contains("data.bin"), "{error}");
    check_original();

    let mut replacement = original.clone();
    replacement.files = vec![entry("data.bin", b"modified")];
    assert_eq!(
        registry.add_model(&source.manifest(&replacement)),
        Err(RegistryError::AlreadyInstalled(original.id.clone()))
    );
    check_original();
}

#[cfg(feature = "onnx")]
#[test]
fn htdemucs_rejects_runaway_peaks_without_clipping_legitimate_stems() {
    let input = [0., 0.5, -0.3, 0.2];
    assert!(crate::onnx::check_demucs_levels(&input, &[0., -0.9, 1.1, 0.]).is_ok());
    assert!(crate::onnx::check_demucs_levels(&input, &[0., -5.46, 0.]).is_err());
    assert!(crate::onnx::check_demucs_levels(&input, &[3.75]).is_err());
}
