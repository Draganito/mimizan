//! Negative -> print file: the one pass.
//! Upright -> straighten -> crop window -> size -> place -> [burns ->] curve ->
//! [Richardson–Lucy ->] USM -> peak on the picture -> black edge -> white border ->
//! one quantisation ->
//! file. The mix already happened when the negative was written. Everything
//! the pass does is in the [`Recipe`]; [`PrintParams`] adds what is not a
//! print decision (viewing model constant, sidecar use).

use crate::burn::{Field, Stroke};
use crate::deconv::{richardson_lucy, DECONV_ITERATIONS};
use crate::error::{Error, Result};
use crate::icc::GrayTrc;
use crate::plane::Plane;
use crate::recipe::{CropRect, Recipe, Sharpen};
use crate::resize::{
    enlargement_scale, enlargement_sigma, fit_dims, resize_rect, resize_with, PixelRect, PlaneWindow,
    ResampleKernel,
};
use crate::tiffin::{read_mask8, read_negative};
use crate::tiffout::TiffMeta;
use crate::usm::{kernel_radius, radius_px, unsharp, USM_K};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tracing::{info, warn};

/// Output size: a physical print (a paper box the picture is fitted into).
/// An enum with one variant so the recipe JSON (`{"physical":{...}}`)
/// stays what it was.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintSize {
    Physical { width_in: f64, height_in: f64 },
}

impl PrintSize {
    /// `"30x40cm"`, `"12x16in"`, `"8.5x11in"`.
    pub fn parse(s: &str) -> Result<Self> {
        let t = s.trim().to_ascii_lowercase();
        let (num, unit) = if let Some(n) = t.strip_suffix("cm") {
            (n, 2.54)
        } else if let Some(n) = t.strip_suffix("mm") {
            (n, 25.4)
        } else if let Some(n) = t.strip_suffix("in") {
            (n, 1.0)
        } else {
            return Err(Error::Invalid(format!("size '{s}' needs a unit: cm, mm or in")));
        };
        let parts: Vec<&str> = num.split('x').collect();
        if parts.len() != 2 {
            return Err(Error::Invalid(format!("size '{s}' must be WxH<unit>")));
        }
        let p =
            |v: &str| v.trim().parse::<f64>().map_err(|_| Error::Invalid(format!("size '{s}': bad number")));
        let (w, h) = (p(parts[0])? / unit, p(parts[1])? / unit);
        let size = Self::Physical { width_in: w, height_in: h };
        size.validate()?;
        Ok(size)
    }

    /// Both sides finite, positive and at most [`SIZE_MAX_IN`] inches.
    pub fn validate(&self) -> Result<()> {
        let Self::Physical { width_in, height_in } = *self;
        let ok = |v: f64| v.is_finite() && v > 0.0 && v <= SIZE_MAX_IN;
        if !(ok(width_in) && ok(height_in)) {
            return Err(Error::Invalid(format!(
                "size {width_in}x{height_in} in must be positive and at most {SIZE_MAX_IN} in a side"
            )));
        }
        Ok(())
    }

    /// Bounding box in pixels.
    pub fn pixels(&self, dpi: f64) -> (usize, usize) {
        let Self::Physical { width_in, height_in } = *self;
        ((width_in * dpi).round().max(1.0) as usize, (height_in * dpi).round().max(1.0) as usize)
    }
}

/// Longest side a print size may have, inches (10 m).
pub const SIZE_MAX_IN: f64 = 400.0;

/// What the print pass needs besides the recipe: the viewing model's
/// constant and distance (recorded in the description, not applied to a
/// pixel) and whether the mask sidecar may restrict the USM.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintParams {
    /// Every print decision.
    pub recipe: Recipe,
    /// Arc-minute constant of the viewing model (`usm.rs`). Only
    /// `usm_radius_px` in the description comes from it.
    pub usm_k: f64,
    /// Viewing distance for that radius, mm. `None` = print diagonal.
    pub viewing_distance_mm: Option<f64>,
    /// Use the `.mask.tif` sidecar to restrict USM.
    pub use_mask: bool,
    /// The three lamps of the projector, for a plate: stops of exposure
    /// added to the red, green and blue positive on top of the recipe's
    /// placing. The only colour control there is; zero for a negative.
    pub lamps: [f64; 3],
    /// Distortion profile of the negative, when one is known. Applied
    /// only when the recipe asks (`Develop::distortion`).
    pub distortion: Option<crate::distortion::Profile>,
    /// TIFF orientation of the plane the loupe reads. The full print
    /// takes the orientation from [`PrintSource`]; the loupe of a
    /// corrected picture reads the sensor plane, so it needs this.
    pub orientation: u16,
}

impl Default for PrintParams {
    fn default() -> Self {
        Self {
            recipe: Recipe::default(),
            usm_k: USM_K,
            viewing_distance_mm: None,
            use_mask: true,
            lamps: [0.0; 3],
            distortion: None,
            orientation: 1,
        }
    }
}

/// Lamps stay within this many stops of the placing.
pub const LAMP_LIMIT: f64 = 2.0;

impl PrintParams {
    /// USM consults the mask. Deconvolution does not: it runs on the whole
    /// picture, and USM may follow it. This is what the recipe asks for;
    /// whether a USM actually runs depends on the layout
    /// ([`Self::usm_runs`]).
    pub fn sharpens(&self) -> bool {
        self.recipe.sharpen.uses_mask()
    }

    /// The USM runs for this layout: the amount is above zero and the
    /// enlargement left a blur. Native size, a reduction and the Area
    /// kernel have none, so the mask is not read and the description does
    /// not say a USM was masked.
    pub fn usm_runs(&self, lay: &Layout) -> bool {
        self.recipe.sharpen.usm_amount() > 0.0 && lay.resample_sigma_px > 0.0
    }
}

/// The print's `ImageDescription`: what was printed, from what, and how.
#[derive(Clone, Debug, Serialize)]
pub struct PrintInfo {
    /// Crate version that wrote the file.
    pub mimizan: &'static str,
    /// Always `"print"`.
    pub stage: &'static str,
    /// The negative's file name.
    pub source: String,
    /// The negative's own description, when it parsed as JSON.
    pub source_description: Option<serde_json::Value>,
    /// Name of the tone (paper or look).
    pub look: String,
    /// The curve of the embedded ICC profile: `"gamma22"` or `"none"` as
    /// the print is encoded, `"srgb"` in a file written on the sRGB curve
    /// (`write_as`).
    pub look_encoding: String,
    /// Output file size, pixels.
    pub width: usize,
    pub height: usize,
    pub dpi: f64,
    /// TIFF orientation of the negative that was applied; the file is upright.
    pub orientation_applied: u16,
    /// The recipe this pass ran (Zonensystem paper, section 11): place,
    /// curve, kernel, size, border, sharpening mode.
    pub recipe: Recipe,
    /// White border asked for, pixels on each side, when there is one. The
    /// least paper; a sheet whose ratio is not the picture's has more on
    /// two sides (`picture_x`, `picture_y` say where the picture sits).
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub border_px: usize,
    /// Black edge in pixels on each side, directly around the picture.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub black_px: usize,
    /// The picture's top-left corner on the sheet, pixels. Each coordinate
    /// is omitted when it is zero, so a picture that is the whole file has
    /// neither.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub picture_x: usize,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub picture_y: usize,
    /// USM amount of the sharpening mode, 0 when none.
    pub usm_amount: f64,
    /// One arc minute at the viewing distance, in print pixels. Recorded
    /// only: sharpening uses [`Self::resample_sigma_px`].
    pub usm_radius_px: f64,
    /// Gaussian σ of the enlargement, in print pixels. Zero at native size,
    /// when shrinking, and for the Area kernel, which adds no blur of its
    /// own. USM and Richardson–Lucy use this.
    pub resample_sigma_px: f64,
    /// A mask sidecar restricted the USM.
    pub usm_masked: bool,
    /// Richardson–Lucy iterations when that path ran; omitted when it did not.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub deconvolution_iterations: u32,
    /// Wall time of the pass, milliseconds.
    pub ms: u128,
    /// Present when the source was a three-colour plate: the filter set it
    /// was taken with, the primaries it is projected through, the lamps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<PlatePrintInfo>,
}

/// The plate part of a print's description.
#[derive(Clone, Debug, Serialize)]
pub struct PlatePrintInfo {
    pub filters: crate::plate::PlateFilters,
    pub space: crate::plate::PlateSpace,
    /// Stops added to the red, green and blue positive.
    pub lamps: [f64; 3],
}

/// The green and blue positives of a plate print; the red one is
/// [`PrintOutput::plane`].
pub struct PlateSheet {
    pub green: Plane,
    pub blue: Plane,
    pub space: crate::plate::PlateSpace,
}

impl PlateSheet {
    /// The three positives as `[red, green, blue]`.
    pub fn rgb<'a>(&'a self, red: &'a Plane) -> [&'a Plane; 3] {
        [red, &self.green, &self.blue]
    }
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

/// Apply a TIFF orientation (1..=8) to the pixels so the result is upright.
/// Upright (1) and unknown values copy the plane.
pub fn orient(p: &Plane, orientation: u16) -> Plane {
    let (w, h) = (p.width, p.height);
    if !(2..=8).contains(&orientation) || w == 0 || h == 0 {
        return p.clone();
    }
    let swap = matches!(orientation, 5..=8);
    let (ow, oh) = if swap { (h, w) } else { (w, h) };
    let mut out = Plane::zeros(ow, oh);
    out.data.par_chunks_mut(ow).enumerate().for_each(|(oy, row)| {
        for (ox, o) in row.iter_mut().enumerate() {
            // Map output (ox, oy) back to source (sx, sy).
            let (sx, sy) = match orientation {
                2 => (w - 1 - ox, oy),
                3 => (w - 1 - ox, h - 1 - oy),
                4 => (ox, h - 1 - oy),
                5 => (oy, ox),
                6 => (oy, h - 1 - ox),
                7 => (w - 1 - oy, h - 1 - ox),
                8 => (w - 1 - oy, ox),
                _ => (ox, oy),
            };
            *o = p.at(sx, sy);
        }
    });
    out
}

/// Where source pixel (`sx`, `sy`) of a `w` x `h` plane lands after
/// `orient(_, orientation)`: the inverse of the lookup inside `orient`,
/// kept to test it.
#[cfg(test)]
fn upright_pixel(orientation: u16, w: usize, h: usize, sx: usize, sy: usize) -> (usize, usize) {
    match orientation {
        2 => (w - 1 - sx, sy),
        3 => (w - 1 - sx, h - 1 - sy),
        4 => (sx, h - 1 - sy),
        5 => (sy, sx),
        6 => (h - 1 - sy, sx),
        7 => (h - 1 - sy, w - 1 - sx),
        8 => (sy, w - 1 - sx),
        _ => (sx, sy),
    }
}

/// The orientation that equals `orientation` followed by a 90° clockwise
/// turn, i.e. `orient(orient(p, o), 6) == orient(p, rotate_cw(o))`.
/// Unknown (0) is treated as upright.
pub fn rotate_cw(orientation: u16) -> u16 {
    match orientation {
        1 | 0 => 6,
        6 => 3,
        3 => 8,
        8 => 1,
        2 => 7,
        7 => 4,
        4 => 5,
        5 => 2,
        o => o,
    }
}

/// `orientation` followed by `quarter_turns` clockwise 90° turns.
pub fn rotated(orientation: u16, quarter_turns: u8) -> u16 {
    (0..quarter_turns % 4).fold(orientation, |o, _| rotate_cw(o))
}

/// Rotate an 8-bit image 90° clockwise `quarter_turns` times; returns the
/// new (width, height, pixels). Kept to test `rotate_cw` against `orient`.
#[cfg(test)]
fn rotate_gray8_cw(w: usize, h: usize, g: &[u8], quarter_turns: u8) -> (usize, usize, Vec<u8>) {
    assert_eq!(g.len(), w * h);
    let k = quarter_turns % 4;
    if k == 0 {
        return (w, h, g.to_vec());
    }
    let (ow, oh) = if k % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; ow * oh];
    for (oy, row) in out.chunks_mut(ow.max(1)).enumerate() {
        for (ox, o) in row.iter_mut().enumerate() {
            let (sx, sy) = match k {
                1 => (oy, h - 1 - ox),
                2 => (w - 1 - ox, h - 1 - oy),
                _ => (w - 1 - oy, ox),
            };
            *o = g[sy * w + sx];
        }
    }
    (ow, oh, out)
}

/// `<negative stem>.mask.tif` next to the negative: where the mask is
/// written and where the print looks for it.
pub fn sidecar_path(neg: &Path) -> PathBuf {
    let mut name = neg.file_stem().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    name.push(".mask.tif");
    neg.with_file_name(name)
}

/// The rendered sheet and its description.
pub struct PrintOutput {
    /// Print values in [0, 1], not yet quantised. For a plate, the red
    /// positive; the other two are in `plate`.
    pub plane: Plane,
    pub info: PrintInfo,
    /// The green and blue positives when the source was a plate.
    pub plate: Option<PlateSheet>,
}

/// Full print rendering in memory.
pub fn render(neg_path: &Path, p: &PrintParams) -> Result<PrintOutput> {
    render_within(neg_path, p, None)
}

/// `render`, refused before any print plane is allocated when
/// `memory_estimate` exceeds `budget` bytes. The caller knows the machine;
/// this crate does not.
pub fn render_within(neg_path: &Path, p: &PrintParams, budget: Option<u64>) -> Result<PrintOutput> {
    let t = Instant::now();
    // Scene values: the file's samples times the range it states.
    let neg = read_negative(neg_path)?;
    let src_desc = neg.description.as_deref().and_then(|d| serde_json::from_str::<serde_json::Value>(d).ok());
    warn_of_a_look_under_film(p, src_desc.as_ref());
    let plate_info = crate::plate::PlateInfo::from_description(src_desc.as_ref())?;
    // A plate is three frames stacked; the print works on one frame's size.
    let frames = match &plate_info {
        Some(pi) => Some(crate::plate::split(&neg.plane, pi)?),
        None => None,
    };
    let (fw, fh) = match &frames {
        Some(f) => (f[0].width, f[0].height),
        None => (neg.plane.width, neg.plane.height),
    };
    info!(
        "{} {}x{} {} bit, orientation {}",
        if plate_info.is_some() { "plate, each frame" } else { "negative" },
        fw,
        fh,
        neg.bits,
        neg.orientation
    );
    // The estimate is of the picture as it is printed, the recipe's 90°
    // turns carried out.
    let (turned, on_turned) = p.recipe.with_turns_applied(neg.orientation, fw, fh);
    let on_turned = PrintParams { recipe: on_turned, ..p.clone() };
    let need = if frames.is_some() {
        plate_memory_estimate(fw, fh, turned, &on_turned)
    } else {
        memory_estimate(fw, fh, turned, &on_turned)
    };
    info!("print holds about {} at its widest", memory_text(need));
    if p.recipe.sheet_needs_strips() {
        let (w, h) = p.recipe.size.map(|s| s.pixels(p.recipe.dpi)).unwrap_or((fw, fh));
        return Err(Error::Invalid(format!(
            "the sheet is {w}x{h} samples, above the {} a whole sheet may hold",
            crate::recipe::SHEET_MAX_PX
        )));
    }
    if let Some(limit) = budget {
        if need > limit {
            return Err(Error::Invalid(format!(
                "the print would hold about {} at once and the machine has {}; a smaller size or dpi",
                memory_text(need),
                memory_text(limit)
            )));
        }
    }

    let mut mask: Option<Plane> = None;
    // The same question `render_planes` asks: a USM that will not run
    // does not read the sidecar, and does not warn that it is missing.
    let lay = layout(fw, fh, turned, &on_turned);
    if p.use_mask && on_turned.usm_runs(&lay) {
        let sp = sidecar_path(neg_path);
        match read_mask8(&sp) {
            Ok((mw, mh, data)) if mw == fw && mh == fh => {
                let values: Vec<f64> = data.par_iter().map(|&v| f64::from(v) / 255.0).collect();
                match Plane::try_from_vec(mw, mh, values) {
                    Ok(m) => mask = Some(m),
                    Err(e) => warn!("mask sidecar {}: {e}; USM everywhere", sp.display()),
                }
            }
            Ok(_) => warn!("mask sidecar {} has the wrong size; USM everywhere", sp.display()),
            Err(e) => warn!("no mask sidecar {} ({e}); USM everywhere", sp.display()),
        }
    }

    let name = neg_path.display().to_string();
    let orientation = neg.orientation;
    let mut out = match (frames, plate_info) {
        (Some(frames), Some(pi)) => {
            // The stacked plane is not needed any more.
            drop(neg);
            let [r, g, b] = &frames;
            let sources = [r, g, b].map(|plane| PrintSource {
                plane,
                mask: mask.as_ref(),
                orientation,
                name: name.clone(),
                description: src_desc.clone(),
            });
            render_plate(sources, &pi, p)
        }
        _ => {
            let source = PrintSource {
                plane: &neg.plane,
                mask: mask.as_ref(),
                orientation: neg.orientation,
                name,
                description: src_desc,
            };
            render_planes(&source, p)
        }
    };
    out.info.ms = t.elapsed().as_millis();
    Ok(out)
}

/// The pass for a source whose description says it is a photographed
/// film negative (`film.rs`): the recipe's paper is exposed through it. A
/// recipe does not carry that; the negative does. Any other source
/// prints as the pass was given, and so does a look, which has no paper.
/// Every print goes through here ([`render_planes`], [`prepare_print`]),
/// so a pass cannot print a film as a scene, from a file or from memory.
fn under_film<'a>(
    p: &'a PrintParams,
    description: Option<&serde_json::Value>,
) -> std::borrow::Cow<'a, PrintParams> {
    if !crate::film::described(description) || p.recipe.curve.is_film() || p.recipe.curve.as_paper().is_none()
    {
        return std::borrow::Cow::Borrowed(p);
    }
    let mut q = p.clone();
    q.recipe.curve = q.recipe.curve.on_film(true);
    std::borrow::Cow::Owned(q)
}

/// Said once for a negative file: a look does not turn a film negative
/// into a print.
fn warn_of_a_look_under_film(p: &PrintParams, description: Option<&serde_json::Value>) {
    if crate::film::described(description) && p.recipe.curve.as_paper().is_none() {
        warn!("a film negative through a look stays a negative: a look has no paper to expose");
    }
}

/// The print of a negative file, written in strips. The same load and the
/// same mask as [`render_within`], without holding the sheet.
pub fn write_negative_in_strips(
    neg_path: &Path,
    p: &PrintParams,
    out_path: &Path,
    file: FileOptions,
) -> Result<PrintInfo> {
    let neg = read_negative(neg_path)?;
    let src_desc = neg.description.as_deref().and_then(|d| serde_json::from_str::<serde_json::Value>(d).ok());
    warn_of_a_look_under_film(p, src_desc.as_ref());
    let plate_info = crate::plate::PlateInfo::from_description(src_desc.as_ref())?;
    let frames = match &plate_info {
        Some(pi) => Some(crate::plate::split(&neg.plane, pi)?),
        None => None,
    };
    let (fw, fh) = match &frames {
        Some(f) => (f[0].width, f[0].height),
        None => (neg.plane.width, neg.plane.height),
    };
    let (turned, on_turned) = p.recipe.with_turns_applied(neg.orientation, fw, fh);
    let on_turned = PrintParams { recipe: on_turned, ..p.clone() };
    let mut mask: Option<Plane> = None;
    let lay = layout(fw, fh, turned, &on_turned);
    if p.use_mask && on_turned.usm_runs(&lay) {
        let sp = sidecar_path(neg_path);
        match read_mask8(&sp) {
            Ok((mw, mh, data)) if mw == fw && mh == fh => {
                let values: Vec<f64> = data.par_iter().map(|&v| f64::from(v) / 255.0).collect();
                match Plane::try_from_vec(mw, mh, values) {
                    Ok(m) => mask = Some(m),
                    Err(e) => warn!("mask sidecar {}: {e}; USM everywhere", sp.display()),
                }
            }
            Ok(_) => warn!("mask sidecar {} has the wrong size; USM everywhere", sp.display()),
            Err(e) => warn!("no mask sidecar {} ({e}); USM everywhere", sp.display()),
        }
    }
    let name = neg_path.display().to_string();
    let orientation = neg.orientation;
    match (frames, plate_info) {
        (Some(frames), Some(pi)) => {
            let [r, g, b] = &frames;
            let sources = [r, g, b].map(|plane| PrintSource {
                plane,
                mask: mask.as_ref(),
                orientation,
                name: name.clone(),
                description: src_desc.clone(),
            });
            write_plate_in_strips(sources, &pi, p, out_path, file)
        }
        _ => {
            let source = PrintSource {
                plane: &neg.plane,
                mask: mask.as_ref(),
                orientation,
                name,
                description: src_desc,
            };
            write_in_strips(&source, p, out_path, file)
        }
    }
}

/// The three positives of a plate: each frame through the same pass, the
/// same layout, the same paper and the same two exposures, plus its lamp.
/// `sources[i]` are red, green, blue and must agree in size and
/// orientation; `orientation` is read from the first.
pub fn render_plate(
    sources: [PrintSource<'_>; 3],
    pi: &crate::plate::PlateInfo,
    p: &PrintParams,
) -> PrintOutput {
    let t = Instant::now();
    let lamp = |c: usize| {
        let mut q = p.clone();
        q.recipe.place += p.lamps[c];
        q
    };
    let [red, green, blue] = sources;
    let mut r = render_planes(&red, &lamp(0));
    let g = render_planes(&green, &lamp(1));
    let b = render_planes(&blue, &lamp(2));
    if p.lamps.iter().any(|&l| l != 0.0) {
        info!("lamps R {:+.2} G {:+.2} B {:+.2} stops", p.lamps[0], p.lamps[1], p.lamps[2]);
    }
    // The red pass printed with its lamp on the placing. The print says
    // the recipe that was asked for, and the lamps beside it: a recipe
    // read back from the file must not carry the red lamp twice.
    r.info.recipe = p.recipe.clone();
    r.info.plate = Some(PlatePrintInfo { filters: pi.filters, space: pi.space, lamps: p.lamps });
    r.info.ms = t.elapsed().as_millis();
    r.plate = Some(PlateSheet { green: g.plane, blue: b.plane, space: pi.space });
    r
}

/// A negative already in memory (GUI session, or the file just read).
pub struct PrintSource<'a> {
    /// Linear luminance as stored in the negative, sensor orientation.
    pub plane: &'a Plane,
    /// Mask in [0,1], same size as `plane`; `None` = USM everywhere.
    pub mask: Option<&'a Plane>,
    /// TIFF orientation of `plane`, 1..=8.
    pub orientation: u16,
    /// File name for the description.
    pub name: String,
    /// The negative's own description, when it parsed as JSON.
    pub description: Option<serde_json::Value>,
}

/// Where the picture lands: its pixel size, its place on the sheet, the two
/// rings around it, the sheet itself, and the viewing model's numbers.
///
/// With a size, the sheet is that size, turned to the picture's
/// orientation; the picture is fitted into what the rings leave of it and
/// centred. The black edge lies directly around the picture. With a white
/// border, every other pixel is paper, and that paper is wider than
/// `border_px` on two sides where a uniform inset does not fill the sheet:
/// the border is the least paper, the sheet is the sheet. With no white
/// border the black edge is that whole margin, so the strip beyond
/// `black_px` is black and not paper. Without a size, the sheet is the
/// picture's pixels plus the rings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Picture size after the fit, pixels.
    pub image_w: usize,
    pub image_h: usize,
    /// The picture's top-left corner on the sheet, pixels.
    pub picture_x: usize,
    pub picture_y: usize,
    /// White paper asked for on each side, pixels; the least there is.
    pub border_px: usize,
    /// Black edge on each side, directly around the picture, pixels. Cut
    /// off where it would leave the sheet.
    pub black_px: usize,
    /// Output file size: the sheet.
    pub out_w: usize,
    pub out_h: usize,
    /// Viewing distance, mm (given, or the sheet diagonal).
    pub viewing_mm: f64,
    /// Long-side scale, destination / source. Above 1 when the picture is enlarged.
    pub enlargement: f64,
    /// Blur the resampler added, print pixels. Zero unless `enlargement > 1`
    /// with a kernel that blurs (the Area kernel holds pixels and adds none).
    pub resample_sigma_px: f64,
    /// One arc minute at `viewing_mm`, print pixels. Recorded, not applied.
    pub usm_radius_px: f64,
}

/// The crop window inside an upright image, or the whole image.
pub fn source_window(full_w: usize, full_h: usize, crop: Option<CropRect>) -> (usize, usize, usize, usize) {
    match crop {
        Some(c) => {
            let c = c.sanitized(full_w as u32, full_h as u32);
            (c.x as usize, c.y as usize, c.w as usize, c.h as usize)
        }
        None => (0, 0, full_w, full_h),
    }
}

/// Shift a full-image window into crop coordinates. The plane itself is
/// unchanged. A window that starts before the crop cannot be named in
/// crop coordinates and is refused: read from its first pixel it would be
/// another part of the picture.
fn window_frame<'a>(
    src: PlaneWindow<'a>,
    ox: usize,
    oy: usize,
    sw: usize,
    sh: usize,
) -> Result<PlaneWindow<'a>> {
    if src.origin_x < ox || src.origin_y < oy {
        return Err(Error::Invalid(format!(
            "the window starts at {},{} and the crop at {ox},{oy}",
            src.origin_x, src.origin_y
        )));
    }
    Ok(PlaneWindow {
        plane: src.plane,
        origin_x: src.origin_x - ox,
        origin_y: src.origin_y - oy,
        full_w: sw,
        full_h: sh,
    })
}

