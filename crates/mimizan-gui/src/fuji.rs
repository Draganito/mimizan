//! A Fuji X-Trans RAF in the contact sheet and at open.
//!
//! The mosaic is not separated here. While no DNG sits beside the RAF the
//! contact sheet shows the camera's embedded JPEG. Opening the RAF writes that DNG,
//! with the highlights left as recorded, and the file that then opens is
//! the DNG: three channels, the same preview as any other linear DNG. The
//! demosaic is this program's own until Markesteijn is asked for. Asking
//! for the other reading writes that same DNG again, from the RAF that
//! still sits beside it. A Bayer RAF is not this and is left to the
//! ordinary path. A file of that name which this program did not write
//! does not stand in for the RAF.
//!
//! Markesteijn is one of the demosaics of others, the `ports` feature. A
//! build without it has the program's own reading and no other. A DNG
//! that holds Markesteijn is then not the reading asked for, and opening
//! it writes it again from its RAF, as any change of reading does.

use mimizan_core::decode::Exposure;
use mimizan_core::thumb::Thumb;
use mimizan_lab_xtrans::convert::frame_of;
#[cfg(feature = "ports")]
use mimizan_lab_xtrans::convert::{self, Developed};
use mimizan_lab_xtrans::file::{self, Event, Options, Report};
#[cfg(feature = "ports")]
use mimizan_lab_xtrans::xtrans::Prior;
use rawler::decoders::RawDecodeParams;
#[cfg(feature = "ports")]
use rawler::{decoders::Decoder, rawsource::RawSource, RawImage};
use std::io::Cursor;
use std::path::{Path, PathBuf};
#[cfg(feature = "ports")]
use std::{io::BufWriter, time::Instant};

mod pair;
pub(crate) use pair::{pair_names, pairs};
#[cfg(test)]
pub(crate) use pair::{test_dng, test_raf};

/// Where an X-Trans RAF stands.
pub enum Place {
    /// Not an X-Trans RAF.
    NotXtrans,
    /// The DNG beside the RAF is the file to open.
    Ready(PathBuf),
    /// The RAF still has to be written out.
    Needs(Head),
    /// The name is occupied or the files cannot be paired safely.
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
    /// Exposure from the RAF's head. The browser shows it while the tile is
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
    /// that control belongs to the 3-pass. Not in a build without the
    /// demosaics of others.
    #[cfg(feature = "ports")]
    Markesteijn {
        passes: u8,
        suppression: u8,
    },
}

impl Reading {
    /// Off is the program's own demosaic. Anything other than a 1-pass is
    /// the 3-pass. A 1-pass is written with suppression 0.
    #[cfg(feature = "ports")]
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

    /// The program's own demosaic, whatever is asked: this build has no
    /// other reading.
    #[cfg(not(feature = "ports"))]
    pub fn choose(_markesteijn: bool, _passes: u8, _suppression: u8) -> Self {
        Self::Own
    }

    /// The Software tag this reading writes. It still starts as the
    /// converter's, so the file stays one this program wrote. The
    /// program's own reading is written by the converter itself, under
    /// its own tag, so only the other reading asks for this.
    #[cfg(feature = "ports")]
    pub fn tag(self) -> String {
        match self {
            Self::Own => file::SOFTWARE.to_owned(),
            #[cfg(feature = "ports")]
            Self::Markesteijn { passes, suppression } => {
                format!("{}{OTHER_READING}{passes} {suppression}", file::SOFTWARE)
            }
        }
    }
}

/// The reading a Software tag names. `None` when the tag is not this
/// program's. A tag with no Markesteijn suffix is the program's own.
/// A build without Markesteijn has no name for that reading: the tag of
/// such a file is `None` there, which no reading asked for equals.
pub fn reading_in(software: &str) -> Option<Reading> {
    if !software.starts_with(software_prefix()) {
        return None;
    }
    match other_reading_in(software) {
        None => Some(Reading::Own),
        #[cfg(feature = "ports")]
        Some((passes, suppression)) => Some(Reading::Markesteijn {
            passes,
            suppression: suppression.min(mimizan_cli::markesteijn::SUPPRESSION_MAX),
        }),
        #[cfg(not(feature = "ports"))]
        Some(_) => None,
    }
}

