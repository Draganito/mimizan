//! An X-Trans mosaic DNG, opened in memory.
//!
//! The comparison files are the sensor mosaic, a 6×6 Fuji tile. Opening
//! one demosaics it here and hands the three channels on. The file is
//! not written again, and no RAF is required beside it. A Bayer file, and
//! a linear DNG, come back from the ordinary decoder.

use mimizan_core::decode::{self, Exposure, RawData, RawFrame, Rect, SensorKind};
use mimizan_core::error::Error;
use mimizan_lab_xtrans::convert::{self, Settings, WHITE};
use rawler::RawImage;
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Which demosaic an X-Trans mosaic is read with. A Bayer file ignores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// This program's own demosaic.
    Own,
    /// The other reading. `passes` is 1 or 3. `suppression` is 0 to 5.
    /// A build without the `ports` feature has no such reading.
    #[cfg(feature = "ports")]
    Markesteijn { passes: u8, suppression: u8 },
}

/// The program's own demosaic does most of its arithmetic on the graphics
/// card where one answers. The window's box and the command's `--gpu`:
/// one choice for the program, off until it is made.
static CARD: AtomicBool = AtomicBool::new(false);

/// Ask the program's own demosaic to work on the graphics card, or not
/// to. Where no card answers, or the card gives up, the processor does
/// the work, and the status line says so.
pub fn use_card(on: bool) {
    CARD.store(on, Ordering::Relaxed);
}

/// What [`use_card`] was last given.
pub fn card_wanted() -> bool {
    CARD.load(Ordering::Relaxed)
}

/// The graphics card the demosaic would work on, with the interface it
/// is spoken to through, or why there is none. The first call asks the
/// system and takes a moment.
pub fn card() -> Result<String, String> {
    convert::card()
}

/// Bytes the program's own demosaic holds per photosite. The same figure
/// the window uses before it converts a RAF.
pub fn own_bytes(width: usize, height: usize) -> u64 {
    (width as u64).saturating_mul(height as u64).saturating_mul(300)
}

/// The file is an X-Trans mosaic: its CFA repeats on 6×6. A header read,
/// not a decode. `false` when the file is not a TIFF or states another tile.
pub fn is_mosaic(path: &Path) -> bool {
    cfa_repeat(path) == Some((6, 6))
}

/// The frame a file opens as. An X-Trans mosaic is demosaiced first;
/// `say` is told what that is doing. Anything else is the ordinary decode.
pub fn open_frame(path: &Path, reading: Reading, say: &dyn Fn(&str)) -> Result<RawFrame, String> {
    if is_mosaic(path) {
        return demosaic(path, reading, say);
    }
    mimizan_core::pipeline::decode(path).map_err(|e| e.to_string())
}

/// The frame a small picture of the file is made from, and the size the
/// file opens at. An X-Trans mosaic is not demosaiced for it: it comes as
/// the means of its 6×6 cells, three channels at a sixth of the size, in
/// the time the file takes to read. Anything else is the ordinary decode.
pub fn open_small(path: &Path) -> Result<(RawFrame, (usize, usize)), String> {
    if !is_mosaic(path) {
        let frame = mimizan_core::pipeline::decode(path).map_err(|e| e.to_string())?;
        let size = (frame.crop.w, frame.crop.h);
        return Ok((frame, size));
    }
    open_cells(path)
}

/// A known X-Trans RAF or mosaic DNG. RAF files do not have the DNG
/// repeat tag tested by `is_mosaic`. No intermediate DNG is written.
pub fn open_cells(path: &Path) -> Result<(RawFrame, (usize, usize)), String> {
    let source = decode::raw_source(path).map_err(|e| e.to_string())?;
    let (img, exposure, exif_orientation) =
        decode::guarded(|| read_image(&source)).map_err(|e| e.to_string())?;
    let cells = convert::cells(&img)?;
    let size = (cells.frame.width, cells.frame.height);
    let frame =
        rgb_frame(&img, cells.width, cells.height, cells.data, cells.balance, exposure, exif_orientation)?;
    Ok((frame, size))
}

