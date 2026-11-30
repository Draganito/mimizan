//! A Fuji X-Trans RAF in the strip and at open.
//!
//! The mosaic is not separated here. While no DNG sits beside the RAF the
//! strip shows the camera's embedded JPEG. Opening the RAF writes that DNG,
//! with the highlights left as recorded, and the file that then opens is
//! the DNG: three channels, the same preview as any other linear DNG. The
//! demosaic is this program's own until Markesteijn is asked for. Asking
//! for the other reading writes that same DNG again, from the RAF that
//! still sits beside it. A Bayer RAF is not this and is left to the
//! ordinary path. A file of that name which this program did not write
//! does not stand in for the RAF.

use mimizan_core::decode::Exposure;
use mimizan_core::thumb::Thumb;
use mimizan_lab_xtrans::convert::{self, frame_of, Developed, WHITE};
use mimizan_lab_xtrans::file::{self, Event, Options, Report};
use mimizan_lab_xtrans::xtrans::{Color, Prior, XTile};
use rawler::decoders::{Decoder, RawDecodeParams};
use rawler::rawsource::RawSource;
use rawler::{RawImage, RawImageData};
use std::io::{BufWriter, Cursor};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Where an X-Trans RAF stands.
pub enum Place {
    /// Not an X-Trans RAF.
    NotXtrans,
    /// The DNG beside the RAF is the file to open.
    Ready(PathBuf),
    /// The RAF still has to be written out.
    Needs(Head),
    /// `<stem>.dng` is there, and this program did not write it.
    Taken(PathBuf),
}

/// What the file named `<stem>.dng` means, before any RAF is read.
#[derive(Debug, PartialEq, Eq)]
enum Beside {
    /// No file of that name.
    Absent,
    /// This program wrote it. An older version of the converter still counts.
    Ours,
    /// A file is there, and it is not one this program wrote.
    Taken,
}

/// What the head of an X-Trans RAF says, and where its DNG will be.
pub struct Head {
    pub dng: PathBuf,
    pub width: usize,
    pub height: usize,
    pub make: String,
    pub model: String,
    /// Exposure from the RAF's head. The strip shows it while the tile is
    /// still the camera's JPEG.
    pub exposure: Exposure,
}

/// Bytes one photosite of the developed frame holds at the peak of the
/// conversion. Measured on the pinned program: 7.2 to 7.8 GB for 26
/// million photosites, 12 GB for 40 million.
const BYTES_PER_PHOTOSITE: u64 = 300;

/// Memory the conversion of a `width`×`height` frame holds, bytes. The
/// darkroom's Bayer figure is about a quarter of this, and the DNG's own
/// development, afterwards, is smaller still. The two do not overlap:
/// the conversion is finished before the DNG is opened.
pub fn convert_memory(width: usize, height: usize) -> u64 {
    (width as u64).saturating_mul(height as u64).saturating_mul(BYTES_PER_PHOTOSITE)
}

/// Which demosaic the DNG holds. The program's own is the one a file is
/// given until Markesteijn is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Own,
    /// `passes` is 1 or 3. `suppression` is 0 to 5, and 0 on a 1-pass:
    /// that control belongs to the 3-pass.
    Markesteijn { passes: u8, suppression: u8 },
}

impl Reading {
    /// Off is the program's own demosaic. Anything other than a 1-pass is
    /// the 3-pass. A 1-pass is written with suppression 0.
    pub fn choose(markesteijn: bool, passes: u8, suppression: u8) -> Self {
        if !markesteijn {
            return Self::Own;
        }
        let passes = if passes == mimizan_cli::markesteijn::PASS_MEDIUM {
            mimizan_cli::markesteijn::PASS_MEDIUM
        } else {
            mimizan_cli::markesteijn::PASS_BEST
        };
        let suppression = if passes == mimizan_cli::markesteijn::PASS_MEDIUM {
            0
        } else {
            suppression.min(mimizan_cli::markesteijn::SUPPRESSION_MAX)
        };
        Self::Markesteijn { passes, suppression }
    }

    /// The Software tag this reading writes. It still starts as the
    /// converter's, so the file stays one this program wrote.
    pub fn tag(self) -> String {
        match self {
            Self::Own => file::SOFTWARE.to_owned(),
            Self::Markesteijn { passes, suppression } => {
                format!("{} markesteijn {passes} {suppression}", file::SOFTWARE)
            }
        }
    }
}