/// The passes and the suppression the suffix of a Software tag names,
/// as the other reading writes them. `None` without that suffix, and for
/// a suffix that is not a 1-pass or a 3-pass with one number after it.
fn other_reading_in(software: &str) -> Option<(u8, u8)> {
    let (_, tail) = software.rsplit_once(OTHER_READING)?;
    let mut parts = tail.split_whitespace();
    let passes = parts.next().and_then(|s| s.parse::<u8>().ok());
    let suppression = parts.next().and_then(|s| s.parse::<u8>().ok());
    if parts.next().is_some() {
        return None;
    }
    match (passes, suppression) {
        (Some(passes @ (1 | 3)), Some(suppression)) => Some((passes, suppression)),
        _ => None,
    }
}

/// What the other reading puts after the converter's name in the
/// Software tag, before the passes and the suppression.
const OTHER_READING: &str = " markesteijn ";

/// `path` is a DNG this program wrote, and it holds `ask`.
pub fn file_has(path: &Path, ask: Reading) -> bool {
    crate::software::software_of(path).as_deref().and_then(reading_in) == Some(ask)
}

/// Direct opens don't have a listing. Use the directory's actual spelling
/// (also on case-insensitive volumes), and never choose between two RAFs
/// or two DNGs. An incomplete read does not establish a free name either.
fn siblings(path: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    let stem = path.file_stem()?;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let (mut raf, mut dng) = (None, None);
    for entry in std::fs::read_dir(dir).ok()? {
        let candidate = path.with_file_name(entry.ok()?.file_name());
        if candidate.file_stem() != Some(stem) {
            continue;
        }
        if is_raf(&candidate) {
            if raf.replace(candidate).is_some() {
                return None;
            }
        } else if pair::is_dng(&candidate) && dng.replace(candidate).is_some() {
            return None;
        }
    }
    Some((raf?, dng))
}

/// Only a confirmed original may be used to rewrite the DNG.
pub fn raf_beside(dng: &Path) -> Option<PathBuf> {
    let (raf, beside) = siblings(dng)?;
    (beside? == dng && stands_in(dng, &raf)).then_some(raf)
}

/// What an open says when the RAF the DNG was written from is gone.
/// The picture that is open stays.
pub const RAF_GONE: &str = "No matching original RAF could be confirmed beside this file.";

/// Memory the open of a `width`×`height` frame holds for `reading`.
/// Markesteijn is the three colour planes and one tile, plus the mosaic
/// it reads and the sixteen-bit picture it writes. It is not the
/// least-squares figure.
pub fn reading_memory(width: usize, height: usize, reading: Reading) -> u64 {
    match reading {
        Reading::Own => convert_memory(width, height),
        #[cfg(feature = "ports")]
        Reading::Markesteijn { .. } => {
            let px = (width as u64).saturating_mul(height as u64);
            mimizan_cli::markesteijn::working_bytes(width, height).saturating_add(px.saturating_mul(10))
        }
    }
}

/// One line for the log after the DNG has been written. It names the
/// graphics card when the card did the separation.
pub fn written_note(r: &Report) -> String {
    format!(
        "DNG written in {:.0} s{}, prior f^{:.2} and f^{:.2}, {:.3}% burnt out and kept",
        r.total,
        r.card.as_deref().map(|card| format!(" on {card}")).unwrap_or_default(),
        r.prior.alpha,
        r.prior.alpha_c,
        100.0 * r.burnt_share()
    )
}

/// The DNG the plate is printed from: the highlights stay in the file.
pub fn plate_options() -> Options {
    Options { keep_highlights: true, card: mimizan_cli::xtrans_dng::card_wanted(), ..Options::default() }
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
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("raf"))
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

