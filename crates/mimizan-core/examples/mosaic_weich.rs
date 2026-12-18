//! Does the sharpness of the picture decide the knob set, and can the
//! mosaic say how sharp it is?
//!
//! `mosaic_satz` and `mosaic_ort` found McMaster wanting the wider sets on
//! nearly every picture and cell while Kodak and Urban100 want them almost
//! nowhere, and no reading of the colour put the three on one scale. The
//! four Nikon Z f files of the bin report also chose wider bands, and a
//! lens leaves less luminance near the carriers than a picture scaled down
//! to its pixel grid has. This example tests that as the cause: every
//! picture is blurred with a Gaussian of 0, 0.5, 0.75, 1 and 1.5 px before
//! it is mosaicked, as `mimizan bench kodak --blur` does, and the wider
//! sets are measured against today's on every step.
//!
//! The original of each step is the blurred picture. It is the judge, the
//! same luminance PSNR as `mimizan bench kodak` (sRGB 0..255, border 16,
//! RGGB). It is not in the readings.
//!
//! The readings are sums over 64 px Hann blocks of the whole mosaic, the
//! mean of each of the four photosite kinds taken out of a block first:
//! - `hf`: luminance on the two axes at 0.28–0.40 c/px against 0.13–0.25,
//!   in strips 0.05 wide. Today's set gives both to the luminance.
//! - `sh`: baseband in the square ring 0.13–0.25 against 0.02–0.06.
//! - `f1`: how the C1 copy falls off from 0.02–0.06 to 0.095–0.32, against
//!   how the baseband falls off over the same offsets.
//! - `ga1`: what the two C2 copies share at 0.06–0.13, against the copy
//!   across its carrier.
//! - `sat`: colour against luminance at 0.02–0.06.
//! - `ga2`, `ga3`: as `ga1`, at 0.13–0.20 and at 0.20–0.27. Added after
//!   the first run, for the pictures on which `ga1` is already at 1.
//!
//! Written down before the run: a wider set is right where `hf` or `sh` is
//! low, and where `f1`, `ga1` or `sat` is high.
//!
//! A gate is a reading, a side and a cut, for one set against today's. It
//! is chosen on all the steps of two collections and judged on all the
//! steps of the third. The five steps of one picture are not five
//! pictures.
//!
//! # The ladder
//!
//! Run on 18 December 2026 on Kodak, McMaster and Urban100. `open` forced
//! on every picture, by step of the blur: Kodak −0.533, −0.010, +0.862,
//! +1.221, +1.355 dB with 2, 11, 23, 24 and 24 of 24 rising; McMaster
//! +0.469 to +1.619; Urban100 −0.692, −0.301, +0.446, +0.795, +0.955. The
//! same pictures that lose with the wider set as they are gain with it once
//! they are 0.75 px soft. Today's set stands at 50.0, 47.3 and 47.6 dB on
//! that step, so the errors it leaves there are small.
//!
//! `ga1` carried the cut over: for `open` the three folds chose 0.695,
//! 0.693 and 0.704, for `ring` 0.437, 0.555 and 0.499. With `ring` and
//! `open` alone and each fold's own cuts the rule gives, over the five
//! steps, Kodak +0.703 dB of the +0.728 the original would choose among
//! the three sets, McMaster +1.197 of +1.212 and Urban100 +0.447 of
//! +0.525. On the step without blur: Kodak −0.015, McMaster +0.531,
//! Urban100 −0.004. Rows that fall: 16 of 120, 0 of 90, 48 of 500; the
//! worst is urb059 at 0.5 px, −0.537. `hf` and `sh` carried nothing over,
//! `f1` less than `ga1`.
//!
//! # Beyond the grid
//!
//! `--knobs` moves one knob at a time away from the set the rule chose, on
//! the steps up to 1 px. `ring_wide` has no room: 0.22 and 0.28 lose on
//! every step of every collection. `c2_narrow` 0.13, `c1_narrow` 0.16 and
//! `transition` 0.20 gain at 0.75 and at 1 px on all three collections,
//! as does `attenuation_db` 60, which was not taken. `soft` is `open`
//! with the first three. Single moves do not add up, so `soft` is
//! measured as a whole. Forced on every
//! picture it gives, by step: Kodak −1.320, −0.471, +1.524, +2.654,
//! +3.131; McMaster +0.324, +0.977, +2.036, +2.677, +3.253; Urban100
//! −1.430, −0.874, +0.742, +1.944, +2.154.
//!
//! The cut from which `soft` earns more than `open` came out at 0.821,
//! 0.860 and 0.820 of `ga1` in the three folds. With each fold's own three
//! cuts the rule gives Kodak +1.454 dB (by step −0.075, +0.114, +1.445,
//! +2.654, +3.131), McMaster +1.927 (+0.594, +1.125, +1.988, +2.677,
//! +3.253) and Urban100 +0.856 (−0.022, +0.075, +0.888, +1.730, +1.608).
//! Rows that fall: 16 of 120, 1 of 90, 45 of 500. The worst are kodim23
//! without blur, −0.849, and urb081 at 1.5 px, −2.347 from 60.5 dB.
//! `ga2` rises a step later than `ga1`, on Kodak 0.049, 0.109, 0.348,
//! 0.708 and 0.992 against 0.423, 0.653, 0.949, 0.996 and 1.000. The rule
//! does not use it. The median of `ga3` stays under 0.1 up to 1 px.
//!
//! Where `soft` gains, today's set already stands at 47 to 65 dB. With
//! [`ROUND`], `soft` from 0.90, the step without blur is back at −0.015,
//! +0.584 and −0.012.
//!
//! # The bin is not a fair judge
//!
//! `--sites` halves every picture four ways. `same` and `bin` differ in
//! one thing: `bin` takes B from the fourth pixel of a 2×2 cell, as the
//! bin of a camera file does, where `same` takes it from the first, with
//! R. On the pictures as they are, `pair`, the two knobs all four Z f
//! files of the bin report opened, goes from −0.242 dB with 0 of 24
//! rising to +0.053 with 17 on Kodak, from −0.006 with 10 of 18 to +0.149
//! with 17 on McMaster, and from −0.195 with 18 of 100 to +0.147 with 81
//! on Urban100. `c2` goes from −0.164 with 22 of 100 to +0.236 with 95 on
//! Urban100. Blurred by 1 px before the halving, `c2` on Urban100 goes
//! from −0.164 with 44 to +0.682 with 100 of 100. R and B half a pixel
//! apart put a colour fringe on every edge of the bin's original, and the
//! wider C2 band is right for that fringe. The exposed mosaic has no such
//! fringe from its sites.
//!
//! On the eight camera files of `--raw`, brought to a quarter with all
//! three colours on one spot, every wider set loses on every file: `open`
//! −0.591 to −1.359, `pair` −0.240 to −0.897, `c2` −0.019 to −1.168.
//! With R and B left a quarter pixel apart `open` loses less on all
//! eight, −0.157 to −0.819. On the bins of the same files `pair` gains on
//! seven. The quarter is sharper than the bin and its R and B are
//! weighed 3 to 1 where G is not, so the two quarters differ in more than
//! the spot.
//!
//! Six of the eight quarters read under 0.50 and keep today's set. Z 5
//! and Z 6 read 0.719 and 0.741, get `open` and lose 0.591 and 0.770.
//! Both show a sharp subject in front of a background out of focus. One
//! reading for the whole picture is not enough there. `mosaic_lokal`
//! takes that up.
//!
//! # Camera files
//!
//! `--raw` reads camera files. A file has no original at its own size, so
//! the rule is judged on its bin (every 2×2 cell one RGB pixel, mosaicked
//! again, as in the bin report) and on the bin drawn up to twice its size.
//! Both have the fringe of the bin in their original. On eight Nikon files
//! of raw.pixls.us, one each of Z 5, Z 6, Z 6 II, Z 7, Z 7 II, Z 8, Z 9
//! and Z f: the bins read 0.361 to 0.865; the rule opens three (+0.275,
//! +0.178, +0.347) and leaves five. At twice the size all eight read 0.98
//! and get `soft`: +1.030 to +1.520, where `open` gives +0.373 to +0.864.
//! As exposed the eight read 0.435 to 0.904: one would get `soft`, four
//! `open`, two `ring`, one today's set. What that does to the exposed
//! mosaic is not measured; nothing here measures the colour either.
//!
//!     cargo run --release -p mimizan-core --example mosaic_weich
//!     cargo run --release -p mimizan-core --example mosaic_weich -- --rows
//!     cargo run --release -p mimizan-core --example mosaic_weich -- --raw testdata/nikon/*.NEF
//!     cargo run --release -p mimizan-core --example mosaic_weich -- --knobs testdata/kodak testdata/mcmaster testdata/urban100
//!     cargo run --release -p mimizan-core --example mosaic_weich -- --sites testdata/kodak testdata/mcmaster testdata/urban100 testdata/nikon/*.NEF