/// The reading a Software tag names. `None` when the tag is not this
/// program's. A tag with no Markesteijn suffix is the program's own.
pub fn reading_in(software: &str) -> Option<Reading> {
    if !software.starts_with(software_prefix()) {
        return None;
    }
    let Some((_, tail)) = software.rsplit_once(" markesteijn ") else {
        return Some(Reading::Own);
    };
    let mut parts = tail.split_whitespace();
    let passes = parts.next().and_then(|s| s.parse::<u8>().ok());
    let suppression = parts.next().and_then(|s| s.parse::<u8>().ok());
    if parts.next().is_some() {
        return Some(Reading::Own);
    }
    match (passes, suppression) {
        (Some(passes @ (1 | 3)), Some(suppression)) => Some(Reading::Markesteijn {
            passes,
            suppression: suppression.min(mimizan_cli::markesteijn::SUPPRESSION_MAX),
        }),
        _ => Some(Reading::Own),
    }
}

/// `path` is a DNG this program wrote, and it holds `ask`.
pub fn file_has(path: &Path, ask: Reading) -> bool {
    crate::software::software_of(path).as_deref().and_then(reading_in) == Some(ask)
}

/// The RAF of `dng`, the same stem, when that file is still beside it.
pub fn raf_beside(dng: &Path) -> Option<PathBuf> {
    ["raf", "RAF", "Raf"].into_iter().map(|ext| dng.with_extension(ext)).find(|path| path.is_file())
}

/// What an open says when the RAF the DNG was written from is gone.
/// The picture that is open stays.
pub const RAF_GONE: &str = "The RAF is no longer beside the file.";

/// Memory the open of a `width`×`height` frame holds for `reading`.
/// Markesteijn is the three colour planes and one tile, plus the mosaic
/// it reads and the sixteen-bit picture it writes. It is not the
/// least-squares figure.
pub fn reading_memory(width: usize, height: usize, reading: Reading) -> u64 {
    match reading {
        Reading::Own => convert_memory(width, height),
        Reading::Markesteijn { .. } => {
            let px = (width as u64).saturating_mul(height as u64);
            mimizan_cli::markesteijn::working_bytes(width, height).saturating_add(px.saturating_mul(10))
        }
    }
}

/// One line for the log after the DNG has been written.
pub fn written_note(r: &Report) -> String {
    format!(
        "DNG written in {:.0} s, prior f^{:.2} and f^{:.2}, {:.3}% burnt out and kept",
        r.total,
        r.prior.alpha,
        r.prior.alpha_c,
        100.0 * r.burnt_share()
    )
}

/// The DNG the plate is printed from: the highlights stay in the file.
pub fn plate_options() -> Options {
    Options { keep_highlights: true, ..Options::default() }
}

/// What the toolbar says while [`file::convert`] works.
pub fn words(event: &Event<'_>) -> String {
    match event {
        Event::Decoded { .. } => "reading the X-Trans file".to_owned(),
        Event::Doing(what) => (*what).to_owned(),
        Event::Separated(share) => {
            format!("separating luminance and colour, {:.0}%", share.clamp(0.0, 1.0) * 100.0)
        }
        Event::Writing => "writing the DNG".to_owned(),
    }
}

fn is_raf(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("raf"))
}

/// The start of [`file::SOFTWARE`], through the space after the program
/// name. An older converter wrote that same start.
fn software_prefix() -> &'static str {
    let software = file::SOFTWARE;
    match software.find(' ') {
        Some(i) => &software[..=i],
        None => software,
    }
}

/// What [`place`] decides from whether a file of the DNG's name is there
/// and what its Software tag says. No RAF is opened.
fn dng_beside(present: bool, software: Option<&str>) -> Beside {
    if !present {
        Beside::Absent
    } else if software.is_some_and(|s| s.starts_with(software_prefix())) {
        Beside::Ours
    } else {
        Beside::Taken
    }
}

