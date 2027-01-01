//! Luminance / chrominance separation of a Bayer mosaic.
//!
//! A file that already has its three channels (a linear DNG) is not
//! separated: [`from_channels`] writes them as the same luminance and
//! chrominances, so that everything after this module reads one kind of
//! picture.

use crate::cfa::BayerPhase;
use crate::filter::{
    convolve_cols_signed, convolve_cols_signed_into, convolve_rows_mod, convolve_rows_mod_into, LowpassSpec,
};
use crate::ingest::Mosaic;
use crate::plane::{Plane, Pool};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// How the ambiguous band around each carrier is divided between luminance
/// and colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskMode {
    /// Fixed separation, g1 = g2 = 1 (Phase 2 estimator).
    Off,
    /// Block-spectrum mask with Dubois weighting of the two C2 copies.
    Adaptive,
    /// Pixel-adaptive weighting of the two C2 copies and of two
    /// direction-dependent C1 bands, elongated pass bands (`dubois.rs`).
    /// Default.
    Dubois,
}

/// Parameters of the separation. `cutoff`, `transition` and `attenuation_db`
/// describe the Kaiser low-pass of the `Off` and `Adaptive` modes; the
/// `Dubois` mode has its own bands in `dubois` and does not read them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeparateParams {
    /// Chroma cutoff, cycles per pixel (`Off`, `Adaptive`).
    pub cutoff: f64,
    /// Transition width of that low-pass, cycles per pixel.
    pub transition: f64,
    /// Stop-band attenuation of that low-pass, dB.
    pub attenuation_db: f64,
    pub mask: MaskMode,
    /// Rounds of the cross-term refinement in the `Adaptive` mode.
    pub rounds_max: usize,
    /// Parameters of the `Dubois` mode (ignored otherwise).
    #[serde(default)]
    pub dubois: crate::dubois::DuboisParams,
    /// Take chroma that sits at this mosaic's noise floor out of `C1`
    /// and `C2`. The luminance stays. Off by default.
    #[serde(default)]
    pub chroma_noise: bool,
}

impl Default for SeparateParams {
    fn default() -> Self {
        // rounds_max = 1: the cross-term refinement changed no bench figure
        // beyond the fourth digit while doubling the run time.
        Self {
            cutoff: 0.15,
            transition: 0.05,
            attenuation_db: 60.0,
            mask: MaskMode::Dubois,
            rounds_max: 1,
            dubois: Default::default(),
            chroma_noise: false,
        }
    }
}

impl SeparateParams {
    /// The Kaiser low-pass of the `Off` and `Adaptive` modes.
    pub fn lowpass_spec(&self) -> LowpassSpec {
        LowpassSpec { cutoff: self.cutoff, transition: self.transition, attenuation_db: self.attenuation_db }
    }
}

/// Result of the separation: everything the mixer and the writers need.
#[derive(Clone, Debug)]
pub struct Separation {
    /// Estimated luminance `L̂` (full resolution).
    pub lum: Plane,
    /// Low-pass chrominance `Ĉ1'` of the mosaic held to its colour ceiling
    /// ([`Mosaic::colour_ceiling`]), mask gain already folded in.
    pub c1: Plane,
    /// Combined low-pass chrominance `Ĉ2'` of the mosaic held to its
    /// colour ceiling, mask gain already folded in.
    pub c2: Plane,
    /// Where output sharpening is allowed, per pixel in [0,1]. `Adaptive`:
    /// `max(M_1, M_2a, M_2b)` of the block mask. `Off` and `Dubois`:
    /// `FIXED_MASK_VALUE` everywhere.
    pub mask_max: Plane,
    /// Refinement rounds that ran.
    pub rounds: usize,
    /// Bayer phase of the mosaic the separation was made from. Of a
    /// picture that had no mosaic ([`from_channels`]) it is `RGGB` and
    /// says nothing; no stage after the separation reads it.
    pub phase: BayerPhase,
}

/// The separation of a picture that already has its three balanced
/// channels: `L = (R + 2G + B)/4`, `C1 = (2G − R − B)/4`,
/// `C2 = (R − B)/4`, the model a mosaic is taken apart by, read forwards.
/// Nothing is estimated and nothing filtered: a mix with weights
/// `(1, 0, 0)` gives `R` back, to the rounding of the sum.
///
/// The rule of [`separate`] above the colour ceiling holds here too: the
/// luminance is that of the channels as they are, the chrominances are
/// those of the channels held to `ceiling`, so a burnt-out neutral has no
/// colour. Without a ceiling the channels are taken as they are.
///
/// `mask_max` is one sample, [`FIXED_MASK_VALUE`]: there is no carrier
/// whose band could be weighed, and sharpening is allowed as far as it is
/// around a fixed separation. `rounds` is 0.
pub fn from_channels(rgb: [Plane; 3], ceiling: Option<f64>) -> Separation {
    let [mut r, mut g, mut b] = rgb;
    let w = r.width.max(1);
    let top = ceiling.unwrap_or(f64::INFINITY);
    r.data.par_chunks_mut(w).zip(g.data.par_chunks_mut(w)).zip(b.data.par_chunks_mut(w)).for_each(
        |((rr, gg), bb)| {
            for ((r, g), b) in rr.iter_mut().zip(gg.iter_mut()).zip(bb.iter_mut()) {
                let lum = 0.25 * (*r + 2.0 * *g + *b);
                let (hr, hg, hb) = (r.min(top), g.min(top), b.min(top));
                (*r, *g, *b) = (lum, 0.25 * (2.0 * hg - hr - hb), 0.25 * (hr - hb));
            }
        },
    );
    Separation {
        lum: r,
        c1: g,
        c2: b,
        mask_max: Plane::from_vec(1, 1, vec![FIXED_MASK_VALUE]),
        rounds: 0,
        phase: BayerPhase::RGGB,
    }
}

/// The Nyquist carrier `(−1)^x`: +1 on even, −1 on odd indices.
#[inline]
pub fn sign_x(x: usize) -> f64 {
    if x & 1 == 0 {
        1.0
    } else {
        -1.0
    }
}

/// Fixed-filter estimate of the three chrominance planes from a mosaic `m`:
/// `Ĉ1 = LP(ε·sx·sy·m)`, `Ĉ2a = LP(a·sx·m)`, `Ĉ2b = LP(b·sy·m)`.
///
/// The carriers are ±1 per pixel, so the row pass over `sx·m` serves both Ĉ1
/// and Ĉ2a (the remaining `ε·sy` / `a` factors are constant per row and move
/// into the column pass), and the row pass over `m` serves Ĉ2b. Two row passes
/// and three column passes instead of three modulations and six passes; the
/// per-output tap order is unchanged, so the result is bit-identical.
pub fn chroma_estimates(m: &Plane, phase: BayerPhase, k: &[f64]) -> (Plane, Plane, Plane) {
    let c = phase.carriers();
    let mut r = convolve_rows_mod(m, k, |x, _| sign_x(x));
    let c1 = convolve_cols_signed(&r, k, |y| c.eps * sign_x(y));
    let c2a = convolve_cols_signed(&r, k, |_| c.a);
    convolve_rows_mod_into(m, k, |_, _| 1.0, &mut r);
    let c2b = convolve_cols_signed(&r, k, |y| c.b * sign_x(y));
    (c1, c2a, c2b)
}

/// `L̂ = m − ε·sx·sy·Ĉ1 − (a·sx + b·sy)·Ĉ2` (any gains are already inside Ĉ).
pub fn luminance(m: &Plane, phase: BayerPhase, c1: &Plane, c2: &Plane) -> Plane {
    let c = phase.carriers();
    let w = m.width;
    let mut out = Plane::zeros(w, m.height);
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let sy = sign_x(y);
        let (mr, c1r, c2r) = (m.row(y), c1.row(y), c2.row(y));
        for x in 0..w {
            let sx = sign_x(x);
            row[x] = mr[x] - c.eps * sx * sy * c1r[x] - (c.a * sx + c.b * sy) * c2r[x];
        }
    });
    out
}

/// `a ← (a + b) / 2` in place.
pub fn average_in_place(a: &mut Plane, b: &Plane) {
    a.data.par_iter_mut().zip(&b.data).for_each(|(x, &y)| *x = 0.5 * (*x + y));
}

/// Mask value the fixed estimator reports everywhere: the carriers are
/// suppressed by the 60 dB low-pass in every block, so output sharpening is
/// allowed everywhere except at saturation (the sidecar's 255). The value is
/// exactly the sharpening gate's threshold, so the gate reads it as "allowed".
pub const FIXED_MASK_VALUE: f64 = crate::usm::MASK_THRESHOLD;

fn fixed(m: &Plane, phase: BayerPhase, c1: Plane, mut c2a: Plane, c2b: Plane) -> Separation {
    average_in_place(&mut c2a, &c2b);
    drop(c2b);
    let lum = luminance(m, phase, &c1, &c2a);
    let mask_max = Plane::from_vec(m.width, m.height, vec![FIXED_MASK_VALUE; m.width * m.height]);
    Separation { lum, c1, c2: c2a, mask_max, rounds: 1, phase }
}

/// Separate a Bayer mosaic in the mode `p.mask` names. Every output pixel
/// is a fixed-weight sum of measured values; nothing is computed from a
/// model of the picture. A monochrome mosaic is an error.
///
/// The luminance is estimated from the mosaic as it is, with its full
/// chrominance subtracted. The chrominance handed on to the mixes is the
/// estimate of the mosaic held to its colour ceiling
/// ([`Mosaic::colour_ceiling`]): what a photosite reads above the level at
/// which the first channel burns out counts as light and not as colour.
/// A burnt-out neutral is then neutral, a channel that is still measured
/// beside burnt-out ones keeps its distance to them, and the false colour
/// of one clip against another never enters the estimate. `L̂` and the
/// native mix are untouched, and every mix has `L̂` as its luminance.
pub fn separate(mosaic: &Mosaic, p: &SeparateParams) -> crate::Result<Separation> {
    let phase = mosaic.phase.ok_or_else(|| crate::Error::Invalid("separate needs a Bayer mosaic".into()))?;
    // Adaptive reads its neighbours in blocks, past any fixed margin, so
    // it is estimated on the whole mosaic. Dubois and Off are finite
    // filters and give the same chrominance from a window.
    let mut sep = match p.mask {
        MaskMode::Dubois | MaskMode::Off => separate_in_tiles(mosaic, phase, p),
        MaskMode::Adaptive => separate_linear(mosaic, phase, p),
    };
    if let Some(ceiling) = mosaic.colour_ceiling {
        let t = std::time::Instant::now();
        let tiles = chroma_below(mosaic, ceiling, phase, p, &mut sep);
        if tiles > 0 {
            tracing::debug!(
                "chrominance below the ceiling: {tiles} windows in {} ms",
                t.elapsed().as_millis()
            );
        }
    }
    if p.chroma_noise {
        let t = std::time::Instant::now();
        let (s1, s2) = gate_chroma_noise(mosaic, &mut sep);
        tracing::debug!("chroma noise gate: sigma C1 {s1:.5} C2 {s2:.5} in {} ms", t.elapsed().as_millis());
    }
    Ok(sep)
}

