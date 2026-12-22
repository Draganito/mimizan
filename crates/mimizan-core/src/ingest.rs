//! Normalisation, saturation mask, defect repair, channel balance: the raw
//! frame becomes a mosaic the separation can read, or, where the file
//! already has three channels a pixel, the balanced channels themselves
//! ([`ingest_rgb`]).

use crate::cfa::{BayerPhase, Color};
use crate::decode::{RawFrame, Rect, SensorKind};
use crate::plane::Plane;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// `sigma(s) = a*sqrt(max(s,0)) + b`, normalised units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoiseModel {
    pub a: f64,
    pub b: f64,
}

impl Default for NoiseModel {
    fn default() -> Self {
        Self { a: 0.005, b: 2e-4 }
    }
}

impl NoiseModel {
    /// Noise standard deviation at level `s`.
    #[inline]
    pub fn sigma(&self, s: f64) -> f64 {
        self.a * s.max(0.0).sqrt() + self.b
    }
    /// Noise variance at level `s`.
    #[inline]
    pub fn variance(&self, s: f64) -> f64 {
        let v = self.sigma(s);
        v * v
    }
}

/// Channel balance applied before separation.
/// A neutral subject must give empty chrominance carriers, otherwise the raw
/// channel gains modulate the whole luminance spectrum onto the carriers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum WhiteBalance {
    /// As-shot multipliers from the file; gray-world when absent.
    AsShot,
    /// Means of the three CFA channels over unsaturated pixels.
    GrayWorld,
    /// Explicit multipliers R,G,B (normalised to G = 1 internally).
    Manual([f64; 3]),
    /// No balance: raw levels as they are.
    None,
}

/// Default of [`IngestParams::sat_margin`]: a raw sample at or above
/// `white · (1 − 0.02)` counts as saturated. The thumbnails use the same.
pub const SAT_MARGIN: f64 = 0.02;

/// Settings of the ingest stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IngestParams {
    /// A raw sample at or above `white · (1 − sat_margin)` counts as saturated.
    pub sat_margin: f64,
    /// Radius, in pixels, the saturation mask grows by.
    pub sat_dilate: usize,
    /// A sample this many sigma outside its same-colour neighbours is a defect.
    pub defect_sigma: f64,
    /// Replace the defects by their neighbours' median. Off by default:
    /// every photosite stays as measured and the report only counts them.
    /// On for a hot pixel from a long exposure or an old sensor without its
    /// own pixel map.
    pub repair_defects: bool,
    /// Noise model in normalised raw units, before balance.
    pub noise: NoiseModel,
    pub wb: WhiteBalance,
}

impl Default for IngestParams {
    fn default() -> Self {
        Self {
            sat_margin: SAT_MARGIN,
            sat_dilate: 2,
            defect_sigma: 8.0,
            repair_defects: false,
            noise: NoiseModel::default(),
            wb: WhiteBalance::AsShot,
        }
    }
}

/// What the file says about the camera, carried into the negative's description.
#[derive(Clone, Debug, Serialize)]
pub struct CameraInfo {
    pub make: String,
    pub model: String,
    pub clean_make: String,
    pub clean_model: String,
    pub bits: usize,
    #[serde(default)]
    pub exposure: crate::decode::Exposure,
}

/// Counts and settings the ingest stage reports into the description.
#[derive(Clone, Debug, Serialize)]
pub struct IngestReport {
    pub crop: Rect,
    /// Photosites at or above the saturation level. Of a three-channel
    /// file: the pixels with a channel there.
    pub saturated_raw: usize,
    /// Photosites inside the dilated saturation mask.
    pub saturated_dilated: usize,
    /// The balanced level above which a reading counts as light and not
    /// as colour ([`Mosaic::colour_ceiling`]). `None` on a monochrome
    /// sensor.
    #[serde(default)]
    pub colour_ceiling: Option<f64>,
    /// Photosites that read above that level, burnt out or not. 0 on a
    /// monochrome sensor. Of a three-channel file, as `saturated_raw`:
    /// the pixels with a channel above it.
    #[serde(default)]
    pub above_ceiling: usize,
    /// Photosites the defect rule flags: more than `defect_sigma` sigma
    /// outside the range of their same-colour neighbours. Counted always;
    /// replaced only when `defects_repaired`.
    pub defects: usize,
    /// Whether those photosites were replaced by the neighbour median
    /// (`IngestParams::repair_defects`) or left as measured.
    pub defects_repaired: bool,
    /// Rows (crop-relative) with more than eight defects and more than 50
    /// times the mean row count.
    pub defect_hot_rows: Vec<usize>,
    pub min_norm: f64,
    pub max_norm: f64,
    /// Multipliers R,G,B actually applied (G = 1).
    pub wb: [f64; 3],
    pub wb_source: String,
}

/// Cropped, normalised, channel-balanced mosaic plus everything downstream
/// stages need.
#[derive(Clone, Debug)]
pub struct Mosaic {
    pub plane: Plane,
    /// Phase at the crop origin; `None` for monochrome sensors.
    pub phase: Option<BayerPhase>,
    /// 1 where saturated (after dilation), else 0. Same size as `plane`.
    pub saturated: Vec<u8>,
    /// The balanced level at which the first of the three channels counts
    /// as burnt out ([`colour_ceiling`]); `None` on a monochrome sensor.
    ///
    /// The balance sets where each channel clips: a burnt-out photosite of
    /// colour `c` reads its multiplier `k_c`, so a burnt-out neutral enters
    /// as `(k_R, 1, k_B)`, a colour no scene had. Up to this level every
    /// channel can still be told from the others; above it a difference
    /// between two channels may be one clip against another. So the
    /// chrominance is estimated from the mosaic held to this level
    /// (`separate::separate`): what a photosite reads above it counts as
    /// light and not as colour. The luminance is estimated from the
    /// mosaic as it is and is not touched.
    pub colour_ceiling: Option<f64>,
    /// Noise model in raw normalised units (before balance).
    pub noise: NoiseModel,
    /// Multipliers R,G,B applied to `plane` (G = 1).
    pub wb: [f64; 3],
    pub orientation: u16,
    pub camera: CameraInfo,
    pub xyz_to_cam: Option<[[f64; 3]; 3]>,
    pub report: IngestReport,
}

impl Mosaic {
    /// Noise variance of a balanced pixel of colour `c` at balanced level `s`.
    #[inline]
    pub fn balanced_variance(&self, c: Color, s: f64) -> f64 {
        let k = self.wb[c as usize];
        k * k * self.noise.variance(s / k)
    }

