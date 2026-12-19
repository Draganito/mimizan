//! The width of the bands, read from the mosaic.
//!
//! [`crate::dubois::Bands::Auto`] does not name a set: it reads the noise
//! of the mosaic and the power around the carrier of C1, says what of
//! that power is luminance and what colour, and takes of the two sets a
//! development can name, pixel-sharp and open, the one that costs the
//! luminance the less. The example `mosaic_breite` is this module on
//! pixel-shift series and on the collections, and has the figures.
//!
//! The mosaic is taken in blocks of [`BLOCK`] px at a step of [`STEP`]
//! under a Hann window, the means of the four photosites of the cell
//! taken out. A block that holds a saturated photosite is left out.
//!
//! The noise. The power of a block's spectrum is folded into squares of
//! two bins a side, and its floor is the power of a bin in the square
//! that 5 % of them lie below. The blocks are sorted by their level into
//! 16 groups, and each gives the floor 5 % of its blocks lie below, as
//! the variance a mosaic of nothing but noise would read it from. Noise
//! does not fall as the level rises and grows at most as the level does,
//! so every group bounds the noise of a block at any level, and of the
//! bounds the fourth from below is taken.
//!
//! The corner. The power of a block around the carrier of C1, (½, ½), by
//! how far from it across and down, as far as the frequency 0: the
//! whole spectrum, folded on that carrier. The blocks are meaned with
//! the weight the sRGB curve gives their level.
//!
//! The split ([`split`]). What stands at an offset from the carrier,
//! once the noise is out of it, is luminance or colour, and the mosaic
//! does not say which. Luminance falls with the distance from the
//! frequency 0 and colour with the distance from its carrier, so each
//! is read where it stands alone and carried on as a power of its
//! distance:
//!
//! - the luminance from a patch on the diagonal nearer 0 than any
//!   carrier, [`LUM`] bins from the carrier of C1 each way and no more
//!   than [`LUM_OFF`] apart;
//! - the colour from what the luminance leaves [`NEAR`] bins from the
//!   carrier of C1, on its own for the two strips of [`AXIS`] + 1 bins
//!   that run from that carrier to the carriers of C2 and for what lies
//!   between them. On a strip the copy of C2 at its far end falls
//!   towards the carrier of C1 as well, and is read [`NEAR`] bins from
//!   its own carrier and added.
//!
//! Colour is what both allow: no more than its power law, and no more
//! than the luminance law leaves. What neither law accounts for is
//! luminance as far as [`LUM_OVER`] times its law, and colour past
//! that. A regular pattern that stands out of both laws is luminance by
//! that, and the pixel-sharp set keeps it. Behind a lens that does not
//! resolve the corner the luminance law leaves next to nothing there,
//! and the colour, which falls as the lens does and not as a power,
//! stands far over both: it is not luminance.
//!
//! The cost. A set's C1 band has a response H around the carrier, the
//! product of its two kernels, meaned over the two ways the band can be
//! turned. The luminance it takes, Σ H²·luminance, is lost, and the
//! colour and the noise it leaves, Σ (1 − H)²·(colour + noise), stay in
//! the luminance. The set with the lesser sum is taken.
//!
//! What the cost does not see. The two sets differ in how soon the ring
//! of a C2 copy opens as well, and the C2 band is not in the cost. With
//! the luminance and the colour of the corner known from the picture
//! the mosaic was made of, this cost comes to within 0.01 to 0.10 dB
//! of the better set of every picture in the mean of a collection, and
//! no nearer. A mosaic that is fine structure all over reads some of it
//! as noise and opens where it should not.

use crate::dubois::DuboisParams;
use crate::filter::LowpassSpec;
use crate::ingest::Mosaic;
use crate::synth::Rng;
use rayon::prelude::*;
use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use serde::Serialize;
use std::sync::OnceLock;