/// The measured chroma floor of this frame, the balanced level of the
/// quiet blocks that set it, and where those blocks sit. The camera
/// model supplies the shape of the floor against that level; the blocks
/// supply the height. The same blocks set the floor of each chroma scale.
struct ChromaFloor {
    s1: f64,
    s2: f64,
    quiet_rgb: [f64; 3],
    quiet: Vec<(usize, usize)>,
    side: usize,
}

/// Chroma fluctuation at the noise floor of this mosaic is taken out of
/// `C1` and `C2`, scale by scale. The local colour stays. Fine scales
/// take the colour grain, coarse scales the blotches. A luminance edge
/// holds the chrominance; a colour edge holds itself by its own power.
/// `L̂` is not rewritten: the native mix stays the separation's
/// luminance, and the plate loses the colour blotches.
fn gate_chroma_noise(mosaic: &Mosaic, sep: &mut Separation) -> (f64, f64) {
    let floor = chroma_floor(mosaic, sep);
    if floor.s1 > 0.0 || floor.s2 > 0.0 {
        atrous_chroma(mosaic, sep, &floor);
    }
    (floor.s1, floor.s2)
}

/// Noise floor of `C1` and `C2`: the median of the robust scatter inside
/// each of the quietest luminance blocks. A flat red block and a flat
/// blue block each contribute their own noise, not the difference of
/// their colours. Where the frame has no quiet block, the camera noise
/// model of the mosaic, after the white balance.
fn chroma_floor(mosaic: &Mosaic, sep: &Separation) -> ChromaFloor {
    let w = sep.lum.width;
    let h = sep.lum.height;
    let side = 16usize;
    let cols = w / side;
    let rows = h / side;
    let mut blocks: Vec<(f64, usize, usize)> = (0..rows)
        .into_par_iter()
        .flat_map(|by| {
            let y = by * side;
            let mut row = Vec::with_capacity(cols);
            for bx in 0..cols {
                let x = bx * side;
                let mut sum = 0.0;
                let mut sq = 0.0;
                let mut sat = false;
                for yy in 0..side {
                    for xx in 0..side {
                        let i = (y + yy) * w + x + xx;
                        if mosaic.saturated.get(i).copied().unwrap_or(0) != 0 {
                            sat = true;
                        }
                        let v = sep.lum.data[i];
                        sum += v;
                        sq += v * v;
                    }
                }
                if !sat {
                    let n = (side * side) as f64;
                    row.push(((sq / n - (sum / n).powi(2)).max(0.0), x, y));
                }
            }
            row
        })
        .collect();
    if blocks.len() >= 8 {
        blocks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let keep = (blocks.len() / 20).max(8).min(blocks.len());
        let mut s1 = Vec::with_capacity(keep);
        let mut s2 = Vec::with_capacity(keep);
        let mut red = Vec::with_capacity(keep);
        let mut green = Vec::with_capacity(keep);
        let mut blue = Vec::with_capacity(keep);
        let n = (side * side) as f64;
        for &(_, x, y) in &blocks[..keep] {
            let mut c1 = Vec::with_capacity(side * side);
            let mut c2 = Vec::with_capacity(side * side);
            let mut sum_l = 0.0;
            let mut sum_1 = 0.0;
            let mut sum_2 = 0.0;
            for yy in 0..side {
                for xx in 0..side {
                    let l = sep.lum.at(x + xx, y + yy);
                    let a = sep.c1.at(x + xx, y + yy);
                    let b = sep.c2.at(x + xx, y + yy);
                    c1.push(a);
                    c2.push(b);
                    sum_l += l;
                    sum_1 += a;
                    sum_2 += b;
                }
            }
            s1.push(robust_sigma(&mut c1));
            s2.push(robust_sigma(&mut c2));
            let rgb = rgb_from_sep(sum_l / n, sum_1 / n, sum_2 / n);
            red.push(rgb[0]);
            green.push(rgb[1]);
            blue.push(rgb[2]);
        }
        let quiet = blocks[..keep].iter().map(|&(_, x, y)| (x, y)).collect();
        return ChromaFloor {
            s1: median(&mut s1),
            s2: median(&mut s2),
            quiet_rgb: [median(&mut red), median(&mut green), median(&mut blue)],
            quiet,
            side,
        };
    }
    let (s1, s2) = model_chroma_sigma(mosaic);
    ChromaFloor { s1, s2, quiet_rgb: frame_rgb(mosaic), quiet: Vec::new(), side }
}

fn robust_sigma(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = median(v);
    let mut dev: Vec<f64> = v.iter().map(|x| (x - mid).abs()).collect();
    1.4826 * median(&mut dev)
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Balanced R, G, B of the separation: the inverse of the native mix.
fn rgb_from_sep(l: f64, c1: f64, c2: f64) -> [f64; 3] {
    [(l - c1 + 2.0 * c2).max(0.0), (l + c1).max(0.0), (l - c1 - 2.0 * c2).max(0.0)]
}

fn frame_rgb(mosaic: &Mosaic) -> [f64; 3] {
    let mut sum = [0.0; 3];
    let mut n = [0.0; 3];
    let Some(phase) = mosaic.phase else {
        return [0.0; 3];
    };
    for y in 0..mosaic.plane.height {
        for x in 0..mosaic.plane.width {
            let c = phase.color_at(x, y) as usize;
            sum[c] += mosaic.plane.at(x, y);
            n[c] += 1.0;
        }
    }
    [
        if n[0] > 0.0 { (sum[0] / n[0]).max(0.0) } else { 0.0 },
        if n[1] > 0.0 { (sum[1] / n[1]).max(0.0) } else { 0.0 },
        if n[2] > 0.0 { (sum[2] / n[2]).max(0.0) } else { 0.0 },
    ]
}

fn model_chroma_sigma(mosaic: &Mosaic) -> (f64, f64) {
    model_chroma_sigma_at(mosaic, frame_rgb(mosaic))
}

fn model_chroma_sigma_at(mosaic: &Mosaic, rgb: [f64; 3]) -> (f64, f64) {
    let vr = mosaic.balanced_variance(crate::cfa::Color::R, rgb[0]);
    let vg = mosaic.balanced_variance(crate::cfa::Color::G, rgb[1]);
    let vb = mosaic.balanced_variance(crate::cfa::Color::B, rgb[2]);
    // C1 = (2G − R − B)/4, C2 = (R − B)/4, then the chroma low-pass
    // keeps about a tenth of the photosite variance.
    let gain = 0.1;
    (((4.0 * vg + vr + vb) / 16.0 * gain).sqrt(), ((vr + vb) / 16.0 * gain).sqrt())
}

/// Scales of the à-trous chroma split. Step 1, 2, 4, 8, 16: colour grain
/// through blotches of a few dozen pixels. `L̂` is not split.
const CHROMA_SCALES: usize = 5;
/// Wavelet threshold above the measured floor, per scale. The finest
/// scale keeps a little colour grain; the coarse scales take the
/// blotches. A colour edge still sits far above the floor.
const CHROMA_K: [f64; CHROMA_SCALES] = [2.4, 2.6, 3.0, 3.4, 3.8];
/// The coarsest remainder, same strength as the last detail scale.
const CHROMA_K_COARSE: f64 = 3.8;

fn clamp_coord(v: isize, n: usize) -> usize {
    v.clamp(0, n as isize - 1) as usize
}

/// Summed-area table of a plane. A box mean then costs four lookups,
/// independent of the window radius.
struct Integral {
    stride: usize,
    data: Vec<f64>,
}

impl Integral {
    fn of(src: &[f64], w: usize, h: usize) -> Self {
        let stride = w + 1;
        let mut data = vec![0.0; stride * (h + 1)];
        data[stride..].par_chunks_mut(stride).enumerate().for_each(|(y, row)| {
            let mut sum = 0.0;
            for x in 0..w {
                sum += src[y * w + x];
                row[x + 1] = sum;
            }
        });
        for y in 1..=h {
            for x in 1..=w {
                data[y * stride + x] += data[(y - 1) * stride + x];
            }
        }
        Self { stride, data }
    }

    fn of_pair_sq(a: &[f64], b: &[f64], w: usize, h: usize) -> Self {
        let mut sq = vec![0.0; w * h];
        sq.par_iter_mut().enumerate().for_each(|(i, v)| {
            *v = a[i] * a[i] + b[i] * b[i];
        });
        Self::of(&sq, w, h)
    }

    fn of_sq(src: &[f64], w: usize, h: usize) -> Self {
        let mut sq = vec![0.0; w * h];
        sq.par_iter_mut().enumerate().for_each(|(i, v)| {
            *v = src[i] * src[i];
        });
        Self::of(&sq, w, h)
    }

    /// Sum and sample count of the box of radius `r` around `(x, y)`,
    /// clipped to the plane. Matches a window that skips samples outside.
    fn box_sum(&self, x: usize, y: usize, r: usize, w: usize, h: usize) -> (f64, f64) {
        let x0 = x.saturating_sub(r);
        let y0 = y.saturating_sub(r);
        let x1 = (x + r + 1).min(w);
        let y1 = (y + r + 1).min(h);
        let s = self.stride;
        let sum =
            self.data[y1 * s + x1] - self.data[y0 * s + x1] - self.data[y1 * s + x0] + self.data[y0 * s + x0];
        let n = ((x1 - x0) * (y1 - y0)) as f64;
        (sum, n)
    }
}

/// One à-trous smoothing of a plane. The B3 spline `[1 4 6 4 1]/16` with
/// holes of `2^scale − 1` between the taps. Separable, edges clamped.
fn atrous_smooth(src: &[f64], w: usize, h: usize, scale: usize) -> Vec<f64> {
    let mut tmp = vec![0.0; w * h];
    let mut out = vec![0.0; w * h];
    atrous_smooth_into(src, &mut tmp, &mut out, w, h, scale);
    out
}

fn atrous_smooth_into(src: &[f64], tmp: &mut [f64], out: &mut [f64], w: usize, h: usize, scale: usize) {
    let step = 1usize << scale;
    let margin = 2 * step;
    tmp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let src_row = &src[y * w..y * w + w];
        let interior_end = w.saturating_sub(margin);
        for (x, slot) in row.iter_mut().enumerate().take(w.min(margin)) {
            *slot = atrous_tap_clamped(src_row, x, step, w);
        }
        if interior_end > margin {
            for x in margin..interior_end {
                row[x] = (src_row[x - 2 * step]
                    + 4.0 * src_row[x - step]
                    + 6.0 * src_row[x]
                    + 4.0 * src_row[x + step]
                    + src_row[x + 2 * step])
                    / 16.0;
            }
        }
        for (x, slot) in row.iter_mut().enumerate().skip(interior_end.max(margin)) {
            *slot = atrous_tap_clamped(src_row, x, step, w);
        }
    });
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        if y >= margin && y + margin < h {
            let r0 = &tmp[(y - 2 * step) * w..(y - 2 * step) * w + w];
            let r1 = &tmp[(y - step) * w..(y - step) * w + w];
            let r2 = &tmp[y * w..y * w + w];
            let r3 = &tmp[(y + step) * w..(y + step) * w + w];
            let r4 = &tmp[(y + 2 * step) * w..(y + 2 * step) * w + w];
            for x in 0..w {
                row[x] = (r0[x] + 4.0 * r1[x] + 6.0 * r2[x] + 4.0 * r3[x] + r4[x]) / 16.0;
            }
        } else {
            let y0 = clamp_coord(y as isize - 2 * step as isize, h);
            let y1 = clamp_coord(y as isize - step as isize, h);
            let y3 = clamp_coord(y as isize + step as isize, h);
            let y4 = clamp_coord(y as isize + 2 * step as isize, h);
            let r0 = &tmp[y0 * w..y0 * w + w];
            let r1 = &tmp[y1 * w..y1 * w + w];
            let r2 = &tmp[y * w..y * w + w];
            let r3 = &tmp[y3 * w..y3 * w + w];
            let r4 = &tmp[y4 * w..y4 * w + w];
            for x in 0..w {
                row[x] = (r0[x] + 4.0 * r1[x] + 6.0 * r2[x] + 4.0 * r3[x] + r4[x]) / 16.0;
            }
        }
    });
}