/// The converter puts its name, DNGVersion and the camera model on the
/// root directory. A Software tag alone could also be an ordinary TIFF.
fn conversion_model(path: &Path) -> Option<String> {
    if !pair::is_dng(path) || !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let tags = crate::software::tags(path)?;
    if !tags.dng || dng_beside(true, Some(&tags.software)) != Beside::Ours {
        return None;
    }
    tags.model.filter(|model| !model.trim().is_empty())
}

/// An older version of the converter still counts.
pub fn dng_is_ours(path: &Path) -> bool {
    conversion_model(path).is_some()
}

/// `dng` is the conversion of `raf`: the name the converter gives it,
/// and written by this program.
pub fn stands_in(dng: &Path, raf: &Path) -> bool {
    if !pair_names(dng, raf) {
        return false;
    }
    let Some(model) = conversion_model(dng) else { return false };
    pair::xtrans_model(raf).is_some_and(|camera| model.trim() == camera)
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

/// The sentence an open shows for a foreign, unreadable or ambiguous pair.
pub fn taken_sentence(dng: &Path) -> String {
    let name = dng
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dng.display().to_string());
    format!("Mimizan cannot safely use `{name}` for this RAF. Check for unreadable files or other RAFs and DNGs with the same name.")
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

/// A direct open uses the same spelling and association as the browser.
pub fn place(path: &Path) -> Place {
    let Some(head) = head(path) else {
        return Place::NotXtrans;
    };
    let Some((raf, dng)) = siblings(path) else {
        return Place::Taken(head.dng);
    };
    match dng {
        Some(dng) if stands_in(&dng, &raf) => Place::Ready(dng),
        Some(dng) => Place::Taken(dng),
        None if name_is_there(&head.dng) => Place::Taken(head.dng),
        None => Place::Needs(head),
    }
}

/// The camera's JPEG in `raf`, shrunk so the long side is at most
/// `long_edge`, as the contact sheet's picture until the DNG exists.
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
pub fn write_reading(
    raf: &Path,
    to: &Path,
    reading: Reading,
    status: &dyn Fn(String),
) -> Result<String, String> {
    match reading {
        Reading::Own => {
            let report = file::convert(raf, to, &plate_options(), &|event| status(words(&event)))?;
            Ok(written_note(&report))
        }
        #[cfg(feature = "ports")]
        Reading::Markesteijn { passes, suppression } => {
            write_markesteijn(raf, to, passes, suppression, status)
        }
    }
}

#[cfg(feature = "ports")]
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
    let decoder =
        rawler::get_decoder(&source).map_err(|e| format!("not a raw file this program reads: {e}"))?;
    let img = decoder
        .raw_image(&source, &RawDecodeParams::default(), false)
        .map_err(|e| format!("cannot be decoded: {e}"))?;
    let dev = develop_markesteijn(&img, passes, suppression, status)?;
    let note = markesteijn_note(passes, suppression, started.elapsed().as_secs_f64());
    status("writing the DNG".to_owned());
    let part = PathBuf::from(format!("{}.part", to.display()));
    let written =
        std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display())).and_then(|file| {
            let mut out = BufWriter::new(file);
            dng_write(&mut out, &source, decoder.as_ref(), img, dev, &reading_tag(passes, suppression))?;
            let file = out.into_inner().map_err(|e| format!("{}: {e}", part.display()))?;
            file.sync_all().map_err(|e| format!("{}: {e}", part.display()))
        });
    if let Err(e) =
        written.and_then(|()| std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display())))
    {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    Ok(note)
}

#[cfg(feature = "ports")]
fn reading_tag(passes: u8, suppression: u8) -> String {
    Reading::Markesteijn { passes, suppression }.tag()
}

#[cfg(feature = "ports")]
fn markesteijn_note(passes: u8, suppression: u8, seconds: f64) -> String {
    let method = if passes == mimizan_cli::markesteijn::PASS_MEDIUM { "1-pass" } else { "3-pass" };
    if suppression == 0 {
        format!("Markesteijn {method}, written in {seconds:.0} s")
    } else {
        format!("Markesteijn {method}, false colour {suppression}, written in {seconds:.0} s")
    }
}