/// The side of a block, px.
pub const BLOCK: usize = 64;
/// The step from one block to the next, px.
pub const STEP: usize = 32;
/// The spectrum of a block is folded onto one quadrant, in squares of two
/// bins a side: `FOLD`×`FOLD` of them, 1/32 c/px each.
const FOLD: usize = 16;
/// The groups the blocks are sorted into by their level.
const LEVELS: usize = 16;
/// The part of the blocks of a level that is taken to have no structure.
const FLAT: f64 = 0.05;
/// Of the bounds the levels set to the noise of a block, this many of
/// the lowest are set aside: a level that is clipped reads too little.
const TRIM: usize = 3;
/// The offsets from the carrier of C1, across and down, of the patch the
/// luminance is read from: 0.09 to 0.25 c/px from the frequency 0 each
/// way, farther from every carrier than from 0.
pub const LUM: std::ops::RangeInclusive<usize> = 16..=26;
/// How far apart the two offsets of a bin of that patch may be: it lies
/// on the diagonal, off the axes the copies of C2 stand on.
pub const LUM_OFF: usize = 5;
/// How many times its law luminance may stand at an offset: a regular
/// pattern stands out of the law, and where the law leaves next to
/// nothing, behind a lens that does not resolve the corner, what stands
/// there is not luminance.
pub const LUM_OVER: f64 = 50.0;
/// The offsets from a carrier its colour is read at: 0.03 to 0.125 c/px,
/// past the peak of the carrier and before the luminance.
pub const NEAR: std::ops::RangeInclusive<usize> = 2..=8;
/// The strips from the carrier of C1 to the carriers of C2 are the
/// offsets up to this across them.
pub const AXIS: usize = 1;
/// Offsets from the carrier of C1 the corner is kept for: bins of
/// 1/[`BLOCK`] c/px, as far as the frequency 0.
pub const REACH: usize = BLOCK / 2;

/// Blocks across `len` pixels; none if not one fits.
pub fn cells(len: usize) -> usize {
    if len < BLOCK {
        0
    } else {
        (len - BLOCK) / STEP + 1
    }
}

fn fft2(fft: &dyn rustfft::Fft<f64>, data: &mut [Complex<f64>], n: usize) {
    let mut scratch = vec![Complex::new(0.0, 0.0); fft.get_inplace_scratch_len()];
    for y in 0..n {
        fft.process_with_scratch(&mut data[y * n..(y + 1) * n], &mut scratch);
    }
    let mut col = vec![Complex::new(0.0, 0.0); n];
    for x in 0..n {
        for y in 0..n {
            col[y] = data[y * n + x];
        }
        fft.process_with_scratch(&mut col, &mut scratch);
        for y in 0..n {
            data[y * n + x] = col[y];
        }
    }
}

fn hann() -> Vec<f64> {
    (0..BLOCK).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / BLOCK as f64).cos()).collect()
}

/// `q` of the way through `v`, which is sorted.
fn quantile(v: &[f64], q: f64) -> f64 {
    let at = q * (v.len() - 1) as f64;
    let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
    v[lo] + (v[hi] - v[lo]) * (at - lo as f64)
}

/// The floor of the spectrum of a block: its power is folded into squares
/// of two bins a side, and the floor is the power of a bin in the square
/// that 5 % of the squares lie below.
fn floor_of(spectrum: &[Complex<f64>]) -> f64 {
    let mut fold = [(0.0f64, 0.0f64); FOLD * FOLD];
    let half = (BLOCK / 2) as isize;
    for dv in -half..half {
        for du in -half..half {
            let (iu, iv) = ((du.unsigned_abs() / 2).min(FOLD - 1), (dv.unsigned_abs() / 2).min(FOLD - 1));
            let at = dv.rem_euclid(BLOCK as isize) as usize * BLOCK + du.rem_euclid(BLOCK as isize) as usize;
            let square = &mut fold[iv * FOLD + iu];
            square.0 += spectrum[at].norm_sqr();
            square.1 += 1.0;
        }
    }
    let mut per: Vec<f64> = fold.iter().map(|(power, bins)| power / bins).collect();
    per.sort_by(f64::total_cmp);
    per[FOLD * FOLD / 20]
}

/// What the floors of the levels read of a mosaic that is nothing but
/// noise of variance 1: the floor of the flattest 5 % of the blocks as a
/// part of the power of a bin, and that power.
fn floor_of_noise() -> (f64, f64) {
    static FLOOR: OnceLock<(f64, f64)> = OnceLock::new();
    *FLOOR.get_or_init(|| {
        let fft = FftPlanner::<f64>::new().plan_fft_forward(BLOCK);
        let hann = hann();
        let power = hann.iter().map(|h| h * h).sum::<f64>().powi(2);
        let mut rng = Rng::new(0x0f10_0e55);
        let mut data = vec![Complex::new(0.0, 0.0); BLOCK * BLOCK];
        let mut floors: Vec<f64> = (0..4000)
            .map(|_| {
                let noise: Vec<f64> = (0..BLOCK * BLOCK).map(|_| rng.gaussian()).collect();
                let mut site = [0.0f64; 4];
                noise.iter().enumerate().for_each(|(i, v)| site[((i / BLOCK) & 1) * 2 + (i & 1)] += v);
                for (i, v) in noise.iter().enumerate() {
                    let m = site[((i / BLOCK) & 1) * 2 + (i & 1)] / (BLOCK * BLOCK / 4) as f64;
                    data[i] = Complex::new((v - m) * hann[i / BLOCK] * hann[i % BLOCK], 0.0);
                }
                fft2(fft.as_ref(), &mut data, BLOCK);
                floor_of(&data)
            })
            .collect();
        floors.sort_by(f64::total_cmp);
        (quantile(&floors, FLAT) / power, power)
    })
}