/// A name that is taken, or that cannot be ruled out. Only a name that
/// is not there may be written.
pub(crate) fn name_is_there(path: &Path) -> bool {
    !matches!(
        std::fs::symlink_metadata(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

/// This program wrote `path`. The Software tag starts as the converter
/// writes it, and an older version of that converter still counts.
pub fn dng_is_ours(path: &Path) -> bool {
    matches!(dng_beside(name_is_there(path), crate::software::software_of(path).as_deref()), Beside::Ours)
}

/// `dng` is the conversion of `raf`: the name the converter gives it,
/// and written by this program.
pub fn stands_in(dng: &Path, raf: &Path) -> bool {
    is_raf(raf) && file::beside(raf) == dng && dng_is_ours(dng)
}

/// The name the conversion is written under before it is linked onto
/// `<stem>.dng`: `<stem>.dng.<pid>.mimizan-new`. The process id keeps
/// two windows from sharing the part the converter writes beside this
/// name. The name is the program's own, so a stale one may be removed:
/// the conversion renames onto whatever its target is at the end.
pub fn staging_dng(dng: &Path) -> PathBuf {
    let mut name = dng.as_os_str().to_owned();
    name.push(format!(".{}.mimizan-new", std::process::id()));
    PathBuf::from(name)
}

/// `<stem>.dng.mimizan-new`, the staging name from before the process
/// id was part of it. A leftover of that name is this program's file
/// and is removed before a conversion.
pub(crate) fn earlier_staging(dng: &Path) -> PathBuf {
    let mut name = dng.as_os_str().to_owned();
    name.push(".mimizan-new");
    PathBuf::from(name)
}

/// What an open says when the folder will not take the DNG. An X-Trans
/// file has no measured separation to open instead.
pub const UNWRITABLE_FOLDER: &str = "The DNG of an X-Trans file is written beside it, and this folder cannot be written to. Copy the RAF to a folder that can.";

/// A folder that refused the write, from the error's kind.
pub(crate) fn folder_denied(kind: std::io::ErrorKind) -> bool {
    matches!(kind, std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem)
}

/// The error an X-Trans open shows. A folder that cannot be written to
/// says where to put the RAF; any other failure keeps its own text.
pub fn write_error(kind: std::io::ErrorKind, text: &str) -> String {
    if folder_denied(kind) {
        UNWRITABLE_FOLDER.to_owned()
    } else {
        text.to_owned()
    }
}

/// [`write_error`] for an error that has already been made into text, as
/// the converter returns. The operating system's wording is recognised.
pub fn write_error_text(text: &str) -> String {
    if text_is_unwritable(text) {
        UNWRITABLE_FOLDER.to_owned()
    } else {
        text.to_owned()
    }
}

fn text_is_unwritable(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "permission denied",
        "operation not permitted",
        "read-only file system",
        "read-only filesystem",
        "access is denied",
        // Windows error 19, which Rust reports as a read-only filesystem.
        "write protected",
    ]
    .into_iter()
    .any(|mark| lower.contains(mark))
}

/// The sentence an open shows for a `<stem>.dng` this program did not write.
pub fn taken_sentence(dng: &Path) -> String {
    let name = dng
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dng.display().to_string());
    format!("`{name}` beside this RAF was not written by Mimizan. Move or rename it, and the RAF opens.")
}

/// The head of an X-Trans RAF, or `None` when `path` is not one. The
/// mosaic itself is not decoded.
pub(crate) fn head(path: &Path) -> Option<Head> {
    if !is_raf(path) {
        return None;
    }
    let source = mimizan_core::decode::raw_source(path).ok()?;
    let decoder = rawler::get_decoder(&source).ok()?;
    let img = decoder.raw_image(&source, &RawDecodeParams::default(), true).ok()?;
    let frame = frame_of(&img).ok()?;
    let exposure = decoder
        .raw_metadata(&source, &RawDecodeParams::default())
        .map(|md| mimizan_core::decode::exposure_from(&md))
        .unwrap_or_default();
    Some(Head {
        dng: file::beside(path),
        width: frame.width,
        height: frame.height,
        make: img.clean_make,
        model: img.clean_model,
        exposure,
    })
}

/// The head only. A `<stem>.dng` stands in for the RAF only when its
/// Software tag starts as this program's converter writes it.
pub fn place(path: &Path) -> Place {
    let Some(head) = head(path) else {
        return Place::NotXtrans;
    };
    let dng = head.dng.clone();
    match dng_beside(name_is_there(&dng), crate::software::software_of(&dng).as_deref()) {
        Beside::Ours => Place::Ready(dng),
        Beside::Taken => Place::Taken(dng),
        Beside::Absent => Place::Needs(head),
    }
}

/// The camera's JPEG in `raf`, shrunk so the long side is at most
/// `long_edge`, as the strip's picture until the DNG exists.
pub fn camera_jpeg(raf: &Path, long_edge: usize) -> Result<Thumb, String> {
    let jpeg = embedded_jpeg(raf)?;
    jpeg_thumb(&jpeg, long_edge)
}

/// Offset and length of the embedded JPEG, at bytes 84 and 88 of a RAF.
fn embedded_jpeg(raf: &Path) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let fail = |e: std::io::Error| format!("the camera's preview cannot be read: {e}");
    let mut file = std::fs::File::open(raf).map_err(fail)?;
    let mut head = [0u8; 92];
    match file.read_exact(&mut head) {
        Err(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => return Err(fail(e)),
        Ok(()) if head.starts_with(b"FUJIFILMCCD-RAW") => {}
        _ => return Err("the file holds no camera preview".into()),
    }
    let at = |i: usize| u64::from(u32::from_be_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]));
    let (offset, length) = (at(84), at(88));
    if length == 0 || offset.saturating_add(length) > file.metadata().map_err(fail)?.len() {
        return Err("the file holds no camera preview".into());
    }
    let mut jpeg = vec![0u8; length as usize];
    file.seek(SeekFrom::Start(offset)).map_err(fail)?;
    file.read_exact(&mut jpeg).map_err(fail)?;
    Ok(jpeg)
}

