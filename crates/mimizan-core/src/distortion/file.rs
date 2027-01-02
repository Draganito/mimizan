//! Distortion coefficients written into the RAW: DNG opcodes, Sony, Nikon Z,
//! Fujifilm, Olympus, Panasonic.
//!
//! The coefficients sit in TIFF directories and maker notes. Opening a
//! picture reads those ranges from the file; the sensor data stays on disk.

use super::{centred, Model, Profile, Source};
use crate::decode::RawFrame;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[cfg(test)]
pub fn from_file(path: &Path, frame: &RawFrame) -> Option<Profile> {
    from_file_on(path, frame, frame.width, frame.height)
}

pub fn from_file_on(path: &Path, frame: &RawFrame, w: usize, h: usize) -> Option<Profile> {
    let blob = Blob::open(path)?;
    let lens = frame.exposure.lens.clone();
    let focal = frame.exposure.focal_mm;
    dng_opcode(&blob, lens.clone(), focal, w, h)
        .or_else(|| nikon_z(&blob, lens.clone(), focal, w, h))
        .or_else(|| sony(&blob, lens.clone(), focal, w, h))
        .or_else(|| fuji(&blob, lens.clone(), focal, w, h))
        .or_else(|| olympus(&blob, lens.clone(), focal, w, h))
        .or_else(|| panasonic(&blob, lens, focal, w, h))
}

fn dng_opcode(blob: &Blob, lens: Option<String>, focal: Option<f64>, w: usize, h: usize) -> Option<Profile> {
    let tiff = Tiff::open(blob)?;
    // OpcodeList3 is applied after demosaic; WarpRectilinear lives there,
    // and some writers put it in OpcodeList2.
    for tag in [0xC74E_u16, 0xC741, 0xC740] {
        if let Some(data) = tiff.find_bytes(tag) {
            if let Some(model) = parse_opcodes(&data) {
                return Some(centred(Source::File, lens, focal, w, h, model));
            }
        }
    }
    None
}

fn parse_opcodes(data: &[u8]) -> Option<Model> {
    if data.len() < 4 {
        return None;
    }
    let n = u32::from_be_bytes(data[0..4].try_into().ok()?);
    let mut at = 4usize;
    for _ in 0..n {
        if at + 16 > data.len() {
            return None;
        }
        let id = u32::from_be_bytes(data[at..at + 4].try_into().ok()?);
        let size = u32::from_be_bytes(data[at + 12..at + 16].try_into().ok()?) as usize;
        at += 16;
        if at + size > data.len() {
            return None;
        }
        let body = &data[at..at + size];
        at += size;
        if id == 1 {
            return parse_warp_rectilinear(body);
        }
        if id == 14 {
            return parse_warp_rectilinear2(body);
        }
    }
    None
}

fn parse_warp_rectilinear(body: &[u8]) -> Option<Model> {
    if body.len() < 4 + 8 * 8 {
        return None;
    }
    let planes = u32::from_be_bytes(body[0..4].try_into().ok()?);
    if planes == 0 {
        return None;
    }
    // Distortion is the green set when there is one per plane, else the
    // single set. Plane order is the file's; green is the second of three.
    let set = if planes >= 3 { 1 } else { 0 };
    let off = 4 + set * 48;
    if off + 48 > body.len() {
        return None;
    }
    let f = |i: usize| f64::from_be_bytes(body[off + i * 8..off + i * 8 + 8].try_into().unwrap());
    let kr = [f(0), f(1), f(2), f(3)];
    let kt = [f(4), f(5)];
    if kr.iter().chain(kt.iter()).any(|v| !v.is_finite()) {
        return None;
    }
    if (kr[0] - 1.0).abs() < 1e-12 && kr[1] == 0.0 && kr[2] == 0.0 && kr[3] == 0.0 && kt == [0.0, 0.0] {
        return None;
    }
    Some(Model::Warp { kr, kt })
}