/// The slope of the sRGB curve at `v`, in steps of 0..255: what a
/// squared error in the mosaic's unit weighs in a picture.
fn srgb_slope(v: f64) -> f64 {
    let v = v.clamp(1e-6, 1.0);
    255.0 * if v <= 0.003_130_8 { 12.92 } else { 1.055 / 2.4 * v.powf(1.0 / 2.4 - 1.0) }
}

/// What the flattest blocks of every level read as the variance of the
/// noise: the level in the middle of the group, and the floor 5 % of its
/// blocks lie below. `blocks` are level and floor.
fn levels(mut blocks: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let (floor, power) = floor_of_noise();
    blocks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let groups = LEVELS.min(blocks.len() / 8).max(1);
    (0..groups)
        .map(|g| {
            let group = &blocks[g * blocks.len() / groups..(g + 1) * blocks.len() / groups];
            let mut floors: Vec<f64> = group.iter().map(|p| p.1).collect();
            floors.sort_by(f64::total_cmp);
            (group[group.len() / 2].0, quantile(&floors, FLAT) / floor / power)
        })
        .collect()
}

/// The variance of the noise at `level`: every group bounds it, by its
/// floor below its own level and by its floor times the ratio of the
/// levels above. The bound taken is the lowest but [`TRIM`].
fn noise_at(levels: &[(f64, f64)], level: f64) -> f64 {
    let mut bounds: Vec<f64> = levels.iter().map(|(l, v)| v * (level / l.max(1e-9)).max(1.0)).collect();
    bounds.sort_by(f64::total_cmp);
    bounds[TRIM.min(bounds.len() - 1)]
}

/// What a mosaic says of itself, the blocks weighed as the sRGB curve
/// weighs their level and meaned.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// The variance of the noise, in squared steps of 0..255.
    pub noise: f64,
    /// The power around the carrier of C1, a bin's worth of variance in
    /// the same unit: [`REACH`]×[`REACH`] offsets of a bin, by how far
    /// from the carrier down and then across.
    pub corner: Vec<f64>,
}

/// One row of blocks: level and floor of those without a saturated
/// photosite, and of those that are counted the weight and the corner
/// times it.
struct Row {
    blocks: Vec<(f64, f64)>,
    counted: Vec<f64>,
    corner: Vec<f64>,
}

/// The reading of `mosaic`. `counted` says, block by block and row by
/// row ([`cells`] across and down), which blocks the noise and the corner
/// are meaned over; without it, all. The levels the noise is bounded by
/// are those of every block. `None` if no block is counted.
pub fn read(mosaic: &Mosaic, counted: Option<&[bool]>) -> Option<Reading> {
    let m = &mosaic.plane;
    let (nx, ny) = (cells(m.width), cells(m.height));
    if nx * ny == 0 {
        return None;
    }
    let half = (BLOCK / 2) as isize;
    let fft = FftPlanner::<f64>::new().plan_fft_forward(BLOCK);
    let hann = hann();
    // A row of blocks at a time, and the rows summed in their order: the
    // reading does not hang on how many threads there are.
    let rows: Vec<Row> = (0..ny)
        .into_par_iter()
        .map_init(
            || vec![Complex::new(0.0, 0.0); BLOCK * BLOCK],
            |data, by| {
                let mut row =
                    Row { blocks: Vec::new(), counted: Vec::new(), corner: vec![0.0; REACH * REACH] };
                let y0 = by * STEP;
                for bx in 0..nx {
                    let x0 = bx * STEP;
                    let burnt = (0..BLOCK).any(|y| {
                        let at = (y0 + y) * m.width + x0;
                        mosaic.saturated[at..at + BLOCK].iter().any(|s| *s != 0)
                    });
                    if burnt {
                        continue;
                    }
                    let mut mean = [0.0f64; 4];
                    for y in 0..BLOCK {
                        for (x, v) in m.row(y0 + y)[x0..x0 + BLOCK].iter().enumerate() {
                            mean[((y0 + y) & 1) * 2 + ((x0 + x) & 1)] += v;
                        }
                    }
                    for v in &mut mean {
                        *v /= (BLOCK * BLOCK / 4) as f64;
                    }
                    for y in 0..BLOCK {
                        for (x, v) in m.row(y0 + y)[x0..x0 + BLOCK].iter().enumerate() {
                            let site = ((y0 + y) & 1) * 2 + ((x0 + x) & 1);
                            data[y * BLOCK + x] = Complex::new((v - mean[site]) * hann[y] * hann[x], 0.0);
                        }
                    }
                    fft2(fft.as_ref(), data, BLOCK);
                    let level = mean.iter().sum::<f64>() / 4.0;
                    row.blocks.push((level, floor_of(data)));
                    if counted.is_some_and(|c| !c[by * nx + bx]) {
                        continue;
                    }
                    let w = srgb_slope(level).powi(2);
                    row.counted.push(level);
                    for dv in -half..half {
                        for du in -half..half {
                            if du.unsigned_abs() < REACH && dv.unsigned_abs() < REACH {
                                let at = (dv + half).rem_euclid(BLOCK as isize) as usize * BLOCK
                                    + (du + half).rem_euclid(BLOCK as isize) as usize;
                                row.corner[dv.unsigned_abs() * REACH + du.unsigned_abs()] +=
                                    w * data[at].norm_sqr();
                            }
                        }
                    }
                }
                row
            },
        )
        .collect();
    let count = rows.iter().map(|r| r.counted.len()).sum::<usize>();
    if count == 0 {
        return None;
    }
    let levels = levels(rows.iter().flat_map(|r| r.blocks.iter().copied()).collect());
    let (_, power) = floor_of_noise();
    let mut reading = Reading { noise: 0.0, corner: vec![0.0; REACH * REACH] };
    for row in &rows {
        for level in &row.counted {
            reading.noise += srgb_slope(*level).powi(2) * noise_at(&levels, *level);
        }
        reading.corner.iter_mut().zip(&row.corner).for_each(|(c, p)| *c += p);
    }
    reading.noise /= count as f64;
    reading.corner.iter_mut().for_each(|c| *c /= count as f64 * power);
    Some(reading)
}