    /// Mean noise variance of the balanced mosaic inside a block whose
    /// per-colour mean levels are `levels` (R, G, B, balanced units); the
    /// per-bin noise floor for block spectra. The red and blue multipliers
    /// make their variance dominate, so one pooled level is not good enough.
    pub fn mosaic_variance(&self, levels: [f64; 3]) -> f64 {
        match self.phase {
            Some(_) => {
                0.25 * self.balanced_variance(Color::R, levels[0])
                    + 0.5 * self.balanced_variance(Color::G, levels[1])
                    + 0.25 * self.balanced_variance(Color::B, levels[2])
            }
            None => self.noise.variance(levels[1]),
        }
    }

    /// Per-colour mean levels of the `n`×`n` block at (x0, y0); for a
    /// monochrome mosaic all three entries hold the block mean. `n` must be
    /// even and the block must lie inside the plane.
    pub fn block_levels(&self, x0: usize, y0: usize, n: usize) -> [f64; 3] {
        let mut sum = [0.0f64; 3];
        let mut cnt = [0usize; 3];
        match self.phase {
            Some(ph) => {
                for y in y0..y0 + n {
                    let row = &self.plane.row(y)[x0..x0 + n];
                    let c0 = ph.color_at(x0, y) as usize;
                    let c1 = ph.color_at(x0 + 1, y) as usize;
                    let (mut s0, mut s1) = (0.0, 0.0);
                    for pair in row.as_chunks::<2>().0 {
                        s0 += pair[0];
                        s1 += pair[1];
                    }
                    sum[c0] += s0;
                    cnt[c0] += n / 2;
                    sum[c1] += s1;
                    cnt[c1] += n / 2;
                }
                let mut out = [0.0; 3];
                for c in 0..3 {
                    out[c] = if cnt[c] > 0 { sum[c] / cnt[c] as f64 } else { 0.0 };
                }
                out
            }
            None => {
                let mut s = 0.0;
                for y in y0..y0 + n {
                    s += self.plane.row(y)[x0..x0 + n].iter().sum::<f64>();
                }
                [s / (n * n) as f64; 3]
            }
        }
    }
}

/// Multiply each CFA position by its channel multiplier in place.
pub fn apply_balance(plane: &mut Plane, phase: BayerPhase, wb: [f64; 3]) {
    let w = plane.width;
    plane.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let k0 = wb[phase.color_at(0, y) as usize];
        let k1 = wb[phase.color_at(1, y) as usize];
        for (x, v) in row.iter_mut().enumerate() {
            *v *= if x & 1 == 0 { k0 } else { k1 };
        }
    });
}

/// Gray-world multipliers: `mean_G / mean_c` over unsaturated pixels.
pub fn gray_world(plane: &Plane, phase: BayerPhase, saturated: &[u8]) -> [f64; 3] {
    let w = plane.width;
    // Per-row partial sums in parallel, combined in row order: the result does
    // not depend on how rayon splits the work.
    let rows: Vec<([f64; 3], [usize; 3])> = plane
        .data
        .par_chunks(w)
        .zip(saturated.par_chunks(w))
        .enumerate()
        .map(|(y, (row, srow))| {
            let mut s = [0.0f64; 3];
            let mut n = [0usize; 3];
            for x in 0..w {
                if srow[x] == 0 {
                    let c = phase.color_at(x, y) as usize;
                    s[c] += row[x];
                    n[c] += 1;
                }
            }
            (s, n)
        })
        .collect();
    let (mut sum, mut cnt) = ([0.0f64; 3], [0usize; 3]);
    for (s, n) in rows {
        for c in 0..3 {
            sum[c] += s[c];
            cnt[c] += n[c];
        }
    }
    let mean = |c: usize| if cnt[c] > 0 { sum[c] / cnt[c] as f64 } else { 0.0 };
    let (r, g, b) = (mean(0), mean(1), mean(2));
    if r <= 0.0 || g <= 0.0 || b <= 0.0 {
        return [1.0; 3];
    }
    [g / r, 1.0, g / b]
}

/// What a grey card in the frame measured: the balance and the figures it
/// rests on, so the user can judge the reading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardReading {
    /// Balance multipliers R, G, B with G = 1, as `gray_world` gives them.
    pub wb: [f64; 3],
    /// Mean of the unsaturated R, G and B photosites, normalised between
    /// black and white (1.0 = white level).
    pub mean: [f64; 3],
    /// Photosites that went into the means; of a three-channel file,
    /// samples: three for each pixel counted.
    pub counted: usize,
    /// Photosites of the window at or above the saturation threshold; they
    /// are left out of the means. Of a three-channel file, the pixels with
    /// a channel there.
    pub clipped: usize,
    /// Photosites in the window; of a three-channel file, its pixels.
    pub total: usize,
    /// The window as measured, in frame coordinates.
    pub window: Rect,
}

/// Balance from a grey card: `mean_G / mean_c` over the unsaturated
/// photosites of a window of the frame, the same rule as `gray_world` on
/// the card alone. `centre` is in frame coordinates; the window is
/// `2·half` wide and high and is pulled inside the frame's crop. Of a
/// three-channel file the window's pixels are read, and `counted`,
/// `clipped` and `total` count samples and pixels as said there. A
/// monochrome sensor, a crop outside the frame, a white level not above
/// black, an empty window, a window with no usable photosite of a colour,
/// or a card at black is an error, as in [`ingest`]: never a panic or an
/// infinite multiplier.
pub fn card_balance(
    frame: &RawFrame,
    p: &IngestParams,
    centre: (usize, usize),
    half: usize,
) -> crate::Result<CardReading> {
    let crop = match frame.kind {
        SensorKind::Bayer(_) => even_crop(frame.crop),
        SensorKind::Rgb => frame.crop,
        SensorKind::Mono => return Err(crate::Error::Invalid("a grey card needs a colour sensor".into())),
    };
    check_crop(frame, crop)?;
    check_levels(frame)?;
    if crop.w < 2 || crop.h < 2 {
        return Err(crate::Error::Invalid("the frame has no usable area".into()));
    }
    let side = (2 * half).max(2).min(crop.w).min(crop.h);
    let x0 = centre.0.saturating_sub(side / 2).clamp(crop.x, crop.x + crop.w - side);
    let y0 = centre.1.saturating_sub(side / 2).clamp(crop.y, crop.y + crop.h - side);
    let window = Rect { x: x0, y: y0, w: side, h: side };
    let (mut sum, mut cnt) = ([0.0f64; 3], [0usize; 3]);
    let mut clipped = 0usize;
    for y in y0..y0 + side {
        for x in x0..x0 + side {
            match frame.kind {
                SensorKind::Bayer(phase) => {
                    let raw = frame.data.get(y * frame.width + x);
                    let white = frame.white_at(x, y);
                    if !(raw.is_finite() && white.is_finite()) {
                        return Err(crate::Error::Invalid("a sensor sample is not a number".into()));
                    }
                    if raw >= white * (1.0 - p.sat_margin) {
                        clipped += 1;
                        continue;
                    }
                    let black = frame.black_at(x, y);
                    let c = phase.color_at(x, y) as usize;
                    sum[c] += (raw - black) / (white - black);
                    cnt[c] += 1;
                }
                // A pixel with a channel at the clip is left out whole:
                // its other two channels would balance against nothing.
                _ => {
                    let raw = frame.rgb_at(x, y);
                    if !raw.iter().all(|v| v.is_finite()) {
                        return Err(crate::Error::Invalid("a sensor sample is not a number".into()));
                    }
                    if (0..3).any(|c| raw[c] >= frame.white_rgb[c] * (1.0 - p.sat_margin)) {
                        clipped += 1;
                        continue;
                    }
                    for c in 0..3 {
                        let (black, white) = frame.channel_levels(c);
                        sum[c] += (raw[c] - black) / (white - black);
                        cnt[c] += 1;
                    }
                }
            }
        }
    }
    if cnt.contains(&0) {
        return Err(crate::Error::Invalid(format!(
            "no unsaturated photosite of every colour in the {side}x{side} window ({clipped} clipped)"
        )));
    }
    let mean = [sum[0] / cnt[0] as f64, sum[1] / cnt[1] as f64, sum[2] / cnt[2] as f64];
    // `<= 0.0` would let NaN through; the sum is finite, so `>` suffices.
    if !mean.iter().all(|&m| m > 0.0) {
        return Err(crate::Error::Invalid(
            "the card is black: a channel's mean is not above the black level".into(),
        ));
    }
    Ok(CardReading {
        wb: [mean[1] / mean[0], 1.0, mean[1] / mean[2]],
        mean,
        counted: cnt.iter().sum(),
        clipped,
        total: side * side,
        window,
    })
}