fn atrous_tap_clamped(row: &[f64], x: usize, step: usize, w: usize) -> f64 {
    let xm2 = clamp_coord(x as isize - 2 * step as isize, w);
    let xm1 = clamp_coord(x as isize - step as isize, w);
    let xp1 = clamp_coord(x as isize + step as isize, w);
    let xp2 = clamp_coord(x as isize + 2 * step as isize, w);
    (row[xm2] + 4.0 * row[xm1] + 6.0 * row[x] + 4.0 * row[xp1] + row[xp2]) / 16.0
}

fn plane_detail(a: &[f64], b: &[f64]) -> Vec<f64> {
    a.par_iter().zip(b.par_iter()).map(|(x, y)| x - y).collect()
}

/// Robust scatter of a plane inside the quiet blocks, or of the whole
/// plane when the frame named none.
fn block_sigma(plane: &[f64], w: usize, h: usize, floor: &ChromaFloor) -> f64 {
    if floor.quiet.is_empty() {
        let mut v = plane.to_vec();
        return robust_sigma(&mut v);
    }
    let mut sigs = Vec::with_capacity(floor.quiet.len());
    let side = floor.side;
    for &(x, y) in &floor.quiet {
        if x + side > w || y + side > h {
            continue;
        }
        let mut v = Vec::with_capacity(side * side);
        for yy in 0..side {
            for xx in 0..side {
                v.push(plane[(y + yy) * w + x + xx]);
            }
        }
        sigs.push(robust_sigma(&mut v));
    }
    median(&mut sigs)
}

fn lum_edge(lum: &[f64], w: usize, h: usize) -> Vec<f64> {
    let mut edge = vec![0.0; w * h];
    edge.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let ym = clamp_coord(y as isize - 1, h);
        let yp = clamp_coord(y as isize + 1, h);
        for x in 0..w {
            let xm = clamp_coord(x as isize - 1, w);
            let xp = clamp_coord(x as isize + 1, w);
            let gx = lum[y * w + xp] - lum[y * w + xm];
            let gy = lum[yp * w + x] - lum[ym * w + x];
            row[x] = (gx * gx + gy * gy).sqrt();
        }
    });
    edge
}

/// Gradient of the chroma pair. A colour edge holds its chrominance
/// even where the luminance is flat.
fn chroma_edge(c1: &[f64], c2: &[f64], w: usize, h: usize) -> Vec<f64> {
    let mut edge = vec![0.0; w * h];
    edge.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let ym = clamp_coord(y as isize - 1, h);
        let yp = clamp_coord(y as isize + 1, h);
        for x in 0..w {
            let xm = clamp_coord(x as isize - 1, w);
            let xp = clamp_coord(x as isize + 1, w);
            let g1x = c1[y * w + xp] - c1[y * w + xm];
            let g1y = c1[yp * w + x] - c1[ym * w + x];
            let g2x = c2[y * w + xp] - c2[y * w + xm];
            let g2y = c2[yp * w + x] - c2[ym * w + x];
            row[x] = (g1x * g1x + g1y * g1y + g2x * g2x + g2y * g2y).sqrt();
        }
    });
    edge
}

/// Local RGB of the separation, for the camera noise shape at this pixel.
fn local_rgb(lum: f64, c1: f64, c2: f64) -> [f64; 3] {
    rgb_from_sep(lum, c1, c2)
}

/// Wiener gain after the expected noise is taken out of the local power.
/// Noise alone falls to zero; a colour edge stays through `protect`.
fn chroma_gain(power: f64, noise: f64, k: f64, protect: f64) -> f64 {
    let signal = (power - noise).max(0.0);
    let var = k * k * noise;
    let mut gain = if signal + var > 0.0 { signal / (signal + var) } else { 0.0 };
    if protect > 0.0 {
        gain += (1.0 - gain) * protect;
    }
    gain
}

fn edge_protect(edge: f64, thr: f64) -> f64 {
    if thr > 0.0 {
        edge / (edge + thr)
    } else {
        0.0
    }
}

fn edge_threshold(edge: &[f64], w: usize, h: usize, floor: &ChromaFloor) -> f64 {
    edge_threshold_k(edge, w, h, floor, 5.0)
}

fn edge_threshold_k(edge: &[f64], w: usize, h: usize, floor: &ChromaFloor, k: f64) -> f64 {
    let mut v = if floor.quiet.is_empty() {
        edge.to_vec()
    } else {
        let mut v = Vec::new();
        for &(x, y) in &floor.quiet {
            if x + floor.side > w || y + floor.side > h {
                continue;
            }
            for yy in 0..floor.side {
                for xx in 0..floor.side {
                    v.push(edge[(y + yy) * w + x + xx]);
                }
            }
        }
        v
    };
    (k * robust_sigma(&mut v)).max(1e-6)
}

/// Vector Wiener gain of the chroma residual, held open on a luminance
/// edge and on a colour edge. `C1` and `C2` share the gain, so the hue
/// stays. The local power is read as signal plus noise; only the signal
/// stays.
fn chroma_shape(
    mosaic: &Mosaic,
    lum: &[f64],
    c1: &[f64],
    c2: &[f64],
    floor: &ChromaFloor,
) -> (Vec<f64>, Vec<f64>) {
    let (q1, q2) = model_chroma_sigma_at(mosaic, floor.quiet_rgb);
    let mut shape1 = vec![0.0; lum.len()];
    let mut shape2 = vec![0.0; lum.len()];
    shape1.par_iter_mut().zip(shape2.par_iter_mut()).enumerate().for_each(|(i, (a, b))| {
        let (m1, m2) = model_chroma_sigma_at(mosaic, local_rgb(lum[i], c1[i], c2[i]));
        *a = if q1 > 1e-12 { m1 / q1 } else { 1.0 };
        *b = if q2 > 1e-12 { m2 / q2 } else { 1.0 };
    });
    (shape1, shape2)
}

