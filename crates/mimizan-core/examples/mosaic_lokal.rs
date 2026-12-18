//! Can the rule of `mosaic_weich` be read place by place?
//!
//! `mosaic_weich` reads one number from the whole mosaic, `ga1`, and gives
//! the whole picture one of four sets. On two camera files with a sharp
//! subject in front of a soft background that number was high and the
//! wider set lost. Here the same number is read around every 32 px cell,
//! and the cell takes the luminance of the set its own reading names. A
//! cell takes one luminance whole; nothing is blended.
//!
//! The reading of a cell is what the two C2 copies share at 0.06–0.13
//! c/px against the copy across its carrier, summed over the 64 px Hann
//! blocks around the cell: the one block centred on it (`64 px`), the
//! 3×3 blocks (`128 px`) or the 5×5 (`192 px`). `whole` sums over all the
//! blocks of the picture and is the `ga1` of `mosaic_weich`.
//!
//! `two` adds a second reading to `128 px`, the `spread` of the C1 copy:
//! its energy at 0.20–0.32 c/px from its carrier against that at
//! 0.06–0.13, both taken as square rings and summed over the same 3×3
//! blocks. A flat spectrum reads 4.4. The cells whose `spread` is below a
//! cut take one triple of cuts on `128 px`, the others take another.
//!
//! Every picture is taken seven ways: blurred with a Gaussian of 0, 0.5,
//! 0.75 and 1 px, and three ways with its sharpness mixed. `mid` keeps an
//! ellipse of a fifth of the area in the middle sharp and has the rest
//! 1 px soft, `rim` is the other way round, and `ramp` goes from sharp at
//! the left edge to 1.5 px soft at the right. Two more ways have no part
//! in a cut and are only judged: `bin 2` and `bin 4` take 2×2 and 4×4
//! pixels of the picture as one.
//!
//! The three cuts of a reading, from which a cell gets `ring`, `open` and
//! `soft`, lie on a grid of 0.01 from 0.30 to 1.00. They are the ones
//! that raise the mean of two collections' mean gains most, over all
//! seven ways, and they are judged on the third collection. For `two`
//! the cut of `spread` is tried at 17 quantiles of the cells, 0.10 to
//! 0.90, and the triples of the two classes are chosen in turn. The original
//! is the judge, the same luminance PSNR as `mimizan bench kodak` (sRGB
//! 0..255, border 16, RGGB), and it also says what the best single set of
//! a picture and the best set of every cell would reach.
//!
//! `--raw` judges the cuts of all the collections on camera files brought
//! to a quarter with their three colours on one spot. No camera file had
//! a part in a cut. `blocks` is the quarter of `--sites` in `mosaic_weich`:
//! every 4×4 block one pixel, sharp and with the noise of few sites.
//! `field 1`, `field 2` and `field 4` take every colour as the mean of its
//! own sites under one Gaussian of 1, 2 and 4 px of the camera mosaic, so
//! the three colours are equally soft, 0.25, 0.5 and 1 px at the quarter,
//! and the noise of many sites is averaged.
//!
//! Run on 18 December 2026 on Kodak, McMaster and Urban100. Over the
//! seven ways, `whole` against `128 px`, each with the cuts of the other
//! two collections: Kodak +0.557 and +0.648 dB, McMaster +1.187 and
//! +1.216, Urban100 +0.344 and +0.351. On `mid`: Kodak −0.173 and +0.109,
//! McMaster +0.687 and +0.708, Urban100 −0.135 and −0.023. On the
//! pictures as they are: Kodak −0.021 and −0.033, McMaster +0.445 and
//! +0.541, Urban100 −0.017 and −0.103. Rows that fall: 42 and 44 of 168,
//! 0 and 2 of 126, 99 and 252 of 700. The folds put the cuts of `128 px`
//! at 0.48, 0.60 and 0.47 for `ring`, 0.68, 0.78 and 0.65 for `open` and
//! 0.82, 0.87 and 0.80 for `soft`. `192 px` stays within 0.02 dB of
//! `128 px`, `64 px` is behind both on McMaster and Urban100. The best
//! set of every cell would reach +0.835, +1.405 and +0.649.
//!
//! On eight Nikon files of raw.pixls.us, mean of the eight, `whole`
//! against `128 px`: `blocks` −0.170 and −0.106, `field 1` −0.098 and
//! −0.061, `field 2` −0.080 and +0.057, `field 4` +1.849 and +1.800. On
//! `blocks` and `field 1` there is nothing to gain: the best set of every
//! cell reaches +0.068 and +0.120 at most, and what both readings lose
//! they lose on the Z 5 and the Z 6 file, which read high and are sharp.
//! On `field 2` the Z 6 file, a sharp subject in front of a soft
//! background, loses 0.871 with `whole` and gains 0.048 with `128 px`;
//! five of the eight gain with `128 px`, +0.008 to +0.270, and three lose
//! 0.003 to 0.033, where the best set of every cell would reach +0.208 in
//! the mean. On `field 4` all eight get `soft` and gain +0.895 to +3.793,
//! from 51.6 to 70.8 dB.
//!
//! `spread` was picked among 30 numbers of a cell by how it orders the
//! cells of all three collections where a wider set gains and where it
//! loses; the cuts of a fold never saw the collection that judges them.
//! The folds cut `spread` at 4.35, 2.45 and 3.23 and all the collections
//! at 3.02. Below the cut `ring` and `open` start at 0.30 or 0.36, the
//! lower edge of the grid or near it, and `soft` at 0.75 to 0.80; from
//! the cut on `ring` starts at 0.59 to 0.72 and `open` and `soft` at 0.91
//! or 0.92. `128 px` against `two` over the seven ways: Kodak +0.648 and
//! +0.667, McMaster +1.216 and +1.253, Urban100 +0.351 and +0.393. On the
//! pictures as they are: −0.033 and −0.013, +0.541 and +0.564, −0.103 and
//! −0.033. On Urban100 `mid`, `rim` and `ramp` go from −0.023, −0.096
//! and −0.007 to +0.054, −0.021 and +0.078, the 0.75 and 1 px pictures
//! from +0.912 and +1.722 to +0.871 and +1.704, the rows that fall from
//! 252 to 188 of 700 and the worst row from −1.159 to −0.557. On Kodak 44
//! and 46 rows fall, on McMaster 2 and 4, and its worst row goes from
//! −0.019 to −0.174.
//!
//! On the Nikon files, `128 px` against `two`, mean of the eight:
//! `blocks` −0.106 and −0.059, `field 1` −0.061 and −0.028, `field 2`
//! +0.057 and +0.057, `field 4` +1.800 and +1.705. The Z 5 file on
//! `blocks` goes from −0.439 to −0.253, the Z 6 file from −0.178 to
//! −0.091, the Z f file from −0.118 to −0.040. On `field 4` the Z 6 II
//! file goes from +1.462 to +1.101 and the Z 7 file from +1.196 to
//! +0.947. On `blocks` `ring` taken for the whole picture loses on all
//! eight, 0.214 to 0.463 dB.
//!
//! A quarter is sharper than an exposure at its own size, and binning
//! takes its noise away. The same cuts lose on the collections' own
//! pictures once they are binned, `128 px` and `two`: Kodak −0.046 and
//! −0.116 on `bin 2`, −0.043 and −0.144 on `bin 4`; Urban100 −0.165 and
//! −0.076, −0.119 and −0.057. McMaster gains, +0.259 and +0.303, +0.212
//! and +0.160. The best set of every cell reaches +0.111 and +0.142 on
//! Kodak, +0.072 and +0.066 on Urban100.
//!
//! `--shift` judges an exposure at its own size. The truth is a
//! pixel-shift series, four exposures with the sensor moved by one
//! photosite, put together by `bench/pixel-shift/assemble.py`: every
//! photosite has its red, its two greens and its blue from the camera,
//! and the mosaic is the first of the four. An exposure is judged in
//! tiles of about 2048 px, and `whole` reads the tile. `exposure` counts
//! the cells in which the scene held still and `all cells` every cell.
//!
//! That truth is not apart from the mosaic. At a red or a blue photosite
//! of the mosaic the truth has its red or blue from the mosaic itself,
//! at a green one one of its two greens, each a quarter of its luminance
//! with the noise it had. A luminance takes most of the noise of the
//! photosite it stands on, and the quarter of it the truth holds is taken
//! off its error. A set that takes less of that noise is nearer to the
//! scene by more than this truth says: its squared error falls by less
//! here than against the scene, by half the variance of the noise times
//! the part it takes less (`mosaic_farbe -- --judges` shows it on a
//! series made up of a collection). `greens` and `reds, blues` are
//! `exposure` at the green and at the other photosites of the mosaic
//! alone. `apart` is the green photosites against a truth that has
//! nothing of the mosaic: red and blue are from other frames there, and
//! the green of the other frame is counted twice. Its squared error
//! changes as the one against the scene does. Its truth has more noise,
//! which lowers every gain in dB, and it has the green photosites alone,
//! where the noise is smallest. `apart` and `greens` differ by that other
//! green alone, and from the two follows what part of the noise of the
//! photosite it stands on a luminance takes, and the variance of that
//! noise. `as a scene` samples the mosaic from the truth as from a
//! collection picture; mosaic and truth then carry the same noise at
//! every photosite.
//!
//! Nine exposures of raw.pixls.us, of five scenes and four cameras, none
//! with a part in a cut: a Sony A7R III indoors, two Pentax K-3 III of
//! one building, a Pentax K-70, five Pentax K-1 II of a tree and a
//! station with a fifth to a third of their cells still. Mean of the nine
//! on `exposure`: `128 px` +0.174, `two` +0.186, and `ring`, `open` and
//! `soft` for the whole exposure +0.228, +0.354 and +0.372. At the green
//! photosites that is +0.074, +0.188 and +0.175, at the red and blue ones
//! +0.390, +0.530 and +0.585. On `apart`: `128 px` +0.063, `two` +0.091,
//! `ring` +0.073, `open` +0.193, `soft` +0.212, the best set of every cell
//! +0.226. No exposure of the nine falls on either row, and one wider set
//! for the whole exposure beats `128 px` and `two` on every one. Of their
//! 70 tiles none falls on `exposure`, and on `apart` 3 fall with `128 px`
//! and 2 with `two`. The same nine files at a quarter lose as the Nikon
//! files do: `blocks` −0.104 and −0.034, `ring` −0.209.
//!
//! The 109 series of PixelShift200 (Qian et al. 2022; a Sony A7R III at
//! ISO 100, 108 of them with one 50 mm lens at f/1.4 to f/8): prints and
//! charts on an easel, still lifes, offices, plants, walls and buildings.
//! `assemble.py` took all 109, and what was asked of them was written
//! down before the first was judged (`testdata/README.md`). On the row
//! named there, `exposure`, none falls with `ring`, `open` or `soft` for
//! the whole exposure, mean +0.262, +0.396 and +0.400, median +0.259,
//! +0.372 and +0.363, lowest +0.028, +0.143 and +0.004; `128 px` +0.187
//! in the mean, +0.152 in the median and −0.031 on the one that falls,
//! `two` +0.177, +0.128 and +0.003. The 97 with half of their cells
//! still say the same within 0.01 dB, and none of them falls. Of 1306
//! tiles 11 fall with `128 px` and 11 with `two`.
//!
//! By photosite: at the green photosites the three sets gain +0.072,
//! +0.137 and +0.073, at the red and blue ones +0.445,
//! +0.643 and +0.709. On `apart`: `ring` +0.080 in the mean, +0.075 in
//! the median, and 3 of the 109 fall, the lowest −0.061; `open` +0.178,
//! +0.159, 3 fall, −0.276; `soft` +0.165, +0.149, 8 fall, −0.454; `128
//! px` +0.051, +0.042, 13 fall, −0.248; `two` +0.063, +0.043, 9 fall,
//! −0.152. The best set of every cell reaches +0.220 and +0.083 at the
//! least, and of the 1306 tiles 168 fall with `128 px` and 135 with
//! `two`. The best single set of an exposure is `open` on 78, `soft` on
//! 26, `ring` on 2 and today's on 3. The three that fall with `ring` and
//! with `open` are a chart of a checkerboard a few photosites fine, a
//! woven fabric and a grid of small dots, the last two filling the frame.
//!
//! What gains on `apart` is noise. Of the noise of the green photosite it
//! stands on, the luminance of today's set takes 0.893, `ring` 0.869,
//! `open` 0.831 and `soft` 0.812, mean of the 109; the variance of that
//! noise is 0.442 in sRGB 0..255. The squared error of today's set on
//! `apart` is 0.699 in the mean, and 0.355 of it is that noise and 0.110
//! the noise of the other green in the truth. `ring`, `open` and `soft`
//! lower the error by 0.013, 0.029 and 0.027; they take 0.018, 0.047 and
//! 0.061 less of the photosite's own noise, and everything else, the
//! noise of the photosites around and what the separation gets wrong,
//! grows by 0.005, 0.018 and 0.034, on 100 or 101 of the 109. The two
//! were not told apart.
//!
//! What a wider set does to the chrominance, the plates and the negative
//! behind a filter is in `mosaic_farbe`. `apart` has no red or blue
//! photosite; what the sets do there is known from `exposure` alone,
//! which says too little of a set that takes less noise. All
//! 109 are one camera at one sensitivity, and 108 one lens. The nine are
//! five scenes: three of them are one tree, two one station, two one
//! building. Four of the nine were named before any was judged, by 70 %
//! of the 16 px blocks holding still, and the other five added after
//! that; `greens`, `reds, blues` and `apart` were written after the first
//! 18 of the 109 had been seen on `exposure`.
//!
//! The softness of the fields is a Gaussian laid over the camera's own.
//! A cell that takes another set than its neighbour leaves a seam, which
//! this does not judge, and nothing here measures the colour.
//!
//!     cargo run --release -p mimizan-core --example mosaic_lokal
//!     cargo run --release -p mimizan-core --example mosaic_lokal -- --raw testdata/nikon/*.NEF
//!     cargo run --release -p mimizan-core --example mosaic_lokal -- --shift testdata/shift/a7r3_indoor
//!     cargo run --release -p mimizan-core --example mosaic_lokal -- --rows