fn normalise_wb(wb: [f64; 3]) -> [f64; 3] {
    if wb[1] <= 0.0 || !wb.iter().all(|v| v.is_finite() && *v > 0.0) {
        return [1.0; 3];
    }
    [wb[0] / wb[1], 1.0, wb[2] / wb[1]]
}

/// Shift an odd crop origin inward by one pixel so the phase is unchanged.
pub fn even_crop(c: Rect) -> Rect {
    let mut r = c;
    if r.x % 2 == 1 {
        r.x += 1;
        r.w = r.w.saturating_sub(1);
    }
    if r.y % 2 == 1 {
        r.y += 1;
        r.h = r.h.saturating_sub(1);
    }
    r
}

/// The crop lies inside the frame, covers at least one pixel, and the
/// frame holds its samples. Every reader of `frame.data` through a crop
/// asks this first, so a bad crop is an error, not an index out of range.
pub(crate) fn check_crop(frame: &RawFrame, crop: Rect) -> crate::Result<()> {
    let (w, h) = (crop.w, crop.h);
    let fits = w > 0
        && h > 0
        && crop.x.checked_add(w).is_some_and(|x1| x1 <= frame.width)
        && crop.y.checked_add(h).is_some_and(|y1| y1 <= frame.height)
        && frame.holds_its_samples();
    if !fits {
        return Err(crate::Error::Invalid(format!(
            "crop {}x{} at {},{} does not fit a {}x{} frame",
            w, h, crop.x, crop.y, frame.width, frame.height
        )));
    }
    Ok(())
}

/// Every white level is finite and above every black level, so the
/// normalisation `(raw − black) / (white − black)` is finite and positive
/// for a sample above black.
pub(crate) fn check_levels(frame: &RawFrame) -> crate::Result<()> {
    let levels_ok = frame.black_tile.iter().all(|b| b.is_finite())
        && frame.white_rgb.iter().all(|wl| wl.is_finite())
        && frame.black_tile.iter().all(|b| frame.white_rgb.iter().all(|wl| wl > b));
    if !levels_ok {
        return Err(crate::Error::Invalid(format!(
            "white level {:?} is not above black level {:?}",
            frame.white_rgb, frame.black_tile
        )));
    }
    Ok(())
}

/// Crop, normalise to `[0, 1]` between black and white, mask saturation,
/// repair defects, and balance the channels. The crop must lie inside the
/// frame and every white level must be above its black level; a frame that
/// does not is an error, not a panic.
pub fn ingest(frame: &RawFrame, p: &IngestParams) -> crate::Result<Mosaic> {
    // A Bayer crop with an odd origin would move the phase. A monochrome
    // sensor has no phase, so every pixel of the file's crop stays.
    let (crop, phase) = match frame.kind {
        SensorKind::Bayer(ph) => {
            let crop = even_crop(frame.crop);
            (crop, Some(ph.shifted(crop.x, crop.y)))
        }
        SensorKind::Mono => (frame.crop, None),
        SensorKind::Rgb => {
            return Err(crate::Error::Invalid(
                "the file has three channels a pixel: there is no mosaic".into(),
            ));
        }
    };
    let (w, h) = (crop.w, crop.h);
    check_crop(frame, crop)?;
    check_levels(frame)?;

    // Normalise, flag raw saturation, and check for a non-finite sample in
    // one pass. A NaN would fail the sort in the defect median.
    let mut norm = vec![0.0f64; w * h];
    let mut sat_raw = vec![0u8; w * h];
    let (sat_raw_count, finite) = norm
        .par_chunks_mut(w)
        .zip(sat_raw.par_chunks_mut(w))
        .enumerate()
        .map(|(yy, (row, srow))| {
            let y = crop.y + yy;
            let mut count = 0usize;
            let mut finite = true;
            for (xx, (v, s)) in row.iter_mut().zip(srow.iter_mut()).enumerate() {
                let x = crop.x + xx;
                let raw = frame.data.get(y * frame.width + x);
                let black = frame.black_at(x, y);
                let white = frame.white_at(x, y);
                *v = (raw - black) / (white - black);
                finite &= v.is_finite();
                if raw >= white * (1.0 - p.sat_margin) {
                    *s = 1;
                    count += 1;
                }
            }
            (count, finite)
        })
        .reduce(|| (0, true), |a, b| (a.0 + b.0, a.1 && b.1));
    if !finite {
        return Err(crate::Error::Invalid("a sensor sample is not a number".into()));
    }

    let (saturated, sat_dilated_count) = dilate_counted(&sat_raw, w, h, p.sat_dilate);
    drop(sat_raw);
    let step = if phase.is_some() { 2usize } else { 1usize };
    let (plane_data, defects, hot_rows) = scan_defects(norm, &saturated, w, h, step, p);

    let (min_norm, max_norm) = plane_data
        .par_iter()
        .fold(|| (f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)))
        .reduce(|| (f64::INFINITY, f64::NEG_INFINITY), |a, b| (a.0.min(b.0), a.1.max(b.1)));

    let mut plane = Plane::from_vec(w, h, plane_data);
    let (wb, wb_source) = match (phase, p.wb) {
        (None, _) | (_, WhiteBalance::None) => ([1.0; 3], "none".to_string()),
        (Some(ph), WhiteBalance::AsShot) => match frame.wb_as_shot {
            Some(c) => (normalise_wb(c), "as-shot".to_string()),
            None => (gray_world(&plane, ph, &saturated), "gray-world (no as-shot)".to_string()),
        },
        (Some(ph), WhiteBalance::GrayWorld) => (gray_world(&plane, ph, &saturated), "gray-world".to_string()),
        (_, WhiteBalance::Manual(c)) => (normalise_wb(c), "manual".to_string()),
    };
    if let Some(ph) = phase {
        if wb != [1.0; 3] {
            apply_balance(&mut plane, ph, wb);
        }
    }
    let ceiling = colour_ceiling(frame, wb, p.sat_margin);
    let above_ceiling = ceiling.map_or(0, |c| plane.data.par_iter().filter(|&&v| v > c).count());

    Ok(Mosaic {
        plane,
        phase,
        saturated,
        colour_ceiling: ceiling,
        noise: p.noise,
        wb,
        orientation: frame.orientation,
        camera: CameraInfo {
            make: frame.make.clone(),
            model: frame.model.clone(),
            clean_make: frame.clean_make.clone(),
            clean_model: frame.clean_model.clone(),
            bits: frame.bits,
            exposure: frame.exposure.clone(),
        },
        xyz_to_cam: frame.xyz_to_cam,
        report: IngestReport {
            crop,
            saturated_raw: sat_raw_count,
            saturated_dilated: sat_dilated_count,
            colour_ceiling: ceiling,
            above_ceiling,
            defects,
            defects_repaired: p.repair_defects,
            defect_hot_rows: hot_rows,
            min_norm,
            max_norm,
            wb,
            wb_source,
        },
    })
}

