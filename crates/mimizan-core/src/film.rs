//! A film negative photographed on a light table, developed as what it
//! is: the negative the paper is exposed through.
//!
//! The camera measured the light the film lets through. Nothing is
//! inverted and no curve is drawn: the planes of the development stay
//! that light, through the separation, the mix and the enlargement, as
//! the light of an enlarger does, and the paper of `paper.rs` darkens
//! where more of it arrives ([`crate::paper::SplitGrade::film`]).
//!
//! One thing has to be known, the *clear film*: what the film's base and
//! fog let through, on the camera's three channels as a part of their
//! full scale ([`FilmBase`]). Two things follow from it.
//!
//! * The balance. The channels are balanced so that the clear film is
//!   neutral, `[b_G/b_R, 1, b_G/b_B]`, in place of the white balance: the
//!   lamp's colour and the film's own (the orange mask of a colour
//!   negative) leave with it. A black-and-white film is then neutral
//!   everywhere, its chrominance empty and its luminance at the sensor's
//!   full resolution.
//! * The scale. Every plane is divided by `b_G`, so the clear film is 1
//!   and a plane's value is the film's transmission above its base: 0.5
//!   is a density of 0.30. Light beside the film, a sprocket hole or the
//!   gap between two strips, stands above 1.
//!
//! The clear film is read from the frame ([`find_base`]) or from a place
//! the user points at, the rebate ([`base_at`]).
//!
//! The film is one of two kinds ([`FilmKind`]), and the user knows which.
//!
//! * A black-and-white film holds no colour. What the camera's channels
//!   still differ by is the lamp and their noise, so the chrominance is
//!   dropped: the negative is the luminance, whatever the mix.
//! * A colour negative holds three layers, and they are not developed to
//!   one contrast: seen through a camera's channels the red one is
//!   flatter than the green and the blue one steeper
//!   ([`LAYER_CONTRAST`]). A colour paper has three emulsions made for
//!   that. This paper has one, so the film is matched instead: each
//!   channel's density above the clear film is divided by its layer's
//!   contrast, and the three stand as one film of the green layer's. A
//!   grey of the scene is then a grey at every density, and a plate of
//!   the channels prints as a colour print with one pair of exposures.
//!   The plate of a colour negative is always that one, its three
//!   layers: a camera's matrix is made for the light of a scene.
//!
//! A negative is thin or dense, flat or hard, and the print's two
//! exposures answer that. The development measures the negative as a
//! darkroom analyser does ([`meter`]): its thinnest and its densest place,
//! the shadows and the highlights. The pair of exposures that prints
//! them as the paper's near-black and its first tone is
//! [`crate::paper::SplitGrade::metered`], a grade and a time, and a place
//! to start from like any other pair. Of a colour negative each of the
//! three frames is measured, and the lamps that lay them on one another
//! are [`lamps`].

use crate::decode::{RawFrame, Rect, SensorKind};
use crate::error::{Error, Result};
use crate::ingest::{check_crop, check_levels, even_crop, IngestParams};
use crate::plane::Plane;
use crate::separate::Separation;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Part of the frame's width and of its height, about the centre, in
/// which [`find_base`] looks: the rebate, the sprocket holes and the
/// holder lie outside it.
pub const BASE_WINDOW: f64 = 0.6;
/// The part of the window's blocks that lie under the level
/// [`find_base`] takes. The few above it are scratches through the
/// emulsion and pinholes.
pub const BASE_PART: f64 = 0.995;
/// Side of the blocks [`find_base`] averages, photosites. The grain and
/// the sensor's noise average out; a scratch a few photosites wide does
/// not lift a block.
const BLOCK: usize = 16;
/// Blocks the window should hold at least; a small frame is read in
/// smaller blocks.
const BLOCKS_WANTED: usize = 256;

/// Contrast of the three layers of a colour negative as a camera's red,
/// green and blue channels see them, green being 1: the density range
/// one scene leaves in each. Process C-41 is one process and the figures
/// are the film's: four films of three makers on four cameras, from 1997
/// to 2025, measured 0.83 to 0.86 and 1.17 to 1.25.
pub const LAYER_CONTRAST: [f64; 3] = [0.85, 1.0, 1.2];

/// What kind of negative the film is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilmKind {
    /// Silver: no colour in it.
    #[default]
    BlackAndWhite,
    /// A colour negative (C-41): three layers under an orange mask.
    Colour,
}

impl FilmKind {
    pub const ALL: [FilmKind; 2] = [FilmKind::BlackAndWhite, FilmKind::Colour];

    pub fn name(self) -> &'static str {
        match self {
            Self::BlackAndWhite => "black-and-white",
            Self::Colour => "colour",
        }
    }

    /// `black-and-white` (`bw`) or `colour` (`color`, `c41`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "black-and-white" | "bw" | "b&w" | "mono" => Some(Self::BlackAndWhite),
            "colour" | "color" | "c41" | "c-41" => Some(Self::Colour),
            _ => None,
        }
    }
}

/// The file is a photographed film negative. In a recipe:
/// `"film": {"kind": "black-and-white", "base": "auto"}`, or `colour`,
/// and the base measured as `[r, g, b]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Film {
    /// Black-and-white, unless the file says colour.
    #[serde(default)]
    pub kind: FilmKind,
    /// The clear film.
    #[serde(default, with = "base_in_file")]
    pub base: FilmBase,
}