fn jpeg_thumb(jpeg: &[u8], long_edge: usize) -> Result<Thumb, String> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::with_format(Cursor::new(jpeg), image::ImageFormat::Jpeg)
        .into_decoder()
        .map_err(|e| format!("the camera's preview cannot be read: {e}"))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("the camera's preview cannot be read: {e}"))?;
    picture.apply_orientation(orientation);
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let long = w.max(h).max(1);
    let edge = long_edge.max(1);
    if long > edge {
        let tw = (w * edge / long).max(1) as u32;
        let th = (h * edge / long).max(1) as u32;
        picture = picture.resize(tw, th, image::imageops::FilterType::Triangle);
    }
    let rgb_img = picture.to_rgb8();
    let (width, height) = (rgb_img.width() as usize, rgb_img.height() as usize);
    let rgb = rgb_img.into_raw();
    let mut gray = vec![0u8; width * height];
    for (g, px) in gray.iter_mut().zip(rgb.as_chunks::<3>().0) {
        *g =
            (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])).round() as u8;
    }
    Ok(Thumb { width, height, gray, rgb })
}

/// Write the DNG `to` from `raf` in `reading`. The note is the log line.
/// `to` is the staging name: the caller links it onto `<stem>.dng`.
pub fn write_reading(raf: &Path, to: &Path, reading: Reading, status: &dyn Fn(String)) -> Result<String, String> {
    match reading {
        Reading::Own => {
            let report = file::convert(raf, to, &plate_options(), &|event| status(words(&event)))?;
            Ok(written_note(&report))
        }
        Reading::Markesteijn { passes, suppression } => write_markesteijn(raf, to, passes, suppression, status),
    }
}

fn write_markesteijn(
    raf: &Path,
    to: &Path,
    passes: u8,
    suppression: u8,
    status: &dyn Fn(String),
) -> Result<String, String> {
    let started = Instant::now();
    status("reading the X-Trans file".to_owned());
    let source = RawSource::new(raf).map_err(|e| format!("cannot be read: {e}"))?;
    let decoder = rawler::get_decoder(&source).map_err(|e| format!("not a raw file this program reads: {e}"))?;
    let img = decoder
        .raw_image(&source, &RawDecodeParams::default(), false)
        .map_err(|e| format!("cannot be decoded: {e}"))?;
    let dev = develop_markesteijn(&img, passes, suppression, status)?;
    let note = markesteijn_note(passes, suppression, started.elapsed().as_secs_f64());
    status("writing the DNG".to_owned());
    let part = PathBuf::from(format!("{}.part", to.display()));
    let written = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display())).and_then(|file| {
        let mut out = BufWriter::new(file);
        dng_write(&mut out, &source, decoder.as_ref(), img, dev, &reading_tag(passes, suppression))?;
        let file = out.into_inner().map_err(|e| format!("{}: {e}", part.display()))?;
        file.sync_all().map_err(|e| format!("{}: {e}", part.display()))
    });
    if let Err(e) = written.and_then(|()| std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display())))
    {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    Ok(note)
}