/// How many bins of the spectrum fold onto an offset: an offset of 0 is
/// one, any other the two of ±.
fn bins(du: usize, dv: usize) -> f64 {
    let one = |d: usize| if d == 0 { 1.0 } else { 2.0 };
    one(du) * one(dv)
}

/// A power of the distance, `exp(at)·distance^slope`, laid through
/// points of the logarithms of distance and power.
struct Law {
    at: f64,
    slope: f64,
}

impl Law {
    /// The law through `points`, which falls or is flat; `None` under
    /// three points.
    fn through(points: &[(f64, f64)]) -> Option<Law> {
        if points.len() < 3 {
            return None;
        }
        let n = points.len() as f64;
        let (sx, sy) = points.iter().fold((0.0, 0.0), |(sx, sy), (x, y)| (sx + x, sy + y));
        let (sxx, sxy) = points.iter().fold((0.0, 0.0), |(sxx, sxy), (x, y)| (sxx + x * x, sxy + x * y));
        let spread = n * sxx - sx * sx;
        let slope = if spread > 1e-12 { ((n * sxy - sx * sy) / spread).min(0.0) } else { 0.0 };
        Some(Law { at: (sy - slope * sx) / n, slope })
    }

    fn power(&self, distance: f64) -> f64 {
        (self.at + self.slope * distance.ln()).exp()
    }
}

/// The corner of a reading without its noise, as luminance and colour:
/// the two sum to what the corner holds over the noise, offset by offset
/// as [`Reading::corner`] has them.
#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub lum: Vec<f64>,
    pub colour: Vec<f64>,
}

/// What of the corner of `reading` is luminance and what colour. The
/// luminance is read on the diagonal near the frequency 0 and the
/// colour near its carriers, each is carried on as a power of its
/// distance, and colour is what both laws allow and what stands more
/// than [`LUM_OVER`] times over the luminance law; the module has it
/// in full.
pub fn split(reading: &Reading) -> Split {
    split_within(reading, LUM_OVER)
}

