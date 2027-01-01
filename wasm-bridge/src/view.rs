// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the browser draws: the project as the desktop reads it, reduced to plain JSON. Nothing
//! here is a path, a script or plug-in state.
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use suhina_device_api::{ParamInfo, ParamKind, Unit};
use suhina_device_registry as registry;
use suhina_engine::model::*;

/// Most characters of any name the page shows.
const NAME: usize = 200;

fn text(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).take(NAME).collect()
}

fn color(rgb: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

/// The number the archive gives a bundled sample: `Audio/12.wav` is 12. The page only ever
/// receives this number.
pub fn sample_index(file: &str) -> Option<usize> {
    let (index, extension) = file.strip_prefix("Audio/")?.split_once('.')?;
    let plain = ["wav", "mp3", "flac"].contains(&extension) && index.bytes().all(|b| b.is_ascii_digit());
    if plain { index.parse().ok() } else { None }
}

/// Whether a device is heard here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Yes,
    /// Switched off in the project.
    Off,
    /// A plug-in of another maker, which cannot run in a browser.
    Plugin,
    /// Something of Suhina this version of the engine does not have.
    Unknown,
    /// An amp model or impulse response that is not in the cloud copy.
    File,
    /// A group with a device inside that is not heard.
    Partly,
}

impl Heard {
    fn name(self) -> &'static str {
        match self {
            Self::Yes => "heard",
            Self::Off => "off",
            Self::Plugin => "plugin",
            Self::Unknown => "unknown",
            Self::File => "file",
            Self::Partly => "partly",
        }
    }

    pub fn is_missing(self) -> bool {
        !matches!(self, Self::Yes | Self::Off)
    }
}

pub fn heard(device: &Device) -> Heard {
    if !device.enabled {
        return Heard::Off;
    }
    match &device.kind {
        DeviceKind::Builtin(id) if registry::info(id).is_none() => Heard::Unknown,
        DeviceKind::Builtin(id)
            if registry::is_file_device(id) && device.state.as_ref().is_some_and(|s| !s.is_empty()) =>
        {
            Heard::File
        }
        DeviceKind::Builtin(_) => Heard::Yes,
        DeviceKind::Sd => {
            let source = device.state.as_deref().and_then(|bytes| std::str::from_utf8(bytes).ok());
            let runs = source.is_some_and(|sd| suhina_device_sdk::DeviceGraph::from_sd(sd).is_ok());
            if runs { Heard::Yes } else { Heard::Unknown }
        }
        DeviceKind::Group(group) => {
            let inside = group.branches.iter().map(|b| &b.devices).chain(group.returns.iter().map(|r| &r.devices));
            if inside.flatten().any(|d| heard(d).is_missing()) { Heard::Partly } else { Heard::Yes }
        }
        _ => Heard::Plugin,
    }
}

fn format_name(kind: &DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Builtin(_) => "Suhina",
        DeviceKind::Sd => "Device graph",
        DeviceKind::Faust { .. } => "Faust",
        DeviceKind::Clap { .. } => "CLAP",
        DeviceKind::Vst3 { .. } => "VST3",
        DeviceKind::Vst2 { .. } => "VST2",
        DeviceKind::Au { .. } | DeviceKind::Au3 { .. } => "Audio Unit",
        DeviceKind::Foreign { .. } => "Imported",
        DeviceKind::Group(group) if group.drum_kit => "Drum kit",
        DeviceKind::Group(_) => "Device group",
    }
}

fn amount(value: f64, info: &ParamInfo) -> String {
    match &info.kind {
        ParamKind::Toggle => return if value >= 0.5 { "On" } else { "Off" }.into(),
        ParamKind::Choice(labels) => return text(labels.get(value.round().max(0.0) as usize).unwrap_or("")),
        ParamKind::Integer => return format!("{value:.0}"),
        ParamKind::Continuous(_) => {}
    }
    match info.unit {
        Unit::Decibels => format!("{value:.1} dB"),
        Unit::Hertz if value >= 1000.0 => format!("{:.2} kHz", value / 1000.0),
        Unit::Hertz => format!("{value:.0} Hz"),
        Unit::Seconds if value < 1.0 => format!("{:.0} ms", value * 1000.0),
        Unit::Seconds => format!("{value:.2} s"),
        Unit::Percent => format!("{:.0} %", value * 100.0),
        Unit::Balance if value.abs() < 0.005 => "C".into(),
        Unit::Balance => format!("{:.0} {}", value.abs() * 100.0, if value < 0.0 { "L" } else { "R" }),
        Unit::Octaves => format!("{value:.2} oct"),
        Unit::Semitones => format!("{value:.1} st"),
        _ => format!("{value:.2}"),
    }
}