use mimizan_core::cfa::{BayerPhase, Color};
use mimizan_core::dubois::{separate_dubois, DuboisParams};
use mimizan_core::ingest::{ingest, IngestParams, Mosaic, NoiseModel};
use mimizan_core::kodak;
use mimizan_core::plane::Plane;
use mimizan_core::synth::Rgb;
use mimizan_core::usm::gaussian_blur;
use rayon::prelude::*;
use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use std::path::{Path, PathBuf};

const BORDER: usize = 16;
const N: usize = 64;
const STEP: usize = 32;
/// A picture rose or fell when it moved by more than this, dB.
const MOVED: f64 = 0.0005;

const KINDS: [&str; 9] = ["0", "0.5", "0.75", "1", "mid", "rim", "ramp", "bin 2", "bin 4"];
/// The first seven ways choose the cuts; the binned ones are only judged.
const FITTED: usize = 7;
/// A camera exposure is judged in tiles of about this many pixels a side.
const TILE: usize = 2048;
/// The readings: the whole picture, then blocks around the cell.
const READS: [&str; 4] = ["whole", "64 px", "128 px", "192 px"];
/// The reading the rule with two classes of cells uses.
const TWO_READ: usize = 2;
/// The columns: one rule per reading, then the rule with two classes.
const COLUMNS: [&str; 5] = ["whole", "64 px", "128 px", "192 px", "two"];