/// [`split`], with luminance no more than `over` times its law.
fn split_within(reading: &Reading, over: f64) -> Split {
    let block = BLOCK as f64;
    let from_zero = |du: usize, dv: usize| {
        let (u, v) = (0.5 - du as f64 / block, 0.5 - dv as f64 / block);
        (u * u + v * v).sqrt().max(1.0 / block)
    };
    let from_carrier = |du: usize, dv: usize| ((du * du + dv * dv) as f64).sqrt().max(0.5) / block;
    let offsets = || (0..REACH).flat_map(|dv| (0..REACH).map(move |du| (du, dv)));
    // A law through the offsets `within`, of `power` a bin at `distance`.
    let law = |within: &dyn Fn(usize, usize) -> bool,
               power: &dyn Fn(usize, usize) -> f64,
               distance: &dyn Fn(usize, usize) -> f64| {
        let points: Vec<(f64, f64)> = offsets()
            .filter(|(du, dv)| within(*du, *dv) && power(*du, *dv) > 0.0)
            .map(|(du, dv)| (distance(du, dv).ln(), power(du, dv).ln()))
            .collect();
        Law::through(&points)
    };

    let lum = law(
        &|du, dv| LUM.contains(&du) && LUM.contains(&dv) && du.abs_diff(dv) <= LUM_OFF,
        &|du, dv| reading.corner[dv * REACH + du] / bins(du, dv) - reading.noise,
        &from_zero,
    );
    // What the corner holds over the noise, and what the luminance law
    // leaves of it.
    let clean: Vec<f64> = offsets()
        .map(|(du, dv)| (reading.corner[dv * REACH + du] - reading.noise * bins(du, dv)).max(0.0))
        .collect();
    let rest: Vec<f64> = offsets()
        .zip(&clean)
        .map(|((du, dv), c)| {
            (c - lum.as_ref().map_or(0.0, |l| l.power(from_zero(du, dv)) * bins(du, dv))).max(0.0)
        })
        .collect();
    let left = |du: usize, dv: usize| rest[dv * REACH + du] / bins(du, dv);

    let mut colour = vec![0.0f64; REACH * REACH];
    let between = law(&|du, dv| du > AXIS && dv > AXIS && NEAR.contains(&du.max(dv)), &left, &from_carrier);
    // A strip runs along `du` if `across` is `dv`, and the other way.
    let strip = |down: bool| {
        let along = move |du: usize, dv: usize| if down { (dv, du) } else { (du, dv) };
        let c1 =
            law(&|du, dv| along(du, dv).1 <= AXIS && NEAR.contains(&along(du, dv).0), &left, &from_carrier);
        let to_c2 = move |du: usize, dv: usize| (REACH - along(du, dv).0) as f64 / block;
        let c2 = law(
            &|du, dv| along(du, dv).1 <= AXIS && NEAR.contains(&(REACH - along(du, dv).0)),
            &left,
            &to_c2,
        );
        move |du: usize, dv: usize| {
            c1.as_ref().map_or(0.0, |l| l.power(from_carrier(du, dv)))
                + c2.as_ref().map_or(0.0, |l| l.power(to_c2(du, dv)))
        }
    };
    let (across, down) = (strip(false), strip(true));
    for (du, dv) in offsets() {
        let at = dv * REACH + du;
        let law = match (du <= AXIS, dv <= AXIS) {
            // The carrier itself.
            (true, true) => f64::INFINITY,
            (false, true) => across(du, dv),
            (true, false) => down(du, dv),
            (false, false) => between.as_ref().map_or(0.0, |l| l.power(from_carrier(du, dv))),
        };
        colour[at] = (law * bins(du, dv)).min(rest[at]);
    }
    // What neither law accounts for is luminance as far as a pattern
    // stands out of its law, and colour past that.
    let lum: Vec<f64> = offsets()
        .zip(clean.iter().zip(&colour))
        .map(|((du, dv), (c, d))| {
            let law = lum.as_ref().map_or(0.0, |l| l.power(from_zero(du, dv)) * bins(du, dv));
            (c - d).min(over * law)
        })
        .collect();
    let colour = clean.iter().zip(&lum).map(|(c, l)| c - l).collect();
    Split { lum, colour }
}

/// One of the two sets, and what its C1 band does around the carrier.
#[derive(Clone, Debug)]
pub struct Set {
    pub name: &'static str,
    pub params: DuboisParams,
    /// What of the power at an offset the band takes and what it
    /// leaves, each meaned over its two turns.
    takes: Vec<f64>,
    leaves: Vec<f64>,
}

/// The response of a kernel at [`REACH`] offsets of a bin.
fn response(k: &[f64]) -> Vec<f64> {
    let m = (k.len() - 1) as f64 / 2.0;
    (0..REACH)
        .map(|d| {
            let f = d as f64 / BLOCK as f64;
            k.iter()
                .enumerate()
                .map(|(i, v)| v * (2.0 * std::f64::consts::PI * f * (i as f64 - m)).cos())
                .sum()
        })
        .collect()
}

impl Set {
    fn new(name: &'static str, params: DuboisParams) -> Set {
        let kernel = |cutoff: f64| {
            LowpassSpec { cutoff, transition: params.transition, attenuation_db: params.attenuation_db }
                .kernel()
        };
        let (narrow, wide) = (response(&kernel(params.c1_narrow)), response(&kernel(params.c1_wide)));
        let (mut takes, mut leaves) = (vec![0.0f64; REACH * REACH], vec![0.0f64; REACH * REACH]);
        for dv in 0..REACH {
            for du in 0..REACH {
                let h = [narrow[du] * wide[dv], wide[du] * narrow[dv]];
                takes[dv * REACH + du] = (h[0] * h[0] + h[1] * h[1]) / 2.0;
                leaves[dv * REACH + du] = ((1.0 - h[0]).powi(2) + (1.0 - h[1]).powi(2)) / 2.0;
            }
        }
        Set { name, params, takes, leaves }
    }

