//! The print recipe: every parameter of the output stage, one object
//! (Zonensystem paper, sections 5, 7 and 11; appendix A).
//!
//! The recipe is what the GUI edits for five hours and what the export runs
//! once against the linear negative. It holds no pixel. The same object is
//! the element of the history, the argument of the preview and of the
//! export, the `recipe` field of the print's `ImageDescription`, and the
//! file `mimizan print --recipe` reads. Identical recipes give identical
//! 16-bit files; that is why the export never needs to see the history.

use crate::burn::Stroke;
use crate::dubois::Bands;
use crate::error::{Error, Result};
use crate::ingest::WhiteBalance;
use crate::mix::Weights;
use crate::plate::{PlateFilters, PlateParams, PlateSpace};
use crate::print::{PrintSize, LAMP_LIMIT};
use crate::resize::ResampleKernel;
use crate::separate::{MaskMode, SeparateParams};
use crate::tone::Tone;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Largest USM amount a recipe accepts (the GUI slider ends here too).
pub const USM_MAX: f64 = 1.5;

/// Gaussian σ of the peak high-pass, in pixels of the negative. The search in
/// [`crate::peak`] starts at the same radius.
pub const PEAK_RADIUS_DEFAULT: f64 = 0.7;
/// Finest and widest radius the print panel will store.
pub const PEAK_RADIUS_MIN: f64 = 0.3;
pub const PEAK_RADIUS_MAX: f64 = 8.0;
/// Largest peak amount. The search itself stops near 1.5; the field goes
/// further so a measured value can be pushed by hand.
pub const PEAK_AMOUNT_MAX: f64 = 4.0;

fn default_peak_radius() -> f64 {
    PEAK_RADIUS_DEFAULT
}

/// Peak high-pass on the picture. The paper border is not part of it.
/// `on` is the checkbox: radius and amount stay when it is off, and neither
/// the tile nor the TIFF is sharpened.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peak {
    #[serde(default)]
    pub on: bool,
    /// Gaussian σ in pixels of the negative. The print multiplies it by the
    /// long-side scale, above 1 and below.
    #[serde(default = "default_peak_radius")]
    pub radius: f64,
    /// `x + amount · (x − blur(radius))`.
    #[serde(default)]
    pub amount: f64,
}

impl Default for Peak {
    fn default() -> Self {
        Self { on: false, radius: default_peak_radius(), amount: 0.0 }
    }
}

impl Peak {
    /// The high-pass runs. Off, or a zero amount, leaves every pixel as it was.
    pub fn applies(&self) -> bool {
        self.on && self.radius > 0.0 && self.amount > 0.0
    }

    /// Omitted from a recipe file. A saved radius or a ticked checkbox is kept.
    pub fn is_unset(&self) -> bool {
        !self.on && self.amount == 0.0 && self.radius == PEAK_RADIUS_DEFAULT
    }

    /// A measured pair, pulled into the range [`Self::validate`] accepts.
    pub fn clamp_measured(radius: f64, amount: f64) -> (f64, f64) {
        let radius = if radius.is_finite() { radius } else { PEAK_RADIUS_DEFAULT };
        let amount = if amount.is_finite() { amount } else { 0.0 };
        (radius.clamp(PEAK_RADIUS_MIN, PEAK_RADIUS_MAX), amount.clamp(0.0, PEAK_AMOUNT_MAX))
    }

    pub fn validate(&self) -> Result<()> {
        if !self.radius.is_finite() || !(PEAK_RADIUS_MIN..=PEAK_RADIUS_MAX).contains(&self.radius) {
            return Err(Error::Invalid(format!(
                "peak radius {} not within {PEAK_RADIUS_MIN}..{PEAK_RADIUS_MAX}",
                self.radius
            )));
        }
        if !self.amount.is_finite() || !(0.0..=PEAK_AMOUNT_MAX).contains(&self.amount) {
            return Err(Error::Invalid(format!(
                "peak amount {} not within 0..{PEAK_AMOUNT_MAX}",
                self.amount
            )));
        }
        Ok(())
    }
}

/// Scale compensation after the curve: the enlargement blur, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
pub enum Sharpen {
    #[default]
    Off,
    /// Unsharp mask of the enlargement blur, masked by the sidecar.
    /// Native size and reductions have no such blur, so the amount does nothing.
    Usm { amount: f64 },
    /// Richardson–Lucy of the enlargement blur, `passes` (1..10) on every
    /// pixel, then an optional USM of that same blur.
    Deconv {
        passes: u32,
        #[serde(default)]
        usm_amount: f64,
    },
}

impl Sharpen {
    /// USM amount, 0 when none follows.
    pub fn usm_amount(&self) -> f64 {
        match *self {
            Self::Usm { amount } => amount,
            Self::Deconv { usm_amount, .. } => usm_amount,
            Self::Off => 0.0,
        }
    }

    pub fn deconv_passes(&self) -> u32 {
        match *self {
            Self::Deconv { passes, .. } => passes,
            _ => 0,
        }
    }

    /// Is a USM, which consults the mask, on?
    pub fn uses_mask(&self) -> bool {
        match *self {
            Self::Off => false,
            Self::Usm { amount } => amount > 0.0,
            Self::Deconv { usm_amount, .. } => usm_amount > 0.0,
        }
    }

    pub fn validate(&self) -> Result<()> {
        let usm = |a: f64| {
            if !(0.0..=USM_MAX).contains(&a) {
                return Err(Error::Invalid(format!("usm amount {a} not within 0..{USM_MAX}")));
            }
            Ok(())
        };
        match *self {
            Self::Off => Ok(()),
            Self::Usm { amount } => usm(amount),
            Self::Deconv { passes, usm_amount } => {
                if !(1..=crate::deconv::DECONV_ITERATIONS as u32).contains(&passes) {
                    return Err(Error::Invalid(format!(
                        "deconv passes {passes} not within 1..{}",
                        crate::deconv::DECONV_ITERATIONS
                    )));
                }
                usm(usm_amount)
            }
        }
    }
}

/// Current recipe schema.
pub const SCHEMA: u32 = 1;

/// Highest dpi a recipe accepts.
pub const DPI_MAX: f64 = 10_000.0;
/// Widest white border or black edge, mm (one metre).
pub const BORDER_MAX_MM: f64 = 1_000.0;
/// Most samples a sheet held whole may have: 2^30, eight gigabytes of f64.
/// A recipe that asks for more is not rendered in one plane. The allocation
/// would abort the process instead of failing. A TIFF past this is written
/// in strips, up to [`STRIP_SHEET_MAX_PX`].
pub const SHEET_MAX_PX: usize = 1 << 30;

/// Most samples a strip write may produce: 2^34. Past [`SHEET_MAX_PX`] the
/// sheet is never allocated whole. An extra digit on a side of a few
/// gigapixels still falls outside this, which is the typo the old limit
/// caught. Each side also has to fit in a TIFF length, a `u32`.
pub const STRIP_SHEET_MAX_PX: u64 = 1 << 34;

fn default_dpi() -> f64 {
    300.0
}