fn parse_warp_rectilinear2(body: &[u8]) -> Option<Model> {
    // N, then 19 doubles a set, then cx, cy, reciprocal. Use kr0..kr3 of
    // the green set; higher terms fold into a Warp of degree 6 by sampling
    // would be more exact, but degree 6 is what the rest of the pipeline
    // uses. Take the first four radial coefficients.
    if body.len() < 4 {
        return None;
    }
    let planes = u32::from_be_bytes(body[0..4].try_into().ok()?);
    if planes == 0 {
        return None;
    }
    let set = if planes >= 3 { 1 } else { 0 };
    let off = 4 + set * 19 * 8;
    if off + 4 * 8 > body.len() {
        return None;
    }
    let f = |i: usize| f64::from_be_bytes(body[off + i * 8..off + i * 8 + 8].try_into().unwrap());
    Some(Model::Warp { kr: [f(0), f(1), f(2), f(3)], kt: [0.0, 0.0] })
}

fn nikon_z(blob: &Blob, lens: Option<String>, focal: Option<f64>, w: usize, h: usize) -> Option<Profile> {
    if let Some(tiff) = Tiff::open(blob) {
        // A NEF is a TIFF: DistortionInfo is in the walk (tag 0xC7D5) or
        // the file has none. The scan is for a container the walk cannot open.
        return nikon_from_tiff(&tiff, lens, focal, w, h);
    }
    let info = find_nikon_nefinfo(blob)?;
    let tiff = Tiff::open_at(blob, info)?;
    nikon_from_tiff(&tiff, lens, focal, w, h)
}

fn nikon_from_tiff(
    tiff: &Tiff<'_>,
    lens: Option<String>,
    focal: Option<f64>,
    w: usize,
    h: usize,
) -> Option<Profile> {
    let dist = tiff.find_distortion_0100()?;
    if dist.len() < 72 {
        return None;
    }
    let le = tiff.distortion_le().unwrap_or(tiff.le);
    let k = |off: usize| rational_s(&dist, off, le);
    let k1 = k(20)?;
    let k2 = k(28)?;
    let k3 = k(36)?;
    let q = k(64).unwrap_or(0.0);
    if [k1, k2, k3, q].iter().any(|v| !v.is_finite()) {
        return None;
    }
    if k1.abs() < 1e-12 && k2.abs() < 1e-12 && k3.abs() < 1e-12 {
        return None;
    }
    let mut p = centred(Source::File, lens, focal, w, h, Model::NikonZ { k1, k2, k3, q });
    if let Some(c) = tiff.find_centre_0100() {
        if c.len() >= 20 && &c[0..4] == b"0100" {
            if let (Some(dx), Some(dy)) = (rational_s(&c, 4, le), rational_s(&c, 12, le)) {
                p.cx += dx;
                p.cy += dy;
            }
        }
    }
    Some(p)
}

fn find_nikon_nefinfo(blob: &Blob) -> Option<usize> {
    // Several "Nikon\0" blocks exist. Maker notes also carry tag 0x0005.
    // NikonNEFInfo is the TIFF whose DistortionInfo starts with "0100".
    // The walk follows tag 0xC7D5; this scan is the fallback.
    let mut at = 0;
    while let Some(i) = find_from(blob, at, b"Nikon\0") {
        let tiff = i + 10;
        if tiff + 8 <= blob.len() && (blob.starts_with(tiff, b"II*\0") || blob.starts_with(tiff, b"MM\0*")) {
            if let Some(t) = Tiff::open_at(blob, tiff) {
                if t.bytes_here(0x0005).is_some_and(|d| d.len() >= 72 && d.starts_with(b"0100")) {
                    return Some(tiff);
                }
            }
        }
        at = i + 1;
    }
    None
}

fn sony(blob: &Blob, lens: Option<String>, focal: Option<f64>, w: usize, h: usize) -> Option<Profile> {
    let tiff = Tiff::open(blob)?;
    let vals = tiff.find_i16s(0x7037).or_else(|| tiff.find_i16s(0x9402))?;
    knots_sony(&vals, lens, focal, w, h)
}

