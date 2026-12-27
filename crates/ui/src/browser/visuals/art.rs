// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The picture that belongs to a file of the browser, from this disk alone: the cover in the
//! file's own tags (ID3 in MP3, WAV and AIFF; a FLAC picture block), else a picture named as
//! covers are in its folder or a folder above it. Nothing is fetched and nothing is made up: a
//! file without one has none. The files are other people's, so every length read is bounded.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use egui::ColorImage;

/// The side of a thumbnail in pixels: a tile at twice the points.
pub(super) const SIDE: u32 = 160;
/// The largest encoded picture, or tag holding one, that is read.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// The most chunks or blocks of a file looked through for its tags.
const MAX_CHUNKS: usize = 256;
/// The most entries of a folder looked through for a picture.
const MAX_ENTRIES: usize = 4096;
/// What a folder's cover is called, best first; case, spaces and punctuation aside.
const NAMES: [&str; 9] = ["cover", "coverart", "folder", "front", "artwork", "albumart", "album", "packart", "art"];

fn be32(bytes: &[u8]) -> Option<usize> {
    let bytes: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    usize::try_from(u32::from_be_bytes(bytes)).ok()
}

/// ID3's sizes keep the top bit of each byte clear.
fn syncsafe(bytes: &[u8]) -> Option<usize> {
    bytes.get(..4)?.iter().try_fold(0usize, |size, byte| (byte & 0x80 == 0).then_some(size << 7 | usize::from(*byte)))
}

/// ID3's unsynchronisation undone: a zero after every 0xFF goes.
fn resynchronise(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut after = false;
    for byte in bytes {
        if !(after && *byte == 0) {
            out.push(*byte);
        }
        after = *byte == 0xFF;
    }
    out
}

/// The picture of an ID3v2 tag: the front cover, else its first.
pub(super) fn id3_picture(tag: &[u8]) -> Option<Vec<u8>> {
    if tag.get(..3)? != b"ID3" {
        return None;
    }
    let (version, flags) = (*tag.get(3)?, *tag.get(5)?);
    let size = syncsafe(tag.get(6..10)?)?;
    let end = size.checked_add(10)?.min(tag.len());
    let body = tag.get(10..end)?;
    let whole;
    let body = if flags & 0x80 != 0 && version < 4 {
        whole = resynchronise(body);
        whole.as_slice()
    } else {
        body
    };
    let mut at = 0usize;
    if flags & 0x40 != 0 && version >= 3 {
        at = if version == 3 { be32(body)?.checked_add(4)? } else { syncsafe(body)? };
    }
    let (id_length, header) = if version == 2 { (3, 6) } else { (4, 10) };
    let mut first = None;
    while let Some(head) = body.get(at..at.checked_add(header)?) {
        let id = head.get(..id_length)?;
        if id.first() == Some(&0) {
            break;
        }
        let length = match version {
            2 => be32(&[0, *head.get(3)?, *head.get(4)?, *head.get(5)?])?,
            3 => be32(head.get(4..8)?)?,
            _ => syncsafe(head.get(4..8)?)?,
        };
        let from = at.checked_add(header)?;
        at = from.checked_add(length)?;
        let Some(mut frame) = body.get(from..at) else { break };
        if id != b"APIC" && id != b"PIC" {
            continue;
        }
        let flags = if version == 2 { 0 } else { *head.get(9)? };
        let plain;
        if version == 4 {
            // Compressed or encrypted.
            if flags & 0x0C != 0 {
                continue;
            }
            if flags & 0x01 != 0 {
                frame = frame.get(4..)?;
            }
            if flags & 0x02 != 0 {
                plain = resynchronise(frame);
                frame = plain.as_slice();
            }
        } else if flags & 0xC0 != 0 {
            continue;
        }
        if let Some((kind, picture)) = attached(frame, version) {
            if kind == 3 {
                return Some(picture.to_vec());
            }
            first.get_or_insert_with(|| picture.to_vec());
        }
    }
    first
}

/// An attached picture frame's kind and bytes, after its encoding, format and description.
fn attached(frame: &[u8], version: u8) -> Option<(u8, &[u8])> {
    let (encoding, rest) = frame.split_first()?;
    let rest = if version == 2 {
        rest.get(3..)?
    } else {
        rest.get(rest.iter().position(|byte| *byte == 0)?.checked_add(1)?..)?
    };
    let (kind, rest) = rest.split_first()?;
    let picture = if matches!(encoding, 1 | 2) {
        let end = rest.as_chunks::<2>().0.iter().position(|pair| *pair == [0, 0])?;
        rest.get(end.checked_mul(2)?.checked_add(2)?..)?
    } else {
        rest.get(rest.iter().position(|byte| *byte == 0)?.checked_add(1)?..)?
    };
    Some((*kind, picture))
}

