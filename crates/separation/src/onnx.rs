// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The ONNX backend (docs/spec/stem-separation.md › Backends), on `tract`, a runtime in pure
//! Rust: a graph that takes `[1, channels, window]` samples and gives `[1, stems, channels,
//! window]` or `[1, stems × channels, window]`.
//!
//! A graph is input like any other, and the runtime panics on some it cannot take (an output
//! no node gives, for one). Each call into it goes through [`guarded`], which turns a panic into
//! an error, so such a model never takes the program down.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod cache;
#[cfg(test)]
mod profile;

use prost::Message;
use tract_linalg::multithread::{Executor, multithread_tract_scope};
use tract_onnx::pb;
use tract_onnx::prelude::*;
use tract_onnx::tract_hir::infer::{Factoid, ShapeFactoid};
use tract_onnx::tract_hir::internal::{DimLike, ToDim, bail};

use crate::backend::{Backend, BackendError};
use crate::manifest::{Architecture, DEMUCS_WEIGHTS, ModelManifest};
use crate::shape::ModelShape;

/// The most threads one window runs on.
const MAX_THREADS: usize = 8;

/// Runs an ONNX model that works on samples.
pub struct OnnxBackend {
    shape: ModelShape,
    model: Arc<TypedRunnableModel>,
    htdemucs: bool,
    /// The threads the matrix products of a window are shared among. They are this backend's
    /// own and end with it.
    threads: Executor,
}

/// The physical cores but two, which stay free for the audio and the window: from one to
/// [`MAX_THREADS`]. A second thread on a core adds nothing to matrix products.
fn default_threads() -> usize {
    num_cpus::get_physical().min(num_cpus::get()).saturating_sub(2).clamp(1, MAX_THREADS)
}

fn executor(threads: usize) -> Executor {
    if threads < 2 {
        return Executor::SingleThread;
    }
    // Making the pool panics when the system gives no threads; one thread does the same work.
    catch_unwind(|| Executor::multithread_with_name(threads, "stem-separation")).unwrap_or_default()
}

impl std::fmt::Debug for OnnxBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnnxBackend").field("shape", &self.shape).finish_non_exhaustive()
    }
}

impl OnnxBackend {
    /// Loads the model `manifest` describes, with its files in `folder`, after every check of
    /// the manifest, the license and the files.
    pub fn load(manifest: &ModelManifest, folder: &Path) -> Result<Self, BackendError> {
        Self::load_cancellable(manifest, folder, &AtomicBool::new(false))
    }

    /// [`Self::load`] with a cancellation flag.
    pub(crate) fn load_cancellable(
        manifest: &ModelManifest,
        folder: &Path,
        cancel: &AtomicBool,
    ) -> Result<Self, BackendError> {
        Self::prepare(manifest, folder, cancel, true, |_| {})
    }

    fn prepare(
        manifest: &ModelManifest,
        folder: &Path,
        cancel: &AtomicBool,
        fast: bool,
        mut mark: impl FnMut(&'static str),
    ) -> Result<Self, BackendError> {
        manifest.check_metadata().map_err(|e| BackendError(e.to_string()))?;
        if manifest.architecture != Architecture::OnnxTimeDomain {
            return Err(BackendError("the model is not one that works on samples (onnx_time_domain)".into()));
        }
        let file = manifest.onnx_file().map_err(|e| BackendError(e.to_string()))?;
        let path = file.locate(folder).map_err(|e| BackendError(e.to_string()))?;
        let listed: HashSet<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
        let shape = manifest.shape();
        let pinned = fast && file.sha256 == DEMUCS_WEIGHTS[0] && file.size == 165_612_636;
        // Verify every listed file on every load. Keep the exact graph bytes for
        // specialisation so a cold start never has to read and hash them twice.
        let mut verified = Vec::new();
        for item in &manifest.files {
            let result = if pinned && item.path == file.path {
                verified.reserve(file.size as usize);
                item.copy_checked(folder, &mut verified)
            } else {
                item.copy_checked(folder, &mut std::io::sink())
            };
            result.map_err(|e| BackendError(e.to_string()))?;
        }
        mark("verify");
        let build_model = || {
            guarded("load the model", || {
                let mut stage = |name| {
                    mark(name);
                    if cancel.load(Ordering::Relaxed) {
                        bail!("separation canceled");
                    }
                    Ok(())
                };
                let onnx = tract_onnx::onnx();
                let mut proto = if pinned {
                    let proto = pb::ModelProto::decode(verified.as_slice())?;
                    drop(verified);
                    proto
                } else {
                    onnx.proto_model_for_path(&path)?
                };
                stage("read")?;
                if pinned {
                    fold_window_sum(&mut proto)?;
                }
                build(proto, &path, folder, &listed, &shape, &mut stage)
            })
        };
        let model = if pinned { cache::get(&shape, cancel, build_model)? } else { build_model()? };
        let htdemucs = needs_demucs_guard(&file.sha256);
        Ok(OnnxBackend { shape, model, htdemucs, threads: executor(default_threads()) })
    }

    /// Best-effort preparation on a dedicated worker. Never fetches weights.
    pub fn prewarm(registry: &crate::ModelRegistry, cancel: &AtomicBool) {
        if cancel.load(Ordering::Relaxed) || !cache::can_prepare() {
            return;
        }
        if let Ok(model) = registry.model("htdemucs-4")
            && model.manifest.onnx_file().is_ok_and(|file| file.sha256 == DEMUCS_WEIGHTS[0])
        {
            let _ = Self::load_cancellable(&model.manifest, &model.folder, cancel);
        }
    }

    /// Runs each window on `threads` threads instead of the number chosen for this computer. The
    /// output is the same to the bit for any number.
    #[must_use]
    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = executor(threads);
        self
    }