fn reading_tag(passes: u8, suppression: u8) -> String {
    Reading::Markesteijn { passes, suppression }.tag()
}

fn markesteijn_note(passes: u8, suppression: u8, seconds: f64) -> String {
    let method = if passes == mimizan_cli::markesteijn::PASS_MEDIUM { "1-pass" } else { "3-pass" };
    if suppression == 0 {
        format!("Markesteijn {method}, written in {seconds:.0} s")
    } else {
        format!("Markesteijn {method}, false colour {suppression}, written in {seconds:.0} s")
    }
}

fn dng_write(
    out: &mut BufWriter<std::fs::File>,
    source: &RawSource,
    decoder: &dyn Decoder,
    img: RawImage,
    dev: Developed,
    software: &str,
) -> Result<(), String> {
    mimizan_lab_xtrans::dng::write(out, source, decoder, img, dev, true, software)
}

/// Markesteijn on the whole sensor, then the same frame the least-squares
/// DNG holds. The mosaic is in black-subtracted counts. The picture is
/// scaled by the file's white minus its black into the same sixteen-bit
/// range, and the balance is the tag, not a factor on the samples.
fn develop_markesteijn(img: &RawImage, passes: u8, suppression: u8, status: &dyn Fn(String)) -> Result<Developed, String> {
    let frame = frame_of(img)?;
    let RawImageData::Integer(raw) = &img.data else {
        return Err("the mosaic is not in whole numbers".into());
    };
    if img.cpp != 1 || raw.len() != img.width * img.height {
        return Err("the mosaic does not have one value per photosite".into());
    }
    let white = f64::from(*img.whitelevel.0.first().ok_or("the file gives no white level")?);
    let levels = &img.blacklevel;
    if levels.cpp != 1 || levels.levels.len() != levels.width * levels.height || levels.levels.is_empty() {
        return Err("the file's black levels are not per photosite".into());
    }
    let blacks: Vec<f64> = levels.levels.iter().map(|l| f64::from(l.as_f32())).collect();
    let black = blacks.iter().sum::<f64>() / blacks.len() as f64;
    if !(white.is_finite() && black.is_finite() && white > black && black >= 0.0 && white <= 65535.0) {
        return Err(format!("black {black} and white {white} are no range"));
    }
    let span = white - black;
    let black_at = |x: usize, y: usize| blacks[(y % levels.height) * levels.width + x % levels.width];
    let sensor = sensor_tile(img)?;
    let mut mosaic = vec![0.0f32; img.width * img.height];
    for y in 0..img.height {
        for x in 0..img.width {
            let sample = f64::from(raw[y * img.width + x]) - black_at(x, y);
            mosaic[y * img.width + x] = sample as f32;
        }
    }
    let xtrans = tile_at_origin(&sensor);
    let xyz = camera_xyz(img);
    let method = if passes == mimizan_cli::markesteijn::PASS_MEDIUM { "1-pass" } else { "3-pass" };
    status(format!("demosaicing with Markesteijn, {method}"));
    let (red, green, blue) =
        mimizan_cli::markesteijn::demosaic(&mosaic, img.width, img.height, xtrans, xyz, passes, suppression)?;
    drop(mosaic);
    let balance = balance_of(img, raw, &frame, &sensor, span, &black_at);
    let mut data = vec![0u16; frame.width * frame.height * 3];
    let mut below = 0usize;
    let planes = [&red, &green, &blue];
    for y in 0..frame.height {
        for x in 0..frame.width {
            let src = (frame.y + y) * img.width + frame.x + x;
            let at = (y * frame.width + x) * 3;
            for c in 0..3 {
                let (level, under) = level_of(planes[c][src], span);
                below += usize::from(under);
                data[at + c] = level;
            }
        }
    }
    let burnt = (0..frame.height)
        .map(|y| {
            raw[(frame.y + y) * img.width + frame.x..][..frame.width]
                .iter()
                .filter(|v| f64::from(**v) >= white - 1.0)
                .count()
        })
        .sum();
    Ok(Developed {
        frame,
        data,
        below,
        balance: balance.0,
        balance_from_file: balance.1,
        prior: Prior::default(),
        burnt,
        sums: [0.0; 3],
        seconds: [0.0; 3],
    })
}