    /// What this set costs the luminance of a mosaic that reads `reading`
    /// and splits into `split`: the luminance its C1 band takes, and the
    /// colour and the noise it leaves.
    pub fn cost(&self, reading: &Reading, split: &Split) -> f64 {
        let taken: f64 = self.takes.iter().zip(&split.lum).map(|(t, l)| t * l).sum();
        let left: f64 = (0..REACH * REACH)
            .map(|at| self.leaves[at] * (split.colour[at] + reading.noise * bins(at % REACH, at / REACH)))
            .sum();
        taken + left
    }
}

/// The two sets the mosaic chooses between: `sharp` is
/// [`DuboisParams::pixel_sharp`] and `open` is [`DuboisParams::open`].
pub fn sets() -> &'static [Set] {
    static SETS: OnceLock<Vec<Set>> = OnceLock::new();
    SETS.get_or_init(|| {
        vec![Set::new("sharp", DuboisParams::pixel_sharp()), Set::new("open", DuboisParams::open())]
    })
}

/// The set that costs a mosaic of `reading` the less, by its place in
/// [`sets`]; the pixel-sharp one if they cost the same.
pub fn choice(reading: &Reading) -> usize {
    let (sets, split) = (sets(), split(reading));
    (0..sets.len())
        .min_by(|a, b| sets[*a].cost(reading, &split).total_cmp(&sets[*b].cost(reading, &split)))
        .unwrap_or(0)
}

/// The set chosen for a mosaic, as the description of its negative
/// carries it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Chosen {
    /// The name of the set: `sharp` or `open`.
    pub set: &'static str,
    /// The noise read, as a deviation in steps of 0..255 of an sRGB
    /// picture; 0 if the mosaic has no block to read.
    pub noise: f64,
    /// The bands and weights of the set.
    pub params: DuboisParams,
}