fn knots_sony(vals: &[i16], lens: Option<String>, focal: Option<f64>, w: usize, h: usize) -> Option<Profile> {
    if vals.len() < 3 {
        return None;
    }
    let n = vals[0] as usize;
    if !(2..=16).contains(&n) || vals.len() < 1 + n {
        return None;
    }
    let knots_i = &vals[1..1 + n];
    if knots_i.iter().all(|&v| v == 0) {
        return None;
    }
    let mut knots = Vec::with_capacity(n + 1);
    knots.push((0.0, 1.0));
    for (i, &c) in knots_i.iter().enumerate() {
        // darktable places knot i at (i+0.5)/(n-1); the first stored knot
        // is not at the centre. Scale = 1 + c / 2^14.
        let r = (i as f64 + 0.5) / (n as f64 - 1.0);
        let s = 1.0 + f64::from(c) / 16384.0;
        knots.push((r.min(1.2), s));
    }
    Some(centred(Source::File, lens, focal, w, h, Model::Spline { knots }))
}

fn fuji(blob: &Blob, lens: Option<String>, focal: Option<f64>, w: usize, h: usize) -> Option<Profile> {
    let tiff = Tiff::open_fuji(blob)?;
    // FujiIFD GeometricDistortionParams, tag 0xf00b, signed rationals.
    let vals = tiff.find_f32s(0xF00B)?;
    fuji_knots(&vals, lens, focal, w, h)
}

fn fuji_knots(vals: &[f32], lens: Option<String>, focal: Option<f64>, w: usize, h: usize) -> Option<Profile> {
    // Leading scale, then N knots, then N distortion percents.
    // 17 values: 8 knots. 19: 9. 23: 11. 35 and 43 appear on some bodies.
    let (nc, knot0, dist0) = match vals.len() {
        n if n >= 43 => (21usize, 1usize, 22usize),
        n if n >= 35 => (17usize, 1usize, 18usize),
        n if n >= 23 => (11usize, 1usize, 12usize),
        n if n >= 19 => (9usize, 1usize, 10usize),
        n if n >= 17 => (8usize, 1usize, 9usize),
        _ => return None,
    };
    if vals[dist0..dist0 + nc].iter().all(|v| v.abs() < 1e-6) {
        return None;
    }
    // Source-radius spline → destination-radius spline, as darktable does
    // after the 2023 correction: distortion percent is of the source.
    let mut src = Vec::new();
    if vals[knot0] > 0.0 {
        src.push((0.0, 1.0));
    }
    for i in 0..nc {
        let r = f64::from(vals[knot0 + i]);
        let s = 1.0 + f64::from(vals[dist0 + i]) / 100.0;
        if s.abs() < 1e-6 {
            return None;
        }
        src.push((r, s));
    }
    let mut knots = Vec::new();
    for i in 0..32 {
        let rd = i as f64 / 31.0;
        // Find source radius whose corrected radius is rd: r_src * scale(r_src) wait.
        // Metadata: source radius r maps with factor m, so the camera's
        // correction takes source to source/m? Darktable stores m = dist/100+1
        // on the source spline, then converts to dest. Sampling dest→source:
        // r_src = r_dst * m, with m interpolated on the source spline at r_src.
        // Invert: for dest radius rd, find rs with rs * ?
        // If correction multiplies source radius by m to get dest? The RFC
        // said: metadata related to source; Rout = Rin / m, so Rin = Rout * m
        // with m at source radius. Iterate.
        let mut rs = rd;
        for _ in 0..8 {
            let m = spline_m(&src, rs);
            rs = rd * m;
        }
        let m = if rd < 1e-12 { 1.0 } else { rs / rd };
        knots.push((rd, m));
    }
    Some(centred(Source::File, lens, focal, w, h, Model::Spline { knots }))
}

