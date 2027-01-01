// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Local experiment, never invoked by Save. Explicitly opt into a trusted
//! project, an isolated catalog and a fresh output directory. No network.
use super::*;
use std::{collections::BTreeMap, fs, process::Command};
use suhina_engine::{
    FreezeRender, FrozenAudio, FrozenTracks, RenderInputs, RenderOptions, Renderer,
    model::{ChannelRole, TrackId},
};
use suhina_media::write::{AudioFileSpec, AudioFormat, BitDepth, WriteMode, write_audio_file};

const RATE: u32 = 48000;
fn input(key: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(key).unwrap())
}

fn difference(reference: &[f32], samples: &[f32]) -> Value {
    assert_eq!(reference.len(), samples.len());
    let mut peak = 0_f64;
    let mut sum = 0.;
    for (&a, &b) in reference.iter().zip(samples) {
        let delta = f64::from(a) - f64::from(b);
        assert!(delta.is_finite());
        peak = peak.max(delta.abs());
        sum += delta * delta;
    }
    let rms = (sum / reference.len() as f64).sqrt();
    json!({"peak":peak,"rms":rms,"pass":peak<=0.0001&&rms<=0.00001})
}

#[test]
#[ignore = "offline comparison, requires a trusted fixture and its licensed plug-ins"]
fn cloud_freeze_comparison() {
    let root = input("PRESSURE_FREEZE_OUT");
    fs::create_dir(&root).unwrap();
    let worker = input("PRESSURE_FREEZE_WORKER");
    let archive = input("PRESSURE_FREEZE_ARCHIVE");
    let sha = std::env::var("PRESSURE_FREEZE_SHA256").unwrap();
    let restored = Command::new(worker).arg("copy-restore").arg(archive).arg(&sha).output().unwrap();
    assert!(restored.status.success());
    let receipt: Value = serde_json::from_slice(&restored.stdout).unwrap();
    let (mut session, warnings) = Session::open(Path::new(receipt["path"].as_str().unwrap())).unwrap();
    assert!(warnings.is_empty());
    let mut projects = Projects::with_library(Library::new(settings_folder(), input("PRESSURE_FREEZE_HOST")));
    assert!(projects.load_audio(&mut session).is_empty());
    let env = projects.plugin_env();
    let data = session.export_data();
    let mut derived = data.project.clone();
    let reference = suhina_media::decode_file(&input("PRESSURE_FREEZE_REFERENCE")).unwrap();
    assert_eq!((reference.channels, reference.sample_rate), (2, RATE));
    let frames = reference.samples.len() / 2;
    let inputs = || RenderInputs::from_audio(&data.audio, suhina_session::devices()).with_assets(&data.assets);
    let mut sounds = BTreeMap::new();
    let mut rows = Vec::new();
    for track in &mut derived.tracks {
        let Some(channel) = track.channel.and_then(|c| data.project.channel(c)) else { continue };
        let names: Vec<_> = suhina_engine::model::walk_devices(&channel.devices)
            .into_iter()
            .filter(|(_, d)| external(d) && d.enabled)
            .map(|(_, d)| d.plugin_name().to_owned())
            .collect();
        // A time-dependent built-in return also needs a control print if
        // removing a plug-in changes the latency at its input.
        let dependent = channel.role == ChannelRole::Effect
            && data.project.channels.iter().any(|c| {
                c.sends.iter().any(|send| send.target == channel.id && send.level > 0.)
                    && suhina_engine::model::walk_devices(&c.devices).into_iter().any(|(_, d)| external(d) && d.enabled)
            });
        if names.is_empty() && !dependent {
            continue;
        }
        let id = track.id;
        let bus = channel.role != ChannelRole::Regular || data.project.tracks.iter().any(|t| t.parent == Some(id));
        track.frozen = true;
        let mut samples = Vec::new();
        if !bus {
            let neutral = suhina_engine::freeze_project(&data.project, id);
            let started = suhina_session::start_offline(&neutral, &data.audio, &env, RATE);
            assert!(started.notices.is_empty());
            let mut render = FreezeRender::new(&neutral, inputs().with_plugins(started.plugins), RATE, id).unwrap();
            render.set_implicit_tones(true);
            while let Some(block) = render.step(512) {
                samples.extend_from_slice(block);
            }
            assert_eq!(render.plugin_misses(), 0);
        }
        sounds.insert(id.0, samples);
        rows.push(json!({"trackId":id.0,"plugins":names,"scope":if bus{"dependentBus"}else{"track"},"projectSha256":sha,"tap":"postFxPreFader"}));
    }
    assert!(!rows.is_empty());
    // Bus inputs include sends. Take those taps from the full compensated
    // graph. A bus print remains valid only for the exact upstream mix.
    let mut started = suhina_session::start_offline(&data.project, &data.audio, &env, RATE);
    assert!(started.notices.is_empty());
    let mut live = Renderer::build(
        &data.project,
        inputs().with_plugins(std::mem::take(&mut started.plugins)),
        RATE,
        RenderOptions::PLAYING,
    )
    .unwrap();
    live.set_follow_loop(false);
    live.set_offline(true);
    live.keep_track_sounds();
    let latency = live.latency() as usize;
    let mut native = vec![0.; (frames + latency) * 2];
    let mut taps = BTreeMap::<u32, Vec<f32>>::new();
    let mut offset = 0;
    for block in native.chunks_mut(1024) {
        live.process(block);
        let n = block.len() / 2;
        for (id, late, tap) in live.track_sounds(n) {
            if let Some(row) = rows.iter_mut().find(|r| r["trackId"] == id.0) {
                row["latencyFrames"] = json!(late);
                let skip = (late as usize).saturating_sub(offset).min(n);
                taps.entry(id.0).or_default().extend_from_slice(&tap[skip * 2..]);
            }
        }
        offset += n;
    }
    assert_eq!(live.plugin_misses(), 0);
    let baseline = difference(&reference.samples, &native[latency * 2..]);
    drop(live);
    drop(started);
    drop(native);
    let mut frozen = FrozenTracks::default();
    for row in &mut rows {
        let id = TrackId(row["trackId"].as_u64().unwrap() as u32);
        let mut samples = sounds.remove(&id.0).unwrap();
        let mut tap = taps.remove(&id.0).unwrap();
        tap.truncate(frames * 2);
        assert_eq!(tap.len(), frames * 2);
        if samples.is_empty() {
            samples = tap;
        } else {
            samples.resize(frames * 2, 0.);
            row["isolatedVsGraph"] = difference(&tap, &samples);
            if row["isolatedVsGraph"]["pass"] != true {
                samples = tap;
                row["fullGraphFallback"] = json!(true);
            }
        }
        samples.truncate(frames * 2);
        let peak = samples.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
        let scale = peak.max(1.0);
        for x in &mut samples {
            *x /= scale;
        }
        let name = format!("track-{}.flac", id.0);
        let path = root.join(&name);
        let spec =
            AudioFileSpec { format: AudioFormat::Flac, depth: BitDepth::Pcm24, ..AudioFileSpec::float_wav(RATE) };
        write_audio_file(&path, &samples, &spec, WriteMode::Export { overwrite: false }).unwrap();
        row["file"] = json!(name);
        row["bytes"] = json!(path.metadata().unwrap().len());
        row["frames"] = json!(samples.len() / 2);
        row["scale"] = json!(scale);
        drop(samples);
        let mut pcm = suhina_media::decode_file(&path).unwrap();
        assert_eq!((pcm.channels, pcm.sample_rate), (2, RATE));
        for x in &mut pcm.samples {
            *x *= scale;
        }
        let mut audio = FrozenAudio::new(RATE);
        audio.push(&pcm.samples);
        frozen.insert(&derived, id, Arc::new(audio));
    }
    assert_eq!(frozen.replaced(&derived, RATE).len(), rows.len(), "a pre-FX key still needs a live source");
    let compare = |frozen: FrozenTracks| {
        let mut replay = Renderer::build(&derived, inputs().with_frozen(frozen), RATE, RenderOptions::PLAYING).unwrap();
        replay.set_follow_loop(false);
        replay.set_offline(true);
        let lead = replay.latency() as usize;
        let mut mix = vec![0.; (frames + lead) * 2];
        for block in mix.chunks_mut(1024) {
            replay.process(block);
        }
        let result = difference(&reference.samples, &mix[lead * 2..]);
        (lead, result)
    };
    let mut live_returns = frozen.clone();
    for row in &rows {
        if row["plugins"].as_array().unwrap().is_empty() {
            live_returns.remove(TrackId(row["trackId"].as_u64().unwrap() as u32));
        }
    }
    let (_, control) = compare(live_returns);
    let (lead, result) = compare(frozen);
    let report = json!({"projectSha256":sha,"rate":RATE,"frames":frames,"nativeLatency":latency,"replayLatency":lead,"tracks":rows,"baseline":baseline,"liveBuiltinReturns":control,"comparison":result});
    fs::write(root.join("freeze.json"), serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    assert_eq!(baseline["pass"], true);
    assert_eq!(result["pass"], true);
}
