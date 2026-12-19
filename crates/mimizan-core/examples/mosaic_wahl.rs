//! Can the mosaic say which set of bands it wants?
//!
//! `mosaic_farbe` found that the open bands gain on every exposure of a
//! camera and lose on the collections as they are. This example asks
//! what in the mosaic alone tells the two apart, and what the noise does
//! to the set that is best.
//!
//!     cargo run --release -p mimizan-core --example mosaic_wahl
//!     cargo run --release -p mimizan-core --example mosaic_wahl -- --shift testdata/shift/a7r3_indoor
//!     cargo run --release -p mimizan-core --example mosaic_wahl -- --noise testdata/shift/ps200_001
//!
//! What is read. The mosaic is taken in blocks of 64 px at a step of 32,
//! the means of the four photosites of the cell taken out, under a Hann
//! window.
//!
//! The noise. The power of a block's spectrum is folded into 256 squares
//! of two bins a side, and its floor is the power of a bin in the square
//! that 5 % of them lie below. The blocks are sorted by their level into
//! 16 groups, each gives the floor 5 % of its blocks lie below, and a
//! line `a + b·level` is laid through the groups by the median of the
//! slopes between them. A mosaic that is nothing but noise of variance 1
//! reads that floor as 0.311 of the power of a bin, which is how the
//! line becomes a variance.
//!
//! The copies. The two copies of C2 lie at the carriers (½, 0) and
//! (0, ½) and carry the same chrominance; what is across a copy and not
//! in the other is luminance, or noise. In a strip of ±0.05 c/px along
//! the axis, 0.06 to 0.13 c/px from the carrier, `ga1` is what the two
//! copies share over what is across one, `ga1c` the same with the noise
//! taken out of the copy, and `lumx1` what is neither shared nor noise,
//! in noises: the luminance that lies in the band the open set adds.
//! `lumx2` is that of the strip from 0.13 to 0.20 c/px. The blocks are
//! summed with the weight the sRGB curve gives their level.
//!
//! Without a flag the three collections are judged, sampled as an RGGB
//! mosaic as they are and behind a Gaussian of 0.5 and of 1 px, without
//! noise and with that of a sensor of 40 000 electrons at white and a
//! read noise of two and a half, its sensitivity raised 1, 4, 16 and 64
//! times: 15 ways. The truth is the picture before the noise. A rule
//! takes one reading of the whole mosaic and opens the bands on one
//! side of a cut; the cut a collection is judged with is the one that
//! gives the other two the most.
//!
//! `--shift` judges exposures against their pixel-shift series as
//! `mosaic_farbe` does, at every photosite and at the green ones against
//! the truth apart, and says beside `open` what the better set of every
//! 32 px cell would give, and what the rules choose at the cuts of the
//! collections ([`CUTS`]).
//!
//! `--noise` adds noise to a window of 2048 px in the middle of an
//! exposure, as if the sensitivity had been raised: the variance of a
//! sample is brought to 1, 4, 16 and 64 times 3.2e-5 of its level, which
//! is what the mosaics of the A7R III read of themselves. Six sets are
//! judged against the series: `pixel-sharp`, `ring` and `soft` of
//! `mosaic_weich`, `open`, and two that are wider still, `wide` (C1 from
//! 0.20, C2 from 0.16 c/px) and `wider` (0.25 and 0.20).
//!
//! What came of it, in dB over `pixel-sharp`, 18 December 2026.
//!
//! The noise is in the mosaic. The 109 exposures of PixelShift200 read
//! a variance of 3.16e-5 of the level in the median, 2.9e-5 to 4.1e-5
//! from the tenth to the ninetieth of a hundred. Six read 2e-4 to 6e-4,
//! among them the fabric and the grid of dots: no block of a level is
//! without structure there, and the structure is read as noise. With
//! noise added to the windows the reading follows it: 3.45e-5, 1.37e-4,
//! 5.30e-4 and 2.08e-3 in the median for 1, 4, 16 and 64 times. Kodak
//! behind 1 px reads 1.6, 5.3, 18.7 and 71.8 times the noise of the
//! sensor where 1, 4, 16 and 64 were put in. As they are, without
//! any noise, Kodak reads 11.8 times and Urban100 15.0: their grain and
//! their eight bits are, to one mosaic, noise.
//!
//! The collections. `open` gains with the noise: on Kodak as it is
//! −0.533, −0.470, −0.325, −0.014 and +0.369 for 0, 1, 4, 16 and 64
//! times; on Urban100 −0.692, −0.651, −0.551, −0.299 and +0.096; behind
//! 0.5 px Kodak goes from −0.010 to +0.592 and Urban100 from −0.301 to
//! +0.475; behind 1 px and on McMaster it gains in every way, +0.47 to
//! +1.54. Over the 15 ways `open` always is +0.289 on Kodak, +0.766 on
//! McMaster and +0.096 on Urban100; the better set of every picture
//! +0.413, +0.792 and +0.331; the better set of every cell +0.471,
//! +0.812 and +0.392. With the cut of the other two collections `ga1c`
//! reaches +0.362, +0.776 and +0.263 (cut 0.573 for all three), `lumx1`
//! +0.348, +0.756 and +0.215 (8.897), `ga1` +0.346, +0.766 and +0.237
//! (0.327), `lumx2` +0.308, +0.741 and +0.178 (33.2). That is half to
//! two thirds of the way from `open` always to the better set of every
//! picture, and of the 1500 mosaics of Urban100 128 to 261 still fall.
//!
//! The exposures. On the 109 of PixelShift200 `open` is +0.395 at every
//! photosite against the series and the better set of every cell +0.401;
//! against the truth apart +0.177 and +0.201. On the nine of
//! raw.pixls.us +0.353 and +0.354, +0.193 and +0.196. Between these two
//! sets an exposure has nothing left to choose. `lumx1` is 0.09 in the
//! median of the 109 and 7.74 at the most, so the cut of the collections
//! opens all 118; `ga1` keeps one closed, `lumx2` one, `ga1c` four, and
//! each loses by it. None of the readings finds the three exposures that
//! lose against the truth apart, the chart, the fabric and the grid of
//! dots: their `lumx1` is 1.22, −0.77 and −0.11.
//!
//! The noise moves the best set. On 22 windows of PixelShift200, mean
//! over `pixel-sharp`, and on how many windows a set is the best of the
//! six:
//!
//!     noise   sharp    ring    open    soft    wide   wider   best
//!         1  49.707  +0.211  +0.374  +0.356  +0.069  −0.841   open 14, soft 7, ring 1
//!         4  44.542  +0.215  +0.512  +0.627  +0.713  +0.447   wide 12, wider 6, open 2, soft 2
//!        16  38.889  +0.189  +0.545  +0.732  +1.010  +1.112   wider 18, wide 3, open 1
//!        64  32.867  +0.170  +0.565  +0.797  +1.171  +1.453   wider 21, wide 1
//!
//! By what the noisy window itself reads: where `lumx2` is below 1,
//! `wider` is best on 43 of 55 rows; from 1 to 3 `open` on 9 and `wide`
//! on 6 of 19; above 3 `open` or `soft` on 10 of 14. One window,
//! `ps200_036`, fine structure all over, keeps `open` up to 16 times and
//! loses 0.81 with `wide` at 4 times; its mosaic reads the structure as
//! noise, 2.3e-3 where the others read 3e-5.
//!
//! So: a camera's exposure wants the open bands everywhere, and what
//! the collections lose with them is their own lack of noise, which a
//! reading of the mosaic sees. The width the bands should have grows
//! with the noise, well past `open`, and where the luminance across the
//! copies falls below the noise is a first measure of it.
//!
//! What this does not say. The noise added is made up: Gaussian, grown
//! with the level, the same in every channel, on one camera at ISO 100;
//! there is no series taken at a high sensitivity here. A wider band
//! gains by taking the noise near the carriers out of the luminance, and
//! the luminance that lay there with it. The readings are of a whole
//! picture; within one, cell by cell, nothing tried here orders the
//! cells better than the picture's own reading does.
//!
//! The series holds a quarter of the exposure's own noise, so it judges
//! a set that takes more of that noise out of the luminance too hard:
//! `mosaic_breite` found this afterwards and sets it right. The row of 1
//! time above is against the series as it is, and reads `wide` and
//! `wider` lower than they are.