    /// How many threads a window runs on.
    pub fn threads(&self) -> usize {
        match &self.threads {
            Executor::MultiThread(pool) => pool.current_num_threads(),
            _ => 1,
        }
    }
}

// Match the checked graph itself, even when imported under a custom manifest ID.
// The smank/htdemucs-onnx six-source export can also amplify sparse windows.
fn needs_demucs_guard(sha256: &str) -> bool {
    DEMUCS_WEIGHTS.contains(&sha256)
}

impl Backend for OnnxBackend {
    fn shape(&self) -> &ModelShape {
        &self.shape
    }

    fn run(&mut self, input: &[f32], output: &mut [f32]) -> Result<(), BackendError> {
        let shape = &self.shape;
        if input.len() != shape.input_len() || output.len() != shape.output_len() {
            return Err(BackendError("the window does not have the model's size".into()));
        }
        // The pinned exports can amplify near-empty windows. Silence needs no inference.
        if self.htdemucs && input.iter().all(|&v| v == 0.) {
            output.fill(0.);
            return Ok(());
        }
        let work = || {
            let input = Tensor::from_shape(&[1, shape.channels, shape.window], input)?;
            let results = self.model.run(tvec!(input.into_tvalue()))?;
            let Some(result) = results.first() else { bail!("the model gave no output") };
            check_output(result.shape(), shape)?;
            let samples = result.to_plain_array_view::<f32>()?;
            // Both layouts hold the samples stem by stem, channel by channel.
            for (o, &s) in output.iter_mut().zip(samples.iter()) {
                if !s.is_finite() {
                    bail!("it gave a value that is not a finite number");
                }
                *o = s;
            }
            Ok(())
        };
        // The scope is outside the guard: it does not put the thread back after a panic.
        multithread_tract_scope(self.threads.clone(), || guarded("run the model", work))?;
        if self.htdemucs {
            check_demucs_levels(input, output)?;
        }
        Ok(())
    }
}

/// Reject runaway windows before overlap-add or writing any stem. This is a gross
/// level sanity check, not a quality metric. Other models may intentionally apply gain.
pub(crate) fn check_demucs_levels(input: &[f32], output: &[f32]) -> Result<(), BackendError> {
    let peak = input.iter().fold(0_f32, |p, v| p.max(v.abs()));
    let limit = (4. * peak).max(1.);
    if output.iter().any(|v| v.abs() > limit) {
        return Err(BackendError(
            "HTDemucs produced an unusually loud stem. No stems were written. Try a longer passage or another model."
                .into(),
        ));
    }
    Ok(())
}

/// Runs `work`, with an error or a panic in the runtime as a [`BackendError`]. What a panic left
/// behind is dropped: the runtime keeps no state between two calls.
fn guarded<T>(what: &str, work: impl FnOnce() -> TractResult<T>) -> Result<T, BackendError> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(BackendError(format!("could not {what}: {error:#}"))),
        Err(_) => Err(BackendError(format!("could not {what}: the runtime does not support something in it"))),
    }
}