#[allow(clippy::too_many_arguments)]
fn shrink_chroma_pair(
    d1: &mut [f64],
    d2: &mut [f64],
    edge: &[f64],
    edge_thr: f64,
    chroma: &[f64],
    chroma_thr: f64,
    shape1: &[f64],
    shape2: &[f64],
    s1: f64,
    s2: f64,
    k: f64,
    radius: isize,
    w: usize,
) {
    let h = d1.len() / w;
    let src1 = d1.to_vec();
    let src2 = d2.to_vec();
    let r = radius.max(0) as usize;
    // A small window stays in cache as a direct sum. From radius 3 the
    // integral table wins.
    let power_ii = if r >= 3 { Some(Integral::of_pair_sq(&src1, &src2, w, h)) } else { None };
    d1.par_chunks_mut(w).zip(d2.par_chunks_mut(w)).enumerate().for_each(|(y, (row1, row2))| {
        for x in 0..w {
            let i = y * w + x;
            let power = if let Some(ii) = power_ii.as_ref() {
                let (sum, n) = ii.box_sum(x, y, r, w, h);
                if n > 0.0 {
                    sum / n
                } else {
                    0.0
                }
            } else {
                let mut sum = 0.0;
                let mut n = 0.0;
                let y0 = y.saturating_sub(r);
                let y1 = (y + r + 1).min(h);
                let x0 = x.saturating_sub(r);
                let x1 = (x + r + 1).min(w);
                for yy in y0..y1 {
                    for xx in x0..x1 {
                        let j = yy * w + xx;
                        sum += src1[j] * src1[j] + src2[j] * src2[j];
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    sum / n
                } else {
                    0.0
                }
            };
            let noise = (s1 * shape1[i]).powi(2) + (s2 * shape2[i]).powi(2);
            let protect = edge_protect(edge[i], edge_thr).max(edge_protect(chroma[i], chroma_thr));
            let gain = chroma_gain(power, noise, k, protect);
            row1[x] = src1[i] * gain;
            row2[x] = src2[i] * gain;
        }
    });
}

/// Coarsest chroma: shrink the residual around the local colour, with a
/// window wide enough for a blotch. The local colour stays.
#[allow(clippy::too_many_arguments)]
fn shrink_coarse_chroma(
    c1: &mut [f64],
    c2: &mut [f64],
    edge: &[f64],
    edge_thr: f64,
    chroma: &[f64],
    chroma_thr: f64,
    shape1: &[f64],
    shape2: &[f64],
    floor: &ChromaFloor,
    w: usize,
) {
    let h = c1.len() / w;
    let s1 = block_sigma(c1, w, h, floor);
    let s2 = block_sigma(c2, w, h, floor);
    let src1 = c1.to_vec();
    let src2 = c2.to_vec();
    let r = 8usize;
    let sum1 = Integral::of(&src1, w, h);
    let sum2 = Integral::of(&src2, w, h);
    let sq1 = Integral::of_sq(&src1, w, h);
    let sq2 = Integral::of_sq(&src2, w, h);
    c1.par_chunks_mut(w).zip(c2.par_chunks_mut(w)).enumerate().for_each(|(y, (row1, row2))| {
        for x in 0..w {
            let (s_1, n) = sum1.box_sum(x, y, r, w, h);
            let (s_2, _) = sum2.box_sum(x, y, r, w, h);
            let (q_1, _) = sq1.box_sum(x, y, r, w, h);
            let (q_2, _) = sq2.box_sum(x, y, r, w, h);
            let (mu_1, mu_2) = if n > 0.0 { (s_1 / n, s_2 / n) } else { (0.0, 0.0) };
            // Mean of (c − μ)² is E[c²] − μ².
            let power = if n > 0.0 {
                (q_1 / n - mu_1 * mu_1).max(0.0) + (q_2 / n - mu_2 * mu_2).max(0.0)
            } else {
                0.0
            };
            let i = y * w + x;
            let noise = (s1 * shape1[i]).powi(2) + (s2 * shape2[i]).powi(2);
            let protect = edge_protect(edge[i], edge_thr).max(edge_protect(chroma[i], chroma_thr));
            let gain = chroma_gain(power, noise, CHROMA_K_COARSE, protect);
            row1[x] = mu_1 + (src1[i] - mu_1) * gain;
            row2[x] = mu_2 + (src2[i] - mu_2) * gain;
        }
    });
}

/// À-trous chroma denoising. Each scale of `C1` and `C2` is shrunk
/// against the floor of that scale in the quiet blocks. The coarsest
/// remainder loses blotches around its local colour. `L̂` only says
/// where an edge is.
fn atrous_chroma(mosaic: &Mosaic, sep: &mut Separation, floor: &ChromaFloor) {
    let (w, h) = (sep.lum.width, sep.lum.height);
    let lum = sep.lum.data.clone();
    // Pixel noise of L̂ is not an edge. The guide reads a once-smoothed
    // luminance, so a noisy flat field stays unprotected and a real edge
    // still holds the chrominance.
    let lum_guide = atrous_smooth(&lum, w, h, 1);
    let edge = lum_edge(&lum_guide, w, h);
    let edge_thr = edge_threshold(&edge, w, h, floor);
    let (c1_guide, c2_guide) =
        rayon::join(|| atrous_smooth(&sep.c1.data, w, h, 1), || atrous_smooth(&sep.c2.data, w, h, 1));
    // A second, wider smooth: grain and blotches lose their gradient,
    // a colour edge keeps it.
    let (c1_edge, c2_edge) =
        rayon::join(|| atrous_smooth(&c1_guide, w, h, 2), || atrous_smooth(&c2_guide, w, h, 2));
    let chroma = chroma_edge(&c1_edge, &c2_edge, w, h);
    let chroma_thr = edge_threshold_k(&chroma, w, h, floor, 8.0);
    let (shape1, shape2) = chroma_shape(mosaic, &lum, &c1_guide, &c2_guide, floor);
    let mut cur1 = sep.c1.data.clone();
    let mut cur2 = sep.c2.data.clone();
    let mut out1 = vec![0.0; w * h];
    let mut out2 = vec![0.0; w * h];
    for (scale, &k) in CHROMA_K.iter().enumerate() {
        let (sm1, sm2) =
            rayon::join(|| atrous_smooth(&cur1, w, h, scale), || atrous_smooth(&cur2, w, h, scale));
        let mut d1 = plane_detail(&cur1, &sm1);
        let mut d2 = plane_detail(&cur2, &sm2);
        let s1 = block_sigma(&d1, w, h, floor);
        let s2 = block_sigma(&d2, w, h, floor);
        let radius = (1 + scale as isize).min(4);
        // The finest scale is colour grain. A luminance edge holds the
        // chrominance from the next scale on. A colour edge holds from
        // the third scale, where a blotch and an edge can be told apart.
        let guide = if scale == 0 { 0.0 } else { edge_thr };
        let chroma_guide = if scale < 2 { 0.0 } else { chroma_thr };
        shrink_chroma_pair(
            &mut d1,
            &mut d2,
            &edge,
            guide,
            &chroma,
            chroma_guide,
            &shape1,
            &shape2,
            s1,
            s2,
            k,
            radius,
            w,
        );
        out1.par_iter_mut().zip(d1.par_iter()).for_each(|(o, d)| *o += *d);
        out2.par_iter_mut().zip(d2.par_iter()).for_each(|(o, d)| *o += *d);
        cur1 = sm1;
        cur2 = sm2;
    }
    shrink_coarse_chroma(
        &mut cur1, &mut cur2, &edge, edge_thr, &chroma, chroma_thr, &shape1, &shape2, floor, w,
    );
    out1.par_iter_mut().zip(cur1.par_iter()).for_each(|(o, d)| *o += *d);
    out2.par_iter_mut().zip(cur2.par_iter()).for_each(|(o, d)| *o += *d);
    sep.c1.data = out1;
    sep.c2.data = out2;
}

/// Side, in pixels, of the tiles [`chroma_below`] works in. A multiple of
/// the block size of the `adaptive` mask and of both margins.
const TILE: usize = 1024;

/// Side, in pixels, of the tiles the first separation walks in the
/// `Dubois` and `Off` modes. Wider than [`TILE`], so the margin is a
/// smaller share of each tile. A multiple of both margins, and of two,
/// so a window that starts on a tile stays on the phase of the frame.
pub(crate) const FIRST_TILE: usize = 2048;

/// How far outside a tile the mosaic is read to estimate the chrominance
/// inside it. The `dubois` estimate at a pixel reads 19 pixels around it
/// (an 11-tap band and a Gaussian of radius 14 behind it), the fixed one 36
/// (73 taps); the `adaptive` one adds its 64-pixel blocks. Even, so a
/// window starts on the phase of the frame.
pub(crate) fn tile_margin(mask: MaskMode) -> usize {
    match mask {
        MaskMode::Dubois => 64,
        MaskMode::Off | MaskMode::Adaptive => 128,
    }
}

/// What estimates the chrominance of a window in the `Dubois` and `Off`
/// modes: the low-passes of the mode, built once for a frame.
enum Estimator {
    Dubois(crate::dubois::DuboisParams, Box<crate::dubois::Kernels>),
    Off(Vec<f64>),
}

impl Estimator {
    fn new(p: &SeparateParams) -> Self {
        debug_assert!(p.mask != MaskMode::Adaptive);
        match p.mask {
            MaskMode::Dubois => Self::Dubois(p.dubois, Box::new(crate::dubois::Kernels::new(&p.dubois))),
            MaskMode::Off | MaskMode::Adaptive => Self::Off(p.lowpass_spec().kernel()),
        }
    }

    /// `(C1, C2)` of the window `m`, two planes of `pool`: what
    /// [`separate_linear`] gives for it, without the luminance and the
    /// mask of the window, which nobody reads.
    fn chroma(&self, m: &Plane, phase: BayerPhase, pool: &Pool) -> (Plane, Plane) {
        match self {
            Self::Dubois(p, k) => crate::dubois::estimate(m, phase, p, k, pool),
            Self::Off(k) => {
                // [`chroma_estimates`] and the mean of the two copies, on
                // planes of the pool.
                let c = phase.carriers();
                let (w, h) = (m.width, m.height);
                let mut r = pool.take(w, h);
                convolve_rows_mod_into(m, k, |x, _| sign_x(x), &mut r);
                let mut c1 = pool.take(w, h);
                convolve_cols_signed_into(&r, k, |y| c.eps * sign_x(y), &mut c1);
                let mut c2 = pool.take(w, h);
                convolve_cols_signed_into(&r, k, |_| c.a, &mut c2);
                convolve_rows_mod_into(m, k, |_, _| 1.0, &mut r);
                let mut c2b = pool.take(w, h);
                convolve_cols_signed_into(&r, k, |y| c.b * sign_x(y), &mut c2b);
                pool.give(r);
                average_in_place(&mut c2, &c2b);
                pool.give(c2b);
                (c1, c2)
            }
        }
    }
}

/// A rectangle of the frame, in pixels: origin and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// Estimate the chrominance inside `inner` and write it into `c1` and
/// `c2`, which are planes of the frame.
///
/// The window is `inner` plus `margin` on every side, cut at the frame.
/// `inner` starts on a multiple of the margin, which is even, so the
/// window has the phase of the frame. It is the mosaic as it is, or held
/// to `ceiling`. Every filter of `est` is finite and shorter than the
/// margin, so what is written is the chrominance the whole frame has
/// there, to the bit. The window and what is estimated in it are planes
/// of `pool` and go back to it.
#[allow(clippy::too_many_arguments)]
fn estimate_rect(
    m: &Plane,
    ceiling: Option<f64>,
    phase: BayerPhase,
    est: &Estimator,
    margin: usize,
    inner: Rect,
    pool: &Pool,
    c1: &mut Plane,
    c2: &mut Plane,
) {
    let (w, h) = (m.width, m.height);
    let (x0, y0) = (inner.x.saturating_sub(margin), inner.y.saturating_sub(margin));
    let (x1, y1) = ((inner.x + inner.w + margin).min(w), (inner.y + inner.h + margin).min(h));
    debug_assert!(x0.is_multiple_of(2) && y0.is_multiple_of(2));
    let ww = x1 - x0;
    let mut window = pool.take(ww, y1 - y0);
    window.data.par_chunks_mut(ww).enumerate().for_each(|(y, row)| {
        let from = &m.row(y0 + y)[x0..x1];
        match ceiling {
            Some(top) => row.iter_mut().zip(from).for_each(|(d, s)| *d = s.min(top)),
            None => row.copy_from_slice(from),
        }
    });
    let (p1, p2) = est.chroma(&window, phase, pool);
    pool.give(window);
    for (dst, src) in [(&mut *c1, &p1), (&mut *c2, &p2)] {
        dst.data[inner.y * w..(inner.y + inner.h) * w].par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let from = &src.row(inner.y - y0 + y)[inner.x - x0..inner.x - x0 + inner.w];
            row[inner.x..inner.x + inner.w].copy_from_slice(from);
        });
    }
    pool.give(p1);
    pool.give(p2);
}

/// A plane of one value.
fn constant(w: usize, h: usize, v: f64) -> Plane {
    let mut out = Plane::zeros(w, h);
    out.data.par_chunks_mut(1 << 16).for_each(|part| part.fill(v));
    out
}

/// Chrominance of a `Dubois` or `Off` mosaic, one tile at a time, then
/// the luminance of the whole mosaic.
///
/// A tile's window is the tile plus [`tile_margin`] of that mode, cut at
/// the frame. The origin is even, so the window has the phase of the
/// frame, and the window is the mosaic as it is. Only `C1` and `C2` are
/// estimated in it and copied out, and its planes are those of the tile
/// before. Every filter in these two modes is
/// finite and shorter than the margin, so the chrominance inside the tile
/// is that of the whole frame, to the bit. The luminance is then that of
/// the whole mosaic and these two planes, and the mask is the constant
/// fill [`fixed`] writes. The adaptive mode is not estimated here: a
/// window's block mask is not the frame's.
fn separate_in_tiles(mosaic: &Mosaic, phase: BayerPhase, p: &SeparateParams) -> Separation {
    let m = &mosaic.plane;
    let (w, h) = (m.width, m.height);
    let margin = tile_margin(p.mask);
    debug_assert!(p.mask != MaskMode::Adaptive);
    debug_assert!(FIRST_TILE.is_multiple_of(2) && margin.is_multiple_of(2));
    let est = Estimator::new(p);
    let pool = Pool::new();
    let mut c1 = Plane::zeros(w, h);
    let mut c2 = Plane::zeros(w, h);
    for ty in (0..h).step_by(FIRST_TILE) {
        for tx in (0..w).step_by(FIRST_TILE) {
            let tile =
                Rect { x: tx, y: ty, w: (tx + FIRST_TILE).min(w) - tx, h: (ty + FIRST_TILE).min(h) - ty };
            estimate_rect(m, None, phase, &est, margin, tile, &pool, &mut c1, &mut c2);
        }
    }
    drop(pool);
    let lum = luminance(m, phase, &c1, &c2);
    let mask_max = constant(w, h, FIXED_MASK_VALUE);
    Separation { lum, c1, c2, mask_max, rounds: 1, phase }
}

