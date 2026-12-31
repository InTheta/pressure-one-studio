// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Opt-in comparison on a local, licensed model. Neither downloads nor writes anything.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use super::*;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

#[test]
#[ignore = "set SUHINA_PROFILE_MODEL to the installed HTDemucs 4 folder and use --release --nocapture"]
fn profile_splitter() {
    let folder = std::env::var_os("SUHINA_PROFILE_MODEL").unwrap();
    let folder = Path::new(&folder);
    let manifest = ModelManifest::read(&folder.join("manifest.json")).unwrap();
    assert_eq!(manifest.onnx_file().unwrap().sha256, DEMUCS_WEIGHTS[0]);
    let shape = manifest.shape();
    let mut input = vec![0_f32; shape.input_len()];
    for channel in input.chunks_mut(shape.window) {
        for (i, v) in channel.iter_mut().take(6 * 44100).enumerate() {
            *v = (i as f32 * 0.031).sin() * 0.2 + (i as f32 * 0.079).cos() * 0.1;
        }
    }
    let mut reference = None;
    let mut output = vec![0.; shape.output_len()];
    let mut system = System::new().unwrap();
    let pid = sysinfo::get_current_pid().unwrap();
    let mut cpu = || {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            false,
            ProcessRefreshKind::nothing().with_cpu(),
        );
        system.process(pid).unwrap().accumulated_cpu_time() as f64 / 1000.
    };
    let peak = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                if let Some(m) = memory_stats::memory_stats() {
                    peak.fetch_max(m.physical_mem, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let _stop = Stop(&stop);
        for run in 1..=3 {
            for fast in [false, true] {
                let case = if fast { "folded" } else { "original" };
                cache::clear();
                peak.store(0, Ordering::Relaxed);
                let mut last = (Instant::now(), cpu());
                let mut mark = |stage: &'static str| {
                    let now = (Instant::now(), cpu());
                    println!(
                        "{run} {case} {stage} wall={:.3} cpu={:.3} peak_mib={}",
                        (now.0 - last.0).as_secs_f64(),
                        now.1 - last.1,
                        peak.load(Ordering::Relaxed) >> 20
                    );
                    last = now;
                };
                manifest.check(folder).unwrap();
                mark("verify");
                let mut backend = OnnxBackend::prepare(&manifest, folder, &stop, fast, &mut mark).unwrap();
                mark("plan");
                backend.run(&input, &mut output).unwrap();
                mark("first");
                let expected = reference.get_or_insert_with(|| output.clone());
                assert!(expected.iter().any(|s| s.abs() > 0.001));
                assert!(output.iter().zip(&*expected).all(|(a, b)| (a - b).abs() <= 1e-6));
                backend.run(&input, &mut output).unwrap();
                mark("later");
                assert_eq!(&output, expected);
                if fast {
                    let plan = Arc::downgrade(&backend.model);
                    drop(backend);
                    mark("drop");
                    let warm = OnnxBackend::load(&manifest, folder).unwrap();
                    mark("warm");
                    assert!(plan.ptr_eq(&Arc::downgrade(&warm.model)));
                }
            }
        }
    });
}
