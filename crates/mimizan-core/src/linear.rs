//! The linear export: the separation as another program reads it.
//!
//! The print is Mimizan's darkroom. This module is the way out of it for
//! a photographer who wants the separation, no demosaicing, but their own
//! converter on top: no paper, no lamps, no border.
//!
//! * The monochrome negative is a linear 16-bit grey TIFF with its mask
//!   sidecar beside it, the same samples and description as the file
//!   `mimizan negative` writes. The command keeps the sensor frame and
//!   records the orientation in the tag; [`write_negative`] (the GUI's
//!   export) applies the orientation to the pixels and cuts to the
//!   recipe's crop, so the file is the picture as the window showed it.
//!   `mimizan print` prints either; any editor opens it as linear grey.
//! * The plate goes out as a **linear DNG**: the three balanced channels
//!   of the separation with the white balance undone, three samples per
//!   pixel, `PhotometricInterpretation = LinearRaw`, the camera's colour
//!   matrix and its as-shot neutral in the tags. A RAW converter opens it
//!   as a RAW of that camera and skips its own demosaicing, because the
//!   data already has three channels; white balance, profile, tone and
//!   everything else are the converter's. Every sample is still a
//!   weighted sum of measured photosites, and the colour is band-limited
//!   to the carriers, under a full-resolution luminance.
//!
//! Orientation, straighten and crop are applied to the pixels, as the
//! recipe says ([`Framing`]): a 90° turn is a permutation, a crop a
//! window, neither resamples. The straighten does, once, with the
//! turn's kernel ([`STRAIGHTEN_KERNEL`]), as a 1:1 print does; a recipe
//! without one leaves every sample as measured. The files carry
//! orientation 1.

use crate::decode::RawFrame;
use crate::error::{Error, Result};
use crate::icc::GrayTrc;
use crate::plane::Plane;
use crate::print::{orient, sidecar_path, window_plane, MASK_KERNEL};
use crate::recipe::CropRect;
use crate::resize::ResampleKernel;
use crate::straighten::STRAIGHTEN_KERNEL;
use crate::tiffout::{write_gray16_range, write_gray8, TiffMeta};
use rayon::prelude::*;
use std::borrow::Cow;
use std::path::Path;
use tiff::encoder::colortype::RGB16;
use tiff::encoder::{Rational, SRational, TiffEncoder, TiffValue};
use tiff::tags::{Tag, Type};

/// `PhotometricInterpretation` of a DNG whose samples are already colour
/// channels (DNG 1.1, "LinearRaw"). The `tiff` encoder has no such
/// colour type; the image is laid out as `RGB16` (three 16-bit samples a
/// pixel, chunky) and the tag is replaced, which the directory allows
/// because it keeps one entry per tag.
pub const LINEAR_RAW: u16 = 34892;

/// A run of `SRATIONAL`s (the encoder writes one at a time).
struct SRationals(Vec<SRational>);

impl TiffValue for SRationals {
    const BYTE_LEN: u8 = 8;
    const FIELD_TYPE: Type = Type::SRATIONAL;

    fn count(&self) -> usize {
        self.0.len()
    }

    fn data(&self) -> Cow<'_, [u8]> {
        let mut out = Vec::with_capacity(8 * self.0.len());
        for r in &self.0 {
            out.extend_from_slice(&r.n.to_ne_bytes());
            out.extend_from_slice(&r.d.to_ne_bytes());
        }
        Cow::Owned(out)
    }
}

/// A run of `RATIONAL`s.
struct Rationals(Vec<Rational>);

impl TiffValue for Rationals {
    const BYTE_LEN: u8 = 8;
    const FIELD_TYPE: Type = Type::RATIONAL;

    fn count(&self) -> usize {
        self.0.len()
    }

    fn data(&self) -> Cow<'_, [u8]> {
        let mut out = Vec::with_capacity(8 * self.0.len());
        for r in &self.0 {
            out.extend_from_slice(&r.n.to_ne_bytes());
            out.extend_from_slice(&r.d.to_ne_bytes());
        }
        Cow::Owned(out)
    }
}