/// Where the clear film's level comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FilmBase {
    /// Read from the frame: its thinnest place ([`find_base`]).
    #[default]
    Auto,
    /// Measured: the level of the clear film on the raw R, G and B
    /// channels, each a part of its full scale between black and white.
    /// On a monochrome sensor the three are one figure.
    Measured([f64; 3]),
}

mod base_in_file {
    use super::FilmBase;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum InFile {
        Named(String),
        Measured([f64; 3]),
    }

    pub fn serialize<S: Serializer>(base: &FilmBase, s: S) -> Result<S::Ok, S::Error> {
        match *base {
            FilmBase::Auto => InFile::Named("auto".into()),
            FilmBase::Measured(m) => InFile::Measured(m),
        }
        .serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<FilmBase, D::Error> {
        match InFile::deserialize(d)? {
            InFile::Measured(m) => Ok(FilmBase::Measured(m)),
            InFile::Named(name) if name == "auto" => Ok(FilmBase::Auto),
            InFile::Named(other) => {
                Err(serde::de::Error::custom(format!("film base '{other}' is not auto or [r, g, b]")))
            }
        }
    }
}

impl Film {
    pub fn validate(&self) -> Result<()> {
        if let FilmBase::Measured(m) = self.base {
            if m.iter().any(|v| !(v.is_finite() && *v > 0.0)) {
                return Err(Error::Invalid(format!("film base {m:?} must be three positive levels")));
            }
        }
        Ok(())
    }

    /// The clear film of this frame: the measured one, or the one the
    /// frame shows.
    pub fn resolve(&self, frame: &RawFrame, p: &IngestParams) -> Result<FilmInfo> {
        self.validate()?;
        let (base, source) = match self.base {
            FilmBase::Measured(base) => (base, "measured"),
            FilmBase::Auto => (find_base(frame, p)?, "auto"),
        };
        Ok(FilmInfo { kind: self.kind, base, source: source.into(), meter: Vec::new() })
    }
}

/// The film part of a negative's description: the clear film that was
/// used, where it came from, and what the picture on the film measures.
/// A negative that has it is printed as a film negative ([`described`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilmInfo {
    #[serde(default)]
    pub kind: FilmKind,
    /// Level of the clear film on the raw R, G and B channels.
    pub base: [f64; 3],
    /// `"auto"` or `"measured"`.
    pub source: String,
    /// The negative's thinnest and densest place ([`meter`]): one reading
    /// of a negative, three of a plate, its red, green and blue frame.
    /// Empty where nothing could be read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meter: Vec<Metering>,
}

/// What a darkroom analyser reads off a negative: the light its thinnest
/// and its densest place let through, the clear film being 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Metering {
    /// The thinnest place, the scene's deepest shadow.
    pub thin: f64,
    /// The densest place, the scene's lightest highlight.
    pub dense: f64,
}

impl Metering {
    /// Density of the densest place above the thinnest: the negative's
    /// range, what the paper's grade has to match.
    pub fn density_range(&self) -> f64 {
        (self.thin / self.dense).log10()
    }

    /// The middle of the two on the density scale.
    fn middle(&self) -> f64 {
        (self.thin * self.dense).sqrt()
    }
}

impl FilmInfo {
    /// The film part of a negative's description, when it has one that
    /// reads.
    pub fn from_description(description: Option<&serde_json::Value>) -> Option<Self> {
        serde_json::from_value(description?.get("film")?.clone()).ok()
    }

    /// The pair of exposures the negative measured for: of a plate, its
    /// green frame's. `None` where nothing was read.
    pub fn metered(&self) -> Option<crate::paper::SplitGrade> {
        let m = match self.meter.as_slice() {
            [one] => one,
            [_, green, _] => green,
            _ => return None,
        };
        Some(crate::paper::SplitGrade::metered(m.thin, m.dense))
    }

    /// The lamps a plate's three frames measured for ([`lamps`]). `None`
    /// of one negative.
    pub fn metered_lamps(&self) -> Option<[f64; 3]> {
        match self.meter.as_slice() {
            [r, g, b] => Some(lamps(&[*r, *g, *b])),
            _ => None,
        }
    }

    /// The balance under which the clear film is neutral, green at 1.
    pub fn balance(&self) -> [f64; 3] {
        let [r, g, b] = self.base;
        [g / r, 1.0, g / b]
    }

    /// Stops between the clear film on the green channel and the
    /// channel's full scale: what the exposure on the light table left
    /// unused, for the log.
    pub fn headroom_stops(&self) -> f64 {
        -self.base[1].log2()
    }

    /// Divide by the clear film's level, so that it is 1.
    pub fn lay(&self, plane: &mut Plane) {
        let k = 1.0 / self.base[1];
        plane.data.par_iter_mut().for_each(|v| *v *= k);
    }