/// The balanced level at which the first of the three channels counts as
/// burnt out: the lowest, over the four photosites of the Bayer tile, of
/// `k_c · (white · (1 − sat_margin) − black) / (white − black)`, the
/// saturation rule in the units of the balanced mosaic. With green at
/// multiplier one and red and blue above it, that is green's, a little
/// under 1; under a balance that puts red or blue below green it is
/// theirs. Of a three-channel file the lowest over its three channels.
/// `None` on a monochrome sensor, and where the levels give no positive
/// finite figure.
pub fn colour_ceiling(frame: &RawFrame, wb: [f64; 3], sat_margin: f64) -> Option<f64> {
    let of =
        |c: usize, black: f64, white: f64| wb[c] * (white * (1.0 - sat_margin) - black) / (white - black);
    let level = match frame.kind {
        SensorKind::Bayer(phase) => [(0, 0), (1, 0), (0, 1), (1, 1)]
            .into_iter()
            .map(|(x, y)| of(phase.color_at(x, y) as usize, frame.black_at(x, y), frame.white_at(x, y)))
            .fold(f64::INFINITY, f64::min),
        SensorKind::Rgb => (0..3)
            .map(|c| {
                let (black, white) = frame.channel_levels(c);
                of(c, black, white)
            })
            .fold(f64::INFINITY, f64::min),
        SensorKind::Mono => return None,
    };
    (level.is_finite() && level > 0.0).then_some(level)
}

/// The file's three channels, cropped, normalised and balanced, with
/// everything the stages after the separation need: what [`Mosaic`] is to
/// a mosaic. There is no mosaic here and nothing to separate; the
/// channels are the picture ([`crate::separate::from_channels`]).
#[derive(Clone, Debug)]
pub struct Channels {
    /// R, G, B, each multiplied by its `wb`.
    pub rgb: [Plane; 3],
    /// 1 where a channel of the pixel is saturated (after dilation), else
    /// 0. Same size as each plane.
    pub saturated: Vec<u8>,
    /// As [`Mosaic::colour_ceiling`]: the balanced level at which the
    /// first channel counts as burnt out.
    pub colour_ceiling: Option<f64>,
    /// Noise model in raw normalised units, as given; nothing here reads it.
    pub noise: NoiseModel,
    /// Multipliers R,G,B applied to `rgb` (G = 1).
    pub wb: [f64; 3],
    pub orientation: u16,
    pub camera: CameraInfo,
    pub xyz_to_cam: Option<[[f64; 3]; 3]>,
    pub report: IngestReport,
}

/// [`ingest`] for a three-channel frame ([`SensorKind::Rgb`]): crop,
/// normalise each channel to `[0, 1]` between its black and white, mask
/// the pixels with a saturated channel, and balance. No defect is looked
/// for: a photosite's neighbours are not in the file, the report counts
/// none and `repair_defects` does nothing. Gray world is the mean of each
/// channel over the unsaturated pixels. A frame of another kind, a crop
/// outside the frame or a white level not above black is an error.
pub fn ingest_rgb(frame: &RawFrame, p: &IngestParams) -> crate::Result<Channels> {
    if frame.kind != SensorKind::Rgb {
        return Err(crate::Error::Invalid("the file is a mosaic, not three channels a pixel".into()));
    }
    let crop = frame.crop;
    let (w, h) = (crop.w, crop.h);
    check_crop(frame, crop)?;
    check_levels(frame)?;
    let levels = [frame.channel_levels(0), frame.channel_levels(1), frame.channel_levels(2)];

    let mut planes = [vec![0.0f64; w * h], vec![0.0f64; w * h], vec![0.0f64; w * h]];
    let mut sat_raw = vec![0u8; w * h];
    let [pr, pg, pb] = &mut planes;
    // Per row: saturated pixels, a non-finite sample, lowest and highest.
    let rows: Vec<(usize, bool, f64, f64)> = pr
        .par_chunks_mut(w)
        .zip(pg.par_chunks_mut(w))
        .zip(pb.par_chunks_mut(w))
        .zip(sat_raw.par_chunks_mut(w))
        .enumerate()
        .map(|(yy, (((rr, gg), bb), srow))| {
            let y = crop.y + yy;
            let (mut count, mut finite) = (0usize, true);
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for xx in 0..w {
                let raw = frame.rgb_at(crop.x + xx, y);
                let mut burnt = false;
                for (c, out) in [&mut rr[xx], &mut gg[xx], &mut bb[xx]].into_iter().enumerate() {
                    let (black, white) = levels[c];
                    let v = (raw[c] - black) / (white - black);
                    finite &= v.is_finite();
                    burnt |= raw[c] >= white * (1.0 - p.sat_margin);
                    lo = lo.min(v);
                    hi = hi.max(v);
                    *out = v;
                }
                if burnt {
                    srow[xx] = 1;
                    count += 1;
                }
            }
            (count, finite, lo, hi)
        })
        .collect();
    if !rows.iter().all(|r| r.1) {
        return Err(crate::Error::Invalid("a sensor sample is not a number".into()));
    }
    let sat_raw_count: usize = rows.iter().map(|r| r.0).sum();
    let min_norm = rows.iter().map(|r| r.2).fold(f64::INFINITY, f64::min);
    let max_norm = rows.iter().map(|r| r.3).fold(f64::NEG_INFINITY, f64::max);

    let (saturated, sat_dilated_count) = dilate_counted(&sat_raw, w, h, p.sat_dilate);
    drop(sat_raw);
    let [r, g, b] = planes;
    let mut rgb = [Plane::from_vec(w, h, r), Plane::from_vec(w, h, g), Plane::from_vec(w, h, b)];
    let (wb, wb_source) = match p.wb {
        WhiteBalance::None => ([1.0; 3], "none".to_string()),
        WhiteBalance::AsShot => match frame.wb_as_shot {
            Some(c) => (normalise_wb(c), "as-shot".to_string()),
            None => (gray_world_rgb(&rgb, &saturated), "gray-world (no as-shot)".to_string()),
        },
        WhiteBalance::GrayWorld => (gray_world_rgb(&rgb, &saturated), "gray-world".to_string()),
        WhiteBalance::Manual(c) => (normalise_wb(c), "manual".to_string()),
    };
    for (plane, k) in rgb.iter_mut().zip(wb) {
        if k != 1.0 {
            plane.data.par_iter_mut().for_each(|v| *v *= k);
        }
    }
    let ceiling = colour_ceiling(frame, wb, p.sat_margin);
    let above_ceiling = ceiling.map_or(0, |c| {
        let [r, g, b] = &rgb;
        r.data
            .par_iter()
            .zip(g.data.par_iter())
            .zip(b.data.par_iter())
            .filter(|((r, g), b)| **r > c || **g > c || **b > c)
            .count()
    });

    Ok(Channels {
        rgb,
        saturated,
        colour_ceiling: ceiling,
        noise: p.noise,
        wb,
        orientation: frame.orientation,
        camera: CameraInfo {
            make: frame.make.clone(),
            model: frame.model.clone(),
            clean_make: frame.clean_make.clone(),
            clean_model: frame.clean_model.clone(),
            bits: frame.bits,
            exposure: frame.exposure.clone(),
        },
        xyz_to_cam: frame.xyz_to_cam,
        report: IngestReport {
            crop,
            saturated_raw: sat_raw_count,
            saturated_dilated: sat_dilated_count,
            colour_ceiling: ceiling,
            above_ceiling,
            defects: 0,
            defects_repaired: false,
            defect_hot_rows: Vec::new(),
            min_norm,
            max_norm,
            wb,
            wb_source,
        },
    })
}