/// `p` cut down to the window, in the memory it already holds.
fn keep_window(p: Plane, c: CropRect) -> Plane {
    let c = c.sanitized(p.width as u32, p.height as u32);
    let (x, y, w, h) = (c.x as usize, c.y as usize, c.w as usize, c.h as usize);
    let from_w = p.width;
    let mut data = p.data;
    // A row never moves to a later place, so none is read after it was
    // written over.
    for row in 0..h {
        let from = (y + row) * from_w + x;
        data.copy_within(from..from + w, row * w);
    }
    data.truncate(w * h);
    data.shrink_to_fit();
    Plane::from_vec(w, h, data)
}

/// Copy the window out of `p`. `c` is already inside the plane.
pub fn window_plane(p: &Plane, c: CropRect) -> Plane {
    let c = c.sanitized(p.width as u32, p.height as u32);
    let (x, y, w, h) = (c.x as usize, c.y as usize, c.w as usize, c.h as usize);
    let mut out = Plane::zeros(w, h);
    for row in 0..h {
        out.row_mut(row).copy_from_slice(&p.row(y + row)[x..x + w]);
    }
    out
}

/// Layout for a negative of `w×h` (before orientation). The recipe's 90°
/// turns are not read here, nor by the functions that take a layout's
/// geometry beside it: they work on the turned picture, the orientation
/// and the recipe [`Recipe::with_turns_applied`] gives. With a size, the
/// file is that sheet, turned the picture's way; both rings are taken from
/// it before the fit, so the picture plus black plus white never exceeds
/// it, unless the frame alone is wider than the sheet, which leaves one
/// pixel of picture. The picture sits centred, so paper the ratio leaves
/// over lies evenly on two sides. With no size, the rings are added
/// outside the crop window and the picture pixels stay as they are.
pub fn layout(w: usize, h: usize, orientation: u16, p: &PrintParams) -> Layout {
    let r = &p.recipe;
    debug_assert!(r.quarter_turns.is_multiple_of(4), "the layout is of the turned picture");
    let (w, h) = if matches!(orientation, 5..=8) { (h, w) } else { (w, h) };
    // The straighten leaves the frame; the crop is a window on that. The
    // fit and the enlargement are measured from the crop window.
    let (w, h) = crate::straighten::frame_size(w, h, r.angle);
    let (_, _, w, h) = source_window(w, h, r.crop);
    let white = r.border_px();
    let black = r.black_px();
    let frame = white.saturating_add(black);
    let frame2 = frame.saturating_mul(2);
    let (image_w, image_h, out_w, out_h) = match r.size {
        Some(sz) => {
            let (bw, bh) = sz.pixels(r.dpi);
            // The sheet the picture's way, as `fit_dims` turns its box. A
            // square picture has no way and a square sheet no turn: both
            // stay as given.
            let (bw, bh) = if w != h && bw != bh && (w > h) != (bw > bh) { (bh, bw) } else { (bw, bh) };
            // A frame wider than the paper leaves one pixel of picture.
            let (iw, ih) = fit_dims(w, h, bw.saturating_sub(frame2).max(1), bh.saturating_sub(frame2).max(1));
            (iw, ih, bw.max(iw), bh.max(ih))
        }
        None => (w, h, w.saturating_add(frame2), h.saturating_add(frame2)),
    };
    let picture_x = (out_w - image_w) / 2;
    let picture_y = (out_h - image_h) / 2;
    let viewing_mm = p.viewing_distance_mm.unwrap_or_else(|| {
        let diag_in = ((out_w as f64 / r.dpi).powi(2) + (out_h as f64 / r.dpi).powi(2)).sqrt();
        diag_in * 25.4
    });
    let enlargement = enlargement_scale(w, h, image_w, image_h);
    let enlargement_px = enlargement_sigma(w, h, image_w, image_h, r.resample);
    Layout {
        image_w,
        image_h,
        picture_x,
        picture_y,
        border_px: white,
        black_px: black,
        out_w,
        out_h,
        viewing_mm,
        enlargement,
        resample_sigma_px: enlargement_px,
        usm_radius_px: radius_px(p.usm_k, viewing_mm, r.dpi),
    }
}

/// Bytes `render_planes` holds at its widest point for a negative of `w×h`
/// (before orientation): the live f64 planes of the stage that keeps the
/// most, plus the 16-bit copy the writer makes. The source plane the
/// caller already owns is not counted. When a USM runs, the mask walks
/// beside the picture through orient, crop and resize, and stays the
/// size of the picture: sharpening and the peak run on the picture, the
/// mask is let go, and the sheet is laid once after. The strokes are
/// counted once on top of that: the field is built after the resize and
/// kept through the tone, the sharpening, the peak and the sheet. A guide
/// for refusing an export the machine cannot hold, good to about a fifth;
/// the allocator and the order in which planes drop are what it does not see.
pub fn memory_estimate(w: usize, h: usize, orientation: u16, p: &PrintParams) -> u64 {
    let r = &p.recipe;
    let lay = layout(w, h, orientation, p);
    let (fw, fh) = if matches!(orientation, 5..=8) { (h, w) } else { (w, h) };
    let full = fw as f64 * fh as f64;
    let picture = lay.image_w as f64 * lay.image_h as f64;
    let sheet = lay.out_w as f64 * lay.out_h as f64;
    // The mask walks beside the picture through orient, crop and resize
    // only when a USM will read it. It is never given a sheet.
    let m = if p.usm_runs(&lay) { 2.0 } else { 1.0 };
    let (orient, resize) = if crate::straighten::turns(r.angle) {
        // The straighten reads the oriented plane and writes the picture
        // in one pass: no crop window, no intermediate.
        (m * full, m * (full + picture))
    } else {
        let (_, _, cw, ch) = source_window(fw, fh, r.crop);
        let n = cw as f64 * ch as f64;
        // Orientation copy, then the crop window beside it.
        let orient = m * (full + n);
        // Separable resize: source, the smaller intermediate, destination.
        let mid = (ch as f64 * lay.image_w as f64).min(cw as f64 * lay.image_h as f64);
        let resize =
            if (lay.image_w, lay.image_h) == (cw, ch) { m * (n + picture) } else { m * (n + mid + picture) };
        (orient, resize)
    };
    // The picture and the one sheet it is copied into, after the filters.
    // The mask has been let go. A sheet that is the picture needs no copy.
    let frame = if (lay.out_w, lay.out_h) != (lay.image_w, lay.image_h) { sheet + picture } else { 0.0 };
    // The peak is an unsharp on the picture: the picture and the two
    // planes of its blur. The sheet is not allocated yet, and the mask
    // has been let go.
    let peak = if r.peak.applies() { 3.0 * picture } else { 0.0 };
    // Either of the two runs the stage, as in `apply_sharpen`.
    // Richardson–Lucy holds the picture, the estimate, the ratio and the
    // two planes of one blur; the mask stays beside them when a USM
    // follows. A USM alone holds the picture, the mask and those two
    // planes of the blur.
    let deconvolves = r.sharpen.deconv_passes() > 0;
    let usm = r.sharpen.usm_amount() > 0.0;
    let sharpen = if lay.resample_sigma_px > 0.0 && (deconvolves || usm) {
        let planes = if deconvolves {
            if usm {
                6.0
            } else {
                5.0
            }
        } else {
            4.0
        };
        planes * picture
    } else {
        0.0
    };
    let widest = [orient, resize, frame, peak, sharpen].into_iter().fold(0.0, f64::max);
    let bytes = 8.0 * widest + 2.0 * sheet;
    let planes = bytes.min(u64::MAX as f64) as u64;
    // The field is built after the resize and kept through the tone, the
    // sharpening, the peak and the sheet, so its strokes are counted once.
    planes.saturating_add(crate::burn::held_bytes(&r.burns) as u64)
}

/// Bytes a plate print holds at its widest point, for frames of `w×h`
/// (before orientation): what `render_plate` really keeps. The three
/// positives are printed one after the other, so beside one pass at
/// [`memory_estimate`] lie the two finished sheets and the three source
/// frames the caller holds for the whole run. The writer then has the
/// three f64 sheets and their interleaved 16-bit copy, which is the wider
/// point when the picture is small on its sheet. The CLI and the GUI both
/// judge a plate export by this figure.
pub fn plate_memory_estimate(w: usize, h: usize, orientation: u16, p: &PrintParams) -> u64 {
    let lay = layout(w, h, orientation, p);
    let sheet_px = (lay.out_w as u64).saturating_mul(lay.out_h as u64);
    let frame = (w as u64).saturating_mul(h as u64).saturating_mul(8);
    let render = memory_estimate(w, h, orientation, p)
        .saturating_add(sheet_px.saturating_mul(2 * 8))
        .saturating_add(frame.saturating_mul(3));
    // Three sheets of f64 and three 16-bit samples a pixel: 24 + 6 bytes.
    let write = sheet_px.saturating_mul(3 * 8 + 3 * 2);
    render.max(write)
}

/// Bytes as a short figure: `640 MB`, `27.3 GB`.
pub fn memory_text(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

/// How far, in print pixels, a sharpened sample can see.
///
/// One Richardson–Lucy iteration widens the dependence by two Gaussian
/// radii (the estimate is blurred, then the ratio is blurred again). USM
/// adds one more radius. The loupe keeps this much real image around the
/// box, so the centre matches the full print.
pub fn sharpen_halo(sigma: f64, passes: usize, usm: bool) -> usize {
    if sigma <= 0.0 || (passes == 0 && !usm) {
        return 0;
    }
    let kr = kernel_radius(sigma);
    let mut halo = 0;
    if passes > 0 {
        halo += 2 * passes * kr;
    }
    if usm {
        halo += kr;
    }
    halo
}

/// Where the loupe sits on the sheet, and which picture pixels have to be
/// resampled so the sharpening around that box sees real neighbours.
struct LoupeGeom {
    /// Box origin on the sheet (picture plus black edge plus white border).
    view_x: usize,
    view_y: usize,
    view_w: usize,
    view_h: usize,
    /// Sheet rectangle the sharpening kernel reads, clamped to the sheet.
    tile_x: usize,
    tile_y: usize,
    tile_w: usize,
    tile_h: usize,
    /// Picture pixels inside the tile, in picture coordinates. Empty when
    /// the tile is only border.
    pic_x: usize,
    pic_y: usize,
    pic_w: usize,
    pic_h: usize,
    /// The picture's corner on the sheet.
    off_x: usize,
    off_y: usize,
    image_w: usize,
    image_h: usize,
}

/// Radius in print pixels. The stored radius is in negative pixels, and the
/// print multiplies it by the long-side scale `destination / source`, above
/// 1 and below. At native size the factor is 1. The amount is never scaled.
pub fn peak_print_radius(radius: f64, scale: f64) -> f64 {
    radius * scale
}

fn peak_halo_px(recipe: &Recipe, enlargement: f64) -> usize {
    if recipe.peak.applies() {
        kernel_radius(peak_print_radius(recipe.peak.radius, enlargement))
    } else {
        0
    }
}

fn loupe_geom(lay: &Layout, sharpen: Sharpen, nx: f64, ny: f64, view: usize, peak_halo: usize) -> LoupeGeom {
    let (image_w, image_h) = (lay.image_w, lay.image_h);
    // Where the picture sits on the sheet: paper outside, black between it
    // and the picture.
    let (off_x, off_y) = (lay.picture_x, lay.picture_y);
    let (sheet_w, sheet_h) = (lay.out_w, lay.out_h);
    let vw = view.min(sheet_w).max(1);
    let vh = view.min(sheet_h).max(1);
    let pick_x = (nx.clamp(0.0, 1.0) * image_w.saturating_sub(1) as f64).round() as isize + off_x as isize;
    let pick_y = (ny.clamp(0.0, 1.0) * image_h.saturating_sub(1) as f64).round() as isize + off_y as isize;
    let mut left = pick_x - vw as isize / 2;
    let mut top = pick_y - vh as isize / 2;
    left = left.clamp(0, sheet_w as isize - vw as isize);
    top = top.clamp(0, sheet_h as isize - vh as isize);
    rect_geom(lay, left as usize, top as usize, vw, vh, sharpen, peak_halo)
}

/// One rectangle of the sheet. The tile is that rectangle plus the
/// sharpening and the peak, so the rectangle itself is the full print's
/// pixels: the kernel reads real neighbours and only reflects where the
/// whole print reflects, at the picture's edge.
fn rect_geom(
    lay: &Layout,
    left: usize,
    top: usize,
    vw: usize,
    vh: usize,
    sharpen: Sharpen,
    peak_halo: usize,
) -> LoupeGeom {
    let (off_x, off_y) = (lay.picture_x, lay.picture_y);
    let (sheet_w, sheet_h) = (lay.out_w, lay.out_h);
    let (image_w, image_h) = (lay.image_w, lay.image_h);
    let passes = sharpen.deconv_passes() as usize;
    let usm = sharpen.usm_amount() > 0.0;
    let from_sharpen = if lay.resample_sigma_px > 0.0 && (passes > 0 || usm) {
        sharpen_halo(lay.resample_sigma_px, passes, usm)
    } else {
        0
    };
    let halo = from_sharpen.saturating_add(peak_halo) as isize;
    let left = left as isize;
    let top = top as isize;
    let tile_x = (left - halo).max(0) as usize;
    let tile_y = (top - halo).max(0) as usize;
    let tile_r = (left + vw as isize + halo).min(sheet_w as isize) as usize;
    let tile_b = (top + vh as isize + halo).min(sheet_h as isize) as usize;
    let pic_x1 = off_x + image_w;
    let pic_y1 = off_y + image_h;
    let ix0 = tile_x.max(off_x);
    let iy0 = tile_y.max(off_y);
    let ix1 = tile_r.min(pic_x1);
    let iy1 = tile_b.min(pic_y1);
    let (pic_x, pic_y, pic_w, pic_h) =
        if ix0 < ix1 && iy0 < iy1 { (ix0 - off_x, iy0 - off_y, ix1 - ix0, iy1 - iy0) } else { (0, 0, 0, 0) };
    LoupeGeom {
        view_x: left as usize,
        view_y: top as usize,
        view_w: vw,
        view_h: vh,
        tile_x,
        tile_y,
        tile_w: tile_r - tile_x,
        tile_h: tile_b - tile_y,
        pic_x,
        pic_y,
        pic_w,
        pic_h,
        off_x,
        off_y,
        image_w,
        image_h,
    }
}

/// The black edge's rectangle on the sheet, `(x0, y0, x1, y1)`.
///
/// With a white border it is the picture plus `black_px` on every side,
/// cut at the sheet. With no white border it is the whole sheet: a uniform
/// pixel inset does not fill a sheet that is not square, and the strip
/// beyond `black_px` is the black edge, not paper. The picture is painted
/// over it afterwards.
fn black_rect(lay: &Layout) -> (usize, usize, usize, usize) {
    if lay.border_px == 0 {
        return (0, 0, lay.out_w, lay.out_h);
    }
    (
        lay.picture_x.saturating_sub(lay.black_px),
        lay.picture_y.saturating_sub(lay.black_px),
        (lay.picture_x + lay.image_w).saturating_add(lay.black_px).min(lay.out_w),
        (lay.picture_y + lay.image_h).saturating_add(lay.black_px).min(lay.out_h),
    )
}

/// Upright source pixels the loupe resamples. When USM is on, the mask is
/// resampled with [`MASK_KERNEL`] and that span is united with the picture
/// kernel's, so one crop feeds both. `(0, 0, 0, 0)` when the box lies
/// entirely on the border.
pub fn loupe_source_rect(
    full_w: usize,
    full_h: usize,
    p: &PrintParams,
    nx: f64,
    ny: f64,
    view: usize,
) -> (usize, usize, usize, usize) {
    let lay = layout(full_w, full_h, p.orientation, p);
    let g = loupe_geom(&lay, p.recipe.sharpen, nx, ny, view, peak_halo_px(&p.recipe, lay.enlargement));
    if g.pic_w == 0 || g.pic_h == 0 {
        return (0, 0, 0, 0);
    }
    let rect = PixelRect { x: g.pic_x, y: g.pic_y, w: g.pic_w, h: g.pic_h };
    if let Some(profile) = p.distortion.as_ref().filter(|_| crate::distortion::asked(&p.recipe)) {
        let map = |x: f64, y: f64| {
            crate::distortion::sample_to_sensor(
                profile,
                p.orientation,
                full_w,
                full_h,
                p.recipe.angle,
                p.recipe.crop,
                g.image_w,
                g.image_h,
                x,
                y,
            )
        };
        let (uw, uh) = if matches!(p.orientation, 5..=8) { (full_h, full_w) } else { (full_w, full_h) };
        let aff = crate::straighten::print_map(uw, uh, p.recipe.angle, p.recipe.crop, g.image_w, g.image_h);
        let kernel = crate::straighten::kernel_for(&aff, p.recipe.resample);
        let (x0, y0, x1, y1) = crate::straighten::footprint_samples(&map, kernel, rect, full_w, full_h);
        if p.recipe.sharpen.usm_amount() > 0.0 {
            let (mx0, my0, mx1, my1) =
                crate::straighten::footprint_samples(&map, MASK_KERNEL, rect, full_w, full_h);
            return (x0.min(mx0), y0.min(my0), x1.max(mx1), y1.max(my1));
        }
        return (x0, y0, x1, y1);
    }
    if crate::straighten::turns(p.recipe.angle) {
        // Through the turn, the box reads a tilted patch of the upright
        // negative: its footprint, with the kernel's reach.
        let map =
            crate::straighten::print_map(full_w, full_h, p.recipe.angle, p.recipe.crop, g.image_w, g.image_h);
        let kernel = crate::straighten::kernel_for(&map, p.recipe.resample);
        let (x0, y0, x1, y1) = crate::straighten::footprint(&map, kernel, rect, full_w, full_h);
        if p.recipe.sharpen.usm_amount() > 0.0 {
            let (mx0, my0, mx1, my1) = crate::straighten::footprint(&map, MASK_KERNEL, rect, full_w, full_h);
            return (x0.min(mx0), y0.min(my0), x1.max(mx1), y1.max(my1));
        }
        return (x0, y0, x1, y1);
    }
    let (ox, oy, sw, sh) = source_window(full_w, full_h, p.recipe.crop);
    let span = |kernel| crate::resize::source_coverage(sw, sh, g.image_w, g.image_h, kernel, rect);
    let (x0, y0, x1, y1) = span(p.recipe.resample);
    let (x0, y0, x1, y1) = if p.recipe.sharpen.usm_amount() > 0.0 {
        let (mx0, my0, mx1, my1) = span(MASK_KERNEL);
        (x0.min(mx0), y0.min(my0), x1.max(mx1), y1.max(my1))
    } else {
        (x0, y0, x1, y1)
    };
    (x0 + ox, y0 + oy, x1 + ox, y1 + oy)
}

/// The recipe's burns as a function of the print's pixels: a `image_w ×
/// image_h` picture read back through the window and the turn onto the
/// upright `full_w × full_h` negative, then normalised. `None` without a
/// burn. The same map the pixels take, so a burn sits on the grain it
/// was drawn on at every size and every angle.
pub fn burn_field(r: &Recipe, full_w: usize, full_h: usize, image_w: usize, image_h: usize) -> Option<Field> {
    burn_field_on(r, full_w, full_h, image_w, image_h, None, 1)
}

/// Burns through the print map, and through the distortion when a profile
/// is given. Strokes stay on the upright negative.
pub fn burn_field_on(
    r: &Recipe,
    full_w: usize,
    full_h: usize,
    image_w: usize,
    image_h: usize,
    profile: Option<&crate::distortion::Profile>,
    orientation: u16,
) -> Option<Field> {
    if r.burns.is_empty() || full_w == 0 || full_h == 0 || image_w == 0 || image_h == 0 {
        return None;
    }
    let map = crate::straighten::print_map(full_w, full_h, r.angle, r.crop, image_w, image_h);
    let field = Field::new(&r.burns, crate::burn::normalize(full_w, full_h).after(&map))?;
    let Some(profile) = profile.filter(|_| crate::distortion::asked(r)) else {
        return Some(field);
    };
    let profile = profile.clone();
    let angle = r.angle;
    let crop = r.crop;
    let (sw, sh) = if matches!(orientation, 5..=8) { (full_h, full_w) } else { (full_w, full_h) };
    let back = profile.clone();
    Some(field.mapped_back(
        move |x, y| {
            let (sx, sy) = crate::distortion::print_to_sensor(
                &profile,
                orientation,
                sw,
                sh,
                angle,
                crop,
                image_w,
                image_h,
                x,
                y,
            );
            let (ux, uy) = crate::straighten::orient_map(orientation, sw, sh).apply(sx, sy);
            crate::burn::normalize(full_w, full_h).apply(ux, uy)
        },
        move |nx, ny| {
            let n = crate::burn::normalize(full_w, full_h)
                .inverse()
                .unwrap_or(crate::straighten::Affine::IDENTITY);
            let (ux, uy) = n.apply(nx, ny);
            let (uw, uh) = if matches!(orientation, 5..=8) { (sh, sw) } else { (sw, sh) };
            let (sx, sy) = crate::straighten::orient_map(orientation, sw, sh)
                .inverse()
                .unwrap_or(crate::straighten::Affine::IDENTITY)
                .apply(ux, uy);
            let (sx, sy) = back.corrected(sx, sy, sw, sh);
            let (ux, uy) = crate::straighten::orient_map(orientation, sw, sh).apply(sx, sy);
            crate::straighten::print_map(uw, uh, angle, crop, image_w, image_h)
                .inverse()
                .unwrap_or(crate::straighten::Affine::IDENTITY)
                .apply(ux, uy)
        },
    ))
}

/// One line for the log: how many, and each one's tool, stops and light.
pub fn burn_text(burns: &[Stroke]) -> String {
    let each: Vec<String> = burns
        .iter()
        .map(|b| {
            let light = match b.light() {
                crate::burn::Light::Both => String::new(),
                l => format!(" {}", l.name()),
            };
            format!("{} {:+.2}{light}", b.name(), b.stops())
        })
        .collect();
    format!("{} burn{}: {}", burns.len(), if burns.len() == 1 { "" } else { "s" }, each.join(", "))
}

/// Kernel the mask sidecar is resampled with. Its weights are positive and
/// sum to one, so a saturated flag (exactly 1.0) stays exactly 1.0 when the
/// picture is enlarged, and nothing overshoots into or out of the flag when
/// it is reduced. A sharper kernel would ring the flags and sharpen pixels
/// the sidecar had excluded.
pub const MASK_KERNEL: ResampleKernel = ResampleKernel::Area;

/// The print pixels of one box: resize, tone, then the same Richardson–Lucy,
/// USM and peak as [`render_planes`], on the picture the box needs, padded
/// by [`sharpen_halo`]. The paper around that picture is painted after, so
/// the box matches the full print. `linear` and `mask` are the upright
/// negative (orientation already applied) and must cover [`loupe_source_rect`].
pub fn sharpen_window(
    linear: PlaneWindow<'_>,
    mask: Option<PlaneWindow<'_>>,
    p: &PrintParams,
    nx: f64,
    ny: f64,
    view: usize,
) -> crate::Result<Plane> {
    let lay = layout(linear.full_w, linear.full_h, p.orientation, p);
    let g = loupe_geom(&lay, p.recipe.sharpen, nx, ny, view, peak_halo_px(&p.recipe, lay.enlargement));
    render_rect(linear, mask, p, &g)
}

/// The print pixels of one sheet rectangle. Same pass as
/// [`sharpen_window`]: resize, tone, Richardson–Lucy, USM and peak on the
/// picture the rectangle needs, padded by [`sharpen_halo`], then the paper.
fn render_rect(
    linear: PlaneWindow<'_>,
    mask: Option<PlaneWindow<'_>>,
    p: &PrintParams,
    g: &LoupeGeom,
) -> crate::Result<Plane> {
    let (full_w, full_h) = (linear.full_w, linear.full_h);
    let (ox, oy, sw, sh) = source_window(full_w, full_h, p.recipe.crop);
    let lay = layout(full_w, full_h, p.orientation, p);
    let tone = p.recipe.curve.compile();
    let white = tone.white();
    let mut tile = Plane::from_vec(g.tile_w, g.tile_h, vec![white; g.tile_w * g.tile_h]);
    if lay.black_px > 0 {
        paint_sheet_rect(&mut tile, g.tile_x, g.tile_y, black_rect(&lay), tone.clear_film());
    }
    // With a turn, the picture pixels are read back through the window
    // and the turn into the upright negative, as `render_planes` does;
    // the plane window stays in upright coordinates. Without one, the
    // resize maps the crop, so its coordinate system is the window.
    let turned = crate::straighten::turns(p.recipe.angle);
    let (uw, uh) = if matches!(p.orientation, 5..=8) { (full_h, full_w) } else { (full_w, full_h) };
    let map = crate::straighten::print_map(uw, uh, p.recipe.angle, p.recipe.crop, g.image_w, g.image_h);
    let correcting = p.distortion.as_ref().filter(|_| crate::distortion::asked(&p.recipe)).cloned();
    let resample = |src: PlaneWindow<'_>, kernel, pic| -> crate::Result<Plane> {
        if let Some(profile) = &correcting {
            let sample = |x: f64, y: f64| {
                crate::distortion::sample_to_sensor(
                    profile,
                    p.orientation,
                    full_w,
                    full_h,
                    p.recipe.angle,
                    p.recipe.crop,
                    g.image_w,
                    g.image_h,
                    x,
                    y,
                )
            };
            crate::straighten::warp_samples(src, kernel, pic, &sample, true)
        } else if turned {
            crate::straighten::warp(src, &map, kernel, pic)
        } else {
            resize_rect(window_frame(src, ox, oy, sw, sh)?, g.image_w, g.image_h, kernel, pic)
        }
    };
    if g.pic_w > 0 && g.pic_h > 0 {
        let pic = PixelRect { x: g.pic_x, y: g.pic_y, w: g.pic_w, h: g.pic_h };
        let kernel = if correcting.is_some() || turned {
            crate::straighten::kernel_for(&map, p.recipe.resample)
        } else {
            p.recipe.resample
        };
        let mut picture = resample(linear, kernel, pic)?;
        // The burns at the box's own print pixels, through the same map.
        let field = burn_field_on(
            &p.recipe,
            if matches!(p.orientation, 5..=8) { full_h } else { full_w },
            if matches!(p.orientation, 5..=8) { full_w } else { full_h },
            g.image_w,
            g.image_h,
            correcting.as_ref(),
            p.orientation,
        );
        crate::tone::render_with(&mut picture, p.recipe.place, &tone, field.as_ref(), (g.pic_x, g.pic_y));
        // Only resample the mask when a USM will read it: the crop from
        // `loupe_source_rect` includes the mask kernel's taps only then, and
        // resampling it anyway could read off the window. The filters run
        // on this picture, which is the rectangle the full print sharpens,
        // and reflect at its edge; the paper on the tile stays as painted.
        let mask_picture = if p.usm_runs(&lay) {
            match mask {
                Some(m) => Some(resample(m, MASK_KERNEL, pic)?),
                None => None,
            }
        } else {
            None
        };
        apply_sharpen(&mut picture, mask_picture.as_ref(), &p.recipe, &lay);
        drop(mask_picture);
        apply_peak_picture(&mut picture, &p.recipe, peak_print_radius(p.recipe.peak.radius, lay.enlargement));
        let ox = g.pic_x + g.off_x - g.tile_x;
        let oy = g.pic_y + g.off_y - g.tile_y;
        for y in 0..g.pic_h {
            tile.row_mut(oy + y)[ox..ox + g.pic_w].copy_from_slice(picture.row(y));
        }
    }
    let mut out = Plane::zeros(g.view_w, g.view_h);
    let ox = g.view_x - g.tile_x;
    let oy = g.view_y - g.tile_y;
    for y in 0..g.view_h {
        out.row_mut(y).copy_from_slice(&tile.row(oy + y)[ox..ox + g.view_w]);
    }
    Ok(out)
}