fn default_schema() -> u32 {
    SCHEMA
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn no_turn(v: &u8) -> bool {
    *v == 0
}

/// Every decision of the print pass. See the module doc.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// [`SCHEMA`]; anything else fails validation.
    #[serde(default = "default_schema")]
    pub schema: u32,
    /// Placing, in stops, before the curve (paper, equation 1).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub place: f64,
    /// The tone: the paper with its two exposures (`paper.rs`), or a look
    /// (neutral, reference, custom) for the measurement pipeline and older
    /// recipes (`tone.rs`). The field keeps its old name in the JSON.
    pub curve: Tone,
    /// Resampling kernel of the size step.
    #[serde(default)]
    pub resample: ResampleKernel,
    /// Output size; `None` keeps the negative's pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<PrintSize>,
    /// Pixels per inch: converts `size`, `border_mm` and `black_mm`, and is
    /// written into the file.
    #[serde(default = "default_dpi")]
    pub dpi: f64,
    /// White paper around the fitted picture, mm (converted with `dpi`),
    /// filled with paper white, the curve's value at linear 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub border_mm: f64,
    /// Black film edge around the picture, mm, inside the white border
    /// when there is one. Each ring stands on its own: black alone, white
    /// alone, or black inside white. Old recipes omit it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub black_mm: f64,
    /// Scale compensation after the curve.
    #[serde(default)]
    pub sharpen: Sharpen,
    /// Peak high-pass. Absent in older recipes, which stay unsharpened.
    #[serde(default, skip_serializing_if = "Peak::is_unset")]
    pub peak: Peak,
    /// The 90° turns: clockwise quarter turns of the picture on top of
    /// the file's orientation, 0..=3. `angle`, `crop` and `burns` are told
    /// on the upright negative as the file gives it, before these turns,
    /// so a turn changes one number and nothing else;
    /// [`Recipe::with_turns_applied`] carries them into the turned
    /// picture, and the print does that itself. Zero, and old recipes
    /// that omit it, turn nothing.
    #[serde(default, skip_serializing_if = "no_turn")]
    pub quarter_turns: u8,
    /// The straighten: degrees the upright negative is turned about its
    /// centre, clockwise positive, within ±[`crate::straighten::ANGLE_LIMIT`].
    /// The picture is then the largest window of the negative's proportion
    /// inside the turn (`straighten::frame_size`), and `crop` lies in that
    /// window. Zero, and old recipes that omit it, turn nothing and leave
    /// the pixels as they are.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f64,
    /// Window on the upright negative, whole pixels, before the size step;
    /// on the straightened frame when `angle` is not zero. `None` is the
    /// full frame. Old recipes omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<CropRect>,
    /// The dodges and burns: the strokes of the hand and the card over the
    /// upright negative, each with its time in stops and the light it is
    /// done under (`burn.rs`). They sit on the negative, not on the
    /// window: a crop or a straighten moves none of them. Empty, and old
    /// recipes that omit it, burn nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub burns: Vec<Stroke>,
    /// The monochrome mix on the balanced channels, for a darkroom that
    /// develops from the RAW. `None` is the camera's default. A print of
    /// an already mixed negative ignores it. Old recipes omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<Weights>,
    /// The three-colour plate: taking filters, primaries and the two lamps.
    /// `None` is the monochrome print. Old recipes omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<PlateRecipe>,
    /// How the negative is developed from the RAW, for a darkroom that
    /// develops from it: the white balance before the separation and the
    /// separation's mode. `None` is the default development
    /// ([`Develop::default`]). A print of a negative that is already
    /// developed ignores it. Old recipes omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub develop: Option<Develop>,
    /// The spotting: dust, hairs and scratches taken off the negative
    /// (`spot.rs`), each the brush's diameter and its path over the
    /// upright negative, in the coordinates of `burns`. Like `develop`
    /// they are the negative's, for a darkroom that develops from the
    /// RAW: a print of a negative that is already developed ignores
    /// them. Empty, and old recipes that omit it, spot nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spots: Vec<crate::spot::Spot>,
}

/// The development as the recipe carries it: what the picture's pixels
/// depend on before the mix. In the file `wb` is `"as-shot"`,
/// `"gray-world"`, `"none"` or the three multipliers `[r, g, b]`, and
/// `mask` is `"dubois"`, `"adaptive"` or `"off"`, the words of the
/// command's `--wb` and `--mask`. `bands` is `"default"`, the word of
/// `--bands`. Older files named `pixel-sharp`, `compromise` or `open`,
/// and a file that does not name them: those read as the default set.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Develop {
    /// Channel balance before the separation.
    #[serde(default = "Develop::default_wb", with = "wb_in_file")]
    pub wb: WhiteBalance,
    /// How the band around each carrier is divided between luminance and
    /// colour.
    #[serde(default = "Develop::default_mask", with = "mask_in_file")]
    pub mask: MaskMode,
    /// Forces the Dubois mask. It does not choose the bands. A file that
    /// does not say leaves it off.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pixel_sharp: bool,
    /// The set of bands the Dubois mask separates with. A file that does
    /// not say has the default ones.
    #[serde(default)]
    pub bands: Bands,
    /// The file is a film negative photographed on a light table
    /// (`film.rs`): the channels are balanced on its clear film in place
    /// of `wb`, and the paper is exposed through it. A file that does not
    /// say is a picture of the scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film: Option<crate::film::Film>,
    /// Take chroma that sits at this file's noise floor out of the
    /// separation. A file that does not say leaves the chroma as
    /// estimated.
    #[serde(default, skip_serializing_if = "is_false")]
    pub chroma_noise: bool,
    /// Correct geometric lens distortion from the file, or from the lens
    /// database when the file carries none. A file that does not say
    /// leaves the sensor grid as it is. The negative stays on that grid;
    /// the preview and the print read the corrected picture.
    #[serde(default, skip_serializing_if = "is_false")]
    pub distortion: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl Default for Develop {
    /// As shot, and the pixel-adaptive Dubois separation: what a file
    /// opens with and what `mimizan negative` does without flags.
    fn default() -> Self {
        Self {
            wb: Self::default_wb(),
            mask: Self::default_mask(),
            pixel_sharp: false,
            bands: Bands::default(),
            film: None,
            chroma_noise: false,
            distortion: false,
        }
    }
}

impl Develop {
    fn default_wb() -> WhiteBalance {
        WhiteBalance::AsShot
    }

    fn default_mask() -> MaskMode {
        MaskMode::Dubois
    }

    fn validate(&self) -> Result<()> {
        if let WhiteBalance::Manual(m) = self.wb {
            if m.iter().any(|v| !(v.is_finite() && *v > 0.0)) {
                return Err(Error::Invalid(format!(
                    "white balance {m:?} must be three positive multipliers"
                )));
            }
        }
        if let Some(film) = &self.film {
            film.validate()?;
        }
        Ok(())
    }

    /// This development with the Dubois mask forced on. The bands stay
    /// the ones it names. Off leaves the mask and clears the flag.
    pub fn with_pixel_sharp(self, on: bool) -> Self {
        if on {
            Self { pixel_sharp: true, mask: MaskMode::Dubois, ..self }
        } else {
            Self { pixel_sharp: false, ..self }
        }
    }

    /// The separation this development asks for. The flag forces the
    /// Dubois mask, and `bands` names the set that mask separates with.
    pub fn separate_params(&self) -> SeparateParams {
        let mut p =
            SeparateParams { mask: self.mask, dubois: self.bands.params(), ..SeparateParams::default() };
        if self.pixel_sharp {
            p.mask = MaskMode::Dubois;
        }
        p.chroma_noise = self.chroma_noise;
        p
    }
}

/// The white balance in the recipe file: a word, or the multipliers.
mod wb_in_file {
    use super::WhiteBalance;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum InFile {
        Named(String),
        Manual([f64; 3]),
    }