/// [`gray_world`] of three channels: `mean_G / mean_c` over the pixels
/// that are not saturated.
pub fn gray_world_rgb(rgb: &[Plane; 3], saturated: &[u8]) -> [f64; 3] {
    let w = rgb[0].width.max(1);
    // Per-row partial sums in parallel, combined in row order: the result
    // does not depend on how rayon splits the work.
    let rows: Vec<([f64; 3], usize)> = saturated
        .par_chunks(w)
        .enumerate()
        .map(|(y, srow)| {
            let lines = [rgb[0].row(y), rgb[1].row(y), rgb[2].row(y)];
            let (mut s, mut n) = ([0.0f64; 3], 0usize);
            for (x, _) in srow.iter().enumerate().filter(|(_, s)| **s == 0) {
                for c in 0..3 {
                    s[c] += lines[c][x];
                }
                n += 1;
            }
            (s, n)
        })
        .collect();
    let (mut sum, mut cnt) = ([0.0f64; 3], 0usize);
    for (s, n) in rows {
        for c in 0..3 {
            sum[c] += s[c];
        }
        cnt += n;
    }
    let mean = |c: usize| if cnt > 0 { sum[c] / cnt as f64 } else { 0.0 };
    let (r, g, b) = (mean(0), mean(1), mean(2));
    if r <= 0.0 || g <= 0.0 || b <= 0.0 {
        return [1.0; 3];
    }
    [g / r, 1.0, g / b]
}

/// Chebyshev dilation of a 0/1 mask by `r` pixels (separable max filter).
/// `w` and `h` must be positive and `mask` must hold `w · h` entries.
#[cfg(test)]
fn dilate(mask: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    dilate_counted(mask, w, h, r).0
}

/// [`dilate`] and the number of set pixels afterwards, counted in the same
/// pass.
fn dilate_counted(mask: &[u8], w: usize, h: usize, r: usize) -> (Vec<u8>, usize) {
    if r == 0 {
        return (mask.to_vec(), mask.iter().filter(|&&s| s != 0).count());
    }
    let mut tmp = vec![0u8; w * h];
    tmp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let src = &mask[y * w..(y + 1) * w];
        for (x, o) in row.iter_mut().enumerate() {
            let lo = x.saturating_sub(r);
            let hi = (x + r).min(w - 1);
            *o = u8::from(src[lo..=hi].iter().any(|&v| v != 0));
        }
    });
    let mut out = vec![0u8; w * h];
    let count = out
        .par_chunks_mut(w)
        .enumerate()
        .map(|(y, row)| {
            let lo = y.saturating_sub(r);
            let hi = (y + r).min(h - 1);
            let mut count = 0usize;
            for (x, o) in row.iter_mut().enumerate() {
                let set = (lo..=hi).any(|yy| tmp[yy * w + x] != 0);
                *o = u8::from(set);
                count += usize::from(set);
            }
            count
        })
        .sum();
    (out, count)
}