use mimizan_core::cfa::BayerPhase;
use mimizan_core::dubois::{separate_dubois, Bands, DuboisParams};
use mimizan_core::ingest::{Mosaic, NoiseModel};
use mimizan_core::kodak;
use mimizan_core::plane::Plane;
use mimizan_core::separate::{separate, SeparateParams};
use mimizan_core::synth::{Rgb, Rng};
use mimizan_core::usm::gaussian_blur;
use rayon::prelude::*;
use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const BORDER: usize = 16;
const N: usize = 64;
const STEP: usize = 32;
/// Less than this, in dB, is no change.
const MOVED: f64 = 0.0005;
/// The spectrum of a block is folded onto one quadrant, in squares of two
/// bins a side: `FOLD`×`FOLD` of them, 1/32 c/px each.
const FOLD: usize = 16;
/// The blocks of one level the noise curve takes its floor from.
const LEVELS: usize = 16;
/// The part of the blocks of a level that is taken to have no structure.
const FLAT: f64 = 0.05;

/// How soft a collection picture is taken: σ of a Gaussian, px.
const SOFT: [f64; 3] = [0.0, 0.5, 1.0];
/// How much noise it is given: 0 for none, else the times the sensitivity
/// of the sensor of [`SHOT`] and [`READ`] is raised.
const TIMES: [f64; 5] = [0.0, 1.0, 4.0, 16.0, 64.0];
/// The variance of a balanced channel is `SHOT` times its multiplier times
/// its value, plus what `READ` times the multiplier leaves when squared:
/// a sensor that holds 40 000 electrons at white and reads to two and a
/// half of them.
const SHOT: f64 = 2.5e-5;
const READ: f64 = 6e-5;
/// The multipliers of red, green and blue.
const BALANCE: [f64; 3] = [2.0, 1.0, 1.5];

/// The side of the window `--noise` cuts from the middle of an exposure.
const WINDOW: usize = 2048;
/// How many times its own noise an exposure is given by `--noise`.
const RAISED: [f64; 4] = [1.0, 4.0, 16.0, 64.0];
/// What the noise curves of the 109 mosaics of the A7R III at ISO 100 say
/// in the median: the variance of a balanced sample is this times its
/// level.
const A7R3: f64 = 3.2e-5;

/// The cuts the three collections together choose for a whole picture, in
/// the order of [`RULES`]. Printed by the run without a flag.
const CUTS: [f64; 4] = [0.327, 0.573, 8.897, 33.204];

/// Half the width of a strip across a C2 copy, c/px.
const STRIP: f64 = 0.05;
/// The strips of a C2 copy the readings are taken in, c/px from its
/// carrier.
const NEAR: (f64, f64) = (0.06, 0.13);
const FAR: (f64, f64) = (0.13, 0.20);

fn png_files(dir: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{dir}: {e}"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    v.sort();
    v
}

/// `sharp` behind a Gaussian of `sigma` px; as it is when `sigma` is 0.
fn soft(sharp: Rgb, sigma: f64) -> Rgb {
    if sigma > 0.0 {
        Rgb {
            r: gaussian_blur(&sharp.r, sigma),
            g: gaussian_blur(&sharp.g, sigma),
            b: gaussian_blur(&sharp.b, sigma),
        }
    } else {
        sharp
    }
}

/// `scene` as the sensor reads it with its sensitivity raised `times`.
fn noisy(scene: &Rgb, times: f64, seed: u64) -> Rgb {
    if times == 0.0 {
        return scene.clone();
    }
    let mut rng = Rng::new(seed);
    let mut read = |p: &Plane, channel: usize| {
        let mut out = p.clone();
        let k = BALANCE[channel];
        for v in out.data.iter_mut() {
            let sigma = (SHOT * times * k * v.max(0.0) + (READ * times * k).powi(2)).sqrt();
            *v = (*v + sigma * rng.gaussian()).clamp(0.0, 1.0);
        }
        out
    };
    Rgb { r: read(&scene.r, 0), g: read(&scene.g, 1), b: read(&scene.b, 2) }
}