fn demosaic(path: &Path, reading: Reading, say: &dyn Fn(&str)) -> Result<RawFrame, String> {
    say("reading the X-Trans mosaic");
    let source = decode::raw_source(path).map_err(|e| e.to_string())?;
    let (img, exposure, exif_orientation) =
        decode::guarded(|| read_image(&source)).map_err(|e| e.to_string())?;
    let (width, height, data, balance) = match reading {
        Reading::Own => {
            let settings = Settings { keep_highlights: true, card: card_wanted() };
            let developed = convert::develop_watched(&img, &settings, say, &|share| {
                say(&format!("separating luminance and colour, {:.0}%", share.clamp(0.0, 1.0) * 100.0));
            })?;
            (developed.frame.width, developed.frame.height, developed.data, developed.balance)
        }
        #[cfg(feature = "ports")]
        Reading::Markesteijn { passes, suppression } => {
            say("demosaicing with Markesteijn");
            let developed = crate::markesteijn::develop_image(&img, passes, suppression)?;
            (developed.width, developed.height, developed.data, developed.balance)
        }
    };
    rgb_frame(&img, width, height, data, balance, exposure, exif_orientation)
}

fn read_image(source: &rawler::rawsource::RawSource) -> Result<(RawImage, Exposure, Option<u16>), Error> {
    let decoder = rawler::get_decoder(source).map_err(|e| Error::Decode(e.to_string()))?;
    let params = rawler::decoders::RawDecodeParams::default();
    let img = decoder.raw_image(source, &params, false).map_err(|e| Error::Decode(e.to_string()))?;
    if img.fuji_rotation_width.is_some() {
        return Err(Error::Unsupported(
            "Fuji Super CCD: its photosites lie on a diagonal grid, not on an X-Trans tile".into(),
        ));
    }
    let (exposure, exif_orientation) = match decoder.raw_metadata(source, &params) {
        Ok(md) => (decode::exposure_from(&md), md.exif.orientation.filter(|o| (1..=8).contains(o))),
        Err(_) => (Exposure::default(), None),
    };
    Ok((img, exposure, exif_orientation))
}

fn rgb_frame(
    img: &RawImage,
    width: usize,
    height: usize,
    data: Vec<u16>,
    balance: [f64; 3],
    exposure: Exposure,
    exif_orientation: Option<u16>,
) -> Result<RawFrame, String> {
    if width == 0 || height == 0 || data.len() != width * height * 3 {
        return Err(format!("the demosaic is {width}x{height} with {} samples", data.len()));
    }
    let (xyz_to_cam, illuminant) = camera_matrix(img);
    let wb_as_shot = balance.iter().all(|v| v.is_finite() && *v > 0.0).then_some(balance);
    let name = |s: &str| s.trim().to_string();
    Ok(RawFrame {
        make: name(&img.make),
        model: name(&img.model),
        clean_make: name(&img.clean_make),
        clean_model: name(&img.clean_model),
        width,
        height,
        bits: 16,
        kind: SensorKind::Rgb,
        black_tile: [0.0; 4],
        white_rgb: [f64::from(WHITE); 3],
        crop: Rect { x: 0, y: 0, w: width, h: height },
        orientation: decode::settled_orientation(img.orientation, exif_orientation),
        xyz_to_cam,
        illuminant,
        wb_as_shot,
        exposure,
        data: RawData::Integer(data),
    })
}

/// The camera matrix the plate reads, the same choice the Bayer decoder makes.
fn camera_matrix(img: &RawImage) -> (Option<[[f64; 3]; 3]>, Option<u16>) {
    use rawler::imgop::xyz::Illuminant as I;
    let from_flat = |m: &[f32]| -> Option<[[f64; 3]; 3]> {
        if m.len() < 9 || m.iter().take(9).all(|v| *v == 0.0) {
            return None;
        }
        let row = |i: usize| [f64::from(m[3 * i]), f64::from(m[3 * i + 1]), f64::from(m[3 * i + 2])];
        Some([row(0), row(1), row(2)])
    };
    let code = |k: &I| *k as u16;
    let preferred = [I::D65, I::D55, I::Daylight, I::D50, I::D75, I::FineWeather, I::CloudyWeather];
    if let Some((matrix, light)) = preferred
        .iter()
        .find_map(|k| img.color_matrix.get(k).and_then(|m| from_flat(m)).map(|m| (m, Some(code(k)))))
    {
        return (Some(matrix), light);
    }
    let mut keys: Vec<_> = img.color_matrix.keys().collect();
    keys.sort_by_key(|k| **k as u16);
    if let Some((matrix, light)) =
        keys.into_iter().find_map(|k| from_flat(&img.color_matrix[k]).map(|m| (m, Some(code(k)))))
    {
        return (Some(matrix), light);
    }
    let m = img.xyz_to_cam;
    if m.iter().take(3).flatten().any(|v| *v != 0.0) {
        let row = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        return (Some([row(0), row(1), row(2)]), None);
    }
    (None, None)
}

