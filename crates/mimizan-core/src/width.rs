//! The width of the bands, read from the mosaic.
//!
//! [`crate::dubois::Bands::Auto`] does not name a set: it reads the noise
//! of the mosaic and the power around the carrier of C1, and takes from a
//! ladder of ten sets the one the two say costs the luminance the least.
//! The example `mosaic_breite` is this module on pixel-shift series and
//! on the collections, and has the figures.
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
//! how far from it across and down. The blocks are meaned with the
//! weight the sRGB curve gives their level.
//!
//! The cost. A set's C1 band has a response H around the carrier, the
//! product of its two kernels, meaned over the two ways the band can be
//! turned. It takes Σ H²·corner. Of that, noise·Σ H² is noise; the rest
//! was luminance, and [`LOST`] of it counts as lost. What the band does
//! not take of the noise, noise·Σ (1 − H)², stays in the luminance.
//!
//! What the cost does not see. From the set `w4` on the C1 band reaches
//! to where the band of C2 lies. Estimated side by side, the two took
//! what lies in both out of the luminance twice, and beside a bright
//! edge it then held fine stripes of two pixels: on 0.07 and 0.14 % of
//! the frame of one of eight files of Nikon cameras. So the sets `w2`
//! to `w9` take C2 out of the mosaic before C1 is estimated
//! ([`DuboisParams::c2_first`]), and that file has them on 0.001 and
//! 0.002 % (`mosaic_breite --raw`). What stays: the widest sets soften
//! a bright edge and leave dark spots in its corners, and a faint weave
//! on a flat wall. Neither is in a dB figure.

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
/// What of the power a band takes from the corner counts as luminance
/// lost, once the noise is out of it. Set between what is best on half
/// of the exposures of `mosaic_breite`, 0.5, and on its collections with
/// noise, 0.7; from 0.5 to 0.8 the other half moves by 0.05 dB.
pub const LOST: f64 = 0.6;
/// Offsets from the carrier of C1 the corner is kept for: bins of
/// 1/[`BLOCK`] c/px.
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

/// One set of the ladder, and what its C1 band does around the carrier.
#[derive(Clone, Debug)]
pub struct Set {
    pub name: &'static str,
    pub params: DuboisParams,
    /// What of the power at an offset the band takes, meaned over its two
    /// turns.
    takes: Vec<f64>,
    /// What it takes of white noise, and what it leaves, in bins.
    of_noise: f64,
    leaves: f64,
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
        let mut takes = vec![0.0f64; REACH * REACH];
        let (mut of_noise, mut leaves) = (0.0, 0.0);
        for dv in 0..REACH {
            for du in 0..REACH {
                // An offset of 0 is one bin, any other the two of ±.
                let bins = if du == 0 { 1.0 } else { 2.0 } * if dv == 0 { 1.0 } else { 2.0 };
                let h = [narrow[du] * wide[dv], wide[du] * narrow[dv]];
                takes[dv * REACH + du] = (h[0] * h[0] + h[1] * h[1]) / 2.0;
                of_noise += bins * takes[dv * REACH + du];
                leaves += bins * ((1.0 - h[0]).powi(2) + (1.0 - h[1]).powi(2)) / 2.0;
            }
        }
        Set { name, params, takes, of_noise, leaves }
    }

    /// What this set costs the luminance of a mosaic that reads `reading`,
    /// with `lost` of the luminance its C1 band takes counted as lost.
    pub fn cost(&self, reading: &Reading, lost: f64) -> f64 {
        let taken: f64 = self.takes.iter().zip(&reading.corner).map(|(t, c)| t * c).sum();
        lost * (taken - reading.noise * self.of_noise) + reading.noise * self.leaves
    }
}