/// The variance [`noisy`] gives a photosite of level `v`, mean of the four
/// of an RGGB cell.
fn put_in(times: f64, v: f64) -> f64 {
    let k = (BALANCE[0] + 2.0 * BALANCE[1] + BALANCE[2]) / 4.0;
    let k2 = (BALANCE[0].powi(2) + 2.0 * BALANCE[1].powi(2) + BALANCE[2].powi(2)) / 4.0;
    SHOT * times * k * v + (READ * times).powi(2) * k2
}

/// Cells across `len` pixels: one per block that fits, the last one
/// reaching to the border.
fn cells(len: usize) -> usize {
    (len - N) / STEP + 1
}

fn cell_of(at: usize, n: usize) -> usize {
    ((at - BORDER) / STEP).min(n - 1)
}

fn cell_span(c: usize, n: usize, len: usize) -> std::ops::Range<usize> {
    BORDER + c * STEP..if c + 1 == n { len - BORDER } else { BORDER + (c + 1) * STEP }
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
    (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()).collect()
}

/// `q` of the way through `v`, which is sorted.
fn quantile(v: &[f64], q: f64) -> f64 {
    let at = q * (v.len() - 1) as f64;
    let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
    v[lo] + (v[hi] - v[lo]) * (at - lo as f64)
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    quantile(&v, 0.5)
}

fn mean(v: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut n) = (0.0, 0usize);
    for x in v {
        sum += x;
        n += 1;
    }
    sum / n.max(1) as f64
}

/// The floor of the spectrum of a block: its power is folded into squares
/// of two bins a side, and the floor is the power of a bin in the square
/// that 5 % of the squares lie below.
fn floor_of(spectrum: &[Complex<f64>]) -> f64 {
    let mut fold = [(0.0f64, 0.0f64); FOLD * FOLD];
    let half = (N / 2) as isize;
    for dv in -half..half {
        for du in -half..half {
            let (iu, iv) = ((du.unsigned_abs() / 2).min(FOLD - 1), (dv.unsigned_abs() / 2).min(FOLD - 1));
            let at = dv.rem_euclid(N as isize) as usize * N + du.rem_euclid(N as isize) as usize;
            let square = &mut fold[iv * FOLD + iu];
            square.0 += spectrum[at].norm_sqr();
            square.1 += 1.0;
        }
    }
    let mut per: Vec<f64> = fold.iter().map(|(power, bins)| power / bins).collect();
    per.sort_by(f64::total_cmp);
    per[FOLD * FOLD / 20]
}

/// What the floors that [`noise_curve`] goes through read of a mosaic
/// that is nothing but noise of variance 1: the floor of the flattest
/// 5 % of the blocks as a part of the power of a bin, and that power.
fn floor_of_noise() -> (f64, f64) {
    static FLOOR: OnceLock<(f64, f64)> = OnceLock::new();
    *FLOOR.get_or_init(|| {
        let fft = FftPlanner::<f64>::new().plan_fft_forward(N);
        let hann = hann();
        let power = hann.iter().map(|h| h * h).sum::<f64>().powi(2);
        let mut rng = Rng::new(0x0f10_0e55);
        let mut data = vec![Complex::new(0.0, 0.0); N * N];
        let mut floors: Vec<f64> = (0..4000)
            .map(|_| {
                let noise: Vec<f64> = (0..N * N).map(|_| rng.gaussian()).collect();
                let mut site = [0.0f64; 4];
                noise.iter().enumerate().for_each(|(i, v)| site[((i / N) & 1) * 2 + (i & 1)] += v);
                for (i, v) in noise.iter().enumerate() {
                    let m = site[((i / N) & 1) * 2 + (i & 1)] / (N * N / 4) as f64;
                    data[i] = Complex::new((v - m) * hann[i / N] * hann[i % N], 0.0);
                }
                fft2(fft.as_ref(), &mut data, N);
                floor_of(&data)
            })
            .collect();
        floors.sort_by(f64::total_cmp);
        (quantile(&floors, FLAT) / power, power)
    })
}

/// How many bins the strips of the two C2 copies have between `lo` and
/// `hi` c/px from the carrier.
fn strip_bins(lo: f64, hi: f64) -> f64 {
    let half = (N / 2) as isize;
    let along = (-half..half).filter(|d| (lo..hi).contains(&(d.abs() as f64 / N as f64))).count();
    let across = (-half..half).filter(|d| d.abs() as f64 / N as f64 <= STRIP).count();
    (2 * along * across) as f64
}

/// What a block of the mosaic reads.
struct Block {
    /// The mean of its photosites.
    level: f64,
    /// What the two C2 copies share and the copy across its carrier, in
    /// the strips [`NEAR`] and [`FAR`].
    cross: [f64; 4],
    /// The floor of its spectrum, the four means taken out.
    floor: f64,
}

