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
//!
//! Written down before the run: a wider set is right where `hf` or `sh` is
//! low, and where `f1`, `ga1` or `sat` is high.
//!
//! A gate is a reading, a side and a cut, for one set against today's. It
//! is chosen on all the steps of two collections and judged on all the
//! steps of the third. The five steps of one picture are not five
//! pictures.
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
//! 0.693 and 0.704, for `ring` 0.437, 0.555 and 0.499. The rule
//! ([`RING_FROM`], [`OPEN_FROM`]) takes `ring` from 0.50 and `open` from
//! 0.70. With each fold's own cuts it gives, over the five steps, Kodak
//! +0.703 dB of the +0.728 the original would choose among the three sets,
//! McMaster +1.197 of +1.212 and Urban100 +0.447 of +0.525. On the step
//! without blur: Kodak −0.015, McMaster +0.531, Urban100 −0.004. Rows that
//! fall: 16 of 120, 0 of 90, 48 of 500; the worst is urb059 at 0.5 px,
//! −0.537. `hf` and `sh` carried nothing over, `f1` less than `ga1`.
//!
//! At 1 px Urban100 gains +1.234 from `c2` and +1.360 from `wide`, where
//! `open` gives +0.795 and McMaster loses 0.443 with `c2`. The rule does not
//! choose among those.
//!
//! `--raw` reads camera files. A file has no original at its own size, so
//! the rule is judged on its bin (every 2×2 cell one RGB pixel, mosaicked
//! again, as in the bin report) and on the bin drawn up to twice its size.
//! On eight Nikon files of raw.pixls.us, one each of Z 5, Z 6, Z 6 II,
//! Z 7, Z 7 II, Z 8, Z 9 and Z f: the bins read 0.361 to 0.865; the rule
//! opens three (+0.275, +0.178, +0.347) and leaves five, where `open`
//! would have given −0.126, +0.045, +0.137, +0.207 and +0.246. No bin
//! falls. At twice the size all eight read 0.98 and gain +0.373 to +0.864.
//! As exposed the eight read 0.435 to 0.904: five would get `open`, two
//! `ring`, one today's set. What that does to the exposed mosaic is not
//! measured; nothing here measures the colour either.
//!
//!     cargo run --release -p mimizan-core --example mosaic_weich
//!     cargo run --release -p mimizan-core --example mosaic_weich -- --rows
//!     cargo run --release -p mimizan-core --example mosaic_weich -- --raw testdata/nikon/*.NEF

use mimizan_core::cfa::BayerPhase;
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
const R: usize = 5;
const READS: [&str; R] = ["hf", "sh", "f1", "ga1", "sat"];
/// The side written down before the run: the wider set where the reading
/// is at or above the cut.
const EXPECT_ABOVE: [bool; R] = [false, false, true, true, true];
/// A picture rose or fell when it moved by more than this, dB.
const MOVED: f64 = 0.0005;
/// The reading the rule uses, and its two round cuts: `ring` from the
/// first, `open` from the second. The cuts the three folds chose on
/// 18 December 2026 were 0.437, 0.555 and 0.499 for `ring` and 0.695,
/// 0.693 and 0.704 for `open`.
const RULE_READ: usize = 3;
const RING_FROM: f64 = 0.50;
const OPEN_FROM: f64 = 0.70;

struct Alt {
    name: &'static str,
    p: DuboisParams,
}