fn spline_m(src: &[(f64, f64)], r: f64) -> f64 {
    super::spline_at(src, r)
}

fn olympus(blob: &Blob, lens: Option<String>, focal: Option<f64>, w: usize, h: usize) -> Option<Profile> {
    let tiff = Tiff::open_olympus(blob)?;
    let vals = tiff.find_f32s(0x1510).or_else(|| tiff.find_f32s(0x150A))?;
    if vals.len() < 4 {
        return None;
    }
    let (e2, e4, e6, e0) = (f64::from(vals[0]), f64::from(vals[1]), f64::from(vals[2]), f64::from(vals[3]));
    if ![e0, e2, e4, e6].iter().all(|v| v.is_finite()) || e0.abs() < 1e-9 {
        return None;
    }
    if e2.abs() < 1e-12 && e4.abs() < 1e-12 && e6.abs() < 1e-12 && (e0 - 1.0).abs() < 1e-9 {
        return None;
    }
    // r_in = e0 · r_out · (1 + e2 (e0 r_out)² + …), r normalised to the corner.
    let kr = [e0, e2 * e0.powi(3), e4 * e0.powi(5), e6 * e0.powi(7)];
    Some(centred(Source::File, lens, focal, w, h, Model::Warp { kr, kt: [0.0, 0.0] }))
}

fn panasonic(blob: &Blob, lens: Option<String>, focal: Option<f64>, w: usize, h: usize) -> Option<Profile> {
    let tiff = Tiff::open(blob)?;
    let vals = tiff.find_i16s(0x0119).or_else(|| tiff.find_undef_i16s(0x0119))?;
    if vals.len() < 16 {
        return None;
    }
    if vals[7] == 0 {
        return None;
    }
    let scale = 1.0 / (1.0 + f64::from(vals[5]) / 32768.0);
    let a = f64::from(vals[8]) / 32768.0;
    let b = f64::from(vals[4]) / 32768.0;
    let c = f64::from(vals[11]) / 32768.0;
    if [scale, a, b, c].iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some(centred(Source::File, lens, focal, w, h, Model::Panasonic { scale, a, b, c }))
}

fn find_from(blob: &Blob, from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || from >= blob.len() {
        return None;
    }
    let mut at = from;
    let overlap = needle.len().saturating_sub(1);
    while at + needle.len() <= blob.len() {
        let end = (at + Blob::PAGE).min(blob.len());
        let chunk = blob.read(at, end - at)?;
        if let Some(i) = chunk.windows(needle.len()).position(|w| w == needle) {
            return Some(at + i);
        }
        if end == blob.len() {
            break;
        }
        at = end.saturating_sub(overlap);
    }
    None
}

fn find_tiff(blob: &Blob, from: usize, limit: usize) -> Option<usize> {
    let limit = limit.min(blob.len());
    let mut at = from;
    while at + 4 <= limit {
        let end = (at + Blob::PAGE).min(limit);
        let Some(chunk) = blob.read(at, end - at) else { break };
        for i in 0..chunk.len().saturating_sub(3) {
            let m = &chunk[i..i + 4];
            if m == b"II*\0" || m == b"MM\0*" {
                return Some(at + i);
            }
        }
        if end == limit {
            break;
        }
        at = end.saturating_sub(3);
    }
    None
}

fn rational_s(data: &[u8], off: usize, le: bool) -> Option<f64> {
    if off + 8 > data.len() {
        return None;
    }
    let n = i32_at(data, off, le)?;
    let d = i32_at(data, off + 4, le)?;
    (d != 0).then_some(f64::from(n) / f64::from(d))
}

fn i32_at(data: &[u8], off: usize, le: bool) -> Option<i32> {
    let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(if le { i32::from_le_bytes(b) } else { i32::from_be_bytes(b) })
}

/// Bytes of a RAW, read in pages so the sensor data stays on disk.
struct Blob {
    len: usize,
    file: Mutex<File>,
    pages: Mutex<HashMap<usize, Arc<[u8]>>>,
}