/// The grid of the cuts: 0.30, 0.31, … 1.00.
const CUT_FROM: f64 = 0.30;
const CUT_STEP: f64 = 0.01;
const CUTS: usize = 71;

/// The Gaussians of [`field`], in pixels of the camera mosaic. At a
/// quarter they leave the picture 0.25, 0.5 and 1 px soft.
const FIELDS: [f64; 3] = [1.0, 2.0, 4.0];

/// Today's set, then `ring`, `open` and `soft` of `mosaic_weich`.
fn sets() -> [DuboisParams; 4] {
    let d = DuboisParams::default();
    let open = DuboisParams { c1_narrow: 0.13, c1_wide: 0.32, ring_power: 1.0, ring_tensor: 0.4, ..d };
    [
        d,
        DuboisParams { ring_power: 1.0, ring_tensor: 0.4, ..d },
        open,
        DuboisParams { c2_narrow: 0.13, c1_narrow: 0.16, transition: 0.20, ..open },
    ]
}

fn png_files(dir: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{dir}: {e}"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    v.sort();
    v
}

fn db(sse: f64, n: f64) -> f64 {
    10.0 * (255.0 * 255.0 * n / sse).log10()
}

/// Cells across `len` pixels: one per block that fits, the last one
/// reaching to the border.
fn cells(len: usize) -> usize {
    (len - N) / STEP + 1
}

/// The pixels of cell `c` of `n` along one side of `len` pixels.
fn cell_span(c: usize, n: usize, len: usize) -> std::ops::Range<usize> {
    BORDER + c * STEP..if c + 1 == n { len - BORDER } else { BORDER + (c + 1) * STEP }
}