/// Paint `value` into the part of `tile` that overlaps the sheet rectangle
/// `(x0, y0, x1, y1)`, half-open. `tile_x` and `tile_y` are the tile's origin.
fn paint_sheet_rect(
    tile: &mut Plane,
    tile_x: usize,
    tile_y: usize,
    rect: (usize, usize, usize, usize),
    value: f64,
) {
    let (x0, y0, x1, y1) = rect;
    let left = x0.max(tile_x);
    let top = y0.max(tile_y);
    let right = x1.min(tile_x + tile.width);
    let bottom = y1.min(tile_y + tile.height);
    if left >= right || top >= bottom {
        return;
    }
    for y in top..bottom {
        tile.row_mut(y - tile_y)[left - tile_x..right - tile_x].fill(value);
    }
}

/// The sheet of `lay`: `white_value` everywhere, the black edge in
/// `black_value` around the picture, and `p` (the picture, `image_w ×
/// image_h`) at its place, in one allocation. A sheet that is the picture
/// is a copy.
fn on_sheet(p: &Plane, lay: &Layout, black_value: f64, white_value: f64) -> Plane {
    debug_assert_eq!((p.width, p.height), (lay.image_w, lay.image_h));
    let (w, h) = (lay.out_w, lay.out_h);
    if (w, h) == (p.width, p.height) {
        return p.clone();
    }
    let (bx0, by0, bx1, by1) = if lay.black_px > 0 { black_rect(lay) } else { (0, 0, 0, 0) };
    let (px0, py0) = (lay.picture_x, lay.picture_y);
    let (px1, py1) = (px0 + p.width, py0 + p.height);
    let mut out = Plane::from_vec(w, h, vec![white_value; w * h]);
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        if y >= by0 && y < by1 {
            row[bx0..bx1].fill(black_value);
        }
        if y >= py0 && y < py1 {
            row[px0..px1].copy_from_slice(p.row(y - py0));
        }
    });
    out
}

/// Peak on the picture. The paper is laid afterwards, so the high-pass
/// reflects at the picture's edge and the border is left as it was painted.
fn apply_peak_picture(plane: &mut Plane, recipe: &Recipe, print_radius: f64) {
    if !recipe.peak.applies() {
        return;
    }
    let out = unsharp(plane, print_radius, recipe.peak.amount, None);
    *plane = out;
}

/// Richardson–Lucy and USM at the enlargement σ. Returns the iterations
/// run. A σ of zero leaves the plane as it is. The plane is the picture.
/// A mask that is not the same size is not consulted, and the USM runs
/// on the whole picture.
fn apply_sharpen(plane: &mut Plane, mask: Option<&Plane>, recipe: &Recipe, lay: &Layout) -> usize {
    let detail = lay.resample_sigma_px;
    let passes = recipe.sharpen.deconv_passes() as usize;
    let amount = recipe.sharpen.usm_amount();
    if detail <= 0.0 || (passes == 0 && amount <= 0.0) {
        return 0;
    }
    let deconv_n = if passes > 0 { passes.min(DECONV_ITERATIONS) } else { 0 };
    let mask = mask.filter(|m| (m.width, m.height) == (plane.width, plane.height));
    let sharpened = match (deconv_n, amount > 0.0) {
        (0, _) => unsharp(plane, detail, amount, mask),
        (_, true) => unsharp(&richardson_lucy(plane, detail, deconv_n), detail, amount, mask),
        (_, false) => richardson_lucy(plane, detail, deconv_n),
    };
    *plane = sharpened;
    deconv_n
}

/// The one pass on in-memory planes. `info.ms` covers this call only.
/// The recipe's 90° turns are carried out first, on top of the source's
/// orientation; the print says the recipe that was asked for.
pub fn render_planes(src: &PrintSource<'_>, p: &PrintParams) -> PrintOutput {
    let p = &*under_film(p, src.description.as_ref());
    if !p.recipe.quarter_turns.is_multiple_of(4) {
        let (orientation, recipe) =
            p.recipe.with_turns_applied(src.orientation, src.plane.width, src.plane.height);
        let turned = PrintSource {
            plane: src.plane,
            mask: src.mask,
            orientation,
            name: src.name.clone(),
            description: src.description.clone(),
        };
        let mut out = render_planes(&turned, &PrintParams { recipe, ..p.clone() });
        out.info.recipe = p.recipe.clone();
        return out;
    }
    let t = Instant::now();
    let r = &p.recipe;
    let lay = layout(src.plane.width, src.plane.height, src.orientation, p);
    let (tw, th) = (lay.image_w, lay.image_h);
    let correcting = p.distortion.as_ref().filter(|_| crate::distortion::asked(r)).cloned();
    // Distortion, orientation, straighten, crop and size in one resampling
    // of the sensor plane. Without a correction the old path stays: upright,
    // then the turn or the separable resize.
    let (mut plane, mask, uw, uh) = if let Some(profile) = &correcting {
        let (sw, sh) = (src.plane.width, src.plane.height);
        let map_aff = crate::straighten::print_map(
            if matches!(src.orientation, 5..=8) { sh } else { sw },
            if matches!(src.orientation, 5..=8) { sw } else { sh },
            r.angle,
            r.crop,
            tw,
            th,
        );
        let kernel = crate::straighten::kernel_for(&map_aff, r.resample);
        let orientation = src.orientation;
        let angle = r.angle;
        let crop = r.crop;
        let sample = |x: f64, y: f64| {
            crate::distortion::sample_to_sensor(profile, orientation, sw, sh, angle, crop, tw, th, x, y)
        };
        info!(
            "distortion from {}: {sw}x{sh} -> {tw}x{th} in one pass ({})",
            profile.source.line(),
            kernel.name()
        );
        let plane = crate::straighten::warp_plane_samples(src.plane, tw, th, kernel, &sample, true);
        let mask = if p.usm_runs(&lay) {
            src.mask.map(|m| crate::straighten::warp_plane_samples(m, tw, th, MASK_KERNEL, &sample, true))
        } else {
            None
        };
        let (uw, uh) = if matches!(src.orientation, 5..=8) { (sh, sw) } else { (sw, sh) };
        (plane, mask, uw, uh)
    } else {
        // Upright first, so the fit uses the displayed aspect ratio.
        let mut plane = orient(src.plane, src.orientation);
        // The mask is taken only when a USM will read it. A native-size print
        // with an amount in the recipe leaves it, and says so.
        let mut mask: Option<Plane> = None;
        if p.usm_runs(&lay) {
            if let Some(m) = src.mask {
                mask = Some(orient(m, src.orientation));
            }
        }
        let (uw, uh) = (plane.width, plane.height);
        if crate::straighten::turns(r.angle) {
            // The straighten, the crop and the size in one resampling: every
            // print pixel is read back through the window and the turn into
            // the upright negative, with the print's kernel.
            let (fw, fh) = crate::straighten::frame_size(uw, uh, r.angle);
            let map = crate::straighten::print_map(uw, uh, r.angle, r.crop, tw, th);
            let kernel = crate::straighten::kernel_for(&map, r.resample);
            info!(
                "straighten {:+.3}°: frame {fw}x{fh} of {uw}x{uh}, window {:?} -> {tw}x{th} in one pass ({})",
                r.angle,
                source_window(fw, fh, r.crop),
                kernel.name()
            );
            plane = crate::straighten::warp_plane(&plane, &map, tw, th, kernel);
            if let Some(m) = mask.take() {
                mask = Some(crate::straighten::warp_plane(&m, &map, tw, th, MASK_KERNEL));
            }
        } else {
            if let Some(c) = r.crop {
                let c = c.sanitized(plane.width as u32, plane.height as u32);
                plane = window_plane(&plane, c);
                if let Some(m) = mask.take() {
                    mask = Some(window_plane(&m, c));
                }
            }
            if (tw, th) != (plane.width, plane.height) {
                info!("resize {}x{} -> {}x{} ({})", plane.width, plane.height, tw, th, r.resample.name());
                plane = resize_with(&plane, tw, th, r.resample);
                if let Some(m) = mask.take() {
                    mask = Some(resize_with(&m, tw, th, MASK_KERNEL));
                }
            }
        }
        (plane, mask, uw, uh)
    };

    // Placing and the tone in one pass: stops on the linear luminance,
    // then paper or look. With burns, each print pixel is read back
    // through the same map as the pixels onto the negative, where the
    // shapes sit, and gets its own times.
    if r.place != 0.0 {
        info!("place {:+.2} stops", r.place);
    }
    let tone = r.curve.compile();
    info!("tone {}", r.curve.name());
    // The screen may show a stroke grown as it was painted, and reads the
    // field without this. A file reads every stroke built whole.
    crate::burn::settle_for_file(&r.burns);
    let field = burn_field_on(r, uw, uh, tw, th, correcting.as_ref(), src.orientation);
    if field.is_some() {
        info!("{}", burn_text(&r.burns));
    }
    crate::tone::render_with(&mut plane, r.place, &tone, field.as_ref(), (0, 0));

    let px_mm = |px: usize| px as f64 * 25.4 / r.dpi;
    if lay.black_px > 0 {
        info!(
            "black edge {} px ({:.2} mm) at clear film {:.4}",
            lay.black_px,
            px_mm(lay.black_px),
            tone.clear_film()
        );
    }
    if lay.border_px > 0 {
        info!(
            "border {} px ({:.2} mm) in paper white {:.4}",
            lay.border_px,
            px_mm(lay.border_px),
            tone.white()
        );
    }
    // Sharpening and the peak reflect at the edge of the picture. The sheet
    // is those rows copied into place, so it is laid after, and the mask is
    // let go before it: nothing on the paper is filtered.
    let masked = mask.is_some();
    let deconv_n = apply_sharpen(&mut plane, mask.as_ref(), r, &lay);
    drop(mask);
    let print_radius = peak_print_radius(r.peak.radius, lay.enlargement);
    apply_peak_picture(&mut plane, r, print_radius);
    if r.peak.applies() {
        info!(
            "peak radius {:.2} px, amount {:.2}, scale {:.2}, border left as it was",
            print_radius, r.peak.amount, lay.enlargement
        );
    }
    if deconv_n > 0 {
        info!(
            "richardson-lucy {deconv_n} iterations, enlargement sigma {:.2} px, no mask, picture only",
            lay.resample_sigma_px
        );
    }
    if r.sharpen.usm_amount() > 0.0 && lay.resample_sigma_px > 0.0 {
        info!(
            "usm amount {:.2}, enlargement sigma {:.2} px ({:.2}×), masked: {}",
            r.sharpen.usm_amount(),
            lay.resample_sigma_px,
            lay.enlargement,
            masked
        );
    }
    if (lay.out_w, lay.out_h) != (lay.image_w, lay.image_h) {
        // Only a white border leaves paper. With none, that strip is the black edge.
        if lay.border_px > 0
            && (lay.picture_x > lay.black_px + lay.border_px || lay.picture_y > lay.black_px + lay.border_px)
        {
            info!(
                "sheet {}x{} px, picture at {},{}: the ratio leaves more paper than the border",
                lay.out_w, lay.out_h, lay.picture_x, lay.picture_y
            );
        }
        plane = on_sheet(&plane, &lay, tone.clear_film(), tone.white());
    }
    let info = PrintInfo {
        mimizan: env!("CARGO_PKG_VERSION"),
        stage: "print",
        source: src.name.clone(),
        source_description: src.description.clone(),
        look: r.curve.name(),
        look_encoding: format!("{:?}", r.curve.encoding()).to_ascii_lowercase(),
        width: lay.out_w,
        height: lay.out_h,
        dpi: r.dpi,
        orientation_applied: src.orientation,
        recipe: r.clone(),
        border_px: lay.border_px,
        black_px: lay.black_px,
        picture_x: lay.picture_x,
        picture_y: lay.picture_y,
        usm_amount: r.sharpen.usm_amount(),
        usm_radius_px: lay.usm_radius_px,
        resample_sigma_px: lay.resample_sigma_px,
        usm_masked: masked,
        deconvolution_iterations: deconv_n as u32,
        ms: t.elapsed().as_millis(),
        plate: None,
    };
    debug_assert_eq!((plane.width, plane.height), (lay.out_w, lay.out_h));
    PrintOutput { plane, info, plate: None }
}

/// How the sheet is put into its file. The default is the file the
/// archive keeps: 16 bits a sample in a TIFF, a grey sheet as one grey
/// channel. The other two are what a print service asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileOptions {
    /// A TIFF of 8 bits a sample instead of 16. The JPEG is 8 bits either
    /// way.
    pub eight_bit: bool,
    /// A grey sheet as RGB with three equal channels, in sRGB, for a
    /// service that prints no greyscale file. A plate is RGB either way.
    pub rgb: bool,
}

/// The colour space of the file `write_as` writes for a plate of `plate`
/// or a grey sheet: the plate's primaries, sRGB for a grey sheet asked
/// for as RGB, none for a grey file.
fn file_space(
    plate: Option<crate::plate::PlateSpace>,
    file: FileOptions,
) -> Option<crate::plate::PlateSpace> {
    plate.or(file.rgb.then_some(crate::plate::PlateSpace::Srgb))
}

/// The curve the print's values are encoded with.
fn look_trc(recipe: &Recipe) -> GrayTrc {
    encoding_trc(recipe.curve.encoding())
}

/// The curve of print values encoded `encoding`.
fn encoding_trc(encoding: crate::calib::LookEncoding) -> GrayTrc {
    match encoding {
        crate::calib::LookEncoding::Gamma22 => GrayTrc::Gamma(2.2),
        crate::calib::LookEncoding::None => GrayTrc::Linear,
    }
}

/// The description of the profile [`write_as`] embeds in the print of
/// `recipe`: a plate of `plate`, or the grey sheet when that is `None`.
pub fn profile_name(
    recipe: &Recipe,
    plate: Option<crate::plate::PlateSpace>,
    file: FileOptions,
) -> &'static str {
    let space = file_space(plate, file);
    let trc = file_trc(space, look_trc(recipe));
    match space {
        Some(space) => crate::icc::rgb_profile_name(space, trc),
        None => crate::icc::gray_profile_name(trc),
    }
}

/// The curve the file's samples are encoded with, for print values
/// encoded `look` in a file of `space`. An sRGB file carries the sRGB
/// curve, so it is sRGB to a program that reads the profile and to one
/// that only assumes it; every other file keeps the print's own encoding.
fn file_trc(space: Option<crate::plate::PlateSpace>, look: GrayTrc) -> GrayTrc {
    match (space, look) {
        (Some(crate::plate::PlateSpace::Srgb), GrayTrc::Gamma(_)) => GrayTrc::Srgb,
        _ => look,
    }
}

/// A print value as the file's sample, both in [0, 1]. The print is
/// encoded with the plain power 1/2.2; for a file on the sRGB curve the
/// light it stands for is encoded again with that curve, so the print a
/// colour-managed program shows is the same.
fn file_value(v: f64, trc: GrayTrc) -> f64 {
    let v = v.clamp(0.0, 1.0);
    match trc {
        GrayTrc::Srgb => crate::kodak::srgb_encode(v.powf(crate::zone::GAMMA)),
        GrayTrc::Gamma(_) | GrayTrc::Linear => v,
    }
}

/// The curve the samples of a print's file are on, as [`write`] writes
/// it: a plate in `space`, or the grey sheet when that is `None`, the
/// print's values encoded `encoding`. With [`file_sample`] it is what a
/// screen needs to show the file and not only the print: the window and
/// the phone read the rule here, so they cannot hold another one. A grey
/// sheet written as RGB ([`FileOptions::rgb`]) is not asked for here; it
/// is the grey print in another file.
pub fn sample_curve(
    space: Option<crate::plate::PlateSpace>,
    encoding: crate::calib::LookEncoding,
) -> GrayTrc {
    file_trc(space, encoding_trc(encoding))
}

/// The sample a print value has in a file on `curve`, both in [0, 1]:
/// the value itself, or on the sRGB curve the sRGB encoding of the light
/// it stands for. The number [`write_as`] quantises.
pub fn file_sample(v: f64, curve: GrayTrc) -> f64 {
    file_value(v, curve)
}

/// `look_encoding` of the description: the curve of the embedded profile.
fn encoding_name(trc: GrayTrc) -> &'static str {
    match trc {
        GrayTrc::Linear => "none",
        GrayTrc::Gamma(_) => "gamma22",
        GrayTrc::Srgb => "srgb",
    }
}

/// The planes row by row as the file's samples, `channels` to a pixel,
/// each value through `q`. One plane into three channels is that value
/// three times.
fn interleaved<T>(planes: &[&Plane], channels: usize, q: impl Fn(f64) -> T + Sync) -> Vec<T>
where
    T: Copy + Default + Send + Sync,
{
    let (w, h) = (planes[0].width, planes[0].height);
    let mut data = vec![T::default(); channels * w * h];
    data.par_chunks_mut((channels * w).max(1)).enumerate().for_each(|(y, row)| {
        if let [one] = planes {
            for (px, &v) in row.chunks_exact_mut(channels).zip(one.row(y)) {
                px.fill(q(v));
            }
        } else {
            for (c, plane) in planes.iter().enumerate() {
                for (px, &v) in row.chunks_exact_mut(channels).zip(plane.row(y)) {
                    px[c] = q(v);
                }
            }
        }
    });
    data
}

/// The negative stood up, the recipe's 90° turns already carried out,
/// ready for one strip at a time. The sheet is never allocated whole.
struct Prepared {
    /// The upright negative, or its crop where the print reads no more.
    plane: Plane,
    mask: Option<Plane>,
    /// Where `plane` and `mask` start in the upright negative, and that
    /// negative's size.
    origin: (usize, usize),
    full: (usize, usize),
    /// The pass that runs. Quarter turns are already in the orientation.
    params: PrintParams,
    /// The recipe the description names: the one that was asked for.
    asked: Recipe,
    orientation_applied: u16,
    lay: Layout,
    name: String,
    description: Option<serde_json::Value>,
}

fn prepare_print(src: &PrintSource<'_>, p: &PrintParams) -> Result<Prepared> {
    let asked = p.recipe.clone();
    let p = &*under_film(p, src.description.as_ref());
    let (orientation, params) = if !p.recipe.quarter_turns.is_multiple_of(4) {
        let (orientation, recipe) =
            p.recipe.with_turns_applied(src.orientation, src.plane.width, src.plane.height);
        (orientation, PrintParams { recipe, ..p.clone() })
    } else {
        (src.orientation, p.clone())
    };
    let plane = orient(src.plane, orientation);
    if plane.width == 0 || plane.height == 0 {
        return Err(Error::Invalid("the print has no pixels".into()));
    }
    // The loupe's layout: the plane is already upright, so orientation 1.
    // That is the same sheet `layout` of the sensor and its orientation gives.
    let lay = layout(plane.width, plane.height, 1, &params);
    if lay.out_w == 0 || lay.out_h == 0 {
        return Err(Error::Invalid("the print has no pixels".into()));
    }
    let mask = if params.usm_runs(&lay) { src.mask.map(|m| orient(m, orientation)) } else { None };
    let full = (plane.width, plane.height);
    // A print that is not straightened reads the crop and nothing beside
    // it, and reads it in crop coordinates. The crop is cut here, once, and
    // the strips are told where it starts. A straightened print reads
    // through the turn into the whole negative.
    let (plane, mask, origin) = match params.recipe.crop {
        Some(c) if !crate::straighten::turns(params.recipe.angle) => {
            let c = c.sanitized(full.0 as u32, full.1 as u32);
            (keep_window(plane, c), mask.map(|m| keep_window(m, c)), (c.x as usize, c.y as usize))
        }
        _ => (plane, mask, (0, 0)),
    };
    Ok(Prepared {
        plane,
        mask,
        origin,
        full,
        params,
        asked,
        orientation_applied: orientation,
        lay,
        name: src.name.clone(),
        description: src.description.clone(),
    })
}

fn deconv_iterations(recipe: &Recipe, lay: &Layout) -> u32 {
    let passes = recipe.sharpen.deconv_passes() as usize;
    let amount = recipe.sharpen.usm_amount();
    if lay.resample_sigma_px <= 0.0 || (passes == 0 && amount <= 0.0) {
        0
    } else if passes > 0 {
        passes.min(DECONV_ITERATIONS) as u32
    } else {
        0
    }
}

fn prepared_info(prep: &Prepared, ms: u128) -> PrintInfo {
    let r = &prep.params.recipe;
    let lay = &prep.lay;
    PrintInfo {
        mimizan: env!("CARGO_PKG_VERSION"),
        stage: "print",
        source: prep.name.clone(),
        source_description: prep.description.clone(),
        look: r.curve.name(),
        look_encoding: format!("{:?}", r.curve.encoding()).to_ascii_lowercase(),
        width: lay.out_w,
        height: lay.out_h,
        dpi: r.dpi,
        orientation_applied: prep.orientation_applied,
        recipe: prep.asked.clone(),
        border_px: lay.border_px,
        black_px: lay.black_px,
        picture_x: lay.picture_x,
        picture_y: lay.picture_y,
        usm_amount: r.sharpen.usm_amount(),
        usm_radius_px: lay.usm_radius_px,
        resample_sigma_px: lay.resample_sigma_px,
        usm_masked: prep.mask.is_some(),
        deconvolution_iterations: deconv_iterations(r, lay),
        ms,
        plate: None,
    }
}

/// Rows `[y0, y0 + rows)` of [`render_planes`]. The same samples, including
/// a short last strip. `rows` that would run past the sheet are cut to it.
pub fn render_rows(src: &PrintSource<'_>, p: &PrintParams, y0: usize, rows: usize) -> Result<Plane> {
    let prep = prepare_print(src, p)?;
    crate::burn::settle_for_file(&prep.params.recipe.burns);
    render_prepared_rows(&prep, y0, rows)
}

fn render_prepared_rows(prep: &Prepared, y0: usize, rows: usize) -> Result<Plane> {
    if rows == 0 || y0 >= prep.lay.out_h {
        return Err(Error::Invalid("the print strip is empty".into()));
    }
    let rows = rows.min(prep.lay.out_h - y0);
    let g = rect_geom(
        &prep.lay,
        0,
        y0,
        prep.lay.out_w,
        rows,
        prep.params.recipe.sharpen,
        peak_halo_px(&prep.params.recipe, prep.lay.enlargement),
    );
    let window = |plane| PlaneWindow {
        plane,
        origin_x: prep.origin.0,
        origin_y: prep.origin.1,
        full_w: prep.full.0,
        full_h: prep.full.1,
    };
    render_rect(window(&prep.plane), prep.mask.as_ref().map(window), &prep.params, &g)
}

/// Most bytes of f64 one strip may hold at once, halo included, for every
/// plane rendered together. Two gigabytes. A wider sheet, or a sharpening
/// whose halo reaches across it, is refused before that memory is asked for.
pub const STRIP_WORK_MAX: u64 = 1 << 31;