/// The pinned four-stem export unrolls the iSTFT window sum into 680 ScatterNDs.
/// Each frame writes the same sum twice. Accumulate the exported squared window
/// once per hop, in order and in f64. Keep the graph's trim, clip and casts.
/// Only called on the byte-verified export, never inferred from names or shapes.
fn fold_window_sum(proto: &mut pb::ModelProto) -> TractResult<()> {
    const WIDTH: usize = 4096;
    const HOP: usize = 1024;
    const FRAMES: usize = 340;
    let Some(graph) = proto.graph.as_mut() else { bail!("missing graph") };
    let nodes = &mut graph.node;
    let find = |name: &str| nodes.iter().position(|n| n.output.first().is_some_and(|o| o == name));
    let (Some(start), Some(window), Some(end)) = (
        find("/real_istft/ConstantOfShape_output_0"),
        find("/real_istft/Constant_19_output_0"),
        find("/real_istft/ScatterND_679_output_0"),
    ) else {
        bail!("missing iSTFT window sum")
    };
    let Some(weights) = nodes[window].attribute.first().and_then(|a| a.t.as_ref()) else {
        bail!("missing squared window")
    };
    let (window, rest) = weights.raw_data.as_chunks::<8>();
    if window.len() != WIDTH || !rest.is_empty() {
        bail!("invalid squared window")
    }
    let mut sum = vec![0_f64; (FRAMES - 1) * HOP + WIDTH];
    for frame in 0..FRAMES {
        for (sample, bytes) in sum[frame * HOP..].iter_mut().zip(window) {
            *sample += f64::from_le_bytes(*bytes);
        }
    }
    graph.initializer.push(pb::TensorProto {
        name: nodes[end].output[0].clone(),
        dims: vec![sum.len() as i64],
        data_type: pb::tensor_proto::DataType::Double as i32,
        double_data: sum,
        ..Default::default()
    });
    nodes.drain(start..=end);
    Ok(())
}