    pub fn serialize<S: Serializer>(wb: &WhiteBalance, s: S) -> Result<S::Ok, S::Error> {
        match *wb {
            WhiteBalance::AsShot => InFile::Named("as-shot".into()),
            WhiteBalance::GrayWorld => InFile::Named("gray-world".into()),
            WhiteBalance::None => InFile::Named("none".into()),
            WhiteBalance::Manual(m) => InFile::Manual(m),
        }
        .serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<WhiteBalance, D::Error> {
        match InFile::deserialize(d)? {
            InFile::Manual(m) => Ok(WhiteBalance::Manual(m)),
            InFile::Named(name) => match name.as_str() {
                "as-shot" => Ok(WhiteBalance::AsShot),
                "gray-world" => Ok(WhiteBalance::GrayWorld),
                "none" => Ok(WhiteBalance::None),
                other => Err(serde::de::Error::custom(format!(
                    "white balance '{other}' is not as-shot, gray-world, none or [r, g, b]"
                ))),
            },
        }
    }
}

/// The separation's mode in the recipe file.
mod mask_in_file {
    use super::MaskMode;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(mask: &MaskMode, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match mask {
            MaskMode::Dubois => "dubois",
            MaskMode::Adaptive => "adaptive",
            MaskMode::Off => "off",
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<MaskMode, D::Error> {
        match String::deserialize(d)?.as_str() {
            "dubois" => Ok(MaskMode::Dubois),
            "adaptive" => Ok(MaskMode::Adaptive),
            "off" => Ok(MaskMode::Off),
            other => Err(serde::de::Error::custom(format!("mask '{other}' is not dubois, adaptive or off"))),
        }
    }
}

/// The plate as the recipe carries it: which process, and its two lamps.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateRecipe {
    /// The taking filters.
    #[serde(default)]
    pub filters: PlateFilters,
    /// The projection primaries, and the profile of the file.
    #[serde(default)]
    pub space: PlateSpace,
    /// The red and the blue lamp, stops added to that positive; green is
    /// the reference.
    #[serde(default, skip_serializing_if = "lamps_off")]
    pub lamps: [f64; 2],
}

fn lamps_off(l: &[f64; 2]) -> bool {
    *l == [0.0; 2]
}

impl PlateRecipe {
    /// The filters and the primaries, as `negative --plate` takes them.
    pub fn params(&self) -> PlateParams {
        PlateParams { filters: self.filters, space: self.space }
    }

    /// The three lamps the print takes: red, green (zero), blue.
    pub fn lamps_rgb(&self) -> [f64; 3] {
        [self.lamps[0], 0.0, self.lamps[1]]
    }

    fn validate(&self) -> Result<()> {
        if self.lamps.iter().any(|l| !l.is_finite() || l.abs() > LAMP_LIMIT) {
            return Err(Error::Invalid(format!("lamps {:?} not within ±{LAMP_LIMIT} stops", self.lamps)));
        }
        Ok(())
    }
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            place: 0.0,
            curve: Tone::default(),
            resample: ResampleKernel::default(),
            size: None,
            dpi: default_dpi(),
            border_mm: 0.0,
            black_mm: 0.0,
            sharpen: Sharpen::Off,
            peak: Peak::default(),
            quarter_turns: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            mix: None,
            plate: None,
            develop: None,
            spots: Vec::new(),
        }
    }
}

/// Which corner of a crop window is being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropCorner {
    /// Top left.
    Nw,
    /// Top right.
    Ne,
    /// Bottom right.
    Se,
    /// Bottom left.
    Sw,
}

/// A window on the upright negative, in whole pixels. The origin is the
/// top-left. Nothing here resamples: the size step is the only resize.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CropRect {
    /// Left edge, pixels from the left of the upright negative.
    pub x: u32,
    /// Top edge, pixels from the top.
    pub y: u32,
    /// Width, pixels, at least 1 once sanitized.
    pub w: u32,
    /// Height, pixels, at least 1 once sanitized.
    pub h: u32,
}

impl CropRect {
    /// Pull the window back inside `img_w`×`img_h`. A zero image is left as it is.
    pub fn sanitized(self, img_w: u32, img_h: u32) -> Self {
        if img_w == 0 || img_h == 0 {
            return self;
        }
        let w = self.w.max(1).min(img_w);
        let h = self.h.max(1).min(img_h);
        Self { x: self.x.min(img_w - w), y: self.y.min(img_h - h), w, h }
    }

    /// 90° clockwise inside an image of `w`×`h`. The image becomes `h`×`w`.
    pub fn rotate_cw(self, w: u32, h: u32) -> Self {
        Self { x: h.saturating_sub(self.y.saturating_add(self.h)), y: self.x, w: self.h, h: self.w }
            .sanitized(h, w)
    }

    /// `quarters` clockwise turns. `w`×`h` is the image the rectangle is in now.
    pub fn turned(self, quarters: u8, w: u32, h: u32) -> Self {
        let mut c = self;
        let (mut w, mut h) = (w, h);
        for _ in 0..quarters % 4 {
            c = c.rotate_cw(w, h);
            std::mem::swap(&mut w, &mut h);
        }
        c
    }

    /// Largest window of aspect `aspect_w`:`aspect_h` that fits in the image,
    /// centered. The caller orients the two sides (long with long).
    pub fn inscribed(img_w: u32, img_h: u32, aspect_w: u32, aspect_h: u32) -> Self {
        let img_w = img_w.max(1);
        let img_h = img_h.max(1);
        let aw = u64::from(aspect_w.max(1));
        let ah = u64::from(aspect_h.max(1));
        let (cw, ch) = if u64::from(img_w) * ah >= u64::from(img_h) * aw {
            let ch = img_h;
            let cw = (u64::from(ch) * aw / ah) as u32;
            (cw.max(1).min(img_w), ch)
        } else {
            let cw = img_w;
            let ch = (u64::from(cw) * ah / aw) as u32;
            (cw, ch.max(1).min(img_h))
        };
        Self { x: (img_w - cw) / 2, y: (img_h - ch) / 2, w: cw, h: ch }
    }

    /// Move, keeping the size, staying inside the image. A window larger
    /// than the image is first pulled back inside it.
    pub fn shift(self, dx: i32, dy: i32, img_w: u32, img_h: u32) -> Self {
        let s = self.sanitized(img_w, img_h);
        let max_x = i64::from(img_w).saturating_sub(i64::from(s.w)).max(0);
        let max_y = i64::from(img_h).saturating_sub(i64::from(s.h)).max(0);
        let x = (i64::from(s.x) + i64::from(dx)).clamp(0, max_x);
        let y = (i64::from(s.y) + i64::from(dy)).clamp(0, max_y);
        Self { x: x as u32, y: y as u32, ..s }
    }

    /// Drag `corner` to `pointer` in image pixels. The opposite corner stays.
    /// The window keeps `aspect` (`width`, `height`) and stays inside.
    pub fn scale_corner(
        self,
        corner: CropCorner,
        pointer: (i32, i32),
        img_w: u32,
        img_h: u32,
        aspect: (u32, u32),
    ) -> Self {
        let (px, py) = pointer;
        let aw = i64::from(aspect.0.max(1));
        let ah = i64::from(aspect.1.max(1));
        let (fx, fy, sx, sy) = match corner {
            CropCorner::Se => (self.x as i64, self.y as i64, 1i64, 1i64),
            CropCorner::Nw => ((self.x + self.w) as i64, (self.y + self.h) as i64, -1, -1),
            CropCorner::Ne => (self.x as i64, (self.y + self.h) as i64, 1, -1),
            CropCorner::Sw => ((self.x + self.w) as i64, self.y as i64, -1, 1),
        };
        let max_w = match corner {
            CropCorner::Se | CropCorner::Ne => i64::from(img_w) - fx,
            CropCorner::Nw | CropCorner::Sw => fx,
        }
        .max(1);
        let max_h = match corner {
            CropCorner::Se | CropCorner::Sw => i64::from(img_h) - fy,
            CropCorner::Nw | CropCorner::Ne => fy,
        }
        .max(1);
        let pw = (sx * (i64::from(px) - fx)).clamp(1, max_w);
        let ph = (sy * (i64::from(py) - fy)).clamp(1, max_h);
        let mut w = pw;
        let mut h = w * ah / aw;
        if h > ph {
            h = ph;
            w = h * aw / ah;
        }
        w = w.clamp(1, max_w);
        h = (w * ah / aw).clamp(1, max_h);
        w = (h * aw / ah).clamp(1, max_w);
        let min_w = if img_w >= 8 { 8 } else { 1 };
        let min_h = if img_h >= 8 { 8 } else { 1 };
        if w < i64::from(min_w) || h < i64::from(min_h) {
            w = i64::from(min_w).min(max_w);
            h = (w * ah / aw).clamp(1, max_h);
            if h < i64::from(min_h) {
                h = i64::from(min_h).min(max_h);
                w = (h * aw / ah).clamp(1, max_w);
            }
        }
        let (x, y) = match corner {
            CropCorner::Se => (fx, fy),
            CropCorner::Nw => (fx - w, fy - h),
            CropCorner::Ne => (fx, fy - h),
            CropCorner::Sw => (fx - w, fy),
        };
        Self { x: x.max(0) as u32, y: y.max(0) as u32, w: w as u32, h: h as u32 }.sanitized(img_w, img_h)
    }
}