/// Rows of the picture a strip sharpens: the TIFF strip plus the halo on
/// both sides, and never more than the sheet. The halo is clamped, so a
/// kernel wider than the sheet would otherwise allocate the whole sheet
/// under the name of one strip.
fn strip_band_rows(lay: &Layout, recipe: &Recipe) -> usize {
    let passes = recipe.sharpen.deconv_passes() as usize;
    let usm = recipe.sharpen.usm_amount() > 0.0;
    let from_sharpen = if lay.resample_sigma_px > 0.0 && (passes > 0 || usm) {
        sharpen_halo(lay.resample_sigma_px, passes, usm)
    } else {
        0
    };
    let halo = from_sharpen.saturating_add(peak_halo_px(recipe, lay.enlargement));
    let rows = usize::try_from(crate::tiffout::ROWS_PER_STRIP).unwrap_or(64);
    rows.saturating_add(halo.saturating_mul(2)).clamp(1, lay.out_h.max(1))
}

/// Whether a strip write of this sheet may start. The whole sheet is not
/// allocated either way. `planes` is how many of those bands are held
/// together: one grey sheet, three for a plate.
pub fn strip_export_guard(lay: &Layout, recipe: &Recipe, planes: usize) -> Result<()> {
    if lay.out_w > u32::MAX as usize || lay.out_h > u32::MAX as usize {
        return Err(Error::Invalid(format!(
            "a TIFF side is at most {} px and this sheet is {}x{}",
            u32::MAX,
            lay.out_w,
            lay.out_h
        )));
    }
    let samples = (lay.out_w as u64)
        .checked_mul(lay.out_h as u64)
        .ok_or_else(|| Error::Invalid("the sheet does not fit in a count".into()))?;
    if samples > crate::recipe::STRIP_SHEET_MAX_PX {
        return Err(Error::Invalid(format!(
            "size {}x{} px exceeds the strip limit of {} samples",
            lay.out_w,
            lay.out_h,
            crate::recipe::STRIP_SHEET_MAX_PX
        )));
    }
    let rows = strip_band_rows(lay, recipe);
    let bytes = (lay.out_w as u64)
        .checked_mul(rows as u64)
        .and_then(|n| n.checked_mul(8))
        .and_then(|n| n.checked_mul(planes.max(1) as u64))
        .ok_or_else(|| Error::Invalid("a print strip does not fit in a count".into()))?;
    if bytes > STRIP_WORK_MAX {
        return Err(Error::Invalid(format!(
            "one strip of this {}x{} sheet would hold about {} at once, and a strip stays within {}",
            lay.out_w,
            lay.out_h,
            memory_text(bytes),
            memory_text(STRIP_WORK_MAX)
        )));
    }
    Ok(())
}

/// The TIFF [`write_as`] writes, built one strip at a time. A JPEG is
/// refused: that encoder holds the whole sheet. The samples are
/// [`render_planes`]. The description differs from a whole-sheet write
/// only in `ms`, which is how long the strips took, and two ordinary
/// exports already differ there.
pub fn write_in_strips(
    src: &PrintSource<'_>,
    p: &PrintParams,
    path: &Path,
    file: FileOptions,
) -> Result<PrintInfo> {
    if is_jpeg_path(path) {
        return Err(Error::Invalid(
            "a JPEG is written whole; a print that does not fit in memory is a TIFF".into(),
        ));
    }
    let t = Instant::now();
    let prep = prepare_print(src, p)?;
    strip_export_guard(&prep.lay, &prep.params.recipe, 1)?;
    crate::burn::settle_for_file(&prep.params.recipe.burns);
    // The header is written before the rows, so this is the time to stand
    // the negative up. The samples are the whole pass.
    let info = prepared_info(&prep, t.elapsed().as_millis());
    write_grey_strips(&prep, path, p, file, &info)?;
    Ok(info)
}

/// The three positives, each in strips, into the one RGB TIFF
/// [`render_plate`] then [`write_as`] writes.
pub fn write_plate_in_strips(
    sources: [PrintSource<'_>; 3],
    pi: &crate::plate::PlateInfo,
    p: &PrintParams,
    path: &Path,
    file: FileOptions,
) -> Result<PrintInfo> {
    if is_jpeg_path(path) {
        return Err(Error::Invalid(
            "a JPEG is written whole; a print that does not fit in memory is a TIFF".into(),
        ));
    }
    let t = Instant::now();
    let lamp = |c: usize| {
        let mut q = p.clone();
        q.recipe.place += p.lamps[c];
        q
    };
    let preps = [
        prepare_print(&sources[0], &lamp(0))?,
        prepare_print(&sources[1], &lamp(1))?,
        prepare_print(&sources[2], &lamp(2))?,
    ];
    for prep in &preps {
        crate::burn::settle_for_file(&prep.params.recipe.burns);
    }
    if preps.iter().any(|q| (q.lay.out_w, q.lay.out_h) != (preps[0].lay.out_w, preps[0].lay.out_h)) {
        return Err(Error::Invalid("the three print planes differ in size".into()));
    }
    strip_export_guard(&preps[0].lay, &preps[0].params.recipe, 3)?;
    let mut info = prepared_info(&preps[0], t.elapsed().as_millis());
    info.recipe = p.recipe.clone();
    info.plate = Some(PlatePrintInfo { filters: pi.filters, space: pi.space, lamps: p.lamps });
    write_plate_strips(&preps, path, p, file, pi.space, &info)?;
    Ok(info)
}

fn write_grey_strips(
    prep: &Prepared,
    path: &Path,
    asked: &PrintParams,
    file: FileOptions,
    info: &PrintInfo,
) -> Result<()> {
    let space = file_space(None, file);
    write_strip_file(path, asked, file, space, info, |y, rows| {
        let band = render_prepared_rows(prep, y, rows)?;
        Ok(vec![band])
    })
}

fn write_plate_strips(
    preps: &[Prepared; 3],
    path: &Path,
    asked: &PrintParams,
    file: FileOptions,
    space: crate::plate::PlateSpace,
    info: &PrintInfo,
) -> Result<()> {
    write_strip_file(path, asked, file, Some(space), info, |y, rows| {
        Ok(vec![
            render_prepared_rows(&preps[0], y, rows)?,
            render_prepared_rows(&preps[1], y, rows)?,
            render_prepared_rows(&preps[2], y, rows)?,
        ])
    })
}

/// Quantise each strip and hand it to the TIFF writer. `rows_of` returns
/// the planes of those sheet rows: one grey plane, or three for a plate.
fn write_strip_file(
    path: &Path,
    asked: &PrintParams,
    file: FileOptions,
    space: Option<crate::plate::PlateSpace>,
    info: &PrintInfo,
    rows_of: impl FnMut(usize, usize) -> Result<Vec<Plane>>,
) -> Result<()> {
    let trc = file_trc(space, look_trc(&asked.recipe));
    let icc = match space {
        Some(space) => crate::icc::rgb_profile(space, trc),
        None => crate::icc::gray_profile(trc),
    };
    let mut described = info.clone();
    described.look_encoding = encoding_name(trc).to_string();
    let desc = serde_json::to_string(&described)?;
    let meta = TiffMeta { description: &desc, trc, orientation: 1, dpi: Some(asked.recipe.dpi) };
    let channels: usize = if space.is_some() { 3 } else { 1 };
    let (w, h) = (info.width, info.height);
    let per_row = channels.saturating_mul(w).max(1);
    let pull = |rows_of: &mut dyn FnMut(usize, usize) -> Result<Vec<Plane>>,
                y: &mut usize,
                n: usize|
     -> Result<Vec<Plane>> {
        if n == 0 || !n.is_multiple_of(per_row) {
            return Err(Error::Invalid("a strip does not cover whole rows".into()));
        }
        let rows = n / per_row;
        let planes = rows_of(*y, rows)?;
        if planes.iter().any(|p| (p.width, p.height) != (w, rows)) {
            return Err(Error::Invalid("a print strip has the wrong size".into()));
        }
        *y += rows;
        Ok(planes)
    };
    if file.eight_bit {
        let q8 = |v: f64| (file_value(v, trc) * 255.0).round() as u8;
        let mut y = 0usize;
        let mut rows_of = rows_of;
        let take = |n: usize| -> Result<Vec<u8>> {
            let planes = pull(&mut rows_of, &mut y, n)?;
            let refs: Vec<&Plane> = planes.iter().collect();
            Ok(interleaved(&refs, channels, q8))
        };
        match channels {
            1 => crate::tiffout::write_gray8_strips(path, w, h, &icc, &meta, take),
            _ => crate::tiffout::write_rgb8_strips(path, w, h, &icc, &meta, take),
        }
    } else {
        let q16 = |v: f64| (file_value(v, trc) * 65535.0).round() as u16;
        let mut y = 0usize;
        let mut rows_of = rows_of;
        let take = |n: usize| -> Result<Vec<u16>> {
            let planes = pull(&mut rows_of, &mut y, n)?;
            let refs: Vec<&Plane> = planes.iter().collect();
            Ok(interleaved(&refs, channels, q16))
        };
        match channels {
            1 => crate::tiffout::write_gray16_strips(path, w, h, &icc, &meta, take),
            _ => crate::tiffout::write_rgb16_strips(path, w, h, &icc, &meta, take),
        }
    }
}

/// Write the print as the archive keeps it: a 16-bit TIFF, grey for a
/// grey sheet and RGB for a plate, unless `path` ends in `.jpg`/`.jpeg`,
/// in which case an 8-bit JPEG is written. [`write_as`] with the defaults.
pub fn write(out: &PrintOutput, path: &Path, p: &PrintParams) -> Result<()> {
    write_as(out, path, p, FileOptions::default())
}

/// Write the print into the file `file` asks for. A TIFF of 16 or 8 bits,
/// or an 8-bit JPEG at quality 100 without chroma subsampling when `path`
/// ends in `.jpg`/`.jpeg`. One grey channel with the grey profile, or RGB
/// with the profile of its primaries: a plate, and a grey sheet when
/// `file.rgb` asks for it. The TIFF carries the description, both carry
/// the profile and the dpi.
pub fn write_as(out: &PrintOutput, path: &Path, p: &PrintParams, file: FileOptions) -> Result<()> {
    use crate::tiffout::Samples;
    let space = file_space(out.plate.as_ref().map(|sheet| sheet.space), file);
    let trc = file_trc(space, look_trc(&p.recipe));
    let icc = match space {
        Some(space) => crate::icc::rgb_profile(space, trc),
        None => crate::icc::gray_profile(trc),
    };
    let planes: Vec<&Plane> = match &out.plate {
        Some(sheet) => sheet.rgb(&out.plane).to_vec(),
        None => vec![&out.plane],
    };
    let (w, h) = (out.plane.width, out.plane.height);
    if planes.iter().any(|p| (p.width, p.height) != (w, h)) {
        return Err(Error::Invalid("the three print planes differ in size".into()));
    }
    if is_jpeg_path(path) && !jpeg_holds(w, h) {
        return Err(Error::Invalid(format!(
            "a JPEG holds at most {JPEG_SIDE_MAX} pixels a side, and this print is {w} x {h}: write it as a TIFF"
        )));
    }
    let channels = if space.is_some() { 3 } else { 1 };
    let dpi = Some(p.recipe.dpi);
    let q8 = |v: f64| (file_value(v, trc) * 255.0).round() as u8;
    let q16 = |v: f64| (file_value(v, trc) * 65535.0).round() as u16;
    if is_jpeg_path(path) {
        return write_jpeg_samples(path, w, h, &interleaved(&planes, channels, q8), channels, icc, dpi);
    }
    // The description says the curve of the profile beside it.
    let mut info = out.info.clone();
    info.look_encoding = encoding_name(trc).to_string();
    let desc = serde_json::to_string(&info)?;
    let meta = TiffMeta { description: &desc, trc, orientation: 1, dpi };
    let write = |samples: Samples<'_>| crate::tiffout::write_samples(path, w, h, samples, &icc, &meta);
    match (file.eight_bit, channels) {
        (true, 1) => write(Samples::Gray8(&interleaved(&planes, 1, q8))),
        (true, _) => write(Samples::Rgb8(&interleaved(&planes, 3, q8))),
        (false, 1) => write(Samples::Gray16(&interleaved(&planes, 1, q16))),
        (false, _) => write(Samples::Rgb16(&interleaved(&planes, 3, q16))),
    }
}

/// The JFIF density of a print: its dpi, whole, when there is one and it
/// fits the two bytes; else the aspect ratio 1:1, which says nothing.
fn jpeg_density(dpi: Option<f64>) -> image::codecs::jpeg::PixelDensity {
    use image::codecs::jpeg::{PixelDensity, PixelDensityUnit};
    match dpi.map(f64::round).filter(|d| *d >= 1.0 && *d <= f64::from(u16::MAX)) {
        Some(d) => PixelDensity { density: (d as u16, d as u16), unit: PixelDensityUnit::Inches },
        None => PixelDensity::default(),
    }
}

/// The longest side a JPEG can state: its header has two bytes for each.
pub const JPEG_SIDE_MAX: usize = 65535;

/// Whether a picture of this size can be written as a JPEG.
pub fn jpeg_holds(width: usize, height: usize) -> bool {
    (1..=JPEG_SIDE_MAX).contains(&width) && (1..=JPEG_SIDE_MAX).contains(&height)
}

/// `.jpg` or `.jpeg`, any case.
pub fn is_jpeg_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("jpg" | "jpeg")
    )
}