#[cfg(feature = "ports")]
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
#[cfg(feature = "ports")]
fn develop_markesteijn(
    img: &RawImage,
    passes: u8,
    suppression: u8,
    status: &dyn Fn(String),
) -> Result<Developed, String> {
    let method = if passes == mimizan_cli::markesteijn::PASS_MEDIUM { "1-pass" } else { "3-pass" };
    status(format!("demosaicing with Markesteijn, {method}"));
    let plate = mimizan_cli::markesteijn::develop_image(img, passes, suppression)?;
    let tile = frame_of(img)?.tile;
    Ok(Developed {
        frame: convert::Frame { x: plate.x, y: plate.y, width: plate.width, height: plate.height, tile },
        data: plate.data,
        below: plate.below,
        balance: plate.balance,
        balance_from_file: plate.balance_from_file,
        prior: Prior::default(),
        burnt: plate.burnt,
        sums: [0.0; 3],
        seconds: [0.0; 3],
        card: None,
    })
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
        std::fs::write(&dng, test_dng()).unwrap();
        assert!(!stands_in(&dng, &raf), "the camera file is missing");
        std::fs::write(&raf, test_raf()).unwrap();
        assert!(stands_in(&dng, &raf));
        assert!(!stands_in(&dng, &dir.join("DSCF1.NEF")), "only a RAF is converted");
        assert!(!stands_in(&dng, &dir.join("DSCF2.RAF")), "another picture");
        let mut other_model = test_raf();
        other_model[31] = b'2';
        std::fs::write(&raf, other_model).unwrap();
        assert!(!stands_in(&dng, &raf), "a different camera");
        std::fs::write(&raf, test_raf()).unwrap();
        std::fs::write(&dng, crate::software::tiff_with_software(file::SOFTWARE)).unwrap();
        assert!(!stands_in(&dng, &raf), "software alone doesn't make a DNG");
        let mut cut = test_dng();
        cut.pop();
        std::fs::write(&dng, cut).unwrap();
        assert!(!stands_in(&dng, &raf), "a truncated image");
        std::fs::write(&dng, crate::software::tiff_with_software("Adobe DNG Converter")).unwrap();
        assert!(!stands_in(&dng, &raf), "another program's DNG is its own file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real headers and the production writer, without a full demosaic.
    /// Only the private scratch directory ever receives a DNG.
    #[test]
    #[ignore = "set XTRANS_ONE to a local X-Trans RAF"]
    fn a_camera_raf_matches_the_converter_output() {
        use mimizan_lab_xtrans::convert::{Developed, Frame};
        let original = std::env::var_os("XTRANS_ONE").unwrap();
        let dir = crate::worker::Scratch::new(&std::env::temp_dir()).unwrap();
        let raf = dir.0.join("sample.RaF");
        let dng = dir.0.join("sample.DnG");
        std::fs::copy(original, &raf).unwrap();
        let source = mimizan_core::decode::raw_source(&raf).unwrap();
        let decoder = rawler::get_decoder(&source).unwrap();
        let img = decoder.raw_image(&source, &RawDecodeParams::default(), true).unwrap();
        let dev = Developed {
            frame: Frame { width: 64, height: 64, ..frame_of(&img).unwrap() },
            data: vec![0; 64 * 64 * 3],
            below: 0,
            balance: [1.0; 3],
            balance_from_file: true,
            prior: Default::default(),
            burnt: 0,
            sums: [0.0; 3],
            seconds: [0.0; 3],
            card: None,
        };
        let out = std::fs::File::create(&dng).unwrap();
        mimizan_lab_xtrans::dng::write(out, &source, decoder.as_ref(), img, dev, false, file::SOFTWARE)
            .unwrap();
        assert_eq!(conversion_model(&dng), pair::xtrans_model(&raf));
        assert!(matches!(place(&raf), Place::Ready(path) if path == dng));
        assert_eq!(raf_beside(&dng), Some(raf));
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
        assert!(text.contains("DSCF1234.dng"));
        assert!(text.contains("cannot safely use"));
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
        let report = Report {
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
            card: None,
            total: 43.2,
        };
        assert_eq!(
            written_note(&report),
            "DNG written in 43 s, prior f^1.25 and f^2.50, 5.000% burnt out and kept"
        );
        let on_card = Report { card: Some("Apple M2 (metal)".into()), ..report };
        assert_eq!(
            written_note(&on_card),
            "DNG written in 43 s on Apple M2 (metal), prior f^1.25 and f^2.50, 5.000% burnt out and kept"
        );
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
    fn a_tag_names_the_other_reading_by_its_suffix() {
        let prefix = software_prefix();
        assert_eq!(other_reading_in(file::SOFTWARE), None);
        assert_eq!(other_reading_in(&format!("{}{OTHER_READING}3 4", file::SOFTWARE)), Some((3, 4)));
        assert_eq!(other_reading_in(&format!("{prefix}{}1 0", OTHER_READING.trim_start())), Some((1, 0)));
        assert_eq!(other_reading_in(&format!("{}{OTHER_READING}2 0", file::SOFTWARE)), None);
        assert_eq!(other_reading_in(&format!("{}{OTHER_READING}3", file::SOFTWARE)), None);
        assert_eq!(other_reading_in(&format!("{}{OTHER_READING}3 0 1", file::SOFTWARE)), None);
        assert_eq!(reading_in(file::SOFTWARE), Some(Reading::Own));
        assert!(reading_in("Adobe DNG Converter").is_none());
    }

    /// The window of a store package. A DNG that holds Markesteijn is
    /// still this program's file, and it is not the reading asked for,
    /// so an open writes it again from its RAF. Asking for Markesteijn
    /// is asking for the program's own.
    #[cfg(not(feature = "ports"))]
    #[test]
    fn a_build_without_markesteijn_has_the_one_reading() {
        assert_eq!(Reading::choose(true, 3, 4), Reading::Own);
        assert_eq!(Reading::choose(false, 1, 0), Reading::Own);
        let theirs = format!("{}{OTHER_READING}3 4", file::SOFTWARE);
        assert_eq!(reading_in(&theirs), None);
        assert_eq!(dng_beside(true, Some(&theirs)), Beside::Ours);
        assert_eq!(reading_in(file::SOFTWARE), Some(Reading::Own));
        assert_eq!(reading_memory(1000, 1000, Reading::Own), convert_memory(1000, 1000));
    }

    #[cfg(feature = "ports")]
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
        let dng = dir.join("DSCF.DnG");
        std::fs::write(&dng, test_dng()).unwrap();
        assert!(raf_beside(&dng).is_none());
        let raf = dir.join("DSCF.rAf");
        std::fs::write(&raf, b"x").unwrap();
        assert!(raf_beside(&dng).is_none());
        std::fs::write(&raf, test_raf()).unwrap();
        assert_eq!(raf_beside(&dng).as_deref(), Some(raf.as_path()));
        assert_eq!(siblings(&raf), Some((raf.clone(), Some(dng.clone()))));
        let second = dir.join("DSCF.RAF");
        if !second.exists() {
            std::fs::write(&second, test_raf()).unwrap();
            assert!(raf_beside(&dng).is_none());
            assert!(siblings(&second).is_none());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "ports")]
    #[test]
    fn the_tile_is_the_sensor_origin_and_the_count_scale_is_the_file_range() {
        let sensor = mimizan_lab_xtrans::xtrans::XTile::from_name(mimizan_lab_xtrans::xtrans::FUJI).unwrap();
        let tile = mimizan_cli::markesteijn::pattern_at_origin(&sensor);
        assert_eq!(tile[0], [1, 1, 0, 1, 1, 2]);
        let markesteijn = reading_memory(1000, 1000, Reading::Markesteijn { passes: 3, suppression: 0 });
        assert!(markesteijn < convert_memory(1000, 1000));
    }
}
