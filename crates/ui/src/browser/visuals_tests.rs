// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let folder = std::env::temp_dir().join(format!("suhina-visuals-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A one-color PNG, twice as wide as it is high.
fn png(color: [u8; 4]) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let picture = image::RgbaImage::from_pixel(8, 4, image::Rgba(color));
    picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// A second of silence, then a second at half scale.
fn wav(path: &Path) {
    let spec =
        hound::WavSpec { channels: 1, sample_rate: 8000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..16_000 {
        writer.write_sample(if i < 8000 { 0i16 } else { [16_384, -16_384][i % 2] }).unwrap();
    }
    writer.finalize().unwrap();
}

fn syncsafe(size: usize) -> [u8; 4] {
    [21, 14, 7, 0].map(|shift| ((size >> shift) & 0x7F) as u8)
}

fn frame(version: u8, kind: u8, picture: &[u8]) -> Vec<u8> {
    let mut body = b"\0image/png\0".to_vec();
    body.push(kind);
    body.extend(b"words\0");
    body.extend(picture);
    let mut frame = b"APIC".to_vec();
    frame.extend(if version == 4 { syncsafe(body.len()) } else { (body.len() as u32).to_be_bytes() });
    frame.extend([0, 0]);
    frame.extend(body);
    frame
}

fn id3(version: u8, frames: &[Vec<u8>]) -> Vec<u8> {
    let body = frames.concat();
    let mut tag = vec![b'I', b'D', b'3', version, 0, 0];
    tag.extend(syncsafe(body.len()));
    tag.extend(body);
    tag
}

/// Asks for both of `path`'s visuals as a frame would.
fn look(visuals: &mut Visuals, ctx: &egui::Context, path: &Path, root: &Path) {
    let _ = visuals.art(path);
    let _ = visuals.wave(path);
    visuals.exchange(ctx, || vec![root.to_path_buf()]);
}

#[test]
fn a_tags_front_cover_is_found_in_each_version_and_a_cut_tag_has_none() {
    let (back, front) = (png([1, 2, 3, 255]), png([9, 9, 9, 255]));
    for version in [3, 4] {
        let tag = id3(version, &[frame(version, 4, &back), frame(version, 3, &front)]);
        assert_eq!(art::id3_picture(&tag).as_deref(), Some(front.as_slice()), "ID3v2.{version}");
        let one = id3(version, &[frame(version, 4, &back)]);
        assert_eq!(art::id3_picture(&one).as_deref(), Some(back.as_slice()), "the only picture there is");
        // Nothing a cut or scrambled file says makes it panic.
        for end in 0..tag.len() {
            let _ = art::id3_picture(&tag[..end]);
            let mut scrambled = tag.clone();
            scrambled[end] = 0xFF;
            let _ = art::id3_picture(&scrambled);
        }
    }
    let utf16 = {
        let mut body = b"\x01image/png\0\x03\xFF\xFEa\0\0\0".to_vec();
        body.extend(&front);
        let mut frame = b"APIC".to_vec();
        frame.extend((body.len() as u32).to_be_bytes());
        frame.extend([0, 0]);
        frame.extend(body);
        id3(3, &[frame])
    };
    assert_eq!(art::id3_picture(&utf16).as_deref(), Some(front.as_slice()), "after a UTF-16 description");
}

#[test]
fn covers_are_read_from_mp3_wav_and_flac_files() {
    let folder = temp("tags");
    let picture = png([200, 10, 10, 255]);
    let tag = id3(3, &[frame(3, 3, &picture)]);
    let mp3 = folder.join("a.mp3");
    std::fs::write(&mp3, [tag.as_slice(), &[0; 64]].concat()).unwrap();
    let tagged = folder.join("b.wav");
    let mut riff = b"RIFF\0\0\0\0WAVEodd \x03\0\0\0abc\0id3 ".to_vec();
    riff.extend((tag.len() as u32).to_le_bytes());
    riff.extend(&tag);
    std::fs::write(&tagged, riff).unwrap();
    let flac = folder.join("c.flac");
    let mut block = 3u32.to_be_bytes().to_vec();
    block.extend(9u32.to_be_bytes());
    block.extend(b"image/png");
    block.extend(0u32.to_be_bytes());
    block.extend([0; 16]);
    block.extend((picture.len() as u32).to_be_bytes());
    block.extend(&picture);
    let mut file = b"fLaC\0\0\0\x22".to_vec();
    file.extend([0; 34]);
    file.push(0x86);
    file.extend(&(block.len() as u32).to_be_bytes()[1..]);
    file.extend(block);
    std::fs::write(&flac, &file).unwrap();
    for path in [&mp3, &tagged, &flac] {
        assert_eq!(art::embedded(path).as_deref(), Some(picture.as_slice()), "{}", path.display());
    }
    std::fs::write(&flac, &file[..60]).unwrap();
    assert_eq!(art::embedded(&flac), None, "cut inside its picture");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_thumbnail_is_the_middle_square_and_junk_is_none() {
    let small = art::thumbnail(&png([5, 6, 7, 255])).unwrap();
    assert_eq!((small.resolution(), small.pixels()[0]), ([4, 4], egui::Color32::from_rgb(5, 6, 7)));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(900, 700).write_to(&mut bytes, image::ImageFormat::Jpeg).unwrap();
    assert_eq!(art::thumbnail(&bytes.into_inner()).unwrap().resolution(), [art::SIDE as usize; 2]);
    assert!(art::thumbnail(b"not a picture").is_none());
    assert!(art::thumbnail(&png([0; 4])[..20]).is_none());
}

#[test]
fn a_files_own_picture_comes_before_the_folders_cover_and_other_pictures_are_not_covers() {
    let named = |names: &[&str]| -> Vec<(String, PathBuf)> {
        names.iter().map(|name| (name.to_string(), PathBuf::from(name))).collect()
    };
    let pictures = named(&["art", "cover", "kick", "waveform screenshot"]);
    assert_eq!(art::beside("Kick", &pictures), Some(Path::new("kick")));
    assert_eq!(art::beside("Snare", &pictures), Some(Path::new("cover")));
    assert_eq!(art::beside("Snare", &named(&["Album Art"])), Some(Path::new("Album Art")));
    assert_eq!(art::beside("Snare", &named(&["screenshot"])), None, "not made out to be its cover");
}

#[test]
fn a_file_gets_its_shape_and_the_cover_above_it_and_shares_the_texture() {
    let outside = temp("cover");
    let root = outside.join("pack");
    std::fs::create_dir_all(root.join("drums")).unwrap();
    // One in the pack, and one above it that is none of the library's.
    std::fs::write(outside.join("cover.png"), png([0, 0, 255, 255])).unwrap();
    let (kick, snare) = (root.join("drums/kick.wav"), root.join("drums/snare.wav"));
    wav(&kick);
    wav(&snare);
    let ctx = egui::Context::default();
    let mut visuals = Visuals::default();
    look(&mut visuals, &ctx, &kick, &root);
    assert!(visuals.wave(&kick).is_none(), "read by the worker, not by the window");
    visuals.settle();
    look(&mut visuals, &ctx, &kick, &root);
    let shape = visuals.wave(&kick).expect("read").expect("it has audio");
    assert_eq!(shape.len(), COLUMNS);
    assert_eq!((shape[0], shape[COLUMNS / 2 - 1]), ((0.0, 0.0), (0.0, 0.0)), "silent at first");
    assert!(shape[COLUMNS - 1].0 < -0.45 && shape[COLUMNS - 1].1 > 0.45, "{:?}", shape[COLUMNS - 1]);
    assert!(matches!(visuals.art(&kick), Some(None)), "a picture outside the library folder is not its cover");

    // A cover arrives. It shows once the browser reads the folders again.
    std::fs::write(root.join("Cover.png"), png([255, 0, 0, 255])).unwrap();
    visuals.recheck();
    for path in [&kick, &snare] {
        look(&mut visuals, &ctx, path, &root);
        assert!(visuals.wave(&kick).is_some(), "what was known shows meanwhile");
        visuals.settle();
        look(&mut visuals, &ctx, path, &root);
    }
    let (a, b) = (visuals.art(&kick).flatten().unwrap(), visuals.art(&snare).flatten().unwrap());
    assert!(Arc::ptr_eq(&a, &b), "one cover, one texture");
    let again = visuals.wave(&kick).unwrap().unwrap();
    assert!(Arc::ptr_eq(&shape, &again), "an unchanged file is not decoded again");
    let _ = std::fs::remove_dir_all(outside);
}

#[test]
fn a_file_that_does_not_read_says_so_and_is_not_asked_for_again() {
    let folder = temp("junk");
    let junk = folder.join("junk.wav");
    std::fs::write(&junk, b"RIFFnot audio at all").unwrap();
    let ctx = egui::Context::default();
    let mut visuals = Visuals::default();
    for path in [junk.clone(), folder.join("gone.wav")] {
        look(&mut visuals, &ctx, &path, &folder);
        visuals.settle();
        look(&mut visuals, &ctx, &path, &folder);
        assert_eq!(visuals.wave(&path).map(|wave| wave.err()), Some(Some("Cannot be read")));
        assert!(matches!(visuals.art(&path), Some(None)));
        visuals.exchange(&ctx, || panic!("nothing is wanted, so nothing is looked up"));
    }
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn only_so_many_files_are_kept_but_never_fewer_than_show() {
    let ctx = egui::Context::default();
    let mut visuals = Visuals::default();
    let entry = |shown| Entry {
        art: Some(Known { value: None, key: 0, epoch: 0 }),
        wave: Some(Known { value: Err("No audio"), key: 0, epoch: 0 }),
        shown,
    };
    for i in 0..KEPT + 50 {
        visuals.entries.insert(PathBuf::from(format!("old {i}")), entry(i as u64));
    }
    visuals.frame = 10_000;
    // The worker is there only once something unknown is asked for.
    // Mark the visible row before the first eviction, not after it has already gone.
    let _ = visuals.wave(Path::new("old 0"));
    let _ = visuals.wave(Path::new("nowhere"));
    visuals.exchange(&ctx, Vec::new);
    visuals.settle();
    let _ = visuals.wave(Path::new("old 0"));
    visuals.exchange(&ctx, Vec::new);
    assert!(visuals.entries.len() <= KEPT, "{}", visuals.entries.len());
    assert!(visuals.entries.contains_key(Path::new("old 0")), "it shows");
    assert!(!visuals.entries.contains_key(Path::new("old 1")), "shown longest ago");

    for i in 0..KEPT + 50 {
        let path = PathBuf::from(format!("new {i}"));
        visuals.entries.insert(path.clone(), entry(0));
        let _ = visuals.wave(&path);
    }
    visuals.exchange(&ctx, Vec::new);
    assert_eq!(visuals.entries.len(), KEPT + 50, "a window that shows more keeps them all");
}

#[test]
fn a_frames_wants_replace_the_ones_before() {
    let folder = temp("queue");
    let ctx = egui::Context::default();
    let mut visuals = Visuals::default();
    // A worker of the test's own, which has not come to work yet.
    let desk = Arc::new(Desk::default());
    visuals.desk = Some(Arc::clone(&desk));
    look(&mut visuals, &ctx, &folder.join("a.wav"), &folder);
    look(&mut visuals, &ctx, &folder.join("b.wav"), &folder);
    let wanted: Vec<_> = desk.lock().wanted.iter().map(|job| (job.path.clone(), job.want)).collect();
    let b = folder.join("b.wav");
    assert_eq!(wanted, [(b.clone(), Want::Art), (b, Want::Wave)], "what scrolled past is not read");
    drop(visuals);
    assert!(desk.lock().closed, "the worker goes with the browser");
    let _ = std::fs::remove_dir_all(folder);
}