/// The ladder: `sharp` is [`DuboisParams::pixel_sharp`], `open` is
/// [`DuboisParams::open`], and `w2` to `w9` widen the C1 band step by
/// step, across the structure from 0.16 to 0.47 c/px and along it from
/// 0.32 to 0.49, with a transition of 0.20. The C2 band does not follow:
/// from `w4` on it is 0.095 and then 0.07 c/px across its carrier and
/// 0.15 along. The luminance at a green photosite is the mosaic less C1,
/// at a red or blue one less C1 and twice C2, so the two bands need not
/// be widened together. `w2` to `w9` take C2 out of the mosaic before C1
/// is estimated ([`DuboisParams::c2_first`]): from `w4` on the C1 band
/// reaches the band of C2.
pub fn ladder() -> &'static [Set] {
    static LADDER: OnceLock<Vec<Set>> = OnceLock::new();
    LADDER.get_or_init(|| {
        let open = DuboisParams::open();
        let set = |c1: (f64, f64), c2: (f64, f64)| DuboisParams {
            c1_narrow: c1.0,
            c1_wide: c1.1,
            c2_narrow: c2.0,
            c2_wide: c2.1,
            transition: 0.20,
            c2_first: true,
            ..open
        };
        [
            ("sharp", DuboisParams::pixel_sharp()),
            ("open", open),
            ("w2", set((0.16, 0.32), (0.13, 0.26))),
            ("w3", set((0.20, 0.36), (0.095, 0.26))),
            ("w4", set((0.25, 0.40), (0.095, 0.15))),
            ("w5", set((0.31, 0.45), (0.095, 0.15))),
            ("w6", set((0.375, 0.45), (0.095, 0.15))),
            ("w7", set((0.41, 0.47), (0.07, 0.15))),
            ("w8", set((0.44, 0.48), (0.07, 0.15))),
            ("w9", set((0.47, 0.49), (0.07, 0.15))),
        ]
        .into_iter()
        .map(|(name, params)| Set::new(name, params))
        .collect()
    })
}

/// The set of the ladder that costs a mosaic of `reading` the least, by
/// its place in the ladder.
pub fn choice(reading: &Reading, lost: f64) -> usize {
    let sets = ladder();
    (0..sets.len())
        .min_by(|a, b| sets[*a].cost(reading, lost).total_cmp(&sets[*b].cost(reading, lost)))
        .unwrap_or(0)
}

/// The set chosen for a mosaic, as the description of its negative
/// carries it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Chosen {
    /// The name of the set in the ladder: `sharp`, `open`, `w2` to `w9`.
    pub set: &'static str,
    /// The noise read, as a deviation in steps of 0..255 of an sRGB
    /// picture; 0 if the mosaic has no block to read.
    pub noise: f64,
    /// The bands and weights of the set.
    pub params: DuboisParams,
}

/// The set of the ladder for `mosaic`: the one that costs the least by
/// its reading, or `sharp` if it is too small to read or burnt out all
/// over.
pub fn choose(mosaic: &Mosaic) -> Chosen {
    let sets = ladder();
    match read(mosaic, None) {
        Some(reading) => {
            let set = &sets[choice(&reading, LOST)];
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

    /// The ladder begins with the two sets a development can name, and
    /// every set filters within the margin a tile of the separation has.
    #[test]
    fn the_ladder_begins_with_the_named_sets_and_stays_within_a_tile() {
        let sets = ladder();
        assert_eq!(sets.len(), 10);
        assert_eq!(sets[0].params, Bands::PixelSharp.params());
        assert_eq!(sets[1].params, Bands::Open.params());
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
            // A band, and a Gaussian of radius 14 behind it. A set that
            // takes C2 out first reads its C1 from what a C2 band and
            // that Gaussian have read: a band more.
            let reach = band / 2 + 14 + if p.c2_first { band / 2 } else { 0 };
            assert!(reach < margin, "{}: {band} taps, reach {reach}", set.name);
            // The sets wider than the two a development can name take C2
            // out first; those two are what they were.
            assert_eq!(p.c2_first, set.name.starts_with('w'), "{}", set.name);
            // A wider band takes more of white noise and leaves less.
            assert!(set.of_noise > 0.0 && set.leaves > 0.0);
        }
        for pair in sets.windows(2) {
            assert!(pair[1].of_noise > pair[0].of_noise, "{} {}", pair[0].name, pair[1].name);
            assert!(pair[1].leaves < pair[0].leaves, "{} {}", pair[0].name, pair[1].name);
        }
    }

    /// A field of nothing but noise reads that noise and takes the widest
    /// set: there is no luminance in the corner to lose.
    #[test]
    fn noise_alone_is_read_and_takes_the_widest_set() {
        let (level, sigma) = (0.2, 0.01);
        let mosaic = mosaic_of(field(512, level, sigma, 7));
        let reading = read(&mosaic, None).unwrap();
        let put_in = srgb_slope(level) * sigma;
        let read = reading.noise.sqrt();
        assert!((read / put_in - 1.0).abs() < 0.1, "read {read}, put in {put_in}");
        let chosen = choose(&mosaic);
        assert_eq!(chosen.set, "w9");
        assert_eq!(chosen.params, ladder()[9].params);
        assert!((chosen.noise - read).abs() < 1e-12);
    }

    /// A picture without noise, sharp to the photosite, keeps the
    /// pixel-sharp set; the same picture under heavy noise does not.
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
        assert_ne!(loud.set, "sharp");
        assert!(loud.noise > 1.0, "{}", loud.noise);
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
