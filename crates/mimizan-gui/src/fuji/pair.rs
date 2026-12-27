//! A listing has every name already. Match those names once, then read
//! only the two headers of each unambiguous candidate, never a RAW buffer
//! or memory map (the card can disappear while the folder is being read).

use super::is_raf;
use mimizan_lab_xtrans::xtrans::FUJI;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

pub(super) fn is_dng(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dng"))
}

pub(crate) fn pair_names(dng: &Path, raf: &Path) -> bool {
    is_raf(raf) && is_dng(dng) && raf.parent() == dng.parent() && raf.file_stem() == dng.file_stem()
}

/// Indices (original, conversion) in one folder, before sorting.
pub(crate) fn pairs<'a>(paths: impl Iterator<Item = &'a Path>) -> Vec<(usize, usize)> {
    #[derive(Default)]
    struct Candidates<'a> {
        raf: Option<(usize, &'a Path)>,
        dng: Option<(usize, &'a Path)>,
        ambiguous: bool,
    }
    let mut stems = HashMap::new();
    for (i, path) in paths.enumerate() {
        let raf = is_raf(path);
        if !raf && !is_dng(path) {
            continue;
        }
        let Some(stem) = path.file_stem() else { continue };
        let group = stems.entry(stem).or_insert_with(Candidates::default);
        let slot = if raf { &mut group.raf } else { &mut group.dng };
        if slot.replace((i, path)).is_some() {
            group.ambiguous = true;
        }
    }
    stems
        .into_values()
        .filter(|group| !group.ambiguous)
        .filter_map(|group| {
            let ((i, raf), (j, dng)) = (group.raf?, group.dng?);
            super::stands_in(dng, raf).then_some((i, j))
        })
        .collect()
}

/// The camera model only if the RAF contains an actual X-Trans tile.
/// The big-endian directory at word 23 contains short tag/length pairs.
/// Skip the large calibration block, and never visit the pixel data.
pub(super) fn xtrans_model(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut header = [0; 108];
    file.read_exact(&mut header).ok()?;
    if &header[..16] != b"FUJIFILMCCD-RAW " {
        return None;
    }
    let word = |i| u64::from(u32::from_be_bytes(header[i..i + 4].try_into().unwrap()));
    let (dir, size, raw, bytes) = (word(92), word(96), word(100), word(104));
    if dir < 108 || word(84) + word(88) > dir || dir + size > raw || bytes == 0 || raw + bytes > len {
        return None;
    }
    file.seek(SeekFrom::Start(dir)).ok()?;
    let mut file = BufReader::with_capacity(1024, file);
    let mut buf = [0; 4];
    file.read_exact(&mut buf).ok()?;
    let count = u32::from_be_bytes(buf);
    if count > 128 {
        return None;
    }
    let mut remaining = size.checked_sub(4)?;
    let mut found = false;
    for _ in 0..count {
        file.read_exact(&mut buf).ok()?;
        let tag = u16::from_be_bytes([buf[0], buf[1]]);
        let n = u16::from_be_bytes([buf[2], buf[3]]);
        remaining = remaining.checked_sub(4 + u64::from(n))?;
        if tag == 0x0131 {
            if found || n != 36 {
                return None;
            }
            let mut tile = [0; 36];
            file.read_exact(&mut tile).ok()?;
            if !xtrans_tile(&tile) {
                return None;
            }
            found = true;
        } else {
            file.seek_relative(i64::from(n)).ok()?;
        }
    }
    let model = std::str::from_utf8(&header[28..60]).ok()?.trim_end_matches('\0').trim();
    (found && !model.is_empty()).then(|| model.to_owned())
}

// The phase varies with the sensor margin. A length of 36 alone is
// insufficient: a damaged pattern must not hide the camera file.
fn xtrans_tile(tile: &[u8; 36]) -> bool {
    (0..6).any(|y| {
        (0..6).any(|x| {
            tile.iter().enumerate().all(|(i, &c)| {
                b"RGB".get(usize::from(c)) == Some(&FUJI.as_bytes()[((i / 6 + y) % 6) * 6 + (i + x) % 6])
            })
        })
    })
}

#[cfg(test)]
pub(crate) fn test_raf() -> Vec<u8> {
    let mut header = vec![0; 108];
    header[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
    header[28..32].copy_from_slice(b"X-T3");
    for (slot, value) in header[92..].as_chunks_mut::<4>().0.iter_mut().zip([108u32, 44, 152, 16]) {
        slot.copy_from_slice(&value.to_be_bytes());
    }
    header.extend_from_slice(&1u32.to_be_bytes());
    header.extend_from_slice(&0x0131u16.to_be_bytes());
    header.extend_from_slice(&36u16.to_be_bytes());
    // Stored phase of an X-T3.
    header.extend(b"GRBGBRBGGRGGRGGBGGGBRGRBRGGBGGBGGRGG".iter().map(|c| match c {
        b'R' => 0,
        b'G' => 1,
        _ => 2,
    }));
    header.extend([0; 16]);
    header
}

#[cfg(test)]
pub(crate) fn test_dng() -> Vec<u8> {
    // A little-endian root directory, followed by its two strings.
    let mut data = b"II\x2a\0\x08\0\0\0\x04\0".to_vec();
    let software = super::file::SOFTWARE;
    for (tag, kind, n, word) in [
        (272u16, 2u16, 5u32, 62u32),
        (273, 4, 1, 68 + software.len() as u32),
        (305, 2, software.len() as u32 + 1, 67),
        (50706, 1, 4, 0x0401),
    ] {
        data.extend(tag.to_le_bytes());
        data.extend(kind.to_le_bytes());
        data.extend(n.to_le_bytes());
        data.extend(word.to_le_bytes());
    }
    data.extend([0; 4]);
    data.extend(b"X-T3\0");
    data.extend(software.as_bytes());
    data.extend([0, 127]);
    data
}