    /// The separation of the film over its clear film, as its kind has
    /// it (the module doc). The three planes are divided by the clear
    /// film's level. A black-and-white film then loses its chrominance.
    /// A colour negative's channels, `G = L + C1`, `R = L − C1 + 2·C2`
    /// and `B = L − C1 − 2·C2`, are each raised to one over their
    /// layer's contrast and taken apart again the same way; the clear
    /// film stays 1 and green stays as it is.
    pub fn lay_separation(&self, sep: &mut Separation) {
        self.lay(&mut sep.lum);
        match self.kind {
            FilmKind::BlackAndWhite => {
                sep.c1.data.par_iter_mut().for_each(|v| *v = 0.0);
                sep.c2.data.par_iter_mut().for_each(|v| *v = 0.0);
            }
            FilmKind::Colour => {
                self.lay(&mut sep.c1);
                self.lay(&mut sep.c2);
                let (kr, kb) = (1.0 / LAYER_CONTRAST[0], 1.0 / LAYER_CONTRAST[2]);
                let w = sep.lum.width.max(1);
                sep.lum
                    .data
                    .par_chunks_mut(w)
                    .zip(sep.c1.data.par_chunks_mut(w))
                    .zip(sep.c2.data.par_chunks_mut(w))
                    .for_each(|((lum, c1), c2)| {
                        for ((l, c1), c2) in lum.iter_mut().zip(c1.iter_mut()).zip(c2.iter_mut()) {
                            let g = *l + *c1;
                            // No light is no light at any contrast.
                            let r = (*l - *c1 + 2.0 * *c2).max(0.0).powf(kr);
                            let b = (*l - *c1 - 2.0 * *c2).max(0.0).powf(kb);
                            *l = 0.25 * (r + 2.0 * g + b);
                            *c1 = 0.25 * (2.0 * g - r - b);
                            *c2 = 0.25 * (r - b);
                        }
                    });
            }
        }
    }
}

/// Does a negative's description say it is a film negative?
pub fn described(description: Option<&serde_json::Value>) -> bool {
    description.and_then(|d| d.get("film")).is_some_and(|f| !f.is_null())
}

/// The crop a reading works in, checked as [`crate::ingest::ingest`]
/// checks it.
fn reading_crop(frame: &RawFrame) -> Result<Rect> {
    let crop = match frame.kind {
        SensorKind::Bayer(_) => even_crop(frame.crop),
        _ => frame.crop,
    };
    check_crop(frame, crop)?;
    check_levels(frame)?;
    if crop.w < 2 || crop.h < 2 {
        return Err(Error::Invalid("the frame has no usable area".into()));
    }
    Ok(crop)
}