/// Squared error of `lum` in every cell, at all photosites or only at the
/// green ones of an RGGB mosaic.
fn cell_sse(lum: &Plane, truth: &Plane, nx: usize, ny: usize, greens: bool) -> Vec<f64> {
    let (w, h) = (lum.width, lum.height);
    let mut sse = vec![0.0; nx * ny];
    for y in BORDER..h - BORDER {
        let cy = ((y - BORDER) / STEP).min(ny - 1);
        let (l, t) = (lum.row(y), truth.row(y));
        for x in (BORDER..w - BORDER).filter(|x| !greens || (x + y) % 2 == 1) {
            let cx = ((x - BORDER) / STEP).min(nx - 1);
            let d = 255.0 * (kodak::srgb_encode(l[x]) - kodak::srgb_encode(t[x]));
            sse[cy * nx + cx] += d * d;
        }
    }
    sse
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

/// What is summed over every block. The mean of each of the four
/// photosite kinds is taken out of a block first.
struct Blocks {
    /// In the two strips at 0.06–0.13 c/px: what the two C2 copies share.
    shared: Vec<f64>,
    /// In the same strips: the copy across its carrier.
    across: Vec<f64>,
    /// The C1 copy at 0.06–0.13 c/px from its carrier, and at 0.20–0.32.
    near: Vec<f64>,
    far: Vec<f64>,
}

fn blocks(mosaic: &Mosaic, nx: usize, ny: usize) -> Blocks {
    const STRIP: f64 = 0.05;
    let half = (N / 2) as isize;
    let m = &mosaic.plane;
    let c = mosaic.phase.expect("bayer").carriers();
    let sign = c.a * c.b;
    let fft = FftPlanner::<f64>::new().plan_fft_forward(N);
    let hann: Vec<f64> =
        (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()).collect();
    let zeros = || vec![0.0; nx * ny];
    let mut out = Blocks { shared: zeros(), across: zeros(), near: zeros(), far: zeros() };
    let mut data = vec![Complex::new(0.0, 0.0); N * N];
    for by in 0..ny {
        for bx in 0..nx {
            let (x0, y0) = (bx * STEP, by * STEP);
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
            fft2(fft.as_ref(), &mut data, N);
            let at = |du: isize, dv: isize| {
                data[dv.rem_euclid(N as isize) as usize * N + du.rem_euclid(N as isize) as usize]
            };
            let block = by * nx + bx;
            for dv in -half..half {
                for du in -half..half {
                    let (fu, fv) = (du.abs() as f64 / N as f64, dv.abs() as f64 / N as f64);
                    let a = at(du + half, dv);
                    let b = at(du, dv + half);
                    let x = sign * (a * b.conj()).re;
                    // Copy a is crossed by a horizontal offset, copy b by a vertical one.
                    for (off, other, copy) in [(fu, fv, a.norm_sqr()), (fv, fu, b.norm_sqr())] {
                        if other <= STRIP && (0.06..0.13).contains(&off) {
                            out.shared[block] += x;
                            out.across[block] += copy;
                        }
                    }
                    let d = at(du + half, dv + half).norm_sqr();
                    let r = fu.max(fv);
                    if (0.06..0.13).contains(&r) {
                        out.near[block] += d;
                    } else if (0.20..0.32).contains(&r) {
                        out.far[block] += d;
                    }
                }
            }
        }
    }
    out
}

/// The luminance each of the four sets makes of an RGGB mosaic.
fn luminances(mosaic: &Mosaic) -> [Plane; 4] {
    sets().map(|p| separate_dubois(mosaic, BayerPhase::RGGB, &p).lum)
}

/// One picture taken one way, cell by cell.
#[derive(Clone)]
struct Pic {
    stem: String,
    kind: usize,
    /// Photosites that are judged.
    n: f64,
    /// Which part of the photosites of a cell is judged: all, or the half
    /// that is green.
    part: f64,
    nx: usize,
    ny: usize,
    /// Squared error of each set in each cell, sRGB 0..255: `[set][cell]`.
    sse: [Vec<f64>; 4],
    /// The reading of the whole picture.
    whole: f64,
    /// The step of the grid each reading has reached in each cell:
    /// `[reading][cell]`.
    steps: Vec<Vec<usize>>,
    /// `spread` of each cell.
    spread: Vec<f64>,
}

/// `num` against `den`, each summed over the blocks up to `reach` away
/// from every cell.
fn around(num: &[f64], den: &[f64], nx: usize, ny: usize, reach: isize) -> Vec<f64> {
    let mut out = Vec::with_capacity(nx * ny);
    for cy in 0..ny as isize {
        for cx in 0..nx as isize {
            let (mut s, mut a) = (0.0, 0.0);
            for y in (cy - reach).max(0)..=(cy + reach).min(ny as isize - 1) {
                for x in (cx - reach).max(0)..=(cx + reach).min(nx as isize - 1) {
                    s += num[y as usize * nx + x as usize];
                    a += den[y as usize * nx + x as usize];
                }
            }
            out.push(if a > 0.0 { s / a } else { f64::NAN });
        }
    }
    out
}

impl Pic {
    fn new(rgb: &Rgb, noise: NoiseModel, stem: &str, kind: usize) -> Pic {
        let mosaic = kodak::mosaic_rgb(rgb, BayerPhase::RGGB, noise, stem).mosaic;
        Pic::of(&rgb.luminance(), &mosaic, stem, kind)
    }

    /// An RGGB mosaic against the luminance it should give.
    fn of(truth: &Plane, mosaic: &Mosaic, stem: &str, kind: usize) -> Pic {
        Pic::with(&luminances(mosaic), truth, mosaic, stem, kind)
    }

    /// The same from the four luminances of the mosaic.
    fn with(lums: &[Plane; 4], truth: &Plane, mosaic: &Mosaic, stem: &str, kind: usize) -> Pic {
        let (w, h) = (truth.width, truth.height);
        let (nx, ny) = (cells(w), cells(h));
        let sse = [0, 1, 2, 3].map(|s| cell_sse(&lums[s], truth, nx, ny, false));
        let n = ((w - 2 * BORDER) * (h - 2 * BORDER)) as f64;
        let b = blocks(mosaic, nx, ny);
        let (shared, across): (f64, f64) = (b.shared.iter().sum(), b.across.iter().sum());
        let whole = if across > 0.0 { shared / across } else { f64::NAN };
        let mut steps = vec![vec![step_of(whole); nx * ny]];
        for reach in 0..3 {
            steps.push(around(&b.shared, &b.across, nx, ny, reach).into_iter().map(step_of).collect());
        }
        let spread = around(&b.far, &b.near, nx, ny, 1);
        Pic { stem: stem.to_string(), kind, n, part: 1.0, nx, ny, sse, whole, steps, spread }
    }

    /// The same picture, judged against `truth` at the green photosites of
    /// its mosaic alone.
    fn at_greens(&self, lums: &[Plane; 4], truth: &Plane) -> Pic {
        let sse = [0, 1, 2, 3].map(|s| cell_sse(&lums[s], truth, self.nx, self.ny, true));
        Pic { sse, n: self.n / 2.0, part: 0.5, ..self.clone() }
    }

    /// What of this picture is not in `part` of it: the red and the blue
    /// photosites when `part` is the green ones.
    fn without(&self, part: &Pic) -> Pic {
        let sse = [0, 1, 2, 3].map(|s| self.sse[s].iter().zip(&part.sse[s]).map(|(a, b)| a - b).collect());
        Pic { sse, n: self.n - part.n, part: self.part - part.part, ..self.clone() }
    }

    /// The same picture of `w`×`h` pixels, judged only in the cells
    /// `counts` names.
    fn only(
        &self,
        w: usize,
        h: usize,
        counts: &dyn Fn(std::ops::Range<usize>, std::ops::Range<usize>) -> bool,
    ) -> Pic {
        let mut sse = self.sse.clone();
        let mut n = 0.0;
        for cy in 0..self.ny {
            for cx in 0..self.nx {
                let (xs, ys) = (cell_span(cx, self.nx, w), cell_span(cy, self.ny, h));
                if counts(xs.clone(), ys.clone()) {
                    n += self.part * (xs.len() * ys.len()) as f64;
                } else {
                    sse.iter_mut().for_each(|s| s[cy * self.nx + cx] = 0.0);
                }
            }
        }
        Pic { sse, n, ..self.clone() }
    }

    fn total(&self, set: usize) -> f64 {
        self.sse[set].iter().sum()
    }

    /// dB over today's set of a squared error summed over the picture.
    fn gain(&self, sse: f64) -> f64 {
        let today = self.total(0);
        db(sse, self.n) - db(today, self.n)
    }

    /// Squared error when every cell takes its best set.
    fn cell_best(&self) -> f64 {
        (0..self.nx * self.ny).map(|c| (0..4).map(|s| self.sse[s][c]).fold(f64::INFINITY, f64::min)).sum()
    }

    /// What the best single set of the picture gives, and what the best set
    /// of every cell gives.
    fn best(&self) -> (f64, f64) {
        let whole = (0..4).map(|s| self.total(s)).fold(f64::INFINITY, f64::min);
        (self.gain(whole), self.gain(self.cell_best()))
    }
}

/// Which step of the grid a reading has reached: 0 below the first cut,
/// `CUTS` from the last one on.
fn step_of(r: f64) -> usize {
    if !r.is_finite() || r < CUT_FROM {
        0
    } else {
        ((((r - CUT_FROM) / CUT_STEP + 1e-9).floor() as usize) + 1).min(CUTS)
    }
}

/// From which step of the grid `ring`, `open` and `soft` are taken. Step
/// `CUTS + 1` is never.
type Cuts = [usize; 3];

const NEVER: Cuts = [CUTS + 1; 3];

fn cut_value(step: usize) -> f64 {
    if step > CUTS {
        f64::INFINITY
    } else {
        CUT_FROM + CUT_STEP * (step - 1) as f64
    }
}

fn set_of(step: usize, cuts: Cuts) -> usize {
    cuts.iter().filter(|c| step >= **c).count()
}

/// A rule: a reading and its three cuts. With a finite `spread`, the cells
/// whose `spread` is below it take the cuts `low` and the others the cuts
/// `high`; otherwise every cell takes `low`.
#[derive(Clone, Copy)]
struct Rule {
    read: usize,
    spread: f64,
    low: Cuts,
    high: Cuts,
}

impl Rule {
    fn is_low(&self, spread: f64) -> bool {
        !self.spread.is_finite() || spread < self.spread
    }

    /// Squared error when every cell takes the set the rule names.
    fn sse(&self, pic: &Pic) -> f64 {
        let steps = &pic.steps[self.read];
        (0..steps.len())
            .map(|c| {
                let cuts = if self.is_low(pic.spread[c]) { self.low } else { self.high };
                pic.sse[set_of(steps[c], cuts)][c]
            })
            .sum()
    }

    /// dB over today's set when every cell takes the set the rule names.
    fn gain(&self, pic: &Pic) -> f64 {
        pic.gain(self.sse(pic))
    }

    fn text(&self) -> String {
        let cuts = |c: Cuts| {
            format!("ring {:.2}, open {:.2}, soft {:.2}", cut_value(c[0]), cut_value(c[1]), cut_value(c[2]))
        };
        if self.spread.is_finite() {
            format!("spread below {:.2}: {}; from there: {}", self.spread, cuts(self.low), cuts(self.high))
        } else {
            cuts(self.low)
        }
    }
}

/// Some cells of one picture under one reading: for each set, the squared
/// error of the cells below each step of the grid.
struct Table {
    below: [Vec<f64>; 4],
    today: f64,
    n: f64,
}

impl Table {
    fn new(pic: &Pic, read: usize, keep: impl Fn(usize) -> bool) -> Table {
        let steps = &pic.steps[read];
        let below = [0, 1, 2, 3].map(|set| {
            let mut at = vec![0.0; CUTS + 1];
            for (c, step) in steps.iter().enumerate() {
                if keep(c) {
                    at[*step] += pic.sse[set][c];
                }
            }
            let mut below = vec![0.0; CUTS + 2];
            for k in 0..=CUTS {
                below[k + 1] = below[k] + at[k];
            }
            below
        });
        Table { today: pic.total(0), n: pic.n, below }
    }

    /// Squared error of these cells when each takes the set its step names.
    fn sse(&self, cuts: Cuts) -> f64 {
        let b = &self.below;
        b[0][cuts[0]]
            + (b[1][cuts[1]] - b[1][cuts[0]])
            + (b[2][cuts[2]] - b[2][cuts[1]])
            + (b[3][CUTS + 1] - b[3][cuts[2]])
    }

    /// dB over today's set of the picture, `rest` being the squared error
    /// of its other cells.
    fn gain(&self, cuts: Cuts, rest: f64) -> f64 {
        db(self.sse(cuts) + rest, self.n) - db(self.today, self.n)
    }
}

fn mean(v: impl Iterator<Item = f64>) -> f64 {
    let (mut s, mut n) = (0.0, 0usize);
    for x in v {
        s += x;
        n += 1;
    }
    if n == 0 {
        f64::NAN
    } else {
        s / n as f64
    }
}

/// The three cuts that raise the mean of the collections' mean gains most,
/// and that mean. `rest` is the squared error of the cells that are not in
/// the tables: `[collection][picture]`.
fn fit(train: &[Vec<Table>], rest: &[Vec<f64>]) -> (Cuts, f64) {
    let score = |cuts: Cuts| {
        mean(
            train
                .iter()
                .zip(rest)
                .map(|(tables, rest)| mean(tables.iter().zip(rest).map(|(t, r)| t.gain(cuts, *r)))),
        )
    };
    (1..=CUTS + 1)
        .into_par_iter()
        .map(|ring| {
            let mut best = (NEVER, f64::NEG_INFINITY);
            for open in ring..=CUTS + 1 {
                for soft in open..=CUTS + 1 {
                    let g = score([ring, open, soft]);
                    if g > best.1 {
                        best = ([ring, open, soft], g);
                    }
                }
            }
            best
        })
        .reduce(|| (NEVER, f64::NEG_INFINITY), |x, y| if y.1 > x.1 { y } else { x })
}

/// The rule of one reading for all the cells.
fn fit_one(train: &[&[Pic]], read: usize) -> Rule {
    let tables: Vec<Vec<Table>> =
        train.iter().map(|pics| pics.par_iter().map(|p| Table::new(p, read, |_| true)).collect()).collect();
    let rest: Vec<Vec<f64>> = train.iter().map(|pics| vec![0.0; pics.len()]).collect();
    Rule { read, spread: f64::INFINITY, low: fit(&tables, &rest).0, high: NEVER }
}

/// The rule of one reading with two classes of cells. The cut of `spread`
/// is tried at 17 quantiles of the cells, from the tenth part to nine
/// tenths; the cuts of the two classes are chosen in turn until they stay.
fn fit_two(train: &[&[Pic]], read: usize) -> Rule {
    let mut spreads: Vec<f64> = train
        .iter()
        .flat_map(|pics| pics.iter().flat_map(|p| p.spread.iter().copied()))
        .filter(|f| f.is_finite())
        .collect();
    spreads.sort_by(f64::total_cmp);
    let mut best = (Rule { read, spread: f64::INFINITY, low: NEVER, high: NEVER }, f64::NEG_INFINITY);
    for q in 0..17 {
        let spread = spreads[(spreads.len() - 1) * (2 + q) / 20];
        let class = |low: bool| -> Vec<Vec<Table>> {
            train
                .iter()
                .map(|pics| {
                    pics.par_iter().map(|p| Table::new(p, read, |c| (p.spread[c] < spread) == low)).collect()
                })
                .collect()
        };
        let (lows, highs) = (class(true), class(false));
        let rest = |tables: &[Vec<Table>], cuts: Cuts| -> Vec<Vec<f64>> {
            tables.iter().map(|t| t.iter().map(|t| t.sse(cuts)).collect()).collect()
        };
        let mut rule = Rule { read, spread, low: NEVER, high: NEVER };
        let mut score = f64::NEG_INFINITY;
        for _ in 0..4 {
            let low = fit(&lows, &rest(&highs, rule.high)).0;
            let (high, s) = fit(&highs, &rest(&lows, low));
            let stays = low == rule.low && high == rule.high;
            (rule.low, rule.high, score) = (low, high, s);
            if stays {
                break;
            }
        }
        if score > best.1 {
            best = (rule, score);
        }
    }
    best.0
}

/// The rules of all the columns.
fn fit_all(train: &[&[Pic]]) -> Vec<Rule> {
    let mut rules: Vec<Rule> = (0..READS.len()).map(|read| fit_one(train, read)).collect();
    rules.push(fit_two(train, TWO_READ));
    rules
}

/// `n`×`n` pixels as one: the picture a perfect lens would give a sensor
/// of that many fewer pixels.
fn binned(rgb: &Rgb, n: usize) -> Rgb {
    let bin = |p: &Plane| {
        let (w, h) = (p.width / n, p.height / n);
        let mut out = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                let sum: f64 = (0..n * n).map(|i| p.at(n * x + i % n, n * y + i / n)).sum();
                out.set(x, y, sum / (n * n) as f64);
            }
        }
        out
    };
    Rgb { r: bin(&rgb.r), g: bin(&rgb.g), b: bin(&rgb.b) }
}

