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
    Ok(sep)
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
        rgb: impl Fn(usize, usize) -> (f64, f64, f64),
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
}