/// The graph at `path`, ready to run on windows of `shape`. This is the runtime's
/// `model_for_path` with a look at the graph between its two steps.
fn build(
    proto: pb::ModelProto,
    path: &Path,
    folder: &Path,
    listed: &HashSet<&str>,
    shape: &ModelShape,
    stage: &mut dyn FnMut(&'static str) -> TractResult<()>,
) -> TractResult<Arc<TypedRunnableModel>> {
    let onnx = tract_onnx::onnx();

    let Some(graph) = &proto.graph else { bail!("the file holds no graph") };
    // Weights kept in other files are found from the graph's own folder.
    let Some(inside) = path.parent() else { bail!("the file is in no folder") };
    let folder = folder.canonicalize()?;
    let prefix = inside.strip_prefix(&folder)?;
    check_graph(graph, prefix, listed)?;
    proto.functions.iter().flat_map(|f| &f.node).try_for_each(|node| check_node(node, prefix, listed))?;

    let parsed = onnx.parse(&proto, inside.to_str())?;
    drop(proto);
    stage("parse")?;
    if !parsed.unresolved_inputs.is_empty() {
        bail!("the graph uses values nothing gives: {}", parsed.unresolved_inputs.join(", "));
    }
    let mut model = parsed.model;
    let (inputs, outputs) = (model.input_outlets()?.len(), model.output_outlets()?.len());
    if (inputs, outputs) != (1, 1) {
        bail!("the graph has {inputs} inputs and {outputs} outputs; one of each can run");
    }
    fit_input(&mut model, &[1, shape.channels, shape.window])?;
    let mut model = model.into_typed()?;
    stage("type")?;
    model.declutter()?;
    stage("declutter")?;
    model.optimize()?;
    stage("optimise")?;
    let given = model.output_fact(0)?;
    if given.datum_type != f32::datum_type() {
        bail!("the graph gives {:?} values, not 32-bit floats", given.datum_type);
    }
    // An output whose size only a run shows is checked at each run.
    if let Some(dims) = given.shape.as_concrete() {
        check_output(dims, shape)?;
    }
    model.into_runnable()
}

/// Gives the graph's input the size `wanted`, if what the graph says about it allows that.
/// Dimensions the graph leaves open by a name get their size wherever the name is used.
fn fit_input(model: &mut InferenceModel, wanted: &[usize; 3]) -> TractResult<()> {
    let declared = model.input_fact(0)?.clone();
    if let Some(given) = declared.datum_type.concretize().filter(|dt| *dt != f32::datum_type()) {
        bail!("the graph takes {given:?} values, not 32-bit floats");
    }
    if !declared.shape.is_open() {
        let dims: Vec<Option<TDim>> = declared.shape.dims().map(Factoid::concretize).collect();
        if dims.len() != wanted.len() {
            bail!("the graph takes {} dimensions, not 3 (1, channels, window)", dims.len());
        }
        let mut named = HashMap::new();
        for (dim, &size) in dims.into_iter().zip(wanted) {
            let fits = match dim {
                None => true,
                Some(TDim::Sym(name)) => {
                    let size = size.to_dim();
                    named.insert(name, size.clone()).is_none_or(|before| before == size)
                }
                // An expression over names is left to the analysis that follows.
                Some(dim) => dim.to_usize().map_or(true, |d| d == size),
            };
            if !fits {
                bail!("the graph takes {:?}; the manifest says {wanted:?} (1, channels, window)", declared.shape);
            }
        }
        model.set_symbols(&named)?;
    }
    let shape: ShapeFactoid = wanted.iter().copied().collect();
    model.set_input_fact(0, InferenceFact::dt_shape(f32::datum_type(), shape))
}

/// Checks an output's size against the manifest's stems, channels and window.
fn check_output(dims: &[usize], shape: &ModelShape) -> TractResult<()> {
    let ModelShape { stems, channels, window, .. } = *shape;
    if dims == [1, stems, channels, window] || dims == [1, stems.saturating_mul(channels), window] {
        return Ok(());
    }
    bail!("the model gives {dims:?}; the manifest says {stems} stems of {channels} channels and {window} frames")
}

/// Refuses a graph with weights in a file the manifest does not list, since nothing has checked
/// that file. The parser limits how deep graphs nest, and with it this.
fn check_graph(graph: &pb::GraphProto, prefix: &Path, listed: &HashSet<&str>) -> TractResult<()> {
    let sparse = graph.sparse_initializer.iter().flat_map(sparse_parts);
    graph.initializer.iter().chain(sparse).try_for_each(|t| check_tensor(t, prefix, listed))?;
    graph.node.iter().try_for_each(|node| check_node(node, prefix, listed))
}

fn check_node(node: &pb::NodeProto, prefix: &Path, listed: &HashSet<&str>) -> TractResult<()> {
    for attribute in &node.attribute {
        let sparse = attribute.sparse_tensor.iter().chain(&attribute.sparse_tensors).flat_map(sparse_parts);
        let mut tensors = attribute.t.iter().chain(&attribute.tensors).chain(sparse);
        tensors.try_for_each(|t| check_tensor(t, prefix, listed))?;
        attribute.g.iter().chain(&attribute.graphs).try_for_each(|g| check_graph(g, prefix, listed))?;
    }
    Ok(())
}

fn sparse_parts(sparse: &pb::SparseTensorProto) -> impl Iterator<Item = &pb::TensorProto> {
    sparse.values.iter().chain(&sparse.indices)
}

fn check_tensor(tensor: &pb::TensorProto, prefix: &Path, listed: &HashSet<&str>) -> TractResult<()> {
    for entry in tensor.external_data.iter().filter(|e| e.key == "location") {
        let path = prefix.join(&entry.value);
        let parts: Option<Vec<&str>> = path
            .components()
            .filter(|c| !matches!(c, Component::CurDir))
            .map(|c| match c {
                Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect();
        if !parts.is_some_and(|parts| listed.contains(parts.join("/").as_str())) {
            bail!("it keeps weights in {:?}, a file the manifest does not list", entry.value);
        }
    }
    Ok(())
}

#[test]
fn guards_both_demucs_graphs_by_exact_digest() {
    for digest in [
        "d05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a",
        "82cd0479a55b6b4018b948c0bb620975f8cdc75f682f40ad1357d5eb834b438e",
    ] {
        assert!(needs_demucs_guard(digest));
        let near_match = format!("{}0", &digest[..63]);
        assert!(!needs_demucs_guard(&near_match));
    }
}