fn blocks(mosaic: &Mosaic, nx: usize, ny: usize) -> Vec<Block> {
    let half = (N / 2) as isize;
    let m = &mosaic.plane;
    let c = mosaic.phase.expect("bayer").carriers();
    let sign = c.a * c.b;
    let fft = FftPlanner::<f64>::new().plan_fft_forward(N);
    let hann = hann();
    (0..nx * ny)
        .into_par_iter()
        .map_init(
            || vec![Complex::new(0.0, 0.0); N * N],
            |data, block| {
                let (x0, y0) = (block % nx * STEP, block / nx * STEP);
                let mut mean = [0.0f64; 4];
                for y in 0..N {
                    for (x, v) in m.row(y0 + y)[x0..x0 + N].iter().enumerate() {
                        mean[((y0 + y) & 1) * 2 + ((x0 + x) & 1)] += v;
                    }
                }
                for v in &mut mean {
                    *v /= (N * N / 4) as f64;
                }
                for y in 0..N {
                    for (x, v) in m.row(y0 + y)[x0..x0 + N].iter().enumerate() {
                        let site = ((y0 + y) & 1) * 2 + ((x0 + x) & 1);
                        data[y * N + x] = Complex::new((v - mean[site]) * hann[y] * hann[x], 0.0);
                    }
                }
                fft2(fft.as_ref(), data, N);
                let at = |du: isize, dv: isize| {
                    data[dv.rem_euclid(N as isize) as usize * N + du.rem_euclid(N as isize) as usize]
                };
                let mut cross = [0.0f64; 4];
                for dv in -half..half {
                    for du in -half..half {
                        let (fu, fv) = (du.abs() as f64 / N as f64, dv.abs() as f64 / N as f64);
                        let a = at(du + half, dv);
                        let b = at(du, dv + half);
                        let x = sign * (a * b.conj()).re;
                        // Copy a is crossed by a horizontal offset, copy b by a vertical one.
                        for (off, other, copy) in [(fu, fv, a.norm_sqr()), (fv, fu, b.norm_sqr())] {
                            if other <= STRIP {
                                if (NEAR.0..NEAR.1).contains(&off) {
                                    cross[0] += x;
                                    cross[1] += copy;
                                } else if (FAR.0..FAR.1).contains(&off) {
                                    cross[2] += x;
                                    cross[3] += copy;
                                }
                            }
                        }
                    }
                }
                Block { level: mean.iter().sum::<f64>() / 4.0, cross, floor: floor_of(data) }
            },
        )
        .collect()
}

/// The noise of a mosaic, read from the mosaic: the floor of a block of
/// level `v` that has nothing but noise is `a + b·v`. The blocks are
/// sorted by level into [`LEVELS`] groups, each gives the floor that
/// [`FLAT`] of its blocks lie below, and the line takes the median of the
/// slopes between the groups, so that a level that is clipped or has
/// structure in every block does not move it.
fn noise_curve(blocks: &[Block]) -> (f64, f64) {
    let mut by_level: Vec<(f64, f64)> = blocks.iter().map(|b| (b.level, b.floor)).collect();
    by_level.sort_by(|a, b| a.0.total_cmp(&b.0));
    let groups = LEVELS.min(by_level.len() / 8).max(1);
    let points: Vec<(f64, f64)> = (0..groups)
        .map(|g| {
            let group = &by_level[g * by_level.len() / groups..(g + 1) * by_level.len() / groups];
            let mut floors: Vec<f64> = group.iter().map(|p| p.1).collect();
            floors.sort_by(f64::total_cmp);
            (group[group.len() / 2].0, quantile(&floors, FLAT))
        })
        .collect();
    let mut slopes = Vec::new();
    for (i, p) in points.iter().enumerate() {
        for q in &points[i + 1..] {
            if q.0 > p.0 {
                slopes.push((q.1 - p.1) / (q.0 - p.0));
            }
        }
    }
    let b = if slopes.is_empty() { 0.0 } else { median(slopes).max(0.0) };
    let a = median(points.iter().map(|p| p.1 - b * p.0).collect()).max(0.0);
    (a, b)
}

/// The slope of the sRGB curve at `v`, in steps of 0..255: what a
/// squared error in the mosaic's unit weighs in the judge's.
fn srgb_slope(v: f64) -> f64 {
    let v = v.clamp(1e-6, 1.0);
    255.0 * if v <= 0.003_130_8 { 12.92 } else { 1.055 / 2.4 * v.powf(1.0 / 2.4 - 1.0) }
}

/// What a whole mosaic reads, summed over the blocks that count, each
/// with the weight the judge gives its level.
#[derive(Clone, Copy)]
struct Reading {
    /// What the two C2 copies share against the copy across its carrier,
    /// in the strip [`NEAR`].
    ga1: f64,
    /// The same with the noise taken out of the copy.
    ga1c: f64,
    /// What is across the copy and neither shared nor noise, the
    /// luminance, in noises: in the strip [`NEAR`] and in [`FAR`].
    lumx1: f64,
    lumx2: f64,
    /// The variance of a sample of level `v` is `variance.0 + variance.1·v`.
    variance: (f64, f64),
}

fn read(blocks: &[Block], still: &[bool]) -> Reading {
    let (a, b) = noise_curve(blocks);
    let (floor, power) = floor_of_noise();
    let (mut c, mut noise) = ([0.0f64; 4], 0.0);
    for (block, _) in blocks.iter().zip(still).filter(|(_, s)| **s) {
        let w = srgb_slope(block.level).powi(2);
        c.iter_mut().zip(block.cross).for_each(|(c, x)| *c += w * x);
        noise += w * (a + b * block.level) / floor;
    }
    let (n1, n2) = (strip_bins(NEAR.0, NEAR.1) * noise, strip_bins(FAR.0, FAR.1) * noise);
    Reading {
        ga1: c[0] / c[1],
        ga1c: if c[1] > n1 { c[0] / (c[1] - n1) } else { f64::INFINITY },
        lumx1: (c[1] - n1 - c[0]) / n1,
        lumx2: (c[3] - n2 - c[2]) / n2,
        variance: (a / floor / power, b / floor / power),
    }
}

/// A reading of the whole mosaic, and the side of its cut that takes the
/// open bands.
struct Rule {
    name: &'static str,
    of: fn(&Reading) -> f64,
    below: bool,
}

const RULES: [Rule; 4] = [
    Rule { name: "ga1", of: |r| r.ga1, below: false },
    Rule { name: "ga1c", of: |r| r.ga1c, below: false },
    Rule { name: "lumx1", of: |r| r.lumx1, below: true },
    Rule { name: "lumx2", of: |r| r.lumx2, below: true },
];

impl Rule {
    fn opens(&self, reading: &Reading, cut: f64) -> bool {
        let v = (self.of)(reading);
        if self.below {
            v < cut
        } else {
            v >= cut
        }
    }
}

/// The luminance of `mosaic` with `bands`, as a development makes it.
fn luminance(mosaic: &Mosaic, bands: Bands) -> Plane {
    let p = SeparateParams { dubois: bands.params(), ..SeparateParams::default() };
    separate(mosaic, &p).expect("a Bayer mosaic").lum
}