/// Denominator of the matrix and neutral rationals: six decimals, more
/// than any camera table states.
const DENOM: i32 = 1_000_000;

fn srational(v: f64) -> SRational {
    SRational { n: (v * f64::from(DENOM)).round() as i32, d: DENOM }
}

fn rational(v: f64) -> Rational {
    Rational { n: (v.max(0.0) * f64::from(DENOM)).round() as u32, d: DENOM as u32 }
}

/// A TIFF ASCII value as the encoder accepts it and the directory needs
/// it. The `tiff` crate refuses any byte outside ASCII and any NUL, so a
/// camera name with an accent would fail the whole export: those bytes
/// become `?` and NULs are dropped. TIFF then asks every value to start
/// on a word boundary and the encoder writes them back to back, so a
/// value of odd length (with its NUL) gets one trailing space.
fn ascii_even(s: &str) -> Cow<'_, str> {
    let clean = if s.is_ascii() && !s.bytes().any(|b| b == 0) {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(s.chars().filter(|&c| c != '\0').map(|c| if c.is_ascii() { c } else { '?' }).collect())
    };
    if (clean.len() + 1).is_multiple_of(2) {
        clean
    } else {
        Cow::Owned(format!("{clean} "))
    }
}

/// What the DNG says about the camera and the balance.
pub struct DngMeta<'a> {
    pub make: &'a str,
    pub model: &'a str,
    /// XYZ → camera, rows R, G, B, as the RAW file states it.
    pub xyz_to_cam: [[f64; 3]; 3],
    /// EXIF `LightSource` of that matrix ([`RawFrame::illuminant`]);
    /// `None` writes "unknown" (0), which the converters take as D65.
    pub illuminant: Option<u16>,
    /// Balance multipliers R, G, B the planes carry (G = 1).
    pub wb: [f64; 3],
    /// `ImageDescription`: the negative's JSON.
    pub description: &'a str,
}

impl<'a> DngMeta<'a> {
    /// The camera of `frame`, the balance of the development. `None` when
    /// the file carries no colour matrix: a DNG without one is no RAW.
    pub fn of(frame: &'a RawFrame, wb: [f64; 3], description: &'a str) -> Option<Self> {
        Some(Self {
            make: &frame.make,
            model: &frame.model,
            xyz_to_cam: frame.xyz_to_cam?,
            illuminant: frame.illuminant,
            wb,
            description,
        })
    }
}

/// Dimensions of the picture a writer put in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    pub width: usize,
    pub height: usize,
}

/// How the picture is framed on its way out: the TIFF orientation (the
/// file's plus the user's 90° turns), the recipe's straighten, and the
/// crop on the straightened frame. The straighten is a turn alone, no
/// size step, so it resamples with [`STRAIGHTEN_KERNEL`].
#[derive(Clone, Debug, PartialEq)]
pub struct Framing {
    /// TIFF orientation to apply, 1..=8.
    pub orientation: u16,
    /// The straighten, degrees clockwise; zero turns nothing.
    pub angle: f64,
    /// Window on the straightened frame.
    pub crop: Option<CropRect>,
    /// Distortion profile of the sensor plane. Applied when `correct` is set.
    pub distortion: Option<crate::distortion::Profile>,
    /// Read the corrected picture. Off leaves the sensor grid.
    pub correct: bool,
}

impl Framing {
    /// Upright by `orientation`, nothing else.
    pub fn upright(orientation: u16) -> Self {
        Self { orientation, angle: 0.0, crop: None, distortion: None, correct: false }
    }
}