impl Blob {
    const PAGE: usize = 64 * 1024;

    fn open(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let len = file.metadata().ok()?.len() as usize;
        Some(Self { len, file: Mutex::new(file), pages: Mutex::new(HashMap::new()) })
    }

    fn len(&self) -> usize {
        self.len
    }

    fn starts_with(&self, off: usize, needle: &[u8]) -> bool {
        self.read(off, needle.len()).is_some_and(|b| b == needle)
    }

    fn read(&self, off: usize, n: usize) -> Option<Vec<u8>> {
        if n == 0 {
            return Some(Vec::new());
        }
        if off.checked_add(n)? > self.len {
            return None;
        }
        let mut out = vec![0u8; n];
        let mut done = 0;
        while done < n {
            let at = off + done;
            let page = at / Self::PAGE;
            let chunk = self.page(page)?;
            let inner = at - page * Self::PAGE;
            let take = (chunk.len() - inner).min(n - done);
            out[done..done + take].copy_from_slice(&chunk[inner..inner + take]);
            done += take;
        }
        Some(out)
    }

    fn page(&self, page: usize) -> Option<Arc<[u8]>> {
        if let Ok(cache) = self.pages.lock() {
            if let Some(p) = cache.get(&page) {
                return Some(p.clone());
            }
        }
        let start = page * Self::PAGE;
        if start >= self.len {
            return None;
        }
        let n = (self.len - start).min(Self::PAGE);
        let mut buf = vec![0u8; n];
        {
            let mut file = self.file.lock().ok()?;
            file.seek(SeekFrom::Start(start as u64)).ok()?;
            file.read_exact(&mut buf).ok()?;
        }
        let chunk: Arc<[u8]> = buf.into();
        if let Ok(mut cache) = self.pages.lock() {
            cache.insert(page, chunk.clone());
        }
        Some(chunk)
    }
}

/// A TIFF walker that follows IFDs, Exif, SubIFDs and maker notes.
#[derive(Clone, Copy)]
struct IfdLoc {
    at: usize,
    base: usize,
    le: bool,
}

struct Tiff<'a> {
    blob: &'a Blob,
    le: bool,
    /// Nested TIFFs (Nikon maker notes, NEFInfo) count offsets from here.
    base: usize,
    ifds: Vec<IfdLoc>,
}

impl<'a> Tiff<'a> {
    fn open(blob: &'a Blob) -> Option<Self> {
        Self::open_at(blob, 0)
    }

    fn open_at(blob: &'a Blob, start: usize) -> Option<Self> {
        if start + 8 > blob.len() {
            return None;
        }
        let mag = blob.read(start, 4)?;
        let le = match mag.as_slice() {
            b"II*\0" | b"II+\0" | b"IIU\0" | b"IIRO" | b"IIRS" => true,
            b"MM\0*" | b"MM\0+" | b"MM\0U" | b"MMOR" => false,
            _ => return None,
        };
        let first = u32_at(blob, start + 4, le)? as usize;
        let mut t = Tiff { blob, le, base: start, ifds: Vec::new() };
        t.walk(start, start + first, 0);
        Some(t)
    }

    fn open_fuji(blob: &'a Blob) -> Option<Self> {
        if blob.starts_with(0, b"FUJIFILM") {
            // RAF: CFA data begins at the offset in the header; that TIFF's
            // tag 0xf000 points at the FujiIFD. Scan the header and the
            // start of the CFA, not the sensor bytes.
            let cfa = be_u32(blob, 0x64).unwrap_or(0) as usize;
            let hdr = be_u32(blob, 0x5C).unwrap_or(0) as usize;
            let hdr_len = be_u32(blob, 0x60).unwrap_or(0) as usize;
            let limit =
                cfa.saturating_add(hdr_len.max(64 * 1024)).max(hdr.saturating_add(hdr_len)).min(blob.len());
            if cfa > 0 {
                if let Some(mut t) = Tiff::open_at(blob, cfa) {
                    t.follow_fuji_ifd();
                    if t.find_entry(0xF00B).is_some() {
                        return Some(t);
                    }
                }
            }
            let mut at = 0;
            while let Some(i) = find_tiff(blob, at, limit) {
                if let Some(mut t) = Tiff::open_at(blob, i) {
                    t.follow_fuji_ifd();
                    if t.find_entry(0xF00B).is_some() {
                        return Some(t);
                    }
                }
                at = i + 1;
            }
        }
        let mut t = Tiff::open(blob)?;
        t.follow_fuji_ifd();
        Some(t)
    }