/// The ways a picture is taken.
fn kinds(sharp: &Rgb) -> Vec<Rgb> {
    let blurred = |sigma: f64| Rgb {
        r: gaussian_blur(&sharp.r, sigma),
        g: gaussian_blur(&sharp.g, sigma),
        b: gaussian_blur(&sharp.b, sigma),
    };
    let (b05, b075, b10, b15) = (blurred(0.5), blurred(0.75), blurred(1.0), blurred(1.5));
    let (w, h) = (sharp.r.width, sharp.r.height);
    // 1 inside an ellipse of a fifth of the area, 0 outside, a smooth step between.
    let inside = |x: usize, y: usize| {
        let dx = (x as f64 + 0.5 - w as f64 / 2.0) / (0.25 * w as f64);
        let dy = (y as f64 + 0.5 - h as f64 / 2.0) / (0.25 * h as f64);
        let t = ((1.1 - (dx * dx + dy * dy).sqrt()) / 0.2).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mix = |weights: &dyn Fn(usize, usize) -> [f64; 4]| {
        let mut out = Rgb::new(w, h);
        let levels = [sharp, &b05, &b10, &b15];
        for y in 0..h {
            for x in 0..w {
                let wt = weights(x, y);
                let plane = |pick: fn(&Rgb) -> &Plane| {
                    levels.iter().zip(wt).map(|(l, k)| if k > 0.0 { k * pick(l).at(x, y) } else { 0.0 }).sum()
                };
                out.set(x, y, plane(|l| &l.r), plane(|l| &l.g), plane(|l| &l.b));
            }
        }
        out
    };
    let mid = mix(&|x, y| [inside(x, y), 0.0, 1.0 - inside(x, y), 0.0]);
    let rim = mix(&|x, y| [1.0 - inside(x, y), 0.0, inside(x, y), 0.0]);
    let ramp = mix(&|x, _| {
        let t = 3.0 * x as f64 / (w - 1) as f64;
        let i = (t.floor() as usize).min(2);
        let mut wt = [0.0; 4];
        wt[i] = 1.0 - (t - i as f64);
        wt[i + 1] = t - i as f64;
        wt
    });
    vec![sharp.clone(), b05, b075, b10, mid, rim, ramp, binned(sharp, 2), binned(sharp, 4)]
}

fn pics_of(file: &Path) -> Vec<Pic> {
    let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
    let sharp = kodak::load_srgb8(file).expect("png");
    kinds(&sharp)
        .iter()
        .enumerate()
        .map(|(kind, rgb)| Pic::new(rgb, kodak::quantisation_noise(), &stem, kind))
        .collect()
}

struct Set {
    name: &'static str,
    /// The ways that choose the cuts.
    pics: Vec<Pic>,
    /// The binned ways.
    binned: Vec<Pic>,
}

fn print_rules(rules: &[Rule]) {
    for (label, rule) in COLUMNS.iter().zip(rules) {
        println!("  {label:<8} {}", rule.text());
    }
}

fn print_folds(all: &[Set]) {
    println!(
        "== cuts chosen on two collections, judged on the third: mean dB over today's set, by the way the picture is taken"
    );
    for (held, set) in all.iter().enumerate() {
        let train: Vec<&[Pic]> =
            all.iter().enumerate().filter(|(i, _)| *i != held).map(|(_, s)| s.pics.as_slice()).collect();
        let rules = fit_all(&train);
        println!("\n{}", set.name);
        print_rules(&rules);
        // `[column][picture]`.
        let gains: Vec<Vec<f64>> =
            rules.iter().map(|r| set.pics.par_iter().map(|p| r.gain(p)).collect()).collect();
        print!("  {:<6} {:>8}", "", "today");
        for c in COLUMNS {
            print!(" {c:>8}");
        }
        println!(" {:>14} {:>12}", "picture's best", "cell's best");
        let line = |label: &str, keep: &dyn Fn(&Pic) -> bool| {
            let rows: Vec<usize> = (0..set.pics.len()).filter(|i| keep(&set.pics[*i])).collect();
            print!(
                "  {label:<6} {:>8.3}",
                mean(rows.iter().map(|i| db(set.pics[*i].total(0), set.pics[*i].n)))
            );
            for g in &gains {
                print!(" {:>+8.3}", mean(rows.iter().map(|i| g[*i])));
            }
            println!(
                " {:>+14.3} {:>+12.3}",
                mean(rows.iter().map(|i| set.pics[*i].best().0)),
                mean(rows.iter().map(|i| set.pics[*i].best().1))
            );
        };
        for (kind, label) in KINDS.iter().enumerate().take(FITTED) {
            line(label, &|p| p.kind == kind);
        }
        line("all", &|_| true);
        print!("  {:<6} {:>8}", "fell", "");
        for g in &gains {
            print!(" {:>8}", g.iter().filter(|g| **g < -MOVED).count());
        }
        println!("   of {}", set.pics.len());
        for (label, g) in COLUMNS.iter().zip(&gains) {
            let (i, g) = g.iter().enumerate().min_by(|x, y| x.1.total_cmp(y.1)).expect("rows");
            println!("  worst by {label:<8} {} {} {g:+.3}", set.pics[i].stem, KINDS[set.pics[i].kind]);
        }
        println!("  binned, not in any cut:");
        for (kind, label) in KINDS.iter().enumerate().skip(FITTED) {
            let rows: Vec<&Pic> = set.binned.iter().filter(|p| p.kind == kind).collect();
            print!("  {label:<6} {:>8.3}", mean(rows.iter().map(|p| db(p.total(0), p.n))));
            for r in &rules {
                print!(" {:>+8.3}", mean(rows.iter().map(|p| r.gain(p))));
            }
            println!(
                " {:>+14.3} {:>+12.3}",
                mean(rows.iter().map(|p| p.best().0)),
                mean(rows.iter().map(|p| p.best().1))
            );
        }
    }
}

/// Every 4x4 block of a camera mosaic as one RGB pixel, the four R and
/// the four B sites of a block weighed 3 to 1 on each axis by their
/// distance to its middle, so that all three colours have their centre of
/// mass there.
fn quarter(mosaic: &Mosaic, phase: BayerPhase) -> Rgb {
    let (w, h) = (mosaic.plane.width / 4, mosaic.plane.height / 4);
    let mut rgb = Rgb::new(w, h);
    let near = |d: usize| if d == 1 || d == 2 { 3.0 } else { 1.0 };
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut weight) = ([0.0; 3], [0.0; 3]);
            for dy in 0..4 {
                for dx in 0..4 {
                    let v = mosaic.plane.at(4 * x + dx, 4 * y + dy).clamp(0.0, 1.0);
                    let (c, wt) = match phase.color_at(4 * x + dx, 4 * y + dy) {
                        Color::R => (0, near(dx) * near(dy)),
                        Color::G => (1, 1.0),
                        Color::B => (2, near(dx) * near(dy)),
                    };
                    sum[c] += wt * v;
                    weight[c] += wt;
                }
            }
            rgb.set(x, y, sum[0] / weight[0], sum[1] / weight[1], sum[2] / weight[2]);
        }
    }
    rgb
}