fn enc(v: f64) -> f64 {
    255.0 * kodak::srgb_encode(v)
}

/// One mosaic: what it reads, and what the two sets of bands a
/// development can name make of it against a truth, cell by cell.
struct Judged {
    /// The part of its cells that count.
    still: f64,
    /// dB of the pixel-sharp bands, and what the open ones add: at every
    /// photosite, and at the green ones against a truth apart.
    sharp: [f64; 2],
    open: [f64; 2],
    /// What the better set of every cell adds.
    cells: [f64; 2],
    reading: Reading,
}

impl Judged {
    /// `mosaic` against the luminance `truth` gives at a photosite, and,
    /// where there is one, the luminance of a truth apart at a green one.
    fn of(
        mosaic: &Mosaic,
        truth: &(dyn Fn(usize, usize) -> f64 + Sync),
        apart: Option<&(dyn Fn(usize, usize) -> f64 + Sync)>,
        still: &[bool],
    ) -> Judged {
        let (w, h) = (mosaic.plane.width, mosaic.plane.height);
        let (nx, ny) = (cells(w), cells(h));
        let lums = Bands::NAMED.map(|b| luminance(mosaic, b));
        // Per cell: the squared error of both sets at every photosite, the
        // same at the green ones against the truth apart, the photosites.
        let rows: Vec<Vec<[f64; 6]>> = (0..ny)
            .into_par_iter()
            .map(|cy| {
                let mut row = vec![[0.0f64; 6]; nx];
                for y in cell_span(cy, ny, h) {
                    let (a, b) = (lums[0].row(y), lums[1].row(y));
                    for x in BORDER..w - BORDER {
                        let s = &mut row[cell_of(x, nx)];
                        let (ea, eb) = (enc(a[x]), enc(b[x]));
                        let t = enc(truth(x, y));
                        s[0] += (ea - t).powi(2);
                        s[1] += (eb - t).powi(2);
                        s[4] += 1.0;
                        if let Some(apart) = apart.filter(|_| (x + y) % 2 == 1) {
                            let t = enc(apart(x, y));
                            s[2] += (ea - t).powi(2);
                            s[3] += (eb - t).powi(2);
                            s[5] += 1.0;
                        }
                    }
                }
                row
            })
            .collect();
        let counted = || rows.iter().flatten().zip(still).filter(|(_, s)| **s).map(|(c, _)| c);
        let sum = |k: usize| counted().map(|c| c[k]).sum::<f64>();
        let db = |sse: f64, n: f64| 10.0 * (255.0 * 255.0 * n / sse).log10();
        let way = |k: usize, n: usize| {
            let (sharp, open, n) = (sum(k), sum(k + 1), sum(n));
            let best: f64 = counted().map(|c| c[k].min(c[k + 1])).sum();
            (db(sharp, n), db(open, n) - db(sharp, n), db(best, n) - db(sharp, n))
        };
        let (every, green) = (way(0, 4), way(2, 5));
        Judged {
            still: still.iter().filter(|s| **s).count() as f64 / still.len() as f64,
            sharp: [every.0, green.0],
            open: [every.1, green.1],
            cells: [every.2, green.2],
            reading: read(&blocks(mosaic, nx, ny), still),
        }
    }
}

/// What a picture gains over the pixel-sharp bands when `rule` chooses
/// its set at `cut`, by judge `way`.
fn taken(rule: &Rule, j: &Judged, cut: f64, way: usize) -> f64 {
    if rule.opens(&j.reading, cut) {
        j.open[way]
    } else {
        0.0
    }
}

/// The cut of `rule` that gives the collections `train` the most, in the
/// mean of their means.
fn fit(rule: &Rule, train: &[&[Judged]]) -> f64 {
    let mut cuts: Vec<f64> = train
        .iter()
        .flat_map(|c| c.iter().map(|j| (rule.of)(&j.reading)))
        .filter(|v| v.is_finite())
        .collect();
    cuts.extend([f64::NEG_INFINITY, f64::INFINITY]);
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let gain = |cut: f64| train.iter().map(|c| mean(c.iter().map(|j| taken(rule, j, cut, 0)))).sum::<f64>();
    cuts.into_iter().map(|c| (gain(c), c)).max_by(|a, b| a.0.total_cmp(&b.0)).expect("a cut").1
}

