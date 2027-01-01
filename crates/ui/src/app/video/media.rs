// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded local decoding. All subprocess work runs on a worker thread.
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime},
};

pub(super) const WIDTH: usize = 256;
pub(super) const HEIGHT: usize = 144;
pub(super) const FRAME: usize = WIDTH * HEIGHT * 3;
pub(super) const FPS: usize = 6;
const MAX_SECONDS: usize = 120;
const CHANGED: &str = "Source changed. Reopen the video.";
const FAILED: &str = "Video processing failed. Check the codecs and your FFmpeg installation.";
pub(super) type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone)]
pub(super) struct Source {
    path: PathBuf,
    stamp: (u64, SystemTime),
    pub duration: f64,
}

pub(super) struct Preview {
    pub source: Source,
    pub frames: Vec<u8>,
    pub peaks: Vec<f32>,
}

fn local(path: &Path) -> bool {
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return false;
    }
    path.is_absolute()
}

fn stamp(path: &Path) -> Result<(u64, SystemTime)> {
    if !local(path) {
        return Err("Select a local file.");
    }
    let meta = path.symlink_metadata().map_err(|_| "Unable to open the video.")?;
    if !meta.is_file() || meta.len() > 512 * 1024 * 1024 {
        return Err("Choose a regular video file up to 512 MiB.");
    }
    Ok((meta.len(), meta.modified().map_err(|_| CHANGED)?))
}

fn extension(path: &Path) -> String {
    path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase()
}

fn input(path: &Path, probe: bool) -> Result<Command> {
    let name = if probe { "ffprobe" } else { "ffmpeg" };
    let executable = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|dir| local(dir))
        .map(|dir| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| p.is_file())
        .ok_or("Install FFmpeg and ffprobe on PATH, then restart Pressure One.")?;
    let mut cmd = suhina_child::command(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.args(["-v", "error", "-protocol_whitelist", "file", "-threads", "2"]);
    if !probe {
        cmd.arg("-nostdin");
    }
    // Force a container demuxer so renamed playlists cannot open additional resources.
    match extension(path).as_str() {
        "mov" | "mp4" => cmd.args(["-f", "mov", "-enable_drefs", "0", "-use_absolute_path", "0"]),
        "webm" | "mkv" => cmd.args(["-f", "matroska"]),
        _ => return Err("Choose MP4, MOV, WebM or MKV."),
    };
    cmd.arg("-i").arg(path);
    Ok(cmd)
}

fn run(cmd: &mut Command, limit: usize, seconds: u64) -> Result<Vec<u8>> {
    let mut child =
        cmd.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|_| FAILED)?;
    let pipe = child.stdout.take().ok_or(FAILED)?;
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        pipe.take(limit as u64 + 1).read_to_end(&mut data).map_err(|_| FAILED)?;
        if data.len() > limit {
            return Err("Video exceeds the processing size limit.");
        }
        Ok(data)
    });
    let start = Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if start.elapsed() < Duration::from_secs(seconds) => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Video processing timed out.");
            }
        }
    };
    let data = reader.join().map_err(|_| FAILED)??;
    if !ok || data.is_empty() {
        return Err(FAILED);
    }
    Ok(data)
}

pub(super) fn load(path: PathBuf) -> Result<Preview> {
    let original = stamp(&path)?;
    let info = run(
        input(&path, true)?.args(["-show_entries", "format=duration:stream=codec_type,width,height", "-of", "json"]),
        65536,
        15,
    )?;
    let info: serde_json::Value = serde_json::from_slice(&info).map_err(|_| FAILED)?;
    let streams = info["streams"].as_array().ok_or(FAILED)?;
    let video = streams.iter().find(|s| s["codec_type"] == "video").ok_or("No video stream.")?;
    let duration =
        info["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).ok_or("Unknown video length.")?;
    if !(0.1..=MAX_SECONDS as f64).contains(&duration)
        || ["width", "height"].iter().any(|k| !(1..=4096).contains(&video[*k].as_u64().unwrap_or_default()))
    {
        return Err("Choose a 0.1–120 s video with sides up to 4096 px.");
    }
    let filter = format!(
        "fps={FPS}:round=up,scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=decrease,pad={WIDTH}:{HEIGHT}:(ow-iw)/2:(oh-ih)/2"
    );
    let frames = run(
        input(&path, false)?
            .args(["-map", "0:v:0", "-an", "-vf", &filter, "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"]),
        FRAME * FPS * MAX_SECONDS,
        90,
    )?;
    if !frames.len().is_multiple_of(FRAME) {
        return Err(FAILED);
    }
    let mut peaks = Vec::new();
    if streams.iter().any(|s| s["codec_type"] == "audio") {
        let audio = run(
            input(&path, false)?.args([
                "-map",
                "0:a:0",
                "-vn",
                "-ac",
                "1",
                "-ar",
                "16000",
                "-af",
                "aresample=async=1:first_pts=0",
                "-f",
                "s16le",
                "pipe:1",
            ]),
            32000 * (MAX_SECONDS + 1),
            45,
        )?;
        peaks.resize(640, 0.0f32);
        for (i, pair) in audio.as_chunks::<2>().0.iter().enumerate() {
            let bin = (i as f64 * 640.0 / (16000.0 * duration)) as usize;
            if let Some(peak) = peaks.get_mut(bin) {
                *peak = peak.max(f32::from(i16::from_le_bytes(*pair).unsigned_abs()) / 32768.);
            }
        }
    }
    if original != stamp(&path)? {
        return Err(CHANGED);
    }
    Ok(Preview { source: Source { path, stamp: original, duration }, frames, peaks })
}

impl Source {
    pub fn trim(&self, start: f64, end: f64, dest: &Path) -> Result<()> {
        if !(0.0 <= start && start < end && end <= self.duration && end - start >= 0.05) {
            return Err("Choose a range of at least 0.05 s.");
        }
        if !local(dest) || extension(dest) != "mp4" || dest.exists() {
            return Err("Choose a new local .mp4 file. Existing files are never replaced.");
        }
        if stamp(&self.path)? != self.stamp {
            return Err(CHANGED);
        }
        let data = run(
            input(&self.path, false)?.args([
                "-ss",
                &start.to_string(),
                "-t",
                &(end - start).to_string(),
                "-map",
                "0:v:0",
                "-map",
                "0:a:0?",
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-vf",
                "pad=ceil(iw/2)*2:ceil(ih/2)*2",
                "-c:v",
                "libx264",
                "-threads",
                "2",
                "-preset",
                "veryfast",
                "-crf",
                "18",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-movflags",
                "frag_keyframe+empty_moov",
                "-f",
                "mp4",
                "pipe:1",
            ]),
            128 * 1024 * 1024,
            180,
        )?;
        if stamp(&self.path)? != self.stamp {
            return Err(CHANGED);
        }
        let mut file = File::create_new(dest).map_err(|_| "Cannot create copy. Choose a new filename.")?;
        if file.write_all(&data).and_then(|_| file.sync_all()).is_err() {
            drop(file);
            let _ = fs::remove_file(dest);
            return Err("Could not write the trimmed copy.");
        }
        Ok(())
    }
}