fn sensor_tile(img: &RawImage) -> Result<XTile, String> {
    let rawler::rawimage::RawPhotometricInterpretation::Cfa(config) = &img.photometric else {
        return Err("the file holds no mosaic".into());
    };
    XTile::from_name(&config.cfa.name).ok_or_else(|| format!("not an X-Trans mosaic (its tile is {})", config.cfa.name))
}

/// The 6×6 tile at the sensor origin: 0 red, 1 green, 2 blue. The
/// demosaic runs on the whole sensor, and the frame is cut afterwards,
/// so a crop that starts a photosite in does not shift the pattern.
fn tile_at_origin(sensor: &XTile) -> [[u8; 6]; 6] {
    let mut xtrans = [[1u8; 6]; 6];
    for (y, row) in xtrans.iter_mut().enumerate() {
        for (x, cell) in row.iter_mut().enumerate() {
            *cell = match sensor.color_at(x as isize, y as isize) {
                Color::R => 0,
                Color::G => 1,
                Color::B => 2,
            };
        }
    }
    xtrans
}

/// Camera RGB to XYZ divided by D65, which is the matrix the 3-pass
/// chooses a direction with. The file stores XYZ to camera; a matrix
/// that does not invert falls back to sRGB.
fn camera_xyz(img: &RawImage) -> [[f32; 3]; 3] {
    use rawler::imgop::xyz::Illuminant;
    let from_flat = |m: &[f32]| -> Option<[[f32; 3]; 3]> {
        if m.len() < 9 || m.iter().take(9).all(|v| *v == 0.0) {
            return None;
        }
        let row = |i: usize| [m[3 * i], m[3 * i + 1], m[3 * i + 2]];
        Some([row(0), row(1), row(2)])
    };
    let preferred = [Illuminant::D65, Illuminant::D55, Illuminant::Daylight, Illuminant::D50, Illuminant::D75];
    let xyz_to_cam = preferred
        .iter()
        .find_map(|k| img.color_matrix.get(k).and_then(|m| from_flat(m)))
        .or_else(|| img.color_matrix.values().find_map(|m| from_flat(m)));
    xyz_to_cam
        .and_then(invert3)
        .map(mimizan_cli::markesteijn::xyz_cam_from)
        .unwrap_or_else(mimizan_cli::markesteijn::xyz_cam_srgb)
}

fn invert3(m: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if !det.is_finite() || det.abs() < 1.0e-8 {
        return None;
    }
    let inv = 1.0 / det;
    Some([
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv,
        ],
    ])
}

/// The same balance the least-squares writer stores: the file's, or the
/// one that makes the frame's mean grey. It is not applied to the samples.
fn balance_of(
    img: &RawImage,
    raw: &[u16],
    frame: &convert::Frame,
    sensor: &XTile,
    span: f64,
    black_at: &dyn Fn(usize, usize) -> f64,
) -> ([f64; 3], bool) {
    let from_file = [img.wb_coeffs[0], img.wb_coeffs[1], img.wb_coeffs[2]].map(f64::from);
    if from_file.iter().all(|v| v.is_finite() && *v > 0.0) {
        return ([from_file[0] / from_file[1], 1.0, from_file[2] / from_file[1]], true);
    }
    let mut sums = [(0.0f64, 0.0f64); 3];
    for y in 0..frame.height {
        for x in 0..frame.width {
            let sample = (f64::from(raw[(frame.y + y) * img.width + frame.x + x]) - black_at(frame.x + x, frame.y + y))
                / span;
            let channel = match sensor.color_at((frame.x + x) as isize, (frame.y + y) as isize) {
                Color::R => 0,
                Color::G => 1,
                Color::B => 2,
            };
            sums[channel] = (sums[channel].0 + sample, sums[channel].1 + 1.0);
        }
    }
    let mean = sums.map(|(s, n)| (s / n).max(1e-6));
    ([mean[1] / mean[0], 1.0, mean[1] / mean[2]], false)
}

