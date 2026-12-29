// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A folder as the worker leaves it: 3 s of a constant level at 48 kHz.
fn downloaded(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("pressure-web-mix-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("Audio")).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(folder.join("Audio/Track 1.wav"), spec).unwrap();
    (0..144_000).for_each(|_| wav.write_sample(8_192_i16).unwrap());
    wav.finalize().unwrap();
    folder
}

fn mix() -> Value {
    json!({"name":"../CON: Song?","unsupported":[],"tempo":90,"tracks":[
            {"name":"Drums","gain":0.5,"mute":false,"solo":true,"seconds":3.0,"file":"Audio/Track 1.wav",
             "clips":[{"start":1.0,"offset":0.0,"length":1.0},{"start":2.0,"offset":1.5,"length":1.5}]},
            {"name":"Bass","gain":1.5,"mute":true,"solo":false,"seconds":3.0,"file":"Audio/Track 1.wav",
             "clips":[{"start":0.0,"offset":0.0,"length":3.0}]}]})
}

#[test]
fn printed_pattern_keeps_editable_notes_without_doubling_the_audio() {
    let folder = downloaded("pattern");
    let path = folder.join("Audio/Track 1.wav");
    let mut bytes = std::fs::read(&path).unwrap();
    let mut pattern = br#"{"version":1,"bpm":120,"notes":[[60,96,48,127]]}"#.to_vec();
    if pattern.len() % 2 == 1 {
        pattern.push(b' ');
    }
    let mut chunk = b"p1md".to_vec();
    chunk.extend((pattern.len() as u32).to_le_bytes());
    chunk.extend(pattern);
    bytes.splice(36..36, chunk);
    let size = bytes.len() as u32 - 8;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    std::fs::write(&path, &bytes).unwrap();
    let made = write(&json!({"folder":folder,"mix":mix()})).unwrap();
    assert!(made.notes[0].contains("MIDI"));
    let (session, warnings) = Session::open(&made.path).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let p = session.project();
    assert_eq!(p.tracks.len(), 3);
    assert!(p.channel(p.tracks[2].channel.unwrap()).unwrap().mute);
    let LaneData::Notes(notes) = &p.contents[2].lanes[0].data else { panic!() };
    assert_eq!((notes[0].key, notes[0].time, notes[0].duration, notes[0].velocity), (60, 0.75, 0.375, 1.));
    assert_eq!(p.arrangement.lanes[2].clips[1].offset, 2.25);
    bytes[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    assert!(patterns::pattern(&path, 90., 4.5).is_none());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_web_mix_opens_natively_with_its_positions_and_levels() {
    let folder = downloaded("native");
    let reply = json!({"folder":folder,"mix":mix()});
    let made = write(&reply).unwrap();
    assert_eq!(made.path, folder.join("Web mix - CON Song.p1proj"));
    assert!(made.notes.is_empty());
    assert!(write(&reply).is_none(), "an existing project is never replaced");

    let (session, warnings) = Session::open(&made.path).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let project = session.project();
    assert_eq!(project.transport.tempo_bpm, 90.0);
    let mixer: Vec<_> = project.tracks.iter().map(|t| project.channel(t.channel.unwrap()).unwrap()).collect();
    assert_eq!(
        mixer.iter().map(|c| (c.volume, c.mute, c.solo)).collect::<Vec<_>>(),
        [(0.5, false, true), (1.5, true, false)]
    );
    let seconds = |beats: f64| (beats * 60.0 / 90.0 * 1e6).round() / 1e6;
    let clips = &project.arrangement.lanes[0].clips;
    assert_eq!(
        clips.iter().map(|c| [c.start, c.offset, c.length].map(seconds)).collect::<Vec<_>>(),
        [[1.0, 0.0, 1.0], [2.0, 1.5, 1.5]]
    );
    assert!(clips.iter().all(|c| !c.audio.warped));
    // A mix brought in by an earlier version has the older ending and still opens.
    let legacy = made.path.with_extension("suhina");
    std::fs::rename(&made.path, &legacy).unwrap();
    let (older, warnings) = Session::open(&legacy).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(older.project(), project);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn web_routing_survives_project_save_and_reopen() {
    let folder = downloaded("routing");
    let mut mix = mix();
    mix["unsupported"] = json!(["master", "returns", "sidechain"]);
    mix["routing"] = json!({
        "master":{"chain":[{"id":"utility","params":{"gain":-3},"bypass":true},
                           {"id":"match-eq","params":{},"bypass":false,"reference":1},
                           {"id":"lfo","params":{},"bypass":false,"modulate":"balance"}],
                  "imager":{"width":1.2},"maximizer":{"threshold":-6,"ceiling":-1},
                  "sidechain":{"source":0,"target":1,"threshold":-20}},
        "returns":[{"type":"delay","gain":0.7,"mute":false,"params":{"time":0.3,"feedback":0.2}}],
        "sends":[[0.4],null]
    });
    let made = write(&json!({"folder":folder,"mix":mix})).unwrap();
    assert!(made.notes.is_empty());
    let (session, warnings) = Session::open(&made.path).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let p = session.project();
    let main = p.channels.iter().find(|c| c.role == ChannelRole::Master).unwrap();
    assert_eq!(
        main.devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
        ["utility", "match-eq", "lfo", "utility", "imager", "maximizer"]
    );
    assert_eq!(main.devices[1].inputs.len(), 1);
    assert_eq!(p.modulations.len(), 1);
    assert_eq!(p.modulations[0].source, main.devices[2].id);
    assert_eq!(p.modulations[0].target, main.devices[3].id);
    assert_eq!(p.modulations[0].param, "balance");
    assert!(!main.devices[0].enabled);
    assert_eq!(main.devices[0].params[0].value, -3.);
    let send = &p.channel(ChannelId(1)).unwrap().sends[0];
    assert_eq!(send.level, 0.4);
    let bus = p.channel(send.target).unwrap();
    assert_eq!(bus.output, Some(main.id));
    assert_eq!(bus.devices[0].name, "delay");
    let key = &p.channel(ChannelId(2)).unwrap().devices[0];
    assert_eq!(key.name, "compressor");
    assert_eq!(
        key.inputs,
        [suhina_engine::model::DeviceInput::key(ChannelId(1), suhina_engine::model::TapPoint::PostFader)]
    );
    for (path, bad) in [
        ("/routing/master/chain/0/id", json!("external")),
        ("/routing/master/sidechain/source", json!(2)),
        ("/routing/sends/0/0", json!(1.1)),
    ] {
        let mut broken = mix.clone();
        *broken.pointer_mut(path).unwrap() = bad;
        assert!(project(&broken).is_none());
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_is_left_out_is_named_and_damaged_replies_write_nothing() {
    let folder = downloaded("damaged");
    let mut full = mix();
    full["unsupported"] = json!(["master", "sidechain", "returns", "later", "newer"]);
    full.as_object_mut().unwrap().remove("tempo");
    let listed = notes(&full);
    assert_eq!(listed.len(), 5);
    assert_eq!(listed.iter().filter(|n| n.contains("other web edits")).count(), 1);
    assert!(listed[4].contains("120 BPM"));
    for (field, value) in [
        ("/tracks", json!([])),
        ("/tracks/0/gain", json!(4)),
        ("/tracks/0/seconds", json!(1e300)),
        ("/tracks/0/clips/0/length", json!(-1)),
        ("/tracks/0/clips/1/start", json!(0.5)),
        ("/tracks/1/clips", json!(null)),
    ] {
        let mut mix = mix();
        *mix.pointer_mut(field).unwrap() = value;
        assert!(write(&json!({"folder":folder,"mix":mix})).is_none(), "{field}");
    }
    assert!(write(&json!({"folder":"relative","mix":mix()})).is_none());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    std::fs::remove_dir_all(folder).unwrap();
}