/// A camera mosaic as a smooth RGB picture at a quarter of its size: every
/// colour is the mean of its own sites under one Gaussian of `sigma`
/// pixels of the mosaic, centred on the middle of each 4x4 block. All
/// three colours lie on one spot and are equally soft, and the noise of
/// many sites is averaged.
fn field(mosaic: &Mosaic, phase: BayerPhase, sigma: f64) -> Rgb {
    let (fw, fh) = (mosaic.plane.width, mosaic.plane.height);
    let (w, h) = (fw / 4, fh / 4);
    let plane = |colour: Color| {
        let (mut value, mut there) = (Plane::zeros(fw, fh), Plane::zeros(fw, fh));
        for y in 0..fh {
            for x in 0..fw {
                if phase.color_at(x, y) == colour {
                    value.set(x, y, mosaic.plane.at(x, y).clamp(0.0, 1.0));
                    there.set(x, y, 1.0);
                }
            }
        }
        let (value, there) = (gaussian_blur(&value, sigma), gaussian_blur(&there, sigma));
        let mut out = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                let middle = |p: &Plane| {
                    p.at(4 * x + 1, 4 * y + 1)
                        + p.at(4 * x + 2, 4 * y + 1)
                        + p.at(4 * x + 1, 4 * y + 2)
                        + p.at(4 * x + 2, 4 * y + 2)
                };
                out.set(x, y, middle(&value) / middle(&there));
            }
        }
        out
    };
    Rgb { r: plane(Color::R), g: plane(Color::G), b: plane(Color::B) }
}