/// One sample, black-subtracted counts, into the DNG's range. The second
/// value is whether it lay below black.
fn level_of(value: f32, span: f64) -> (u16, bool) {
    if !value.is_finite() || !span.is_finite() || span <= 0.0 {
        return (0, true);
    }
    let level = f64::from(value) / span * f64::from(WHITE);
    let below = level < 0.0;
    let stored = level.round().clamp(0.0, f64::from(WHITE)) as u16;
    (stored, below)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_staging_name_belongs_to_this_process() {
        let dng = Path::new("/photos/DSCF1.dng");
        assert_eq!(
            staging_dng(dng),
            PathBuf::from(format!("/photos/DSCF1.dng.{}.mimizan-new", std::process::id()))
        );
        assert_eq!(earlier_staging(dng), PathBuf::from("/photos/DSCF1.dng.mimizan-new"));
    }

    #[test]
    fn the_dng_for_the_plate_keeps_the_highlights() {
        let o = plate_options();
        assert!(o.keep_highlights);
        assert!(!o.force);
        assert!(!o.uncompressed);
    }

    #[test]
    fn a_bayer_name_is_not_an_xtrans_raf() {
        assert!(matches!(place(Path::new("DSC.NEF")), Place::NotXtrans));
        assert!(matches!(place(Path::new("no-such-file.RAF")), Place::NotXtrans));
    }

    #[test]
    fn a_dng_stands_in_for_the_raf_only_when_this_program_wrote_it() {
        let ours = file::SOFTWARE;
        let prefix = software_prefix();
        assert!(ours.starts_with(prefix) && prefix.ends_with(' ') && ours.len() > prefix.len());
        let older = format!("{prefix}0.1.0 (older)");
        assert_eq!(dng_beside(false, None), Beside::Absent);
        assert_eq!(dng_beside(false, Some(ours)), Beside::Absent);
        assert_eq!(dng_beside(true, Some(ours)), Beside::Ours);
        assert_eq!(dng_beside(true, Some(&older)), Beside::Ours);
        assert_eq!(dng_beside(true, Some("Adobe DNG Converter")), Beside::Taken);
        assert_eq!(dng_beside(true, Some("")), Beside::Taken);
        assert_eq!(dng_beside(true, None), Beside::Taken);
    }

    #[test]
    fn a_conversion_stands_in_for_its_raf_and_another_dng_does_not() {
        let dir = std::env::temp_dir().join(format!("mimizan-fuji-stands-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let raf = dir.join("DSCF1.RAF");
        let dng = dir.join("DSCF1.dng");
        std::fs::write(&dng, crate::software::tiff_with_software(file::SOFTWARE)).unwrap();
        assert!(stands_in(&dng, &raf));
        assert!(!stands_in(&dng, &dir.join("DSCF1.NEF")), "only a RAF is converted");
        assert!(!stands_in(&dng, &dir.join("DSCF2.RAF")), "another picture");
        std::fs::write(&dng, crate::software::tiff_with_software("Adobe DNG Converter")).unwrap();
        assert!(!stands_in(&dng, &raf), "another program's DNG is its own file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unwritable_folder_says_to_copy_the_raf() {
        let sentence = UNWRITABLE_FOLDER;
        assert!(sentence.contains("Copy the RAF"));
        for kind in [std::io::ErrorKind::PermissionDenied, std::io::ErrorKind::ReadOnlyFilesystem] {
            let err = std::io::Error::from(kind);
            assert_eq!(write_error(kind, &err.to_string()), sentence);
            assert_eq!(write_error_text(&err.to_string()), sentence);
        }
        // The wording the operating system puts on the error the converter
        // returns as text. Codes differ by system; the kind does not.
        for code in 1..96 {
            let err = std::io::Error::from_raw_os_error(code);
            if folder_denied(err.kind()) {
                assert_eq!(write_error_text(&err.to_string()), sentence, "{code}: {err}");
            }
        }
        let other = "no space left on the device";
        assert_eq!(write_error(std::io::ErrorKind::StorageFull, other), other);
        assert_eq!(write_error_text(other), other);
    }

    #[test]
    fn a_foreign_dng_is_named_and_left_for_the_user_to_move() {
        let text = taken_sentence(Path::new("/photos/DSCF1234.dng"));
        assert_eq!(
            text,
            "`DSCF1234.dng` beside this RAF was not written by Mimizan. Move or rename it, and the RAF opens."
        );
    }

    #[test]
    fn the_jpeg_is_taken_from_the_raf_head() {
        let path = std::env::temp_dir().join(format!("mimizan-fuji-head-{}.raf", std::process::id()));
        let mut raf = vec![0u8; 200];
        raf[..15].copy_from_slice(b"FUJIFILMCCD-RAW");
        raf[84..88].copy_from_slice(&150u32.to_be_bytes());
        raf[88..92].copy_from_slice(&4u32.to_be_bytes());
        raf[150..154].copy_from_slice(b"JPEG");
        std::fs::write(&path, &raf).unwrap();
        assert_eq!(embedded_jpeg(&path).unwrap(), b"JPEG");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_conversion_holds_more_than_a_bayer_development() {
        let px = 26_000_000usize;
        let side = (px as f64).sqrt() as usize;
        let writing = convert_memory(side, px / side);
        let bayer = mimizan_core::pipeline::develop_memory(
            side,
            px / side,
            mimizan_core::decode::SensorKind::Bayer(mimizan_core::cfa::BayerPhase::RGGB),
        );
        assert!(writing > bayer * 3, "{writing} vs {bayer}");
        assert_eq!(convert_memory(0, 100), 0);
    }

    #[test]
    fn the_note_names_the_prior_and_the_burnt_share() {
        let note = written_note(&Report {
            make: String::new(),
            model: String::new(),
            photosites: (10, 10),
            pixels: (10, 10),
            prior: mimizan_lab_xtrans::xtrans::Prior { alpha: 1.25, alpha_c: 2.5, ..Default::default() },
            balance_from_file: true,
            burnt: 5,
            below: 0,
            sums: [0.0; 3],
            seconds: [0.0; 3],
            total: 43.2,
        });
        assert_eq!(note, "DNG written in 43 s, prior f^1.25 and f^2.50, 5.000% burnt out and kept");
    }

    #[test]
    fn a_jpeg_becomes_the_strip_picture() {
        let image = image::RgbImage::from_fn(8, 4, |x, _| image::Rgb([if x < 4 { 220 } else { 10 }, 20, 30]));
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .unwrap();
        let thumb = jpeg_thumb(&jpeg, 480).unwrap();
        assert_eq!((thumb.width, thumb.height), (8, 4));
        assert!(thumb.rgb[0] > thumb.rgb[3 * 7]);
        assert_eq!(thumb.gray.len(), 8 * 4);
        let small = jpeg_thumb(&jpeg, 4).unwrap();
        assert_eq!(small.width.max(small.height), 4);
    }

    #[test]
    fn a_markesteijn_tag_names_the_pass_and_comes_back_as_that_reading() {
        let best = Reading::choose(true, 3, 4);
        assert_eq!(reading_in(&best.tag()), Some(best));
        assert!(best.tag().starts_with(file::SOFTWARE));
        assert!(best.tag().contains(" markesteijn 3 4"));
        assert_eq!(reading_in(file::SOFTWARE), Some(Reading::Own));
        assert_eq!(Reading::choose(false, 1, 5), Reading::Own);
        assert_eq!(Reading::choose(true, 1, 4), Reading::Markesteijn { passes: 1, suppression: 0 });
        assert_eq!(Reading::choose(true, 2, 9), Reading::Markesteijn { passes: 3, suppression: 5 });
        assert!(reading_in("Adobe DNG Converter").is_none());
        let older = format!("{} markesteijn 3 0", software_prefix());
        assert_eq!(reading_in(&older), Some(Reading::Markesteijn { passes: 3, suppression: 0 }));
    }

    #[test]
    fn the_raf_beside_a_dng_is_the_same_stem() {
        let dir = std::env::temp_dir().join(format!("mimizan-fuji-raf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let dng = dir.join("DSCF.dng");
        std::fs::write(&dng, b"x").unwrap();
        assert!(raf_beside(&dng).is_none());
        let raf = dir.join("DSCF.RAF");
        std::fs::write(&raf, b"x").unwrap();
        assert_eq!(raf_beside(&dng).as_deref(), Some(raf.as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tile_is_the_sensor_origin_and_the_count_scale_is_the_file_range() {
        let sensor = XTile::from_name(mimizan_lab_xtrans::xtrans::FUJI).unwrap();
        let tile = tile_at_origin(&sensor);
        assert_eq!(tile[0], [1, 1, 0, 1, 1, 2]);
        let (mid, under) = level_of(500.0, 1000.0);
        assert!(!under);
        assert_eq!(mid, (500.0 / 1000.0 * f64::from(WHITE)).round() as u16);
        let (zero, below) = level_of(-2.0, 1000.0);
        assert!(below);
        assert_eq!(zero, 0);
        let markesteijn = reading_memory(1000, 1000, Reading::Markesteijn { passes: 3, suppression: 0 });
        assert!(markesteijn < convert_memory(1000, 1000));
    }
}