fn devices(list: &[Device], depth: usize) -> Vec<Value> {
    let mut out = Vec::new();
    for device in list {
        let mut params = Vec::new();
        if let DeviceKind::Builtin(id) = &device.kind
            && let Some(info) = registry::info(id)
        {
            for saved in &device.params {
                if let Some(info) = info.params.iter().find(|p| p.id == saved.id) {
                    params.push(json!([text(&info.name), amount(saved.value, info)]));
                }
            }
        }
        out.push(json!({
            "name": text(&device.name),
            "format": format_name(&device.kind),
            "state": heard(device).name(),
            "instrument": device.instrument,
            "depth": depth,
            "params": params,
        }));
        if let DeviceKind::Group(group) = &device.kind
            && depth < MAX_DEVICE_GROUP_DEPTH
        {
            for branch in &group.branches {
                out.extend(devices(&branch.devices, depth + 1));
            }
            for back in &group.returns {
                out.extend(devices(&back.devices, depth + 1));
            }
        }
    }
    out
}

/// The names of the devices in `list` that are not heard, at any depth, each once. A group that
/// is switched off hides what is in it.
fn missing(list: &[Device], out: &mut Vec<String>) {
    for device in list {
        match heard(device) {
            Heard::Yes | Heard::Off => {}
            Heard::Partly => {
                if let DeviceKind::Group(group) = &device.kind {
                    group.branches.iter().for_each(|b| missing(&b.devices, out));
                    group.returns.iter().for_each(|r| missing(&r.devices, out));
                }
            }
            _ if !out.contains(&text(&device.name)) => out.push(text(&device.name)),
            _ => {}
        }
    }
}

fn automation(name: &str, lanes: &[AutomationLane], label: impl Fn(&str) -> String) -> Vec<Value> {
    let drawn = lanes.iter().filter(|lane| !lane.points.is_empty());
    drawn
        .map(|lane| {
            let points: Vec<Value> = lane.points.iter().map(|p| json!([p.beat, p.value])).collect();
            json!({ "device": name, "param": text(&label(&lane.param)), "on": lane.enabled, "points": points })
        })
        .collect()
}

fn capitalized(id: &str) -> String {
    let mut letters = id.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn clip(clip: &Clip, content: &ClipContent, track: TrackId) -> Value {
    let lanes = || content.lanes.iter().filter(|lane| lane.target.is_none_or(|t| t == track));
    let file = lanes().find_map(|lane| match &lane.data {
        LaneData::Audio(region) => sample_index(&region.file),
        LaneData::Notes(_) => None,
    });
    let audio = lanes().any(|lane| matches!(lane.data, LaneData::Audio(_)));
    let mut out = json!({
        "start": clip.start,
        "length": clip.length,
        "offset": played_from(clip.offset, clip.loop_range.map(|r| (r.start, r.end))),
        "name": text(&content.name),
        "content": content.id.0,
        "audio": audio,
    });
    let Some(map) = out.as_object_mut() else { return out };
    if let Some(range) = clip.loop_range.filter(|r| r.end > r.start) {
        map.insert("loop".into(), json!([range.start, range.end]));
    }
    if let Some(own) = clip.color {
        map.insert("color".into(), json!(color(own)));
    }
    if !clip.enabled {
        map.insert("off".into(), json!(true));
    }
    let (fade_in, fade_out) = clip.fitted_fades();
    if audio && (fade_in > 0.0 || fade_out > 0.0) {
        map.insert("fades".into(), json!([fade_in, fade_out]));
    }
    if audio {
        map.insert("file".into(), json!(file));
        map.insert("gain".into(), json!(clip.audio.gain));
        if clip.audio.warped {
            map.insert("mode".into(), json!(crate::clip_shape::mode_name(clip.audio.stretch)));
            let markers: Vec<Value> = clip.audio.warp_markers.iter().map(|m| json!([m.time, m.audio_time])).collect();
            map.insert("warp".into(), json!(markers));
        } else if clip.audio.transpose != 0.0 {
            map.insert("transpose".into(), json!(clip.audio.transpose));
        }
    }
    out
}

/// One row: a track, a return or the main output.
struct Row<'a> {
    id: TrackId,
    name: &'a str,
    color: Rgb,
    kind: &'static str,
    channel: Option<&'a Channel>,
    clips: Vec<Value>,
}

impl Row<'_> {
    fn value(self, tracks: &HashMap<ChannelId, u32>) -> Value {
        let mut lanes = Vec::new();
        let (mut absent, mut sends) = (Vec::new(), Vec::new());
        let chain = self.channel.map_or(&[][..], |c| &c.devices);
        missing(chain, &mut absent);
        if let Some(channel) = self.channel {
            sends.extend(channel.sends.iter().map(|s| json!([tracks.get(&s.target), s.level])));
            lanes.extend(automation("", &channel.automation, capitalized));
        }
        for (_, device) in walk_devices(chain) {
            let info = if let DeviceKind::Builtin(id) = &device.kind { registry::info(id) } else { None };
            lanes.extend(automation(&text(&device.name), &device.automation, |id| {
                let named = info.and_then(|i| i.params.iter().find(|p| p.id == id));
                named.map_or_else(|| id.into(), |p| p.name.to_string())
            }));
        }
        let silent = self.kind == "midi"
            && walk_devices(chain).iter().any(|(_, d)| d.instrument && d.enabled && heard(d).is_missing());
        json!({
            "id": self.id.0,
            "name": text(self.name),
            "color": color(self.color),
            "kind": self.kind,
            "strip": self.channel.is_some(),
            "volume": self.channel.map_or(1.0, |c| c.volume),
            "pan": self.channel.map_or(0.0, |c| c.pan),
            "mute": self.channel.is_some_and(|c| c.mute),
            "solo": self.channel.is_some_and(|c| c.solo),
            "sends": sends,
            "sendModes": self.channel.into_iter().flat_map(|c| &c.sends).map(|s| if s.pre_fader {"pre"} else {"post"}).collect::<Vec<_>>(),
            "devices": devices(chain, 0),
            "missing": absent,
            "silent": silent,
            "automation": lanes,
            "clips": self.clips,
        })
    }
}