/// Replace the chrominance of `sep` by the estimate of the mosaic held to
/// `ceiling`: `min(m, ceiling)` through the same estimator. Returns the
/// number of windows estimated again.
///
/// The two estimates differ only as far around a photosite above the
/// ceiling as the estimator reads, and that is less than the margin. The
/// frame is laid out in cells of one margin. A cell is estimated again
/// when it or one of the eight around it holds such a photosite; no other
/// cell has one within a margin of any of its pixels. In the `dubois` and
/// `off` modes those cells are gathered into rectangles inside each tile
/// ([`cover`]), and each rectangle is estimated on its own window, the
/// rectangle and a margin. Every filter there is finite and shorter than
/// the margin, so the result is, to the bit, the chrominance of a
/// separation of the whole held mosaic. In the `adaptive` mode a tile
/// that has such a photosite inside its margin is estimated again whole:
/// the block mask of a window is the mask of the frame up to what its
/// blocks see of their neighbours.
/// A window is at most `TILE + 2·margin` on a side. One window exists at
/// a time, beside the planes the first separation left; a smaller frame
/// is one window.
fn chroma_below(
    mosaic: &Mosaic,
    ceiling: f64,
    phase: BayerPhase,
    p: &SeparateParams,
    sep: &mut Separation,
) -> usize {
    let m = &mosaic.plane;
    let (w, h) = (m.width, m.height);
    let margin = tile_margin(p.mask);
    // Cells of `margin` pixels that hold a photosite above the ceiling.
    let (cw, ch) = (w.div_ceil(margin), h.div_ceil(margin));
    let mut cells = vec![false; cw * ch];
    cells.par_chunks_mut(cw).enumerate().for_each(|(cy, flags)| {
        for y in cy * margin..((cy + 1) * margin).min(h) {
            for (x, &v) in m.row(y).iter().enumerate() {
                if v > ceiling {
                    flags[x / margin] = true;
                }
            }
        }
    });
    if !cells.iter().any(|&c| c) {
        return 0;
    }

    if p.mask != MaskMode::Adaptive {
        let est = Estimator::new(p);
        let pool = Pool::new();
        // The largest first: a smaller window fits the planes of a larger.
        let mut rects = below_rects(&cells, cw, ch, margin, w, h);
        rects.sort_by_key(|r| std::cmp::Reverse(r.w * r.h));
        for &rect in &rects {
            estimate_rect(m, Some(ceiling), phase, &est, margin, rect, &pool, &mut sep.c1, &mut sep.c2);
        }
        return rects.len();
    }

    let mut tiles = 0usize;
    for ty in (0..h).step_by(TILE) {
        for tx in (0..w).step_by(TILE) {
            // The window: the tile and its margin, cut at the frame.
            let (x0, y0) = (tx.saturating_sub(margin), ty.saturating_sub(margin));
            let (x1, y1) = ((tx + TILE + margin).min(w), (ty + TILE + margin).min(h));
            let above = (y0 / margin..y1.div_ceil(margin))
                .any(|cy| cells[cy * cw + x0 / margin..cy * cw + x1.div_ceil(margin)].iter().any(|&c| c));
            if !above {
                continue;
            }
            let window = held_window(mosaic, ceiling, x0, y0, x1 - x0, y1 - y0);
            let part = separate_linear(&window, phase, p);
            drop(window);
            let (tw, th) = ((tx + TILE).min(w) - tx, (ty + TILE).min(h) - ty);
            for (dst, src) in [(&mut sep.c1, &part.c1), (&mut sep.c2, &part.c2)] {
                for y in 0..th {
                    let from = &src.row(ty - y0 + y)[tx - x0..tx - x0 + tw];
                    dst.row_mut(ty + y)[tx..tx + tw].copy_from_slice(from);
                }
            }
            tiles += 1;
        }
    }
    tiles
}

/// The rectangles of the frame, in pixels, whose chrominance is estimated
/// again: `cells` is the `cw×ch` grid of cells of `margin` pixels that
/// hold a photosite above the ceiling. A cell is due when it or one of
/// the eight around it is set. The due cells of each tile of [`TILE`] are
/// covered by [`cover`]; a rectangle is cut at the frame.
fn below_rects(cells: &[bool], cw: usize, ch: usize, margin: usize, w: usize, h: usize) -> Vec<Rect> {
    let due: Vec<bool> = (0..cw * ch)
        .map(|i| {
            let (cx, cy) = (i % cw, i / cw);
            (cy.saturating_sub(1)..(cy + 2).min(ch))
                .any(|y| cells[y * cw + cx.saturating_sub(1)..y * cw + (cx + 2).min(cw)].iter().any(|&c| c))
        })
        .collect();
    let side = TILE / margin;
    debug_assert!(TILE.is_multiple_of(margin));
    let mut rects = Vec::new();
    for ty in (0..ch).step_by(side) {
        for tx in (0..cw).step_by(side) {
            let (tw, th) = ((tx + side).min(cw) - tx, (ty + side).min(ch) - ty);
            let tile: Vec<bool> = (0..tw * th).map(|i| due[(ty + i / tw) * cw + tx + i % tw]).collect();
            for (x0, y0, x1, y1) in cover(&tile, tw, th) {
                let (x, y) = ((tx + x0) * margin, (ty + y0) * margin);
                let (xe, ye) = (((tx + x1) * margin).min(w), ((ty + y1) * margin).min(h));
                rects.push(Rect { x, y, w: xe - x, h: ye - y });
            }
        }
    }
    rects
}

/// Rectangles `(x0, y0, x1, y1)`, the ends exclusive, that cover every
/// set cell of the `w×h` grid `cells`.
///
/// Each run of set cells in a row is a rectangle. Two rectangles become
/// the one around both as long as that costs no more than the two: the
/// cost of a rectangle is the cells of its window, itself and one cell
/// of margin on every side. A speck stays a small window, and a patch
/// that fills the grid is the whole grid once. A rectangle may hold
/// cells that are not set and may lie over another.
fn cover(cells: &[bool], w: usize, h: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut rects = Vec::new();
    for y in 0..h {
        let mut x = 0;
        while x < w {
            if !cells[y * w + x] {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && cells[y * w + x] {
                x += 1;
            }
            rects.push((x0, y, x, y + 1));
        }
    }
    let cost = |r: (usize, usize, usize, usize)| (r.2 - r.0 + 2) * (r.3 - r.1 + 2);
    loop {
        let mut merged = false;
        let mut i = 0;
        while i < rects.len() {
            let mut j = i + 1;
            while j < rects.len() {
                let (a, b) = (rects[i], rects[j]);
                let both = (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3));
                if cost(both) <= cost(a) + cost(b) {
                    rects[i] = both;
                    rects.swap_remove(j);
                    merged = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        if !merged {
            return rects;
        }
    }
}

/// The `w×h` window of `mosaic` at `(x0, y0)`, as the mosaic is. The
/// origin is even, so the window has the phase of the frame.
fn mosaic_window(mosaic: &Mosaic, x0: usize, y0: usize, w: usize, h: usize) -> Mosaic {
    debug_assert!(x0.is_multiple_of(2) && y0.is_multiple_of(2));
    let full = mosaic.plane.width;
    let mut plane = Plane::zeros(w, h);
    plane.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        row.copy_from_slice(&mosaic.plane.row(y0 + y)[x0..x0 + w]);
    });
    let mut saturated = vec![0u8; w * h];
    saturated.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let at = (y0 + y) * full + x0;
        row.copy_from_slice(&mosaic.saturated[at..at + w]);
    });
    Mosaic {
        plane,
        phase: mosaic.phase,
        saturated,
        colour_ceiling: None,
        noise: mosaic.noise,
        wb: mosaic.wb,
        orientation: mosaic.orientation,
        camera: mosaic.camera.clone(),
        xyz_to_cam: mosaic.xyz_to_cam,
        report: mosaic.report.clone(),
    }
}

/// The `w×h` window of `mosaic` at `(x0, y0)`, held to `ceiling`. The
/// origin is even, so the window has the phase of the frame.
fn held_window(mosaic: &Mosaic, ceiling: f64, x0: usize, y0: usize, w: usize, h: usize) -> Mosaic {
    let mut window = mosaic_window(mosaic, x0, y0, w, h);
    window.plane.data.par_iter_mut().for_each(|v| *v = v.min(ceiling));
    window
}