/// The set for `mosaic`: the one that costs the less by its reading, or
/// `sharp` if it is too small to read or burnt out all over.
pub fn choose(mosaic: &Mosaic) -> Chosen {
    let sets = sets();
    match read(mosaic, None) {
        Some(reading) => {
            let set = &sets[choice(&reading)];
            Chosen { set: set.name, noise: reading.noise.sqrt(), params: set.params }
        }
        None => Chosen { set: sets[0].name, noise: 0.0, params: sets[0].params },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfa::BayerPhase;
    use crate::dubois::Bands;
    use crate::ingest::NoiseModel;
    use crate::plane::Plane;
    use crate::synth::Rgb;

    /// An RGGB mosaic of `plane`.
    fn mosaic_of(plane: Plane) -> Mosaic {
        let mut mosaic =
            crate::kodak::mosaic_rgb(&Rgb::new(0, 0), BayerPhase::RGGB, NoiseModel::default(), "width")
                .mosaic;
        mosaic.saturated = vec![0u8; plane.width * plane.height];
        mosaic.plane = plane;
        mosaic
    }

    /// A grey field of `level` with noise of deviation `sigma`.
    fn field(side: usize, level: f64, sigma: f64, seed: u64) -> Plane {
        let mut rng = Rng::new(seed);
        Plane::from_vec(side, side, (0..side * side).map(|_| level + sigma * rng.gaussian()).collect())
    }

    /// The two sets are the ones a development can name, and both filter
    /// within the margin a tile of the separation has.
    #[test]
    fn the_sets_are_the_named_ones_and_stay_within_a_tile() {
        let sets = sets();
        assert_eq!(sets.len(), 2);
        assert_eq!((sets[0].name, sets[0].params), ("sharp", Bands::PixelSharp.params()));
        assert_eq!((sets[1].name, sets[1].params), ("open", Bands::Open.params()));
        let margin = crate::separate::tile_margin(crate::separate::MaskMode::Dubois);
        for set in sets {
            let p = &set.params;
            let taps = |cutoff: f64| {
                LowpassSpec { cutoff, transition: p.transition, attenuation_db: p.attenuation_db }
                    .kernel()
                    .len()
            };
            let band = [p.c1_narrow, p.c1_wide, p.c2_narrow, p.c2_wide, p.ring_wide, p.tensor_band]
                .map(taps)
                .into_iter()
                .max()
                .unwrap();
            // A band, and a Gaussian of radius 14 behind it.
            assert!(band / 2 + 14 < margin, "{}: {band} taps", set.name);
            assert!(!p.c2_first, "{}", set.name);
        }
        // The open band takes more at every offset and leaves less.
        let sum = |v: &[f64]| v.iter().sum::<f64>();
        assert!(sum(&sets[1].takes) > sum(&sets[0].takes));
        assert!(sum(&sets[1].leaves) < sum(&sets[0].leaves));
    }

    /// A field of nothing but noise reads that noise and takes the open
    /// set: there is no luminance in the corner to lose.
    #[test]
    fn noise_alone_is_read_and_takes_the_open_set() {
        let (level, sigma) = (0.2, 0.01);
        let mosaic = mosaic_of(field(512, level, sigma, 7));
        let reading = read(&mosaic, None).unwrap();
        let put_in = srgb_slope(level) * sigma;
        let read = reading.noise.sqrt();
        assert!((read / put_in - 1.0).abs() < 0.1, "read {read}, put in {put_in}");
        let chosen = choose(&mosaic);
        assert_eq!(chosen.set, "open");
        assert_eq!(chosen.params, DuboisParams::open());
        assert!((chosen.noise - read).abs() < 1e-12);
    }

    /// A grey picture of fine structure without noise keeps the
    /// pixel-sharp set: what stands in the corner is luminance. The same
    /// picture under heavy noise does not.
    #[test]
    fn a_sharp_picture_without_noise_keeps_the_pixel_sharp_set() {
        let side = 512;
        // Diagonal stripes of 3 px under a slow ramp: luminance in the
        // corner of the spectrum, and every level a flat part beside it.
        let clean = Plane::from_vec(
            side,
            side,
            (0..side * side)
                .map(|i| {
                    let (x, y) = (i % side, i / side);
                    let ramp = 0.1 + 0.4 * y as f64 / side as f64;
                    if x < side / 2 && (x + y) / 3 % 2 == 0 {
                        ramp * 1.5
                    } else {
                        ramp
                    }
                })
                .collect(),
        );
        let quiet = choose(&mosaic_of(clean.clone()));
        assert_eq!(quiet.set, "sharp");
        assert!(quiet.noise < 0.05, "{}", quiet.noise);
        let mut rng = Rng::new(11);
        let mut loud = clean;
        loud.data.iter_mut().for_each(|v| *v += 0.03 * rng.gaussian());
        let loud = choose(&mosaic_of(loud));
        assert_eq!(loud.set, "open");
        assert!(loud.noise > 1.0, "{}", loud.noise);
    }

    /// A picture drawn with `detail` of unit deviation: as fine luminance
    /// if `grey`, else as a fine turn between green and magenta under a
    /// luminance that is smooth. RGGB.
    fn drawn(side: usize, grey: bool) -> Plane {
        // Noise behind a Gaussian of 1.2 px: past the pixel-sharp band
        // of C1 and within the open one.
        let mut rng = Rng::new(23);
        let white = Plane::from_vec(side, side, (0..side * side).map(|_| rng.gaussian()).collect());
        let detail = crate::usm::gaussian_blur(&white, 1.2);
        Plane::from_vec(
            side,
            side,
            (0..side * side)
                .map(|i| {
                    let (x, y) = (i % side, i / side);
                    let smooth = 0.3 + 0.1 * (x as f64 / 90.0).sin() * (y as f64 / 70.0).cos();
                    let d = 0.2 * detail.data[i];
                    let green = (x + y) % 2 == 1;
                    match (grey, green) {
                        (true, _) => smooth + d,
                        (false, true) => smooth + d,
                        (false, false) => smooth - d,
                    }
                })
                .collect(),
        )
    }

    /// Fine colour under a smooth luminance, without noise, takes the
    /// open set, and the same detail as luminance keeps the pixel-sharp
    /// one: the split tells the two apart.
    #[test]
    fn fine_colour_opens_the_bands_and_fine_luminance_does_not() {
        let side = 512;
        let (colour, grey) = (mosaic_of(drawn(side, false)), mosaic_of(drawn(side, true)));
        assert_eq!(choose(&colour).set, "open");
        assert_eq!(choose(&grey).set, "sharp");

        // Where the two sets differ, the one is colour and the other
        // luminance for the most part.
        let differ: Vec<f64> =
            sets()[1].takes.iter().zip(&sets()[0].takes).map(|(open, sharp)| open - sharp).collect();
        let part = |mosaic: &Mosaic| {
            let reading = read(mosaic, None).unwrap();
            let split = split(&reading);
            for ((l, d), c) in split.lum.iter().zip(&split.colour).zip(&reading.corner) {
                assert!(*l >= 0.0 && *d >= 0.0 && l + d <= c.max(0.0) + 1e-9);
            }
            let of = |v: &[f64]| v.iter().zip(&differ).map(|(v, w)| v * w).sum::<f64>();
            of(&split.colour) / (of(&split.colour) + of(&split.lum))
        };
        let (of_colour, of_grey) = (part(&colour), part(&grey));
        assert!(of_colour > 0.8, "{of_colour}");
        assert!(of_grey < 0.2, "{of_grey}");
    }

    /// A picture behind a lens that does not resolve the corner, with
    /// colour that does not fall as a power of the distance: it stands
    /// out of its law halfway down. The luminance law leaves next to
    /// nothing there, so what stands out is colour, and would be
    /// luminance were the law not to bound it.
    #[test]
    fn what_stands_far_over_the_luminance_law_is_colour() {
        let side = 512;
        let mut rng = Rng::new(31);
        let mut white = || Plane::from_vec(side, side, (0..side * side).map(|_| rng.gaussian()).collect());
        // Luminance of the same variance in every octave, behind a lens
        // of 1 px, and a turn between green and magenta behind 2 px.
        let mut lum = vec![0.0f64; side * side];
        for octave in 0..4 {
            let sigma = f64::from(1 << octave);
            let part = crate::usm::gaussian_blur(&white(), sigma);
            lum.iter_mut().zip(&part.data).for_each(|(s, p)| *s += sigma * p);
        }
        let turn = crate::usm::gaussian_blur(&white(), 2.0);
        let mosaic = mosaic_of(Plane::from_vec(
            side,
            side,
            (0..side * side)
                .map(|i| {
                    let green = (i % side + i / side) % 2 == 1;
                    let d = 0.5 * turn.data[i];
                    0.4 + 0.08 * lum[i] + if green { d } else { -d }
                })
                .collect(),
        ));
        let reading = read(&mosaic, None).unwrap();
        let differ: Vec<f64> =
            sets()[1].takes.iter().zip(&sets()[0].takes).map(|(open, sharp)| open - sharp).collect();
        let part = |split: &Split| {
            let of = |v: &[f64]| v.iter().zip(&differ).map(|(v, w)| v * w).sum::<f64>();
            of(&split.lum) / (of(&split.colour) + of(&split.lum))
        };
        let (bound, free) = (part(&split(&reading)), part(&split_within(&reading, f64::INFINITY)));
        assert!(bound < 0.02 && free > 0.08, "{bound} {free}");
        assert_eq!(choose(&mosaic).set, "open");
    }

    /// A mosaic too small for a block, or burnt out all over, has no
    /// reading and keeps the pixel-sharp set; burnt-out blocks are left
    /// out of the reading of the rest.
    #[test]
    fn what_cannot_be_read_keeps_the_pixel_sharp_set() {
        let small = mosaic_of(field(BLOCK - 2, 0.2, 0.01, 1));
        assert_eq!(read(&small, None), None);
        assert_eq!((choose(&small).set, choose(&small).noise), ("sharp", 0.0));

        let mut burnt = mosaic_of(field(256, 0.2, 0.01, 2));
        burnt.saturated.fill(1);
        assert_eq!(read(&burnt, None), None);
        assert_eq!(choose(&burnt).set, "sharp");

        // The right half burnt out and flat, as a clipped sky is: its
        // blocks would read no noise at all.
        let mut half = mosaic_of(field(512, 0.2, 0.01, 3));
        let whole = read(&half, None).unwrap();
        for y in 0..512 {
            for x in 256..512 {
                half.plane.set(x, y, 1.0);
                half.saturated[y * 512 + x] = 1;
            }
        }
        let left = read(&half, None).unwrap();
        assert!((left.noise / whole.noise - 1.0).abs() < 0.1, "{} {}", left.noise, whole.noise);
    }

    /// The blocks that are counted are the ones named, and the reading is
    /// the same however many threads read it.
    #[test]
    fn the_reading_is_of_the_blocks_counted_and_not_of_the_threads() {
        let mut plane = field(320, 0.2, 0.01, 5);
        let loud = field(320, 0.2, 0.05, 6);
        for y in 0..320 {
            for x in 160..320 {
                plane.set(x, y, loud.at(x, y));
            }
        }
        let mosaic = mosaic_of(plane);
        let n = cells(320);
        // The blocks that lie in the quiet half.
        let quiet: Vec<bool> = (0..n * n).map(|b| (b % n) * STEP + BLOCK <= 160).collect();
        let (all, part) = (read(&mosaic, None).unwrap(), read(&mosaic, Some(&quiet)).unwrap());
        assert!(part.corner.iter().sum::<f64>() < 0.2 * all.corner.iter().sum::<f64>());
        assert_eq!(read(&mosaic, Some(&vec![false; n * n])), None);
        let one = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        assert_eq!(one.install(|| read(&mosaic, None)).unwrap(), all);
    }
}