/// The wider sets. `open` is the set the majority of McMaster wrote, `c1`
/// and `ring` its halves, `pair` the two knobs all four Z f files opened,
/// `c2` both C2 bands, `wide` all of them at once.
fn alts() -> Vec<Alt> {
    let d = DuboisParams::default();
    vec![
        Alt {
            name: "open",
            p: DuboisParams { c1_narrow: 0.13, c1_wide: 0.32, ring_power: 1.0, ring_tensor: 0.4, ..d },
        },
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
    // At 0.06–0.13 in the two strips: shared, and the copy across its carrier.
    let mut near = [0.0f64; 2];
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
                        if (0.06..0.13).contains(&off) {
                            near[0] += x;
                            near[1] += across;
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
        ratio(near[0], near[1]),
        ratio(low_shared + c1[0], base[0]),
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

/// What the rule earns on one row: `open` from the upper cut, `ring` from
/// the lower, today's set below.
fn rule(row: &Row, alts: &[Alt], ring_from: f64, open_from: f64) -> (&'static str, f64) {
    let r = row.reads[RULE_READ];
    if r.is_finite() && r >= open_from {
        ("open", row.gain[alt_named(alts, "open")])
    } else if r.is_finite() && r >= ring_from {
        ("ring", row.gain[alt_named(alts, "ring")])
    } else {
        ("today", 0.0)
    }
}

fn print_rule_line(label: &str, rows: &[Row], alts: &[Alt], ring_from: f64, open_from: f64) {
    let gains: Vec<f64> = rows.iter().map(|r| rule(r, alts, ring_from, open_from).1).collect();
    let (ring, open) = (alt_named(alts, "ring"), alt_named(alts, "open"));
    let worst = rows.iter().zip(&gains).min_by(|x, y| x.1.total_cmp(y.1)).expect("rows");
    print!(
        " {label:<9} ring from {ring_from:.3}, open from {open_from:.3}:  {:>+6.3}  of {:>+6.3}   rose {:>3} fell {:>3} of {:<3}  by step",
        mean(gains.iter().copied()),
        mean(rows.iter().map(|r| r.gain[ring].max(r.gain[open]).max(0.0))),
        gains.iter().filter(|g| **g > MOVED).count(),
        gains.iter().filter(|g| **g < -MOVED).count(),
        rows.len()
    );
    for step in 0..SIGMAS.len() {
        print!(" {:>+6.3}", mean(rows.iter().zip(&gains).filter(|(r, _)| r.step == step).map(|(_, g)| *g)));
    }
    println!("   worst {} at {} {:+.3}", worst.0.stem, SIGMAS[worst.0.step], worst.1);
}

/// The rule: one reading, two cuts, three sets. First with the cuts each
/// fold chose without the collection it is judged on, then with the round
/// cuts for all.
fn print_rule(sets: &[(&str, Vec<Row>)], alts: &[Alt]) {
    println!(
        "\n== the rule: {} decides between today's set, ring and open (dB, and of what the original would choose among the three)",
        READS[RULE_READ]
    );
    println!("cuts chosen without the collection they are judged on:");
    for (held, (name, rows)) in sets.iter().enumerate() {
        let train: Vec<&[Row]> =
            sets.iter().enumerate().filter(|(i, _)| *i != held).map(|(_, s)| s.1.as_slice()).collect();
        let cut = |set: &str| {
            fit(&train, alt_named(alts, set), RULE_READ)
                .filter(|(g, _)| g.above)
                .map_or(f64::INFINITY, |(g, _)| g.cut)
        };
        print_rule_line(name, rows, alts, cut("ring"), cut("open"));
    }
    println!("the round cuts, the same for all:");
    for (name, rows) in sets {
        print_rule_line(name, rows, alts, RING_FROM, OPEN_FROM);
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
        let says = |r: f64| {
            if r.is_finite() && r >= OPEN_FROM {
                "open"
            } else if r.is_finite() && r >= RING_FROM {
                "ring"
            } else {
                "today"
            }
        };
        println!("{:<28} {r:>6.3} {:<6} {:>8}", format!("{stem} as exposed"), says(r), "no original");
        drop(full);
        let (bin, noise) = kodak::binned_raw(file).expect("bin");
        let twice = |p: &Plane| resize(p, p.width * 2, p.height * 2);
        let soft = Rgb { r: twice(&bin.r), g: twice(&bin.g), b: twice(&bin.b) };
        for (label, rgb) in [("bin", &bin), ("bin at twice", &soft)] {
            let (fixed, gain, reads) = versus(rgb, noise, &stem, alts);
            let row = Row { stem: stem.clone(), step: 0, fixed, gain, reads };
            let (set, earned) = rule(&row, alts, RING_FROM, OPEN_FROM);
            print!("{:<28} {:>6.3} {set:<6} {fixed:>8.3}", format!("{stem} {label}"), row.reads[RULE_READ]);
            for g in &row.gain {
                print!(" {g:>+7.3}");
            }
            println!(" {earned:>+9.3}");
        }
    }
}

fn main() {
    let alts = alts();
    let args: Vec<String> = std::env::args().skip(1).collect();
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