use mimizan_core::cfa::{BayerPhase, Color};
use mimizan_core::dubois::{separate_dubois, DuboisParams};
use mimizan_core::ingest::{ingest, IngestParams, Mosaic, NoiseModel};
use mimizan_core::kodak;
use mimizan_core::plane::Plane;
use mimizan_core::resize::resize;
use mimizan_core::synth::Rgb;
use mimizan_core::usm::gaussian_blur;
use rayon::prelude::*;
use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use std::path::{Path, PathBuf};

const BORDER: usize = 16;
const SIGMAS: [f64; 5] = [0.0, 0.5, 0.75, 1.0, 1.5];
const R: usize = 7;
const READS: [&str; R] = ["hf", "sh", "f1", "ga1", "sat", "ga2", "ga3"];
/// The side written down before the run: the wider set where the reading
/// is at or above the cut.
const EXPECT_ABOVE: [bool; R] = [false, false, true, true, true, true, true];
/// A picture rose or fell when it moved by more than this, dB.
const MOVED: f64 = 0.0005;
/// The reading the rule uses.
const RULE_READ: usize = 3;

/// From which reading the rule takes `ring`, `open` and `soft`.
#[derive(Clone, Copy)]
struct Cuts {
    ring: f64,
    open: f64,
    soft: f64,
}

