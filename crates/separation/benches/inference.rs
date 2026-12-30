// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Load time, time per window and memory of the ONNX backend on a synthetic graph.
//!
//! `cargo bench -p suhina-separation --bench inference -- [--blocks 28] [--threads 1,2,4,8]
//! [--runs 3] [--write <folder>]`
//!
//! The graph has the size and the kinds of operations of a large waveform separator (strided
//! convolutions, wide pointwise layers, attention, transposed convolutions, half-precision
//! weights) and random weights: it separates nothing, and no published model is needed. Its
//! numbers show how the runtime scales, not how long a real model takes. `--write` leaves the
//! model with its manifest in a folder for an end-to-end run, and measures nothing.

#![allow(clippy::unwrap_used)] // a measuring tool, not shipped

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use prost::Message;
use sha2::{Digest, Sha256};
use suhina_separation::{
    Architecture, Backend, LicenseInfo, ModelFile, ModelManifest, OnnxBackend, StemSpec, Weighting,
};
use tract_onnx::pb::{self, attribute_proto::AttributeType, tensor_proto::DataType};

/// 7.8 s at 44.1 kHz, divisible by the four strides of 4.
const WINDOW: usize = 344_064;
const WIDTHS: [usize; 5] = [2, 48, 96, 192, 384];

#[derive(Default)]
struct Graph {
    nodes: Vec<pb::NodeProto>,
    weights: Vec<pb::TensorProto>,
    seed: u64,
}

fn ints(name: &str, ints: &[i64]) -> pb::AttributeProto {
    pb::AttributeProto {
        name: name.into(),
        r#type: AttributeType::Ints as i32,
        ints: ints.into(),
        ..Default::default()
    }
}