    fn follow_fuji_ifd(&mut self) {
        let Some((kind, count, off, le)) = self.find_entry(0xF000) else { return };
        let ptr = if type_size(kind).unwrap_or(0) * count <= 4 {
            u32_at(self.blob, off, le).unwrap_or(0) as usize
        } else {
            off
        };
        if ptr == 0 {
            return;
        }
        let dest = self.base + ptr;
        if dest + 2 > self.blob.len() {
            return;
        }
        let saved = (self.le, self.base);
        self.le = true;
        self.walk(self.base, dest, 1);
        self.le = saved.0;
        self.base = saved.1;
    }

    fn open_olympus(blob: &'a Blob) -> Option<Self> {
        if blob.starts_with(0, b"IIRO") || blob.starts_with(0, b"IIRS") || blob.starts_with(0, b"MMOR") {
            let le = blob.read(0, 1).is_some_and(|b| b[0] == b'I');
            let first = u32_at(blob, 4, le)? as usize;
            let mut t = Tiff { blob, le, base: 0, ifds: Vec::new() };
            t.walk(0, first, 0);
            return Some(t);
        }
        Tiff::open(blob)
    }

    fn walk(&mut self, _base: usize, mut ifd: usize, depth: usize) {
        if depth > 8 {
            return;
        }
        for _ in 0..16 {
            if ifd == 0 || self.ifds.iter().any(|l| l.at == ifd) {
                break;
            }
            self.ifds.push(IfdLoc { at: ifd, base: self.base, le: self.le });
            let Some(n) = u16_at(self.blob, ifd, self.le) else { break };
            let entries = ifd + 2;
            for i in 0..n as usize {
                let e = entries + i * 12;
                let Some(tag) = u16_at(self.blob, e, self.le) else { continue };
                let Some(kind) = u16_at(self.blob, e + 2, self.le) else { continue };
                let Some(count) = u32_at(self.blob, e + 4, self.le) else { continue };
                let value_off = value_offset(self.blob, e, kind, count, self.le, self.base);
                match tag {
                    0x8769 | 0x8825 | 0xA005 | 0xF000 => {
                        if let Some(off) = u32_at(self.blob, e + 8, self.le) {
                            self.walk(self.base, self.base + off as usize, depth + 1);
                        }
                    }
                    0x014A => {
                        // SubIFDs
                        for k in 0..count as usize {
                            if let Some(off) = self.u32_in_array(e, kind, count, k) {
                                self.walk(self.base, self.base + off as usize, depth + 1);
                            }
                        }
                    }
                    0x927C | 0xC7D5 => {
                        if let Some(off) = value_off {
                            self.maker(off, count as usize, depth + 1);
                        }
                    }
                    _ => {}
                }
            }
            let next_at = entries + n as usize * 12;
            ifd = u32_at(self.blob, next_at, self.le).unwrap_or(0) as usize;
            if ifd != 0 {
                ifd += self.base;
            }
        }
    }