/// Upright, straightened with `kernel`, then the window. An orientation
/// that is already upright and an angle that does not turn borrow `p`;
/// only a real turn or a crop allocates.
fn framed<'a>(p: &'a Plane, f: &Framing, kernel: ResampleKernel) -> Cow<'a, Plane> {
    if f.correct {
        if let Some(profile) = &f.distortion {
            let (sw, sh) = (p.width, p.height);
            let (uw, uh) = if matches!(f.orientation, 5..=8) { (sh, sw) } else { (sw, sh) };
            let (fw, fh) = crate::straighten::frame_size(uw, uh, f.angle);
            let (dw, dh) = match f.crop {
                Some(c) => {
                    let c = c.sanitized(fw as u32, fh as u32);
                    (c.w as usize, c.h as usize)
                }
                None => (fw, fh),
            };
            let orientation = f.orientation;
            let angle = f.angle;
            let crop = f.crop;
            let profile = profile.clone();
            let map = |x: f64, y: f64| {
                crate::distortion::sample_to_sensor(&profile, orientation, sw, sh, angle, crop, dw, dh, x, y)
            };
            return Cow::Owned(crate::straighten::warp_plane_samples(p, dw, dh, kernel, &map, true));
        }
    }
    let oriented = if (2..=8).contains(&f.orientation) {
        Cow::Owned(orient(p, f.orientation))
    } else {
        Cow::Borrowed(p)
    };
    let picture = if crate::straighten::turns(f.angle) {
        // The straighten has read the oriented plane. Let it go before the
        // window is cut, so the crop does not sit beside a plane it does not read.
        let turned = crate::straighten::straighten(oriented.as_ref(), f.angle, kernel);
        drop(oriented);
        Cow::Owned(turned)
    } else {
        oriented
    };
    match f.crop {
        Some(c) => Cow::Owned(window_plane(
            picture.as_ref(),
            c.sanitized(picture.width as u32, picture.height as u32),
        )),
        None => picture,
    }
}