/// The three collections, taken [`SOFT`] by [`TIMES`] ways.
fn print_collections() {
    let dirs =
        [("kodak", "testdata/kodak"), ("mcmaster", "testdata/mcmaster"), ("urban100", "testdata/urban100")];
    let mut all: Vec<Vec<Judged>> = Vec::new();
    println!(
        "\n== the collections, the open bands over the pixel-sharp ones (dB), and what the mosaic reads"
    );
    println!(
        "{:<9} {:>4} {:>5} {:>7} {:>7} {:>5} {:>7} {:>8} {:>7} {:>7} {:>8} {:>8}",
        "", "soft", "noise", "sharp", "open", "fall", "cells", "read as", "ga1", "ga1c", "lumx1", "lumx2"
    );
    for (family, dir) in dirs {
        if !Path::new(dir).is_dir() {
            eprintln!("{dir}: not there, left out");
            all.push(Vec::new());
            continue;
        }
        let files = png_files(dir);
        let mut of_family = Vec::new();
        for sigma in SOFT {
            for times in TIMES {
                let judged: Vec<Judged> = files
                    .par_iter()
                    .enumerate()
                    .map(|(i, file)| {
                        let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
                        let scene = soft(kodak::load_srgb8(file).expect("png"), sigma);
                        let taken = noisy(&scene, times, 0x9e37_79b9 + i as u64);
                        let mosaic =
                            kodak::mosaic_rgb(&taken, BayerPhase::RGGB, NoiseModel::default(), &stem).mosaic;
                        let truth = scene.luminance();
                        let still = vec![true; cells(truth.width) * cells(truth.height)];
                        Judged::of(&mosaic, &|x, y| truth.at(x, y), None, &still)
                    })
                    .collect();
                let med = |of: fn(&Reading) -> f64| median(judged.iter().map(|j| of(&j.reading)).collect());
                println!(
                    "{family:<9} {sigma:>4} {times:>5} {:>7.3} {:>+7.3} {:>5} {:>+7.3} {:>8.2} {:>7.3} {:>7.3} {:>8.2} {:>8.2}",
                    mean(judged.iter().map(|j| j.sharp[0])),
                    mean(judged.iter().map(|j| j.open[0])),
                    judged.iter().filter(|j| j.open[0] < -MOVED).count(),
                    mean(judged.iter().map(|j| j.cells[0])),
                    med(|r| (r.variance.0 + r.variance.1 * 0.2) / put_in(1.0, 0.2)),
                    med(|r| r.ga1),
                    med(|r| r.ga1c),
                    med(|r| r.lumx1),
                    med(|r| r.lumx2),
                );
                of_family.extend(judged);
            }
        }
        all.push(of_family);
    }
    if all.iter().any(Vec::is_empty) {
        return;
    }
    println!("\n== one set for the whole picture, by one reading of its mosaic; the cut is of the other two collections");
    print!("{:<18}", "");
    dirs.iter().for_each(|(family, _)| print!(" {family:>9} {:>9} {:>5}", "cut", "fall"));
    println!("   cut of all");
    let row = |name: &str, of: &dyn Fn(&Judged) -> f64| {
        print!("{name:<18}");
        all.iter().for_each(|c| {
            let gains: Vec<f64> = c.iter().map(of).collect();
            print!(
                " {:>+9.3} {:>9} {:>5}",
                mean(gains.iter().copied()),
                "",
                gains.iter().filter(|g| **g < -MOVED).count()
            );
        });
        println!();
    };
    row("open always", &|j| j.open[0]);
    row("best of a picture", &|j| j.open[0].max(0.0));
    row("best of a cell", &|j| j.cells[0]);
    for rule in &RULES {
        print!("{:<18}", rule.name);
        for (f, judges) in all.iter().enumerate() {
            let train: Vec<&[Judged]> =
                all.iter().enumerate().filter(|(g, _)| *g != f).map(|(_, c)| c.as_slice()).collect();
            let cut = fit(rule, &train);
            let gains: Vec<f64> = judges.iter().map(|j| taken(rule, j, cut, 0)).collect();
            print!(
                " {:>+9.3} {cut:>9.3} {:>5}",
                mean(gains.iter().copied()),
                gains.iter().filter(|g| **g < -MOVED).count()
            );
        }
        println!("   {:.3}", fit(rule, &all.iter().map(Vec::as_slice).collect::<Vec<_>>()));
    }
}

/// The truth and the mosaic of one exposure, as `bench/pixel-shift/assemble.py`
/// writes them.
struct Exposure {
    w: usize,
    h: usize,
    /// R, G, B of every photosite, 16 bit each, big end first.
    truth: Vec<u8>,
    /// The first exposure of the series, 16 bit.
    mosaic: Vec<u8>,
    /// 255 where the scene held still.
    still: Vec<u8>,
}

/// A binary PGM (`P5`) or PPM (`P6`): width, height and the samples.
fn read_pnm(path: &Path, magic: &str, top: usize) -> Result<(usize, usize, Vec<u8>), String> {
    let mut bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut at = 0;
    let mut head = Vec::new();
    while head.len() < 4 && at < bytes.len() {
        let from = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        head.push(String::from_utf8_lossy(&bytes[from..at]).into_owned());
        at += 1;
    }
    let number = |i: usize| head.get(i).and_then(|t| t.parse::<usize>().ok());
    match (head.first().map(String::as_str), number(1), number(2), number(3)) {
        (Some(m), Some(w), Some(h), Some(t)) if m == magic && t == top => {
            bytes.drain(..at);
            Ok((w, h, bytes))
        }
        _ => Err(format!("{}: not a {magic} file with values up to {top}", path.display())),
    }
}

fn word(bytes: &[u8], i: usize) -> f64 {
    f64::from(u16::from_be_bytes([bytes[2 * i], bytes[2 * i + 1]])) / 65535.0
}

impl Exposure {
    fn read(name: &Path) -> Result<Exposure, String> {
        let file = |ext: &str| PathBuf::from(format!("{}.{ext}", name.display()));
        let (w, h, truth) = read_pnm(&file("ppm"), "P6", 65535)?;
        let (mw, mh, mosaic) = read_pnm(&file("pgm"), "P5", 65535)?;
        let (sw, sh, still) = read_pnm(&file("still.pgm"), "P5", 255)?;
        if (mw, mh, sw, sh) != (w, h, w, h)
            || truth.len() != 6 * w * h
            || mosaic.len() != 2 * w * h
            || still.len() != w * h
        {
            return Err(format!("{}: the three files do not fit", name.display()));
        }
        Ok(Exposure { w, h, truth, mosaic, still })
    }

    /// `plane` as the mosaic a development is given, RGGB.
    fn mosaic(plane: Plane, stem: &str) -> Mosaic {
        let mut mosaic =
            kodak::mosaic_rgb(&Rgb::new(0, 0), BayerPhase::RGGB, NoiseModel::default(), stem).mosaic;
        mosaic.saturated = vec![0u8; plane.width * plane.height];
        mosaic.plane = plane;
        mosaic
    }

    /// The exposure, the whole of it.
    fn plane(&self) -> Plane {
        let mut plane = Plane::zeros(self.w, self.h);
        plane.data.par_iter_mut().enumerate().for_each(|(i, v)| *v = word(&self.mosaic, i));
        plane
    }

    /// The luminance of the series at a photosite; the exposure's own
    /// sample is in it.
    fn whole(&self, x: usize, y: usize) -> f64 {
        let i = y * self.w + x;
        (word(&self.truth, 3 * i) + 2.0 * word(&self.truth, 3 * i + 1) + word(&self.truth, 3 * i + 2)) / 4.0
    }