/// Sum and count of the unsaturated samples of each colour in a
/// rectangle, normalised between black and white, and the number of
/// saturated ones. A monochrome sensor fills all three alike.
fn read(frame: &RawFrame, sat_margin: f64, r: Rect) -> Result<([f64; 3], [usize; 3], usize)> {
    let (mut sum, mut cnt, mut clipped) = ([0.0f64; 3], [0usize; 3], 0usize);
    let odd = || Error::Invalid("a sensor sample is not a number".into());
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            match frame.kind {
                SensorKind::Rgb => {
                    let raw = frame.rgb_at(x, y);
                    if !raw.iter().all(|v| v.is_finite()) {
                        return Err(odd());
                    }
                    if (0..3).any(|c| raw[c] >= frame.white_rgb[c] * (1.0 - sat_margin)) {
                        clipped += 1;
                        continue;
                    }
                    for c in 0..3 {
                        let (black, white) = frame.channel_levels(c);
                        sum[c] += (raw[c] - black) / (white - black);
                        cnt[c] += 1;
                    }
                }
                kind => {
                    let raw = frame.data.get(y * frame.width + x);
                    let white = frame.white_at(x, y);
                    if !(raw.is_finite() && white.is_finite()) {
                        return Err(odd());
                    }
                    if raw >= white * (1.0 - sat_margin) {
                        clipped += 1;
                        continue;
                    }
                    let v = (raw - frame.black_at(x, y)) / (white - frame.black_at(x, y));
                    match kind {
                        SensorKind::Bayer(phase) => {
                            let c = phase.color_at(x, y) as usize;
                            sum[c] += v;
                            cnt[c] += 1;
                        }
                        _ => {
                            for c in 0..3 {
                                sum[c] += v;
                                cnt[c] += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok((sum, cnt, clipped))
}

/// The clear film, read from the frame: on each channel the level under
/// which [`BASE_PART`] of the blocks in the middle of the frame lie
/// ([`BASE_WINDOW`]), the thinnest place of the picture. A block with a
/// burnt-out photosite is bare light and is left out.
///
/// That place is the clear film when the picture has a shadow without
/// detail, or shows a piece of the rebate. A picture without one is
/// printed a little dark for it, as a first test strip may be, and the
/// exposure puts it right; [`base_at`] on the rebate is the measurement.
/// Bare light in the middle of the frame, a negative smaller than the
/// window, is taken for film: measure the rebate there.
pub fn find_base(frame: &RawFrame, p: &IngestParams) -> Result<[f64; 3]> {
    let crop = reading_crop(frame)?;
    let part = |side: usize| (((side as f64 * BASE_WINDOW) as usize) & !1).clamp(2, side & !1);
    let (w, h) = (part(crop.w), part(crop.h));
    // An even offset keeps the Bayer phase of the crop.
    let (x0, y0) = (crop.x + (((crop.w - w) / 2) & !1), crop.y + (((crop.h - h) / 2) & !1));
    let side =
        [BLOCK, 8, 4].into_iter().find(|n| (w / n) * (h / n) >= BLOCKS_WANTED).unwrap_or(2).min(w).min(h);
    let (nx, ny) = (w / side, h / side);
    let rows: Vec<Result<Vec<[f64; 3]>>> = (0..ny)
        .into_par_iter()
        .map(|by| {
            let mut row = Vec::with_capacity(nx);
            for bx in 0..nx {
                let block = Rect { x: x0 + bx * side, y: y0 + by * side, w: side, h: side };
                let (sum, cnt, clipped) = read(frame, p.sat_margin, block)?;
                if clipped == 0 && !cnt.contains(&0) {
                    row.push([sum[0] / cnt[0] as f64, sum[1] / cnt[1] as f64, sum[2] / cnt[2] as f64]);
                }
            }
            Ok(row)
        })
        .collect();
    let mut blocks: Vec<[f64; 3]> = Vec::with_capacity(nx * ny);
    for row in rows {
        blocks.extend(row?);
    }
    if blocks.is_empty() {
        return Err(Error::Invalid(
            "the middle of the frame is burnt out: there is no film to read the base from".into(),
        ));
    }
    let at = ((blocks.len() - 1) as f64 * BASE_PART).round() as usize;
    let mut base = [0.0f64; 3];
    for (c, level) in base.iter_mut().enumerate() {
        let mut v: Vec<f64> = blocks.iter().map(|b| b[c]).collect();
        // Every block mean is finite: `read` refused what is not.
        v.sort_unstable_by(|a, b| a.total_cmp(b));
        *level = v[at];
    }
    if !base.iter().all(|&b| b > 0.0) {
        return Err(Error::Invalid(
            "the frame is black: no light came through the film to read its base from".into(),
        ));
    }
    Ok(base)
}

/// The clear film, measured where the user points: the mean of the
/// unsaturated photosites of each colour in a window of the frame, `2·half`
/// wide and high about `centre` (frame coordinates) and pulled inside
/// the frame's crop. For the rebate, or the gap between two pictures. A
/// window that is burnt out, or black, is an error.
pub fn base_at(frame: &RawFrame, p: &IngestParams, centre: (usize, usize), half: usize) -> Result<[f64; 3]> {
    let crop = reading_crop(frame)?;
    let side = ((2 * half).max(2) & !1).min(crop.w & !1).min(crop.h & !1);
    let x0 = centre.0.saturating_sub(side / 2).clamp(crop.x, crop.x + crop.w - side);
    let y0 = centre.1.saturating_sub(side / 2).clamp(crop.y, crop.y + crop.h - side);
    let (sum, cnt, clipped) = read(frame, p.sat_margin, Rect { x: x0, y: y0, w: side, h: side })?;
    if cnt.contains(&0) {
        return Err(Error::Invalid(format!(
            "no unsaturated photosite of every colour in the {side}x{side} window ({clipped} clipped): \
             that is bare light, not film"
        )));
    }
    let base = [sum[0] / cnt[0] as f64, sum[1] / cnt[1] as f64, sum[2] / cnt[2] as f64];
    if !base.iter().all(|&b| b > 0.0) {
        return Err(Error::Invalid("that place is black: no light came through it".into()));
    }
    Ok(base)
}

/// The part of the metered blocks that are thinner than the thin place,
/// and the part that are denser than the dense one: a scratch, a grain
/// of dust, the sun.
pub const METER_PART: f64 = 0.01;
/// Side of the blocks [`meter`] averages, pixels: grain is not a tone.
const METER_BLOCK: usize = 8;

/// The window a reading is taken in: the one given (`x, y, w, h`, pulled
/// inside the plane), or the middle of the plane ([`BASE_WINDOW`]) where
/// the base was looked for.
fn meter_window(
    width: usize,
    height: usize,
    window: Option<(usize, usize, usize, usize)>,
) -> (usize, usize, usize, usize) {
    match window {
        Some((x, y, w, h)) => {
            let (x, y) = (x.min(width), y.min(height));
            (x, y, w.min(width - x), h.min(height - y))
        }
        None => {
            let part = |side: usize| ((side as f64 * BASE_WINDOW) as usize).clamp(side.min(1), side);
            let (w, h) = (part(width), part(height));
            ((width - w) / 2, (height - h) / 2, w, h)
        }
    }
}

/// The means of the blocks of a window, row by row. The side of a block
/// is [`METER_BLOCK`], or less in a window too small for
/// [`BLOCKS_WANTED`] of them.
fn block_means(plane: &Plane, (x0, y0, w, h): (usize, usize, usize, usize)) -> Vec<f64> {
    if w == 0 || h == 0 || x0 + w > plane.width || y0 + h > plane.height {
        return Vec::new();
    }
    let side = [METER_BLOCK, 4, 2].into_iter().find(|n| (w / n) * (h / n) >= BLOCKS_WANTED).unwrap_or(1);
    let (nx, ny) = (w / side, h / side);
    (0..ny)
        .into_par_iter()
        .flat_map_iter(|by| {
            (0..nx).map(move |bx| {
                let mut sum = 0.0;
                for y in y0 + by * side..y0 + (by + 1) * side {
                    sum += plane.row(y)[x0 + bx * side..x0 + (bx + 1) * side].iter().sum::<f64>();
                }
                sum / (side * side) as f64
            })
        })
        .collect()
}

/// The reading of a window's block means: the thin place is the level
/// under which all but [`METER_PART`] of the blocks lie, the dense one
/// the level above which all but that part lie.
fn reading(mut blocks: Vec<f64>) -> Option<Metering> {
    blocks.retain(|v| v.is_finite());
    if blocks.is_empty() {
        return None;
    }
    blocks.sort_unstable_by(|a, b| a.total_cmp(b));
    let at = |part: f64| blocks[((blocks.len() - 1) as f64 * part).round() as usize];
    let (dense, thin) = (at(METER_PART), at(1.0 - METER_PART));
    // A place that let no light through has no density to print from.
    (thin > 0.0).then(|| Metering { thin, dense: dense.max(thin * 1e-4) })
}

/// Read a developed film negative as an analyser does. `plane` holds the
/// film's transmission above its clear film; the reading is taken in
/// `window` (`x, y, w, h` in the plane), or in the middle of the plane
/// ([`BASE_WINDOW`]) where the base was looked for. `None` where the
/// window is empty or no light came through.
pub fn meter(plane: &Plane, window: Option<(usize, usize, usize, usize)>) -> Option<Metering> {
    reading(block_means(plane, meter_window(plane.width, plane.height, window)))
}

/// [`meter`] for the mix of a film's separation under the weights `w`
/// (`mix::mix`), without making that plane: a block's mean is linear in
/// the planes. What the negative of the monochrome process reads.
pub fn meter_mix(
    sep: &Separation,
    w: &crate::mix::Weights,
    window: Option<(usize, usize, usize, usize)>,
) -> Option<Metering> {
    let win = meter_window(sep.lum.width, sep.lum.height, window);
    let l = block_means(&sep.lum, win);
    let (k1, k2) = (w.g - w.r - w.b, 2.0 * (w.r - w.b));
    if k1 == 0.0 && k2 == 0.0 {
        return reading(l);
    }
    let (c1, c2) = (block_means(&sep.c1, win), block_means(&sep.c2, win));
    if l.len() != c1.len() || l.len() != c2.len() {
        return None;
    }
    reading(l.iter().zip(&c1).zip(&c2).map(|((l, c1), c2)| l + k1 * c1 + k2 * c2).collect())
}

/// [`meter`] for the three channels of a film's separation, red, green
/// and blue: what a plate of the channels would read in its three
/// frames, without making them. A block's mean is linear in the planes,
/// so the channels' means are those of `L`, `C1` and `C2` put together.
pub fn meter_channels(
    sep: &Separation,
    window: Option<(usize, usize, usize, usize)>,
) -> Option<[Metering; 3]> {
    let win = meter_window(sep.lum.width, sep.lum.height, window);
    let (l, c1, c2) = (block_means(&sep.lum, win), block_means(&sep.c1, win), block_means(&sep.c2, win));
    if l.len() != c1.len() || l.len() != c2.len() {
        return None;
    }
    let channel = |f: fn(f64, f64, f64) -> f64| {
        reading(l.iter().zip(&c1).zip(&c2).map(|((l, c1), c2)| f(*l, *c1, *c2)).collect())
    };
    Some([
        channel(|l, c1, c2| l - c1 + 2.0 * c2)?,
        channel(|l, c1, _| l + c1)?,
        channel(|l, c1, c2| l - c1 - 2.0 * c2)?,
    ])
}

/// [`meter`] for a plate's three frames stacked in one plane, blue,
/// green, red from the top (`plate.rs`): the readings in the order red,
/// green, blue. Empty unless all three read.
pub fn meter_plate(stacked: &Plane, frame_height: usize) -> Vec<Metering> {
    if frame_height == 0 || frame_height * 3 != stacked.height {
        return Vec::new();
    }
    let (x, y, w, h) = meter_window(stacked.width, frame_height, None);
    let frame = |i: usize| meter(stacked, Some((x, i * frame_height + y, w, h)));
    match (frame(2), frame(1), frame(0)) {
        (Some(r), Some(g), Some(b)) => vec![r, g, b],
        _ => Vec::new(),
    }
}

/// The lamps that lay a colour negative's three frames on one another:
/// the stops added to the red and to the blue positive so that the
/// middle of each frame's range prints where green's does. The layers of
/// a film are not exposed alike, by the light of the scene and by their
/// own speed, and the clear film does not say by how much; the picture
/// does. Green is the reference and stays 0. Within
/// ±[`crate::print::LAMP_LIMIT`], to a hundredth of a stop.
pub fn lamps(rgb: &[Metering; 3]) -> [f64; 3] {
    let green = rgb[1].middle();
    let lamp = |m: &Metering| {
        // A denser frame is a lighter scene: more stops on its positive
        // are fewer on its light.
        let stops = (m.middle() / green).log2() / crate::paper::NEGATIVE_GAMMA;
        let limit = crate::print::LAMP_LIMIT;
        if stops.is_finite() {
            // `+ 0.0`: a lamp of no stops is 0, not −0.
            (stops.clamp(-limit, limit) * 100.0).round() / 100.0 + 0.0
        } else {
            0.0
        }
    };
    [lamp(&rgb[0]), 0.0, lamp(&rgb[2])]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfa::{BayerPhase, Color};
    use crate::decode::RawData;
    use crate::paper::SplitGrade;
    use crate::pipeline::{negative_from_frame, NegativeParams};
    use crate::plate::{PlateFilters, PlateParams, PlateSpace};

    /// A strip of film in a holder on a light table, 240×160 photosites.
    /// The holder is black for 8 photosites from every edge. Inside it
    /// the film is clear, the rebate, with two sprocket holes of bare
    /// light in its upper edge. The picture, from 40 to 200 across and
    /// from 28 to 132 down, is eight bars of the densities [`BARS`]
    /// above the clear film, 20 photosites each; `layers` is each
    /// channel's contrast. The first bar is a shadow without detail.
    const LIGHT: [f64; 3] = [0.5, 0.9, 0.7];
    const BASE: [f64; 3] = [0.5, 0.35, 0.2];
    const BARS: [f64; 8] = [0.0, 0.15, 0.3, 0.45, 0.6, 0.9, 1.2, 1.5];
    const WHITE: f64 = 60000.0;
    const PHASE: BayerPhase = BayerPhase::RGGB;

    fn level(x: usize, y: usize, c: usize, layers: [f64; 3]) -> f64 {
        let holder = x < 8 || y < 8 || x >= 232 || y >= 152;
        let hole = (12..20).contains(&y) && ((60..68).contains(&x) || (160..168).contains(&x));
        let picture = (40..200).contains(&x) && (28..132).contains(&y);
        if holder {
            0.0
        } else if hole {
            LIGHT[c]
        } else if picture {
            LIGHT[c] * BASE[c] * 10f64.powf(-layers[c] * BARS[(x - 40) / 20])
        } else {
            LIGHT[c] * BASE[c]
        }
    }

    fn frame(kind: SensorKind, layers: [f64; 3]) -> RawFrame {
        let (w, h) = (240usize, 160usize);
        let site = |x: usize, y: usize, c: usize| (level(x, y, c, layers) * WHITE).round() as u16;
        let data: Vec<u16> = match kind {
            SensorKind::Bayer(phase) => {
                (0..w * h).map(|i| site(i % w, i / w, phase.color_at(i % w, i / w) as usize)).collect()
            }
            SensorKind::Rgb => (0..w * h).flat_map(|i| [0, 1, 2].map(|c| site(i % w, i / w, c))).collect(),
            // A sensor without a filter reads the green light here.
            SensorKind::Mono => (0..w * h).map(|i| site(i % w, i / w, Color::G as usize)).collect(),
        };
        RawFrame {
            make: String::new(),
            model: String::new(),
            clean_make: String::new(),
            clean_model: String::new(),
            width: w,
            height: h,
            bits: 16,
            kind,
            black_tile: [0.0; 4],
            white_rgb: [WHITE; 3],
            crop: Rect { x: 0, y: 0, w, h },
            orientation: 1,
            xyz_to_cam: None,
            illuminant: None,
            wb_as_shot: None,
            exposure: Default::default(),
            data: RawData::Integer(data),
        }
    }

    /// The middle of bar `i`, away from its edges.
    fn bar(i: usize) -> (usize, usize) {
        (40 + 20 * i + 10, 80)
    }

    fn clear_film() -> [f64; 3] {
        [LIGHT[0] * BASE[0], LIGHT[1] * BASE[1], LIGHT[2] * BASE[2]]
    }

    fn develop(frame: &RawFrame, film: Film, plate: bool, keep: bool) -> crate::pipeline::Negative {
        let p = NegativeParams {
            film: Some(film),
            // Asked for with the camera's matrix: a film takes the channels.
            plate: plate.then_some(PlateParams { filters: PlateFilters::Camera, space: PlateSpace::Srgb }),
            keep_separation: keep,
            ..NegativeParams::default()
        };
        negative_from_frame(frame, &p, 0).unwrap()
    }

    /// The clear film is found in the middle of the frame, where the
    /// picture has a place without density, and not in the sprocket
    /// holes, whose light is brighter than any film. The pipette on the
    /// rebate reads the same levels, on the holder nothing, and in a
    /// hole the bare light, which the user would see in the print.
    #[test]
    fn the_clear_film_is_found_and_measured() {
        let p = IngestParams::default();
        for kind in [SensorKind::Bayer(PHASE), SensorKind::Rgb] {
            let f = frame(kind, [1.0; 3]);
            let found = find_base(&f, &p).unwrap();
            let rebate = base_at(&f, &p, (120, 140), 4).unwrap();
            for c in 0..3 {
                assert!((found[c] / clear_film()[c] - 1.0).abs() < 1e-3, "{kind:?} {c}: {found:?}");
                assert!((rebate[c] / clear_film()[c] - 1.0).abs() < 1e-3, "{kind:?} {c}: {rebate:?}");
            }
            let hole = base_at(&f, &p, (64, 16), 3).unwrap();
            assert!((hole[1] / LIGHT[1] - 1.0).abs() < 1e-3, "{hole:?}");
            assert!(base_at(&f, &p, (3, 3), 2).is_err(), "the holder is black");
        }
        // A monochrome sensor has one level, said three times.
        let mono = find_base(&frame(SensorKind::Mono, [1.0; 3]), &p).unwrap();
        assert!((mono[0] / clear_film()[1] - 1.0).abs() < 1e-3 && mono[0] == mono[1] && mono[1] == mono[2]);
        // A frame of nothing but burnt-out light, and one of no light.
        let mut burnt = frame(SensorKind::Bayer(PHASE), [1.0; 3]);
        burnt.data = RawData::Integer(vec![WHITE as u16; 240 * 160]);
        assert!(find_base(&burnt, &p).unwrap_err().to_string().contains("burnt out"));
        assert!(base_at(&burnt, &p, (120, 80), 8).unwrap_err().to_string().contains("bare light"));
        let mut dark = frame(SensorKind::Bayer(PHASE), [1.0; 3]);
        dark.data = RawData::Integer(vec![0; 240 * 160]);
        assert!(find_base(&dark, &p).unwrap_err().to_string().contains("black"));
        // A measured base that lets no light through is refused.
        let film = Film { base: FilmBase::Measured([0.2, 0.0, 0.2]), ..Film::default() };
        assert!(film.resolve(&dark, &p).is_err());
    }

    /// A black-and-white film, on a mosaic, on three channels and on a
    /// sensor without a filter: the negative is the film's transmission
    /// above its clear film, `10^−D` in every bar, whatever the lamp's
    /// colour and the film's own. The kept separation has no colour. A
    /// sprocket hole stands above 1, and the range says so. The reading
    /// is the thinnest and the densest bar.
    #[test]
    fn a_black_and_white_film_is_its_transmission() {
        for kind in [SensorKind::Bayer(PHASE), SensorKind::Rgb, SensorKind::Mono] {
            let neg = develop(&frame(kind, [1.0; 3]), Film::default(), false, true);
            for (i, d) in BARS.iter().enumerate() {
                let (x, y) = bar(i);
                let n = neg.plane.at(x, y);
                assert!((n / 10f64.powf(-d) - 1.0).abs() < 5e-3, "{kind:?} bar {i}: {n}");
            }
            // Bare light is as much above the clear film as the film took
            // on each channel, and the negative is the luminance of that.
            // The hole is small, and the demosaic rounds it.
            let hole = neg.plane.at(64, 16);
            let light = match kind {
                SensorKind::Mono => 1.0 / BASE[1],
                _ => (1.0 / BASE[0] + 2.0 / BASE[1] + 1.0 / BASE[2]) / 4.0,
            };
            assert!((hole / light - 1.0).abs() < 0.05, "{kind:?}: {hole} for {light}");
            assert!(neg.info.range >= hole);
            match (&neg.separation, kind) {
                (None, SensorKind::Mono) => {}
                (Some(sep), _) => {
                    assert!(sep.c1.data.iter().chain(&sep.c2.data).all(|&v| v == 0.0), "{kind:?}");
                    assert_eq!(sep.lum.data, neg.plane.data, "{kind:?}: the mix is the luminance");
                }
                (None, _) => panic!("{kind:?}: the separation was to be kept"),
            }
            let film = neg.info.film.as_ref().unwrap();
            assert_eq!((film.kind, film.source.as_str()), (FilmKind::BlackAndWhite, "auto"));
            let [m] = film.meter.as_slice() else { panic!("one reading of a negative") };
            assert!((m.thin - 1.0).abs() < 5e-3 && (m.dense / 10f64.powf(-1.5) - 1.0).abs() < 5e-3, "{m:?}");
            assert!((m.density_range() - 1.5).abs() < 5e-3);
            // The description carries it, and reads back.
            let json = serde_json::to_value(&neg.info).unwrap();
            assert!(described(Some(&json)));
            assert_eq!(FilmInfo::from_description(Some(&json)).as_ref(), Some(film));
        }
        // Without a film nothing of this is in the description.
        let scene =
            negative_from_frame(&frame(SensorKind::Bayer(PHASE), [1.0; 3]), &Default::default(), 0).unwrap();
        let json = serde_json::to_value(&scene.info).unwrap();
        assert!(json.get("film").is_none() && !described(Some(&json)) && !described(None));
        assert_eq!(FilmInfo::from_description(Some(&json)), None);
    }

    /// A colour negative's three layers have three contrasts. Developed
    /// as colour, a grey scale of the scene is grey in every bar: the
    /// three frames of its plate are one, the green layer's. The plate
    /// is the channels, whatever filters were asked for. Developed as
    /// black-and-white the same frame would cross, thin in red and dense
    /// in blue.
    #[test]
    fn a_colour_negative_is_matched_layer_by_layer() {
        let colour = Film { kind: FilmKind::Colour, ..Film::default() };
        for kind in [SensorKind::Bayer(PHASE), SensorKind::Rgb] {
            let f = frame(kind, LAYER_CONTRAST);
            let neg = develop(&f, colour, true, false);
            let plate = neg.info.plate.clone().unwrap();
            assert_eq!(plate.filters, PlateFilters::Channels);
            let [r, g, b] = crate::plate::split(&neg.plane, &plate).unwrap();
            for (i, d) in BARS.iter().enumerate() {
                let (x, y) = bar(i);
                for (name, p) in [("red", &r), ("green", &g), ("blue", &b)] {
                    let n = p.at(x, y);
                    assert!((n / 10f64.powf(-d) - 1.0).abs() < 0.01, "{kind:?} {name} bar {i}: {n}");
                }
            }
            // Three readings, alike, and no lamp to set.
            let film = neg.info.film.as_ref().unwrap();
            let [mr, mg, mb] = film.meter.as_slice() else { panic!("three readings of a plate") };
            // The bars have edges no lens draws, and the demosaic rings
            // at them; the reading takes those blocks in.
            for m in [mr, mg, mb] {
                assert!((m.density_range() - 1.5).abs() < 0.04, "{kind:?}: {m:?}");
            }
            let lamps = film.metered_lamps().unwrap();
            match kind {
                SensorKind::Rgb => assert_eq!(lamps, [0.0; 3]),
                _ => assert!(lamps[1] == 0.0 && lamps.iter().all(|l| l.abs() <= 0.1), "{lamps:?}"),
            }
            assert!(lamps.iter().all(|l| l.is_sign_positive() || *l != 0.0), "{lamps:?}");
            assert_eq!(film.metered(), Some(SplitGrade::metered(mg.thin, mg.dense)));
            // The separation of the same film reads as its plate does.
            let kept = develop(&f, colour, false, true);
            let sep = kept.separation.as_ref().unwrap();
            let rgb = meter_channels(sep, None).unwrap();
            for (a, b) in rgb.iter().zip([mr, mg, mb]) {
                assert!((a.thin / b.thin - 1.0).abs() < 1e-9 && (a.dense / b.dense - 1.0).abs() < 1e-9);
            }
            // Its mix reads as the negative made of it, under any weights,
            // and in a window as that window of the negative: the last
            // four bars alone are a denser and a flatter negative.
            let [m] = kept.info.film.as_ref().unwrap().meter.as_slice() else { panic!("one reading") };
            let native = crate::mix::Weights::default();
            let mixed = meter_mix(sep, &native, None).unwrap();
            assert!((mixed.thin / m.thin - 1.0).abs() < 1e-9 && (mixed.dense / m.dense - 1.0).abs() < 1e-9);
            let red = crate::mix::Weights { r: 1.0, g: 0.0, b: 0.0 };
            let (a, b) = (meter_mix(sep, &red, None).unwrap(), rgb[0]);
            assert!((a.thin / b.thin - 1.0).abs() < 1e-9 && (a.dense / b.dense - 1.0).abs() < 1e-9);
            let window = Some((124, 40, 72, 80));
            let part = meter_mix(sep, &native, window).unwrap();
            assert_eq!(Some(part), meter(&crate::mix::mix(sep, &native), window));
            assert!((part.thin / 10f64.powf(-0.6) - 1.0).abs() < 0.02, "{part:?}");
            assert!((part.density_range() - 0.9).abs() < 0.04, "{part:?}");
            // As black-and-white the layers are left as they are.
            let crossed = develop(&f, Film::default(), false, false);
            let (x, y) = bar(7);
            let mean = (10f64.powf(-1.5 * 0.85) + 2.0 * 10f64.powf(-1.5) + 10f64.powf(-1.5 * 1.2)) / 4.0;
            assert!((crossed.plane.at(x, y) / mean - 1.0).abs() < 0.01);
        }
    }

    /// The lamps lay the middles of the three frames on green's: a frame
    /// a third of a density thinner all over is a scene that much darker
    /// in that colour, and its positive gets the stops the negative's
    /// gamma makes of it. Past the limit the lamp stays at the limit.
    #[test]
    fn the_lamps_lay_the_frames_on_one_another() {
        let green = Metering { thin: 0.9, dense: 0.05 };
        assert_eq!(lamps(&[green; 3]), [0.0; 3]);
        let thinner = Metering { thin: 0.9 * 2.0, dense: 0.05 * 2.0 };
        let denser = Metering { thin: 0.9 / 2.0, dense: 0.05 / 2.0 };
        let l = lamps(&[thinner, green, denser]);
        let stops = ((1.0 / crate::paper::NEGATIVE_GAMMA) * 100.0f64).round() / 100.0;
        assert_eq!(l, [stops, 0.0, -stops]);
        // The lamp undoes the difference: the frame times its gain is green.
        let gain = SplitGrade::default().on_film(true).print_curve().gain(l[0]);
        assert!((thinner.thin * gain / green.thin - 1.0).abs() < 0.01);
        let far = Metering { thin: 0.9 * 64.0, dense: 0.05 * 64.0 };
        assert_eq!(lamps(&[far, green, green])[0], crate::print::LAMP_LIMIT);
    }

    /// The reading is taken in the middle of the plane, or in the window
    /// given, and leaves out a hundredth at either end.
    #[test]
    fn the_meter_reads_the_middle() {
        // A plane of 0.5 with a thin corner outside the middle.
        let mut p = Plane::from_vec(200, 100, vec![0.5; 200 * 100]);
        for y in 0..8 {
            p.row_mut(y)[..8].fill(4.0);
        }
        assert_eq!(meter(&p, None), Some(Metering { thin: 0.5, dense: 0.5 }));
        let all = meter(&p, Some((0, 0, 200, 100))).unwrap();
        assert_eq!(all, Metering { thin: 0.5, dense: 0.5 }, "one block of three hundred is a scratch");
        assert_eq!(meter(&p, Some((0, 0, 8, 8))), Some(Metering { thin: 4.0, dense: 4.0 }));
        assert_eq!(meter(&p, Some((500, 0, 10, 10))), None);
        assert_eq!(meter(&Plane::zeros(40, 40), None), None, "no light, no reading");
        assert_eq!(meter(&Plane::zeros(0, 0), None), None);
        // A plate that is not three frames has no reading.
        assert!(meter_plate(&p, 30).is_empty());
        let plate = Plane::from_vec(40, 120, (0..40 * 120).map(|i| [0.2, 0.4, 0.8][i / (40 * 40)]).collect());
        let rgb = meter_plate(&plate, 40);
        assert_eq!(rgb.iter().map(|m| m.thin).collect::<Vec<_>>(), [0.8, 0.4, 0.2], "red, green, blue");
    }
}