/// The bytes of a FLAC picture block, after its descriptions.
fn flac_picture(block: &[u8]) -> Option<Vec<u8>> {
    let mime = be32(block.get(4..)?)?;
    let at = mime.checked_add(8)?;
    let words = be32(block.get(at..)?)?;
    let at = at.checked_add(4)?.checked_add(words)?.checked_add(16)?;
    let length = be32(block.get(at..)?)?;
    let from = at.checked_add(4)?;
    block.get(from..from.checked_add(length)?).map(<[u8]>::to_vec)
}

fn read(file: &mut File, length: u64) -> Option<Vec<u8>> {
    if length > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The encoded picture in the tags of the audio file at `path`.
pub(super) fn embedded(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 12];
    file.read_exact(&mut head).ok()?;
    match head.get(..4)? {
        [b'I', b'D', b'3', _] => {
            let length = (syncsafe(head.get(6..10)?)? as u64).checked_add(10)?;
            file.seek(SeekFrom::Start(0)).ok()?;
            id3_picture(&read(&mut file, length)?)
        }
        b"fLaC" => {
            file.seek(SeekFrom::Start(4)).ok()?;
            for _ in 0..MAX_CHUNKS {
                let mut header = [0u8; 4];
                file.read_exact(&mut header).ok()?;
                let [kind, a, b, c] = header;
                let length = u64::from(u32::from_be_bytes([0, a, b, c]));
                if kind & 0x7F == 6 {
                    return flac_picture(&read(&mut file, length)?);
                }
                if kind & 0x80 != 0 {
                    return None;
                }
                file.seek_relative(i64::try_from(length).ok()?).ok()?;
            }
            None
        }
        form @ (b"RIFF" | b"FORM") => {
            let little = form == b"RIFF";
            for _ in 0..MAX_CHUNKS {
                let mut header = [0u8; 8];
                file.read_exact(&mut header).ok()?;
                let [a, b, c, d, size @ ..] = header;
                let length = if little { u32::from_le_bytes(size) } else { u32::from_be_bytes(size) };
                if [a, b, c, d].eq_ignore_ascii_case(b"ID3 ") {
                    return id3_picture(&read(&mut file, u64::from(length))?);
                }
                // Chunks start on even bytes.
                file.seek_relative(i64::from(length) + i64::from(length & 1)).ok()?;
            }
            None
        }
        _ => None,
    }
}

/// A picture's name as [`NAMES`] are written.
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The pictures in `folder`: the file name before its extension, in lower case, and the path.
pub(super) fn pictures(folder: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<(String, PathBuf)> = entries
        .take(MAX_ENTRIES)
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let extension = path.extension()?.to_str()?.to_ascii_lowercase();
            let picture = matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "webp") && path.is_file();
            let stem = path.file_stem()?.to_str()?.to_lowercase();
            picture.then_some((stem, path))
        })
        .collect();
    // Whatever order the system lists them in.
    found.sort();
    found
}

/// The picture for a file called `stem` among the `pictures` of its own folder: one of its own
/// name, else the folder's cover.
pub(super) fn beside<'a>(stem: &str, pictures: &'a [(String, PathBuf)]) -> Option<&'a Path> {
    let own = stem.to_lowercase();
    pictures.iter().find(|(name, _)| *name == own).map(|(_, path)| path.as_path()).or_else(|| cover(pictures))
}

/// The cover among a folder's `pictures`.
pub(super) fn cover(pictures: &[(String, PathBuf)]) -> Option<&Path> {
    pictures
        .iter()
        .filter_map(|(name, path)| Some((NAMES.iter().position(|known| *known == plain(name))?, path)))
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, path)| path.as_path())
}

/// Reads the picture file at `path`.
pub(super) fn picture_file(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    read(&mut file, length)
}

/// A PNG, JPEG or WebP picture's middle square, [`SIDE`] pixels a side or its own size when it
/// is smaller.
pub(super) fn thumbnail(bytes: &[u8]) -> Option<ColorImage> {
    let format = crate::kit::artwork_png::picture_format(bytes)?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let picture = crate::kit::artwork_png::decode_oriented(reader).ok()?;
    let side = picture.width().min(picture.height());
    if side == 0 {
        return None;
    }
    let square = picture.crop_imm((picture.width() - side) / 2, (picture.height() - side) / 2, side, side);
    let small = if side > SIDE { square.thumbnail_exact(SIDE, SIDE) } else { square }.into_rgba8();
    let size = [small.width() as usize, small.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, small.as_raw()))
}