fn clips(project: &Project) -> (BTreeMap<u32, Vec<Value>>, f64) {
    let contents: HashMap<ContentId, &ClipContent> = project.contents.iter().map(|c| (c.id, c)).collect();
    let mut clips: BTreeMap<u32, Vec<Value>> = BTreeMap::new();
    let mut end = 0.0f64;
    for lane in &project.arrangement.lanes {
        for placed in &lane.clips {
            let Some(content) = contents.get(&placed.content) else { continue };
            end = end.max(placed.start + placed.length);
            // A lane without a track holds patterns that name the tracks they play on.
            let mut tracks: Vec<TrackId> = content.lanes.iter().filter_map(|l| l.target.or(lane.track)).collect();
            if tracks.is_empty() {
                tracks.extend(lane.track);
            }
            tracks.sort();
            tracks.dedup();
            for track in tracks {
                clips.entry(track.0).or_default().push(clip(placed, content, track));
            }
        }
    }
    (clips, end)
}

fn notes(project: &Project) -> HashMap<String, Value> {
    let mut out = HashMap::new();
    for content in &project.contents {
        let mut lanes = Vec::new();
        for lane in content.lanes.iter() {
            if let LaneData::Notes(notes) = &lane.data {
                let notes: Vec<Value> =
                    notes.iter().map(|n| json!([n.time, n.duration, n.key, n.velocity, n.muted])).collect();
                lanes.push(json!({ "track": lane.target.map(|t| t.0), "notes": notes }));
            }
        }
        if !lanes.is_empty() {
            out.insert(content.id.0.to_string(), json!(lanes));
        }
    }
    out
}

/// The whole project as the page draws it. `seconds` is how long the engine plays it.
pub fn project(project: &Project, seconds: f64) -> Value {
    let (mut clips, end) = clips(project);
    let parents: Vec<TrackId> = project.tracks.iter().filter_map(|t| t.parent).collect();
    let by_channel: HashMap<ChannelId, u32> =
        project.tracks.iter().filter_map(|t| Some((t.channel?, t.id.0))).collect();
    let (mut tracks, mut returns) = (Vec::new(), Vec::new());
    for (place, track) in project.tracks.iter().enumerate() {
        let channel = track.channel.and_then(|id| project.channel(id));
        let back = channel.is_some_and(|c| c.role == ChannelRole::Effect);
        let kind = match track {
            t if t.folder => "folder",
            _ if back => "return",
            t if parents.contains(&t.id) => "group",
            t if t.content.notes && !t.content.audio => "midi",
            _ => "audio",
        };
        let row = Row {
            id: track.id,
            name: &track.name,
            color: track.color.unwrap_or(LEGACY_TRACK_COLORS[place % LEGACY_TRACK_COLORS.len()]),
            kind,
            channel,
            clips: clips.remove(&track.id.0).unwrap_or_default(),
        };
        let mut row = row.value(&by_channel);
        row["parent"] = json!(track.parent.map(|p| p.0));
        row["depth"] = json!(project.group_depth(track.id).unwrap_or(0));
        row["frozen"] = json!(track.frozen);
        if back { &mut returns } else { &mut tracks }.push(row);
    }
    tracks.append(&mut returns);
    if let Some(main) = project.main_channel() {
        let row = Row {
            id: TrackId::MAIN,
            name: "Main",
            color: Rgb(0x4f, 0xe0, 0xa6),
            kind: "main",
            channel: Some(main),
            clips: Vec::new(),
        };
        tracks.push(row.value(&by_channel));
    }
    let transport = &project.transport;
    let tempo: Vec<Value> = transport.tempo_changes.iter().map(|p| json!([p.beat, p.bpm, p.ramp])).collect();
    let bars = transport.time_signature_changes.iter();
    let bars: Vec<Value> =
        bars.map(|c| json!([c.bar, c.time_signature.numerator, c.time_signature.denominator])).collect();
    let markers = project.arrangement.markers.iter();
    let markers: Vec<Value> = markers.map(|m| json!([m.beat, m.length, text(&m.name)])).collect();
    json!({
        "tempo": transport.tempo_bpm,
        "tempoChanges": tempo,
        "signature": [transport.time_signature.numerator, transport.time_signature.denominator],
        "signatureChanges": bars,
        "loop": transport.loop_range.filter(LoopRange::is_valid_region).map(|r| [r.start, r.end]),
        "loopOn": transport.looping().is_some(),
        "markers": markers,
        "end": end,
        "seconds": seconds,
        "tracks": tracks,
        "notes": notes(project),
    })
}
