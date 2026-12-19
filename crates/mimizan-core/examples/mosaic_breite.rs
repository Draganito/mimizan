//! Pixel-sharp or open? The noise and the corner of the mosaic say.
//!
//! `mosaic_wahl` found that the set of bands that is best moves with the
//! noise and with the picture. This example reads from a mosaic its
//! noise and the power around the carrier of C1, says what of that power
//! is luminance and what colour, and takes for the whole mosaic the one
//! of the two sets a development can name, `pixel-sharp` and `open`,
//! that costs the luminance the less. The reading, the split and the
//! cost are those of `mimizan_core::width`, which a development uses
//! when its bands are `auto`; this example judges them. A development
//! reads the whole mosaic and leaves out the blocks that hold a
//! saturated photosite; the mosaics here have none marked.
//!
//!     cargo run --release -p mimizan-core --example mosaic_breite
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --each testdata/kodak testdata/mcmaster
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --shift testdata/shift/*.still.pgm
//!     cargo run --release -p mimizan-core --example mosaic_breite -- --raw testdata/nikon/*.NEF
//!
//! The two sets. `sharp` is `pixel-sharp` and `open` the open bands:
//! the C1 band 0.13 c/px across the structure and 0.32 along it where
//! `pixel-sharp` has 0.095 and 0.23, and the ring of a C2 copy opened
//! sooner. The C2 bands of the two are the same.
//!
//! What is read. Blocks of 64 px at a step of 32 under a Hann window, the
//! means of the four photosites of the cell taken out, as in `mosaic_wahl`.
//!
//! The noise. The floor of a block and the 16 groups of levels are those
//! of `mosaic_wahl`; each group gives the floor 5 % of its blocks lie
//! below, as a variance. Every group bounds the noise of a block: noise
//! does not fall as the level rises and grows at most as the level does,
//! so a group says no more than its floor below its own level and no
//! more than its floor times the ratio of the levels above it. Of the 16
//! bounds the fourth from below is taken.
//!
//! The corner. The power of a block around the carrier of C1, (½, ½), by
//! how far from it across and down, 32 by 32 offsets of 1/64 c/px, as
//! far as the frequency 0: the whole spectrum, folded on that carrier.
//! The blocks are meaned with the weight the sRGB curve gives their level.
//!
//! The split. What stands at an offset, the noise out of it, is
//! luminance or colour. Luminance falls with the distance from the
//! frequency 0 and colour with the distance from its carrier, so each
//! is read where it stands alone and carried on as a power of its
//! distance. The luminance is read on the diagonal, 16 to 26 bins from
//! the carrier each way and the two no more than 5 apart: nearer 0 than
//! any carrier. The colour is read from what the luminance law leaves 2
//! to 8 bins from the carrier of C1, between the axes on its own and on
//! the two strips that run to the carriers of C2 on their own; on a
//! strip the copy of C2 at its far end is read 2 to 8 bins from its own
//! carrier and added. Colour is no more than its law and no more than
//! the luminance law leaves. What neither law accounts for is luminance
//! as far as 50 times its law and colour past that.
//!
//! The cost. A set's C1 band has a response H around the carrier, the
//! product of its two kernels, meaned over the two ways the band can be
//! turned. The luminance it takes, Σ H²·luminance, is lost; the colour
//! and the noise it leaves, Σ (1 − H)²·(colour + noise), stay in the
//! luminance. The set with the lesser sum is chosen.
//!
//! The judge. Without a flag the three collections are judged in the 15
//! ways of `mosaic_wahl`, three softnesses by no noise and four steps of
//! it, against the picture before the noise. `--shift` judges a window
//! of 2048 px in the middle of an exposure against its pixel-shift
//! series, at every photosite where the scene held still, the noise of
//! PixelShift200 brought to 1, 4, 16 and 64 times as `mosaic_wahl
//! --noise` does.
//!
//! The series is not the scene. The exposure's own sample is one of the
//! four in its luminance, so a quarter of the exposure's noise is in the
//! truth. A set that leaves the part `a` of a photosite's noise in the
//! luminance there is judged `(a/2 − 1/4)` of that noise too well. `a`
//! is measured, since the noise added is known; at 1 time a sixteenth of
//! the exposure's noise is added for it. The exposure's own noise is
//! taken as 3.2e-5 of the level. Every figure of PixelShift200 below is
//! set right by this. The noise of the other cameras is not known here,
//! so they are judged at the green photosites against the truth apart,
//! which has nothing of the exposure in it.
//!
//! The columns, in dB over `sharp`: `open` is the open set always,
//! `choice` the set the mosaic chose, `known` the set the same cost
//! takes when the picture the mosaic was made of says what of the corner
//! is luminance, what colour and what noise, `best` the better set of
//! every row; `<s` counts the rows the choice leaves more than 0.1 below
//! `sharp`, `<o` more than 0.3 below `open`, and `worst` is the row the
//! choice leaves lowest.
//!
//! What came of it, 19 December 2026.
//!
//! The collections, without noise (three softnesses), with it (twelve
//! ways) and all 15:
//!
//!                                n    open  choice   known    best   <s   <o   worst
//!     Kodak without noise       72  +0.226  +0.427  +0.371  +0.466    2    2   −0.91
//!     Kodak with noise         288  +0.305  +0.369  +0.370  +0.400   12    7   −0.80
//!     Kodak all                360  +0.289  +0.381  +0.370  +0.413   14    9   −0.91
//!     McMaster without noise    54  +0.964  +0.978  +0.987  +1.017    0    3   −0.05
//!     McMaster with noise      216  +0.717  +0.722  +0.727  +0.736    0    4   +0.00
//!     McMaster all             270  +0.766  +0.773  +0.779  +0.792    0    7   −0.05
//!     Urban100 without noise   300  −0.066  +0.238  +0.238  +0.336   26   18   −1.98
//!     Urban100 with noise     1200  +0.136  +0.280  +0.299  +0.330   72   29   −1.84
//!     Urban100 all            1500  +0.096  +0.271  +0.286  +0.331   98   47   −1.98
//!
//! The choice is above `open` always and above `sharp` always on all
//! three, and 0.01 to 0.10 below the better set of every mosaic. It is
//! no more than 0.02 below what the cost takes with the corner known,
//! and on Kodak without noise above it.
//!
//! The choice by the way, the softness of the picture and the times of
//! the noise:
//!
//!                      ×0      ×1      ×4     ×16     ×64
//!     Kodak 0 px     −0.010  −0.009  −0.047  +0.059  +0.369
//!     Kodak 0.5 px   +0.070  +0.080  +0.171  +0.410  +0.592
//!     Kodak 1 px     +1.221  +0.802  +0.682  +0.650  +0.669
//!     McMaster 0 px  +0.492  +0.490  +0.485  +0.562  +0.569
//!     McMaster 0.5   +0.897  +0.908  +0.863  +0.783  +0.652
//!     McMaster 1 px  +1.544  +1.172  +0.899  +0.692  +0.586
//!     Urban100 0 px  −0.065  −0.061  −0.038  −0.032  +0.158
//!     Urban100 0.5   +0.006  +0.006  +0.061  +0.236  +0.466
//!     Urban100 1 px  +0.774  +0.691  +0.626  +0.613  +0.628
//!
//! Behind 1 px it takes `open` on every mosaic of Kodak and McMaster
//! and on all but 9 of the 500 of Urban100, those without noise, and at
//! 64 times on all but 28 of the 426 mosaics.
//!
//! `--each` has every picture of a collection as the bench of
//! `pixel-sharp` takes it, sharp to the pixel and without noise, the
//! PSNR of the luminance:
//!
//!                 sharp    open  choice    best
//!     Kodak      39.387  38.854  39.377  39.412
//!     McMaster   37.719  38.188  38.211  38.293
//!     Urban100   35.335  34.643  35.270  35.346
//!
//! On Kodak it keeps `sharp` on 23 of 24. `kodim04` it opens, 0.24
//! below `sharp`, and `kodim03` and `kodim07`, where `open` gives 0.46
//! and 0.13, it does not. On McMaster it opens 12 of 18, every one of
//! them rightly, keeps `sharp` rightly on `mcm04`, `mcm07` and `mcm08`,
//! and misses `mcm03`, `mcm12` and `mcm15`, where `open` gives 0.23 to
//! 0.84. On Urban100 it opens 19 of 100, and 13 of them fall by more
//! than 0.1: `urb071` by 1.98, `urb068` by 1.35, `urb096` by 0.72.
//!
//! The 109 windows of PixelShift200, `--shift`:
//!
//!     noise   sharp    open  choice    best   chosen
//!         1  49.627  +0.505  +0.500  +0.505   open 106, sharp 3
//!         4  44.707  +0.541  +0.541  +0.541   open 109
//!        16  39.058  +0.552  +0.552  +0.552   open 109
//!        64  33.038  +0.568  +0.568  +0.568   open 109
//!
//! `open` is the better set on every one of the 436 rows, by 0.04 at the
//! least, so a window that keeps `sharp` loses what `open` gives there:
//! 0.04 to 0.43 on the three at 1 time. No row falls below `sharp`.
//!
//! The noise read follows the noise put in: as a deviation in steps of
//! 0..255, 0.88, 1.68, 3.29 and 6.44 in the median for 1, 4, 16 and 64
//! times, 0.78 to 1.24 from the tenth to the ninetieth of a hundred at
//! 1 time. The most at 1 time is 3.09, fine structure all over.
//!
//! The other cameras, eight exposures as they were taken: `open` on all
//! eight, +0.136, where the better set of each gives +0.138. Two of them
//! say nothing, `k1ii_K1I9783` and `k1ii_K1I9784`: branches in the wind,
//! 4 and 2 cells of 3969 held still.
//!
//! A camera's own files, `--raw`: eight NEF as a development reads them,
//! the whole mosaic, with no truth to judge by. The set chosen and the
//! noise read:
//!
//!     z5_DSC_0517    ISO 400   open   1.41
//!     z6_DSC_0750    ISO 100   open   0.61
//!     z6ii_CZP_0299  ISO 100  sharp   0.66
//!     z7ii_Z72_0027  ISO 100   open   1.08
//!     z7_lossless    ISO 64   sharp   0.81
//!     z8_lossless    ISO 64    open   1.15
//!     z9_lossless    ISO 64    open   0.91
//!     zf_DSC_0040    ISO 160   open   0.94
//!
//! How it came to two sets and to the split, measured once and not by
//! this example.
//!
//! The choice was of a ladder of ten: `sharp`, `open` and eight sets
//! with a wider C1 band, as far as one that takes nearly the whole
//! corner. The wider sets gave the more the more noise there was: on
//! the 109 windows the choice was +1.32 at 1 time and +5.46 at 64 times,
//! where `open` gives +0.51 and +0.57. They were taken out. A wide C1
//! band softens a bright edge, leaves dark spots in its corners and a
//! weave of the cell on a flat surface, and in a camera's own files
//! these were plain to the eye where the dB figure said a gain.
//!
//! The cost of then counted all the band takes from the corner and is
//! not noise as luminance, six tenths of it lost. Held to the two sets
//! it kept `sharp` wherever nothing was read as noise: +0.000 on Kodak
//! and McMaster without noise and −0.041 on Urban100, +0.211, +0.159
//! and +0.175 with noise, and `open` on 90 of the 109 windows at 1 time.
//! McMaster without noise, where `open` gives +0.96, it left at +0.00.
//!
//! With the corner known, `known` above, the cost of now chooses nearly
//! the better of the two sets. Of the ten it chose too wide with the
//! corner known as well: −0.44 on Kodak as it is and −0.39 on McMaster,
//! −2.00 and −0.91 behind 1 px. The wide sets narrow the C2 band, and
//! the C2 band is not in the cost.
//!
//! So what was missing was the split. In the pictures of the
//! collections, on the two strips from the carrier of C1 to the carriers
//! of C2 the power is mostly colour, the luminance 0.25 of it on Kodak
//! in the median, 0.04 on McMaster and 0.52 on Urban100, and between
//! the strips mostly luminance, 0.82, 0.31 and 0.85. In the windows of
//! PixelShift200 the power on a strip rises towards the carrier of C2.
//! Hence the strips are read on their own and the copy of C2 is added
//! there. Without the law of colour, all the luminance law leaves
//! counted as colour, the windows open on 108 of 109 at 1 time and
//! Urban100 as it is falls to −0.26, the worst row by 2.54. One law of
//! colour for the strips and between them opened less often; a flat
//! floor under the laws gave nothing.
//!
//! The bound on the luminance came last. Behind a lens that does not
//! resolve the corner the colour falls as the lens does and not as a
//! power, and the luminance law leaves next to nothing there. What
//! stood over both laws then counted as luminance, many times its
//! law: Urban100 behind 1 px without noise kept `sharp` on 17 of
//! 100, +0.663 where it is +0.774 now, and 6 of the 109 windows kept
//! `sharp` at 1 time where 3 do now. A bound of 50, 100 or 200 times
//! gives the same figures; at 20 times and less the pictures of
//! Urban100 as they are, whose patterns do stand out of the law, open
//! more often where they should not.
//!
//! What else was tried on the same rows and did not hold: the two laws
//! fitted together with one lens over both; the luminance and the
//! colour as any falling curves of their distances and not powers; the
//! colour taken from what the two copies of C2 have in common; the
//! luminance held to fall towards the corner; the noise read from the
//! blocks whose spectrum is flat alone; a weight on the colour; the
//! zone of C2 in the cost. Each gained on some pictures and lost as
//! much or more on others. One set for every tile of 32 px, the better
//! of the two known, is 0.05 to 0.09 above the better set of every
//! picture, so a choice by place has little to give.
//!
//! So: of `pixel-sharp` and `open` a mosaic takes the one that is better
//! for it on most pictures, and the mean is above either set always on
//! every collection here. It is not right on every picture.
//!
//! What this does not say. The noise added is made up: Gaussian, grown
//! with the level, the same in every channel, on one camera at ISO 100;
//! there is no series taken at a high sensitivity here. At 1 time the
//! figures of PixelShift200 rest on the judge set right, and that on
//! the noise assumed, 3.2e-5 of the level. The six exposures of other
//! cameras are judged at the green photosites alone, where the luminance
//! hangs on C1 and not on C2.
//!
//! A picture that is fine structure all over reads some of it as noise,
//! and the split then finds colour where there is luminance: the choice
//! opens where it should not, by 1.98 dB on the worst picture of
//! Urban100. Bounding the noise by the floor of the spectrum did not
//! help. The pictures of the collections as they are read up to 13
//! steps of noise where none was added; what of that is the grain of
//! a scan is not known here.
//!
//! The laws are powers of the distance. A regular pattern, a fabric or
//! a screen, stands out of both and counts as luminance as far as 50
//! times its law, which speaks for `sharp`.
//!
//! The choice is one set for a whole mosaic. A picture with a sharp
//! part and a soft one takes one set for both. A dB figure weighs what
//! `open` leaves of a fine regular pattern against the noise it takes,
//! and an eye need not agree.

use mimizan_core::cfa::BayerPhase;
use mimizan_core::dubois::separate_dubois;
use mimizan_core::ingest::{ingest, IngestParams, Mosaic, NoiseModel};
use mimizan_core::kodak;
use mimizan_core::plane::Plane;
use mimizan_core::synth::{Rgb, Rng};
use mimizan_core::usm::gaussian_blur;
use mimizan_core::width::{self, cells, sets, Reading, Set, Split, BLOCK, REACH, STEP};
use rayon::prelude::*;
use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use std::path::{Path, PathBuf};

const BORDER: usize = 16;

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
    /// The set the cost takes when the picture the mosaic was made of
    /// says what of the corner is luminance and what colour.
    known: Option<usize>,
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
            known: None,
        }
    }

    fn best(&self) -> usize {
        (0..self.gain.len()).max_by(|a, b| self.gain[*a].total_cmp(&self.gain[*b])).unwrap()
    }
}

/// How often each set was chosen: `sharp 12, open 9`.
fn counts(chosen: impl Iterator<Item = usize>, sets: &[Set]) -> String {
    let mut n = vec![0usize; sets.len()];
    chosen.for_each(|k| n[k] += 1);
    let mut order: Vec<usize> = (0..sets.len()).filter(|k| n[*k] > 0).collect();
    order.sort_by(|a, b| n[*b].cmp(&n[*a]));
    order.iter().map(|k| format!("{} {}", sets[*k].name, n[*k])).collect::<Vec<_>>().join(", ")
}

/// One line of a table: `open`, the choice, the choice with the corner
/// known where it is, the better set of every mosaic, and how the choice
/// fell.
fn line(label: &str, rows: &[&Row]) {
    let sets = sets();
    let chosen: Vec<usize> = rows.iter().map(|r| width::choice(&r.read)).collect();
    let gain = |r: &Row, k: usize| r.gain[k];
    let known = match rows.iter().all(|r| r.known.is_some()) {
        true => format!("{:>+7.3}", mean(rows.iter().map(|r| r.gain[r.known.unwrap()]))),
        false => format!("{:>7}", ""),
    };
    println!(
        "{label:<22} {:>4} {:>7.3} {:>+7.3} {:>+7.3} {known} {:>+7.3}   {:>3} {:>3} {:>+7.2}   {}",
        rows.len(),
        mean(rows.iter().map(|r| r.psnr)),
        mean(rows.iter().map(|r| r.gain[1])),
        mean(rows.iter().zip(&chosen).map(|(r, k)| gain(r, *k))),
        mean(rows.iter().map(|r| r.gain[r.best()])),
        rows.iter().zip(&chosen).filter(|(r, k)| gain(r, **k) < -0.1).count(),
        rows.iter().zip(&chosen).filter(|(r, k)| gain(r, **k) < r.gain[1] - 0.3).count(),
        rows.iter().zip(&chosen).map(|(r, k)| gain(r, *k)).fold(f64::INFINITY, f64::min),
        counts(chosen.iter().copied(), sets),
    );
}

const HEAD: &str =
    "                          n   sharp    open  choice   known    best    <s  <o   worst   chosen";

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

/// The corner of `plane` as `width::read` takes that of a mosaic: the
/// blocks weighed by the level `mosaic` has there, a bin's worth of
/// variance in squared steps of 0..255.
fn corner_of(plane: &Plane, mosaic: &Plane) -> Vec<f64> {
    let (nx, ny) = (cells(plane.width), cells(plane.height));
    let fft = FftPlanner::<f64>::new().plan_fft_forward(BLOCK);
    let hann: Vec<f64> = (0..BLOCK)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / BLOCK as f64).cos())
        .collect();
    let power = hann.iter().map(|h| h * h).sum::<f64>().powi(2);
    let half = (BLOCK / 2) as isize;
    let mut corner = vec![0.0f64; REACH * REACH];
    let mut data = vec![Complex::new(0.0, 0.0); BLOCK * BLOCK];
    for (x0, y0) in (0..ny).flat_map(|by| (0..nx).map(move |bx| (bx * STEP, by * STEP))) {
        let level = mean((0..BLOCK).flat_map(|y| mosaic.row(y0 + y)[x0..x0 + BLOCK].iter().copied()));
        let mut site = [0.0f64; 4];
        for y in 0..BLOCK {
            for (x, v) in plane.row(y0 + y)[x0..x0 + BLOCK].iter().enumerate() {
                site[((y0 + y) & 1) * 2 + ((x0 + x) & 1)] += v / (BLOCK * BLOCK / 4) as f64;
            }
        }
        for y in 0..BLOCK {
            for (x, v) in plane.row(y0 + y)[x0..x0 + BLOCK].iter().enumerate() {
                let mean = site[((y0 + y) & 1) * 2 + ((x0 + x) & 1)];
                data[y * BLOCK + x] = Complex::new((v - mean) * hann[y] * hann[x], 0.0);
            }
        }
        fft2(fft.as_ref(), &mut data, BLOCK);
        let w = srgb_slope(level).powi(2);
        for dv in -half..half {
            for du in -half..half {
                if du.unsigned_abs() < REACH && dv.unsigned_abs() < REACH {
                    let at = (dv + half).rem_euclid(BLOCK as isize) as usize * BLOCK
                        + (du + half).rem_euclid(BLOCK as isize) as usize;
                    corner[dv.unsigned_abs() * REACH + du.unsigned_abs()] += w * data[at].norm_sqr();
                }
            }
        }
    }
    corner.iter_mut().for_each(|c| *c /= (nx * ny) as f64 * power);
    corner
}

/// The set the cost takes for `mosaic` when the luminance, the colour
/// and the noise of its corner are those of the picture it was made of:
/// `truth` its luminance and `clean` its mosaic before the noise.
fn known(mosaic: &Plane, clean: &Plane, truth: &Plane) -> usize {
    let less = |a: &Plane, b: &Plane| {
        Plane::from_vec(a.width, a.height, a.data.iter().zip(&b.data).map(|(a, b)| a - b).collect())
    };
    let noise = corner_of(&less(mosaic, clean), mosaic).iter().sum::<f64>() / (BLOCK * BLOCK) as f64;
    let split = Split { lum: corner_of(truth, mosaic), colour: corner_of(&less(clean, truth), mosaic) };
    let reading = Reading { noise, corner: Vec::new() };
    let cost = |k: usize| sets()[k].cost(&reading, &split);
    usize::from(cost(1) < cost(0))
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
            let clean = kodak::mosaic_rgb(&scene, BayerPhase::RGGB, NoiseModel::default(), &stem).mosaic;
            let truth = scene.luminance();
            let still = vec![true; cells(truth.width) * cells(truth.height)];
            let judged = judge(&mosaic, sets(), &|x, y| truth.at(x, y), None, &still, false);
            let known = known(&mosaic.plane, &clean.plane, &truth);
            Row { known: Some(known), ..Row::of(stem, &judged, None, read(&mosaic, &still)) }
        })
        .collect()
}

/// `--each DIR…`: every picture of a collection as it is, sharp to the
/// pixel and without noise, the way the bench of `pixel-sharp` takes
/// it: the PSNR of the luminance with `pixel-sharp`, with `open`, with
/// the set the mosaic chooses, and with the better of the two.
fn each(dirs: &[String]) {
    let sets = sets();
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
            let (chosen, best) = (width::choice(&row.read), row.best());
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
    let dirs =
        [("kodak", "testdata/kodak"), ("mcmaster", "testdata/mcmaster"), ("urban100", "testdata/urban100")];
    let mut all: Vec<(&str, f64, f64, Row)> = Vec::new();
    println!("{HEAD}");
    for (family, dir) in dirs {
        let files = png_files(dir);
        for sigma in SOFT {
            for times in TIMES {
                let rows = rows_of(&files, sigma, times);
                line(&format!("{family} {sigma} px ×{times}"), &rows.iter().collect::<Vec<_>>());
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
        line(&format!("{family} without noise"), &of(&|t| t == 0.0));
        line(&format!("{family} with noise"), &of(&|t| t > 0.0));
        line(&format!("{family} all 15 ways"), &of(&|_| true));
    }
}

fn shift(names: &[PathBuf]) {
    let sets = sets();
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
            let (chosen, best) = (width::choice(&row.read), row.best());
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
        line("other cameras", &others.iter().collect::<Vec<_>>());
    }
    if rows.is_empty() {
        return;
    }
    let of = |keep: &dyn Fn(usize, f64) -> bool| -> Vec<&Row> {
        rows.iter().filter(|(i, t, _)| keep(*i, *t)).map(|(.., r)| r).collect()
    };
    for times in RAISED {
        line(&format!("×{times}"), &of(&|_, t| t == times));
    }
    line("all four", &of(&|_, _| true));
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

/// `--raw FILE…`: what the mosaic of a camera's own file reads as noise
/// and which set it takes.
fn raw(names: &[PathBuf]) {
    println!("{:<22} {:<10} {:>5} {:>6}", "", "", "set", "noise");
    for name in names {
        match mosaic_of(name) {
            Ok((mosaic, exposure)) => {
                let chosen = width::choose(&mosaic);
                println!(
                    "{:<22} {:<10} {:>5} {:>6.2}",
                    name.file_stem().unwrap().to_string_lossy(),
                    exposure.split(" · ").next().unwrap_or(""),
                    chosen.set,
                    chosen.noise
                );
            }
            Err(err) => eprintln!("{err}"),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => collections(),
        Some("--shift") => shift(&args[1..].iter().map(PathBuf::from).collect::<Vec<_>>()),
        Some("--each") => each(&args[1..]),
        Some("--raw") => raw(&args[1..].iter().map(PathBuf::from).collect::<Vec<_>>()),
        Some(other) => {
            eprintln!("mosaic_breite: {other}? Without a flag, --each DIR…, --shift NAME… or --raw FILE…");
            std::process::exit(2);
        }
    }
}