/// `CFARepeatPatternDim` (tag 33421) from the first directories and their
/// raw SubIFDs. `None` when the file is not a classic TIFF or states no tile.
fn cfa_repeat(path: &Path) -> Option<(u16, u16)> {
    let mut f = BufReader::new(File::open(path).ok()?);
    let mut hdr = [0u8; 8];
    f.read_exact(&mut hdr).ok()?;
    let le = match &hdr[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    if u16_at(&hdr[2..4], le) != 42 {
        return None;
    }
    let mut queue = vec![u64::from(u32_at(&hdr[4..8], le))];
    let mut seen = HashSet::new();
    while let Some(offset) = queue.pop() {
        if offset == 0 || !seen.insert(offset) || seen.len() > 32 {
            continue;
        }
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut nbuf = [0u8; 2];
        f.read_exact(&mut nbuf).ok()?;
        let count = usize::from(u16_at(&nbuf, le));
        if count > 4096 {
            return None;
        }
        let mut next = 0u64;
        for _ in 0..count {
            let mut ent = [0u8; 12];
            f.read_exact(&mut ent).ok()?;
            let tag = u16_at(&ent[..2], le);
            let kind = u16_at(&ent[2..4], le);
            let n = u32_at(&ent[4..8], le) as usize;
            if tag == 33421 && kind == 3 && n == 2 {
                let bytes = value_bytes(&mut f, &ent, 4, le)?;
                return Some((u16_at(&bytes[..2], le), u16_at(&bytes[2..4], le)));
            }
            // 330 is SubIFD, 4 is LONG. The raw image of a DNG lives there.
            if tag == 330 && kind == 4 && (1..=16).contains(&n) {
                let bytes = value_bytes(&mut f, &ent, n * 4, le)?;
                for chunk in bytes.chunks(4) {
                    queue.push(u64::from(u32_at(chunk, le)));
                }
            }
        }
        let mut buf = [0u8; 4];
        if f.read_exact(&mut buf).is_ok() {
            next = u64::from(u32_at(&buf, le));
        }
        if next != 0 {
            queue.push(next);
        }
    }
    None
}

/// The value of a directory entry. Four bytes or fewer sit in the entry;
/// a longer one is stored at the offset the entry holds.
fn value_bytes(f: &mut BufReader<File>, ent: &[u8], nbytes: usize, le: bool) -> Option<Vec<u8>> {
    if nbytes <= 4 {
        return Some(ent[8..8 + nbytes].to_vec());
    }
    let at = u64::from(u32_at(&ent[8..12], le));
    let back = f.stream_position().ok()?;
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = vec![0u8; nbytes];
    f.read_exact(&mut buf).ok()?;
    f.seek(SeekFrom::Start(back)).ok()?;
    Some(buf)
}

fn u16_at(b: &[u8], le: bool) -> u16 {
    if le {
        u16::from_le_bytes([b[0], b[1]])
    } else {
        u16::from_be_bytes([b[0], b[1]])
    }
}

fn u32_at(b: &[u8], le: bool) -> u32 {
    if le {
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    } else {
        u32::from_be_bytes([b[0], b[1], b[2], b[3]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimizan_core::cfa::BayerPhase;
    use mimizan_core::pipeline::{self, NegativeParams};

    fn repo(rel: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel)
    }

    #[test]
    fn the_comparison_mosaics_are_told_apart() {
        assert!(is_mosaic(&repo("docs/xtrans/pixel/raw/kodim01.dng")));
        assert!(!is_mosaic(&repo("docs/bayer/pixel/raw/kodim01.dng")));
        assert!(!is_mosaic(std::path::Path::new("no-such-file.dng")));
    }

    /// The small picture of an X-Trans mosaic is its cells, without a
    /// demosaic: a sixth of the frame, three channels, and the colours of
    /// the same picture's Bayer mosaic binned as far.
    #[test]
    fn an_xtrans_mosaic_is_small_without_a_demosaic() {
        let t = std::time::Instant::now();
        let (small, size) = open_small(&repo("docs/xtrans/pixel/raw/kodim01.dng")).unwrap();
        assert!(t.elapsed().as_secs() < 20, "took {:?}", t.elapsed());
        assert_eq!(small.kind, SensorKind::Rgb);
        assert_eq!((small.width, small.height), (size.0 / 6, size.1 / 6));
        assert!(size.0 > 760 && size.0 <= 768 && size.1 > 504 && size.1 <= 512, "{size:?}");
        let RawData::Integer(data) = &small.data else { panic!("not whole numbers") };
        assert_eq!(data.len(), small.width * small.height * 3);
        let mean = |c: usize| {
            data.iter().skip(c).step_by(3).map(|v| f64::from(*v)).sum::<f64>()
                / (small.width * small.height) as f64
                / f64::from(WHITE)
        };
        // The same picture as a Bayer mosaic: the mean of each colour's
        // photosites.
        let (bayer, _) = open_small(&repo("docs/bayer/pixel/raw/kodim01.dng")).unwrap();
        let SensorKind::Bayer(phase) = bayer.kind else { panic!("not a Bayer mosaic") };
        let mut sum = [0.0; 3];
        let mut n = [0.0; 3];
        for y in 0..bayer.height {
            for x in 0..bayer.width {
                let c = match phase.color_at(x, y) {
                    mimizan_core::cfa::Color::R => 0,
                    mimizan_core::cfa::Color::G => 1,
                    mimizan_core::cfa::Color::B => 2,
                };
                let range = bayer.white_at(x, y) - bayer.black_at(x, y);
                sum[c] += (bayer.data.get(y * bayer.width + x) - bayer.black_at(x, y)) / range;
                n[c] += 1.0;
            }
        }
        // The two mosaics have their red, green and blue photosites in
        // different places of the picture, so the means differ a little.
        for c in 0..3 {
            let want = sum[c] / n[c];
            assert!((mean(c) - want).abs() < 0.03 * want, "colour {c}: {} for {want}", mean(c));
        }
    }

    #[test]
    fn a_bayer_comparison_dng_opens_as_its_mosaic() {
        let frame = open_frame(&repo("docs/bayer/pixel/raw/kodim01.dng"), Reading::Own, &|_| {}).unwrap();
        assert!(matches!(frame.kind, SensorKind::Bayer(BayerPhase::RGGB)));
        assert_eq!((frame.width, frame.height), (768, 512));
        let neg = pipeline::negative_from_frame(&frame, &NegativeParams::default(), 0).unwrap();
        assert_eq!((neg.plane.width, neg.plane.height), (768, 512));
    }

    /// Demosaics a published frame. In a debug build that is about two
    /// minutes, so it is not part of the ordinary run.
    #[test]
    #[ignore]
    fn an_xtrans_comparison_dng_opens_as_three_channels() {
        let frame = open_frame(&repo("docs/xtrans/pixel/raw/kodim01.dng"), Reading::Own, &|_| {}).unwrap();
        assert!(matches!(frame.kind, SensorKind::Rgb));
        assert!((760..=768).contains(&frame.width), "{}", frame.width);
        assert!((504..=512).contains(&frame.height), "{}", frame.height);
        let RawData::Integer(samples) = &frame.data else { panic!("the demosaic is whole numbers") };
        assert_eq!(samples.len(), frame.width * frame.height * 3);
        assert!(samples.iter().any(|v| *v > 0));
        let neg = pipeline::negative_from_frame(&frame, &NegativeParams::default(), 0).unwrap();
        assert_eq!((neg.plane.width, neg.plane.height), (frame.width, frame.height));
    }
}