impl Recipe {
    /// A recipe on paper at the base exposure, everything else default.
    pub fn on_paper() -> Self {
        Self { curve: Tone::paper(), ..Self::default() }
    }

    /// The recipe on the turned picture: `quarter_turns` taken out of it
    /// and put into the orientation, the window and the burns turned with
    /// the picture. `orientation` is the file's TIFF orientation and
    /// `w`×`h` the negative as stored, before it. What comes back is the
    /// orientation to apply and a recipe without turns, which is what the
    /// geometry of the print works on ([`crate::print::layout`] and the
    /// functions beside it). Without turns both come back as they went in.
    pub fn with_turns_applied(&self, orientation: u16, w: usize, h: usize) -> (u16, Recipe) {
        let q = self.quarter_turns % 4;
        let mut r = self.clone();
        r.quarter_turns = 0;
        if q == 0 {
            return (orientation, r);
        }
        if let Some(c) = r.crop {
            // The window lies in the straightened frame of the upright file.
            let (uw, uh) = if matches!(orientation, 5..=8) { (h, w) } else { (w, h) };
            let (fw, fh) = crate::straighten::frame_size(uw, uh, r.angle);
            r.crop = Some(c.turned(q, fw as u32, fh as u32));
        }
        r.burns = crate::burn::turned(&r.burns, q);
        (crate::print::rotated(orientation, q), r)
    }

    /// Samples of the size box. `None` when the recipe names no size, or
    /// the product does not fit in a `u64`.
    pub fn sheet_samples(&self) -> Option<u64> {
        let size = self.size?;
        let (w, h) = size.pixels(self.dpi);
        (w as u64).checked_mul(h as u64)
    }

    /// The size box is past what one f64 plane may hold. The print is a
    /// strip TIFF, or it is refused.
    pub fn sheet_needs_strips(&self) -> bool {
        self.sheet_samples().is_some_and(|n| n > SHEET_MAX_PX as u64)
    }

    /// Every field within its range, and the sheet the recipe asks for
    /// within [`SHEET_MAX_PX`]. A recipe that fails here is refused before
    /// a pixel is touched.
    pub fn validate(&self) -> Result<()> {
        self.validate_with_sheet(SHEET_MAX_PX as u64)
    }

    /// [`validate`] for a TIFF written in strips. The sheet may pass
    /// [`SHEET_MAX_PX`] and stop at [`STRIP_SHEET_MAX_PX`]. One strip's own
    /// working set is checked by the writer, which knows the sharpening.
    pub fn validate_for_strips(&self) -> Result<()> {
        self.validate_with_sheet(STRIP_SHEET_MAX_PX)
    }

    fn validate_with_sheet(&self, max_samples: u64) -> Result<()> {
        if self.schema != SCHEMA {
            return Err(Error::Invalid(if self.schema > SCHEMA {
                format!(
                    "recipe schema {} is newer than this program reads ({SCHEMA}): it was written by a \
                     later version",
                    self.schema
                )
            } else {
                format!("recipe schema {} not supported", self.schema)
            }));
        }
        if !self.place.is_finite() || self.place.abs() > crate::tone::PLACE_LIMIT {
            return Err(Error::Invalid(format!(
                "place {} not within ±{}",
                self.place,
                crate::tone::PLACE_LIMIT
            )));
        }
        self.curve.validate()?;
        if !(self.dpi.is_finite() && self.dpi > 0.0 && self.dpi <= DPI_MAX) {
            return Err(Error::Invalid(format!("dpi {} not within 0..{DPI_MAX}", self.dpi)));
        }
        let mm = |v: f64| v.is_finite() && (0.0..=BORDER_MAX_MM).contains(&v);
        if !mm(self.border_mm) {
            return Err(Error::Invalid(format!(
                "border {} mm not within 0..{BORDER_MAX_MM}",
                self.border_mm
            )));
        }
        if !mm(self.black_mm) {
            return Err(Error::Invalid(format!(
                "black edge {} mm not within 0..{BORDER_MAX_MM}",
                self.black_mm
            )));
        }
        let frame2 = self.frame_px().saturating_mul(2);
        if frame2.saturating_mul(frame2) > SHEET_MAX_PX {
            return Err(Error::Invalid(format!(
                "border and black edge at {} dpi exceed the sheet limit",
                self.dpi
            )));
        }
        if let Some(size) = self.size {
            size.validate()?;
            let (w, h) = size.pixels(self.dpi);
            if w > u32::MAX as usize || h > u32::MAX as usize {
                return Err(Error::Invalid(format!(
                    "size {w}x{h} px is past a TIFF side, which stops at {}",
                    u32::MAX
                )));
            }
            if (w as u64).checked_mul(h as u64).is_none_or(|n| n > max_samples) {
                return Err(Error::Invalid(format!(
                    "size {w}x{h} px at {} dpi exceeds the sheet limit of {max_samples} samples",
                    self.dpi
                )));
            }
        }
        if self.quarter_turns > 3 {
            return Err(Error::Invalid(format!("quarter turns {} not within 0..3", self.quarter_turns)));
        }
        if !self.angle.is_finite() || self.angle.abs() > crate::straighten::ANGLE_LIMIT {
            return Err(Error::Invalid(format!(
                "angle {} not within ±{}°",
                self.angle,
                crate::straighten::ANGLE_LIMIT
            )));
        }
        if let Some(c) = self.crop {
            if c.w == 0 || c.h == 0 {
                return Err(Error::Invalid("crop must cover at least one pixel".into()));
            }
        }
        crate::burn::validate(&self.burns)?;
        if let Some(m) = self.mix {
            let w = [m.r, m.g, m.b];
            if w.iter().any(|v| !v.is_finite() || *v < 0.0) || (w.iter().sum::<f64>() - 1.0).abs() > 1e-6 {
                return Err(Error::Invalid(format!(
                    "mix R {} G {} B {} must be non-negative and sum to one",
                    m.r, m.g, m.b
                )));
            }
        }
        if let Some(p) = &self.plate {
            p.validate()?;
        }
        if let Some(d) = &self.develop {
            d.validate()?;
        }
        crate::spot::validate(&self.spots)?;
        self.sharpen.validate()?;
        self.peak.validate()
    }

    /// Read and validate a recipe file. The sheet may be one a TIFF in
    /// strips holds: such a recipe is saved, so it is read again. Whether
    /// the print is one plane or strips is decided where it is written.
    pub fn load(path: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(path)?;
        let r: Recipe = serde_json::from_str(&s)?;
        r.validate_for_strips()?;
        Ok(r)
    }