fn int(name: &str, i: i64) -> pb::AttributeProto {
    pb::AttributeProto { name: name.into(), r#type: AttributeType::Int as i32, i, ..Default::default() }
}

impl Graph {
    fn node(&mut self, op: &str, inputs: &[&str], attribute: Vec<pb::AttributeProto>) -> String {
        let output = format!("v{}", self.nodes.len());
        self.nodes.push(pb::NodeProto {
            op_type: op.into(),
            input: inputs.iter().map(|s| (*s).into()).collect(),
            output: vec![output.clone()],
            attribute,
            ..Default::default()
        });
        output
    }

    /// Half-precision weights of magnitude 2⁻⁷ to 2⁻⁶ with random signs, cast to 32 bits.
    fn weight(&mut self, dims: &[usize]) -> String {
        let name = format!("w{}", self.weights.len());
        let mut raw = Vec::with_capacity(2 * dims.iter().product::<usize>());
        for _ in 0..dims.iter().product() {
            self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let bits = (self.seed >> 40) as u16;
            raw.extend_from_slice(&((bits & 0x83ff) | (8 << 10)).to_le_bytes());
        }
        self.weights.push(pb::TensorProto {
            name: name.clone(),
            dims: dims.iter().map(|&d| d as i64).collect(),
            data_type: DataType::Float16 as i32,
            raw_data: raw,
            ..Default::default()
        });
        self.node("Cast", &[&name], vec![int("to", DataType::Float as i64)])
    }

    fn conv(&mut self, input: &str, from: usize, to: usize, kernel: usize) -> String {
        let weight = self.weight(&[to, from, kernel]);
        let stride = if kernel == 1 { 1 } else { 4 };
        let pad = if kernel == 1 { 0 } else { 2 };
        self.node("Conv", &[input, &weight], vec![ints("strides", &[stride]), ints("pads", &[pad, pad])])
    }

    fn relu(&mut self, input: &str) -> String {
        self.node("Relu", &[input], Vec::new())
    }
}

fn value(name: &str, dims: &[usize]) -> pb::ValueInfoProto {
    let dim = dims
        .iter()
        .map(|&d| pb::tensor_shape_proto::Dimension {
            value: Some(pb::tensor_shape_proto::dimension::Value::DimValue(d as i64)),
            ..Default::default()
        })
        .collect();
    let tensor =
        pb::type_proto::Tensor { elem_type: DataType::Float as i32, shape: Some(pb::TensorShapeProto { dim }) };
    pb::ValueInfoProto {
        name: name.into(),
        r#type: Some(pb::TypeProto { value: Some(pb::type_proto::Value::TensorType(tensor)), ..Default::default() }),
        ..Default::default()
    }
}

fn model(blocks: usize) -> pb::ModelProto {
    let mut g = Graph { seed: 1, ..Default::default() };
    let mut x = "mix".to_owned();
    for pair in WIDTHS.windows(2) {
        x = g.conv(&x, pair[0], pair[1], 8);
        x = g.relu(&x);
    }
    let width = WIDTHS[4];
    for block in 0..blocks {
        if block % 4 == 0 {
            let q = g.conv(&x, width, width, 1);
            let k = g.conv(&x, width, width, 1);
            let q = g.node("Transpose", &[&q], vec![ints("perm", &[0, 2, 1])]);
            let scores = g.node("MatMul", &[&q, &k], Vec::new());
            let scores = g.node("Softmax", &[&scores], vec![int("axis", 2)]);
            let mixed = g.node("MatMul", &[&x, &scores], Vec::new());
            x = g.node("Add", &[&x, &mixed], Vec::new());
        }
        let wide = g.conv(&x, width, 4 * width, 1);
        let wide = g.relu(&wide);
        let back = g.conv(&wide, 4 * width, width, 1);
        x = g.node("Add", &[&x, &back], Vec::new());
    }
    for (from, to) in [(384, 192), (192, 96), (96, 48), (48, 8)] {
        let weight = g.weight(&[from, to, 8]);
        let shape = vec![ints("strides", &[4]), ints("pads", &[2, 2])];
        x = g.node("ConvTranspose", &[&x, &weight], shape);
        if to != 8 {
            x = g.relu(&x);
        }
    }
    pb::ModelProto {
        ir_version: 7,
        opset_import: vec![pb::OperatorSetIdProto { version: 13, ..Default::default() }],
        graph: Some(pb::GraphProto {
            name: "synthetic".into(),
            node: g.nodes,
            initializer: g.weights,
            input: vec![value("mix", &[1, 2, WINDOW])],
            output: vec![value(&x, &[1, 8, WINDOW])],
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn write(folder: &Path, blocks: usize) -> ModelManifest {
    std::fs::create_dir_all(folder).unwrap();
    let bytes = model(blocks).encode_to_vec();
    std::fs::write(folder.join("synthetic.onnx"), &bytes).unwrap();
    let stem = |id: &str| StemSpec { id: id.into(), name: id.to_uppercase(), color: "#40a0ff".into() };
    let manifest = ModelManifest {
        id: "synthetic".into(),
        name: "Synthetic".into(),
        architecture: Architecture::OnnxTimeDomain,
        stems: ["a", "b", "c", "d"].map(stem).into(),
        sample_rate: 44_100,
        channels: 2,
        window: WINDOW,
        hop: WINDOW / 4 * 3,
        weighting: Weighting::Triangle,
        files: vec![ModelFile {
            path: "synthetic.onnx".into(),
            sha256: Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect(),
            size: bytes.len() as u64,
        }],
        license: LicenseInfo {
            spdx: "CC0-1.0".into(),
            source_url: "https://creativecommons.org/publicdomain/zero/1.0/".into(),
            checked_date: "2026-12-30".into(),
        },
        training_data: Some("none: random weights".into()),
        credit: None,
        crossovers: Vec::new(),
    };
    std::fs::write(folder.join("manifest.json"), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    println!("synthetic graph: {blocks} blocks, {:.0} MiB on disk", mib(bytes.len()));
    manifest
}

fn mib(bytes: usize) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}

fn memory() -> usize {
    memory_stats::memory_stats().map_or(0, |m| m.physical_mem)
}

/// The most memory the process had since the last call, sampled every few milliseconds.
struct Peak(Arc<AtomicUsize>);

impl Peak {
    fn start() -> Self {
        let peak = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&peak);
        std::thread::spawn(move || {
            loop {
                seen.fetch_max(memory(), Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Self(peak)
    }

    fn take(&self) -> f64 {
        mib(self.0.swap(memory(), Ordering::Relaxed))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let blocks = option("--blocks").map_or(28, |v| v.parse().unwrap());
    if let Some(folder) = option("--write") {
        write(Path::new(&folder), blocks);
        return;
    }
    let runs: usize = option("--runs").map_or(3, |v| v.parse().unwrap());
    let threads = option("--threads").unwrap_or_else(|| "1,2,4,8".into());
    let folder: PathBuf = std::env::temp_dir().join(format!("suhina-inference-{}", std::process::id()));
    let manifest = write(&folder, blocks);
    let peak = Peak::start();
    println!("before loading: {:.0} MiB", mib(memory()));

    let mut loaded = None;
    for load in ["first load", "second load"] {
        loaded = None;
        let (freed, start) = (mib(memory()), Instant::now());
        peak.take();
        loaded = Some(OnnxBackend::load(&manifest, &folder).unwrap()).or(loaded);
        let time = start.elapsed().as_secs_f64();
        println!(
            "{load}: {time:.2} s, {freed:.0} MiB before, {:.0} MiB after, {:.0} MiB peak",
            mib(memory()),
            peak.take()
        );
    }
    let mut backend = loaded.unwrap();
    println!("chosen for this computer: {} threads", backend.threads());

    let input: Vec<f32> = (0..2 * WINDOW).map(|i| ((i * 7919) % 2003) as f32 / 2003.0 - 0.5).collect();
    let mut expected: Option<Vec<f32>> = None;
    for count in threads.split(',').map(|n| n.parse::<usize>().unwrap()) {
        backend = backend.with_threads(count);
        let mut output = vec![0.0; backend.shape().output_len()];
        let mut times = Vec::new();
        peak.take();
        for _ in 0..runs {
            let start = Instant::now();
            backend.run(&input, &mut output).unwrap();
            times.push(start.elapsed().as_secs_f64());
        }
        times.sort_by(f64::total_cmp);
        let same = expected.get_or_insert_with(|| output.clone()).iter().map(|v| v.to_bits());
        let same = same.eq(output.iter().map(|v| v.to_bits()));
        println!(
            "{count:>2} threads: median {:.2} s, {:.2} to {:.2} s, {:.0} MiB peak, output identical: {same}",
            times[runs / 2],
            times[0],
            times[runs - 1],
            peak.take()
        );
    }
    println!("kept with the model loaded: {:.0} MiB", mib(memory()));
    drop(backend);
    println!("after dropping it: {:.0} MiB", mib(memory()));
    let _ = std::fs::remove_dir_all(&folder);
}