    /// The luminance at a green photosite with nothing of the exposure in
    /// it: of the two greens the one the exposure did not take.
    fn apart(&self, x: usize, y: usize) -> f64 {
        let i = y * self.w + x;
        let other = 2.0 * word(&self.truth, 3 * i + 1) - word(&self.mosaic, i);
        (word(&self.truth, 3 * i) + 2.0 * other + word(&self.truth, 3 * i + 2)) / 4.0
    }

    /// Which cells of the window of `w`×`h` pixels at `(x0, y0)` held
    /// still, row by row.
    fn still_cells(&self, x0: usize, y0: usize, w: usize, h: usize) -> Vec<bool> {
        let (nx, ny) = (cells(w), cells(h));
        (0..nx * ny)
            .into_par_iter()
            .map(|c| {
                cell_span(c / nx, ny, h)
                    .all(|y| cell_span(c % nx, nx, w).all(|x| self.still[(y0 + y) * self.w + x0 + x] == 255))
            })
            .collect()
    }
}

fn stem_of(name: &Path) -> String {
    name.file_name().unwrap().to_string_lossy().into_owned()
}

/// Exposures against their pixel-shift series: what the two sets a
/// development can name make of them, and what the cuts of the
/// collections choose.
fn print_shift(names: &[PathBuf]) {
    println!(
        "\n== exposures against their pixel-shift series: the open bands over the pixel-sharp ones (dB)"
    );
    println!(
        "{:<16} {:>5} {:>7} {:>7} {:>7} {:>7} {:>9} {:>7} {:>7} {:>7} {:>7}",
        "", "still", "series", "cells", "apart", "cells", "noise", "ga1", "ga1c", "lumx1", "lumx2"
    );
    let mut judged = Vec::new();
    for name in names {
        let stem = stem_of(name);
        let e = match Exposure::read(name) {
            Ok(e) => e,
            Err(err) => {
                eprintln!("{err}");
                continue;
            }
        };
        let mosaic = Exposure::mosaic(e.plane(), &stem);
        let apart = |x: usize, y: usize| e.apart(x, y);
        let still = e.still_cells(0, 0, e.w, e.h);
        if !still.iter().any(|s| *s) {
            eprintln!("{stem}: no cell held still");
            continue;
        }
        let j = Judged::of(&mosaic, &|x, y| e.whole(x, y), Some(&apart), &still);
        let r = &j.reading;
        println!(
            "{stem:<16} {:>5.2} {:>+7.3} {:>+7.3} {:>+7.3} {:>+7.3} {:>9.2e} {:>7.3} {:>7.3} {:>7.2} {:>7.2}",
            j.still,
            j.open[0],
            j.cells[0],
            j.open[1],
            j.cells[1],
            r.variance.1,
            r.ga1,
            r.ga1c,
            r.lumx1,
            r.lumx2
        );
        judged.push(j);
    }
    let all: Vec<&Judged> = judged.iter().collect();
    let half: Vec<&Judged> = judged.iter().filter(|j| j.still >= 0.5).collect();
    let mut groups = vec![("the exposures", &all)];
    if half.len() < all.len() {
        groups.push(("the exposures with half of their cells still", &half));
    }
    for (title, of) in groups {
        println!("\n{title}, {} of them:", of.len());
        println!("  {:<18} {:>5} {:>8} {:>5} {:>8} {:>5}", "", "open", "series", "fall", "apart", "fall");
        let row = |name: &str, opens: usize, gains: [Vec<f64>; 2]| {
            println!(
                "  {name:<18} {opens:>5} {:>+8.3} {:>5} {:>+8.3} {:>5}",
                mean(gains[0].iter().copied()),
                gains[0].iter().filter(|g| **g < -MOVED).count(),
                mean(gains[1].iter().copied()),
                gains[1].iter().filter(|g| **g < -MOVED).count()
            );
        };
        row("open always", of.len(), [0, 1].map(|w| of.iter().map(|j| j.open[w]).collect()));
        row("best of a cell", of.len(), [0, 1].map(|w| of.iter().map(|j| j.cells[w]).collect()));
        for (rule, cut) in RULES.iter().zip(CUTS) {
            row(
                &format!("{} at {cut}", rule.name),
                of.iter().filter(|j| rule.opens(&j.reading, cut)).count(),
                [0, 1].map(|w| of.iter().map(|j| taken(rule, j, cut, w)).collect()),
            );
        }
        let of_reading =
            |get: fn(&Reading) -> f64| -> Vec<f64> { of.iter().map(|j| get(&j.reading)).collect() };
        println!(
            "  the variance of a sample over its level {:.2e}, ga1 {:.3}, ga1c {:.3}, lumx1 {:.2}, lumx2 {:.2} in the median; lumx1 {:.2} at the most",
            median(of_reading(|r| r.variance.1)),
            median(of_reading(|r| r.ga1)),
            median(of_reading(|r| r.ga1c)),
            median(of_reading(|r| r.lumx1)),
            median(of_reading(|r| r.lumx2)),
            of_reading(|r| r.lumx1).into_iter().fold(f64::NEG_INFINITY, f64::max),
        );
    }
}

