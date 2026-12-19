//! How wide should the bands be? The noise and the corner of the mosaic say.
//!
//! `mosaic_wahl` found that the set of bands that is best moves with the
//! noise, well past `open`. This example lays a ladder of ten sets, reads
//! from the mosaic its noise and the power around the carrier of C1, and
//! takes for the whole mosaic the set the two say costs the luminance the
//! least. The ladder, the reading and the cost are those of
//! `mimizan_core::width`, which a development uses when its bands are
//! `auto`; this example judges them. A development reads the whole
//! mosaic and leaves out the blocks that hold a saturated photosite; the
//! mosaics here have none marked.
//!
//!     cargo run --release -p mimizan-core --example mosaic_breite
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --each testdata/kodak testdata/mcmaster
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --shift testdata/shift/*.still.pgm
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --look testdata/shift/ps200_101 16 944 944 look.png
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --raw testdata/nikon/*.NEF
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --raw-sets testdata/nikon/z5_DSC_0517.NEF
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --raw-look testdata/nikon/z5_DSC_0517.NEF 2918 1570 look.png
//!
//! The ladder. `sharp` is `pixel-sharp` and `open` the open bands. `w2`
//! to `w9` widen the C1 band step by step, across the structure from 0.16
//! to 0.47 c/px and along it from 0.32 to 0.49, with a transition of 0.20.
//! The C2 band does not follow: from `w4` on it is 0.095 and then 0.07
//! c/px across its carrier and 0.15 along. The luminance at a green
//! photosite is the mosaic less C1, at a red or blue one less C1 and
//! twice C2, so the two bands need not be widened together. `w2` to `w9`
//! take C2 out of the mosaic before C1 is estimated (`c2_first`): from
//! `w4` on the C1 band reaches the band of C2, and side by side the two
//! took what lies in both out of the luminance twice. `--raw` below has
//! what that left in a picture; every figure here is of the ladder as
//! it is now, and the last table holds it against the ladder side by
//! side.
//!
//! What is read. Blocks of 64 px at a step of 32 under a Hann window, the
//! means of the four photosites of the cell taken out, as in `mosaic_wahl`.
//!
//! The noise. The floor of a block and the 16 groups of levels are those
//! of `mosaic_wahl`; each group gives the floor 5 % of its blocks lie
//! below, as a variance. There a line was laid through the groups. Here
//! every group bounds the noise of a block: noise does not fall as the
//! level rises and grows at most as the level does, so a group says no
//! more than its floor below its own level and no more than its floor
//! times the ratio of the levels above it. Of the 16 bounds the fourth
//! from below is taken (`TRIM`). A window that is structure all over
//! has a few levels that are less so, and they bound the rest.
//!
//! The corner. The power of a block around the carrier of C1, (½, ½), by
//! how far from it across and down, 32 by 32 offsets of 1/64 c/px. The
//! blocks are meaned with the weight the sRGB curve gives their level.
//!
//! The cost. A set's C1 band has a response H around the carrier, the
//! product of its two kernels, meaned over the two ways the band can be
//! turned. It takes Σ H²·corner. Of that, noise·Σ H² is noise; the rest
//! was luminance, and [`LOST`] of it counts as lost. What the band does
//! not take of the noise, noise·Σ (1 − H)², stays in the luminance. The
//! set with the least sum is chosen.
//!
//! The judge. Without a flag the three collections are judged in the 15
//! ways of `mosaic_wahl`, against the picture before the noise. `--shift`
//! judges a window of 2048 px in the middle of an exposure against its
//! pixel-shift series, at every photosite where the scene held still, the
//! noise of PixelShift200 brought to 1, 4, 16 and 64 times as
//! `mosaic_wahl --noise` does.
//!
//! The series is not the scene. The exposure's own sample is one of the
//! four in its luminance, so a quarter of the exposure's noise is in the
//! truth. A set that leaves the part `a` of a photosite's noise in the
//! luminance there is judged `(a/2 − 1/4)` of that noise too well, and
//! the wider the set, the smaller `a`: the series holds against the wide
//! sets, the more the less noise is added. `a` is measured, since the
//! noise added is known; at 1 time a sixteenth of the exposure's noise is
//! added for it. The exposure's own noise is taken as 3.2e-5 of the
//! level. Every figure of PixelShift200 below is set right by this. The
//! noise of the other cameras is not known here, so they are judged at
//! the green photosites against the truth apart, which has nothing of the
//! exposure in it.
//!
//! The columns: `fixed` is the set that is best in the mean of the rows
//! and what it gives, `choice` what the set chosen gives, `best` the best
//! set of every row; `<s` counts the rows the choice leaves more than 0.1
//! below `sharp`, `<o` more than 0.3 below `open`.
//!
//! What came of it, in dB over `pixel-sharp`, 19 December 2026.
//!
//! The ladder on the 109 windows of PixelShift200:
//!
//!     noise   sharp    open      w2      w3      w4      w5      w6      w7      w8      w9
//!         1  49.627  +0.505  +0.581  +0.742  +0.836  +0.917  +0.453  −0.310  −1.183  −2.067
//!         4  44.707  +0.541  +0.661  +0.932  +1.361  +1.944  +2.189  +1.919  +1.419  +0.787
//!        16  39.058  +0.552  +0.707  +1.030  +1.653  +2.565  +3.363  +3.587  +3.527  +3.251
//!        64  33.038  +0.568  +0.749  +1.103  +1.831  +2.936  +4.096  +4.698  +5.014  +5.090
//!
//! The choice:
//!
//!     noise    open   fixed          choice    best   <s   <o   worst
//!         1  +0.505      w5  +0.917  +1.317  +1.583    1   12   −0.27
//!         4  +0.541      w6  +2.189  +2.845  +2.962    1    1   −0.15
//!        16  +0.552      w7  +3.587  +4.216  +4.293    0    1   −0.03
//!        64  +0.568      w9  +5.090  +5.462  +5.510    0    0   +0.77
//!       all  +0.541      w6  +2.525  +3.460  +3.587    2   14   −0.27
//!
//! One reading of the mosaic is worth 0.4 to 0.7 dB over the best fixed
//! set of each step, which is given the step, and comes to within 0.05
//! to 0.27 of the best set of every window. At 1 time it takes `w4` on
//! 30 windows, `sharp` on 18, `w6` on 14, `w5` on 13, `w7` on 11 and
//! `open` on 10; at 64 times `w9` on 70 and `w8` on 22.
//!
//! The noise read follows the noise put in: as a deviation in steps of
//! 0..255, 0.88, 1.68, 3.29 and 6.44 in the median for 1, 4, 16 and 64
//! times, 0.78 to 1.24 from the tenth to the ninetieth of a hundred at
//! 1 time. The most at 1 time are 3.09 and 3.08, `ps200_035` and
//! `ps200_036`, fine structure all over: three and a half times the
//! median, where the line of `mosaic_wahl` read `ps200_036` at eight
//! times. There the choice is `w4` and `w3`, 0.27 below `sharp` and 0.04
//! above it.
//!
//! [`LOST`] was set between the halves and the collections, on the
//! ladder side by side, and was not set again. On every second window
//! of PixelShift200 0.5 is best, +3.440 over the four steps, and 0.6
//! gives +3.424; on the collections with noise 0.7 is best, +0.397, and
//! 0.6 gives +0.393. On the other half, which did not set it, 0.6 gives
//! +3.496 where `w6` always gives +2.618 and the best set of every
//! window +3.630, and from 0.5 to 0.8 that half moves by 0.07. `TRIM`
//! was set on all 109.
//!
//! The other cameras, eight exposures as they were taken: `open` +0.136,
//! `w5` always +0.376, the choice +0.369, the best set of each +0.736.
//! Two of them say nothing, `k1ii_K1I9783` and `k1ii_K1I9784`: branches
//! in the wind, 4 and 2 cells of 3969 held still, the noise is read
//! two and a half to three times that of the other two of that camera,
//! and the choice loses 1.46 and 0.40 on those cells. The other six:
//! `open` +0.18, the choice +0.80, the best set of each +0.97.
//!
//! The collections, the 15 ways, against `open` always, the rule `ga1c`
//! of `mosaic_wahl`, and the best set of the ladder for every picture:
//!
//!                  open    ga1c  choice    best
//!     Kodak      +0.289  +0.362  +0.483  +0.946
//!     McMaster   +0.766  +0.776  +0.314  +1.497
//!     Urban100   +0.096  +0.263  +0.265  +0.702
//!
//! Without noise the choice keeps `sharp` on all 72 mosaics of Kodak and
//! all 54 of McMaster, and on 284 of the 300 of Urban100, where it comes
//! to −0.047 and 12 fall by more than 0.1, the worst by 2.13. With noise
//! it is +0.604 on Kodak against +0.305 for `open`, +0.343 on Urban100
//! against +0.136, and +0.392 on McMaster against +0.717: there it keeps
//! `sharp` on 153 of 216. Behind 1 px at 64 times it is within 0.1 of the
//! best fixed set on Kodak and Urban100 (+3.075 and +2.123). Of the 1200
//! noisy mosaics of Urban100 123 fall by more than 0.1 below `sharp`, the
//! worst by 2.73.
//!
//! `--each` has every picture of a collection as the bench of
//! `pixel-sharp` takes it, sharp to the pixel and without noise. The
//! choice keeps `sharp` on every one of the 24 of Kodak and the 18 of
//! McMaster, so its figures there are those of `pixel-sharp`: 39.387 dB
//! on Kodak, where `open` has 38.854 and the best set of each picture
//! 39.412, and 37.719 on McMaster, where `open` has 38.188 and the best
//! set of each 38.520.
//!
//! `--look` of `ps200_101` at 16 times: against `open` the wall is
//! plainly smoother with `w9` and the lines are kept, and a faint weave
//! of the cell lies on the wall that neither the series nor `open` shows.
//! Of `ps200_040`: the paper is smoother with `w6`, the digits and the
//! fabric beside them are kept.
//!
//! A camera's own files, `--raw`: eight NEF as a development reads them,
//! the whole mosaic, with no truth to judge by. The set chosen, the noise
//! read, and the part of the frame in percent where the luminance
//! differs from that of `pixel-sharp` by a pattern of two pixels of more
//! than 2 % of the level, one that turns from row to row, from column to
//! column, and both: for `open`, for the set chosen with C1 and C2
//! estimated side by side, and for the set chosen.
//!
//!                               set  noise  open                side by side        the set chosen
//!     z5_DSC_0517    ISO 400     w5   1.41  0.001 0.000 0.001   0.067 0.135 0.009   0.001 0.002 0.005
//!     z6_DSC_0750    ISO 100     w6   0.61  0.000 0.000 0.000   0.003 0.002 0.000   0.001 0.000 0.000
//!     z6ii_CZP_0299  ISO 100  sharp   0.66  0.001 0.001 0.002   0.000 0.000 0.000   0.000 0.000 0.000
//!     z7ii_Z72_0027  ISO 100     w5   1.08  0.000 0.000 0.000   0.003 0.002 0.000   0.000 0.000 0.000
//!     z7_lossless    ISO 64   sharp   0.81  0.003 0.005 0.006   0.000 0.000 0.000   0.000 0.000 0.000
//!     z8_lossless    ISO 64   sharp   1.15  0.005 0.009 0.077   0.000 0.000 0.000   0.000 0.000 0.000
//!     z9_lossless    ISO 64   sharp   0.91  0.004 0.001 0.010   0.000 0.000 0.000   0.000 0.000 0.000
//!     zf_DSC_0040    ISO 160     w4   0.94  0.000 0.000 0.000   0.000 0.000 0.000   0.000 0.000 0.000
//!
//! Four keep `sharp` and four take `w4` to `w6`. Side by side one had
//! stripes: the Z 5 at ISO 400 with `w5`, on 0.07 and 0.14 % of the
//! frame, beside the bright rim of a badge and of chrome, plain to the
//! eye in the dark next to them (`--raw-look`). With C2 out first they
//! are on 0.001 and 0.002 % and gone to the eye there. Every set of the
//! ladder on that file, `--raw-sets`:
//!
//!             side by side        the set
//!     open    0.001 0.000 0.001   0.001 0.000 0.001
//!     w2      0.003 0.002 0.004   0.002 0.002 0.002
//!     w3      0.002 0.002 0.004   0.000 0.000 0.002
//!     w4      0.012 0.021 0.003   0.001 0.001 0.002
//!     w5      0.067 0.135 0.009   0.001 0.002 0.005
//!     w6      0.079 0.151 0.010   0.004 0.005 0.005
//!     w7      0.096 0.163 0.019   0.016 0.018 0.008
//!     w8      0.161 0.256 0.023   0.043 0.044 0.010
//!     w9      0.258 0.384 0.029   0.088 0.087 0.014
//!
//! What `w7` to `w9` still count is not the stripes: the count is of any
//! pattern of two pixels the set has and `pixel-sharp` has not or the
//! other way round, and a band that wide takes the finest luminance
//! beside a bright edge with the noise. To the eye the rim of the badge
//! is soft with `w9` and dark spots stand in the corners of the bright
//! shapes, with C2 first and side by side; the stripes in the dark
//! beside the rim are there side by side alone.
//!
//! How it was found, measured once and not by this example. On a window
//! of 1536 px around the badge the stripes were gone with the C1 band of
//! `open` and all else of `w5`, and the C2 band of `open` did not change
//! them: the wide C1 band makes them, where it reaches the band of C2.
//! The C2 that is taken out first is
//! that of the two hypotheses before the ring opens it, and the ring's
//! C1 reads the mosaic as it is. Taking the C2 as it comes out of the
//! ring, and the ring's C1 from what is left, did as well on that file
//! and left stripes of its own beside a coloured edge drawn sharp to
//! the photosite, where side by side leaves none; on 22 of the 109
//! windows it gave 0.03 less over the four steps. The C2 band of
//! `pixel-sharp` with `w4` and `w5`, now that the bands may reach each
//! other, gave 0.06 to 0.09 more at 1 time on those 22 and less from
//! 16 times on; it was left.
//!
//! The ladder against itself side by side, the choice on the 109
//! windows and the 15 ways, and how far the worst row falls below
//! `sharp`:
//!
//!                  side by side   C2 first   worst, side by side   C2 first
//!     1 time             +1.260     +1.317                 −0.33      −0.27
//!     4 times            +2.731     +2.845                 −0.24      −0.15
//!     16 times           +4.053     +4.216                 −0.15      −0.03
//!     64 times           +5.239     +5.462                 +0.73      +0.77
//!     Kodak              +0.466     +0.483                 −1.13      −0.92
//!     McMaster           +0.307     +0.314                 +0.00      +0.00
//!     Urban100           +0.238     +0.265                 −2.89      −2.73
//!
//! The reading and the cost do not know of it, so every mosaic takes
//! the set it took. Of the 436 rows of PixelShift200 none is more than
//! 0.04 lower than it was, and 326 are more than 0.05 higher.
//!
//! So: on an exposure of a camera the noise and the corner of the mosaic
//! choose the width, within a tenth to a quarter of a dB of the best set
//! of the ladder. At ISO 100 the best set is `w4` to `w6` on 56 of the
//! 109 windows, wider still on 26 and `open` on 11.
//!
//! What this does not say. The noise added is made up: Gaussian, grown
//! with the level, the same in every channel, on one camera at ISO 100;
//! there is no series taken at a high sensitivity here. At 1 time the
//! gains rest on the judge set right, and that on the noise assumed,
//! 3.2e-5 of the level; against the series as it is `w4` and wider would
//! read lower. The six exposures of other cameras are judged at the
//! green photosites alone, where the luminance hangs on C1 and not on C2.
//!
//! A wide C1 band takes the diagonal detail out of the luminance with the
//! noise; a dB figure weighs the two against each other and an eye need
//! not agree. The weave of `w9`, and the soft rim and the dark spots it
//! leaves at a bright edge, are in no dB figure here.
//!
//! What the band takes from the corner and is not noise is counted as
//! luminance, and the chrominance C1 has there is counted with it. That
//! is why the choice keeps `sharp` on McMaster and on a sixth of the
//! windows at 1 time, `ps200_011` and `ps200_053` among them, where `w4`
//! or `w5` would give 1.5 to 1.6. What the two copies of C2 share near their
//! carriers was tried as a measure of it: it made the exposures worse in
//! every form tried and gave McMaster 0.06 at the most. It is not in
//! this example.
//!
//! The choice is one set for a whole mosaic of one level of noise. Where
//! nothing is read as noise it keeps `sharp`, and so misses what `w2`
//! gives the collections behind 1 px without noise, +2.1 to +2.7. Where
//! structure is read as noise, it still goes too wide.

use mimizan_core::cfa::BayerPhase;
use mimizan_core::dubois::{separate_dubois, DuboisParams};
use mimizan_core::ingest::{ingest, IngestParams, Mosaic, NoiseModel};
use mimizan_core::kodak;
use mimizan_core::plane::Plane;
use mimizan_core::separate::{separate, SeparateParams};
use mimizan_core::synth::{Rgb, Rng};
use mimizan_core::usm::gaussian_blur;
use mimizan_core::width::{self, cells, ladder, Reading, Set, LOST, STEP};
use rayon::prelude::*;
use std::path::{Path, PathBuf};

const BORDER: usize = 16;
/// The values of [`LOST`] the tables are printed for.
const LOSTS: [f64; 5] = [0.5, 0.6, 0.7, 0.8, 1.0];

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

/// The side of the window cut from the middle of an exposure.
const WINDOW: usize = 2048;
/// How many times its own noise an exposure is given.
const RAISED: [f64; 4] = [1.0, 4.0, 16.0, 64.0];
/// What the noise curves of the 109 mosaics of the A7R III at ISO 100 say
/// in the median: the variance of a balanced sample is this times its
/// level.
const A7R3: f64 = 3.2e-5;
/// A pattern of two pixels counts as a stripe from this part of the level.
const STRIPE: f64 = 0.02;
/// At 1 time an exposure is still given this part of its own noise, to
/// measure how much of a photosite's noise a set leaves in its luminance.
const PROBE: f64 = 1.0 / 16.0;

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

fn cell_of(at: usize, n: usize) -> usize {
    ((at - BORDER) / STEP).min(n - 1)
}

fn cell_span(c: usize, n: usize, len: usize) -> std::ops::Range<usize> {
    BORDER + c * STEP..if c + 1 == n { len - BORDER } else { BORDER + (c + 1) * STEP }
}

/// `q` of the way through `v`, which is sorted.
fn quantile(v: &[f64], q: f64) -> f64 {
    let at = q * (v.len() - 1) as f64;
    let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
    v[lo] + (v[hi] - v[lo]) * (at - lo as f64)
}

fn mean(v: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut n) = (0.0, 0usize);
    for x in v {
        sum += x;
        n += 1;
    }
    sum / n.max(1) as f64
}

/// The slope of the sRGB curve at `v`, in steps of 0..255: what a
/// squared error in the mosaic's unit weighs in the judge's.
fn srgb_slope(v: f64) -> f64 {
    let v = v.clamp(1e-6, 1.0);
    255.0 * if v <= 0.003_130_8 { 12.92 } else { 1.055 / 2.4 * v.powf(1.0 / 2.4 - 1.0) }
}

fn enc(v: f64) -> f64 {
    255.0 * kodak::srgb_encode(v)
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
    /// `name` is the exposure without an ending, or any of its three files.
    fn read(name: &Path) -> Result<Exposure, String> {
        let name = name.to_string_lossy();
        let name = [".still.pgm", ".pgm", ".ppm"].iter().find_map(|e| name.strip_suffix(e)).unwrap_or(&name);
        let file = |ext: &str| PathBuf::from(format!("{name}.{ext}"));
        let (w, h, truth) = read_pnm(&file("ppm"), "P6", 65535)?;
        let (mw, mh, mosaic) = read_pnm(&file("pgm"), "P5", 65535)?;
        let (sw, sh, still) = read_pnm(&file("still.pgm"), "P5", 255)?;
        if (mw, mh, sw, sh) != (w, h, w, h)
            || truth.len() != 6 * w * h
            || mosaic.len() != 2 * w * h
            || still.len() != w * h
        {
            return Err(format!("{name}: the three files do not fit"));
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
    let stem = name.file_name().unwrap().to_string_lossy().into_owned();
    [".still.pgm", ".pgm", ".ppm"].iter().find_map(|e| stem.strip_suffix(e)).unwrap_or(&stem).to_string()
}

/// The window in the middle of an exposure with noise added to it.
struct Window {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    still: Vec<bool>,
    /// A draw of unit variance for every photosite.
    draw: Vec<f64>,
}

impl Window {
    fn of(e: &Exposure, seed: u64) -> Window {
        let (w, h) = (WINDOW.min(e.w) & !1, WINDOW.min(e.h) & !1);
        let (x0, y0) = (((e.w - w) / 2) & !1, ((e.h - h) / 2) & !1);
        let mut rng = Rng::new(seed);
        let draw = (0..w * h).map(|_| rng.gaussian()).collect();
        Window { x0, y0, w, h, still: e.still_cells(x0, y0, w, h), draw }
    }

    /// The level of the channel the photosite `(x, y)` of the window takes.
    fn own(&self, e: &Exposure, x: usize, y: usize) -> f64 {
        let channel = match ((self.y0 + y) % 2, (self.x0 + x) % 2) {
            (0, 0) => 0,
            (1, 1) => 2,
            _ => 1,
        };
        word(&e.truth, 3 * ((self.y0 + y) * e.w + self.x0 + x) + channel)
    }

    /// The mosaic with its noise brought to `times` its own, and what was
    /// added to every photosite.
    fn raised(&self, e: &Exposure, times: f64, stem: &str) -> (Mosaic, Vec<f64>) {
        let extra = if times == 1.0 { PROBE } else { times - 1.0 };
        let mut plane = Plane::zeros(self.w, self.h);
        let mut added = vec![0.0f64; self.w * self.h];
        for y in 0..self.h {
            for x in 0..self.w {
                let i = y * self.w + x;
                added[i] = (extra * A7R3 * self.own(e, x, y)).sqrt() * self.draw[i];
                plane.set(
                    x,
                    y,
                    (word(&e.mosaic, (self.y0 + y) * e.w + self.x0 + x) + added[i]).clamp(0.0, 1.0),
                );
            }
        }
        (Exposure::mosaic(plane, stem), added)
    }
}

/// What `mosaic` says in the cells that held `still`.
fn read(mosaic: &Mosaic, still: &[bool]) -> Reading {
    width::read(mosaic, Some(still)).expect("a cell held still")
}

/// What the judge sums at one kind of photosite.
#[derive(Clone, Copy, Default)]
struct Sums {
    n: f64,
    /// The squared error, in steps of 0..255.
    sse: f64,
    /// The error times the noise added to the photosite, and that noise squared.
    with: f64,
    added: f64,
}

/// The luminance of every set against `truth` where `still`, at the green
/// and at the red and blue photosites; at the green ones alone if `green`.
fn judge(
    mosaic: &Mosaic,
    sets: &[Set],
    truth: &(dyn Fn(usize, usize) -> f64 + Sync),
    added: Option<&[f64]>,
    still: &[bool],
    green: bool,
) -> Vec<[Sums; 2]> {
    let (w, h) = (mosaic.plane.width, mosaic.plane.height);
    let (nx, ny) = (cells(w), cells(h));
    sets.iter()
        .map(|set| {
            let lum = separate_dubois(mosaic, BayerPhase::RGGB, &set.params).lum;
            (BORDER..h - BORDER)
                .into_par_iter()
                .map(|y| {
                    let mut s = [Sums::default(); 2];
                    for x in BORDER..w - BORDER {
                        let other = (x + y) % 2 == 0;
                        if still[cell_of(y, ny) * nx + cell_of(x, nx)] && !(green && other) {
                            let s = &mut s[usize::from(other)];
                            let (l, t) = (lum.at(x, y), truth(x, y));
                            s.n += 1.0;
                            s.sse += (enc(l) - enc(t)).powi(2);
                            if let Some(added) = added {
                                let d = added[y * w + x];
                                s.with += (l - t) * d;
                                s.added += d * d;
                            }
                        }
                    }
                    s
                })
                .reduce(
                    || [Sums::default(); 2],
                    |mut a, b| {
                        for k in 0..2 {
                            a[k].n += b[k].n;
                            a[k].sse += b[k].sse;
                            a[k].with += b[k].with;
                            a[k].added += b[k].added;
                        }
                        a
                    },
                )
        })
        .collect()
}

/// One mosaic judged and read.
struct Row {
    stem: String,
    /// The PSNR of `pixel-sharp`, and what every set gains over it, dB.
    psnr: f64,
    gain: Vec<f64>,
    /// What the mosaic said where it held still.
    read: Reading,
}

impl Row {
    /// `own` is what the exposure's own noise weighs at the two kinds of
    /// photosite when the truth is its series, which holds a quarter of
    /// that noise: a set that leaves the part `a` of a photosite's noise
    /// in its luminance is judged `(a/2 − 1/4)` of it too well.
    fn of(stem: String, judged: &[[Sums; 2]], own: Option<[f64; 2]>, read: Reading) -> Row {
        let mse: Vec<f64> = judged
            .iter()
            .map(|kinds| {
                let (mut sse, mut n) = (0.0, 0.0);
                for (k, s) in kinds.iter().enumerate() {
                    n += s.n;
                    sse += s.sse;
                    if let Some(own) = own {
                        let a = if s.added > 0.0 { s.with / s.added } else { 0.0 };
                        sse += (a / 2.0 - 0.25) * own[k];
                    }
                }
                sse / n.max(1.0)
            })
            .collect();
        Row {
            stem,
            psnr: 10.0 * (255.0f64 * 255.0 / mse[0]).log10(),
            gain: mse.iter().map(|m| 10.0 * (mse[0] / m).log10()).collect(),
            read,
        }
    }

    fn best(&self) -> usize {
        (0..self.gain.len()).max_by(|a, b| self.gain[*a].total_cmp(&self.gain[*b])).unwrap()
    }
}

/// The set that is best in the mean of `rows`.
fn best_set(rows: &[&Row], sets: &[Set]) -> usize {
    let of = |k: usize| mean(rows.iter().map(|r| r.gain[k]));
    (0..sets.len()).max_by(|a, b| of(*a).total_cmp(&of(*b))).unwrap()
}

/// How often each set was chosen: `w5 12, w6 9`.
fn counts(chosen: impl Iterator<Item = usize>, sets: &[Set]) -> String {
    let mut n = vec![0usize; sets.len()];
    chosen.for_each(|k| n[k] += 1);
    let mut order: Vec<usize> = (0..sets.len()).filter(|k| n[*k] > 0).collect();
    order.sort_by(|a, b| n[*b].cmp(&n[*a]));
    order.iter().map(|k| format!("{} {}", sets[*k].name, n[*k])).collect::<Vec<_>>().join(", ")
}

/// One line of a table: `open`, the set that is best in the mean, the
/// choice, the best set of every mosaic, and how the choice fell.
fn line(label: &str, rows: &[&Row], sets: &[Set]) {
    let fixed = best_set(rows, sets);
    let chosen: Vec<usize> = rows.iter().map(|r| width::choice(&r.read, LOST)).collect();
    let gain = |r: &Row, k: usize| r.gain[k];
    println!(
        "{label:<22} {:>4} {:>7.3} {:>+7.3}   {:>5} {:>+7.3} {:>+7.3} {:>+7.3}   {:>3} {:>3} {:>+7.2}   {}",
        rows.len(),
        mean(rows.iter().map(|r| r.psnr)),
        mean(rows.iter().map(|r| r.gain[1])),
        sets[fixed].name,
        mean(rows.iter().map(|r| r.gain[fixed])),
        mean(rows.iter().zip(&chosen).map(|(r, k)| gain(r, *k))),
        mean(rows.iter().map(|r| r.gain[r.best()])),
        rows.iter().zip(&chosen).filter(|(r, k)| gain(r, **k) < -0.1).count(),
        rows.iter().zip(&chosen).filter(|(r, k)| gain(r, **k) < r.gain[1] - 0.3).count(),
        rows.iter().zip(&chosen).map(|(r, k)| gain(r, *k)).fold(f64::INFINITY, f64::min),
        counts(chosen.iter().copied(), sets),
    );
}

const HEAD: &str = "                          n   sharp    open   fixed            choice    best    <s  <o   worst   chosen";

/// The mean gain of the choice for every value of [`LOSTS`].
fn by_lost(label: &str, rows: &[&Row]) {
    let gains: Vec<String> = LOSTS
        .iter()
        .map(|lost| format!("{:>+7.3}", mean(rows.iter().map(|r| r.gain[width::choice(&r.read, *lost)]))))
        .collect();
    println!("{label:<22} {:>4} {}", rows.len(), gains.join(" "));
}

fn lost_head() -> String {
    format!("{:<27} {}", "lost", LOSTS.iter().map(|l| format!("{l:>7.1}")).collect::<Vec<_>>().join(" "))
}

/// The pictures of a collection behind a blur of `sigma` px and under
/// `times` the noise, judged against the picture before the noise.
fn rows_of(files: &[PathBuf], sigma: f64, times: f64) -> Vec<Row> {
    files
        .par_iter()
        .enumerate()
        .map(|(i, file)| {
            let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
            let scene = soft(kodak::load_srgb8(file).expect("png"), sigma);
            let taken = noisy(&scene, times, 0x9e37_79b9 + i as u64);
            let mosaic = kodak::mosaic_rgb(&taken, BayerPhase::RGGB, NoiseModel::default(), &stem).mosaic;
            let truth = scene.luminance();
            let still = vec![true; cells(truth.width) * cells(truth.height)];
            let judged = judge(&mosaic, ladder(), &|x, y| truth.at(x, y), None, &still, false);
            Row::of(stem, &judged, None, read(&mosaic, &still))
        })
        .collect()
}

/// `--each DIR…`: every picture of a collection as it is, sharp to the
/// pixel and without noise, the way the bench of `pixel-sharp` takes
/// it: the PSNR of the luminance with `pixel-sharp`, with `open`, with
/// the set the mosaic chooses, and with the best set of the ladder.
fn each(dirs: &[String]) {
    let sets = ladder();
    for dir in dirs {
        let rows = rows_of(&png_files(dir), 0.0, 0.0);
        println!(
            "{:<12} {:>7} {:>7} {:>7}  {:<5} {:>6} {:>7}  {:<5}",
            dir.rsplit('/').next().unwrap_or(dir),
            "sharp",
            "open",
            "auto",
            "set",
            "noise",
            "best",
            "set"
        );
        let mut sums = [0.0f64; 4];
        for row in &rows {
            let (chosen, best) = (width::choice(&row.read, LOST), row.best());
            let of = |k: usize| row.psnr + row.gain[k];
            println!(
                "{:<12} {:>7.3} {:>7.3} {:>7.3}  {:<5} {:>6.2} {:>7.3}  {:<5}",
                row.stem,
                of(0),
                of(1),
                of(chosen),
                sets[chosen].name,
                row.read.noise.sqrt(),
                of(best),
                sets[best].name
            );
            for (sum, k) in sums.iter_mut().zip([0, 1, chosen, best]) {
                *sum += of(k) / rows.len() as f64;
            }
        }
        println!(
            "{:<12} {:>7.3} {:>7.3} {:>7.3}  {:<5} {:>6} {:>7.3}",
            "mean", sums[0], sums[1], sums[2], "", "", sums[3]
        );
        println!();
    }
}

fn collections() {
    let sets = ladder();
    let dirs =
        [("kodak", "testdata/kodak"), ("mcmaster", "testdata/mcmaster"), ("urban100", "testdata/urban100")];
    let mut all: Vec<(&str, f64, f64, Row)> = Vec::new();
    println!("{HEAD}");
    for (family, dir) in dirs {
        let files = png_files(dir);
        for sigma in SOFT {
            for times in TIMES {
                let rows = rows_of(&files, sigma, times);
                line(&format!("{family} {sigma} px ×{times}"), &rows.iter().collect::<Vec<_>>(), sets);
                all.extend(rows.into_iter().map(|r| (family, sigma, times, r)));
            }
        }
    }
    println!();
    println!("{HEAD}");
    for (family, _) in dirs {
        let of = |keep: &dyn Fn(f64) -> bool| -> Vec<&Row> {
            all.iter().filter(|(f, _, t, _)| *f == family && keep(*t)).map(|(.., r)| r).collect()
        };
        line(&format!("{family} without noise"), &of(&|t| t == 0.0), sets);
        line(&format!("{family} with noise"), &of(&|t| t > 0.0), sets);
        line(&format!("{family} all 15 ways"), &of(&|_| true), sets);
    }
    println!();
    println!("{}", lost_head());
    for (family, _) in dirs {
        let rows: Vec<&Row> = all.iter().filter(|(f, ..)| *f == family).map(|(.., r)| r).collect();
        by_lost(&format!("{family} all 15 ways"), &rows);
    }
    let noisy: Vec<&Row> = all.iter().filter(|(_, _, t, _)| *t > 0.0).map(|(.., r)| r).collect();
    by_lost("all three with noise", &noisy);
}

fn shift(names: &[PathBuf]) {
    let sets = ladder();
    // The windows of PixelShift200, by how many times their noise, and
    // those of the other cameras.
    let mut rows: Vec<(usize, f64, Row)> = Vec::new();
    let mut others: Vec<Row> = Vec::new();
    let mut count = 0;
    for (i, name) in names.iter().enumerate() {
        let stem = stem_of(name);
        let e = match Exposure::read(name) {
            Ok(e) => e,
            Err(err) => {
                eprintln!("{err}");
                continue;
            }
        };
        let window = Window::of(&e, 0x51ed_270b + i as u64);
        if !window.still.iter().any(|s| *s) {
            eprintln!("{stem}: no cell of the window held still");
            continue;
        }
        let (w, h) = (window.w, window.h);
        let (nx, ny) = (cells(w), cells(h));
        let known = stem.starts_with("ps200");
        let mut own = [0.0f64; 2];
        for y in BORDER..h - BORDER {
            for x in BORDER..w - BORDER {
                if window.still[cell_of(y, ny) * nx + cell_of(x, nx)] {
                    own[usize::from((x + y) % 2 == 0)] += srgb_slope(e.whole(window.x0 + x, window.y0 + y))
                        .powi(2)
                        * A7R3
                        * window.own(&e, x, y);
                }
            }
        }
        for times in if known { &RAISED[..] } else { &RAISED[..1] } {
            let (mosaic, added) = window.raised(&e, *times, &stem);
            // The noise of another camera is not known, so its series cannot be
            // set right: it is judged where a truth apart from it is to be had.
            let truth = |x: usize, y: usize| {
                if known {
                    e.whole(window.x0 + x, window.y0 + y)
                } else {
                    e.apart(window.x0 + x, window.y0 + y)
                }
            };
            let judged = judge(&mosaic, sets, &truth, Some(&added), &window.still, !known);
            let row = Row::of(stem.clone(), &judged, known.then_some(own), read(&mosaic, &window.still));
            let (chosen, best) = (width::choice(&row.read, LOST), row.best());
            println!(
                "{:<16} ×{times:<3} still {:>4}  noise {:>6.2}  sharp {:>6.2}  open {:>+6.2}  {:>5} {:>+6.2}  best {:>5} {:>+6.2}{}",
                row.stem,
                window.still.iter().filter(|s| **s).count(),
                row.read.noise.sqrt(),
                row.psnr,
                row.gain[1],
                sets[chosen].name,
                row.gain[chosen],
                sets[best].name,
                row.gain[best],
                if known { "" } else { "  green photosites, truth apart" },
            );
            if known {
                rows.push((count, *times, row));
            } else {
                others.push(row);
            }
        }
        count += usize::from(known);
    }
    println!();
    println!("{HEAD}");
    if !others.is_empty() {
        line("other cameras", &others.iter().collect::<Vec<_>>(), sets);
    }
    if rows.is_empty() {
        return;
    }
    let of = |keep: &dyn Fn(usize, f64) -> bool| -> Vec<&Row> {
        rows.iter().filter(|(i, t, _)| keep(*i, *t)).map(|(.., r)| r).collect()
    };
    for times in RAISED {
        line(&format!("×{times}"), &of(&|_, t| t == times), sets);
    }
    line("all four", &of(&|_, _| true), sets);
    for half in 0..2 {
        line(&format!("half {half} all four"), &of(&|i, _| i % 2 == half), sets);
    }
    println!();
    println!("{:<27} {:>7} {:>7} {:>7} {:>7}", "noise read", "tenth", "median", "ninth", "most");
    for times in RAISED {
        let mut read: Vec<f64> = of(&|_, t| t == times).iter().map(|r| r.read.noise.sqrt()).collect();
        read.sort_by(f64::total_cmp);
        println!(
            "{:<22} {:>4} {:>7.2} {:>7.2} {:>7.2} {:>7.2}",
            format!("×{times}"),
            read.len(),
            quantile(&read, 0.1),
            quantile(&read, 0.5),
            quantile(&read, 0.9),
            read[read.len() - 1],
        );
    }
    println!();
    println!("{:<27} {}", "", sets.iter().map(|s| format!("{:>7}", s.name)).collect::<Vec<_>>().join(" "));
    for times in RAISED {
        let rows = of(&|_, t| t == times);
        let gains: Vec<String> =
            (0..sets.len()).map(|k| format!("{:>+7.3}", mean(rows.iter().map(|r| r.gain[k])))).collect();
        println!("{:<22} {:>4} {}", format!("×{times}"), rows.len(), gains.join(" "));
    }
    println!();
    println!("{}", lost_head());
    for half in 0..2 {
        for times in RAISED {
            by_lost(&format!("half {half} ×{times}"), &of(&|i, t| i % 2 == half && t == times));
        }
        by_lost(&format!("half {half} all four"), &of(&|i, _| i % 2 == half));
    }
}

/// The luminance of the series, of `pixel-sharp`, of `open` and of the
/// set chosen, side by side: 160 px at `(x, y)` of the window, three times
/// the size.
fn look(args: &[String]) -> Result<(), String> {
    let [name, times, x, y, out] = args else {
        return Err("--look NAME TIMES X Y OUT.png".into());
    };
    let number = |s: &String| s.parse::<usize>().map_err(|e| format!("{s}: {e}"));
    let (times, x, y) = (times.parse::<f64>().map_err(|e| format!("{times}: {e}"))?, number(x)?, number(y)?);
    let sets = ladder();
    let e = Exposure::read(Path::new(name))?;
    let stem = stem_of(Path::new(name));
    let window = Window::of(&e, 0x51ed_270b);
    let (mosaic, _) = window.raised(&e, times, &stem);
    let reading = read(&mosaic, &window.still);
    let chosen = width::choice(&reading, LOST);
    let mut truth = Plane::zeros(window.w, window.h);
    for y in 0..window.h {
        for x in 0..window.w {
            truth.set(x, y, e.whole(window.x0 + x, window.y0 + y));
        }
    }
    let lum = |k: usize| separate_dubois(&mosaic, BayerPhase::RGGB, &sets[k].params).lum;
    let (sharp, open, wide) = (lum(0), lum(1), lum(chosen));
    kodak::write_strip(Path::new(out), &[&truth, &sharp, &open, &wide], x, y, 160, 3)
        .map_err(|e| e.to_string())?;
    println!(
        "{stem} ×{times}: noise {:.2}, series | sharp | open | {}",
        reading.noise.sqrt(),
        sets[chosen].name
    );
    Ok(())
}

/// The mean of `a` over squares of `k` pixels, at their first pixel.
fn boxed(a: &[f64], w: usize, h: usize, k: usize) -> Vec<f64> {
    let mut sum = vec![0.0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        for x in 0..w {
            sum[(y + 1) * (w + 1) + x + 1] =
                a[y * w + x] + sum[y * (w + 1) + x + 1] + sum[(y + 1) * (w + 1) + x] - sum[y * (w + 1) + x];
        }
    }
    let mut out = vec![0.0f64; w * h];
    out.par_chunks_mut(w).enumerate().filter(|(y, _)| y + k <= h).for_each(|(y, row)| {
        for (x, v) in row.iter_mut().enumerate().take(w + 1 - k) {
            let at = |x: usize, y: usize| sum[y * (w + 1) + x];
            *v = (at(x + k, y + k) - at(x + k, y) - at(x, y + k) + at(x, y)) / (k * k) as f64;
        }
    });
    out
}

/// The part of the picture, in percent, where `lum` differs from
/// `sharp` by a pattern of two pixels of more than `STRIPE` of the level:
/// one that turns from row to row, from column to column, and both.
fn stripes(lum: &Plane, sharp: &Plane, level: &[f64]) -> [f64; 3] {
    let (w, h) = (lum.width, lum.height);
    [(0, 1), (1, 0), (1, 1)].map(|(kx, ky)| {
        let turned: Vec<f64> = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let d = lum.data[i] - sharp.data[i];
                if (kx * (i % w) + ky * (i / w)) % 2 == 0 {
                    d
                } else {
                    -d
                }
            })
            .collect();
        let part = boxed(&turned, w, h, 8);
        let over = part.par_iter().zip(level).filter(|(p, l)| p.abs() > STRIPE * l.max(0.01)).count();
        100.0 * over as f64 / (w * h) as f64
    })
}

/// A RAW file as the development reads it.
fn mosaic_of(raw: &Path) -> Result<(Mosaic, String), String> {
    let frame = mimizan_core::pipeline::decode(raw).map_err(|e| format!("{}: {e}", raw.display()))?;
    let mut mosaic =
        ingest(&frame, &IngestParams::default()).map_err(|e| format!("{}: {e}", raw.display()))?;
    mosaic.phase.ok_or_else(|| format!("{}: not a Bayer mosaic", raw.display()))?;
    mosaic.colour_ceiling = None;
    Ok((mosaic, frame.exposure.summary()))
}

fn luminance(mosaic: &Mosaic, dubois: DuboisParams) -> Plane {
    separate(mosaic, &SeparateParams { dubois, ..SeparateParams::default() }).expect("a Bayer mosaic").lum
}

/// The set with C1 and C2 estimated side by side, as the ladder had its
/// wide sets before C2 was taken out first.
fn beside(params: DuboisParams) -> DuboisParams {
    DuboisParams { c2_first: false, ..params }
}

/// A RAW file, and the luminance of `pixel-sharp`, of `open`, of the set
/// its mosaic chooses with C1 and C2 side by side, and of that set.
struct Developed {
    exposure: String,
    chosen: width::Chosen,
    lum: [Plane; 4],
}

fn develop(raw: &Path) -> Result<Developed, String> {
    let (mosaic, exposure) = mosaic_of(raw)?;
    let chosen = width::choose(&mosaic);
    let lum = [DuboisParams::pixel_sharp(), DuboisParams::open(), beside(chosen.params), chosen.params]
        .map(|p| luminance(&mosaic, p));
    Ok(Developed { exposure, chosen, lum })
}

fn said(lum: &Plane, sharp: &Plane, level: &[f64]) -> String {
    let [rows, cols, both] = stripes(lum, sharp, level);
    format!("{rows:>6.3} {cols:>6.3} {both:>6.3}")
}

/// What the mosaic of a camera's own file chooses, and where the set
/// chosen leaves stripes that `pixel-sharp` does not.
fn raw(names: &[PathBuf]) {
    println!(
        "{:<22} {:<10} {:>5} {:>6}   {:<22} {:<22} {:<22}",
        "", "", "set", "noise", "open", "chosen, side by side", "the set chosen"
    );
    for name in names {
        let d = match develop(name) {
            Ok(d) => d,
            Err(err) => {
                eprintln!("{err}");
                continue;
            }
        };
        let [sharp, rest @ ..] = &d.lum;
        let level = boxed(&sharp.data, sharp.width, sharp.height, 8);
        let said: Vec<String> = rest.iter().map(|lum| said(lum, sharp, &level)).collect();
        println!(
            "{:<22} {:<10} {:>5} {:>6.2}   {}",
            name.file_stem().unwrap().to_string_lossy(),
            d.exposure.split(" · ").next().unwrap_or(""),
            d.chosen.set,
            d.chosen.noise,
            said.join("   ")
        );
    }
}

/// The stripes of every set of the ladder on a camera's own file, with
/// C1 and C2 side by side and as the ladder has the set.
fn raw_sets(names: &[PathBuf]) {
    for name in names {
        let (mosaic, exposure) = match mosaic_of(name) {
            Ok(m) => m,
            Err(err) => {
                eprintln!("{err}");
                continue;
            }
        };
        let sharp = luminance(&mosaic, DuboisParams::pixel_sharp());
        let level = boxed(&sharp.data, sharp.width, sharp.height, 8);
        println!(
            "{}, {}: {} chosen",
            name.file_stem().unwrap().to_string_lossy(),
            exposure.split(" · ").next().unwrap_or(""),
            width::choose(&mosaic).set
        );
        println!("  {:<6} {:<22} {:<22}", "", "side by side", "the set");
        for set in &ladder()[1..] {
            let the_set = said(&luminance(&mosaic, set.params), &sharp, &level);
            let side = match set.params.c2_first {
                true => said(&luminance(&mosaic, beside(set.params)), &sharp, &level),
                false => the_set.clone(),
            };
            println!("  {:<6} {side}   {the_set}", set.name);
        }
    }
}

/// `pixel-sharp`, `open`, the set chosen with C1 and C2 side by side and
/// the set chosen: 110 px at `(x, y)` of the file, three times the size.
fn raw_look(args: &[String]) -> Result<(), String> {
    let [name, x, y, out] = args else {
        return Err("--raw-look FILE X Y OUT.png".into());
    };
    let number = |s: &String| s.parse::<usize>().map_err(|e| format!("{s}: {e}"));
    let (x, y) = (number(x)?, number(y)?);
    let d = develop(Path::new(name))?;
    let panels: Vec<&Plane> = d.lum.iter().collect();
    kodak::write_strip(Path::new(out), &panels, x, y, 110, 3).map_err(|e| e.to_string())?;
    println!(
        "{name}: noise {:.2}, sharp | open | {} side by side | {}",
        d.chosen.noise, d.chosen.set, d.chosen.set
    );
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => collections(),
        Some("--shift") => shift(&args[1..].iter().map(PathBuf::from).collect::<Vec<_>>()),
        Some("--each") => each(&args[1..]),
        Some("--raw") => raw(&args[1..].iter().map(PathBuf::from).collect::<Vec<_>>()),
        Some("--raw-sets") => raw_sets(&args[1..].iter().map(PathBuf::from).collect::<Vec<_>>()),
        Some(flag @ ("--look" | "--raw-look")) => {
            let done = if flag == "--look" { look(&args[1..]) } else { raw_look(&args[1..]) };
            if let Err(e) = done {
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
        Some(other) => {
            eprintln!(
                "mosaic_breite: {other}? Without a flag, --each DIR…, --shift NAME…, --look NAME TIMES X Y OUT.png, \
                 --raw FILE…, --raw-sets FILE… or --raw-look FILE X Y OUT.png"
            );
            std::process::exit(2);
        }
    }
}