fn print_raw(files: &[PathBuf], rules: &[Rule]) {
    println!(
        "\n== camera files at a quarter, colours on one spot, with the cuts of all the collections (dB over today's set)"
    );
    print!("{:<26} {:>8} {:>6}", "", "today", "reads");
    for c in COLUMNS {
        print!(" {c:>8}");
    }
    print!(" {:>14} {:>12}  ", "picture's best", "cell's best");
    println!("{:>8} {:>7} {:>7}", "ring", "open", "soft");
    // Per way of taking the file: the columns of every file, to be averaged.
    let mut columns: Vec<(String, Vec<Vec<f64>>)> = Vec::new();
    for file in files {
        let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
        let full = match mimizan_core::pipeline::decode(file)
            .and_then(|frame| ingest(&frame, &IngestParams::default()))
        {
            Ok(m) if m.phase.is_some() => m,
            Ok(_) => {
                println!("{stem}: not a Bayer file, left out");
                continue;
            }
            Err(e) => {
                println!("{stem}: {e}, left out");
                continue;
            }
        };
        let phase = full.phase.expect("phase");
        let mut ways = vec![("blocks".to_string(), quarter(&full, phase))];
        for sigma in FIELDS {
            ways.push((format!("field {sigma}"), field(&full, phase, sigma)));
        }
        for (i, (way, rgb)) in ways.into_iter().enumerate() {
            let pic = Pic::new(&rgb, full.noise, &stem, 0);
            let (whole, cell) = pic.best();
            let mut row = vec![db(pic.total(0), pic.n), pic.whole];
            row.extend(rules.iter().map(|r| r.gain(&pic)));
            row.extend([whole, cell]);
            row.extend((1..4).map(|set| pic.gain(pic.total(set))));
            print_raw_row(&format!("{stem} {way}"), &row);
            if columns.len() <= i {
                columns.push((way, Vec::new()));
            }
            columns[i].1.push(row);
        }
    }
    println!("mean of the files:");
    for (way, rows) in &columns {
        let row: Vec<f64> = (0..rows[0].len()).map(|k| mean(rows.iter().map(|r| r[k]))).collect();
        print_raw_row(way, &row);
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

    /// The `tw`×`th` pixels from `(x0, y0)` on: the truth and the mosaic.
    fn tile(&self, x0: usize, y0: usize, tw: usize, th: usize) -> (Rgb, Mosaic) {
        let word = |b: &[u8], i: usize| f64::from(u16::from_be_bytes([b[2 * i], b[2 * i + 1]])) / 65535.0;
        let mut truth = Rgb::new(tw, th);
        let mut mosaic =
            kodak::mosaic_rgb(&truth, BayerPhase::RGGB, NoiseModel::default(), "exposure").mosaic;
        for y in 0..th {
            for x in 0..tw {
                let i = (y0 + y) * self.w + x0 + x;
                truth.set(
                    x,
                    y,
                    word(&self.truth, 3 * i),
                    word(&self.truth, 3 * i + 1),
                    word(&self.truth, 3 * i + 2),
                );
                mosaic.plane.set(x, y, word(&self.mosaic, i));
            }
        }
        (truth, mosaic)
    }
}

/// The ways an exposure with a pixel-shift truth is judged.
const JUDGED: [&str; 6] = ["exposure", "greens", "reds, blues", "apart", "as a scene", "all cells"];
const GREENS: usize = 1;
const APART: usize = 3;
/// Which of them is judged in every cell.
const EVERY_CELL: usize = 5;
/// Of which of them more than the mean is said over many exposures.
const SUMMED_UP: [usize; 2] = [0, APART];

fn print_shift(names: &[PathBuf], rules: &[Rule]) {
    println!(
        "\n== exposures at their own size against a pixel-shift series, with the cuts of all the collections (dB over today's set)"
    );
    print!("{:<26} {:>8} {:>6}", "", "today", "reads");
    for c in COLUMNS {
        print!(" {c:>8}");
    }
    print!(" {:>14} {:>12}  ", "picture's best", "cell's best");
    println!("{:>8} {:>7} {:>7}", "ring", "open", "soft");
    let mut rows: [Vec<Vec<f64>>; 6] = Default::default();
    let mut still_share = Vec::new();
    let mut own_noise: Vec<[f64; 5]> = Vec::new();
    for name in names {
        let exposure = match Exposure::read(name) {
            Ok(e) => e,
            Err(e) => {
                println!("{e}, left out");
                continue;
            }
        };
        let stem = name.file_name().unwrap().to_string_lossy().into_owned();
        let across = |len: usize| ((len as f64 / TILE as f64).round() as usize).max(1);
        let (tx, ty) = (across(exposure.w), across(exposure.h));
        // Even, so that every tile starts on a red photosite.
        let (tw, th) = ((exposure.w / tx) & !1, (exposure.h / ty) & !1);
        let tiles: Vec<([Pic; 6], f64)> = (0..tx * ty)
            .into_par_iter()
            .map(|t| {
                let (x0, y0) = (t % tx * tw, t / tx * th);
                let (rgb, mosaic) = exposure.tile(x0, y0, tw, th);
                let truth = rgb.luminance();
                let scene = kodak::mosaic_rgb(&rgb, BayerPhase::RGGB, NoiseModel::default(), &stem).mosaic;
                let still = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| {
                    ys.clone()
                        .all(|y| xs.clone().all(|x| exposure.still[(y0 + y) * exposure.w + x0 + x] == 255))
                };
                let lums = luminances(&mosaic);
                let all = Pic::with(&lums, &truth, &mosaic, &stem, 0);
                // At a green photosite of the exposure the truth without the
                // exposure's own green: its other green counted twice.
                let mut apart = truth.clone();
                for y in 0..th {
                    for x in (0..tw).filter(|x| (x + y) % 2 == 1) {
                        apart.set(x, y, truth.at(x, y) + (rgb.g.at(x, y) - mosaic.plane.at(x, y)) / 2.0);
                    }
                }
                let greens = all.at_greens(&lums, &truth);
                // How far the two truths are apart in the still cells.
                let differ: f64 = cell_sse(&apart, &truth, all.nx, all.ny, true)
                    .iter()
                    .enumerate()
                    .filter(|(c, _)| {
                        still(cell_span(c % all.nx, all.nx, tw), cell_span(c / all.nx, all.ny, th))
                    })
                    .map(|(_, d)| d)
                    .sum();
                let judged = [
                    all.only(tw, th, &still),
                    greens.only(tw, th, &still),
                    all.without(&greens).only(tw, th, &still),
                    all.at_greens(&lums, &apart).only(tw, th, &still),
                    Pic::of(&truth, &scene, &stem, 0).only(tw, th, &still),
                    all,
                ];
                (judged, differ)
            })
            .collect();
        let judged = |k: usize| tiles.iter().map(|t| &t.0[k]).filter(|p| p.n > 0.0).collect::<Vec<&Pic>>();
        let pixels = |k: usize| judged(k).iter().map(|p| p.n).sum::<f64>();
        if judged(0).is_empty() {
            println!("{stem}: nothing held still, left out");
            continue;
        }
        println!(
            "{stem}: {}x{}, {} tiles, {:.1} % of the cells held still",
            exposure.w,
            exposure.h,
            tiles.len(),
            100.0 * pixels(0) / pixels(EVERY_CELL)
        );
        for (k, label) in JUDGED.iter().enumerate() {
            let pics = judged(k);
            let sum = |f: &dyn Fn(&Pic) -> f64| pics.iter().map(|p| f(p)).sum::<f64>();
            let (n, today) = (sum(&|p| p.n), sum(&|p| p.total(0)));
            let gain = |sse: f64| db(sse, n) - db(today, n);
            let mut row = vec![db(today, n), mean(pics.iter().map(|p| p.whole))];
            row.extend(rules.iter().map(|r| gain(sum(&|p| r.sse(p)))));
            let totals = [1, 2, 3].map(|set| sum(&|p| p.total(set)));
            row.push(gain(totals.iter().copied().fold(today, f64::min)));
            row.push(gain(sum(&|p| p.cell_best())));
            row.extend(totals.map(gain));
            print_raw_row(&format!("  {label}"), &row);
            if SUMMED_UP.contains(&k) {
                print!("  tiles that fall, of {}:", pics.len());
                for (label, r) in COLUMNS.iter().zip(rules) {
                    print!("  {label} {}", pics.iter().filter(|p| r.gain(p) < -MOVED).count());
                }
                println!();
            }
            rows[k].push(row);
        }
        // `apart` and `greens` differ by the other green alone, which has
        // nothing of the exposure: over the squared difference of the two
        // truths, the error grows by 1 + 4a, where a is what the luminance
        // takes of the photosite's own noise.
        let differ: f64 = tiles.iter().map(|t| t.1).sum();
        let total = |k: usize, set: usize| judged(k).iter().map(|p| p.total(set)).sum::<f64>();
        let own = |set: usize| ((total(APART, set) - total(GREENS, set)) / differ - 1.0) / 4.0;
        let noise = [own(0), own(1), own(2), own(3), 8.0 * differ / pixels(GREENS)];
        print_own_noise(&noise);
        own_noise.push(noise);
        still_share.push(pixels(0) / pixels(EVERY_CELL));
    }
    let all: Vec<usize> = (0..still_share.len()).collect();
    let half: Vec<usize> = all.iter().copied().filter(|&i| still_share[i] >= HALF).collect();
    print_shift_over("the exposures", &rows, &own_noise, &all);
    if half.len() < all.len() {
        print_shift_over("the exposures with half of their cells still", &rows, &own_noise, &half);
    }
}

/// What the luminance of each set takes of the noise of the green
/// photosite it stands on, and the variance of that noise.
fn print_own_noise(noise: &[f64; 5]) {
    print!("  of a green photosite's own noise the luminance takes:");
    for (name, a) in ["today", "ring", "open", "soft"].iter().zip(noise) {
        print!("  {name} {a:.3}");
    }
    println!("; its variance {:.3}", noise[4]);
}

/// The share of its cells an exposure must have held still in to be among
/// those the second summary of `--shift` is taken over.
const HALF: f64 = 0.5;

/// What `--shift` says of the exposures `of` together: the mean of every
/// row, and of the rows `exposure` and `apart` the median, the ends and
/// how many fall.
fn print_shift_over(title: &str, rows: &[Vec<Vec<f64>>; 6], own_noise: &[[f64; 5]], of: &[usize]) {
    if of.len() < 2 {
        return;
    }
    println!("mean of {title}, {} of them:", of.len());
    let columns = rows[0][0].len();
    for (label, rows) in JUDGED.iter().zip(rows) {
        let row: Vec<f64> = (0..columns).map(|k| mean(of.iter().map(|&i| rows[i][k]))).collect();
        print_raw_row(&format!("  {label}"), &row);
    }
    print_own_noise(&[0, 1, 2, 3, 4].map(|k| mean(of.iter().map(|&i| own_noise[i][k]))));
    let n = of.len();
    for judged in SUMMED_UP {
        let sorted: Vec<Vec<f64>> = (0..columns)
            .map(|k| {
                let mut v: Vec<f64> = of.iter().map(|&i| rows[judged][i][k]).collect();
                v.sort_by(f64::total_cmp);
                v
            })
            .collect();
        let row = |f: &dyn Fn(&[f64]) -> f64| sorted.iter().map(|v| f(v)).collect::<Vec<f64>>();
        println!("`{}` of {title}:", JUDGED[judged]);
        print_raw_row("  median", &row(&|v| (v[(n - 1) / 2] + v[n / 2]) / 2.0));
        print_raw_row("  lowest", &row(&|v| v[0]));
        print_raw_row("  highest", &row(&|v| v[n - 1]));
        print!("  that fall:");
        let labels = COLUMNS.iter().chain(&["picture's best", "cell's best", "ring", "open", "soft"]);
        for (label, v) in labels.zip(&sorted[2..]) {
            if !label.ends_with("best") {
                print!("  {label} {}", v.iter().filter(|&&g| g < -MOVED).count());
            }
        }
        println!();
    }
}

fn print_raw_row(label: &str, row: &[f64]) {
    print!("{label:<26} {:>8.3} {:>6.3}", row[0], row[1]);
    for g in &row[2..2 + COLUMNS.len()] {
        print!(" {g:>+8.3}");
    }
    print!(" {:>+14.3} {:>+12.3}  ", row[2 + COLUMNS.len()], row[3 + COLUMNS.len()]);
    for g in &row[4 + COLUMNS.len()..] {
        print!(" {g:>+7.3}");
    }
    println!();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut all: Vec<Set> = Vec::new();
    for (name, dir) in
        [("kodak", "testdata/kodak"), ("mcmaster", "testdata/mcmaster"), ("urban100", "testdata/urban100")]
    {
        if !Path::new(dir).is_dir() {
            eprintln!("{dir}: not there, left out");
            continue;
        }
        let (pics, binned): (Vec<Pic>, Vec<Pic>) =
            png_files(dir).par_iter().flat_map_iter(|f| pics_of(f)).partition(|p| p.kind < FITTED);
        eprintln!("{name}: {} pictures", pics.len() / FITTED);
        all.push(Set { name, pics, binned });
    }
    if args.iter().any(|a| a == "--rows") {
        println!("set\tbild\tkind\ttoday\twhole");
        for set in &all {
            for p in &set.pics {
                let today = db(p.total(0), p.n);
                println!("{}\t{}\t{}\t{today:.4}\t{:.6}", set.name, p.stem, KINDS[p.kind], p.whole);
            }
        }
        return;
    }
    if all.len() < 2 {
        eprintln!("two collections are needed to choose a cut");
        return;
    }
    if all.len() == 3 {
        print_folds(&all);
    }
    let rules = fit_all(&all.iter().map(|s| s.pics.as_slice()).collect::<Vec<_>>());
    println!("\n== cuts chosen on all the collections");
    print_rules(&rules);
    // The names that follow a flag, up to the next flag.
    let after = |flag: &str| -> Option<Vec<PathBuf>> {
        let i = args.iter().position(|a| a == flag)?;
        Some(args[i + 1..].iter().take_while(|a| !a.starts_with("--")).map(PathBuf::from).collect())
    };
    if let Some(files) = after("--raw") {
        print_raw(&files, &rules);
    }
    if let Some(names) = after("--shift") {
        print_shift(&names, &rules);
    }
}