    fn maker(&mut self, off: usize, len: usize, depth: usize) {
        if off + 8 > self.blob.len() {
            return;
        }
        let n = self.blob.len().min(off + len.max(8)) - off;
        let Some(slice) = self.blob.read(off, n) else { return };
        if slice.starts_with(b"Nikon\0") {
            let inner = off + 10;
            if inner + 8 <= self.blob.len() {
                let le = self.blob.read(inner, 1).is_some_and(|b| b[0] == b'I');
                if let Some(first) = u32_at(self.blob, inner + 4, le) {
                    let saved = (self.le, self.base);
                    self.le = le;
                    self.base = inner;
                    self.walk(inner, inner + first as usize, depth);
                    self.le = saved.0;
                    self.base = saved.1;
                }
            }
            return;
        }
        if slice.starts_with(b"FUJIFILM") {
            if slice.len() >= 12 {
                let ifd_rel = u32_at(self.blob, off + 8, true).unwrap_or(12) as usize;
                let saved = (self.le, self.base);
                self.le = true;
                self.base = off;
                self.walk(off, off + ifd_rel, depth);
                self.le = saved.0;
                self.base = saved.1;
            }
            return;
        }
        // Maker notes that are themselves an IFD, with or without a header.
        if slice.starts_with(b"II*\0") || slice.starts_with(b"MM\0*") {
            let le = slice[0] == b'I';
            if let Some(first) = u32_at(self.blob, off + 4, le) {
                let saved = (self.le, self.base);
                self.le = le;
                self.base = off;
                self.walk(off, off + first as usize, depth);
                self.le = saved.0;
                self.base = saved.1;
            }
            return;
        }
        // Olympus, Panasonic, Sony: IFD at the maker-note start, offsets
        // often relative to the file or to the maker note.
        self.walk(0, off, depth);
        let saved = self.base;
        self.base = off;
        self.walk(off, off, depth);
        self.base = saved;
    }

    fn find_bytes(&self, tag: u16) -> Option<Vec<u8>> {
        for loc in &self.ifds {
            if let Some(b) = self.entry_bytes(*loc, tag) {
                return Some(b);
            }
        }
        None
    }

    fn bytes_here(&self, tag: u16) -> Option<Vec<u8>> {
        self.ifds.first().and_then(|&loc| self.entry_bytes(loc, tag)).or_else(|| self.find_bytes(tag))
    }

    fn find_distortion_0100(&self) -> Option<Vec<u8>> {
        for &loc in &self.ifds {
            if let Some(b) = self.entry_bytes(loc, 0x0005) {
                if b.len() >= 72 && b.starts_with(b"0100") {
                    return Some(b);
                }
            }
        }
        None
    }

    fn find_centre_0100(&self) -> Option<Vec<u8>> {
        for &loc in &self.ifds {
            if let Some(b) = self.entry_bytes(loc, 0x0008) {
                if b.len() >= 20 && b.starts_with(b"0100") {
                    return Some(b);
                }
            }
        }
        None
    }

    fn distortion_le(&self) -> Option<bool> {
        for &loc in &self.ifds {
            if let Some(b) = self.entry_bytes(loc, 0x0005) {
                if b.len() >= 72 && b.starts_with(b"0100") {
                    return Some(loc.le);
                }
            }
        }
        None
    }

    fn find_i16s(&self, tag: u16) -> Option<Vec<i16>> {
        let (kind, count, off, le) = self.find_entry(tag)?;
        if kind != 3 && kind != 8 {
            return None;
        }
        let mut v = Vec::with_capacity(count);
        for i in 0..count {
            v.push(i16_at(self.blob, off + i * 2, le)?);
        }
        Some(v)
    }

    fn find_undef_i16s(&self, tag: u16) -> Option<Vec<i16>> {
        let (kind, count, off, le) = self.find_entry(tag)?;
        if kind != 7 || count < 2 || count % 2 != 0 {
            return None;
        }
        let mut v = Vec::with_capacity(count / 2);
        for i in 0..count / 2 {
            v.push(i16_at(self.blob, off + i * 2, le)?);
        }
        Some(v)
    }