    /// Write the recipe as pretty JSON.
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut json = serde_json::to_string_pretty(self)?;
        json.push('\n');
        crate::outfile::write_bytes(path, json.as_bytes())?;
        Ok(())
    }

    /// Millimetres at this recipe's dpi, rounded to whole pixels.
    fn mm_px(&self, mm: f64) -> usize {
        if mm <= 0.0 || !mm.is_finite() || !(self.dpi.is_finite() && self.dpi > 0.0) {
            0
        } else {
            (mm / 25.4 * self.dpi).round() as usize
        }
    }

    /// White border in pixels on each side.
    pub fn border_px(&self) -> usize {
        self.mm_px(self.border_mm)
    }

    /// Black edge in pixels on each side.
    pub fn black_px(&self) -> usize {
        self.mm_px(self.black_mm)
    }

    /// Both rings, pixels on each side. The picture sits inside this.
    pub fn frame_px(&self) -> usize {
        self.black_px() + self.border_px()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_round_trips_and_is_small() {
        let r = Recipe::default();
        r.validate().unwrap();
        let json = serde_json::to_string(&r).unwrap();
        // Zero place, no size, no border, no black edge are omitted.
        assert!(!json.contains("place") && !json.contains("border") && !json.contains("black"));
        assert!(json.contains(r#""resample":"b-spline""#), "{json}");
        assert!(json.contains(r#""sharpen":{"mode":"off"}"#), "{json}");
        assert!(!json.contains("peak"), "{json}");
        let back: Recipe = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn plate_and_mix_round_trip_and_are_absent_by_default() {
        let json = serde_json::to_string(&Recipe::default()).unwrap();
        assert!(!json.contains("plate") && !json.contains("mix"), "{json}");
        let r = Recipe {
            mix: Some(Weights { r: 0.3, g: 0.5, b: 0.2 }),
            plate: Some(PlateRecipe {
                filters: PlateFilters::Wratten,
                space: PlateSpace::Srgb,
                lamps: [0.1, -0.2],
            }),
            ..Recipe::default()
        };
        r.validate().unwrap();
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains(r#""filters":"wratten""#) && json.contains(r#""space":"srgb""#), "{json}");
        let back: Recipe = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
        assert_eq!(back.plate.unwrap().lamps_rgb(), [0.1, 0.0, -0.2]);
        // Zero lamps are left out; an older file without them reads as zero.
        let quiet = Recipe { plate: Some(PlateRecipe { lamps: [0.0; 2], ..r.plate.unwrap() }), ..r.clone() };
        assert!(!serde_json::to_string(&quiet).unwrap().contains("lamps"));
        let bare = format!(r#"{{"curve":{},"plate":{{}}}}"#, serde_json::to_string(&Tone::paper()).unwrap());
        let old: Recipe = serde_json::from_str(&bare).unwrap();
        assert_eq!(
            old.plate,
            Some(PlateRecipe { filters: PlateFilters::Camera, space: PlateSpace::Srgb, lamps: [0.0; 2] })
        );
        // Out of range is refused.
        let hot = Recipe { plate: Some(PlateRecipe { lamps: [3.0, 0.0], ..r.plate.unwrap() }), ..r.clone() };
        assert!(hot.validate().is_err());
        let off = Recipe { mix: Some(Weights { r: 0.5, g: 0.5, b: 0.5 }), ..Recipe::default() };
        assert!(off.validate().is_err());
    }

    #[test]
    fn the_development_round_trips_and_is_absent_by_default() {
        let json = serde_json::to_string(&Recipe::default()).unwrap();
        assert!(!json.contains("develop"), "{json}");
        assert_eq!(serde_json::from_str::<Recipe>(&json).unwrap().develop, None);
        // The default is what the command does without flags.
        assert_eq!(
            Develop::default(),
            Develop {
                wb: WhiteBalance::AsShot,
                mask: MaskMode::Dubois,
                pixel_sharp: false,
                bands: Bands::Default,
                film: None,
                chroma_noise: false,
                distortion: false,
            }
        );
        // Every balance and every mode, in the command's words.
        let cases = [
            (WhiteBalance::AsShot, MaskMode::Dubois, r#"{"wb":"as-shot","mask":"dubois","bands":"default"}"#),
            (
                WhiteBalance::GrayWorld,
                MaskMode::Adaptive,
                r#"{"wb":"gray-world","mask":"adaptive","bands":"default"}"#,
            ),
            (WhiteBalance::None, MaskMode::Off, r#"{"wb":"none","mask":"off","bands":"default"}"#),
            (
                WhiteBalance::Manual([2.125, 1.0, 1.5]),
                MaskMode::Dubois,
                r#"{"wb":[2.125,1.0,1.5],"mask":"dubois","bands":"default"}"#,
            ),
        ];
        for (wb, mask, text) in cases {
            let r = Recipe { develop: Some(Develop { wb, mask, ..Develop::default() }), ..Recipe::default() };
            r.validate().unwrap();
            let json = serde_json::to_string(&r).unwrap();
            assert!(json.contains(&format!(r#""develop":{text}"#)), "{json}");
            assert_eq!(serde_json::from_str::<Recipe>(&json).unwrap(), r);
        }
        // A part left out is the default's part.
        let curve = serde_json::to_string(&Tone::paper()).unwrap();
        let read = |develop: &str| {
            serde_json::from_str::<Recipe>(&format!(r#"{{"curve":{curve},"develop":{develop}}}"#))
        };
        assert_eq!(read("{}").unwrap().develop, Some(Develop::default()));
        assert_eq!(
            read(r#"{"wb":"none"}"#).unwrap().develop,
            Some(Develop { wb: WhiteBalance::None, ..Develop::default() })
        );
        // A word that is none of them is refused, not read as a default.
        assert!(read(r#"{"wb":"daylight"}"#).is_err());
        assert!(read(r#"{"mask":"on"}"#).is_err());
        // The flag forces the Dubois mask; it does not choose the bands.
        assert!(!serde_json::to_string(&Develop::default()).unwrap().contains("pixel_sharp"));
        let sharp = Develop::default().with_pixel_sharp(true);
        let asked = serde_json::to_string(&sharp).unwrap();
        assert!(asked.contains(r#""pixel_sharp":true"#), "{asked}");
        assert_eq!(serde_json::from_str::<Develop>(&asked).unwrap(), sharp);
        let sep = sharp.separate_params();
        assert_eq!(sep.mask, MaskMode::Dubois);
        assert_eq!(sep.dubois, crate::dubois::DuboisParams::default());
        assert_eq!(Develop::default().separate_params().dubois, crate::dubois::DuboisParams::default());
        // A recipe that names no bands, or an older name, has the default ones.
        assert_eq!(read(r#"{"bands":"pixel-sharp"}"#).unwrap().develop, Some(Develop::default()));
        let asked = serde_json::to_string(&Develop::default()).unwrap();
        assert_eq!(asked, r#"{"wb":"as-shot","mask":"dubois","bands":"default"}"#);
        assert_eq!(read(r#"{"bands":"default"}"#).unwrap().develop, Some(Develop::default()));
        assert_eq!(read(r#"{"bands":"compromise"}"#).unwrap().develop, Some(Develop::default()));
        assert_eq!(read(r#"{"bands":"open"}"#).unwrap().develop, Some(Develop::default()));
        assert_eq!(Develop::default().separate_params().dubois, crate::dubois::DuboisParams::default());
        // The flag leaves the bands, and they are the Dubois mask's alone.
        let both = Develop::default().with_pixel_sharp(true);
        assert_eq!(both.bands, Bands::Default);
        assert_eq!(both.separate_params().dubois, crate::dubois::DuboisParams::default());
        assert_eq!(both.with_pixel_sharp(false).bands, Bands::Default);
        assert!(read(r#"{"bands":"soft"}"#).is_err());
        assert!(read(r#"{"bands":"auto"}"#).is_err());
        for bands in Bands::ALL {
            assert_eq!(Bands::parse(bands.name()), Some(bands));
        }
        assert_eq!(Bands::parse("Default"), Some(Bands::Default));
        assert_eq!(Bands::parse("Compromise"), Some(Bands::Default));
        assert_eq!(Bands::parse("pixel-sharp"), Some(Bands::Default));
        assert_eq!(Bands::parse("wide"), None);
        // The chroma-noise gate is off unless the file asks for it.
        assert!(!serde_json::to_string(&Develop::default()).unwrap().contains("chroma_noise"));
        assert!(!read("{}").unwrap().develop.unwrap().chroma_noise);
        let gated = Develop { chroma_noise: true, ..Develop::default() };
        let asked = serde_json::to_string(&gated).unwrap();
        assert!(asked.contains(r#""chroma_noise":true"#), "{asked}");
        assert_eq!(serde_json::from_str::<Develop>(&asked).unwrap(), gated);
        assert!(gated.separate_params().chroma_noise);
        assert!(!Develop::default().separate_params().chroma_noise);
        assert!(!serde_json::to_string(&Develop::default()).unwrap().contains("distortion"));
        assert!(!read("{}").unwrap().develop.unwrap().distortion);
        let asked = Develop { distortion: true, ..Develop::default() };
        assert!(serde_json::to_string(&asked).unwrap().contains(r#""distortion":true"#));
        assert!(read(r#"{"wb":[1.0,1.0]}"#).is_err());
        // Multipliers must be positive numbers.
        for bad in [[0.0, 1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, f64::NAN]] {
            let r = Recipe {
                develop: Some(Develop { wb: WhiteBalance::Manual(bad), ..Develop::default() }),
                ..Recipe::default()
            };
            assert!(r.validate().is_err(), "{bad:?}");
        }
    }

    /// A film negative is part of the development: its kind and where
    /// its clear film comes from. A file that does not say is a picture
    /// of the scene and is written as it always was. The paper of the
    /// recipe does not carry the film; whoever prints sets it from the
    /// negative.
    #[test]
    fn the_film_round_trips_and_is_absent_by_default() {
        use crate::film::{Film, FilmBase, FilmKind};
        assert!(!serde_json::to_string(&Develop::default()).unwrap().contains("film"));
        let cases = [
            (Film::default(), r#""film":{"kind":"black-and-white","base":"auto"}"#),
            (
                Film { kind: FilmKind::Colour, base: FilmBase::Auto },
                r#""film":{"kind":"colour","base":"auto"}"#,
            ),
            (
                Film { kind: FilmKind::Colour, base: FilmBase::Measured([0.125, 0.25, 0.0625]) },
                r#""film":{"kind":"colour","base":[0.125,0.25,0.0625]}"#,
            ),
        ];
        for (film, text) in cases {
            let develop = Develop { film: Some(film), ..Develop::default() };
            let r = Recipe { develop: Some(develop), curve: Tone::paper(), ..Recipe::default() };
            r.validate().unwrap();
            let json = serde_json::to_string(&r).unwrap();
            assert!(json.contains(text), "{json}");
            assert_eq!(serde_json::from_str::<Recipe>(&json).unwrap(), r);
        }
        let read = |film: &str| serde_json::from_str::<Develop>(&format!(r#"{{"film":{film}}}"#));
        // A part left out is black-and-white, read from the frame.
        assert_eq!(read("{}").unwrap().film, Some(Film::default()));
        assert_eq!(
            read(r#"{"kind":"colour"}"#).unwrap().film,
            Some(Film { kind: FilmKind::Colour, base: FilmBase::Auto })
        );
        // A word that is none of them is refused.
        assert!(read(r#"{"kind":"slide"}"#).is_err());
        assert!(read(r#"{"base":"rebate"}"#).is_err());
        assert!(read(r#"{"base":[0.1,0.2]}"#).is_err());
        assert!(read(r#"{"colour":true}"#).is_err());
        // The clear film lets some light through on every channel.
        for bad in [[0.0, 0.2, 0.2], [0.2, -0.1, 0.2], [0.2, 0.2, f64::INFINITY]] {
            let film = Film { kind: FilmKind::Colour, base: FilmBase::Measured(bad) };
            let develop = Develop { film: Some(film), ..Develop::default() };
            let r = Recipe { develop: Some(develop), ..Recipe::default() };
            assert!(r.validate().is_err(), "{bad:?}");
        }
        // The paper says nothing of the film in the file, and reads none.
        let under_film = Tone::Paper(crate::paper::SplitGrade::new(0.5, -0.25).on_film(true));
        let json = serde_json::to_string(&under_film).unwrap();
        assert_eq!(json, r#"{"paper":"multigrade","soft":0.5,"hard":-0.25}"#);
        assert!(!serde_json::from_str::<Tone>(&json).unwrap().is_film());
        assert!(serde_json::from_str::<Tone>(r#"{"paper":"multigrade","film":true}"#).is_err());
        for kind in FilmKind::ALL {
            assert_eq!(FilmKind::parse(kind.name()), Some(kind));
        }
        assert_eq!(FilmKind::parse("BW"), Some(FilmKind::BlackAndWhite));
        assert_eq!(FilmKind::parse("color"), Some(FilmKind::Colour));
        assert_eq!(FilmKind::parse("slide"), None);
    }

    #[test]
    fn full_recipe_round_trips() {
        let r = Recipe {
            place: -0.5,
            curve: Tone::Paper(crate::paper::SplitGrade::new(0.25, -0.5)),
            resample: ResampleKernel::BSpline,
            size: Some(PrintSize::Physical { width_in: 11.811, height_in: 15.748 }),
            dpi: 360.0,
            border_mm: 20.0,
            black_mm: 8.0,
            sharpen: Sharpen::Deconv { passes: 5, usm_amount: 0.5 },
            ..Recipe::default()
        };
        r.validate().unwrap();
        let json = serde_json::to_string_pretty(&r).unwrap();
        assert!(json.contains(r#""paper": "multigrade""#), "{json}");
        let back: Recipe = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
        assert_eq!(r.border_px(), 283);
        assert_eq!(r.black_px(), 113);
        assert_eq!(r.frame_px(), 396);
        // Each ring on its own: black may be wider than white, or stand alone.
        let wider = Recipe { black_mm: 40.0, ..r.clone() };
        assert_eq!(wider.black_px(), 567);
        let alone = Recipe { border_mm: 0.0, black_mm: 8.0, ..r.clone() };
        assert_eq!((alone.border_px(), alone.black_px(), alone.frame_px()), (0, 113, 113));
        // Older fields missing: defaults fill in.
        let minimal: Recipe =
            serde_json::from_str(r#"{"curve":{"schema":1,"name":"neutral","points":[[0,0],[1,1]],"encoding":"gamma22","fitted_against":null}}"#)
                .unwrap();
        assert_eq!(minimal, Recipe::default());
    }

    /// A key this version does not know changes the print somewhere else:
    /// a later version's recipe, or a slip of the hand. Read without it,
    /// the picture would be another one without a word.
    #[test]
    fn a_key_the_reader_does_not_know_is_refused_by_name() {
        let refused = |json: &str, key: &str| {
            let err = serde_json::from_str::<Recipe>(json).unwrap_err().to_string();
            assert!(err.contains(&format!("unknown field `{key}`")), "{json}: {err}");
        };
        refused(r#"{"boarder_mm": 10}"#, "boarder_mm");
        refused(r#"{"quarter_turn": 1}"#, "quarter_turn");
        refused(r#"{"peak": {"on": true, "radious": 2}}"#, "radious");
        refused(r#"{"develop": {"wb": "as-shot", "moire_net": true}}"#, "moire_net");
        refused(r#"{"plate": {"filters": "camera", "lamp": [0, 0]}}"#, "lamp");
        refused(r#"{"crop": {"x": 0, "y": 0, "w": 10, "h": 10, "angle": 1}}"#, "angle");
        refused(r#"{"curve": {"paper": "multigrade", "sof": 0.5}}"#, "sof");
        // Every key at rest is left out of the file, so what an earlier
        // version wrote still reads.
        let written = serde_json::to_string(&Recipe::on_paper()).unwrap();
        assert_eq!(serde_json::from_str::<Recipe>(&written).unwrap(), Recipe::on_paper());
        let newer = Recipe { schema: SCHEMA + 1, ..Recipe::default() };
        assert!(newer.validate().unwrap_err().to_string().contains("newer than this program reads"));
    }

    #[test]
    fn validation_catches_ranges() {
        let bad = Recipe { place: 9.0, ..Recipe::default() };
        assert!(bad.validate().is_err());
        let bad = Recipe { sharpen: Sharpen::Usm { amount: 2.0 }, ..Recipe::default() };
        assert!(bad.validate().is_err());
        let bad = Recipe { sharpen: Sharpen::Deconv { passes: 0, usm_amount: 0.0 }, ..Recipe::default() };
        assert!(bad.validate().is_err());
        let bad = Recipe { border_mm: -1.0, ..Recipe::default() };
        assert!(bad.validate().is_err());
        let bad = Recipe { black_mm: -1.0, ..Recipe::default() };
        assert!(bad.validate().is_err());
        let bad = Recipe { schema: 2, ..Recipe::default() };
        assert!(bad.validate().is_err());
        let bad = Recipe { dpi: 1e7, ..Recipe::default() };
        assert!(bad.validate().is_err());
        let bad = Recipe { border_mm: 1e6, ..Recipe::default() };
        assert!(bad.validate().is_err());
        let bad = Recipe { border_mm: 1000.0, dpi: 10_000.0, ..Recipe::default() };
        assert!(bad.validate().is_err(), "a metre of border at 10 000 dpi is 400 000 px a side");
        let bad = Recipe {
            size: Some(PrintSize::Physical { width_in: f64::NAN, height_in: 1.0 }),
            ..Recipe::default()
        };
        assert!(bad.validate().is_err());
        let bad = Recipe {
            size: Some(PrintSize::Physical { width_in: 300.0, height_in: 300.0 }),
            dpi: 1000.0,
            ..Recipe::default()
        };
        assert!(bad.validate().is_err(), "90 gigapixels");
        let big_but_fine = Recipe {
            size: Some(PrintSize::Physical { width_in: 80.0, height_in: 60.0 }),
            dpi: 360.0,
            ..Recipe::default()
        };
        big_but_fine.validate().unwrap();
        let bad = Recipe { curve: Tone::Paper(crate::paper::SplitGrade::new(0.0, 9.0)), ..Recipe::default() };
        assert!(bad.validate().is_err());
        Recipe::on_paper().validate().unwrap();
        let peak_on = Recipe { peak: Peak { on: true, radius: 1.4, amount: 0.35 }, ..Recipe::default() };
        peak_on.validate().unwrap();
        let json = serde_json::to_string(&peak_on).unwrap();
        let back: Recipe = serde_json::from_str(&json).unwrap();
        assert_eq!(back.peak, peak_on.peak, "{json}");
        let off = Recipe { peak: Peak { on: false, radius: 1.4, amount: 0.35 }, ..Recipe::default() };
        let kept: Recipe = serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
        assert!(!kept.peak.on);
        assert!((kept.peak.radius - 1.4).abs() < 1e-12);
        let bad = Recipe { peak: Peak { on: true, radius: 0.1, amount: 0.2 }, ..Recipe::default() };
        assert!(bad.validate().is_err());
        assert!(Sharpen::Usm { amount: 1.5 }.validate().is_ok());
        assert!(Sharpen::Usm { amount: 1.6 }.validate().is_err());
        assert!(!Sharpen::Deconv { passes: 3, usm_amount: 0.0 }.uses_mask());
        assert!(Sharpen::Deconv { passes: 3, usm_amount: 0.3 }.uses_mask());
    }

    #[test]
    fn angle_in_the_file_and_within_its_limit() {
        // Zero is not written: an old reader sees the recipe it knows.
        let flat = Recipe::on_paper();
        let json = serde_json::to_string(&flat).unwrap();
        assert!(!json.contains("angle"), "{json}");
        // A file without the field reads as zero.
        let back: Recipe = serde_json::from_str(&json).unwrap();
        assert_eq!(back.angle, 0.0);
        // A turn goes through the file to the bit.
        let turned = Recipe { angle: -1.7345, ..Recipe::on_paper() };
        turned.validate().unwrap();
        let back: Recipe = serde_json::from_str(&serde_json::to_string(&turned).unwrap()).unwrap();
        assert_eq!(back.angle.to_bits(), turned.angle.to_bits());
        // Beyond the limit, and not a number: refused.
        assert!(Recipe { angle: 45.0, ..Recipe::on_paper() }.validate().is_ok());
        assert!(Recipe { angle: -45.0, ..Recipe::on_paper() }.validate().is_ok());
        assert!(Recipe { angle: 45.01, ..Recipe::on_paper() }.validate().is_err());
        assert!(Recipe { angle: f64::NAN, ..Recipe::on_paper() }.validate().is_err());
    }

    #[test]
    fn quarter_turns_in_the_file_and_within_their_limit() {
        // None is not written: an old reader sees the recipe it knows, and
        // a file without the field turns nothing.
        let json = serde_json::to_string(&Recipe::on_paper()).unwrap();
        assert!(!json.contains("quarter_turns"), "{json}");
        let back: Recipe = serde_json::from_str(&json).unwrap();
        assert_eq!(back.quarter_turns, 0);
        for q in 1..=3 {
            let turned = Recipe { quarter_turns: q, ..Recipe::on_paper() };
            turned.validate().unwrap();
            let json = serde_json::to_string(&turned).unwrap();
            assert!(json.contains(&format!(r#""quarter_turns":{q}"#)), "{json}");
            assert_eq!(serde_json::from_str::<Recipe>(&json).unwrap(), turned);
        }
        assert!(Recipe { quarter_turns: 4, ..Recipe::on_paper() }.validate().is_err());
    }

    #[test]
    fn the_turns_go_into_the_orientation_the_window_and_the_burns() {
        use crate::burn::{Light, Tip};
        let stroke = Stroke::Hand {
            tip: Tip { rx: 0.05, ry: 0.02, angle: 10.0, feather: 0.01 },
            stops: 0.5,
            light: Light::Both,
            points: vec![[0.2, 0.1], [0.3, -0.1]],
        };
        let r = Recipe {
            quarter_turns: 1,
            crop: Some(CropRect { x: 10, y: 20, w: 30, h: 15 }),
            burns: vec![stroke.clone()],
            ..Recipe::on_paper()
        };
        // A 100×60 negative, upright as stored.
        let (o, t) = r.with_turns_applied(1, 100, 60);
        assert_eq!(o, crate::print::rotated(1, 1));
        assert_eq!(t.quarter_turns, 0);
        // The window in the 60×100 picture: its left edge is what was
        // below it, its top what was left of it.
        assert_eq!(t.crop, Some(CropRect { x: 60 - (20 + 15), y: 10, w: 15, h: 30 }));
        assert_eq!(t.burns, vec![stroke.turned(1)]);
        // Stored on its side (orientation 6), the upright file is 60×100.
        let (o, t) = r.with_turns_applied(6, 100, 60);
        assert_eq!(o, crate::print::rotated(6, 1));
        assert_eq!(t.crop, Some(CropRect { x: 100 - (20 + 15), y: 10, w: 15, h: 30 }));
        // Four turns are none, and no turn leaves the recipe as it is.
        let flat = Recipe { quarter_turns: 0, ..r.clone() };
        assert_eq!(flat.with_turns_applied(6, 100, 60), (6, flat.clone()));
        let mut round = (1u16, r.clone());
        for _ in 0..4 {
            let (o, t) = Recipe { quarter_turns: 1, ..round.1 }.with_turns_applied(round.0, 100, 60);
            round = (o, t);
        }
        assert_eq!(round.0, 1);
        assert_eq!(round.1.crop, r.crop);
    }

    #[test]
    fn burns_in_the_file_and_within_their_limits() {
        use crate::burn::{Light, Tip};
        // None: not written, and a file without them reads as none.
        let plain = Recipe::on_paper();
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("burns"), "{json}");
        assert!(serde_json::from_str::<Recipe>(&json).unwrap().burns.is_empty());
        let burned = Recipe {
            burns: vec![
                Stroke::Hand {
                    tip: Tip { rx: 0.3, ry: 0.2, angle: 15.0, feather: 0.05 },
                    stops: -1.0,
                    light: Light::Both,
                    points: vec![[0.1, -0.2], [0.15, -0.1]],
                },
                Stroke::Card {
                    x: 0.0,
                    y: -0.3,
                    angle: -90.0,
                    travel: 0.1,
                    feather: 0.1,
                    stops: 2.0,
                    light: Light::Soft,
                },
            ],
            ..Recipe::on_paper()
        };
        burned.validate().unwrap();
        let json = serde_json::to_string_pretty(&burned).unwrap();
        assert!(json.contains(r#""tool": "card""#) && json.contains(r#""light": "soft""#), "{json}");
        let back: Recipe = serde_json::from_str(&json).unwrap();
        assert_eq!(back, burned);
        let hot = Recipe {
            burns: vec![Stroke::Card {
                x: 0.0,
                y: 0.0,
                angle: 0.0,
                travel: 0.0,
                feather: 0.0,
                stops: 9.0,
                light: Light::Both,
            }],
            ..Recipe::on_paper()
        };
        assert!(hot.validate().is_err());
    }

    /// The spots are the negative's, like the development: in the file
    /// when there are any, read back to the bit, refused out of their
    /// limits, and not moved by the picture's turns, which come after
    /// the negative.
    #[test]
    fn spots_in_the_file_and_within_their_limits() {
        use crate::spot::{Spot, DIAMETER_LIMIT};
        let plain = Recipe::on_paper();
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("spots"), "{json}");
        assert!(serde_json::from_str::<Recipe>(&json).unwrap().spots.is_empty());
        let spotted = Recipe {
            spots: vec![
                Spot { adaptive: false, ordered: false, d: 0.0031, points: vec![[0.1234567890123, -0.2]] },
                Spot {
                    adaptive: false,
                    ordered: false,
                    d: 0.0015,
                    points: vec![[-0.3, 0.1], [-0.25, 0.12], [-0.2, 0.11]],
                },
            ],
            quarter_turns: 1,
            ..Recipe::on_paper()
        };
        spotted.validate().unwrap();
        let json = serde_json::to_string(&spotted).unwrap();
        assert!(json.contains(r#""spots":[{"d":0.0031,"points":[[0.1234567890123,-0.2]]},"#), "{json}");
        assert_eq!(serde_json::from_str::<Recipe>(&json).unwrap(), spotted);
        assert_eq!(spotted.with_turns_applied(1, 100, 60).1.spots, spotted.spots);
        let wide = Recipe {
            spots: vec![Spot {
                adaptive: false,
                ordered: false,
                d: 2.0 * DIAMETER_LIMIT,
                points: vec![[0.0, 0.0]],
            }],
            ..plain
        };
        assert!(wide.validate().unwrap_err().to_string().contains("spot diameter"));
        let err = serde_json::from_str::<Recipe>(r#"{"spots":[{"d":0.01,"points":[[0,0]],"feather":1}]}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("unknown field `feather`"), "{err}");
    }

    #[test]
    fn crop_turns_and_fits() {
        let r = CropRect { x: 10, y: 20, w: 30, h: 40 };
        let back = r.turned(4, 100, 80);
        assert_eq!(back, r.sanitized(100, 80));
        let once = r.rotate_cw(100, 80);
        assert_eq!(once, CropRect { x: 20, y: 10, w: 40, h: 30 });
        assert_eq!(once.turned(3, 80, 100), r);

        // 8×10 in a 100×80 landscape: long side across, so 10:8, width-limited.
        let fit = CropRect::inscribed(100, 80, 10, 8);
        assert_eq!(fit.h, 80);
        assert_eq!(fit.w, 100);
        assert_eq!(fit.x, 0);

        // 8×10 on a square, long side across: 10 wide, 8 tall.
        let sq = CropRect::inscribed(100, 100, 10, 8);
        assert_eq!((sq.w, sq.h), (100, 80));
        assert_eq!(sq.y, 10);

        let square = CropRect::inscribed(90, 40, 1, 1);
        assert_eq!((square.w, square.h), (40, 40));

        let moved = fit.shift(5, -3, 100, 80);
        assert_eq!(moved.y, 0);
        assert!(moved.x <= 100 - moved.w);
        // A stale window larger than the image is pulled inside, not a panic.
        let stale = CropRect { x: 0, y: 0, w: 300, h: 300 }.shift(1, 1, 100, 80);
        assert_eq!(stale, CropRect { x: 0, y: 0, w: 100, h: 80 });

        let shrunk = sq.scale_corner(CropCorner::Se, (sq.x as i32 + 50, sq.y as i32 + 80), 100, 100, (10, 8));
        assert_eq!(shrunk.x, sq.x);
        assert_eq!(shrunk.y, sq.y);
        assert!(shrunk.w < sq.w);
        assert_eq!(shrunk.w * 8, shrunk.h * 10);
    }

    /// 75005×50000 is past one f64 plane and inside a strip TIFF. One more
    /// digit on the width is neither.
    #[test]
    fn a_gigapixel_sheet_is_a_strip_and_not_a_whole_plane() {
        use crate::print::PrintSize;
        let sheet = |width_px: f64, height_px: f64| Recipe {
            dpi: 300.0,
            size: Some(PrintSize::Physical { width_in: width_px / 300.0, height_in: height_px / 300.0 }),
            ..Recipe::on_paper()
        };
        let asked = sheet(75005.0, 50000.0);
        assert!(asked.sheet_needs_strips());
        assert!(asked.validate().is_err());
        asked.validate_for_strips().unwrap();
        let typed = sheet(750050.0, 50000.0);
        assert!(typed.validate_for_strips().is_err());
        let native = Recipe::on_paper();
        assert!(!native.sheet_needs_strips());
        native.validate().unwrap();
    }

    /// A recipe whose sheet is written in strips comes back from its file
    /// as it went in. One past the strip limit is still refused.
    #[test]
    fn a_strip_sheet_is_read_back_from_its_file() {
        use crate::print::PrintSize;
        let dir = std::env::temp_dir().join(format!("mimizan-strip-recipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = |width_cm: f64, height_cm: f64| Recipe {
            dpi: 720.0,
            size: Some(PrintSize::Physical { width_in: width_cm / 2.54, height_in: height_cm / 2.54 }),
            border_mm: 7.0,
            ..Recipe::on_paper()
        };
        let asked = sheet(100.0, 150.0);
        assert!(asked.sheet_needs_strips());
        let path = dir.join("big.recipe.json");
        asked.save(&path).unwrap();
        assert_eq!(Recipe::load(&path).unwrap(), asked);
        let typed = sheet(1000.0, 1000.0);
        assert!(typed.validate_for_strips().is_err());
        typed.save(&path).unwrap();
        assert!(Recipe::load(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