/// The round cuts. The three folds chose 0.437, 0.555 and 0.499 for
/// `ring`, 0.695, 0.693 and 0.704 for `open`, and 0.821, 0.860 and 0.820
/// for `soft` on 18 December 2026. `soft` stands later than the folds put
/// it: the bins of two camera files read 0.855 and 0.865 and do better
/// with `open`, and the three collections lose under 0.03 dB by the move.
const ROUND: Cuts = Cuts { ring: 0.50, open: 0.70, soft: 0.90 };

impl Cuts {
    /// The set a mosaic that reads `r` gets.
    fn set(&self, r: f64) -> &'static str {
        if !r.is_finite() || r < self.ring {
            "today"
        } else if r < self.open {
            "ring"
        } else if r < self.soft {
            "open"
        } else {
            "soft"
        }
    }
}

struct Alt {
    name: &'static str,
    p: DuboisParams,
}

/// The wider sets. `open` is the set the majority of McMaster wrote, `c1`
/// and `ring` its halves, `pair` the two knobs all four Z f files opened,
/// `c2` both C2 bands, `wide` all of them at once. `soft` is `open` with
/// three knobs beyond the grid of the earlier runs: the narrow C2 band at
/// 0.13, the narrow C1 band at 0.16 and a transition of 0.20.
fn alts() -> Vec<Alt> {
    let d = DuboisParams::default();
    let open = DuboisParams { c1_narrow: 0.13, c1_wide: 0.32, ring_power: 1.0, ring_tensor: 0.4, ..d };
    vec![
        Alt { name: "open", p: open },
        Alt { name: "c1", p: DuboisParams { c1_narrow: 0.13, c1_wide: 0.32, ..d } },
        Alt { name: "ring", p: DuboisParams { ring_power: 1.0, ring_tensor: 0.4, ..d } },
        Alt { name: "pair", p: DuboisParams { c1_narrow: 0.13, c2_wide: 0.34, ..d } },
        Alt { name: "c2", p: DuboisParams { c2_narrow: 0.13, c2_wide: 0.34, ..d } },
        Alt {
            name: "wide",
            p: DuboisParams {
                c1_narrow: 0.13,
                c1_wide: 0.32,
                c2_narrow: 0.13,
                c2_wide: 0.34,
                ring_power: 1.0,
                ring_tensor: 0.4,
                ..d
            },
        },
        Alt { name: "soft", p: DuboisParams { c2_narrow: 0.13, c1_narrow: 0.16, transition: 0.20, ..open } },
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

/// The five readings of one mosaic.
fn measure(mosaic: &Mosaic) -> [f64; R] {
    const N: usize = 64;
    const STEP: usize = 32;
    const STRIP: f64 = 0.05;
    let half = (N / 2) as isize;
    let m = &mosaic.plane;
    let c = mosaic.phase.expect("bayer").carriers();
    let sign = c.a * c.b;
    let fft = FftPlanner::<f64>::new().plan_fft_forward(N);
    let hann: Vec<f64> =
        (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()).collect();
    // Baseband on the axes: 0.13–0.25 and 0.28–0.40.
    let mut axis = [0.0f64; 2];
    // Baseband rings: 0.02–0.06, 0.13–0.25, 0.095–0.32.
    let mut base = [0.0f64; 3];
    // C1 copy rings: 0.02–0.06, 0.095–0.32.
    let mut c1 = [0.0f64; 2];
    // What the C2 copies share at 0.02–0.06.
    let mut low_shared = 0.0f64;
    // In the two strips at 0.06–0.13, 0.13–0.20 and 0.20–0.27: shared, and
    // the copy across its carrier.
    let mut near = [[0.0f64; 2]; 3];
    let mut data = vec![Complex::new(0.0, 0.0); N * N];
    let mut y0 = 0;
    while y0 + N <= m.height {
        let mut x0 = 0;
        while x0 + N <= m.width {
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
            for dv in -half..half {
                for du in -half..half {
                    let (fu, fv) = (du.abs() as f64 / N as f64, dv.abs() as f64 / N as f64);
                    let l = at(du, dv).norm_sqr();
                    let d = at(du + half, dv + half).norm_sqr();
                    let a = at(du + half, dv);
                    let b = at(du, dv + half);
                    let x = sign * (a * b.conj()).re;
                    let r = fu.max(fv);
                    if (0.02..0.06).contains(&r) {
                        base[0] += l;
                        c1[0] += d;
                        low_shared += x;
                    }
                    if (0.13..0.25).contains(&r) {
                        base[1] += l;
                    }
                    if (0.095..0.32).contains(&r) {
                        base[2] += l;
                        c1[1] += d;
                    }
                    // Copy a is crossed by a horizontal offset, copy b by a vertical one.
                    for (off, other, across) in [(fu, fv, a.norm_sqr()), (fv, fu, b.norm_sqr())] {
                        if other > STRIP {
                            continue;
                        }
                        if (0.13..0.25).contains(&off) {
                            axis[0] += l;
                        } else if (0.28..0.40).contains(&off) {
                            axis[1] += l;
                        }
                        let band = [(0.06, 0.13), (0.13, 0.20), (0.20, 0.27)];
                        if let Some(k) = band.iter().position(|(lo, hi)| off >= *lo && off < *hi) {
                            near[k][0] += x;
                            near[k][1] += across;
                        }
                    }
                }
            }
            x0 += STEP;
        }
        y0 += STEP;
    }
    let ratio = |n: f64, d: f64| if d > 0.0 { n / d } else { f64::NAN };
    [
        ratio(axis[1], axis[0]),
        ratio(base[1], base[0]),
        ratio(c1[0] * base[2], base[0] * c1[1]),
        ratio(near[0][0], near[0][1]),
        ratio(low_shared + c1[0], base[0]),
        ratio(near[1][0], near[1][1]),
        ratio(near[2][0], near[2][1]),
    ]
}

/// One picture on one step of the blur.
struct Row {
    stem: String,
    step: usize,
    fixed: f64,
    /// dB of each wider set over today's.
    gain: Vec<f64>,
    reads: [f64; R],
}

/// Today's luminance PSNR of `rgb` mosaicked, what each wider set adds to
/// it, and the readings of that mosaic.
fn versus(rgb: &Rgb, noise: NoiseModel, stem: &str, alts: &[Alt]) -> (f64, Vec<f64>, [f64; R]) {
    let truth = rgb.luminance();
    let phase = BayerPhase::RGGB;
    let mosaic = kodak::mosaic_rgb(rgb, phase, noise, stem).mosaic;
    let psnr =
        |p: &DuboisParams| kodak::quality(&separate_dubois(&mosaic, phase, p).lum, &truth, BORDER).psnr_db;
    let fixed = psnr(&DuboisParams::default());
    (fixed, alts.iter().map(|a| psnr(&a.p) - fixed).collect(), measure(&mosaic))
}

fn rows_of(file: &Path, alts: &[Alt]) -> Vec<Row> {
    let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
    let sharp = kodak::load_srgb8(file).expect("png");
    SIGMAS
        .iter()
        .enumerate()
        .map(|(step, &sigma)| {
            let blur = |p: &Plane| if sigma > 0.0 { gaussian_blur(p, sigma) } else { p.clone() };
            let rgb = Rgb { r: blur(&sharp.r), g: blur(&sharp.g), b: blur(&sharp.b) };
            let (fixed, gain, reads) = versus(&rgb, kodak::quantisation_noise(), &stem, alts);
            Row { stem: stem.clone(), step, fixed, gain, reads }
        })
        .collect()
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

fn median(mut v: Vec<f64>) -> f64 {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

#[derive(Clone, Copy)]
struct Gate {
    read: usize,
    above: bool,
    cut: f64,
}

impl Gate {
    fn opens(&self, row: &Row) -> bool {
        let r = row.reads[self.read];
        r.is_finite() && ((r >= self.cut) == self.above)
    }

    fn side(&self) -> &'static str {
        if self.above {
            ">="
        } else {
            "< "
        }
    }

    fn gain(&self, row: &Row, a: usize) -> f64 {
        if self.opens(row) {
            row.gain[a]
        } else {
            0.0
        }
    }
}

/// The side and cut of reading `read` that raise the mean of the
/// collections' mean gains most, and that mean. Cuts lie midway between
/// neighbouring readings. `None` when no cut earns anything.
fn fit(train: &[&[Row]], a: usize, read: usize) -> Option<(Gate, f64)> {
    let mut v: Vec<f64> =
        train.iter().flat_map(|rows| rows.iter().map(|r| r.reads[read])).filter(|r| r.is_finite()).collect();
    v.sort_by(f64::total_cmp);
    let mut best: Option<(Gate, f64)> = None;
    for pair in v.windows(2) {
        for above in [true, false] {
            let gate = Gate { read, above, cut: 0.5 * (pair[0] + pair[1]) };
            let g = mean(train.iter().map(|rows| mean(rows.iter().map(|r| gate.gain(r, a)))));
            if g > 1e-6 && best.is_none_or(|(_, b)| g > b) {
                best = Some((gate, g));
            }
        }
    }
    best
}

fn print_steps(sets: &[(&str, Vec<Row>)], alts: &[Alt]) {
    println!(
        "\n== every wider set forced on every picture, step by step: mean dB over today's, and how many rise"
    );
    print!("{:<9} {:>5} {:>8}", "", "sigma", "today");
    for a in alts {
        print!(" {:>13}", a.name);
    }
    println!(" {:>13}", "the best one");
    for (name, rows) in sets {
        for (step, sigma) in SIGMAS.iter().enumerate() {
            let here: Vec<&Row> = rows.iter().filter(|r| r.step == step).collect();
            print!("{name:<9} {sigma:>5.2} {:>8.3}", mean(here.iter().map(|r| r.fixed)));
            for a in 0..alts.len() {
                print!(
                    " {:>+7.3} {:>2}/{:<2}",
                    mean(here.iter().map(|r| r.gain[a])),
                    here.iter().filter(|r| r.gain[a] > MOVED).count(),
                    here.len()
                );
            }
            // The original picks, per picture, the best of the wider sets or today's.
            println!(" {:>+7.3}", mean(here.iter().map(|r| r.gain.iter().copied().fold(0.0, f64::max))));
        }
    }
}

fn print_reads(sets: &[(&str, Vec<Row>)]) {
    println!("\n== the readings, median of each collection on each step");
    print!("{:<9} {:>5}", "", "sigma");
    for r in READS {
        print!(" {r:>7}");
    }
    println!();
    for (name, rows) in sets {
        for (step, sigma) in SIGMAS.iter().enumerate() {
            print!("{name:<9} {sigma:>5.2}");
            for read in 0..R {
                print!(
                    " {:>7.3}",
                    median(rows.iter().filter(|r| r.step == step).map(|r| r.reads[read]).collect())
                );
            }
            println!();
        }
    }
}

fn print_gates(sets: &[(&str, Vec<Row>)], alts: &[Alt]) {
    println!("\n== a gate chosen on the other collections, judged on the one it never saw (dB)");
    for (a, alt) in alts.iter().enumerate() {
        println!("{}:", alt.name);
        for (held, (name, rows)) in sets.iter().enumerate() {
            let train: Vec<&[Row]> =
                sets.iter().enumerate().filter(|(i, _)| *i != held).map(|(_, s)| s.1.as_slice()).collect();
            println!(
                " {name}: on all {:+.3}, the original choosing {:+.3}",
                mean(rows.iter().map(|r| r.gain[a])),
                mean(rows.iter().map(|r| r.gain[a].max(0.0)))
            );
            for read in 0..R {
                let Some((gate, chosen)) = fit(&train, a, read) else {
                    println!("  {:<4} no cut earns anything where it was chosen", READS[read]);
                    continue;
                };
                let gains: Vec<f64> = rows.iter().map(|r| gate.gain(r, a)).collect();
                let worst = rows.iter().zip(&gains).min_by(|x, y| x.1.total_cmp(y.1)).expect("rows");
                print!(
                    "  {:<4} {} {:>7.4} {:<6} chosen {:>+6.3}   here {:>+6.3}   opened {:>3}/{:<3} rose {:>3} fell {:>3}   by step",
                    READS[read],
                    gate.side(),
                    gate.cut,
                    if gate.above == EXPECT_ABOVE[read] { "" } else { "turned" },
                    chosen,
                    mean(gains.iter().copied()),
                    rows.iter().filter(|r| gate.opens(r)).count(),
                    rows.len(),
                    gains.iter().filter(|g| **g > MOVED).count(),
                    gains.iter().filter(|g| **g < -MOVED).count(),
                );
                for step in 0..SIGMAS.len() {
                    print!(
                        " {:>+6.3}",
                        mean(rows.iter().filter(|r| r.step == step).map(|r| gate.gain(r, a)))
                    );
                }
                println!("   worst {} at {} {:+.3}", worst.0.stem, SIGMAS[worst.0.step], worst.1);
            }
        }
    }
}

fn alt_named(alts: &[Alt], name: &str) -> usize {
    alts.iter().position(|a| a.name == name).expect("set")
}

/// The set the rule gives one row and what it earns there.
fn rule(row: &Row, alts: &[Alt], cuts: Cuts) -> (&'static str, f64) {
    match cuts.set(row.reads[RULE_READ]) {
        "today" => ("today", 0.0),
        set => (set, row.gain[alt_named(alts, set)]),
    }
}

/// The cut of the rule's reading, at or above `floor`, from which set `to`
/// earns most over set `from`. Infinite when none earns anything.
fn fit_step(train: &[&[Row]], from: usize, to: usize, floor: f64) -> f64 {
    let mut v: Vec<f64> = train
        .iter()
        .flat_map(|rows| rows.iter().map(|r| r.reads[RULE_READ]))
        .filter(|r| r.is_finite() && *r >= floor)
        .collect();
    v.sort_by(f64::total_cmp);
    let mut best = (f64::INFINITY, 1e-6);
    for pair in v.windows(2) {
        let cut = 0.5 * (pair[0] + pair[1]);
        let over = |r: &Row| if r.reads[RULE_READ] >= cut { r.gain[to] - r.gain[from] } else { 0.0 };
        let g = mean(train.iter().map(|rows| mean(rows.iter().map(over))));
        if g > best.1 {
            best = (cut, g);
        }
    }
    best.0
}

fn print_rule_line(label: &str, rows: &[Row], alts: &[Alt], cuts: Cuts) {
    let gains: Vec<f64> = rows.iter().map(|r| rule(r, alts, cuts).1).collect();
    let mut among = vec![alt_named(alts, "ring"), alt_named(alts, "open")];
    if cuts.soft.is_finite() {
        among.push(alt_named(alts, "soft"));
    }
    let worst = rows.iter().zip(&gains).min_by(|x, y| x.1.total_cmp(y.1)).expect("rows");
    print!(
        " {label:<9} ring {:.3}, open {:.3}, soft {:<5.3}:  {:>+6.3}  of {:>+6.3}   rose {:>3} fell {:>3} of {:<3}  by step",
        cuts.ring,
        cuts.open,
        cuts.soft,
        mean(gains.iter().copied()),
        mean(rows.iter().map(|r| among.iter().map(|a| r.gain[*a]).fold(0.0, f64::max))),
        gains.iter().filter(|g| **g > MOVED).count(),
        gains.iter().filter(|g| **g < -MOVED).count(),
        rows.len()
    );
    for step in 0..SIGMAS.len() {
        print!(" {:>+6.3}", mean(rows.iter().zip(&gains).filter(|(r, _)| r.step == step).map(|(_, g)| *g)));
    }
    println!("   worst {} at {} {:+.3}", worst.0.stem, SIGMAS[worst.0.step], worst.1);
}

/// The rule: one reading, three cuts, four sets. First with the cuts each
/// fold chose without the collection it is judged on, without `soft` and
/// with it, then with the round cuts for all.
fn print_rule(sets: &[(&str, Vec<Row>)], alts: &[Alt]) {
    println!(
        "\n== the rule: {} decides between today's set, ring, open and soft (dB, and of what the original would choose among them)",
        READS[RULE_READ]
    );
    let (open, soft) = (alt_named(alts, "open"), alt_named(alts, "soft"));
    for with_soft in [false, true] {
        println!(
            "cuts chosen without the collection they are judged on, {}:",
            if with_soft { "with soft" } else { "without soft" }
        );
        for (held, (name, rows)) in sets.iter().enumerate() {
            let train: Vec<&[Row]> =
                sets.iter().enumerate().filter(|(i, _)| *i != held).map(|(_, s)| s.1.as_slice()).collect();
            let cut = |set: &str| {
                fit(&train, alt_named(alts, set), RULE_READ)
                    .filter(|(g, _)| g.above)
                    .map_or(f64::INFINITY, |(g, _)| g.cut)
            };
            let mut cuts = Cuts { ring: cut("ring"), open: cut("open"), soft: f64::INFINITY };
            if with_soft {
                cuts.soft = fit_step(&train, open, soft, cuts.open);
            }
            print_rule_line(name, rows, alts, cuts);
        }
    }
    println!("the round cuts, the same for all:");
    for (name, rows) in sets {
        print_rule_line(name, rows, alts, ROUND);
    }
}

/// A camera file has no original at its own size. Its bin has one: every
/// 2×2 cell as one RGB pixel, mosaicked again, as in the bin report. The
/// bin drawn up to twice its size is the soft row of that report.
fn print_raw(files: &[PathBuf], alts: &[Alt]) {
    println!(
        "== camera files: {} of the mosaic as exposed, then the bin and the bin at twice its size against their originals (dB)",
        READS[RULE_READ]
    );
    print!("{:<28} {:>6} {:<6} {:>8}", "", READS[RULE_READ], "rule", "today");
    for a in alts {
        print!(" {:>7}", a.name);
    }
    println!(" {:>9}", "the rule");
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
        let r = measure(&full)[RULE_READ];
        println!("{:<28} {r:>6.3} {:<6} {:>8}", format!("{stem} as exposed"), ROUND.set(r), "no original");
        drop(full);
        let (bin, noise) = kodak::binned_raw(file).expect("bin");
        let twice = |p: &Plane| resize(p, p.width * 2, p.height * 2);
        let soft = Rgb { r: twice(&bin.r), g: twice(&bin.g), b: twice(&bin.b) };
        for (label, rgb) in [("bin", &bin), ("bin at twice", &soft)] {
            let (fixed, gain, reads) = versus(rgb, noise, &stem, alts);
            let row = Row { stem: stem.clone(), step: 0, fixed, gain, reads };
            let (set, earned) = rule(&row, alts, ROUND);
            print!("{:<28} {:>6.3} {set:<6} {fixed:>8.3}", format!("{stem} {label}"), row.reads[RULE_READ]);
            for g in &row.gain {
                print!(" {g:>+7.3}");
            }
            println!(" {earned:>+9.3}");
        }
    }
}

/// The two sets the rule had before `soft`, for a mosaic that reads `r`.
/// The moves of `--knobs` start from them.
fn rule_set(r: f64) -> (&'static str, DuboisParams) {
    let d = DuboisParams::default();
    if r.is_finite() && r >= ROUND.open {
        ("open", DuboisParams { c1_narrow: 0.13, c1_wide: 0.32, ring_power: 1.0, ring_tensor: 0.4, ..d })
    } else if r.is_finite() && r >= ROUND.ring {
        ("ring", DuboisParams { ring_power: 1.0, ring_tensor: 0.4, ..d })
    } else {
        ("today", d)
    }
}

type Setter = fn(&mut DuboisParams, f64);

/// Single moves away from the set the rule chose, on the coarse grid and
/// beyond it.
fn moves() -> Vec<(String, Setter, f64)> {
    let one: [(&str, &[f64], Setter); 8] = [
        ("c2n", &[0.13, 0.16], |p, v| p.c2_narrow = v),
        ("c1n", &[0.16, 0.20], |p, v| p.c1_narrow = v),
        ("rwide", &[0.22, 0.28], |p, v| p.ring_wide = v),
        ("trans", &[0.15, 0.20], |p, v| p.transition = v),
        ("atten", &[60.0], |p, v| p.attenuation_db = v),
        ("esig", &[3.0, 7.0], |p, v| p.energy_sigma = v),
        ("tpow", &[0.8], |p, v| p.tensor_power = v),
        ("tsig", &[1.2], |p, v| p.tensor_sigma = v),
    ];
    one.iter()
        .flat_map(|(name, values, set)| values.iter().map(move |v| (format!("{name}_{v}"), *set, *v)))
        .collect()
}

/// `--knobs dir…`: on the steps up to 1 px, what every single move away
/// from the rule's set does, as tab-separated rows.
fn print_knobs(dirs: &[String]) {
    let moves = moves();
    print!("set\tbild\tsigma\tbase\tdb");
    for r in READS {
        print!("\t{r}");
    }
    for (name, _, _) in &moves {
        print!("\t{name}");
    }
    println!();
    for dir in dirs {
        let name = dir.rsplit('/').next().unwrap_or(dir);
        let lines: Vec<String> = png_files(dir)
            .par_iter()
            .flat_map_iter(|file| {
                let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
                let sharp = kodak::load_srgb8(file).expect("png");
                let moves = &moves;
                SIGMAS[..4]
                    .iter()
                    .map(move |&sigma| {
                        let blur = |p: &Plane| if sigma > 0.0 { gaussian_blur(p, sigma) } else { p.clone() };
                        let rgb = Rgb { r: blur(&sharp.r), g: blur(&sharp.g), b: blur(&sharp.b) };
                        let truth = rgb.luminance();
                        let phase = BayerPhase::RGGB;
                        let mosaic =
                            kodak::mosaic_rgb(&rgb, phase, kodak::quantisation_noise(), &stem).mosaic;
                        let psnr = |p: &DuboisParams| {
                            kodak::quality(&separate_dubois(&mosaic, phase, p).lum, &truth, BORDER).psnr_db
                        };
                        let reads = measure(&mosaic);
                        let (base_name, base) = rule_set(reads[RULE_READ]);
                        let fixed = psnr(&base);
                        let mut line = format!("{name}\t{stem}\t{sigma}\t{base_name}\t{fixed:.4}");
                        for r in reads {
                            line.push_str(&format!("\t{r:.6}"));
                        }
                        for (_, set, value) in moves {
                            let mut p = base;
                            set(&mut p, *value);
                            line.push_str(&format!("\t{:.4}", psnr(&p) - fixed));
                        }
                        line
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        for l in lines {
            println!("{l}");
        }
    }
}

/// How a picture is brought to half its size.
#[derive(Clone, Copy)]
enum Half {
    /// Every plane the mean of the four pixels of a 2x2 cell.
    Mean,
    /// Every plane the first pixel of the cell.
    First,
    /// G the mean of the second and third pixel, R and B both the first.
    Same,
    /// What the bin of a camera file is: G the same, R the first pixel and
    /// B the fourth, so R and B lie half a pixel of the bin apart.
    Bin,
}

const HALVES: [(&str, Half); 4] =
    [("mean", Half::Mean), ("first", Half::First), ("same", Half::Same), ("bin", Half::Bin)];

fn half(src: &Rgb, kind: Half) -> Rgb {
    let (w, h) = (src.r.width / 2, src.r.height / 2);
    let mut out = Rgb::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let at = |p: &Plane, dx: usize, dy: usize| p.at(2 * x + dx, 2 * y + dy);
            let all = |p: &Plane| (at(p, 0, 0) + at(p, 1, 0) + at(p, 0, 1) + at(p, 1, 1)) / 4.0;
            let pair = |p: &Plane| (at(p, 1, 0) + at(p, 0, 1)) / 2.0;
            let (r, g, b) = match kind {
                Half::Mean => (all(&src.r), all(&src.g), all(&src.b)),
                Half::First => (at(&src.r, 0, 0), at(&src.g, 0, 0), at(&src.b, 0, 0)),
                Half::Same => (at(&src.r, 0, 0), pair(&src.g), at(&src.b, 0, 0)),
                Half::Bin => (at(&src.r, 0, 0), pair(&src.g), at(&src.b, 1, 1)),
            };
            out.set(x, y, r, g, b);
        }
    }
    out
}

/// Every 4x4 block of a camera mosaic as one RGB pixel. `centred` weighs
/// the four R and the four B sites of a block by their distance to its
/// middle, 3 to 1 on each axis, so that all three colours have their
/// centre of mass there. Without it every site counts the same and R and
/// B lie a quarter of a pixel of the result apart.
fn quarter(mosaic: &Mosaic, phase: BayerPhase, centred: bool) -> Rgb {
    let (w, h) = (mosaic.plane.width / 4, mosaic.plane.height / 4);
    let mut rgb = Rgb::new(w, h);
    let near = |d: usize| if !centred || d == 1 || d == 2 { 3.0 } else { 1.0 };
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

/// `--sites path…`: does a wider set win on a bin because the bin's R and
/// B do not lie on one spot? A directory of pictures is halved four ways,
/// as it is and 1 px soft; a camera file is binned as in the bin report
/// and brought to a quarter with and without its colours on one spot.
fn print_sites(paths: &[String], alts: &[Alt]) {
    let head = |first: &str| {
        print!("{first:<30} {:>6} {:>8}", READS[RULE_READ], "today");
        for a in alts {
            print!(" {:>11}", a.name);
        }
        println!();
    };
    for dir in paths.iter().filter(|p| Path::new(p).is_dir()) {
        let name = dir.rsplit('/').next().unwrap_or(dir);
        let files = png_files(dir);
        println!(
            "== {name}: {} pictures at half their size (mean dB over today's set, and how many rise)",
            files.len()
        );
        head("");
        for sigma in [0.0, 1.0] {
            for (label, kind) in HALVES {
                let rows: Vec<(f64, Vec<f64>, [f64; R])> = files
                    .par_iter()
                    .map(|file| {
                        let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
                        let sharp = kodak::load_srgb8(file).expect("png");
                        let blur = |p: &Plane| if sigma > 0.0 { gaussian_blur(p, sigma) } else { p.clone() };
                        let full = Rgb { r: blur(&sharp.r), g: blur(&sharp.g), b: blur(&sharp.b) };
                        versus(&half(&full, kind), kodak::quantisation_noise(), &stem, alts)
                    })
                    .collect();
                print!(
                    "{:<30} {:>6.3} {:>8.3}",
                    format!("{label}, {sigma} px before"),
                    median(rows.iter().map(|r| r.2[RULE_READ]).collect()),
                    mean(rows.iter().map(|r| r.0))
                );
                for a in 0..alts.len() {
                    print!(
                        " {:>+7.3} {:>3}",
                        mean(rows.iter().map(|r| r.1[a])),
                        rows.iter().filter(|r| r.1[a] > MOVED).count()
                    );
                }
                println!();
            }
        }
    }
    let files: Vec<&String> = paths.iter().filter(|p| !Path::new(p).is_dir()).collect();
    if files.is_empty() {
        return;
    }
    println!("== camera files: the bin, and the quarter with its colours a quarter pixel apart and on one spot (dB over today's set)");
    head("");
    for file in files {
        let file = Path::new(file);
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
        let (bin, noise) = kodak::binned_raw(file).expect("bin");
        for (label, rgb) in [
            ("bin", bin),
            ("quarter apart", quarter(&full, phase, false)),
            ("quarter on one spot", quarter(&full, phase, true)),
        ] {
            let (fixed, gain, reads) = versus(&rgb, noise, &stem, alts);
            print!("{:<30} {:>6.3} {fixed:>8.3}", format!("{stem} {label}"), reads[RULE_READ]);
            for g in gain {
                print!(" {g:>+11.3}");
            }
            println!();
        }
    }
}

fn main() {
    let alts = alts();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--knobs") {
        print_knobs(&args[i + 1..]);
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--sites") {
        print_sites(&args[i + 1..], &alts);
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--raw") {
        let files: Vec<PathBuf> = args[i + 1..].iter().map(PathBuf::from).collect();
        print_raw(&files, &alts);
        return;
    }
    let mut sets: Vec<(&str, Vec<Row>)> = Vec::new();
    for (name, dir) in
        [("kodak", "testdata/kodak"), ("mcmaster", "testdata/mcmaster"), ("urban100", "testdata/urban100")]
    {
        if !std::path::Path::new(dir).is_dir() {
            eprintln!("{dir}: not there, left out");
            continue;
        }
        let rows: Vec<Row> = png_files(dir).par_iter().flat_map_iter(|f| rows_of(f, &alts)).collect();
        eprintln!("{name}: {} pictures", rows.len() / SIGMAS.len());
        sets.push((name, rows));
    }
    if args.iter().any(|a| a == "--rows") {
        print!("set\tbild\tsigma\ttoday");
        for a in &alts {
            print!("\t{}", a.name);
        }
        for r in READS {
            print!("\t{r}");
        }
        println!();
        for (name, rows) in &sets {
            for r in rows {
                print!("{name}\t{}\t{}\t{:.4}", r.stem, SIGMAS[r.step], r.fixed);
                for g in &r.gain {
                    print!("\t{g:.4}");
                }
                for v in r.reads {
                    print!("\t{v:.6}");
                }
                println!();
            }
        }
        return;
    }
    print_steps(&sets, &alts);
    print_reads(&sets);
    if sets.len() >= 2 {
        print_gates(&sets, &alts);
        print_rule(&sets, &alts);
    }
}