/// JPEG of quantised samples at full print resolution: quality 100, one
/// grey channel or RGB without chroma subsampling (every block carries
/// its own colour), the profile embedded, the dpi in the JFIF header.
fn write_jpeg_samples(
    path: &Path,
    width: usize,
    height: usize,
    samples: &[u8],
    channels: usize,
    icc: Vec<u8>,
    dpi: Option<f64>,
) -> Result<()> {
    use image::ImageEncoder;
    let colour = if channels == 3 { image::ExtendedColorType::Rgb8 } else { image::ExtendedColorType::L8 };
    crate::outfile::write_whole(path, |file| {
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(file, 100);
        enc.set_pixel_density(jpeg_density(dpi));
        enc.set_icc_profile(icc).map_err(|e| Error::Invalid(format!("jpeg icc: {e}")))?;
        enc.write_image(samples, width as u32, height as u32, colour)?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_parsing() {
        let s = PrintSize::parse("30x40cm").unwrap();
        let PrintSize::Physical { width_in, .. } = s;
        assert!((width_in - 11.811).abs() < 1e-3);
        assert_eq!(s.pixels(300.0), (3543, 4724));
        assert_eq!(PrintSize::parse("8x10in").unwrap().pixels(300.0), (2400, 3000));
        assert!(PrintSize::parse("30x40").is_err());
        assert!(PrintSize::parse("0x40cm").is_err());
        assert!(PrintSize::parse("infx10in").is_err());
        assert!(PrintSize::parse("nanx10in").is_err());
        assert!(PrintSize::parse("1000x10in").is_err());
        assert!(PrintSize::parse("2048px").is_err());
        assert_eq!(PrintSize::parse("100x100mm").unwrap().pixels(254.0), (1000, 1000));
    }

    /// A source that says it is a photographed film negative is printed
    /// through the film, whatever the recipe's paper says: the recipe
    /// does not carry the film, the negative does. In memory, in strips
    /// and turned it is the same print. The film that is the model's
    /// negative of a scene prints as that scene; its black edge is what
    /// the clear film prints. A look has no paper and stays as it is.
    #[test]
    fn a_film_negative_prints_through_its_description() {
        let (w, h) = (60, 40);
        let light =
            Plane::from_vec(w, h, (0..w * h).map(|i| 0.02 + 0.98 * ((i * 7) % 61) as f64 / 60.0).collect());
        let scene = Plane::from_vec(w, h, light.data.iter().map(|&n| crate::paper::film_scene(n)).collect());
        let film = serde_json::json!({
            "film": {"kind": "black-and-white", "base": [0.25, 0.2, 0.125], "source": "auto", "meter": []}
        });
        assert!(crate::film::FilmInfo::from_description(Some(&film)).is_some());
        let source = |plane, description: Option<&serde_json::Value>| PrintSource {
            plane,
            mask: None,
            orientation: 1,
            name: "t".into(),
            description: description.cloned(),
        };
        let pass = |recipe: &Recipe| PrintParams { recipe: recipe.clone(), ..PrintParams::default() };
        let recipe = Recipe {
            place: 0.5,
            dpi: 254.0,
            black_mm: 0.5,
            border_mm: 1.0,
            curve: crate::tone::Tone::Paper(crate::paper::SplitGrade::new(-0.5, 0.25)),
            ..Recipe::default()
        };
        let under = Recipe { curve: recipe.curve.clone().on_film(true), ..recipe.clone() };
        let said = render_planes(&source(&light, Some(&film)), &pass(&recipe));
        let set = render_planes(&source(&light, None), &pass(&under));
        let both = render_planes(&source(&light, Some(&film)), &pass(&under));
        assert_eq!(said.plane.data, set.plane.data);
        assert_eq!(said.plane.data, both.plane.data);
        // Without either it is the file's values printed as a scene.
        let as_scene = render_planes(&source(&light, None), &pass(&recipe));
        assert_ne!(said.plane.data, as_scene.plane.data);
        // The scene the film stands for: the same picture, another edge.
        let of_scene = render_planes(&source(&scene, None), &pass(&recipe));
        let tone = under.curve.compile();
        let paper_black = recipe.curve.compile().clear_film();
        let (px, py, black) = (said.info.picture_x, said.info.picture_y, said.info.black_px);
        assert!(black > 0 && px > black);
        for y in 0..said.plane.height {
            for x in 0..said.plane.width {
                let (a, b) = (said.plane.at(x, y), of_scene.plane.at(x, y));
                let picture = (px..px + w).contains(&x) && (py..py + h).contains(&y);
                let edge =
                    (px - black..px + w + black).contains(&x) && (py - black..py + h + black).contains(&y);
                if picture {
                    assert!((a - b).abs() < 1e-12, "({x}, {y}): {a} vs {b}");
                } else if edge {
                    assert_eq!(a, tone.clear_film());
                    assert_eq!(b, paper_black);
                } else {
                    assert_eq!((a, b), (tone.white(), tone.white()));
                }
            }
        }
        assert!(tone.clear_film() > paper_black);
        // The strips are the sheet.
        let rows = render_rows(&source(&light, Some(&film)), &pass(&recipe), 3, 20).unwrap();
        for y in 0..20 {
            assert_eq!(rows.row(y), said.plane.row(y + 3), "row {y}");
        }
        // Turned, it is the same print turned.
        let turned = Recipe { quarter_turns: 2, ..recipe.clone() };
        let half = render_planes(&source(&light, Some(&film)), &pass(&turned));
        let (sw, sh) = (said.plane.width, said.plane.height);
        for y in 0..sh {
            for x in 0..sw {
                assert_eq!(half.plane.at(x, y), said.plane.at(sw - 1 - x, sh - 1 - y));
            }
        }
        // The print says the recipe that was asked for, as it is written.
        let written = serde_json::to_string(&said.info.recipe).unwrap();
        assert_eq!(written, serde_json::to_string(&recipe).unwrap());
        // A look has no paper to expose.
        let look = Recipe { place: 0.5, ..Recipe::default() };
        assert!(look.curve.as_paper().is_none());
        let a = render_planes(&source(&light, Some(&film)), &pass(&look));
        let b = render_planes(&source(&light, None), &pass(&look));
        assert_eq!(a.plane.data, b.plane.data);
    }

    /// The recipe's 90° turns turn the print and nothing else: the picture
    /// with them is the picture without, turned, with its window, its
    /// straighten, its size and its burns on the same grain. The window
    /// alone is that to the bit. The card, the straighten and the size
    /// step compute along turned axes and agree to the last digits. The
    /// hand's dwell is a raster laid along the picture's axes, so a turned
    /// stroke is sampled on another grid: the two agree as far as that
    /// raster is fine, under a thousandth of the print's range here. The
    /// print says the recipe it was asked for and the orientation it
    /// applied.
    #[test]
    fn the_recipes_quarter_turns_turn_the_print() {
        use crate::burn::{Light, Tip};
        let (w, h) = (90, 60);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, 0.05 + 0.9 * ((x * 7 + y * 13) % 97) as f64 / 97.0);
            }
        }
        // One quarter turn clockwise, written out: the left column of the
        // turned picture is the bottom row of the other.
        let cw = |p: &Plane| {
            let mut out = Plane::zeros(p.height, p.width);
            for y in 0..out.height {
                for x in 0..out.width {
                    out.set(x, y, p.at(y, p.height - 1 - x));
                }
            }
            out
        };
        let print = |r: &Recipe, orientation: u16| {
            let src =
                PrintSource { plane: &plane, mask: None, orientation, name: "t".into(), description: None };
            render_planes(&src, &PrintParams { recipe: r.clone(), ..PrintParams::default() })
        };
        let window =
            Recipe { place: 0.3, crop: Some(CropRect { x: 10, y: 5, w: 50, h: 40 }), ..Recipe::on_paper() };
        let card = Recipe {
            burns: vec![Stroke::Card {
                x: 0.05,
                y: -0.1,
                angle: 30.0,
                travel: 0.2,
                feather: 0.03,
                stops: 1.0,
                light: Light::Both,
            }],
            ..window.clone()
        };
        let hand = Recipe {
            burns: vec![Stroke::Hand {
                tip: Tip { rx: 0.12, ry: 0.05, angle: 20.0, feather: 0.03 },
                stops: 1.0,
                light: Light::Both,
                points: vec![[-0.1, 0.05], [0.1, -0.05]],
            }],
            ..window.clone()
        };
        let straightened = Recipe { angle: 3.0, ..window.clone() };
        // The picture is 113 wide on a sheet of 131: nine pixels of paper
        // on either side, so the sheet turns onto itself as well.
        let sized = Recipe {
            size: Some(PrintSize::Physical { width_in: 1.31, height_in: 0.9 }),
            dpi: 100.0,
            ..window.clone()
        };
        let cases = [
            ("window", &window, 0.0),
            ("card", &card, 1e-12),
            ("hand", &hand, 2e-3),
            ("straighten", &straightened, 1e-12),
            ("sized", &sized, 1e-12),
        ];
        for (what, flat, tolerance) in cases {
            for orientation in [1u16, 6, 3] {
                let base = print(flat, orientation);
                for q in 1..=3u8 {
                    let r = Recipe { quarter_turns: q, ..flat.clone() };
                    let out = print(&r, orientation);
                    let want = (0..q).fold(base.plane.clone(), |p, _| cw(&p));
                    assert_eq!((out.plane.width, out.plane.height), (want.width, want.height));
                    let worst =
                        out.plane.data.iter().zip(&want.data).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
                    assert!(worst <= tolerance, "{what}, orientation {orientation}, {q} turns: {worst:e}");
                    assert_eq!(out.info.recipe, r);
                    assert_eq!(out.info.orientation_applied, rotated(orientation, q));
                }
            }
        }
        // The window is not the middle of the frame, so a turn that left
        // it behind would show.
        assert_ne!(
            print(&window, 1).plane.data,
            print(&Recipe { crop: None, ..window.clone() }, 1).plane.data
        );
    }

    /// The mask's two exact values through every way a print resamples
    /// it: the fixed estimator's "allowed" still reads as allowed and a
    /// burnt-out flag as a flag, on every pixel. In floating point the
    /// resampled 0.8 is not 0.8 on every pixel, nor the flag 1.
    #[test]
    fn the_masks_exact_values_survive_the_resampling() {
        use crate::usm::allows;
        let allowed = f64::from((crate::usm::MASK_THRESHOLD * 255.0).round() as u8) / 255.0;
        assert!(allows(allowed) && allows(254.0 / 255.0) && !allows(1.0) && !allows(203.0 / 255.0));
        let (w, h) = (97, 61);
        let flat = |v: f64| Plane::from_vec(w, h, vec![v; w * h]);
        let mut lost = Vec::new();
        let mut off_by_a_bit = 0;
        let mut check = |how: String, under: Plane, flag: Plane| {
            off_by_a_bit += under.data.iter().filter(|&&v| v < crate::usm::MASK_THRESHOLD).count();
            off_by_a_bit += flag.data.iter().filter(|&&v| v != 1.0).count();
            let n = under.data.iter().filter(|&&v| !allows(v)).count();
            let m = flag.data.iter().filter(|&&v| allows(v)).count();
            if n + m > 0 {
                lost.push(format!("{how}: {n} not allowed, {m} flags lost"));
            }
        };
        for (tw, th) in [(301, 189), (640, 402), (53, 33), (97, 200), (1000, 61), (31, 61)] {
            check(
                format!("resize to {tw}x{th}"),
                resize_with(&flat(allowed), tw, th, MASK_KERNEL),
                resize_with(&flat(1.0), tw, th, MASK_KERNEL),
            );
        }
        for angle in [0.7, -3.3, 12.0] {
            for (tw, th) in [(301, 189), (53, 33), (97, 61)] {
                let map = crate::straighten::print_map(w, h, angle, None, tw, th);
                check(
                    format!("straighten {angle} to {tw}x{th}"),
                    crate::straighten::warp_plane(&flat(allowed), &map, tw, th, MASK_KERNEL),
                    crate::straighten::warp_plane(&flat(1.0), &map, tw, th, MASK_KERNEL),
                );
            }
        }
        assert!(lost.is_empty(), "{lost:#?}");
        // What makes the 8-bit reading necessary: the values do move.
        assert!(off_by_a_bit > 0);
    }

    /// Richardson–Lucy on its own, without the unsharp mask after it,
    /// holds its planes all the same: an enlargement that deconvolves is
    /// not estimated as one that does not sharpen. The planes are the
    /// picture's, and there are five of them.
    #[test]
    fn memory_estimate_counts_deconvolution_without_usm() {
        let enlarged = |sharpen: Sharpen| {
            let mut recipe = Recipe::on_paper();
            recipe.size = Some(PrintSize::parse("150x100cm").unwrap());
            recipe.dpi = 300.0;
            recipe.sharpen = sharpen;
            let p = PrintParams { recipe, ..Default::default() };
            let lay = layout(6000, 4000, 1, &p);
            assert!(lay.resample_sigma_px > 0.0);
            (memory_estimate(6000, 4000, 1, &p) as f64, (lay.image_w * lay.image_h) as f64)
        };
        let (off, picture) = enlarged(Sharpen::Off);
        let (deconv, _) = enlarged(Sharpen::Deconv { passes: 3, usm_amount: 0.0 });
        let (both, _) = enlarged(Sharpen::Deconv { passes: 3, usm_amount: 0.5 });
        assert!(deconv >= 8.0 * 5.0 * picture, "{deconv} vs picture {picture}");
        assert!(deconv > 1.5 * off, "{deconv} vs {off} without sharpening");
        assert!(both >= deconv, "{both} with the mask vs {deconv}");
        // At native size nothing is deconvolved, and nothing is counted.
        let native = |sharpen: Sharpen| {
            let recipe = Recipe { sharpen, ..Recipe::on_paper() };
            memory_estimate(6000, 4000, 1, &PrintParams { recipe, ..Default::default() })
        };
        assert_eq!(native(Sharpen::Deconv { passes: 3, usm_amount: 0.0 }), native(Sharpen::Off));
    }

    #[test]
    fn memory_estimate_follows_the_sheet() {
        // 3 x 2 m at 300 dpi from a 24 MP negative, peak on: the sheet is
        // 837 MP and it is the picture. The peak runs before any sheet is
        // laid and holds the picture beside the two planes of its blur.
        let mut recipe = Recipe::on_paper();
        recipe.size = Some(PrintSize::parse("300x200cm").unwrap());
        recipe.dpi = 300.0;
        recipe.peak.on = true;
        recipe.peak.amount = 1.15;
        let p = PrintParams { recipe, ..Default::default() };
        let lay = layout(6000, 4000, 1, &p);
        let sheet = (lay.out_w * lay.out_h) as f64;
        let need = memory_estimate(6000, 4000, 1, &p) as f64;
        assert!(need >= 8.0 * 3.0 * sheet * 0.9, "{need} vs sheet {sheet}");
        assert!(need <= 8.0 * 3.0 * sheet * 1.2 + 2.0 * sheet, "{need} vs sheet {sheet}");
        assert!(need > 20e9 && need < 24e9, "{}", memory_text(need as u64));
        // Native size without peak: a few copies of the negative itself.
        let native = PrintParams { recipe: Recipe::on_paper(), ..Default::default() };
        let small = memory_estimate(6000, 4000, 1, &native);
        assert!(small < 24_000_000 * 8 * 4, "{small}");
        assert_eq!(memory_text(640_000_000), "640 MB");
        assert_eq!(memory_text(27_300_000_000), "27.3 GB");
    }

    /// A small picture on a large sheet with a masked USM: the mask stays
    /// the size of the picture and the sheet is laid once, after the
    /// sharpening, so the estimate is that one sheet either way.
    #[test]
    fn memory_estimate_holds_one_sheet_for_a_masked_usm() {
        // 60x40 px enlarged to 300x200 on a 3000x2000 sheet at 100 dpi:
        // the sheet is 100 times the picture.
        let mut recipe = Recipe::on_paper();
        recipe.size = Some(PrintSize::Physical { width_in: 30.0, height_in: 20.0 });
        recipe.dpi = 100.0;
        recipe.border_mm = 9.0 * 25.4;
        recipe.sharpen = Sharpen::Usm { amount: 1.0 };
        let p = PrintParams { recipe, ..Default::default() };
        let lay = layout(60, 40, 1, &p);
        assert_eq!((lay.image_w, lay.image_h, lay.out_w, lay.out_h), (300, 200, 3000, 2000));
        let sheet = (lay.out_w * lay.out_h) as f64;
        let picture = (lay.image_w * lay.image_h) as f64;
        let need = memory_estimate(60, 40, 1, &p) as f64;
        // One f64 sheet, the picture it was copied from, and the 16-bit copy.
        assert!(need >= 8.0 * sheet + 2.0 * sheet, "{need} vs sheet {sheet}");
        assert!(need < 8.0 * sheet + 2.0 * sheet + 8.0 * 2.0 * picture, "{need} vs picture {picture}");
        // Without sharpening the same one sheet is held: the mask is not another.
        let mut quiet = p.clone();
        quiet.recipe.sharpen = Sharpen::Off;
        let one = memory_estimate(60, 40, 1, &quiet) as f64;
        assert_eq!(need, one);
    }

    /// The strokes are counted once, on top of the planes. A recipe with
    /// none is the estimate it was; one moving hand and one soft card add
    /// what those two keep.
    #[test]
    fn memory_estimate_counts_the_strokes_a_print_holds() {
        use crate::burn::{held_bytes, Light, Tip};
        let bare = PrintParams { recipe: Recipe::on_paper(), ..Default::default() };
        let without = memory_estimate(400, 300, 1, &bare);
        let hand = Stroke::Hand {
            tip: Tip { rx: 0.12, ry: 0.05, angle: 20.0, feather: 0.02 },
            stops: 0.5,
            light: Light::Soft,
            points: vec![[-0.04, 0.0], [0.05, 0.02]],
        };
        let card = Stroke::Card {
            x: -0.05,
            y: 0.0,
            angle: 10.0,
            travel: 0.12,
            feather: 0.03,
            stops: -0.5,
            light: Light::Hard,
        };
        let strokes = vec![hand, card];
        let burned = PrintParams {
            recipe: Recipe { burns: strokes.clone(), ..Recipe::on_paper() },
            ..Default::default()
        };
        assert!(held_bytes(std::slice::from_ref(&strokes[0])) > 128);
        assert!(held_bytes(std::slice::from_ref(&strokes[1])) > 128);
        assert_eq!(memory_estimate(400, 300, 1, &burned), without + held_bytes(&strokes) as u64);
    }

    /// A plate holds the two finished sheets and the three source frames
    /// beside one pass; a small picture on a large sheet is bounded by
    /// the writer's three sheets and their 16-bit copy.
    #[test]
    fn plate_memory_estimate_holds_the_other_two_sheets() {
        let p = PrintParams { recipe: Recipe::on_paper(), ..Default::default() };
        let (w, h) = (6000usize, 4000usize);
        let one = memory_estimate(w, h, 1, &p);
        let plate = plate_memory_estimate(w, h, 1, &p);
        let frame = (w * h * 8) as u64;
        // Native size: the sheet is the frame.
        assert_eq!(plate, one + 2 * frame + 3 * frame);
        let mut big = p.clone();
        big.recipe.size = Some(PrintSize::Physical { width_in: 30.0, height_in: 20.0 });
        big.recipe.dpi = 100.0;
        big.recipe.border_mm = 9.0 * 25.4;
        let lay = layout(60, 40, 1, &big);
        let sheet_px = (lay.out_w * lay.out_h) as u64;
        assert_eq!(plate_memory_estimate(60, 40, 1, &big), sheet_px * 30);
    }

    /// A square picture has no way to turn the sheet: a landscape sheet
    /// stays landscape, a portrait one portrait, and the file is the sheet
    /// as given.
    #[test]
    fn a_square_picture_keeps_the_sheet_as_given() {
        let landscape = sized(PrintSize::Physical { width_in: 4.0, height_in: 3.0 });
        let lay = layout(500, 500, 1, &landscape);
        assert_eq!((lay.out_w, lay.out_h), (1200, 900));
        assert_eq!((lay.image_w, lay.image_h), (900, 900));
        assert_eq!((lay.picture_x, lay.picture_y), (150, 0));
        let portrait = sized(PrintSize::Physical { width_in: 3.0, height_in: 4.0 });
        let lay = layout(500, 500, 1, &portrait);
        assert_eq!((lay.out_w, lay.out_h), (900, 1200));
        assert_eq!((lay.picture_x, lay.picture_y), (0, 150));
        // A square sheet is not turned for anyone.
        let square = sized(PrintSize::Physical { width_in: 4.0, height_in: 4.0 });
        assert_eq!(layout(600, 400, 1, &square).out_w, 1200);
        assert_eq!(layout(400, 600, 1, &square).out_h, 1200);
        // A sheet of a different ratio still turns the picture's way.
        assert_eq!(layout(600, 400, 1, &portrait).out_w, 1200);
    }

    #[test]
    fn native_crop_is_the_window() {
        let full = Plane::from_vec(3, 2, vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6]);
        let cut = Plane::from_vec(2, 2, vec![0.2, 0.3, 0.5, 0.6]);
        let recipe =
            Recipe { crop: Some(crate::recipe::CropRect { x: 1, y: 0, w: 2, h: 2 }), ..Recipe::on_paper() };
        let via = render_planes(
            &PrintSource { plane: &full, mask: None, orientation: 1, name: "full".into(), description: None },
            &PrintParams { recipe: recipe.clone(), ..Default::default() },
        );
        let direct = render_planes(
            &PrintSource { plane: &cut, mask: None, orientation: 1, name: "cut".into(), description: None },
            &PrintParams { recipe: Recipe { crop: None, ..recipe }, ..Default::default() },
        );
        assert_eq!((via.plane.width, via.plane.height), (2, 2));
        assert_eq!(via.plane.data, direct.plane.data);
    }

    /// A straightened print is the frame, the crop a window on it, the
    /// sheet fitted from that window; the mask walks beside it; the box
    /// reads the same pixels as the whole sheet.
    #[test]
    fn straightened_print_is_the_frame_then_the_window() {
        use crate::recipe::CropRect;
        use crate::straighten::frame_size;
        let (w, h) = (120usize, 80usize);
        let mut full = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                full.set(x, y, 0.2 + 0.6 * ((x as f64 / 17.0).sin() * (y as f64 / 11.0).cos()).abs());
            }
        }
        let mask = Plane::from_vec(w, h, vec![1.0; w * h]);
        // Orientation 6 turns the plane to 80×120 before the straighten.
        let (fw, fh) = frame_size(h, w, -4.0);
        let recipe = Recipe { angle: -4.0, ..Recipe::on_paper() };
        let p = PrintParams { recipe: recipe.clone(), ..Default::default() };
        let lay = layout(w, h, 6, &p);
        assert_eq!((lay.image_w, lay.image_h), (fw, fh));
        let src = PrintSource {
            plane: &full,
            mask: Some(&mask),
            orientation: 6,
            name: "t".into(),
            description: None,
        };
        let out = render_planes(&src, &p);
        assert_eq!((out.plane.width, out.plane.height), (fw, fh));
        assert!(out.plane.data.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
        assert!(memory_estimate(w, h, 6, &p) > 0);

        // A crop on the frame and a sheet: the window's proportion, fitted.
        let crop = CropRect { x: 5, y: 7, w: 40, h: 60 };
        let recipe = Recipe {
            crop: Some(crop),
            size: Some(PrintSize::Physical { width_in: 2.0, height_in: 3.0 }),
            dpi: 100.0,
            ..recipe
        };
        let p = PrintParams { recipe, ..Default::default() };
        let lay = layout(w, h, 6, &p);
        assert_eq!((lay.image_w, lay.image_h), (200, 300));
        let out = render_planes(&src, &p);
        assert_eq!((out.plane.width, out.plane.height), (200, 300));

        // The loupe through the same map: its box equals the sheet there.
        let upright = orient(&full, 6);
        let (x0, y0, x1, y1) = loupe_source_rect(upright.width, upright.height, &p, 0.5, 0.5, 40);
        assert!(x1 > x0 && y1 > y0);
        let cut = window_plane(
            &upright,
            CropRect { x: x0 as u32, y: y0 as u32, w: (x1 - x0) as u32, h: (y1 - y0) as u32 },
        );
        let window = PlaneWindow {
            plane: &cut,
            origin_x: x0,
            origin_y: y0,
            full_w: upright.width,
            full_h: upright.height,
        };
        let boxed = sharpen_window(window, None, &p, 0.5, 0.5, 40).unwrap();
        assert_eq!((boxed.width, boxed.height), (40, 40));
        let g = loupe_geom(&lay, p.recipe.sharpen, 0.5, 0.5, 40, 0);
        for y in 0..40 {
            for x in 0..40 {
                let a = boxed.at(x, y);
                let b = out.plane.at(g.view_x + x, g.view_y + y);
                assert!((a - b).abs() < 1e-9, "{x},{y}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn deconvolution_runs_everywhere_the_mask_would_block_usm() {
        let (w, h) = (64, 32);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, if x < 32 { 0.2 } else { 0.8 });
            }
        }
        let mask = Plane::from_vec(w, h, vec![0.0; w * h]);
        let src = PrintSource {
            plane: &plane,
            mask: Some(&mask),
            orientation: 1,
            name: "step".into(),
            description: None,
        };
        // Native size has no enlargement blur, so the detail pass is a copy.
        // This print is enlarged, and the mask is black everywhere: deconvolution
        // still runs, USM does not.
        let enlarge = |sharpen| PrintParams {
            recipe: Recipe {
                sharpen,
                dpi: 100.0,
                size: Some(PrintSize::Physical { width_in: 2.0, height_in: 1.0 }),
                ..Recipe::default()
            },
            ..Default::default()
        };
        let base = render_planes(&src, &enlarge(Sharpen::Off));
        let deconv =
            enlarge(Sharpen::Deconv { passes: crate::deconv::DECONV_ITERATIONS as u32, usm_amount: 0.0 });
        let out = render_planes(&src, &deconv);
        assert!(out.info.resample_sigma_px > 0.0);
        assert_eq!(out.info.deconvolution_iterations, crate::deconv::DECONV_ITERATIONS as u32);
        assert!(!out.info.usm_masked);
        let contrast = |p: &Plane| {
            let row = p.row(p.height / 2);
            row.windows(2).map(|w| w[1] - w[0]).fold(0.0_f64, f64::max)
        };
        assert!(
            contrast(&out.plane) > contrast(&base.plane),
            "deconv {:.4} base {:.4}",
            contrast(&out.plane),
            contrast(&base.plane)
        );
        let masked = render_planes(&src, &enlarge(Sharpen::Usm { amount: 1.0 }));
        assert_eq!(masked.plane.data, base.plane.data);
    }

    /// A USM amount at native size does not use the mask: the description
    /// says it was not masked, and the pixels are the print without one.
    /// An enlargement whose kernel blurs does mask, as it always has.
    #[test]
    fn a_usm_at_native_size_does_not_use_the_mask() {
        let (w, h) = (48, 32);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, if x < w / 2 { 0.2 } else { 0.8 });
            }
        }
        // Black everywhere: if a USM did consult it, the edge would stay put.
        let mask = Plane::from_vec(w, h, vec![0.0; w * h]);
        fn source<'a>(plane: &'a Plane, mask: Option<&'a Plane>) -> PrintSource<'a> {
            PrintSource { plane, mask, orientation: 1, name: "step".into(), description: None }
        }
        let native = PrintParams {
            recipe: Recipe { sharpen: Sharpen::Usm { amount: 1.0 }, ..Recipe::on_paper() },
            ..Default::default()
        };
        let held = source(&plane, Some(&mask));
        let open = source(&plane, None);
        let with = render_planes(&held, &native);
        let without = render_planes(&open, &native);
        assert_eq!(with.info.resample_sigma_px, 0.0);
        assert!(!with.info.usm_masked);
        assert_eq!(with.plane.data, without.plane.data);
        let off = PrintParams {
            recipe: Recipe { sharpen: Sharpen::Off, ..native.recipe.clone() },
            ..native.clone()
        };
        assert_eq!(memory_estimate(w, h, 1, &native), memory_estimate(w, h, 1, &off));

        let enlarge = PrintParams {
            recipe: Recipe {
                sharpen: Sharpen::Usm { amount: 1.0 },
                dpi: 100.0,
                size: Some(PrintSize::Physical { width_in: 2.0, height_in: 1.0 }),
                ..Recipe::on_paper()
            },
            ..Default::default()
        };
        let big = render_planes(&held, &enlarge);
        assert!(big.info.resample_sigma_px > 0.0, "sigma {}", big.info.resample_sigma_px);
        assert!(big.info.usm_masked);
        let bare = render_planes(&open, &enlarge);
        assert_ne!(big.plane.data, bare.plane.data);
    }

    fn sized(size: PrintSize) -> PrintParams {
        PrintParams { recipe: Recipe { size: Some(size), ..Recipe::default() }, ..Default::default() }
    }

    #[test]
    fn layout_fits_the_upright_picture_into_the_box() {
        // 10 in square box at the default 300 dpi: 3000 px; 80 in: 24000 px.
        let p = sized(PrintSize::Physical { width_in: 10.0, height_in: 10.0 });
        assert_eq!(layout(4000, 3000, 1, &p).image_w, 3000);
        assert_eq!(layout(4000, 3000, 6, &p).image_h, 3000);
        let big = sized(PrintSize::Physical { width_in: 80.0, height_in: 80.0 });
        assert_eq!(layout(4000, 3000, 1, &big).image_w, 24000);
        assert_eq!(layout(4000, 3000, 1, &PrintParams::default()).image_w, 4000);
        assert!(is_jpeg_path(Path::new("a/b.JPG")) && !is_jpeg_path(Path::new("a/b.tif")));
    }

    /// A box built for a picture side is that picture plus the border, and
    /// `layout` gives the picture back: that side exactly, the other from
    /// the one scale `fit_dims` uses, and the file is the box with the
    /// picture centred in it.
    #[test]
    fn box_for_picture_round_trips_through_layout() {
        let dpi = 300.0;
        let cases = [(5504, 8256), (4032, 3024), (100, 99), (5, 4), (3, 5), (1, 1), (8256, 5504)];
        let pictures = [2, 3, 10, 50, 1772, 2400];
        let borders = [0, 1, 3, 15, 177];
        for (img_w, img_h) in cases {
            for picture in pictures {
                for border in borders {
                    check_picture_box(img_w, img_h, picture, border, dpi, true);
                    check_picture_box(img_w, img_h, picture, border, dpi, false);
                }
            }
        }
    }

    /// Test helper. Paper box, in pixels, whose fitted picture is exactly `picture_w` pixels
    /// wide. The height is that same scale, `round(img_h · picture_w / img_w)`,
    /// and `border` pixels of paper sit outside the picture on every side.
    ///
    /// The inner height is `ceil`, not the rounded height: `fit_dims` takes the
    /// tighter side, and a ceil keeps the width the tighter one, so the rounded
    /// height still fits inside the box.
    fn box_for_picture_width(img_w: usize, img_h: usize, picture_w: usize, border: usize) -> (usize, usize) {
        let picture_w = picture_w.max(1);
        let inner_h = (picture_w as f64 * img_h as f64 / img_w.max(1) as f64).ceil().max(1.0) as usize;
        (picture_w.saturating_add(2 * border), inner_h.saturating_add(2 * border))
    }

    /// Paper box, in pixels, whose fitted picture is exactly `picture_h` pixels
    /// tall. Mirror of [`box_for_picture_width`].
    fn box_for_picture_height(img_w: usize, img_h: usize, picture_h: usize, border: usize) -> (usize, usize) {
        let picture_h = picture_h.max(1);
        let inner_w = (picture_h as f64 * img_w as f64 / img_h.max(1) as f64).ceil().max(1.0) as usize;
        (inner_w.saturating_add(2 * border), picture_h.saturating_add(2 * border))
    }

    fn check_picture_box(
        img_w: usize,
        img_h: usize,
        picture: usize,
        border: usize,
        dpi: f64,
        drive_width: bool,
    ) {
        let (bw, bh) = if drive_width {
            box_for_picture_width(img_w, img_h, picture, border)
        } else {
            box_for_picture_height(img_w, img_h, picture, border)
        };
        let p = PrintParams {
            recipe: Recipe {
                size: Some(PrintSize::Physical { width_in: bw as f64 / dpi, height_in: bh as f64 / dpi }),
                dpi,
                border_mm: border as f64 / dpi * 25.4,
                ..Recipe::default()
            },
            ..Default::default()
        };
        assert_eq!(p.recipe.border_px(), border, "border px must survive the mm round trip");
        let lay = layout(img_w, img_h, 1, &p);
        let (got, other, along) =
            if drive_width { (lay.image_w, lay.image_h, img_h) } else { (lay.image_h, lay.image_w, img_w) };
        assert_eq!(
            got,
            picture,
            "{img_w}x{img_h} drive {} = {picture} border {border}",
            if drive_width { "width" } else { "height" }
        );
        let expect = (along as f64 * picture as f64 / (if drive_width { img_w } else { img_h }) as f64)
            .round() as usize;
        assert_eq!(other, expect.max(1), "the other side is the one scale");
        // The file is the box; the picture sits centred, at least the
        // border in from every edge (the box's ceil may leave one more
        // pixel of paper, split as evenly as a pixel splits).
        assert_eq!((lay.out_w, lay.out_h), (bw, bh));
        assert!(lay.picture_x >= border && lay.picture_y >= border);
        assert!(lay.picture_x - border <= 1 && lay.picture_y - border <= 1);
        assert_eq!(lay.picture_x, (bw - lay.image_w) / 2);
        assert_eq!(lay.picture_y, (bh - lay.image_h) / 2);
    }

    /// A sheet whose ratio is not the picture's keeps its size: the picture
    /// is fitted into what the rings leave and centred, the border is the
    /// least paper, the black edge lies against the picture, and the rest
    /// of the sheet is paper. The 1:1 box reads the same pixels.
    #[test]
    fn the_sheet_stays_and_the_picture_is_centred() {
        let (w, h) = (60, 40);
        let plane = Plane::from_vec(w, h, vec![0.5; w * h]);
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "flat".into(), description: None };
        // 10x8 in at 100 dpi with 1.2 in of border and 0.2 in of black: the
        // inner box is 720x520, the 3:2 picture 720x480, the sheet stays
        // 1000x800, the picture sits at (140, 160): 1.4 in of paper left and
        // right, the 1.2 asked for above and below.
        let p = PrintParams {
            recipe: Recipe {
                size: Some(PrintSize::Physical { width_in: 10.0, height_in: 8.0 }),
                dpi: 100.0,
                border_mm: 1.2 * 25.4,
                black_mm: 0.2 * 25.4,
                ..Recipe::default()
            },
            ..Default::default()
        };
        let lay = layout(w, h, 1, &p);
        assert_eq!((lay.image_w, lay.image_h), (720, 480));
        assert_eq!((lay.out_w, lay.out_h), (1000, 800));
        assert_eq!((lay.picture_x, lay.picture_y), (140, 160));
        assert_eq!((lay.border_px, lay.black_px), (120, 20));
        let out = render_planes(&src, &p);
        assert_eq!((out.plane.width, out.plane.height), (1000, 800));
        assert_eq!((out.info.picture_x, out.info.picture_y), (140, 160));
        let grey = 0.5f64.powf(1.0 / 2.2);
        // Paper to the black edge, black to the picture, picture inside.
        assert_eq!(out.plane.at(119, 400), 1.0);
        assert_eq!(out.plane.at(120, 400), 0.0);
        assert_eq!(out.plane.at(139, 400), 0.0);
        assert!((out.plane.at(140, 400) - grey).abs() < 1e-12);
        assert!((out.plane.at(859, 400) - grey).abs() < 1e-12);
        assert_eq!(out.plane.at(860, 400), 0.0);
        assert_eq!(out.plane.at(879, 400), 0.0);
        assert_eq!(out.plane.at(880, 400), 1.0);
        assert_eq!(out.plane.at(500, 139), 1.0);
        assert_eq!(out.plane.at(500, 140), 0.0);
        assert_eq!(out.plane.at(500, 159), 0.0);
        assert!((out.plane.at(500, 160) - grey).abs() < 1e-12);
        assert!((out.plane.at(500, 639) - grey).abs() < 1e-12);
        assert_eq!(out.plane.at(500, 640), 0.0);
        assert_eq!(out.plane.at(500, 660), 1.0);
        assert_eq!(out.plane.at(0, 0), 1.0);
        assert_eq!(out.plane.at(999, 799), 1.0);
        // The portrait sheet turned the picture's way is the same file.
        let turned = PrintParams {
            recipe: Recipe {
                size: Some(PrintSize::Physical { width_in: 8.0, height_in: 10.0 }),
                ..p.recipe.clone()
            },
            ..Default::default()
        };
        assert_eq!(layout(w, h, 1, &turned), lay);
        // The 1:1 box at the picture's corner shows the same sheet pixels.
        let full = out.plane;
        let window = PlaneWindow { plane: &plane, origin_x: 0, origin_y: 0, full_w: w, full_h: h };
        let view = 64;
        let boxed = sharpen_window(window, None, &p, 0.0, 0.0, view).unwrap();
        assert_eq!((boxed.width, boxed.height), (view, view));
        // The box is centred on the picture's first pixel, (140, 160), and
        // reads the sheet from (108, 128).
        for y in 0..view {
            for x in 0..view {
                assert!(
                    (boxed.at(x, y) - full.at(108 + x, 128 + y)).abs() < 1e-12,
                    "box {x},{y} vs sheet {},{}",
                    108 + x,
                    128 + y
                );
            }
        }
    }

    /// A recipe without a sheet (the pixels, rings added outside) said as
    /// a sheet of `pixels + 2·frame` at the dpi is the same file to the
    /// pixel: the desktop reads older recipes that way, and its 1:1 is the
    /// case without rings.
    #[test]
    fn the_pixels_with_their_rings_are_a_sheet() {
        for &(w, h) in &[(6048usize, 4024usize), (4024, 6048), (7, 3), (1, 1), (8256, 5504), (3000, 3000)] {
            for &dpi in &[300.0, 254.0, 72.0, 1200.0, 36.0, 333.333] {
                for &(border_mm, black_mm) in
                    &[(0.0, 0.0), (20.0, 0.0), (0.0, 3.0), (12.5, 2.0), (100.0, 100.0)]
                {
                    let bare = Recipe { dpi, border_mm, black_mm, ..Recipe::default() };
                    let frame = bare.frame_px();
                    let sheet = Recipe {
                        size: Some(PrintSize::Physical {
                            width_in: (w + 2 * frame) as f64 / dpi,
                            height_in: (h + 2 * frame) as f64 / dpi,
                        }),
                        ..bare.clone()
                    };
                    let a = layout(w, h, 1, &PrintParams { recipe: bare, ..Default::default() });
                    let b = layout(w, h, 1, &PrintParams { recipe: sheet, ..Default::default() });
                    assert_eq!((a.image_w, a.image_h), (w, h));
                    assert_eq!(
                        (b.image_w, b.image_h, b.out_w, b.out_h),
                        (a.image_w, a.image_h, a.out_w, a.out_h),
                        "{w}x{h} at {dpi} dpi, rings {border_mm}/{black_mm} mm"
                    );
                    assert_eq!(b.enlargement, 1.0);
                }
            }
        }
    }

    /// The border is taken from the paper, filled with the curve's white,
    /// and the picture sits centred inside it.
    #[test]
    fn border_is_paper_white_inside_the_paper() {
        let (w, h) = (60, 40);
        let plane = Plane::from_vec(w, h, vec![0.5; w * h]);
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "flat".into(), description: None };
        // 1 inch of border at 100 dpi on a 6x4 inch sheet: the 3:2 picture
        // fits the 400x200 inner box as 300x200, the file is the 600x400
        // sheet, and the picture sits centred at (150, 100).
        let p = PrintParams {
            recipe: Recipe {
                size: Some(PrintSize::Physical { width_in: 6.0, height_in: 4.0 }),
                dpi: 100.0,
                border_mm: 25.4,
                ..Recipe::default()
            },
            ..Default::default()
        };
        let lay = layout(w, h, 1, &p);
        assert_eq!(
            (lay.image_w, lay.image_h, lay.border_px, lay.out_w, lay.out_h),
            (300, 200, 100, 600, 400)
        );
        assert_eq!((lay.picture_x, lay.picture_y), (150, 100));
        let out = render_planes(&src, &p);
        assert_eq!((out.plane.width, out.plane.height), (600, 400));
        assert_eq!(out.info.border_px, 100);
        assert_eq!((out.info.width, out.info.height), (600, 400));
        let white = p.recipe.curve.compile().white();
        assert_eq!(white, 1.0);
        assert_eq!(out.plane.at(0, 0), 1.0);
        assert_eq!(out.plane.at(149, 399), 1.0);
        assert_eq!(out.plane.at(599, 0), 1.0);
        let grey = 0.5f64.powf(1.0 / 2.2);
        assert!((out.plane.at(150, 100) - grey).abs() < 1e-12);
        assert!((out.plane.at(449, 299) - grey).abs() < 1e-12);
        assert_eq!(out.plane.at(450, 299), 1.0);
        assert_eq!(out.plane.at(449, 300), 1.0);
        // A look with a damped paper white fills the border with that value;
        // on paper the border is unexposed paper, 1 whatever the exposures.
        let mut look = crate::calib::LookFile::neutral();
        look.points.last_mut().unwrap()[1] = 0.95;
        let p2 = PrintParams {
            recipe: Recipe { curve: crate::tone::Tone::Look(look), ..p.recipe.clone() },
            ..Default::default()
        };
        let out2 = render_planes(&src, &p2);
        assert!((out2.plane.at(0, 0) - 0.95).abs() < 1e-12);
        let p3 = PrintParams {
            recipe: Recipe {
                curve: crate::tone::Tone::Paper(crate::paper::SplitGrade::new(1.0, 1.0)),
                ..p.recipe.clone()
            },
            ..Default::default()
        };
        let out3 = render_planes(&src, &p3);
        assert_eq!(out3.plane.at(0, 0), 1.0);
        assert!(out3.plane.at(150, 100) < grey);
    }

    /// Both rings are added around the crop window. A pixel inside the crop
    /// is the same as a print of that window with no border. A pixel outside
    /// the crop is not on the sheet. Black sits against the picture; white
    /// is the outer edge. A black wider than the white is as wide as asked.
    #[test]
    fn black_edge_wraps_the_crop_and_leaves_its_pixels() {
        let (w, h) = (8, 6);
        let mut data = vec![0.5; w * h];
        data[0] = 0.9;
        data[2 * w + 3] = 0.25;
        let plane = Plane::from_vec(w, h, data);
        let recipe = Recipe {
            dpi: 254.0,
            border_mm: 2.0,
            black_mm: 1.0,
            crop: Some(crate::recipe::CropRect { x: 2, y: 1, w: 4, h: 3 }),
            ..Recipe::default()
        };
        assert_eq!((recipe.border_px(), recipe.black_px(), recipe.frame_px()), (20, 10, 30));
        let wider = Recipe { black_mm: 9.0, ..recipe.clone() };
        assert_eq!(wider.black_px(), 90);
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "crop".into(), description: None };
        let p = PrintParams { recipe, ..Default::default() };
        let lay = layout(w, h, 1, &p);
        assert_eq!((lay.image_w, lay.image_h, lay.black_px, lay.border_px), (4, 3, 10, 20));
        assert_eq!((lay.out_w, lay.out_h), (64, 63));
        let out = render_planes(&src, &p);
        assert_eq!((out.plane.width, out.plane.height), (64, 63));
        assert_eq!((out.info.border_px, out.info.black_px), (20, 10));
        assert_eq!(out.plane.at(0, 0), 1.0);
        assert_eq!(out.plane.at(19, 31), 1.0);
        assert_eq!(out.plane.at(20, 31), 0.0);
        assert_eq!(out.plane.at(29, 31), 0.0);
        let bare = Recipe { border_mm: 0.0, black_mm: 0.0, ..p.recipe.clone() };
        let bare_out = render_planes(&src, &PrintParams { recipe: bare, ..Default::default() });
        assert_eq!((bare_out.plane.width, bare_out.plane.height), (4, 3));
        assert!((out.plane.at(30, 30) - bare_out.plane.at(0, 0)).abs() < 1e-12);
        assert!((out.plane.at(31, 31) - bare_out.plane.at(1, 1)).abs() < 1e-12);
        assert!((out.plane.at(33, 32) - bare_out.plane.at(3, 2)).abs() < 1e-12);
        let outside = 0.9f64.powf(1.0 / 2.2);
        assert!(out.plane.data.iter().all(|v| (*v - outside).abs() > 1e-6));
    }

    /// The black edge stands on its own: with no white border the sheet is
    /// the picture inside black, and the outermost pixel is black.
    #[test]
    fn black_edge_alone_is_the_whole_frame() {
        let (w, h) = (8, 6);
        let plane = Plane::from_vec(w, h, vec![0.5; w * h]);
        let recipe = Recipe { dpi: 254.0, border_mm: 0.0, black_mm: 1.0, ..Recipe::default() };
        assert_eq!((recipe.border_px(), recipe.black_px(), recipe.frame_px()), (0, 10, 10));
        let src = PrintSource {
            plane: &plane,
            mask: None,
            orientation: 1,
            name: "black".into(),
            description: None,
        };
        let p = PrintParams { recipe, ..Default::default() };
        let lay = layout(w, h, 1, &p);
        assert_eq!((lay.out_w, lay.out_h, lay.black_px, lay.border_px), (28, 26, 10, 0));
        let out = render_planes(&src, &p);
        assert_eq!((out.plane.width, out.plane.height), (28, 26));
        assert_eq!(out.plane.at(0, 0), 0.0);
        assert_eq!(out.plane.at(9, 9), 0.0);
        assert_eq!(out.plane.at(27, 25), 0.0);
        let bare = Recipe { black_mm: 0.0, ..p.recipe.clone() };
        let bare_out = render_planes(&src, &PrintParams { recipe: bare, ..Default::default() });
        assert!((out.plane.at(10, 10) - bare_out.plane.at(0, 0)).abs() < 1e-12);
        assert!(out.plane.data.iter().all(|v| *v < 1.0));
    }

    /// A sheet of the picture's shape still leaves a strip beyond a uniform
    /// inset, because the hole's ratio is no longer the picture's. With no
    /// white border that strip is black. With both rings it stays paper,
    /// and the black edge stays the asked width against the picture. The
    /// picture does not move. The 1:1 box reads the same black.
    #[test]
    fn black_alone_fills_the_margin_the_inset_leaves() {
        let (w, h) = (40, 50);
        let plane = Plane::from_vec(w, h, vec![0.5; w * h]);
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "flat".into(), description: None };
        let sheet = PrintSize::Physical { width_in: 80.0 / 100.0, height_in: 100.0 / 100.0 };
        let black = PrintParams {
            recipe: Recipe {
                size: Some(sheet),
                dpi: 100.0,
                border_mm: 0.0,
                black_mm: 2.54,
                ..Recipe::default()
            },
            ..Default::default()
        };
        assert_eq!(black.recipe.black_px(), 10);
        let lay = layout(w, h, 1, &black);
        // Inner box 60×80, picture 60×75 at (10, 12): 10 px of black on the
        // sides, 12 and 13 above and below. The two and three beyond the
        // asked black used to be paper.
        assert_eq!((lay.image_w, lay.image_h, lay.picture_x, lay.picture_y), (60, 75, 10, 12));
        assert_eq!((lay.out_w, lay.out_h, lay.border_px, lay.black_px), (80, 100, 0, 10));
        let out = render_planes(&src, &black);
        assert_eq!(out.plane.at(0, 0), 0.0);
        assert_eq!(out.plane.at(0, 1), 0.0);
        assert_eq!(out.plane.at(40, 97), 0.0);
        assert_eq!(out.plane.at(40, 99), 0.0);
        assert_eq!(out.plane.at(9, 50), 0.0);
        let grey = 0.5f64.powf(1.0 / 2.2);
        assert!((out.plane.at(10, 12) - grey).abs() < 1e-12);
        assert!((out.plane.at(69, 86) - grey).abs() < 1e-12);
        let window = PlaneWindow { plane: &plane, origin_x: 0, origin_y: 0, full_w: w, full_h: h };
        let boxed = sharpen_window(window, None, &black, 0.0, 0.0, 32).unwrap();
        assert_eq!(boxed.at(0, 0), 0.0);
        // Both rings: the strip beyond the white border stays paper, and the
        // black edge stays 5 px against the picture.
        let both = PrintParams {
            recipe: Recipe { border_mm: 2.54, black_mm: 1.27, ..black.recipe.clone() },
            ..Default::default()
        };
        assert_eq!((both.recipe.border_px(), both.recipe.black_px()), (10, 5));
        let lay = layout(w, h, 1, &both);
        assert_eq!((lay.image_w, lay.image_h, lay.picture_x, lay.picture_y), (50, 63, 15, 18));
        let out = render_planes(&src, &both);
        assert_eq!(out.plane.at(40, 0), 1.0);
        assert_eq!(out.plane.at(40, 2), 1.0);
        assert_eq!(out.plane.at(40, 13), 0.0);
        assert_eq!(out.plane.at(40, 17), 0.0);
        assert!((out.plane.at(15, 18) - grey).abs() < 1e-12);
        assert_eq!(out.plane.at(40, 99), 1.0);
    }

    /// The centimetre picture stays the size that was asked. Black and white
    /// grow the sheet around it.
    #[test]
    fn black_and_white_are_added_around_the_picture() {
        let dpi = 300.0;
        let (img_w, img_h) = (5504, 8256);
        let picture = 2400usize;
        let white = 15usize;
        let black = 4usize;
        let frame = white + black;
        let (bw, bh) = box_for_picture_width(img_w, img_h, picture, frame);
        let p = PrintParams {
            recipe: Recipe {
                size: Some(PrintSize::Physical { width_in: bw as f64 / dpi, height_in: bh as f64 / dpi }),
                dpi,
                border_mm: white as f64 / dpi * 25.4,
                black_mm: black as f64 / dpi * 25.4,
                ..Recipe::default()
            },
            ..Default::default()
        };
        assert_eq!(p.recipe.border_px(), white);
        assert_eq!(p.recipe.black_px(), black);
        let lay = layout(img_w, img_h, 1, &p);
        assert_eq!(lay.image_w, picture);
        assert_eq!((lay.out_w, lay.out_h), (lay.image_w + 2 * frame, lay.image_h + 2 * frame));
    }

    /// Paper, table 4: the untouched recipe (the neutral look, place = 0,
    /// no size) is the run that never had the steps, the negative itself
    /// turned upright and encoded; the same recipe twice is the same picture; paper at
    /// its base exposure is a different picture from the neutral look.
    #[test]
    fn untouched_recipe_is_bit_identical_to_neutral() {
        let (w, h) = (48, 32);
        let plane = Plane::from_vec(w, h, (0..w * h).map(|i| (i % 97) as f64 / 96.0).collect());
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 6, name: "ramp".into(), description: None };
        let neutral = render_planes(&src, &PrintParams::default());
        let upright = orient(&plane, 6);
        assert_eq!((neutral.plane.width, neutral.plane.height), (upright.width, upright.height));
        for (v, x) in neutral.plane.data.iter().zip(&upright.data) {
            // The print's values are the display's: the linear negative through gamma 2.2.
            assert!((v - x.powf(1.0 / crate::zone::GAMMA)).abs() < 1e-12, "{v} from {x}");
        }
        let paper = PrintParams { recipe: Recipe::on_paper(), ..Default::default() };
        let a = render_planes(&src, &paper);
        let b = render_planes(&src, &paper);
        assert_eq!(a.plane.data, b.plane.data);
        assert_ne!(a.plane.data, neutral.plane.data);
        // A placed picture is a different one, and the description says so.
        let placed = PrintParams { recipe: Recipe { place: 0.5, ..Recipe::default() }, ..Default::default() };
        let out = render_planes(&src, &placed);
        assert_ne!(out.plane.data, neutral.plane.data);
        let json = serde_json::to_string(&out.info).unwrap();
        assert!(json.contains(r#""recipe":{"#) && json.contains(r#""place":0.5"#), "{json}");
    }

    #[test]
    fn orientation_round_trips() {
        let p = Plane::from_vec(3, 2, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(orient(&p, 1).data, p.data);
        let r = orient(&p, 6); // rotate 90° CW: 3x2 -> 2x3
        assert_eq!((r.width, r.height), (2, 3));
        assert_eq!(r.data, vec![4.0, 1.0, 5.0, 2.0, 6.0, 3.0]);
        let l = orient(&p, 8); // rotate 90° CCW
        assert_eq!(l.data, vec![3.0, 6.0, 2.0, 5.0, 1.0, 4.0]);
        let u = orient(&p, 3);
        assert_eq!(u.data, vec![6.0, 5.0, 4.0, 3.0, 2.0, 1.0]);
        // 6 then 8 is the identity.
        assert_eq!(orient(&r, 8).data, p.data);
    }

    #[test]
    fn rotate_cw_composes_with_every_orientation() {
        let p = Plane::from_vec(3, 2, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        for o in 1..=8u16 {
            let twice = orient(&orient(&p, o), 6);
            let once = orient(&p, rotate_cw(o));
            assert_eq!((twice.width, twice.height), (once.width, once.height), "orientation {o}");
            assert_eq!(twice.data, once.data, "orientation {o}");
        }
        assert_eq!(rotated(1, 4), 1);
        assert_eq!(rotated(1, 2), 3);
        // The 8-bit rotation matches `orient` with orientation 6 / 3 / 8.
        let g: Vec<u8> = p.data.iter().map(|&v| v as u8).collect();
        for (k, o) in [(1u8, 6u16), (2, 3), (3, 8)] {
            let (rw, rh, rg) = rotate_gray8_cw(3, 2, &g, k);
            let r = orient(&p, o);
            assert_eq!((rw, rh), (r.width, r.height));
            assert_eq!(rg, r.data.iter().map(|&v| v as u8).collect::<Vec<_>>());
        }
    }

    /// `upright_pixel` is the inverse of the lookup `orient` performs.
    #[test]
    fn upright_pixel_inverts_orient() {
        let (w, h) = (4, 3);
        let p = Plane::from_vec(w, h, (0..12).map(|i| i as f64).collect());
        for o in 1..=8u16 {
            let up = orient(&p, o);
            for sy in 0..h {
                for sx in 0..w {
                    let (ux, uy) = upright_pixel(o, w, h, sx, sy);
                    assert_eq!(up.at(ux, uy), p.at(sx, sy), "orientation {o} at {sx},{sy}");
                }
            }
        }
    }

    /// The loupe is the same pixels as the full print, including a resize,
    /// a border (paper white under the kernel) and both sharpening steps.
    /// Sharpening runs on an enlargement only, so the print is made three
    /// times: reduced, where the resize and the border are what is
    /// compared; enlarged, where the deconvolution and the USM are in the
    /// pixels; and enlarged through a straighten and a window, where the
    /// picture and the mask go through the turn with their two kernels.
    #[test]
    fn sharpen_window_matches_the_full_print() {
        let (w, h) = (36, 24);
        let mut plane = Plane::zeros(w, h);
        let mut mask = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, 0.15 + 0.7 * x as f64 / w as f64 + if y > 12 { 0.1 } else { 0.0 });
                mask.set(x, y, if x > 4 && x < 30 { 0.9 } else { 0.2 });
            }
        }
        let source = || PrintSource {
            plane: &plane,
            mask: Some(&mask),
            orientation: 1,
            name: "t".into(),
            description: None,
        };
        let window = CropRect { x: 3, y: 2, w: 27, h: 18 };
        for ((width_in, height_in), turn, sharpens) in
            [((0.22, 0.22), None, false), ((1.3, 1.0), None, true), ((1.3, 1.0), Some((2.5, window)), true)]
        {
            let mut recipe = Recipe::on_paper();
            if let Some((angle, crop)) = turn {
                recipe.angle = angle;
                recipe.crop = Some(crop);
            }
            recipe.dpi = 100.0;
            recipe.border_mm = 1.0;
            recipe.black_mm = 0.5;
            recipe.size = Some(PrintSize::Physical { width_in, height_in });
            recipe.resample = ResampleKernel::Lanczos3;
            recipe.sharpen = Sharpen::Deconv { passes: 2, usm_amount: 0.6 };
            recipe.place = 0.25;
            let params = PrintParams { recipe, ..PrintParams::default() };
            let full = render_planes(&source(), &params);
            let lay = layout(w, h, 1, &params);
            assert_eq!(lay.enlargement > 1.0, sharpens);
            // Whether the sharpening is in these pixels: the same print
            // without it.
            let mut unsharpened = params.clone();
            unsharpened.recipe.sharpen = Sharpen::Off;
            let plain = render_planes(&source(), &unsharpened);
            let moved =
                full.plane.data.iter().zip(&plain.plane.data).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert_eq!(moved > 1e-3, sharpens, "the sharpening moved the print by {moved}");
            for (nx, ny) in [(0.5, 0.5), (0.0, 0.0), (1.0, 1.0), (0.1, 0.85)] {
                let (sx, sy, ex, ey) = loupe_source_rect(w, h, &params, nx, ny, 11);
                assert!(ex > sx && ey > sy);
                let mut lc = Plane::zeros(ex - sx, ey - sy);
                let mut mc = Plane::zeros(ex - sx, ey - sy);
                for y in 0..lc.height {
                    for x in 0..lc.width {
                        lc.set(x, y, plane.at(sx + x, sy + y));
                        mc.set(x, y, mask.at(sx + x, sy + y));
                    }
                }
                let got = sharpen_window(
                    PlaneWindow { plane: &lc, origin_x: sx, origin_y: sy, full_w: w, full_h: h },
                    Some(PlaneWindow { plane: &mc, origin_x: sx, origin_y: sy, full_w: w, full_h: h }),
                    &params,
                    nx,
                    ny,
                    11,
                )
                .expect("loupe window");
                let g = loupe_geom(
                    &lay,
                    params.recipe.sharpen,
                    nx,
                    ny,
                    11,
                    peak_halo_px(&params.recipe, lay.enlargement),
                );
                for y in 0..got.height {
                    for x in 0..got.width {
                        let expect = full.plane.at(g.view_x + x, g.view_y + y);
                        let v = got.at(x, y);
                        assert!(
                            (v - expect).abs() < 1e-9,
                            "{width_in} in, {turn:?}, at {nx},{ny} +{x},{y}: {v} vs {expect}"
                        );
                    }
                }
            }
        }
    }

    /// A burn is drawn on the negative. Whatever the window, the turn and
    /// the size, the print's dark spot lands where that point of the
    /// negative lands; and the print box shows the same pixels as the
    /// full print.
    #[test]
    fn a_burn_sits_on_the_negative_through_every_map() {
        use crate::burn::{Light, Tip};
        let (w, h) = (60, 40);
        let plane = Plane::from_vec(w, h, vec![0.3; w * h]);
        // The unit is 60: centre (0.25, 0) is the upright point (45, 20), six pixels wide.
        let burn = Stroke::Hand {
            tip: Tip { rx: 0.1, ry: 0.1, angle: 0.0, feather: 0.02 },
            stops: 1.5,
            light: Light::Both,
            points: vec![[0.25, 0.0]],
        };
        fn source(p: &Plane) -> PrintSource<'_> {
            PrintSource { plane: p, mask: None, orientation: 1, name: "t".into(), description: None }
        }
        let centroid = |out: &Plane, plain: f64| -> (f64, f64) {
            let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
            for y in 0..out.height {
                for x in 0..out.width {
                    let d = plain - out.at(x, y);
                    if d > 1e-6 {
                        sx += d * (x as f64 + 0.5);
                        sy += d * (y as f64 + 0.5);
                        n += d;
                    }
                }
            }
            (sx / n, sy / n)
        };
        let plain = Recipe::on_paper().curve.compile().eval(0.3);
        // 1:1, no window: the spot is at (45, 20).
        let flat = Recipe { burns: vec![burn.clone()], ..Recipe::on_paper() };
        let out =
            render_planes(&source(&plane), &PrintParams { recipe: flat.clone(), ..PrintParams::default() });
        assert_eq!((out.plane.width, out.plane.height), (w, h));
        let (cx, cy) = centroid(&out.plane, plain);
        assert!((cx - 45.0).abs() < 0.05 && (cy - 20.0).abs() < 0.05, "{cx},{cy}");
        assert_eq!(out.plane.at(5, 20), plain, "far from the hole nothing changes");
        assert!(out.plane.at(45, 20) < plain - 0.05, "inside it the print is darker");
        // A stroke of no stops is no stroke: the bits of the print without it.
        let before = render_planes(
            &source(&plane),
            &PrintParams { recipe: Recipe::on_paper(), ..PrintParams::default() },
        );
        let Stroke::Hand { tip, light, points, .. } = burn.clone() else { unreachable!() };
        let idle = Stroke::Hand { tip, stops: 0.0, light, points };
        let none = render_planes(
            &source(&plane),
            &PrintParams {
                recipe: Recipe { burns: vec![idle], ..Recipe::on_paper() },
                ..PrintParams::default()
            },
        );
        assert_eq!(before.plane.data, none.plane.data);
        // A window from (30, 10): the spot is at (15, 10) of the print.
        let cropped = Recipe { crop: Some(CropRect { x: 30, y: 10, w: 30, h: 20 }), ..flat.clone() };
        let out = render_planes(&source(&plane), &PrintParams { recipe: cropped, ..PrintParams::default() });
        let (cx, cy) = centroid(&out.plane, plain);
        assert!((cx - 15.0).abs() < 0.05 && (cy - 10.0).abs() < 0.05, "{cx},{cy}");
        // A turn and an enlargement: the spot, mapped back through the
        // print's map, is still that point of the negative.
        let turned = Recipe {
            angle: 7.0,
            size: Some(PrintSize::Physical { width_in: 1.2, height_in: 0.8 }),
            dpi: 100.0,
            ..flat.clone()
        };
        let params = PrintParams { recipe: turned.clone(), ..PrintParams::default() };
        let out = render_planes(&source(&plane), &params);
        let lay = layout(w, h, 1, &params);
        let map = crate::straighten::print_map(w, h, 7.0, None, lay.image_w, lay.image_h);
        let (cx, cy) = centroid(&out.plane, plain);
        let (ux, uy) = map.apply(cx, cy);
        assert!((ux - 45.0).abs() < 0.3 && (uy - 20.0).abs() < 0.3, "{ux},{uy}");
        // The print box of that turned, enlarged, burned print is the print.
        for (nx, ny) in [(0.5, 0.5), (0.75, 0.5), (0.1, 0.9)] {
            let (sx, sy, ex, ey) = loupe_source_rect(w, h, &params, nx, ny, 15);
            assert!(ex > sx && ey > sy);
            let mut lc = Plane::zeros(ex - sx, ey - sy);
            for y in 0..lc.height {
                for x in 0..lc.width {
                    lc.set(x, y, plane.at(sx + x, sy + y));
                }
            }
            let got = sharpen_window(
                PlaneWindow { plane: &lc, origin_x: sx, origin_y: sy, full_w: w, full_h: h },
                None,
                &params,
                nx,
                ny,
                15,
            )
            .expect("loupe window");
            let g = loupe_geom(
                &lay,
                params.recipe.sharpen,
                nx,
                ny,
                15,
                peak_halo_px(&params.recipe, lay.enlargement),
            );
            for y in 0..got.height {
                for x in 0..got.width {
                    let expect = out.plane.at(g.view_x + x, g.view_y + y);
                    assert_eq!(got.at(x, y).to_bits(), expect.to_bits(), "at {nx},{ny} +{x},{y}");
                }
            }
        }
        assert_eq!(burn_text(&flat.burns), "1 burn: hand +1.50");
        let soft = Stroke::Card {
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            travel: 0.0,
            feather: 0.0,
            stops: -0.5,
            light: Light::Soft,
        };
        assert_eq!(burn_text(&[burn, soft]), "2 burns: hand +1.50, card -0.50 soft");
    }

    /// Size, dpi and a kernel narrower than Lanczos-3 must not read outside
    /// the crop. The mask has its own kernel ([`MASK_KERNEL`]) and is only
    /// resampled for USM; doing it for every print walks off the window and
    /// kills the loupe thread.
    #[test]
    fn loupe_follows_size_dpi_and_kernel() {
        let (w, h) = (48, 32);
        let mut plane = Plane::zeros(w, h);
        let mut mask = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, ((x * 3 + y * 5) % 17) as f64 / 16.0);
                mask.set(x, y, if x > 2 { 0.9 } else { 0.1 });
            }
        }
        let points = [(0.5, 0.5), (0.0, 0.0), (1.0, 1.0), (0.08, 0.92)];
        let sharpens = [
            Sharpen::Off,
            Sharpen::Usm { amount: 0.5 },
            Sharpen::Deconv { passes: 2, usm_amount: 0.0 },
            Sharpen::Deconv { passes: 1, usm_amount: 0.25 },
        ];
        for kernel in ResampleKernel::ALL {
            // A reduction, and two enlargements at two resolutions.
            for (dpi, width_in) in [(100.0, 0.7), (300.0, 1.2), (600.0, 0.5)] {
                for sharpen in sharpens {
                    let mut recipe = Recipe::on_paper();
                    recipe.dpi = dpi;
                    recipe.resample = kernel;
                    recipe.sharpen = sharpen;
                    recipe.border_mm = 2.0;
                    recipe.black_mm = 1.0;
                    recipe.size =
                        Some(PrintSize::Physical { width_in, height_in: width_in * h as f64 / w as f64 });
                    let params = PrintParams { recipe, ..PrintParams::default() };
                    let full = render_planes(
                        &PrintSource {
                            plane: &plane,
                            mask: Some(&mask),
                            orientation: 1,
                            name: "t".into(),
                            description: None,
                        },
                        &params,
                    );
                    let lay = layout(w, h, 1, &params);
                    // The rings leave a picture larger than the box.
                    assert!(lay.image_w > 16 && lay.image_h > 16, "{}×{}", lay.image_w, lay.image_h);
                    for (nx, ny) in points {
                        let (sx, sy, ex, ey) = loupe_source_rect(w, h, &params, nx, ny, 16);
                        let (lc, mc) = if ex > sx && ey > sy {
                            let mut lc = Plane::zeros(ex - sx, ey - sy);
                            let mut mc = Plane::zeros(ex - sx, ey - sy);
                            for y in 0..lc.height {
                                for x in 0..lc.width {
                                    lc.set(x, y, plane.at(sx + x, sy + y));
                                    mc.set(x, y, mask.at(sx + x, sy + y));
                                }
                            }
                            (lc, mc)
                        } else {
                            (plane.clone(), mask.clone())
                        };
                        let origin_x = if ex > sx { sx } else { 0 };
                        let origin_y = if ey > sy { sy } else { 0 };
                        let got = sharpen_window(
                            PlaneWindow { plane: &lc, origin_x, origin_y, full_w: w, full_h: h },
                            Some(PlaneWindow { plane: &mc, origin_x, origin_y, full_w: w, full_h: h }),
                            &params,
                            nx,
                            ny,
                            16,
                        )
                        .expect("loupe window");
                        let g = loupe_geom(
                            &lay,
                            sharpen,
                            nx,
                            ny,
                            16,
                            peak_halo_px(&params.recipe, lay.enlargement),
                        );
                        assert_eq!((got.width, got.height), (g.view_w, g.view_h));
                        for y in 0..got.height {
                            for x in 0..got.width {
                                let expect = full.plane.at(g.view_x + x, g.view_y + y);
                                let v = got.at(x, y);
                                assert!(
                                    (v - expect).abs() < 1e-9,
                                    "{kernel:?} {dpi} dpi {sharpen:?} at {nx},{ny} +{x},{y}: {v} vs {expect}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn step_source() -> Plane {
        let (w, h) = (32usize, 8usize);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in w / 2..w {
                plane.set(x, y, 1.0);
            }
        }
        plane
    }

    /// 32×8 enlarged to 100×25 (3.125×) at 300 dpi, viewed from 2 m so the
    /// arc-minute radius is several pixels and the enlargement σ is not.
    fn enlarged_step(sharpen: Sharpen) -> (Plane, Layout) {
        let plane = step_source();
        let params = PrintParams {
            recipe: Recipe {
                sharpen,
                dpi: 300.0,
                resample: ResampleKernel::BSpline,
                size: Some(PrintSize::Physical { width_in: 100.0 / 300.0, height_in: 25.0 / 300.0 }),
                ..Recipe::default()
            },
            viewing_distance_mm: Some(2000.0),
            ..Default::default()
        };
        let out = render_planes(
            &PrintSource {
                plane: &plane,
                mask: None,
                orientation: 1,
                name: "step".into(),
                description: None,
            },
            &params,
        );
        let lay = layout(plane.width, plane.height, 1, &params);
        (out.plane, lay)
    }

    fn flats_and_edge(row: &[f64]) -> (f64, f64, usize) {
        let left = row[..8].iter().sum::<f64>() / 8.0;
        let right = row[row.len() - 8..].iter().sum::<f64>() / 8.0;
        let mid = 0.5 * (left + right);
        let mut edge = 1usize;
        for i in 1..row.len() {
            if (row[i - 1] - mid) * (row[i] - mid) <= 0.0 {
                edge = i;
                break;
            }
        }
        (left, right, edge)
    }

    #[test]
    fn native_and_downscale_sharpening_copies_the_picture() {
        let plane = step_source();
        let run = |sharpen, size: Option<PrintSize>| {
            let params = PrintParams {
                recipe: Recipe { sharpen, size, ..Recipe::default() },
                viewing_distance_mm: Some(2000.0),
                ..Default::default()
            };
            render_planes(
                &PrintSource {
                    plane: &plane,
                    mask: None,
                    orientation: 1,
                    name: "step".into(),
                    description: None,
                },
                &params,
            )
            .plane
        };
        let native = run(Sharpen::Off, None);
        assert_eq!(run(Sharpen::Usm { amount: 1.5 }, None).data, native.data);
        assert_eq!(run(Sharpen::Deconv { passes: 10, usm_amount: 1.0 }, None).data, native.data);
        let small = Some(PrintSize::Physical { width_in: 0.05, height_in: 0.02 });
        let shrunk = run(Sharpen::Off, small);
        assert_eq!(run(Sharpen::Usm { amount: 1.5 }, small).data, shrunk.data);
        assert_eq!(run(Sharpen::Deconv { passes: 10, usm_amount: 0.5 }, small).data, shrunk.data);
    }

    #[test]
    fn enlargement_sharpening_stays_on_the_edge() {
        let (plain, lay) = enlarged_step(Sharpen::Off);
        assert!(lay.enlargement > 3.0 && lay.enlargement < 3.3, "{}", lay.enlargement);
        assert!((lay.resample_sigma_px - 0.515 * lay.enlargement).abs() < 1e-9);
        assert!(lay.usm_radius_px > 6.0, "arc-minute radius {}", lay.usm_radius_px);
        assert!(lay.resample_sigma_px < 2.0, "detail σ {}", lay.resample_sigma_px);

        let row = plain.row(plain.height / 2);
        let (left, right, edge) = flats_and_edge(row);
        let step = right - left;
        let width = |samples: &[f64]| {
            let (_, _, e) = flats_and_edge(samples);
            let mut lo = e;
            let mut hi = e;
            let a = left + 0.1 * step;
            let b = left + 0.9 * step;
            while lo > 0 && samples[lo] > a {
                lo -= 1;
            }
            while hi + 1 < samples.len() && samples[hi] < b {
                hi += 1;
            }
            hi - lo
        };
        let plain_w = width(row);

        let (deconv, _) = enlarged_step(Sharpen::Deconv { passes: 3, usm_amount: 0.0 });
        let drow = deconv.row(deconv.height / 2);
        assert!(width(drow) < plain_w, "deconv {} vs plain {}", width(drow), plain_w);
        for dx in [12, 16] {
            for x in [edge - dx, edge + dx] {
                assert!(
                    (drow[x] - row[x]).abs() < 0.02 * step,
                    "deconv halo at {x} (edge {edge}): {} vs {}",
                    drow[x],
                    row[x]
                );
            }
        }

        let (usm, _) = enlarged_step(Sharpen::Usm { amount: 0.5 });
        let urow = usm.row(usm.height / 2);
        let mut peak_at = 0usize;
        let mut peak = 0.0;
        for (i, (u, p)) in urow.iter().zip(row).enumerate() {
            let d = (u - p).abs();
            if d > peak {
                peak = d;
                peak_at = i;
            }
        }
        // The boost sits on the shoulder of the ramp, a few pixels off the
        // 50 % point. A viewing-distance halo of ~7 px would still be up
        // well past that.
        assert!((peak_at as isize - edge as isize).abs() <= 6, "boost at {peak_at}, edge {edge}");
        for dx in [14, 18] {
            for x in [edge - dx, edge + dx] {
                assert!(
                    (urow[x] - row[x]).abs() < 0.01 * step,
                    "usm halo at {x} (edge {edge}, σ {:.2}): {} vs {}",
                    lay.resample_sigma_px,
                    urow[x],
                    row[x]
                );
            }
        }
    }

    /// A stored radius of 1 px is 2 px on a 2× print and 0.5 px on a half-size print.
    #[test]
    fn the_print_scale_multiplies_the_peak_radius() {
        assert!((peak_print_radius(1.4, 1.0) - 1.4).abs() < 1e-12);
        assert!((peak_print_radius(1.4, 0.5) - 0.7).abs() < 1e-12);
        assert!((peak_print_radius(1.4, 2.0) - 2.8).abs() < 1e-12);

        let (w, h) = (32, 24);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, if x < w / 2 { 0.2 } else { 0.8 });
            }
        }
        let mut recipe = Recipe::on_paper();
        recipe.dpi = 100.0;
        recipe.size = Some(PrintSize::Physical { width_in: 0.64, height_in: 0.48 });
        recipe.peak.on = true;
        recipe.peak.radius = 1.0;
        recipe.peak.amount = 0.8;
        let params = PrintParams { recipe, ..PrintParams::default() };
        let lay = layout(w, h, 1, &params);
        assert!((lay.enlargement - 2.0).abs() < 1e-9, "{}", lay.enlargement);
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "t".into(), description: None };
        let got = render_planes(&src, &params);
        let mut bare = params.clone();
        bare.recipe.peak.on = false;
        let plain = render_planes(&src, &bare);
        let mut picture = Plane::zeros(lay.image_w, lay.image_h);
        for y in 0..lay.image_h {
            picture.row_mut(y).copy_from_slice(&plain.plane.row(y)[..lay.image_w]);
        }
        let expect = unsharp(&picture, 2.0, 0.8, None);
        let y = lay.image_h / 2;
        for x in 0..lay.image_w {
            let a = got.plane.at(x, y);
            let b = expect.at(x, y);
            assert!((a - b).abs() < 1e-9, "x {x}: {a} vs {b}");
        }

        let mut small = params.clone();
        small.recipe.size = Some(PrintSize::Physical { width_in: 0.16, height_in: 0.12 });
        let lay = layout(w, h, 1, &small);
        assert!((lay.enlargement - 0.5).abs() < 1e-9, "{}", lay.enlargement);
        let got = render_planes(&src, &small);
        let mut bare = small.clone();
        bare.recipe.peak.on = false;
        let plain = render_planes(&src, &bare);
        let mut picture = Plane::zeros(lay.image_w, lay.image_h);
        for y in 0..lay.image_h {
            picture.row_mut(y).copy_from_slice(&plain.plane.row(y)[..lay.image_w]);
        }
        let expect = unsharp(&picture, 0.5, 0.8, None);
        let y = lay.image_h / 2;
        for x in 0..lay.image_w {
            let a = got.plane.at(x, y);
            let b = expect.at(x, y);
            assert!((a - b).abs() < 1e-9, "half-size x {x}: {a} vs {b}");
        }
    }

    /// Peak on a plate: each positive is sharpened like the grey print,
    /// so a grey edge stays grey after it, and a coloured edge is lifted
    /// in every channel. A lamp on top shifts one channel and nothing else.
    #[test]
    fn peak_sharpens_every_positive_of_a_plate() {
        use crate::plate::{PlateInfo, PlateSpace, PlateWeights};
        let (w, h) = (72, 48);
        let step = |lo: f64, hi: f64| {
            let mut p = Plane::zeros(w, h);
            for y in 0..h {
                for x in 0..w {
                    p.set(x, y, if x < w / 2 { lo } else { hi });
                }
            }
            p
        };
        let grey = step(0.15, 0.75);
        let mut recipe = Recipe::on_paper();
        recipe.dpi = 254.0;
        recipe.peak.on = true;
        recipe.peak.radius = 1.0;
        recipe.peak.amount = 0.8;
        let params = PrintParams { recipe, ..PrintParams::default() };
        let mut quiet = params.clone();
        quiet.recipe.peak.on = false;
        fn src(plane: &Plane) -> PrintSource<'_> {
            PrintSource { plane, mask: None, orientation: 1, name: "t".into(), description: None }
        }
        let pi = PlateInfo::new(&PlateWeights::channels(), PlateSpace::AdobeRgb, h);

        // Grey plate: three equal positives, sharpened alike.
        let out = render_plate([src(&grey), src(&grey), src(&grey)], &pi, &params);
        let sheet = out.plate.as_ref().unwrap();
        assert_eq!(out.plane.data, sheet.green.data, "grey stays grey under peak");
        assert_eq!(sheet.green.data, sheet.blue.data);
        let mono = render_planes(&src(&grey), &params);
        assert_eq!(out.plane.data, mono.plane.data, "a positive is the grey print");
        let plain = render_planes(&src(&grey), &quiet);
        let edge = w / 2;
        assert!((out.plane.at(edge, h / 2) - plain.plane.at(edge, h / 2)).abs() > 1e-3, "peak did run");

        // Coloured plate: a red edge, a flat green, a blue step the other way.
        let red = step(0.1, 0.9);
        let green = step(0.4, 0.4);
        let blue = step(0.7, 0.2);
        let out = render_plate([src(&red), src(&green), src(&blue)], &pi, &params);
        let still = render_plate([src(&red), src(&green), src(&blue)], &pi, &quiet);
        let sheet = out.plate.as_ref().unwrap();
        let flat = still.plate.as_ref().unwrap();
        assert!((out.plane.at(edge, h / 2) - still.plane.at(edge, h / 2)).abs() > 1e-3, "red edge lifted");
        assert!((sheet.blue.at(edge, h / 2) - flat.blue.at(edge, h / 2)).abs() > 1e-3, "blue edge lifted");
        assert!(
            (sheet.green.at(edge, h / 2) - flat.green.at(edge, h / 2)).abs() < 1e-9,
            "flat green untouched"
        );
        for ch in [&sheet.green, &flat.green] {
            let v = ch.at(0, 0);
            assert!(ch.data.iter().all(|&x| (x - v).abs() < 1e-9), "green is a flat field");
        }

        // A red lamp on the sharpened plate: red moves, green and blue as before.
        let mut lit = params.clone();
        lit.lamps = [0.3, 0.0, 0.0];
        let warm = render_plate([src(&red), src(&green), src(&blue)], &pi, &lit);
        let ws = warm.plate.as_ref().unwrap();
        assert_eq!(ws.green.data, sheet.green.data);
        assert_eq!(ws.blue.data, sheet.blue.data);
        assert!(warm.plane.data.iter().zip(&out.plane.data).all(|(a, b)| a >= b));
        assert!(warm.plane.data.iter().zip(&out.plane.data).any(|(a, b)| a > b));
        assert_eq!(warm.info.plate.as_ref().unwrap().lamps, [0.3, 0.0, 0.0]);
        // The lamp is said once, beside the recipe: the recipe written
        // into the print is the one asked for, its placing without the lamp.
        assert_eq!(warm.info.recipe, lit.recipe);
    }

    /// Peak lifts the picture and leaves the paper. The 1:1 box is those
    /// same pixels, including where the box sits on the border.
    #[test]
    fn peak_matches_the_loupe_and_leaves_the_border() {
        let (w, h) = (72, 48);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, if x < w / 2 { 0.15 } else { 0.75 });
            }
        }
        let mut recipe = Recipe::on_paper();
        recipe.dpi = 254.0;
        recipe.border_mm = 1.0;
        recipe.black_mm = 0.5;
        recipe.peak.on = true;
        recipe.peak.radius = 1.0;
        recipe.peak.amount = 0.8;
        let params = PrintParams { recipe, ..PrintParams::default() };
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "t".into(), description: None };
        let full = render_planes(&src, &params);
        let frame = full.info.border_px + full.info.black_px;
        assert!(frame >= 5, "frame {frame}");
        let mut quiet = params.clone();
        quiet.recipe.peak.on = false;
        let plain = render_planes(&src, &quiet);
        assert_eq!(full.plane.at(0, 0), plain.plane.at(0, 0), "paper");
        assert_eq!(
            full.plane.at(full.info.border_px, 2),
            plain.plane.at(full.info.border_px, 2),
            "black edge"
        );
        let inside = frame + 4;
        let y = frame + h / 2;
        assert!((full.plane.at(inside, y) - plain.plane.at(inside, y)).abs() < 1e-6, "flat field");
        let edge = frame + w / 2;
        assert!(
            (full.plane.at(edge, y) - plain.plane.at(edge, y)).abs() > 1e-3,
            "edge {} vs {}",
            full.plane.at(edge, y),
            plain.plane.at(edge, y)
        );

        let lay = layout(w, h, 1, &params);
        for (nx, ny) in [(0.5, 0.5), (0.0, 0.0), (1.0, 1.0), (0.5, 0.0)] {
            let (sx, sy, ex, ey) = loupe_source_rect(w, h, &params, nx, ny, 15);
            let (lc, origin_x, origin_y) = if ex > sx && ey > sy {
                let mut lc = Plane::zeros(ex - sx, ey - sy);
                for yy in 0..lc.height {
                    for xx in 0..lc.width {
                        lc.set(xx, yy, plane.at(sx + xx, sy + yy));
                    }
                }
                (lc, sx, sy)
            } else {
                (plane.clone(), 0, 0)
            };
            let got = sharpen_window(
                PlaneWindow { plane: &lc, origin_x, origin_y, full_w: w, full_h: h },
                None,
                &params,
                nx,
                ny,
                15,
            )
            .expect("loupe");
            let g = loupe_geom(
                &lay,
                params.recipe.sharpen,
                nx,
                ny,
                15,
                peak_halo_px(&params.recipe, lay.enlargement),
            );
            assert_eq!((got.width, got.height), (g.view_w, g.view_h));
            for yy in 0..got.height {
                for xx in 0..got.width {
                    let expect = full.plane.at(g.view_x + xx, g.view_y + yy);
                    let v = got.at(xx, yy);
                    assert!((v - expect).abs() < 1e-9, "at {nx},{ny} +{xx},{yy}: {v} vs {expect}");
                }
            }
        }
    }

    /// A small print on paper with both rings, so the sheet holds paper
    /// white, the black edge and a ramp between them, and where it is
    /// written.
    fn ringed_print(name: &str) -> (PrintOutput, PrintParams, PathBuf) {
        let mut plane = Plane::zeros(48, 32);
        for (i, v) in plane.data.iter_mut().enumerate() {
            *v = 0.002 + 0.9 * (i % 48) as f64 / 47.0;
        }
        let recipe = Recipe { border_mm: 1.0, black_mm: 0.5, dpi: 254.0, ..Recipe::on_paper() };
        let p = PrintParams { recipe, ..Default::default() };
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "t".into(), description: None };
        let out = render_planes(&src, &p);
        assert_eq!((out.plane.width, out.plane.height), (48 + 30, 32 + 30));
        let dir = std::env::temp_dir().join(format!("mimizan-print-files-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        (out, p, dir)
    }

    /// The same sheet as a plate of `space`: its green and blue positives
    /// a little apart from the red one, so the channels can be told apart.
    fn as_plate(out: &PrintOutput, space: crate::plate::PlateSpace) -> PrintOutput {
        let shifted = |by: f64| {
            let mut p = out.plane.clone();
            p.data.iter_mut().for_each(|v| *v = (*v * by).clamp(0.0, 1.0));
            p
        };
        PrintOutput {
            plane: out.plane.clone(),
            info: out.info.clone(),
            plate: Some(PlateSheet { green: shifted(0.9), blue: shifted(0.8), space }),
        }
    }

    /// A TIFF as it lies on the disk: channels, bits, samples scaled to
    /// [0, 1], the profile and the description.
    struct ReadBack {
        channels: usize,
        bits: u8,
        samples: Vec<f64>,
        icc: Vec<u8>,
        description: serde_json::Value,
    }

    fn read_back(path: &Path) -> ReadBack {
        use tiff::decoder::{Decoder, DecodingResult};
        use tiff::tags::Tag;
        let mut dec = Decoder::new(std::fs::File::open(path).unwrap()).unwrap();
        let (channels, bits) = match dec.colortype().unwrap() {
            tiff::ColorType::Gray(b) => (1, b),
            tiff::ColorType::RGB(b) => (3, b),
            other => panic!("unexpected colour type {other:?}"),
        };
        let samples = match dec.read_image().unwrap() {
            DecodingResult::U8(v) => v.iter().map(|&s| f64::from(s) / 255.0).collect(),
            DecodingResult::U16(v) => v.iter().map(|&s| f64::from(s) / 65535.0).collect(),
            _ => panic!("unexpected sample type"),
        };
        let icc = dec.get_tag_u8_vec(Tag::IccProfile).unwrap();
        let description =
            serde_json::from_str(&dec.get_tag_ascii_string(Tag::ImageDescription).unwrap()).unwrap();
        ReadBack { channels, bits, samples, icc, description }
    }

    /// The light a print value stands for.
    fn light(v: f64) -> f64 {
        v.powf(crate::zone::GAMMA)
    }

    /// The file the archive keeps is what it was: one grey channel of 16
    /// bits, the print's values as they are, the grey gamma 2.2 profile.
    #[test]
    fn the_default_file_is_the_sixteen_bit_grey_sheet() {
        let (out, p, dir) = ringed_print("default");
        let path = dir.join("print.tif");
        write(&out, &path, &p).unwrap();
        let back = read_back(&path);
        assert_eq!((back.channels, back.bits), (1, 16));
        assert_eq!(back.icc, crate::icc::gray_profile(GrayTrc::Gamma(2.2)));
        assert_eq!(back.description["look_encoding"], "gamma22");
        for (s, v) in back.samples.iter().zip(&out.plane.data) {
            assert!((s - v).abs() <= 0.5 / 65535.0 + 1e-12, "{s} for {v}");
        }
        // Paper white at the sheet's corner, the black edge inside the border.
        assert_eq!(back.samples[0], 1.0);
        assert_eq!(back.samples[12 * out.plane.width + 12], 0.0);
    }

    /// A grey sheet for a service that prints no greyscale file: three
    /// equal channels on the sRGB curve under the sRGB profile, and the
    /// light each sample stands for is the light of the grey print. In 8
    /// bits the same, to that depth.
    #[test]
    fn a_grey_sheet_as_rgb_is_three_equal_channels_in_srgb() {
        let (out, p, dir) = ringed_print("rgb");
        let srgb = crate::icc::rgb_profile(crate::plate::PlateSpace::Srgb, GrayTrc::Srgb);
        for (eight_bit, bits, step) in [(false, 16, 1.0 / 65535.0), (true, 8, 1.0 / 255.0)] {
            let path = dir.join(format!("rgb{bits}.tif"));
            write_as(&out, &path, &p, FileOptions { eight_bit, rgb: true }).unwrap();
            let back = read_back(&path);
            assert_eq!((back.channels, back.bits), (3, bits));
            assert_eq!(back.samples.len(), 3 * out.plane.data.len());
            assert_eq!(back.icc, srgb);
            assert_eq!(back.description["look_encoding"], "srgb");
            assert_eq!(
                profile_name(&p.recipe, None, FileOptions { eight_bit, rgb: true }),
                "sRGB IEC61966-2.1"
            );
            for (px, v) in back.samples.as_chunks::<3>().0.iter().zip(&out.plane.data) {
                assert!(px[0] == px[1] && px[1] == px[2], "not grey: {px:?}");
                let want = crate::kodak::srgb_encode(light(*v));
                assert!((px[0] - want).abs() <= 0.5 * step + 1e-12, "{} for {want}", px[0]);
            }
            // White stays the paper and black stays black.
            assert_eq!(back.samples[0], 1.0);
            assert_eq!(back.samples[3 * (12 * out.plane.width + 12)], 0.0);
        }
        // At 16 bits the light read through the sRGB curve is the print's.
        let back = read_back(&dir.join("rgb16.tif"));
        for (px, v) in back.samples.as_chunks::<3>().0.iter().zip(&out.plane.data) {
            assert!((crate::kodak::srgb_decode(px[0]) - light(*v)).abs() < 2e-5);
        }
    }

    /// The 8-bit TIFF of a grey sheet stays one grey channel with the
    /// grey profile and the print's own values.
    #[test]
    fn an_eight_bit_tiff_is_the_same_sheet_in_eight_bits() {
        let (out, p, dir) = ringed_print("eight");
        let path = dir.join("print.tif");
        write_as(&out, &path, &p, FileOptions { eight_bit: true, rgb: false }).unwrap();
        let back = read_back(&path);
        assert_eq!((back.channels, back.bits), (1, 8));
        assert_eq!(back.icc, crate::icc::gray_profile(GrayTrc::Gamma(2.2)));
        assert_eq!(back.description["recipe"]["border_mm"], 1.0);
        for (s, v) in back.samples.iter().zip(&out.plane.data) {
            assert!((s - v).abs() <= 0.5 / 255.0 + 1e-12, "{s} for {v}");
        }
        // The file is a third of the 16-bit RGB one and half the grey one.
        let grey16 = dir.join("grey16.tif");
        write(&out, &grey16, &p).unwrap();
        let size = |p: &Path| std::fs::metadata(p).unwrap().len();
        assert!(size(&path) < size(&grey16));
    }

    /// A plate in sRGB is a true sRGB file: the sRGB curve in the samples
    /// and in the profile. A plate in the Adobe space keeps the print's
    /// values, which are that space's own gamma, under the profile that
    /// says it is compatible.
    #[test]
    fn a_plate_is_written_in_the_curve_of_its_space() {
        use crate::plate::PlateSpace;
        let (grey, p, dir) = ringed_print("plate");
        let n = grey.plane.data.len();

        let out = as_plate(&grey, PlateSpace::Srgb);
        let sheet = out.plate.as_ref().unwrap();
        let path = dir.join("srgb.tif");
        write(&out, &path, &p).unwrap();
        let back = read_back(&path);
        assert_eq!((back.channels, back.bits), (3, 16));
        assert_eq!(back.icc, crate::icc::rgb_profile(PlateSpace::Srgb, GrayTrc::Srgb));
        assert_eq!(back.description["look_encoding"], "srgb");
        // What a screen is given to show this file: the same number.
        let gamma = crate::calib::LookEncoding::Gamma22;
        let on_srgb = sample_curve(Some(PlateSpace::Srgb), gamma);
        assert_eq!(on_srgb, GrayTrc::Srgb);
        for i in 0..n {
            for (c, plane) in [&out.plane, &sheet.green, &sheet.blue].into_iter().enumerate() {
                let want = crate::kodak::srgb_encode(light(plane.data[i]));
                assert!((back.samples[3 * i + c] - want).abs() <= 0.5 / 65535.0 + 1e-12);
                let code = (file_sample(plane.data[i], on_srgb) * 65535.0).round();
                assert_eq!(code, (back.samples[3 * i + c] * 65535.0).round(), "sample {i} channel {c}");
            }
        }

        let out = as_plate(&grey, PlateSpace::AdobeRgb);
        let sheet = out.plate.as_ref().unwrap();
        let path = dir.join("adobe.tif");
        write_as(&out, &path, &p, FileOptions { eight_bit: true, rgb: false }).unwrap();
        let back = read_back(&path);
        assert_eq!((back.channels, back.bits), (3, 8));
        // The Adobe file and the grey sheet hold the print's own values.
        let on_adobe = sample_curve(Some(PlateSpace::AdobeRgb), gamma);
        assert_eq!((on_adobe, sample_curve(None, gamma)), (GrayTrc::Gamma(2.2), GrayTrc::Gamma(2.2)));
        for i in 0..n {
            for (c, plane) in [&out.plane, &sheet.green, &sheet.blue].into_iter().enumerate() {
                let code = (file_sample(plane.data[i], on_adobe) * 255.0).round();
                assert_eq!(code, (back.samples[3 * i + c] * 255.0).round(), "sample {i} channel {c}");
                assert_eq!(file_sample(plane.data[i], on_adobe), plane.data[i].clamp(0.0, 1.0));
            }
        }
        // A look without an encoding is linear in every file, on the screen too.
        let none = crate::calib::LookEncoding::None;
        assert_eq!(sample_curve(Some(PlateSpace::Srgb), none), GrayTrc::Linear);
        assert_eq!(file_sample(0.25, GrayTrc::Linear), 0.25);
        // The ends stay the ends, and the curve only moves the shadows much.
        assert_eq!(file_sample(0.0, on_srgb), 0.0);
        assert!((file_sample(1.0, on_srgb) - 1.0).abs() < 1e-12);
        assert_eq!((file_sample(1.0, on_srgb) * 65535.0).round(), 65535.0);
        assert!(file_sample(0.1, on_srgb) < 0.1 && (file_sample(0.5, on_srgb) - 0.5).abs() < 0.01);
        assert_eq!(back.icc, crate::icc::rgb_profile(PlateSpace::AdobeRgb, GrayTrc::Gamma(2.2)));
        assert_eq!(back.description["look_encoding"], "gamma22");
        let file = FileOptions::default();
        assert_eq!(
            profile_name(&p.recipe, Some(PlateSpace::AdobeRgb), file),
            "compatible with Adobe RGB (1998)"
        );
        assert_eq!(profile_name(&p.recipe, Some(PlateSpace::Srgb), file), "sRGB IEC61966-2.1");
        assert_eq!(profile_name(&p.recipe, None, file), "mimizan gray gamma 2.2");
        // A look without an encoding stays linear in either file.
        let look = crate::calib::LookFile {
            encoding: crate::calib::LookEncoding::None,
            ..crate::calib::LookFile::neutral()
        };
        let linear = Recipe { curve: crate::tone::Tone::Look(look), ..Recipe::default() };
        assert_eq!(
            profile_name(&linear, Some(PlateSpace::Srgb), file),
            "mimizan plate sRGB primaries, linear"
        );
        for i in 0..n {
            for (c, plane) in [&out.plane, &sheet.green, &sheet.blue].into_iter().enumerate() {
                assert!((back.samples[3 * i + c] - plane.data[i]).abs() <= 0.5 / 255.0 + 1e-12);
            }
        }
    }

    /// A JPEG states a side in two bytes. A sheet past that is refused
    /// before the name is touched: the print that stood there stays.
    #[test]
    fn a_sheet_too_long_for_a_jpeg_is_refused_and_the_earlier_file_stays() {
        let (out, p, dir) = ringed_print("jpeg-side");
        let path = dir.join("print.jpg");
        write(&out, &path, &p).unwrap();
        let earlier = std::fs::read(&path).unwrap();
        assert!(jpeg_holds(JPEG_SIDE_MAX, 1) && !jpeg_holds(JPEG_SIDE_MAX + 1, 1) && !jpeg_holds(0, 1));

        let long =
            PrintOutput { plane: Plane::zeros(JPEG_SIDE_MAX + 1, 1), info: out.info.clone(), plate: None };
        let refused = write(&long, &path, &p).unwrap_err().to_string();
        assert!(refused.contains("65535") && refused.contains("65536 x 1"), "{refused}");
        assert_eq!(std::fs::read(&path).unwrap(), earlier);
        // The same sheet is a TIFF without a word.
        write(&long, &dir.join("print.tif"), &p).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The JPEG follows the same choice: grey with the grey profile, or
    /// RGB in sRGB when the sheet is asked for as RGB.
    #[test]
    fn the_jpeg_is_grey_or_rgb_as_asked() {
        use image::ImageDecoder;
        let (out, p, dir) = ringed_print("jpeg");
        let open = |path: &Path| {
            let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
            let mut dec = image::codecs::jpeg::JpegDecoder::new(file).unwrap();
            let icc = dec.icc_profile().unwrap().expect("a profile");
            let colour = dec.color_type();
            let mut buf = vec![0u8; dec.total_bytes() as usize];
            dec.read_image(&mut buf).unwrap();
            (colour, icc, buf)
        };
        let grey = dir.join("grey.jpg");
        write(&out, &grey, &p).unwrap();
        let (colour, icc, buf) = open(&grey);
        assert_eq!(colour, image::ColorType::L8);
        assert_eq!(icc, crate::icc::gray_profile(GrayTrc::Gamma(2.2)));
        assert_eq!(buf.len(), out.plane.data.len());

        let rgb = dir.join("rgb.jpg");
        // The JPEG is 8 bits whatever the TIFF's depth is set to.
        write_as(&out, &rgb, &p, FileOptions { eight_bit: false, rgb: true }).unwrap();
        let (colour, icc, buf) = open(&rgb);
        assert_eq!(colour, image::ColorType::Rgb8);
        assert_eq!(icc, crate::icc::rgb_profile(crate::plate::PlateSpace::Srgb, GrayTrc::Srgb));
        assert_eq!(buf.len(), 3 * out.plane.data.len());
        // Quality 100 without subsampling: grey within a few steps, and
        // close to the sRGB value of the print.
        for (px, v) in buf.as_chunks::<3>().0.iter().zip(&out.plane.data) {
            let (lo, hi) = (px.iter().min().unwrap(), px.iter().max().unwrap());
            assert!(hi - lo <= 2, "not grey: {px:?}");
            let want = crate::kodak::srgb_encode(light(*v)) * 255.0;
            assert!((f64::from(px[1]) - want).abs() <= 4.0, "{} for {want}", px[1]);
        }
    }

    /// Every strip of the sheet is the same samples as the whole print, and
    /// the TIFF those strips write is the file the whole sheet writes.
    /// The description's `ms` is the one field two exports do not share.
    #[test]
    fn strips_match_the_whole_print_to_the_sample() {
        use crate::burn::{Light, Stroke, Tip};
        use crate::plate::{PlateFilters, PlateInfo, PlateSpace};
        let (w, h) = (36, 24);
        let mut plane = Plane::zeros(w, h);
        let mut mask = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, 0.05 + 0.8 * ((x * 3 + y * 5) % 17) as f64 / 16.0);
                mask.set(x, y, if x > 4 && x < 30 && y > 2 { 0.85 } else { 0.15 });
            }
        }
        let burn = Stroke::Hand {
            tip: Tip { rx: 0.12, ry: 0.08, angle: 0.4, feather: 0.03 },
            stops: 0.8,
            light: Light::Both,
            points: vec![[0.2, -0.1], [0.0, 0.15]],
        };
        let mut cases: Vec<(&str, Recipe, u16, bool)> = Vec::new();
        for kernel in ResampleKernel::ALL {
            for (width_in, height_in, name) in [(1.4, 1.0, "enlarge"), (0.22, 0.18, "shrink")] {
                let mut recipe = Recipe::on_paper();
                recipe.dpi = 100.0;
                recipe.size = Some(PrintSize::Physical { width_in, height_in });
                recipe.resample = kernel;
                recipe.border_mm = 1.0;
                recipe.black_mm = 0.4;
                recipe.place = 0.15;
                recipe.sharpen = Sharpen::Deconv { passes: 2, usm_amount: 0.35 };
                recipe.peak.on = true;
                recipe.peak.amount = 0.4;
                cases.push((name, recipe, 1, true));
            }
        }
        let mut native = Recipe::on_paper();
        native.sharpen = Sharpen::Off;
        cases.push(("native", native, 1, true));
        let mut turned = Recipe::on_paper();
        turned.dpi = 80.0;
        turned.size = Some(PrintSize::Physical { width_in: 1.1, height_in: 0.8 });
        turned.angle = 1.25;
        turned.crop = Some(CropRect { x: 2, y: 1, w: 28, h: 18 });
        turned.resample = ResampleKernel::Lanczos3;
        turned.sharpen = Sharpen::Deconv { passes: 1, usm_amount: 0.2 };
        turned.burns = vec![burn.clone()];
        cases.push(("turn-crop-burn", turned, 1, true));
        // A crop that does not start in the corner, without a turn: the
        // strips read the crop, and the burn and the mask lie where the
        // whole print has them.
        let mut cut = Recipe::on_paper();
        cut.dpi = 90.0;
        cut.size = Some(PrintSize::Physical { width_in: 1.2, height_in: 0.9 });
        cut.crop = Some(CropRect { x: 9, y: 6, w: 22, h: 15 });
        cut.resample = ResampleKernel::Lanczos3;
        cut.sharpen = Sharpen::Deconv { passes: 1, usm_amount: 0.3 };
        cut.burns = vec![burn.clone()];
        cases.push(("crop-burn", cut.clone(), 1, true));
        cut.size = Some(PrintSize::Physical { width_in: 0.12, height_in: 0.09 });
        cases.push(("crop-shrink", cut.clone(), 1, true));
        let mut cut_native = Recipe::on_paper();
        cut_native.sharpen = Sharpen::Off;
        cut_native.crop = Some(CropRect { x: 9, y: 6, w: 22, h: 15 });
        cases.push(("crop-native", cut_native, 1, false));
        cut.quarter_turns = 1;
        cases.push(("crop-quarter", cut, 6, true));
        let mut side = Recipe::on_paper();
        side.dpi = 72.0;
        side.size = Some(PrintSize::Physical { width_in: 0.9, height_in: 0.7 });
        side.quarter_turns = 1;
        side.resample = ResampleKernel::Mitchell;
        cases.push(("quarter", side, 1, false));
        let mut upright = Recipe::on_paper();
        upright.dpi = 90.0;
        upright.size = Some(PrintSize::Physical { width_in: 1.0, height_in: 0.8 });
        upright.resample = ResampleKernel::CatmullRom;
        upright.sharpen = Sharpen::Deconv { passes: 1, usm_amount: 0.5 };
        cases.push(("orientation", upright, 6, true));
        let mut plain = Recipe::on_paper();
        plain.dpi = 100.0;
        plain.size = Some(PrintSize::Physical { width_in: 1.2, height_in: 0.9 });
        plain.resample = ResampleKernel::BSpline;
        plain.sharpen = Sharpen::Off;
        cases.push(("no-mask", plain, 1, false));

        let mut label_n = 0u32;
        for (name, recipe, orientation, with_mask) in cases {
            label_n += 1;
            let label = format!("{label_n} {name} {:?}", recipe.resample);
            let src = PrintSource {
                plane: &plane,
                mask: with_mask.then_some(&mask),
                orientation,
                name: "strip-test".into(),
                description: None,
            };
            let params = PrintParams { recipe, ..PrintParams::default() };
            let full = render_planes(&src, &params);
            let mut y = 0;
            while y < full.plane.height {
                let n = 7.min(full.plane.height - y);
                let band = render_rows(&src, &params, y, n).unwrap_or_else(|e| panic!("{label}: {e}"));
                assert_eq!((band.width, band.height), (full.plane.width, n), "{label}");
                for row in 0..n {
                    for x in 0..band.width {
                        assert_eq!(band.at(x, row), full.plane.at(x, y + row), "{label} at {x},{}", y + row);
                    }
                }
                y += n;
            }
            for y in [0, full.plane.height / 2, full.plane.height - 1] {
                let band = render_rows(&src, &params, y, 1).unwrap();
                assert_eq!(band.row(0), full.plane.row(y), "{label} row {y}");
            }
            let whole = render_rows(&src, &params, 0, full.plane.height).unwrap();
            assert_eq!(whole.data, full.plane.data, "{label} whole sheet");
        }

        // The file: one enlarged, sharpened sheet, then 8 bit, grey-as-RGB, and a plate.
        let mut recipe = Recipe::on_paper();
        recipe.dpi = 100.0;
        recipe.size = Some(PrintSize::Physical { width_in: 1.3, height_in: 1.0 });
        recipe.border_mm = 1.0;
        recipe.black_mm = 0.5;
        recipe.resample = ResampleKernel::Lanczos3;
        recipe.sharpen = Sharpen::Deconv { passes: 2, usm_amount: 0.4 };
        recipe.place = 0.1;
        let src = PrintSource {
            plane: &plane,
            mask: Some(&mask),
            orientation: 1,
            name: "strip-test".into(),
            description: None,
        };
        let params = PrintParams { recipe: recipe.clone(), ..PrintParams::default() };
        let full = render_planes(&src, &params);
        let dir = std::env::temp_dir().join(format!("mimizan-strips-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let same_file = |kind: &str, file: FileOptions| {
            let whole = dir.join(format!("{kind}-whole.tif"));
            let strips = dir.join(format!("{kind}-strips.tif"));
            write_as(&full, &whole, &params, file).unwrap();
            write_in_strips(&src, &params, &strips, file).unwrap();
            let (a, b) = (read_back(&whole), read_back(&strips));
            assert_eq!(a.channels, b.channels, "{kind}");
            assert_eq!(a.bits, b.bits, "{kind}");
            assert_eq!(a.samples, b.samples, "{kind}");
            assert_eq!(a.icc, b.icc, "{kind}");
            let mut da = a.description;
            let mut db = b.description;
            da["ms"] = serde_json::json!(0);
            db["ms"] = serde_json::json!(0);
            assert_eq!(da, db, "{kind}");
        };
        same_file("grey16", FileOptions::default());
        same_file("grey8", FileOptions { eight_bit: true, rgb: false });
        same_file("rgb16", FileOptions { eight_bit: false, rgb: true });
        let err = write_in_strips(&src, &params, &dir.join("no.jpg"), FileOptions::default()).unwrap_err();
        assert!(err.to_string().contains("JPEG"), "{err}");

        let green = {
            let mut p = plane.clone();
            p.data.iter_mut().for_each(|v| *v *= 0.8);
            p
        };
        let blue = {
            let mut p = plane.clone();
            p.data.iter_mut().for_each(|v| *v *= 0.6);
            p
        };
        let pi = PlateInfo {
            frames: vec!["blue".into(), "green".into(), "red".into()],
            frame_height: h,
            filters: PlateFilters::Camera,
            space: PlateSpace::AdobeRgb,
            weights: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        };
        let mut plate_params = params.clone();
        plate_params.lamps = [0.15, -0.1, 0.05];
        let red_src = PrintSource {
            plane: &plane,
            mask: Some(&mask),
            orientation: 1,
            name: "strip-test".into(),
            description: None,
        };
        let green_src = PrintSource {
            plane: &green,
            mask: Some(&mask),
            orientation: 1,
            name: "strip-test".into(),
            description: None,
        };
        let blue_src = PrintSource {
            plane: &blue,
            mask: Some(&mask),
            orientation: 1,
            name: "strip-test".into(),
            description: None,
        };
        let printed = render_plate([red_src, green_src, blue_src], &pi, &plate_params);
        let whole = dir.join("plate-whole.tif");
        let strips = dir.join("plate-strips.tif");
        write_as(&printed, &whole, &plate_params, FileOptions::default()).unwrap();
        fn again<'a>(p: &'a Plane, mask: &'a Plane) -> PrintSource<'a> {
            PrintSource {
                plane: p,
                mask: Some(mask),
                orientation: 1,
                name: "strip-test".into(),
                description: None,
            }
        }
        write_plate_in_strips(
            [again(&plane, &mask), again(&green, &mask), again(&blue, &mask)],
            &pi,
            &plate_params,
            &strips,
            FileOptions::default(),
        )
        .unwrap();
        let (a, b) = (read_back(&whole), read_back(&strips));
        assert_eq!(a.samples, b.samples, "plate");
        assert_eq!(a.icc, b.icc, "plate");
        let mut da = a.description;
        let mut db = b.description;
        da["ms"] = serde_json::json!(0);
        db["ms"] = serde_json::json!(0);
        assert_eq!(da, db, "plate");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The enlargement that does not fit in one plane is a legal strip, and
    /// the band it would sharpen stays inside the strip budget. A sheet that
    /// is only wide, so one row is already huge, is refused before any
    /// plane of that width is allocated.
    #[test]
    fn a_sheet_past_one_plane_is_a_bounded_strip() {
        use crate::recipe::{Recipe, Sharpen, SHEET_MAX_PX, STRIP_SHEET_MAX_PX};
        let mut recipe = Recipe::on_paper();
        recipe.dpi = 300.0;
        recipe.size = Some(PrintSize::Physical { width_in: 75005.0 / 300.0, height_in: 50000.0 / 300.0 });
        recipe.sharpen = Sharpen::Deconv { passes: 2, usm_amount: 0.4 };
        recipe.peak.on = true;
        recipe.peak.amount = 1.0;
        let params = PrintParams { recipe, ..PrintParams::default() };
        let lay = layout(7073, 4715, 1, &params);
        let samples = (lay.out_w as u64) * (lay.out_h as u64);
        assert!(samples > SHEET_MAX_PX as u64 && samples <= STRIP_SHEET_MAX_PX, "{samples}");
        strip_export_guard(&lay, &params.recipe, 1).unwrap();
        strip_export_guard(&lay, &params.recipe, 3).unwrap();
        let mut wide = lay;
        wide.out_w = 20_000_000;
        wide.out_h = 128;
        wide.image_w = wide.out_w;
        wide.image_h = wide.out_h;
        wide.resample_sigma_px = 0.0;
        wide.enlargement = 1.0;
        let err = strip_export_guard(&wide, &params.recipe, 1).unwrap_err();
        assert!(err.to_string().contains("one strip"), "{err}");
    }

    /// Distortion off is the old print. On, with a profile, the corners
    /// move and a straighten still happens in the same resampling.
    #[test]
    fn distortion_off_keeps_the_print_and_on_reads_the_profile() {
        let (w, h) = (48usize, 32usize);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, 0.2 + 0.6 * x as f64 / w as f64);
            }
        }
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "t".into(), description: None };
        let bare = PrintParams { recipe: Recipe::on_paper(), ..Default::default() };
        let off = render_planes(&src, &bare);
        let profile = crate::distortion::Profile {
            source: crate::distortion::Source::File,
            lens: None,
            focal_mm: None,
            cx: w as f64 / 2.0,
            cy: h as f64 / 2.0,
            model: crate::distortion::Model::Poly3 { k1: -0.08 },
        };
        let asked_off = PrintParams { distortion: Some(profile.clone()), ..bare.clone() };
        let still = render_planes(&src, &asked_off);
        assert_eq!(off.plane.data, still.plane.data);
        let mut recipe = Recipe::on_paper();
        recipe.develop = Some(crate::recipe::Develop { distortion: true, ..Default::default() });
        recipe.angle = 2.0;
        let on =
            render_planes(&src, &PrintParams { recipe, distortion: Some(profile), ..Default::default() });
        assert_ne!((on.plane.width, on.plane.height), (0, 0));
        assert_ne!(on.plane.data, off.plane.data);
    }

    /// A correction that reads past the sensor fills the corner from the
    /// edge. A straighten without a correction still leaves its own empty
    /// samples when a map asks for them.
    #[test]
    fn a_correction_fills_the_corner_from_the_sensor_edge() {
        let (w, h) = (48usize, 32usize);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, 0.4);
            }
        }
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "t".into(), description: None };
        let profile = crate::distortion::Profile {
            source: crate::distortion::Source::File,
            lens: None,
            focal_mm: None,
            cx: w as f64 / 2.0,
            cy: h as f64 / 2.0,
            model: crate::distortion::Model::Poly3 { k1: 0.2 },
        };
        let mut recipe = Recipe::on_paper();
        recipe.develop = Some(crate::recipe::Develop { distortion: true, ..Default::default() });
        recipe.dpi = 100.0;
        recipe.size = Some(PrintSize::Physical { width_in: w as f64 / 100.0, height_in: h as f64 / 100.0 });
        recipe.sharpen = Sharpen::Off;
        recipe.peak.on = false;
        let on = render_planes(
            &src,
            &PrintParams { recipe, distortion: Some(profile), orientation: 1, ..Default::default() },
        );
        assert_eq!((on.plane.width, on.plane.height), (w, h));
        let corner = on.plane.at(0, 0);
        assert!(corner > 0.2, "corrected corner {corner}");
    }

    /// At native size the correcting loupe reads the same kernel as the
    /// full print, so the box is the sheet.
    #[test]
    fn a_correcting_loupe_matches_the_native_print() {
        let (w, h) = (48usize, 32usize);
        let mut plane = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.set(x, y, 0.2 + 0.6 * ((x + y) as f64) / (w + h) as f64);
            }
        }
        let src =
            PrintSource { plane: &plane, mask: None, orientation: 1, name: "t".into(), description: None };
        let profile = crate::distortion::Profile {
            source: crate::distortion::Source::File,
            lens: None,
            focal_mm: None,
            cx: w as f64 / 2.0,
            cy: h as f64 / 2.0,
            model: crate::distortion::Model::Poly3 { k1: -0.08 },
        };
        let mut recipe = Recipe::on_paper();
        recipe.develop = Some(crate::recipe::Develop { distortion: true, ..Default::default() });
        recipe.dpi = 100.0;
        recipe.size = Some(PrintSize::Physical { width_in: w as f64 / 100.0, height_in: h as f64 / 100.0 });
        recipe.sharpen = Sharpen::Off;
        recipe.peak.on = false;
        let params = PrintParams { recipe, distortion: Some(profile), orientation: 1, ..Default::default() };
        let full = render_planes(&src, &params);
        let lay = layout(w, h, 1, &params);
        assert_eq!((lay.image_w, lay.image_h), (w, h));
        let view = 11usize;
        let (sx, sy, ex, ey) = loupe_source_rect(w, h, &params, 0.5, 0.5, view);
        assert!(ex > sx && ey > sy);
        let mut lc = Plane::zeros(ex - sx, ey - sy);
        for y in 0..lc.height {
            for x in 0..lc.width {
                lc.set(x, y, plane.at(sx + x, sy + y));
            }
        }
        let loupe = sharpen_window(
            PlaneWindow { plane: &lc, origin_x: sx, origin_y: sy, full_w: w, full_h: h },
            None,
            &params,
            0.5,
            0.5,
            view,
        )
        .expect("loupe");
        let g = loupe_geom(&lay, params.recipe.sharpen, 0.5, 0.5, view, 0);
        for y in 0..loupe.height {
            for x in 0..loupe.width {
                let expect = full.plane.at(g.view_x + x, g.view_y + y);
                let v = loupe.at(x, y);
                assert!((v - expect).abs() < 1e-9, "loupe {v} print {expect} at {x},{y}");
            }
        }
    }
}