fn median_of(v: &mut [f64]) -> f64 {
    // Ingest refuses a NaN before repair. A later caller still must not abort.
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// Same-phase neighbour median test: a sample far outside the range of its
/// eight same-colour neighbours is a defect. Every defect is counted; with
/// `p.repair_defects` it is also replaced by the neighbour median,
/// otherwise the plane comes back as it went in. The medians are formed
/// from the measured neighbours in either case. Returns the plane, the
/// defect count and the hot rows.
fn scan_defects(
    mut data: Vec<f64>,
    saturated: &[u8],
    w: usize,
    h: usize,
    step: usize,
    p: &IngestParams,
) -> (Vec<f64>, usize, Vec<usize>) {
    // Pass 1, read-only and parallel: the defects of every row as
    // `(x, median)`. Defects are rare, so the lists are short.
    let found: Vec<Vec<(usize, f64)>> = (0..h)
        .into_par_iter()
        .map(|y| {
            let mut row_defects = Vec::new();
            let mut buf = [0.0f64; 8];
            for x in 0..w {
                let v = data[y * w + x];
                if saturated[y * w + x] != 0 {
                    continue;
                }
                let mut n = 0usize;
                for dy in [-(step as isize), 0, step as isize] {
                    for dx in [-(step as isize), 0, step as isize] {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                            continue;
                        }
                        let ni = ny as usize * w + nx as usize;
                        if saturated[ni] != 0 {
                            continue;
                        }
                        buf[n] = data[ni];
                        n += 1;
                    }
                }
                if n < 3 {
                    continue;
                }
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for &b in &buf[..n] {
                    lo = lo.min(b);
                    hi = hi.max(b);
                }
                // Outside the neighbour range by more than k sigma: an edge pixel
                // lies inside the range, an isolated outlier does not.
                // The neighbour spread (hi - lo) is a model-free noise scale, so the
                // rule stays valid when the file's ISO exceeds the noise defaults.
                let excursion = (v - hi).max(lo - v);
                if excursion <= 0.0 {
                    // Inside the range: can never exceed a non-negative threshold,
                    // and the median (a sort per pixel) is not needed.
                    continue;
                }
                let med = median_of(&mut buf[..n]);
                if excursion > (p.defect_sigma * p.noise.sigma(med)).max(hi - lo) {
                    row_defects.push((x, med));
                }
            }
            row_defects
        })
        .collect();

    // Pass 2, only when asked: write the medians.
    if p.repair_defects {
        for (y, row) in found.iter().enumerate() {
            for &(x, med) in row {
                data[y * w + x] = med;
            }
        }
    }

    let row_counts: Vec<usize> = found.iter().map(Vec::len).collect();
    let total: usize = row_counts.iter().sum();
    let mean = total as f64 / h.max(1) as f64;
    let hot: Vec<usize> = if total > 0 {
        row_counts
            .iter()
            .enumerate()
            .filter(|(_, &c)| c as f64 > 50.0 * mean && c > 8)
            .map(|(y, _)| y)
            .collect()
    } else {
        Vec::new()
    };
    (data, total, hot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: usize, h: usize, kind: SensorKind, white: f64, crop: Rect, raw: Vec<u16>) -> RawFrame {
        RawFrame {
            make: String::new(),
            model: String::new(),
            clean_make: String::new(),
            clean_model: String::new(),
            width: w,
            height: h,
            bits: 12,
            kind,
            black_tile: [0.0; 4],
            white_rgb: [white; 3],
            crop,
            orientation: 1,
            xyz_to_cam: None,
            illuminant: None,
            wb_as_shot: None,
            exposure: Default::default(),
            data: crate::decode::RawData::Integer(raw),
        }
    }

    /// A grey card of R 2000, G 4000, B 1000 reads the balance 2 / 1 / 4;
    /// clipped photosites are left out of the means and counted; a centre
    /// near the edge pulls the window inside the crop.
    #[test]
    fn card_balance_reads_the_card() {
        let (w, h) = (64usize, 48usize);
        let phase = BayerPhase::RGGB;
        let mut raw = vec![0u16; w * h];
        for y in 0..h {
            for x in 0..w {
                raw[y * w + x] = match phase.color_at(x, y) {
                    Color::R => 2000,
                    Color::G => 4000,
                    Color::B => 1000,
                };
            }
        }
        // One burnt-out green site inside the window.
        raw[20 * w + 21] = 4095;
        let f = frame(w, h, SensorKind::Bayer(phase), 4095.0, Rect { x: 0, y: 0, w, h }, raw);
        let p = IngestParams::default();
        let r = card_balance(&f, &p, (24, 24), 8).unwrap();
        assert_eq!(r.window, Rect { x: 16, y: 16, w: 16, h: 16 });
        assert_eq!((r.total, r.clipped, r.counted), (256, 1, 255));
        assert!((r.wb[0] - 2.0).abs() < 1e-9 && r.wb[1] == 1.0 && (r.wb[2] - 4.0).abs() < 1e-9, "{:?}", r.wb);
        assert!((r.mean[1] - 4000.0 / 4095.0).abs() < 1e-9);

        let edge = card_balance(&f, &p, (1, 1), 8).unwrap();
        assert_eq!(edge.window, Rect { x: 0, y: 0, w: 16, h: 16 });

        let mono = frame(w, h, SensorKind::Mono, 4095.0, Rect { x: 0, y: 0, w, h }, vec![100; w * h]);
        assert!(card_balance(&mono, &p, (24, 24), 8).is_err());
    }

    /// What a card cannot be: a window whose photosites of one colour are
    /// all burnt out, a card at black, a crop outside the frame, a white
    /// level at black. Each is an error, none a panic or an infinite
    /// multiplier.
    #[test]
    fn card_balance_refuses_what_it_cannot_read() {
        let (w, h) = (32usize, 32usize);
        let phase = BayerPhase::RGGB;
        let full = Rect { x: 0, y: 0, w, h };
        let p = IngestParams::default();
        let refused = |white: f64, crop: Rect, raw: Vec<u16>, says: &str| {
            let f = frame(w, h, SensorKind::Bayer(phase), white, crop, raw);
            let err = card_balance(&f, &p, (16, 16), 8).expect_err(says);
            assert!(err.to_string().contains(says), "{err}");
        };
        // Every red photosite at white: no unsaturated red in any window.
        let raw: Vec<u16> =
            (0..w * h).map(|i| if phase.color_at(i % w, i / w) == Color::R { 4095 } else { 1000 }).collect();
        refused(4095.0, full, raw, "no unsaturated photosite");
        // A card at the black level has no ratio.
        refused(4095.0, full, vec![0; w * h], "black");
        // A crop past the frame's edge is refused before any sample is read.
        refused(4095.0, Rect { x: 0, y: 0, w: w + 2, h }, vec![1000; w * h], "does not fit");
        // White at black: the normalisation would be infinite.
        refused(0.0, full, vec![1000; w * h], "not above black");
    }

    /// White at or below black, a crop outside the frame, or a non-finite
    /// sample are errors, not panics or an infinite negative.
    #[test]
    fn a_bad_frame_is_an_error() {
        let (w, h) = (4usize, 4usize);
        let full = Rect { x: 0, y: 0, w, h };
        let err = ingest(&frame(w, h, SensorKind::Mono, 0.0, full, vec![0; w * h]), &IngestParams::default())
            .unwrap_err();
        assert!(err.to_string().contains("white level"), "{err}");
        let outside = Rect { x: 2, y: 0, w: 4, h };
        let err =
            ingest(&frame(w, h, SensorKind::Mono, 1000.0, outside, vec![0; w * h]), &IngestParams::default())
                .unwrap_err();
        assert!(err.to_string().contains("does not fit"), "{err}");
        let short = frame(w, h, SensorKind::Mono, 1000.0, full, vec![0; w * h - 1]);
        assert!(ingest(&short, &IngestParams::default()).is_err());
        // A one-pixel Bayer crop at an odd origin shifts to an empty crop.
        let sliver = Rect { x: 1, y: 0, w: 1, h };
        let err = ingest(
            &frame(w, h, SensorKind::Bayer(BayerPhase::RGGB), 1000.0, sliver, vec![0; w * h]),
            &IngestParams::default(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("does not fit"), "{err}");
        let mut f = frame(w, h, SensorKind::Mono, 1000.0, full, Vec::new());
        let mut data = vec![0.0f32; w * h];
        data[5] = f32::NAN;
        f.data = crate::decode::RawData::Float(data);
        let err = ingest(&f, &IngestParams::default()).unwrap_err();
        assert!(err.to_string().contains("not a number"), "{err}");
    }

    /// The colour ceiling is the lowest balanced level at which a channel
    /// counts as burnt out, and the report counts what reads above it,
    /// burnt out or not.
    #[test]
    fn colour_ceiling_is_the_first_channel_to_burn_out() {
        let (w, h) = (64usize, 64usize);
        let full = Rect { x: 0, y: 0, w, h };
        let phase = BayerPhase::RGGB;
        let patch = |x: usize, y: usize| (20..28).contains(&x) && (20..28).contains(&y);
        // The whole patch at white (every colour), the field at a fifth.
        let raw: Vec<u16> = (0..w * h).map(|i| if patch(i % w, i / w) { 1000 } else { 200 }).collect();
        let p = IngestParams { wb: WhiteBalance::Manual([2.0, 1.0, 1.5]), ..IngestParams::default() };
        let m = ingest(&frame(w, h, SensorKind::Bayer(phase), 1000.0, full, raw.clone()), &p).unwrap();
        // Green has the lowest clip: black 0, white 1000, margin 0.02.
        let ceiling = m.colour_ceiling.expect("a Bayer mosaic has a ceiling");
        assert!((ceiling - 0.98).abs() < 1e-12, "{ceiling}");
        assert_eq!(m.report.colour_ceiling, Some(ceiling));
        assert_eq!(m.report.above_ceiling, 64, "the 8×8 patch and nothing of the field");
        // A red that is measured, not burnt out, and balanced above the
        // ceiling: counted too, since the count is of the reading.
        let bright: Vec<u16> =
            (0..w * h).map(|i| if phase.color_at(i % w, i / w) == Color::R { 600 } else { 200 }).collect();
        let m = ingest(&frame(w, h, SensorKind::Bayer(phase), 1000.0, full, bright), &p).unwrap();
        assert_eq!(m.report.saturated_raw, 0);
        assert_eq!(m.report.above_ceiling, w * h / 4);
        // A balance that puts blue under green: blue burns out first.
        let p = IngestParams { wb: WhiteBalance::Manual([2.0, 1.0, 0.5]), ..IngestParams::default() };
        let m = ingest(&frame(w, h, SensorKind::Bayer(phase), 1000.0, full, raw.clone()), &p).unwrap();
        assert!((m.colour_ceiling.unwrap() - 0.49).abs() < 1e-12);
        // A black level moves it: (980 − 100) / (1000 − 100).
        let mut f = frame(w, h, SensorKind::Bayer(phase), 1000.0, full, raw.clone());
        f.black_tile = [100.0; 4];
        let m = ingest(&f, &IngestParams { wb: WhiteBalance::None, ..IngestParams::default() }).unwrap();
        assert!((m.colour_ceiling.unwrap() - 880.0 / 900.0).abs() < 1e-12);
        // A monochrome sensor has no colour and no ceiling.
        let m = ingest(&frame(w, h, SensorKind::Mono, 1000.0, full, raw), &IngestParams::default()).unwrap();
        assert_eq!(m.colour_ceiling, None);
        assert_eq!(m.report.above_ceiling, 0);
    }

    /// A three-channel frame of `w×h` from one `[R, G, B]` a pixel.
    fn rgb_frame(w: usize, h: usize, px: impl Fn(usize, usize) -> [u16; 3]) -> RawFrame {
        let raw = (0..w * h).flat_map(|i| px(i % w, i / w)).collect();
        frame(w, h, SensorKind::Rgb, 1000.0, Rect { x: 0, y: 0, w, h }, raw)
    }

    /// The three channels of a linear DNG come in as they are: each
    /// between its own black and white, balanced, a pixel saturated when
    /// one of its channels is. The crop is the file's, odd origin or not.
    #[test]
    fn ingest_rgb_reads_the_three_channels() {
        let (w, h) = (12usize, 10usize);
        let mut f = rgb_frame(w, h, |x, y| if (x, y) == (5, 4) { [300, 990, 250] } else { [300, 500, 250] });
        f.black_tile = [100.0, 0.0, 50.0, 0.0];
        f.white_rgb = [900.0, 1000.0, 450.0];
        f.crop = Rect { x: 1, y: 1, w: 10, h: 8 };
        f.orientation = 6;
        let p = IngestParams {
            wb: WhiteBalance::Manual([2.0, 1.0, 1.5]),
            sat_dilate: 1,
            ..IngestParams::default()
        };
        let c = ingest_rgb(&f, &p).unwrap();
        assert_eq!(c.report.crop, f.crop);
        assert_eq!((c.rgb[0].width, c.rgb[0].height), (10, 8));
        assert_eq!((c.wb, c.orientation), ([2.0, 1.0, 1.5], 6));
        // (300 − 100)/800 · 2, 500/1000, (250 − 50)/400 · 1.5.
        let at = |c: &Channels, x: usize, y: usize| [c.rgb[0].at(x, y), c.rgb[1].at(x, y), c.rgb[2].at(x, y)];
        assert_eq!(at(&c, 0, 0), [0.5, 0.5, 0.75]);
        assert_eq!(at(&c, 4, 3), [0.5, 0.99, 0.75], "the frame's (5, 4)");
        // One pixel with a channel at white, grown by one in each direction.
        assert_eq!((c.report.saturated_raw, c.report.saturated_dilated), (1, 9));
        assert_eq!(c.saturated.len(), 10 * 8);
        assert_eq!(c.saturated[3 * 10 + 4], 1);
        assert_eq!(c.saturated.iter().map(|&s| s as usize).sum::<usize>(), 9);
        // Green burns out first: 1 · 980/1000. One pixel reads above it.
        assert!((c.colour_ceiling.unwrap() - 0.98).abs() < 1e-12);
        assert_eq!(c.report.above_ceiling, 1);
        assert_eq!((c.report.min_norm, c.report.max_norm), (0.25, 0.99));
        assert_eq!((c.report.defects, c.report.defects_repaired), (0, false));

        // Gray world: mean green over mean red and blue, the saturated
        // pixels left out; it is the as-shot balance of a file without one.
        for wb in [WhiteBalance::GrayWorld, WhiteBalance::AsShot] {
            let c = ingest_rgb(&f, &IngestParams { wb, ..p }).unwrap();
            assert!((c.wb[0] - 2.0).abs() < 1e-12 && c.wb[1] == 1.0 && (c.wb[2] - 1.0).abs() < 1e-12);
            assert!(at(&c, 0, 0).iter().all(|v| (v - 0.5).abs() < 1e-12), "{:?}", at(&c, 0, 0));
        }
        f.wb_as_shot = Some([3.0, 1.5, 1.5]);
        let c = ingest_rgb(&f, &IngestParams { wb: WhiteBalance::AsShot, ..p }).unwrap();
        assert_eq!((c.wb, c.report.wb_source.as_str()), ([2.0, 1.0, 1.0], "as-shot"));
        let c = ingest_rgb(&f, &IngestParams { wb: WhiteBalance::None, ..p }).unwrap();
        assert_eq!(at(&c, 0, 0), [0.25, 0.5, 0.5]);
    }

    /// Each of the two readers takes its own kind of frame; a frame that
    /// is short of its three samples a pixel, a crop outside it, a white
    /// level at black or a sample that is no number are errors.
    #[test]
    fn ingest_rgb_refuses_what_it_cannot_read() {
        let (w, h) = (6usize, 4usize);
        let p = IngestParams::default();
        let good = rgb_frame(w, h, |_, _| [300, 500, 250]);
        assert!(ingest_rgb(&good, &p).is_ok());
        let err = ingest(&good, &p).unwrap_err();
        assert!(err.to_string().contains("no mosaic"), "{err}");
        let full = Rect { x: 0, y: 0, w, h };
        let bayer = frame(w, h, SensorKind::Bayer(BayerPhase::RGGB), 1000.0, full, vec![0; w * h]);
        assert!(ingest_rgb(&bayer, &p).unwrap_err().to_string().contains("mosaic"));
        // One sample a pixel under a three-channel kind.
        let short = frame(w, h, SensorKind::Rgb, 1000.0, full, vec![0; w * h]);
        assert!(ingest_rgb(&short, &p).unwrap_err().to_string().contains("does not fit"));
        let mut outside = good.clone();
        outside.crop = Rect { x: 2, y: 0, w, h };
        assert!(ingest_rgb(&outside, &p).unwrap_err().to_string().contains("does not fit"));
        let mut flat = good.clone();
        flat.white_rgb[2] = 0.0;
        assert!(ingest_rgb(&flat, &p).unwrap_err().to_string().contains("white level"));
        let mut nan = good.clone();
        let mut data = vec![0.5f32; 3 * w * h];
        data[7] = f32::NAN;
        nan.data = crate::decode::RawData::Float(data);
        assert!(ingest_rgb(&nan, &p).unwrap_err().to_string().contains("not a number"));
    }

    /// A grey card on a three-channel frame: every pixel of the window
    /// reads all three channels, and a pixel with a channel at white is
    /// left out whole.
    #[test]
    fn card_balance_reads_three_channels() {
        let (w, h) = (40usize, 40usize);
        let f = rgb_frame(w, h, |x, y| if (x, y) == (20, 21) { [250, 1000, 125] } else { [250, 500, 125] });
        let r = card_balance(&f, &IngestParams::default(), (20, 20), 8).unwrap();
        assert_eq!(r.window, Rect { x: 12, y: 12, w: 16, h: 16 });
        assert_eq!((r.total, r.clipped, r.counted), (256, 1, 3 * 255));
        assert!(
            (r.wb[0] - 2.0).abs() < 1e-12 && r.wb[1] == 1.0 && (r.wb[2] - 4.0).abs() < 1e-12,
            "{:?}",
            r.wb
        );
        assert!((r.mean[1] - 0.5).abs() < 1e-12);
    }

    #[test]
    fn dilate_grows_by_radius() {
        let (w, h) = (7, 7);
        let mut m = vec![0u8; w * h];
        m[3 * w + 3] = 1;
        let d = dilate(&m, w, h, 2);
        assert_eq!(d.iter().filter(|&&v| v == 1).count(), 25);
        assert_eq!(d[0], 0);
        assert_eq!(d[w + 1], 1);
    }

    #[test]
    fn even_crop_keeps_phase() {
        let c = even_crop(Rect { x: 7, y: 4, w: 100, h: 50 });
        assert_eq!((c.x, c.y, c.w, c.h), (8, 4, 99, 50));
    }

    /// A monochrome crop keeps an odd origin. Bayer still shifts it.
    #[test]
    fn mono_keeps_an_odd_crop_origin() {
        let (w, h) = (8usize, 8usize);
        let mut raw = vec![0u16; w * h];
        raw[w + 1] = 500;
        let frame = |kind| frame(w, h, kind, 1000.0, Rect { x: 1, y: 1, w: 5, h: 5 }, raw.clone());
        let p = IngestParams::default();
        let mono = ingest(&frame(SensorKind::Mono), &p).unwrap();
        assert_eq!((mono.plane.width, mono.plane.height), (5, 5));
        assert!((mono.plane.at(0, 0) - 0.5).abs() < 1e-12);
        let bayer = ingest(&frame(SensorKind::Bayer(BayerPhase::RGGB)), &p).unwrap();
        assert_eq!((bayer.plane.width, bayer.plane.height), (4, 4));
        assert!(bayer.plane.at(0, 0).abs() < 1e-12);
    }

    /// A hot pixel is counted whether or not it is repaired; the plane is
    /// touched only when the repair is asked for.
    #[test]
    fn hot_pixel_is_counted_and_repaired_only_on_request() {
        let (w, h) = (9, 9);
        let mut v = vec![0.2f64; w * h];
        v[4 * w + 4] = 0.9;
        let sat = vec![0u8; w * h];
        let p = IngestParams::default();
        assert!(!p.repair_defects);
        let (out, n, _) = scan_defects(v.clone(), &sat, w, h, 2, &p);
        assert_eq!(n, 1);
        assert_eq!(out, v, "without repair the plane is returned as measured");
        let p = IngestParams { repair_defects: true, ..p };
        let (out, n, _) = scan_defects(v, &sat, w, h, 2, &p);
        assert_eq!(n, 1);
        assert!((out[4 * w + 4] - 0.2).abs() < 1e-12);
    }

    /// The report says what happened to the defects it counted.
    #[test]
    fn the_report_records_whether_defects_were_repaired() {
        let (w, h) = (8usize, 8usize);
        let mut raw = vec![200u16; w * h];
        raw[4 * w + 4] = 900;
        let full = Rect { x: 0, y: 0, w, h };
        let f = frame(w, h, SensorKind::Mono, 1000.0, full, raw);
        let left = ingest(&f, &IngestParams::default()).unwrap();
        assert_eq!(left.report.defects, 1);
        assert!(!left.report.defects_repaired);
        assert!((left.plane.at(4, 4) - 0.9).abs() < 1e-12);
        let fixed = ingest(&f, &IngestParams { repair_defects: true, ..IngestParams::default() }).unwrap();
        assert_eq!(fixed.report.defects, 1);
        assert!(fixed.report.defects_repaired);
        assert!((fixed.plane.at(4, 4) - 0.2).abs() < 1e-12);
    }
}