    fn find_f32s(&self, tag: u16) -> Option<Vec<f32>> {
        let (kind, count, off, le) = self.find_entry(tag)?;
        if kind == 11 {
            let mut v = Vec::with_capacity(count);
            for i in 0..count {
                let b: [u8; 4] = self.blob.read(off + i * 4, 4)?.try_into().ok()?;
                v.push(if le { f32::from_le_bytes(b) } else { f32::from_be_bytes(b) });
            }
            return Some(v);
        }
        if kind == 5 {
            let mut v = Vec::with_capacity(count);
            for i in 0..count {
                let n = u32_at(self.blob, off + i * 8, le)?;
                let d = u32_at(self.blob, off + i * 8 + 4, le)?;
                v.push(if d == 0 { 0.0 } else { n as f32 / d as f32 });
            }
            return Some(v);
        }
        if kind == 10 {
            let mut v = Vec::with_capacity(count);
            for i in 0..count {
                let n = i32_at_blob(self.blob, off + i * 8, le)?;
                let d = i32_at_blob(self.blob, off + i * 8 + 4, le)?;
                v.push(if d == 0 { 0.0 } else { n as f32 / d as f32 });
            }
            return Some(v);
        }
        None
    }

    fn find_entry(&self, tag: u16) -> Option<(u16, usize, usize, bool)> {
        for &loc in &self.ifds {
            if let Some(found) = self.entry(loc, tag) {
                return Some(found);
            }
        }
        None
    }

    fn entry(&self, loc: IfdLoc, tag: u16) -> Option<(u16, usize, usize, bool)> {
        let n = u16_at(self.blob, loc.at, loc.le)? as usize;
        for i in 0..n {
            let e = loc.at + 2 + i * 12;
            if u16_at(self.blob, e, loc.le)? == tag {
                let kind = u16_at(self.blob, e + 2, loc.le)?;
                let count = u32_at(self.blob, e + 4, loc.le)? as usize;
                let off = value_offset(self.blob, e, kind, count as u32, loc.le, loc.base)?;
                return Some((kind, count, off, loc.le));
            }
        }
        None
    }

    fn entry_bytes(&self, loc: IfdLoc, tag: u16) -> Option<Vec<u8>> {
        let (kind, count, off, _) = self.entry(loc, tag)?;
        let n = count.checked_mul(type_size(kind)?)?;
        self.blob.read(off, n)
    }

    fn u32_in_array(&self, entry: usize, kind: u16, count: u32, k: usize) -> Option<u32> {
        let off = value_offset(self.blob, entry, kind, count, self.le, self.base)?;
        u32_at(self.blob, off + k * 4, self.le)
    }
}

fn type_size(kind: u16) -> Option<usize> {
    Some(match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => return None,
    })
}

fn value_offset(blob: &Blob, entry: usize, kind: u16, count: u32, le: bool, base: usize) -> Option<usize> {
    let size = type_size(kind)?.checked_mul(count as usize)?;
    if size <= 4 {
        Some(entry + 8)
    } else {
        Some(base + u32_at(blob, entry + 8, le)? as usize)
    }
}

fn u16_at(blob: &Blob, off: usize, le: bool) -> Option<u16> {
    let b: [u8; 2] = blob.read(off, 2)?.try_into().ok()?;
    Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
}

fn u32_at(blob: &Blob, off: usize, le: bool) -> Option<u32> {
    let b: [u8; 4] = blob.read(off, 4)?.try_into().ok()?;
    Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
}

fn be_u32(blob: &Blob, off: usize) -> Option<u32> {
    u32_at(blob, off, false)
}

fn i16_at(blob: &Blob, off: usize, le: bool) -> Option<i16> {
    let b: [u8; 2] = blob.read(off, 2)?.try_into().ok()?;
    Some(if le { i16::from_le_bytes(b) } else { i16::from_be_bytes(b) })
}

fn i32_at_blob(blob: &Blob, off: usize, le: bool) -> Option<i32> {
    let b: [u8; 4] = blob.read(off, 4)?.try_into().ok()?;
    Some(if le { i32::from_le_bytes(b) } else { i32::from_be_bytes(b) })
}