/// The sets `--noise` compares: the two a development can name, `ring`
/// and `soft` of `mosaic_weich`, and two that are wider still.
fn ladder() -> [(&'static str, DuboisParams); 6] {
    let sharp = DuboisParams::default();
    let open = DuboisParams::open();
    let soft = DuboisParams { c2_narrow: 0.13, c1_narrow: 0.16, transition: 0.20, ..open };
    [
        ("sharp", sharp),
        ("ring", DuboisParams { ring_power: 1.0, ring_tensor: 0.4, ..sharp }),
        ("open", open),
        ("soft", soft),
        ("wide", DuboisParams { c1_narrow: 0.20, c2_narrow: 0.16, c1_wide: 0.36, c2_wide: 0.30, ..soft }),
        ("wider", DuboisParams { c1_narrow: 0.25, c2_narrow: 0.20, c1_wide: 0.40, c2_wide: 0.34, ..soft }),
    ]
}

/// Exposures with noise added to them, as if the sensitivity had been
/// raised: every set of [`ladder`] against the series, at every photosite
/// of the still cells of a window in the middle, and what the mosaic of
/// the window reads.
fn print_noise(names: &[PathBuf]) {
    let sets = ladder();
    println!("\n== exposures with their noise raised (dB over pixel-sharp; the window is {WINDOW} px)");
    print!("{:<12} {:>5} {:>7}", "", "noise", "sharp");
    sets[1..].iter().for_each(|(name, _)| print!(" {name:>7}"));
    println!(" {:>9} {:>7} {:>7}", "read", "lumx1", "lumx2");
    // [step][exposure]: dB of pixel-sharp and the gain of every other
    // set, and the reading of the window.
    let mut rows: Vec<Vec<(Vec<f64>, Reading)>> = vec![Vec::new(); RAISED.len()];
    for (i, name) in names.iter().enumerate() {
        let stem = stem_of(name);
        let e = match Exposure::read(name) {
            Ok(e) => e,
            Err(err) => {
                eprintln!("{err}");
                continue;
            }
        };
        let (w, h) = (WINDOW.min(e.w) & !1, WINDOW.min(e.h) & !1);
        let (x0, y0) = (((e.w - w) / 2) & !1, ((e.h - h) / 2) & !1);
        let still = e.still_cells(x0, y0, w, h);
        if !still.iter().any(|s| *s) {
            eprintln!("{stem}: no cell of the window held still");
            continue;
        }
        let (nx, ny) = (cells(w), cells(h));
        let mut rng = Rng::new(0x51ed_270b + i as u64);
        // One draw for every photosite, scaled for each step of the noise.
        let draw: Vec<f64> = (0..w * h).map(|_| rng.gaussian()).collect();
        for (t, times) in RAISED.iter().enumerate() {
            let mut plane = Plane::zeros(w, h);
            for y in 0..h {
                for x in 0..w {
                    let at = (y0 + y) * e.w + x0 + x;
                    // The channel the photosite reads, as the series has it.
                    let channel = match ((y0 + y) % 2, (x0 + x) % 2) {
                        (0, 0) => 0,
                        (1, 1) => 2,
                        _ => 1,
                    };
                    let sigma = ((times - 1.0) * A7R3 * word(&e.truth, 3 * at + channel)).sqrt();
                    plane.set(x, y, (word(&e.mosaic, at) + sigma * draw[y * w + x]).clamp(0.0, 1.0));
                }
            }
            let mosaic = Exposure::mosaic(plane, &stem);
            let db: Vec<f64> = sets
                .par_iter()
                .map(|(_, p)| {
                    let lum = separate_dubois(&mosaic, BayerPhase::RGGB, p).lum;
                    let (mut sum, mut n) = (0.0, 0.0);
                    for y in BORDER..h - BORDER {
                        for x in BORDER..w - BORDER {
                            if still[cell_of(y, ny) * nx + cell_of(x, nx)] {
                                sum += (enc(lum.at(x, y)) - enc(e.whole(x0 + x, y0 + y))).powi(2);
                                n += 1.0;
                            }
                        }
                    }
                    10.0 * (255.0 * 255.0 * n / sum).log10()
                })
                .collect();
            let mut row = vec![db[0]];
            row.extend(db[1..].iter().map(|d| d - db[0]));
            let reading = read(&blocks(&mosaic, nx, ny), &still);
            print!("{stem:<12} {times:>5} {:>7.3}", row[0]);
            row[1..].iter().for_each(|g| print!(" {g:>+7.3}"));
            println!(" {:>9.2e} {:>7.2} {:>7.2}", reading.variance.1, reading.lumx1, reading.lumx2);
            rows[t].push((row, reading));
        }
    }
    // The best of the six for a row: 0 is pixel-sharp.
    let best = |row: &[f64]| {
        let of = |k: usize| if k == 0 { 0.0 } else { row[k] };
        (0..sets.len()).max_by(|a, b| of(*a).total_cmp(&of(*b))).expect("six sets")
    };
    println!("\nmean of the exposures, on how many each set is the best of the six, and the noise the window reads:");
    print!("{:<12} {:>5} {:>7}", "", "noise", "sharp");
    sets[1..].iter().for_each(|(name, _)| print!(" {name:>7}"));
    print!("  ");
    sets.iter().for_each(|(name, _)| print!(" {name:>5}"));
    println!(" {:>9}", "read");
    for (t, times) in RAISED.iter().enumerate() {
        print!("{:<12} {times:>5} {:>7.3}", "", mean(rows[t].iter().map(|r| r.0[0])));
        (1..sets.len()).for_each(|k| print!(" {:>+7.3}", mean(rows[t].iter().map(|r| r.0[k]))));
        print!("  ");
        (0..sets.len()).for_each(|k| print!(" {:>5}", rows[t].iter().filter(|r| best(&r.0) == k).count()));
        println!(" {:>9.2e}", median(rows[t].iter().map(|r| r.1.variance.1).collect()));
    }
    println!("\nthe best set of a window by what its mosaic reads, all steps of the noise together:");
    print!("{:<16} {:>5}", "lumx2", "rows");
    sets.iter().for_each(|(name, _)| print!(" {name:>5}"));
    println!();
    let edges = [f64::NEG_INFINITY, 0.0, 0.1, 0.3, 1.0, 3.0, f64::INFINITY];
    for pair in edges.windows(2) {
        let within: Vec<&(Vec<f64>, Reading)> =
            rows.iter().flatten().filter(|r| (pair[0]..pair[1]).contains(&r.1.lumx2)).collect();
        print!("{:<16} {:>5}", format!("{:>4.1} to {:>4.1}", pair[0], pair[1]), within.len());
        (0..sets.len()).for_each(|k| print!(" {:>5}", within.iter().filter(|r| best(&r.0) == k).count()));
        println!();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let names = || args[1..].iter().map(PathBuf::from).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        None => print_collections(),
        Some("--shift") => print_shift(&names()),
        Some("--noise") => print_noise(&names()),
        _ => eprintln!("mosaic_wahl [--shift testdata/shift/NAME… | --noise testdata/shift/NAME…]"),
    }
}