fn separate_linear(mosaic: &Mosaic, phase: BayerPhase, p: &SeparateParams) -> Separation {
    let m = &mosaic.plane;
    if p.mask == MaskMode::Dubois {
        return crate::dubois::separate_dubois(mosaic, phase, &p.dubois);
    }
    let k = p.lowpass_spec().kernel();
    let t = std::time::Instant::now();
    let (c1, c2a, c2b) = chroma_estimates(m, phase, &k);
    tracing::debug!("chroma estimates ({} taps) {} ms", k.len(), t.elapsed().as_millis());

    // Too small for a block grid: the adaptive mode falls back to the fixed
    // estimator.
    let adaptive = p.mask == MaskMode::Adaptive && crate::mask::grid_dims(m.width, m.height) != (0, 0);
    if adaptive {
        crate::mask::separate_adaptive(mosaic, phase, &k, c1, c2a, c2b, p)
    } else {
        fixed(m, phase, c1, c2a, c2b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfa::Color;

    fn mosaic_of(
        phase: BayerPhase,
        w: usize,
        h: usize,
        mut rgb: impl FnMut(usize, usize) -> (f64, f64, f64),
    ) -> Plane {
        let mut m = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = rgb(x, y);
                let v = match phase.color_at(x, y) {
                    Color::R => r,
                    Color::G => g,
                    Color::B => b,
                };
                m.set(x, y, v);
            }
        }
        m
    }

    /// A flat colour field must come out as flat L = (R+2G+B)/4 with no 2-px grid.
    #[test]
    fn flat_colour_field_separates_exactly() {
        let (w, h) = (192, 160);
        let (r, g, b) = (0.6, 0.3, 0.1);
        let l_true = (r + 2.0 * g + b) / 4.0;
        let k = LowpassSpec::default().kernel();
        for phase in BayerPhase::ALL {
            let m = mosaic_of(phase, w, h, |_, _| (r, g, b));
            let (c1, mut c2, c2b) = chroma_estimates(&m, phase, &k);
            average_in_place(&mut c2, &c2b);
            let lum = luminance(&m, phase, &c1, &c2);
            for y in 40..h - 40 {
                for x in 40..w - 40 {
                    assert!((lum.at(x, y) - l_true).abs() < 1e-9, "{phase} ({x},{y}) {}", lum.at(x, y));
                    assert!((c1.at(x, y) - (-r + 2.0 * g - b) / 4.0).abs() < 1e-9);
                    assert!((c2.at(x, y) - (r - b) / 4.0).abs() < 1e-9);
                }
            }
        }
    }

    /// A 12-bit frame with white at 1000 and black at 0, as-shot balance off.
    fn raw_frame(w: usize, h: usize, phase: BayerPhase, raw: Vec<u16>) -> crate::decode::RawFrame {
        use crate::decode::{RawData, RawFrame, Rect, SensorKind};
        RawFrame {
            make: String::new(),
            model: String::new(),
            clean_make: String::new(),
            clean_model: String::new(),
            width: w,
            height: h,
            bits: 12,
            kind: SensorKind::Bayer(phase),
            black_tile: [0.0; 4],
            white_rgb: [1000.0; 3],
            crop: Rect { x: 0, y: 0, w, h },
            orientation: 1,
            xyz_to_cam: None,
            illuminant: None,
            wb_as_shot: None,
            exposure: Default::default(),
            data: RawData::Integer(raw),
        }
    }

    const MODES: [MaskMode; 3] = [MaskMode::Dubois, MaskMode::Off, MaskMode::Adaptive];

    /// Three channels written as a separation mix back to themselves: the
    /// weights of one channel give that channel, the native weights the
    /// luminance. Nothing is weighed, so the mask is one fixed sample.
    #[test]
    fn from_channels_mixes_back_to_the_channels() {
        use crate::mix::{mix, Weights};
        let (w, h) = (7usize, 5usize);
        let plane = |f: &dyn Fn(usize) -> f64| Plane::from_vec(w, h, (0..w * h).map(f).collect());
        let r = plane(&|i| 0.9 * (i as f64 / 35.0));
        let g = plane(&|i| 0.2 + 0.5 * ((i * 7 % 35) as f64 / 35.0));
        let b = plane(&|i| 0.7 - 0.6 * ((i * 11 % 35) as f64 / 35.0));
        let sep = from_channels([r.clone(), g.clone(), b.clone()], None);
        assert_eq!((sep.lum.width, sep.lum.height), (w, h));
        assert_eq!((sep.mask_max.width, sep.mask_max.height), (1, 1));
        assert_eq!(sep.mask_max.data, vec![FIXED_MASK_VALUE]);
        assert_eq!(sep.rounds, 0);
        let one = |r: f64, g: f64, b: f64| mix(&sep, &Weights { r, g, b });
        for (got, want) in [(one(1.0, 0.0, 0.0), &r), (one(0.0, 1.0, 0.0), &g), (one(0.0, 0.0, 1.0), &b)] {
            for (a, b) in got.data.iter().zip(&want.data) {
                assert!((a - b).abs() < 1e-15, "{a} vs {b}");
            }
        }
        for (i, l) in mix(&sep, &Weights::default()).data.iter().enumerate() {
            let want = 0.25 * (r.data[i] + 2.0 * g.data[i] + b.data[i]);
            assert!((l - want).abs() < 1e-15, "{l} vs {want}");
        }
    }

    /// Above the colour ceiling the luminance is the channels' as they
    /// are and the colour that of the channels held to it: a burnt-out
    /// neutral, which reads (2, 1, 1.5) under its balance, has none, and
    /// a red above the ceiling keeps the distance to what is measured.
    #[test]
    fn from_channels_holds_the_colour_to_the_ceiling() {
        let px = |r: f64, g: f64, b: f64| {
            let p = |v: f64| Plane::from_vec(1, 1, vec![v]);
            let s = from_channels([p(r), p(g), p(b)], Some(0.98));
            (s.lum.data[0], s.c1.data[0], s.c2.data[0])
        };
        assert_eq!(px(2.0, 1.0, 1.5), (1.375, 0.0, 0.0));
        let (lum, c1, c2) = px(1.2, 0.5, 0.3);
        assert!((lum - 0.625).abs() < 1e-15);
        assert!((c1 - 0.25 * (1.0 - 0.98 - 0.3)).abs() < 1e-15, "{c1}");
        assert!((c2 - 0.25 * (0.98 - 0.3)).abs() < 1e-15, "{c2}");
        // Below the ceiling nothing is held.
        let (lum, c1, c2) = px(0.4, 0.5, 0.3);
        assert!((lum - 0.425).abs() < 1e-15);
        assert!((c1 - 0.075).abs() < 1e-15 && (c2 - 0.025).abs() < 1e-15, "{c1} {c2}");
    }

    /// A neutral field with a burnt-out patch, balanced R 2, G 1, B 1.5:
    /// inside the patch the mosaic reads (2, 1, 1.5), a false magenta. Held
    /// to the ceiling the patch is neutral, so the three plates are equal
    /// there and equal to the luminance; the luminance itself, and so the
    /// native negative, is what the separation of the mosaic as it is
    /// gives. No colour is left around the patch either.
    #[test]
    fn a_burnt_out_neutral_has_no_colour_and_the_luminance_is_untouched() {
        use crate::ingest::{ingest, IngestParams, WhiteBalance};
        use crate::plate::{mix_plate, PlateWeights};

        let (w, h) = (192usize, 192usize);
        let phase = BayerPhase::RGGB;
        let patch = |x: usize, y: usize| (84..108).contains(&x) && (84..108).contains(&y);
        // The field is a neutral 0.3 once balanced; the patch is at white.
        let raw: Vec<u16> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                if patch(x, y) {
                    1000
                } else {
                    match phase.color_at(x, y) {
                        Color::R => 150,
                        Color::G => 300,
                        Color::B => 200,
                    }
                }
            })
            .collect();
        let wb = [2.0, 1.0, 1.5];
        let p = IngestParams { wb: WhiteBalance::Manual(wb), ..IngestParams::default() };
        let mosaic = ingest(&raw_frame(w, h, phase, raw), &p).unwrap();
        assert!(mosaic.colour_ceiling.is_some());
        let mut as_it_is = mosaic.clone();
        as_it_is.colour_ceiling = None;

        for mask in MODES {
            let sp = SeparateParams { mask, ..Default::default() };
            let held = separate(&mosaic, &sp).unwrap();
            let plain = separate(&as_it_is, &sp).unwrap();
            assert_eq!(held.lum.data, plain.lum.data, "{mask:?}: the luminance does not see the ceiling");
            // The mixes see it: the camera's channels straight into the plates.
            let [r, g, b] = mix_plate(&held, &PlateWeights::channels());
            let [r0, g0, b0] = mix_plate(&plain, &PlateWeights::channels());
            let (mut worst, mut least) = (0.0f64, f64::INFINITY);
            for y in 88..104 {
                for x in 88..104 {
                    let l = held.lum.at(x, y);
                    for v in [r.at(x, y), g.at(x, y), b.at(x, y)] {
                        worst = worst.max((v - l).abs());
                        least = least.min(v);
                    }
                    // As it is, the patch is magenta: red and blue over green.
                    assert!(r0.at(x, y) > g0.at(x, y) + 0.5 && b0.at(x, y) > g0.at(x, y) + 0.2, "{mask:?}");
                }
            }
            // What is left is what the estimator makes of any neutral
            // corner, a few hundredths four pixels inside it, and every
            // plate is over the range of the file: white.
            assert!(worst < 0.05 && least > 1.25, "{mask:?}: {worst} {least}");
            if mask == MaskMode::Dubois {
                let l = held.lum.at(96, 96);
                assert!((r.at(96, 96) - l).abs() < 1e-9 && (b.at(96, 96) - l).abs() < 1e-9);
            }
            // At the centre, the luminance is the sum of the three clips.
            let l = (wb[0] + 2.0 * wb[1] + wb[2]) / 4.0;
            assert!((held.lum.at(96, 96) - l).abs() < 0.05, "{mask:?}: {}", held.lum.at(96, 96));
            // The patch throws its false colour into the field around it,
            // as far as the chrominance low-pass reaches; held to the
            // ceiling it is a neutral step and throws none. The pixel-
            // adaptive estimate keeps a neutral step neutral; the fixed
            // low-pass leaks a step's luminance into the colour, the same
            // on any edge, and far less than the clip did.
            let fringe = |r: &Plane, g: &Plane, b: &Plane| {
                let mut worst = 0.0f64;
                for y in 90..102 {
                    for x in 108..116 {
                        worst =
                            worst.max((r.at(x, y) - g.at(x, y)).abs()).max((b.at(x, y) - g.at(x, y)).abs());
                    }
                }
                worst
            };
            let (now, before) = (fringe(&r, &g, &b), fringe(&r0, &g0, &b0));
            assert!(before > 0.2, "{mask:?}: {before}");
            match mask {
                MaskMode::Dubois => assert!(now < 0.005, "{mask:?}: {now}"),
                _ => assert!(now < 0.4 * before, "{mask:?}: {now} against {before}"),
            }
            // Far from the patch the field is neutral and measured either way.
            for (x, y) in [(8, 8), (8, 184), (184, 8), (184, 184)] {
                let v = (r.at(x, y), g.at(x, y), b.at(x, y));
                assert!((v.0 - 0.3).abs() < 1e-4 && (v.1 - 0.3).abs() < 1e-4, "{mask:?} {v:?}");
                assert!((v.2 - 0.3).abs() < 1e-4, "{mask:?} {v:?}");
                if mask != MaskMode::Adaptive {
                    assert_eq!(r.at(x, y), r0.at(x, y), "{mask:?}");
                }
            }
        }
    }

    /// A field where red and green are burnt out and blue is measured, far
    /// below them: the sky around a low sun. The blue plate keeps its
    /// distance to the other two, where a gate on burnt-out green made all
    /// three the luminance and the field a white hole. The three plates
    /// still add up to the luminance of the monochrome negative.
    #[test]
    fn a_measured_channel_keeps_its_colour_beside_burnt_out_ones() {
        use crate::ingest::{ingest, IngestParams, WhiteBalance};
        use crate::plate::{mix_plate, PlateWeights};

        let (w, h) = (128usize, 128usize);
        let phase = BayerPhase::RGGB;
        // Red and green at white, blue at 200: balanced (2, 1, 0.3).
        let raw: Vec<u16> =
            (0..w * h).map(|i| if phase.color_at(i % w, i / w) == Color::B { 200 } else { 1000 }).collect();
        let p = IngestParams { wb: WhiteBalance::Manual([2.0, 1.0, 1.5]), ..IngestParams::default() };
        let mosaic = ingest(&raw_frame(w, h, phase, raw), &p).unwrap();
        let ceiling = mosaic.colour_ceiling.unwrap();
        for mask in MODES {
            let sep = separate(&mosaic, &SeparateParams { mask, ..Default::default() }).unwrap();
            let [r, g, b] = mix_plate(&sep, &PlateWeights::channels());
            // The luminance is the mosaic's own: (2 + 2·1 + 0.3) / 4.
            let l = (2.0 + 2.0 + 0.3) / 4.0;
            // The colour is that of (ceiling, ceiling, 0.3).
            let lc = (3.0 * ceiling + 0.3) / 4.0;
            for (x, y) in [(64, 64), (50, 77), (81, 40)] {
                assert!((sep.lum.at(x, y) - l).abs() < 1e-9, "{mask:?}");
                assert!((r.at(x, y) - (l + ceiling - lc)).abs() < 1e-9, "{mask:?} {}", r.at(x, y));
                assert!((g.at(x, y) - (l + ceiling - lc)).abs() < 1e-9, "{mask:?} {}", g.at(x, y));
                assert!((b.at(x, y) - (l + 0.3 - lc)).abs() < 1e-9, "{mask:?} {}", b.at(x, y));
                // Red and green are over the file's range, blue far inside it.
                assert!(r.at(x, y) > 1.0 && g.at(x, y) > 1.0 && b.at(x, y) < 0.6, "{mask:?}");
                let sum = 0.25 * r.at(x, y) + 0.5 * g.at(x, y) + 0.25 * b.at(x, y);
                assert!((sum - sep.lum.at(x, y)).abs() < 1e-12, "{mask:?}");
            }
        }
    }

    /// The chrominance is estimated again only on the tiles that hold a
    /// photosite above the ceiling, each on its own window. On a frame of
    /// several tiles, with such photosites across a seam, in a corner and
    /// nowhere in one tile, the result is the chrominance of the whole
    /// mosaic held to the ceiling: to the bit where every filter is
    /// finite, closely under the block mask. The luminance is that of the
    /// mosaic as it is. The Dubois mask with each named set of bands.
    #[test]
    fn the_tiles_give_the_chrominance_of_the_held_mosaic() {
        use crate::ingest::{ingest, IngestParams, WhiteBalance};

        let (w, h) = (2 * TILE + 90, TILE + 150);
        let phase = BayerPhase::GRBG;
        // A coloured texture of a few hundred counts, the same on any run.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f64 / (1u64 << 24) as f64
        };
        let bright = |x: usize, y: usize| {
            // Across the seam at x = TILE, in the last corner, and a
            // speck a few pixels inside the second tile's margin.
            ((TILE - 20..TILE + 30).contains(&x) && (300..360).contains(&y))
                || (x >= w - 12 && y >= h - 9)
                || ((TILE - 40..TILE - 36).contains(&x) && (700..704).contains(&y))
        };
        let raw: Vec<u16> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let wave = 0.5 + 0.5 * ((x as f64 * 0.045).sin() * (y as f64 * 0.031).cos());
                let level = match phase.color_at(x, y) {
                    Color::R => 120.0 + 200.0 * wave,
                    Color::G => 260.0 + 300.0 * wave,
                    Color::B => 90.0 + 160.0 * (1.0 - wave),
                } + 12.0 * noise();
                if bright(x, y) {
                    // Red and green at white, blue as the scene has it.
                    match phase.color_at(x, y) {
                        Color::B => (2.5 * level) as u16,
                        _ => 1000,
                    }
                } else {
                    level as u16
                }
            })
            .collect();
        let p = IngestParams { wb: WhiteBalance::Manual([1.9, 1.0, 1.6]), ..IngestParams::default() };
        let mosaic = ingest(&raw_frame(w, h, phase, raw), &p).unwrap();
        let ceiling = mosaic.colour_ceiling.unwrap();
        assert!(mosaic.report.above_ceiling > 1000);
        let mut as_it_is = mosaic.clone();
        as_it_is.colour_ceiling = None;
        let mut held = as_it_is.clone();
        held.plane.data.iter_mut().for_each(|v| *v = v.min(ceiling));

        let named = crate::dubois::Bands::ALL
            .map(|bands| SeparateParams { dubois: bands.params(), ..Default::default() });
        for sp in MODES.map(|mask| SeparateParams { mask, ..Default::default() }).into_iter().chain(named) {
            let mask = sp.mask;
            let sep = separate(&mosaic, &sp).unwrap();
            let plain = separate(&as_it_is, &sp).unwrap();
            let whole = separate(&held, &sp).unwrap();
            assert_eq!(sep.lum.data, plain.lum.data, "{mask:?}: luminance");
            // Dubois and Off: the patch at the seam is a window in the
            // tile on either side of it, the speck one more where it is
            // too far from the patch to share its window, and the corner
            // is the fourth. Adaptive: of the six tiles, the two at the
            // seam, the one with the corner and its neighbour, whose
            // margin reaches the corner.
            let windows = chroma_below(&mosaic, ceiling, phase, &sp, &mut plain.clone());
            assert_eq!(windows, 4, "{mask:?}");
            if mask != MaskMode::Adaptive {
                // What is estimated again is a small part of the frame.
                let margin = tile_margin(mask);
                let (cw, ch) = (w.div_ceil(margin), h.div_ceil(margin));
                let mut cells = vec![false; cw * ch];
                for (i, v) in mosaic.plane.data.iter().enumerate() {
                    if *v > ceiling {
                        cells[(i / w / margin) * cw + (i % w) / margin] = true;
                    }
                }
                let again: usize = below_rects(&cells, cw, ch, margin, w, h).iter().map(|r| r.w * r.h).sum();
                assert!(again * 4 < w * h, "{mask:?}: {again} of {}", w * h);
            }
            if mask == MaskMode::Adaptive {
                let worst = |a: &Plane, b: &Plane| {
                    a.data.iter().zip(&b.data).map(|(a, b)| (a - b).abs()).fold(0.0f64, f64::max)
                };
                let (d1, d2) = (worst(&sep.c1, &whole.c1), worst(&sep.c2, &whole.c2));
                assert!(d1 < 1e-3 && d2 < 1e-3, "{mask:?}: {d1} {d2}");
            } else {
                assert!(sep.c1.data == whole.c1.data, "{mask:?}: C1 is not the held mosaic's");
                assert!(sep.c2.data == whole.c2.data, "{mask:?}: C2 is not the held mosaic's");
            }
            // And it is not the chrominance of the mosaic as it is.
            assert!(sep.c1.data != plain.c1.data, "{mask:?}");
        }
    }

    /// The cover of a grid holds every set cell and stays inside the
    /// grid. No cell set gives nothing, one cell gives that cell, a full
    /// grid gives the grid once, and two specks far apart stay two.
    #[test]
    fn the_cover_holds_every_set_cell() {
        let (w, h) = (16usize, 16usize);
        let grid = |set: &dyn Fn(usize, usize) -> bool| -> Vec<bool> {
            (0..w * h).map(|i| set(i % w, i / w)).collect()
        };
        assert!(cover(&grid(&|_, _| false), w, h).is_empty());
        assert_eq!(cover(&grid(&|x, y| (x, y) == (5, 9)), w, h), vec![(5, 9, 6, 10)]);
        assert_eq!(cover(&grid(&|_, _| true), w, h), vec![(0, 0, w, h)]);
        let mut two = cover(&grid(&|x, y| (x, y) == (0, 0) || (x, y) == (15, 15)), w, h);
        two.sort();
        assert_eq!(two, vec![(0, 0, 1, 1), (15, 15, 16, 16)]);
        // A disc is one rectangle, not a rectangle a row.
        let disc = grid(&|x, y| (x as i32 - 8).pow(2) + (y as i32 - 7).pow(2) <= 25);
        assert_eq!(cover(&disc, w, h), vec![(3, 2, 14, 13)]);

        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..200 {
            // From a few specks to most of the grid, on grids of any shape.
            let (w, h) = (1 + (next() % 16) as usize, 1 + (next() % 16) as usize);
            let share = [2u64, 10, 40, 90][round % 4];
            let cells: Vec<bool> = (0..w * h).map(|_| next() % 100 < share).collect();
            let rects = cover(&cells, w, h);
            let runs = (0..h)
                .map(|y| (0..w).filter(|&x| cells[y * w + x] && (x == 0 || !cells[y * w + x - 1])).count())
                .sum::<usize>();
            assert!(rects.len() <= runs, "round {round}");
            for &(x0, y0, x1, y1) in &rects {
                assert!(x0 < x1 && x1 <= w && y0 < y1 && y1 <= h, "round {round}: {:?}", (x0, y0, x1, y1));
            }
            for (i, _) in cells.iter().enumerate().filter(|(_, &c)| c) {
                let (x, y) = (i % w, i / w);
                let held =
                    rects.iter().any(|&(x0, y0, x1, y1)| (x0..x1).contains(&x) && (y0..y1).contains(&y));
                assert!(held, "round {round}: cell ({x}, {y}) is in no rectangle");
            }
        }
    }

    /// Whatever lies within a margin of a cell with a photosite above the
    /// ceiling is inside a rectangle that is estimated again. A rectangle
    /// starts on a multiple of the margin, lies in the frame and in one
    /// tile. Both margins, on a frame that is odd on both sides and ends
    /// in part of a cell and part of a tile.
    #[test]
    fn what_is_estimated_again_holds_a_margin_around_every_photosite_above() {
        let (w, h) = (2 * TILE + 333, TILE + 77);
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for margin in [tile_margin(MaskMode::Dubois), tile_margin(MaskMode::Off)] {
            let (cw, ch) = (w.div_ceil(margin), h.div_ceil(margin));
            for share in [1u64, 5, 30] {
                let mut cells: Vec<bool> = (0..cw * ch).map(|_| next() % 100 < share).collect();
                // The last cell of the frame, which is cut on both sides.
                cells[cw * ch - 1] = true;
                let rects = below_rects(&cells, cw, ch, margin, w, h);
                for r in &rects {
                    assert!(r.x % margin == 0 && r.y % margin == 0, "{r:?}");
                    assert!(r.w > 0 && r.h > 0 && r.x + r.w <= w && r.y + r.h <= h, "{r:?}");
                    assert_eq!(
                        (r.x / TILE, r.y / TILE),
                        ((r.x + r.w - 1) / TILE, (r.y + r.h - 1) / TILE),
                        "{r:?}"
                    );
                }
                let mut held = vec![false; w * h];
                for r in &rects {
                    for y in r.y..r.y + r.h {
                        held[y * w + r.x..y * w + r.x + r.w].fill(true);
                    }
                }
                for (i, _) in cells.iter().enumerate().filter(|(_, &c)| c) {
                    let (cx, cy) = (i % cw, i / cw);
                    let (x0, y0) =
                        ((cx * margin).saturating_sub(margin), (cy * margin).saturating_sub(margin));
                    let (x1, y1) = (((cx + 2) * margin).min(w), ((cy + 2) * margin).min(h));
                    for y in y0..y1 {
                        assert!(
                            held[y * w + x0..y * w + x1].iter().all(|&v| v),
                            "margin {margin}: row {y} at cell ({cx}, {cy})"
                        );
                    }
                }
                // With few cells set, most of the frame is left as it is.
                if share == 1 {
                    let again = held.iter().filter(|&&v| v).count();
                    assert!(again * 2 < w * h, "margin {margin}: {again} of {}", w * h);
                }
            }
        }
    }

    /// A mosaic with nothing above its ceiling separates as one without a
    /// ceiling, to the bit: the second estimate does not run.
    #[test]
    fn a_mosaic_below_its_ceiling_is_separated_once() {
        let (w, h) = (160usize, 96usize);
        let phase = BayerPhase::BGGR;
        let plane = mosaic_of(phase, w, h, |x, y| {
            let v = 0.2 + 0.5 * (x as f64 / w as f64);
            (v, 0.9 * v + 0.1 * (y as f64 / h as f64), 0.4)
        });
        let raw: Vec<u16> = plane.data.iter().map(|v| (v * 1000.0) as u16).collect();
        let p = crate::ingest::IngestParams { wb: crate::ingest::WhiteBalance::None, ..Default::default() };
        let mosaic = crate::ingest::ingest(&raw_frame(w, h, phase, raw), &p).unwrap();
        assert_eq!(mosaic.report.above_ceiling, 0);
        let mut as_it_is = mosaic.clone();
        as_it_is.colour_ceiling = None;
        for mask in MODES {
            let sp = SeparateParams { mask, ..Default::default() };
            let (a, b) = (separate(&mosaic, &sp).unwrap(), separate(&as_it_is, &sp).unwrap());
            assert!(a.lum.data == b.lum.data && a.c1.data == b.c1.data && a.c2.data == b.c2.data, "{mask:?}");
            assert_eq!(chroma_below(&mosaic, mosaic.colour_ceiling.unwrap(), phase, &sp, &mut a.clone()), 0);
        }
    }

    /// A frame wider and taller than one tile of the first separation, odd
    /// on both sides. Dubois with each named set of bands and Off, every
    /// phase: the tiled separation matches a separation of the whole
    /// mosaic, to the bit, so no set leaves a seam where two tiles meet.
    /// The last tile is a strip past the margin, so it is not inside the
    /// first window.
    #[test]
    fn the_first_separation_matches_the_whole_mosaic_to_the_bit() {
        use crate::ingest::{ingest, IngestParams, WhiteBalance};

        let (w, h) = (FIRST_TILE + 129, FIRST_TILE + 155);
        assert!(w > FIRST_TILE + tile_margin(MaskMode::Off) && h > FIRST_TILE + tile_margin(MaskMode::Off));
        assert!(w % 2 == 1 && h % 2 == 1);
        let differ = |what: &str, phase: BayerPhase, sp: &SeparateParams, a: &[f64], b: &[f64]| {
            let set = crate::dubois::Bands::of(&sp.dubois).map(|b| b.name()).unwrap_or("unnamed");
            assert_eq!(a.len(), b.len(), "{phase} {:?} {set} {what}", sp.mask);
            if let Some(i) = a.iter().zip(b).position(|(a, b)| a != b) {
                panic!("{phase} {:?} {set} {what} at {i}: {} vs {}", sp.mask, a[i], b[i]);
            }
        };
        let mut sets: Vec<SeparateParams> = crate::dubois::Bands::ALL
            .into_iter()
            .map(|bands| SeparateParams { dubois: bands.params(), ..SeparateParams::default() })
            .collect();
        sets.push(SeparateParams { mask: MaskMode::Off, ..SeparateParams::default() });
        assert_eq!(sets[0].mask, MaskMode::Dubois);
        for phase in BayerPhase::ALL {
            let raw: Vec<u16> = (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w, i / w);
                    let wave = 0.5 + 0.5 * ((x as f64 * 0.037).sin() * (y as f64 * 0.021).cos());
                    let level = match phase.color_at(x, y) {
                        Color::R => 80.0 + 400.0 * wave,
                        Color::G => 200.0 + 500.0 * wave,
                        Color::B => 40.0 + 300.0 * (1.0 - wave),
                    };
                    level as u16
                })
                .collect();
            let p = IngestParams { wb: WhiteBalance::None, ..IngestParams::default() };
            let mut mosaic = ingest(&raw_frame(w, h, phase, raw), &p).unwrap();
            mosaic.colour_ceiling = None;
            assert_eq!((mosaic.plane.width, mosaic.plane.height), (w, h));
            for sp in &sets {
                let tiled = separate(&mosaic, sp).unwrap();
                let whole = separate_linear(&mosaic, phase, sp);
                differ("C1", phase, sp, &tiled.c1.data, &whole.c1.data);
                differ("C2", phase, sp, &tiled.c2.data, &whole.c2.data);
                differ("luminance", phase, sp, &tiled.lum.data, &whole.lum.data);
            }
            // The named sets are not one: the test would pass on either of them twice.
            let first = separate(&mosaic, &sets[0]).unwrap();
            let second = separate(&mosaic, &sets[1]).unwrap();
            assert!(first.c1.data != second.c1.data, "{phase}: the two named sets give one C1");
        }
    }

    /// A neutral low-frequency ramp is luminance only and must pass untouched.
    #[test]
    fn neutral_ramp_is_preserved() {
        let (w, h) = (256, 128);
        let k = LowpassSpec::default().kernel();
        let m = mosaic_of(BayerPhase::RGGB, w, h, |x, _| {
            let v = 0.2 + 0.6 * (x as f64 / w as f64);
            (v, v, v)
        });
        let (c1, mut c2, c2b) = chroma_estimates(&m, BayerPhase::RGGB, &k);
        average_in_place(&mut c2, &c2b);
        let lum = luminance(&m, BayerPhase::RGGB, &c1, &c2);
        for y in 40..h - 40 {
            for x in 40..w - 40 {
                assert!((lum.at(x, y) - m.at(x, y)).abs() < 1e-9);
            }
        }
    }

    fn mosaic_full(w: usize, h: usize, rgb: impl FnMut(usize, usize) -> (f64, f64, f64)) -> Mosaic {
        use crate::ingest::{CameraInfo, IngestReport, NoiseModel};
        let phase = BayerPhase::RGGB;
        Mosaic {
            plane: mosaic_of(phase, w, h, rgb),
            phase: Some(phase),
            saturated: vec![0; w * h],
            colour_ceiling: None,
            noise: NoiseModel { a: 0.02, b: 0.002 },
            wb: [1.8, 1.0, 1.5],
            orientation: 1,
            camera: CameraInfo {
                make: String::new(),
                model: String::new(),
                clean_make: String::new(),
                clean_model: String::new(),
                bits: 16,
                exposure: Default::default(),
            },
            xyz_to_cam: None,
            report: IngestReport {
                crop: crate::decode::Rect { x: 0, y: 0, w, h },
                saturated_raw: 0,
                saturated_dilated: 0,
                colour_ceiling: None,
                above_ceiling: 0,
                defects: 0,
                defects_repaired: false,
                defect_hot_rows: vec![],
                min_norm: 0.0,
                max_norm: 1.0,
                wb: [1.8, 1.0, 1.5],
                wb_source: "exact".into(),
            },
        }
    }

    fn chroma_rms(sep: &Separation) -> f64 {
        let n = sep.c1.data.len() as f64;
        let s: f64 = sep.c1.data.iter().chain(&sep.c2.data).map(|v| v * v).sum();
        (s / (2.0 * n)).sqrt()
    }

    /// Off, the gate leaves the separation as it is. On, a noisy neutral
    /// field loses chroma mottle and the luminance stays; a colour edge
    /// keeps its chrominance.
    #[test]
    fn chroma_noise_gate_takes_mottle_and_leaves_a_colour_edge() {
        let (w, h) = (128, 96);
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            ((seed >> 11) as f64 / ((1u64 << 53) as f64) - 0.5) * 0.08
        };
        let noisy = mosaic_full(w, h, |_, _| {
            let n = noise();
            (0.25 + n, 0.25 + noise(), 0.25 + noise())
        });
        let plain = separate(&noisy, &SeparateParams::default()).unwrap();
        let gated =
            separate(&noisy, &SeparateParams { chroma_noise: true, ..SeparateParams::default() }).unwrap();
        assert_eq!(plain.lum.data, gated.lum.data);
        assert!(
            chroma_rms(&gated) < 0.6 * chroma_rms(&plain),
            "{} vs {}",
            chroma_rms(&gated),
            chroma_rms(&plain)
        );

        let edge = mosaic_full(w, h, |x, _| if x < w / 2 { (0.7, 0.2, 0.15) } else { (0.15, 0.2, 0.7) });
        let plain = separate(&edge, &SeparateParams::default()).unwrap();
        let gated =
            separate(&edge, &SeparateParams { chroma_noise: true, ..SeparateParams::default() }).unwrap();
        let mut kept = 0.0;
        let mut all = 0.0;
        for y in 24..h - 24 {
            for x in 24..w - 24 {
                kept += gated.c2.at(x, y).abs();
                all += plain.c2.at(x, y).abs();
            }
        }
        assert!(kept > 0.85 * all, "colour edge lost chroma: {kept} of {all}");

        // A coloured field keeps its colour; the mottle on it goes.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            ((seed >> 11) as f64 / ((1u64 << 53) as f64) - 0.5) * 0.08
        };
        let tinted = mosaic_full(w, h, |_, _| (0.55 + noise(), 0.22 + noise(), 0.18 + noise()));
        let plain = separate(&tinted, &SeparateParams::default()).unwrap();
        let gated =
            separate(&tinted, &SeparateParams { chroma_noise: true, ..SeparateParams::default() }).unwrap();
        assert_eq!(plain.lum.data, gated.lum.data);
        let mean = |p: &Plane| p.data.iter().sum::<f64>() / p.data.len() as f64;
        let rms_about = |p: &Plane, m: f64| {
            (p.data.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / p.data.len() as f64).sqrt()
        };
        let (m1, m2) = (mean(&plain.c1), mean(&plain.c2));
        assert!((mean(&gated.c1) - m1).abs() < 0.15 * m1.abs().max(1e-3), "C1 colour moved");
        assert!((mean(&gated.c2) - m2).abs() < 0.15 * m2.abs().max(1e-3), "C2 colour moved");
        let chroma_len = |a: &Plane, b: &Plane| {
            (a.data.iter().zip(&b.data).map(|(x, y)| x * x + y * y).sum::<f64>() / a.data.len() as f64).sqrt()
        };
        let sat_plain = chroma_len(&plain.c1, &plain.c2);
        let sat_gated = chroma_len(&gated.c1, &gated.c2);
        assert!(sat_gated > 0.95 * sat_plain, "saturation fell: {sat_gated} of {sat_plain}");
        assert!(rms_about(&gated.c1, mean(&gated.c1)) < 0.7 * rms_about(&plain.c1, m1), "C1 mottle stayed");
        assert!(rms_about(&gated.c2, mean(&gated.c2)) < 0.7 * rms_about(&plain.c2, m2), "C2 mottle stayed");
    }
}