/// The monochrome negative as the command writes it: linear 16-bit grey,
/// framed as `framing` says, the JSON in the description, orientation 1;
/// beside it `<stem>.mask.tif`, the sharpening mask framed the same way,
/// its straighten with [`MASK_KERNEL`] so a flag stays a flag (`mask` is
/// `max(M)` with saturated pixels at 1, the sidecar as a plane). `range`
/// is `pipeline::scene_range` of `plane`, the one `description` states:
/// the samples are the plane divided by it. Returns the size written.
pub fn write_negative(
    path: &Path,
    plane: &Plane,
    mask: Option<&Plane>,
    framing: &Framing,
    range: f64,
    description: &str,
) -> Result<Written> {
    // Before either file is touched.
    if mask.is_some_and(|m| (m.width, m.height) != (plane.width, plane.height)) {
        return Err(Error::Invalid("the mask and the negative differ in size".into()));
    }
    // The framed negative is written and let go before the mask is framed.
    // What the mask needs of it is its size.
    let (width, height) = {
        let out = framed(plane, framing, STRAIGHTEN_KERNEL);
        write_gray16_range(
            path,
            &out,
            range,
            &TiffMeta { description, trc: GrayTrc::Linear, orientation: 1, dpi: None },
        )?;
        (out.width, out.height)
    };
    if let Some(m) = mask {
        let fm = framed(m, framing, MASK_KERNEL);
        let bytes: Vec<u8> = fm.data.par_iter().map(|&v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
        write_gray8(
            &sidecar_path(path),
            fm.width,
            fm.height,
            &bytes,
            "mimizan mask: 255*max(M), 255=saturated",
        )?;
    }
    Ok(Written { width, height })
}

/// The plate as a linear DNG. `balanced` are the three channel planes of
/// the separation by output channel R, G, B (`PlateWeights::channels()`:
/// each `L̂` plus its band-limited chrominance, on the balanced channels).
/// Each is divided by its multiplier, so a neutral reads the camera's
/// as-shot neutral again and every channel clips at the sensor's white;
/// then framed as `framing` says (upright, straightened, cut), and
/// quantised to 16 bits.
///
/// Tags: DNG 1.4 (backward 1.1), `LinearRaw`, `ColorMatrix1` the camera's
/// matrix, `CalibrationIlluminant1` its illuminant, `AsShotNeutral` the
/// inverse multipliers, `WhiteLevel` 65535, black 0, the JSON in the
/// description. One IFD, uncompressed, orientation 1.
pub fn write_dng(
    path: &Path,
    balanced: [&Plane; 3],
    framing: &Framing,
    meta: &DngMeta<'_>,
) -> Result<Written> {
    let [r, g, b] = balanced;
    if (g.width, g.height) != (r.width, r.height) || (b.width, b.height) != (r.width, r.height) {
        return Err(Error::Invalid("the three channel planes differ in size".into()));
    }
    if meta.wb.iter().any(|k| !k.is_finite() || *k <= 0.0) {
        return Err(Error::Invalid(format!("balance multipliers {:?} are not positive", meta.wb)));
    }
    if meta.xyz_to_cam.iter().flatten().any(|v| !v.is_finite()) {
        return Err(Error::Invalid("the colour matrix is not finite".into()));
    }

    // One channel at a time beside the interleaved output: unbalance,
    // frame, quantise into its lane.
    let mut data: Vec<u16> = Vec::new();
    let (mut width, mut height) = (0usize, 0usize);
    for (c, plane) in balanced.iter().enumerate() {
        let f = framed(plane, framing, STRAIGHTEN_KERNEL);
        if c == 0 {
            width = f.width;
            height = f.height;
            data = vec![0u16; 3 * width * height];
        }
        let k = meta.wb[c];
        data.par_chunks_mut(3 * width).zip(f.data.par_chunks(width)).for_each(|(row, src)| {
            for (x, &v) in src.iter().enumerate() {
                row[3 * x + c] = ((v / k).clamp(0.0, 1.0) * 65535.0).round() as u16;
            }
        });
    }

    crate::outfile::write_whole(path, |file| {
        let mut enc = TiffEncoder::new(file)?;
        let mut img = enc.new_image::<RGB16>(width as u32, height as u32)?;
        img.rows_per_strip(64)?;
        {
            let d = img.encoder();
            d.write_tag(Tag::PhotometricInterpretation, LINEAR_RAW)?;
            d.write_tag(Tag::NewSubfileType, 0u32)?;
            d.write_tag(Tag::PlanarConfiguration, 1u16)?;
            d.write_tag(Tag::Orientation, 1u16)?;
            d.write_tag(Tag::Make, &*ascii_even(meta.make))?;
            d.write_tag(Tag::Model, &*ascii_even(meta.model))?;
            // The description is JSON: its letters outside ASCII are escaped,
            // not replaced, so the source path in it stays the path.
            let description = crate::tiffout::ascii_description(meta.description);
            d.write_tag(Tag::ImageDescription, &*ascii_even(&description))?;
            d.write_tag(Tag::Software, &*ascii_even(concat!("mimizan ", env!("CARGO_PKG_VERSION"))))?;
            // DNGVersion, DNGBackwardVersion.
            d.write_tag(Tag::Unknown(50706), &[1u8, 4, 0, 0][..])?;
            d.write_tag(Tag::Unknown(50707), &[1u8, 1, 0, 0][..])?;
            // UniqueCameraModel.
            let unique = format!("{} {}", meta.make.trim(), meta.model.trim());
            d.write_tag(Tag::Unknown(50708), &*ascii_even(unique.trim()))?;
            // BlackLevel, WhiteLevel: one per sample.
            d.write_tag(Tag::Unknown(50714), &[0u32, 0, 0][..])?;
            d.write_tag(Tag::Unknown(50717), &[65535u32, 65535, 65535][..])?;
            // ColorMatrix1, CalibrationIlluminant1.
            let m: Vec<SRational> = meta.xyz_to_cam.iter().flatten().map(|&v| srational(v)).collect();
            d.write_tag(Tag::Unknown(50721), SRationals(m))?;
            d.write_tag(Tag::Unknown(50778), meta.illuminant.unwrap_or(0))?;
            // AsShotNeutral: the raw value of a neutral, G = 1.
            let n: Vec<Rational> = meta.wb.iter().map(|&k| rational(1.0 / k)).collect();
            d.write_tag(Tag::Unknown(50728), Rationals(n))?;
        }
        img.write_data(&data)?;
        Ok(Written { width, height })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::tags::Tag;

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mimizan-linear-{}-{}", std::process::id(), name));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn ramp(w: usize, h: usize, scale: f64) -> Plane {
        let mut p = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                p.set(x, y, scale * (x + w * y) as f64 / (w * h) as f64);
            }
        }
        p
    }

    /// The DNG holds the channels divided by their multipliers, three
    /// samples a pixel, with the matrix, the neutral and the levels a
    /// converter reads, and the frame turned and cut as asked.
    #[test]
    fn dng_round_trips_the_unbalanced_channels_and_the_tags() {
        let (w, h) = (8usize, 6usize);
        let wb = [2.0, 1.0, 1.5];
        let r = ramp(w, h, 2.0);
        let g = ramp(w, h, 1.0);
        let b = ramp(w, h, 1.5);
        let m = [[0.7, 0.2, 0.1], [-0.3, 1.1, 0.2], [0.05, -0.1, 0.9]];
        // The model carries an accent and a NUL: the tag takes neither.
        let meta = DngMeta {
            make: "Mimizan",
            model: "Zé Test\0",
            xyz_to_cam: m,
            illuminant: Some(21),
            wb,
            description: r#"{"source":"Zé"}"#,
        };
        let path = tmp("plate.dng");
        // Orientation 6 (90° cw) and a crop in the upright frame.
        let crop = Some(CropRect { x: 1, y: 2, w: 4, h: 3 });
        let framing = Framing { crop, ..Framing::upright(6) };
        let got = write_dng(&path, [&r, &g, &b], &framing, &meta).unwrap();
        assert_eq!(got, Written { width: 4, height: 3 });

        // The `tiff` decoder refuses LinearRaw; the first IFD is read by
        // hand for that one tag, which is then set to RGB so the rest of
        // the file can be checked with the decoder.
        let mut bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..2], if cfg!(target_endian = "little") { b"II" } else { b"MM" });
        let u16_at = |b: &[u8], o: usize| u16::from_ne_bytes([b[o], b[o + 1]]);
        let u32_at = |b: &[u8], o: usize| u32::from_ne_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let ifd = u32_at(&bytes, 4) as usize;
        let n = u16_at(&bytes, ifd) as usize;
        let entries: Vec<usize> = (0..n).map(|i| ifd + 2 + 12 * i).collect();
        let photometric =
            *entries.iter().find(|&&e| u16_at(&bytes, e) == 262).expect("PhotometricInterpretation present");
        assert_eq!(u16_at(&bytes, photometric + 2), 3, "SHORT");
        assert_eq!(u16_at(&bytes, photometric + 8), LINEAR_RAW);
        // Every value that does not fit the entry lies at an even offset:
        // the odd ASCII strings (the description, the software) were
        // padded, so nothing after them is misaligned.
        let mut out_of_line = 0;
        for &e in &entries {
            let size = match u16_at(&bytes, e + 2) {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                5 | 10 | 12 => 8,
                t => panic!("tag {} has type {t}", u16_at(&bytes, e)),
            };
            if size * u32_at(&bytes, e + 4) as usize > 4 {
                let offset = u32_at(&bytes, e + 8);
                assert_eq!(offset % 2, 0, "tag {} at {offset}", u16_at(&bytes, e));
                out_of_line += 1;
            }
        }
        assert!(out_of_line >= 5, "{out_of_line} values out of line");
        bytes[photometric + 8..photometric + 10].copy_from_slice(&2u16.to_ne_bytes());

        let mut dec = Decoder::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(dec.dimensions().unwrap(), (4, 3));
        assert_eq!(dec.get_tag_u32(Tag::SamplesPerPixel).unwrap(), 3);
        assert_eq!(dec.get_tag_u32(Tag::Orientation).unwrap(), 1);
        assert_eq!(dec.get_tag_u32_vec(Tag::Unknown(50706)).unwrap(), vec![1, 4, 0, 0]);
        assert_eq!(dec.get_tag_u32_vec(Tag::Unknown(50717)).unwrap(), vec![65535; 3]);
        assert_eq!(dec.get_tag_u32(Tag::Unknown(50778)).unwrap(), 21);
        // The decoder hands rationals back as pairs, not as f64.
        let rationals = |v: tiff::decoder::ifd::Value| -> Vec<f64> {
            use tiff::decoder::ifd::Value::*;
            let one = |v: &tiff::decoder::ifd::Value| match v {
                Rational(n, d) => f64::from(*n) / f64::from(*d),
                SRational(n, d) => f64::from(*n) / f64::from(*d),
                other => panic!("not a rational: {other:?}"),
            };
            match v {
                List(vs) => vs.iter().map(one).collect(),
                v => vec![one(&v)],
            }
        };
        let cm = rationals(dec.get_tag(Tag::Unknown(50721)).unwrap());
        assert_eq!(cm.len(), 9);
        for (a, b) in cm.iter().zip(m.iter().flatten()) {
            assert!((a - b).abs() < 1e-6, "{cm:?}");
        }
        let neutral = rationals(dec.get_tag(Tag::Unknown(50728)).unwrap());
        assert_eq!(neutral.len(), 3);
        assert!((neutral[0] - 0.5).abs() < 1e-6 && (neutral[1] - 1.0).abs() < 1e-6);
        assert!((neutral[2] - 1.0 / 1.5).abs() < 1e-6, "{neutral:?}");
        // Trailing space pads an odd string to a word boundary; readers trim
        // it. The accent became `?`, the NUL is gone.
        assert_eq!(dec.get_tag_ascii_string(Tag::Model).unwrap(), "Z? Test");
        assert_eq!(dec.get_tag_ascii_string(Tag::Unknown(50708)).unwrap().trim_end(), "Mimizan Z? Test");
        // The description is JSON: its accent is escaped and reads back.
        let description = dec.get_tag_ascii_string(Tag::ImageDescription).unwrap();
        assert_eq!(description, r#"{"source":"Z\u00e9"} "#);
        let read: serde_json::Value = serde_json::from_str(&description).unwrap();
        assert_eq!(read["source"], "Zé");
        assert_eq!(ascii_even("abc"), "abc");
        assert_eq!(ascii_even("ab"), "ab ");
        assert_eq!(ascii_even("a\0é"), "a? ");

        let DecodingResult::U16(px) = dec.read_image().unwrap() else { panic!("not u16") };
        assert_eq!(px.len(), 3 * 4 * 3);
        // The same frame, computed here: the three ramps are 2:1:1.5 of one
        // picture, so unbalanced they are equal, and equal to the green.
        let want = framed(&g, &framing, STRAIGHTEN_KERNEL);
        for (i, p) in px.chunks(3).enumerate() {
            let q = (want.data[i].clamp(0.0, 1.0) * 65535.0).round() as u16;
            assert_eq!(p, &[q, q, q], "pixel {i}");
        }
    }

    /// The DNG this module writes is a file the decoder reads: three
    /// channels a pixel and no mosaic, with the levels, the balance and
    /// the matrix that were written, and a name without its padding. It
    /// develops without a separation, and the plate of its channels is the
    /// one that was written, to the file's 16 bits.
    #[cfg(feature = "decode-rawler")]
    #[test]
    fn the_dng_comes_back_as_three_channels() {
        use crate::decode::{RawlerDecoder, SensorKind};
        use crate::ingest::WhiteBalance;
        use crate::pipeline::{negative_from_frame, NegativeParams};
        use crate::plate::{PlateFilters, PlateParams, PlateSpace};

        let (w, h) = (48usize, 32usize);
        let wb = [2.0, 1.0, 1.5];
        // Three different pictures, each below the ceiling of its channel.
        let plane = |f: &dyn Fn(usize, usize) -> f64| {
            let mut p = Plane::zeros(w, h);
            for y in 0..h {
                for x in 0..w {
                    p.set(x, y, f(x, y));
                }
            }
            p
        };
        let r = plane(&|x, y| 0.05 + 0.8 * (x + y) as f64 / (w + h) as f64);
        let g = plane(&|x, _| 0.1 + 0.7 * x as f64 / w as f64);
        let b = plane(&|_, y| 0.9 - 0.8 * y as f64 / h as f64);
        let m = [[0.7, 0.2, 0.1], [-0.3, 1.1, 0.2], [0.05, -0.1, 0.9]];
        let meta = DngMeta {
            make: "Mimizan",
            model: "Test",
            xyz_to_cam: m,
            illuminant: Some(21),
            wb,
            description: "{}",
        };
        let path = tmp("back.dng");
        write_dng(&path, [&r, &g, &b], &Framing::upright(1), &meta).unwrap();

        let frame = RawlerDecoder.decode(&path).unwrap();
        assert_eq!(frame.kind, SensorKind::Rgb);
        assert_eq!((frame.width, frame.height, frame.orientation), (w, h, 1));
        assert_eq!(frame.data.len(), 3 * w * h);
        assert_eq!((frame.black_tile, frame.white_rgb), ([0.0; 4], [65535.0; 3]));
        // "Test" was written with a space behind it.
        assert_eq!((frame.make.as_str(), frame.model.as_str()), ("Mimizan", "Test"));
        let shot = frame.wb_as_shot.expect("the neutral is the balance");
        for (a, b) in shot.iter().zip(wb) {
            assert!((a / shot[1] - b).abs() < 1e-4, "{shot:?}");
        }
        let got = frame.xyz_to_cam.expect("the matrix");
        for (a, b) in got.iter().flatten().zip(m.iter().flatten()) {
            assert!((a - b).abs() < 1e-4, "{got:?}");
        }
        for (i, plane) in [&r, &g, &b].into_iter().enumerate() {
            for (x, y) in [(0, 0), (17, 5), (w - 1, h - 1)] {
                let want = (plane.at(x, y) / wb[i] * 65535.0).round();
                assert_eq!(frame.rgb_at(x, y)[i], want, "channel {i} at {x},{y}");
            }
        }

        let params = NegativeParams {
            plate: Some(PlateParams { filters: PlateFilters::Channels, space: PlateSpace::Srgb }),
            ..NegativeParams::default()
        };
        assert_eq!(params.ingest.wb, WhiteBalance::AsShot);
        let n = negative_from_frame(&frame, &params, 0).unwrap();
        assert_eq!(n.info.phase, None);
        assert_eq!((n.plane.width, n.plane.height), (w, 3 * h));
        // Half a 16-bit step of the unbalanced sample, times the balance,
        // and the rationals of the neutral.
        for (i, plane) in [&b, &g, &r].into_iter().enumerate() {
            for y in 0..h {
                for x in 0..w {
                    let (got, want) = (n.plane.at(x, i * h + y), plane.at(x, y));
                    assert!((got - want).abs() < 2.0 / 65535.0, "frame {i} at {x},{y}: {got} vs {want}");
                }
            }
        }
        std::fs::remove_file(&path).ok();
    }

    /// No matrix, no DNG; a bad multiplier is refused; mismatched planes
    /// are refused.
    #[test]
    fn dng_refuses_what_it_cannot_describe() {
        let p = ramp(4, 4, 1.0);
        let m = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let bad = DngMeta {
            make: "",
            model: "",
            xyz_to_cam: m,
            illuminant: None,
            wb: [0.0, 1.0, 1.0],
            description: "",
        };
        assert!(write_dng(&tmp("bad.dng"), [&p, &p, &p], &Framing::upright(1), &bad).is_err());
        let ok = DngMeta { wb: [1.0; 3], ..bad };
        let q = ramp(4, 3, 1.0);
        assert!(write_dng(&tmp("bad2.dng"), [&p, &p, &q], &Framing::upright(1), &ok).is_err());
        let frame_without_matrix = crate::decode::RawFrame {
            make: String::new(),
            model: String::new(),
            clean_make: String::new(),
            clean_model: String::new(),
            width: 4,
            height: 4,
            bits: 12,
            kind: crate::decode::SensorKind::Mono,
            black_tile: [0.0; 4],
            white_rgb: [1.0; 3],
            crop: crate::decode::Rect { x: 0, y: 0, w: 4, h: 4 },
            orientation: 1,
            xyz_to_cam: None,
            illuminant: None,
            wb_as_shot: None,
            exposure: Default::default(),
            data: crate::decode::RawData::Integer(vec![0; 16]),
        };
        assert!(DngMeta::of(&frame_without_matrix, [1.0; 3], "").is_none());
    }

    /// The negative goes out upright and cut, linear, with its mask framed
    /// the same way beside it.
    #[test]
    fn negative_is_framed_with_its_mask() {
        let (w, h) = (8usize, 6usize);
        let plane = ramp(w, h, 1.0);
        let mask = Plane::from_vec(w, h, (0..w * h).map(|i| if i % 2 == 0 { 1.0 } else { 0.5 }).collect());
        let path = tmp("neg.tif");
        let crop = Some(CropRect { x: 2, y: 1, w: 3, h: 4 });
        let framing = Framing { crop, ..Framing::upright(8) };
        let got =
            write_negative(&path, &plane, Some(&mask), &framing, 1.0, r#"{"stage":"negative"}"#).unwrap();
        assert_eq!(got, Written { width: 3, height: 4 });
        let read = crate::tiffin::read_gray(&path).unwrap();
        assert_eq!((read.plane.width, read.plane.height, read.orientation), (3, 4, 1));
        let want = framed(&plane, &framing, STRAIGHTEN_KERNEL);
        for (a, b) in read.plane.data.iter().zip(&want.data) {
            assert!((a - b).abs() < 1.0 / 65535.0, "{a} vs {b}");
        }
        let (mw, mh, bytes) = crate::tiffin::read_mask8(&sidecar_path(&path)).unwrap();
        assert_eq!((mw, mh), (3, 4));
        let wm = framed(&mask, &framing, MASK_KERNEL);
        for (a, b) in bytes.iter().zip(&wm.data) {
            assert_eq!(*a, (b * 255.0).round() as u8);
        }
    }

    /// With a straighten the file is the frame, then the crop on it: the
    /// crop's size, the mask the same size, a flag still a flag, and a
    /// flat picture still flat.
    #[test]
    fn negative_is_straightened_before_the_cut() {
        let (w, h) = (60usize, 40usize);
        let plane = Plane::from_vec(w, h, vec![0.25; w * h]);
        let mask = Plane::from_vec(w, h, vec![1.0; w * h]);
        let path = tmp("neg_turned.tif");
        let crop = Some(CropRect { x: 4, y: 3, w: 30, h: 20 });
        let framing = Framing { orientation: 6, angle: -4.0, crop, distortion: None, correct: false };
        let (fw, fh) = crate::straighten::frame_size(h, w, -4.0);
        assert!(fw < h && fh < w, "{fw}x{fh}");
        let got = write_negative(&path, &plane, Some(&mask), &framing, 1.0, "{}").unwrap();
        assert_eq!(got, Written { width: 30, height: 20 });
        let read = crate::tiffin::read_gray(&path).unwrap();
        for v in &read.plane.data {
            assert!((v - 0.25).abs() < 1.0 / 65535.0, "{v}");
        }
        let (mw, mh, bytes) = crate::tiffin::read_mask8(&sidecar_path(&path)).unwrap();
        assert_eq!((mw, mh), (30, 20));
        assert!(bytes.iter().all(|&b| b == 255));
        // Without a crop the file is the whole frame.
        let whole = Framing { crop: None, ..framing };
        let got = write_negative(&path, &plane, Some(&mask), &whole, 1.0, "{}").unwrap();
        assert_eq!(got, Written { width: fw, height: fh });
    }

    /// An upright picture with nothing to turn is the caller's plane.
    /// A crop is a window of that plane, not a copy of the whole.
    #[test]
    fn an_upright_picture_with_nothing_to_turn_is_borrowed() {
        let plane = ramp(8, 6, 1.0);
        let out = framed(&plane, &Framing::upright(1), STRAIGHTEN_KERNEL);
        assert!(matches!(out, Cow::Borrowed(_)));
        assert_eq!(out.data.as_ptr(), plane.data.as_ptr());
        let crop = CropRect { x: 1, y: 1, w: 3, h: 2 };
        let cut = framed(&plane, &Framing { crop: Some(crop), ..Framing::upright(1) }, STRAIGHTEN_KERNEL);
        assert!(matches!(cut, Cow::Owned(_)));
        assert_eq!(cut.data, window_plane(&plane, crop).data);
    }
}
