//! One pass over the coarse knob grid, scored from the mosaic alone.
//!
//! Run on 18 December 2026, this objective lost. Mean luminance fell from
//! 39.387 dB to 35.855 dB, and all 24 pictures fell. The target is the wide
//! shared chroma, so the pass opens nearly the same knobs on every picture.
//! The lines under each picture are a separate reading that did not choose
//! the knobs: coherence of the two C2 copies at 0.10, 0.18 and 0.26 c/px,
//! at horizontal offsets from the carrier and at vertical ones. A horizontal
//! offset is across the carrier for the copy at (0.5, 0) and along it for
//! the copy at (0, 0.5), so neither line is "across" or "along" by itself.
//! kodim03 has fallen to about 0.20 by 0.18 c/px; kodim04 is still near
//! 0.6. The pass did not use that split.
//!
//! The original is not in the choice. It is the judge afterwards, the same
//! luminance PSNR as `mimizan bench kodak` (sRGB 0..255, border 16, RGGB,
//! no blur).
//!
//! The reading, fixed per picture before any knob moves:
//! - C2 target: of the two carrier copies, low-passed at 0.40 c/px, the
//!   amplitude that is in both and of one sign. Where the copies disagree,
//!   the target is 0: that energy is a leak, and a knob that takes it is worse.
//! - C1 has one carrier. Its target is the wide copy where that copy
//!   continues the narrow one (0.095 c/px), and the narrow one where the
//!   wide copy turns against it.
//!
//! A knob value is a candidate when, with every other knob at today's set,
//! it raises −10·log10 of the mean square gap to those two targets by more
//! than 0.0001. Candidates are then applied in grid order and kept only
//! while the gap still shrinks. Same grid and same refusal rule as the
//! Kodak pass of 18 December 2026; the objective is the only change.
//!
//! The second reading (`--read`, the default) uses only where the two copies
//! agree, and it refuses when the curve is neither shape:
//! - still agreeing at 0.18 at horizontal and at vertical offsets: the ring is chroma, so `c2_wide`
//!   goes to 0.34, and `c2_narrow` to 0.13 when 0.10 was already above 0.70.
//! - both axes are at 0.60 or more at 0.10, and at least one has fallen to
//!   0.30 or less at 0.18: the copies split, so C2 stays and the tensor opens
//!   the clean copy (`tensor_power` 2.2, `ring_tensor` 0.4) while C1, the
//!   single carrier, opens to 0.13 and 0.32. A fall on one axis only, the
//!   other never having been high, is a refusal.
//! - both axes at 0.10 are 0.30 or below: they never agreed, so `c2_wide`
//!   goes to 0.18 and `ring_power` to 2.5.
//!
//! Thresholds are the round cuts of those three shapes. They were not fit
//! to the PSNR.
//!
//! The probe (`--probe`) chooses nothing. For every picture it measures, with
//! the original, what the low and the high value of each knob alone do to
//! the luminance, and beside that ten readings of the mosaic ([`measure`]).
//! It prints the rank correlation of every reading with every knob's wish,
//! on Kodak and on McMaster (`testdata/mcmaster`, mcm01 … mcm18), and sets
//! apart the eight pairs that were written down before it ran
//! ([`DECLARED`]). A reading counts when it holds on both collections.
//!
//! Run on 18 December 2026, the fixed set measured 39.387 dB on Kodak and
//! 37.719 dB on McMaster. None of the eight declared pairs held on both.
//! Outside them, and so found by looking at 110 pairs per collection: the
//! colour's share of a copy near its carrier (`ga1`, `gl1`) goes with
//! `ring_power` down, `tensor_band` down and `ring_tensor` up on both
//! (|rho| 0.50 to 0.81), and `sat` with both C1 bands up (0.55 to 0.75).
//! `c2_narrow`, `c2_wide` and `tensor_sigma` follow a reading on Kodak and
//! not on McMaster.
//!
//! The probe then lets one reading open a picture to the set McMaster's
//! majority wrote, or leave it, with the cut taken from one collection and
//! judged on the other. `sat` cut on Kodak (0.244, one picture, kodim03)
//! gives McMaster +0.367 dB of the +0.574 the original gets, 7 of 18
//! opened and none of them falling. Every cut taken on McMaster lowers
//! Kodak, by 0.085 to 0.243 dB.
//!
//!     cargo run --release -p mimizan-core --example mosaic_satz
//!     cargo run --release -p mimizan-core --example mosaic_satz -- --grid
//!     cargo run --release -p mimizan-core --example mosaic_satz -- --probe

use mimizan_core::cfa::BayerPhase;
use mimizan_core::dubois::{separate_dubois, DuboisParams};
use mimizan_core::filter::LowpassSpec;
use mimizan_core::ingest::Mosaic;
use mimizan_core::kodak;
use mimizan_core::plane::Plane;
use mimizan_core::separate::{chroma_estimates, sign_x};
use rayon::prelude::*;
use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use std::path::PathBuf;

const BORDER: usize = 16;
const LIFT: f64 = 0.0001;

struct Case {
    stem: String,
    mosaic: Mosaic,
    truth: Plane,
}

struct Target {
    c1: Plane,
    c2: Plane,
    /// Share of the two wide C2 copies that has one sign.
    c2_shared: f64,
    /// Share of the wide C1 energy that continues the narrow copy.
    c1_continued: f64,
}

struct Knob {
    name: &'static str,
    values: [f64; 3],
    set: fn(&mut DuboisParams, f64),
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

fn build(dir: &str) -> Vec<Case> {
    let phase = BayerPhase::RGGB;
    png_files(dir)
        .iter()
        .map(|f| {
            let stem = f.file_stem().unwrap().to_string_lossy().into_owned();
            let rgb = kodak::load_srgb8(f).expect("png");
            let truth = rgb.luminance();
            let fb = kodak::mosaic_rgb(&rgb, phase, kodak::quantisation_noise(), &stem);
            Case { stem, mosaic: fb.mosaic, truth }
        })
        .collect()
}

fn knobs() -> Vec<Knob> {
    let d = DuboisParams::default();
    vec![
        Knob { name: "c1n", values: [0.06, d.c1_narrow, 0.13], set: |p, v| p.c1_narrow = v },
        Knob { name: "c1w", values: [0.16, d.c1_wide, 0.32], set: |p, v| p.c1_wide = v },
        Knob { name: "c2n", values: [0.06, d.c2_narrow, 0.13], set: |p, v| p.c2_narrow = v },
        Knob { name: "c2w", values: [0.18, d.c2_wide, 0.34], set: |p, v| p.c2_wide = v },
        Knob { name: "ring", values: [0.18, d.ring_wide, 0.34], set: |p, v| p.ring_wide = v },
        Knob { name: "rpow", values: [1.0, d.ring_power, 2.5], set: |p, v| p.ring_power = v },
        Knob { name: "tpow", values: [0.8, d.tensor_power, 2.2], set: |p, v| p.tensor_power = v },
        Knob { name: "tband", values: [0.25, d.tensor_band, 0.45], set: |p, v| p.tensor_band = v },
        Knob { name: "tsig", values: [0.45, d.tensor_sigma, 1.2], set: |p, v| p.tensor_sigma = v },
        Knob { name: "rten", values: [0.0, d.ring_tensor, 0.4], set: |p, v| p.ring_tensor = v },
        Knob { name: "esig", values: [3.0, d.energy_sigma, 7.0], set: |p, v| p.energy_sigma = v },
    ]
}

fn legal(p: &DuboisParams) -> bool {
    p.c1_wide >= p.c1_narrow + 0.02 - 1e-9
        && p.c2_wide >= p.c2_narrow + 0.02 - 1e-9
        && p.ring_wide >= p.c2_narrow + 0.02 - 1e-9
}

fn kernel(cutoff: f64) -> Vec<f64> {
    LowpassSpec { cutoff, transition: 0.25, attenuation_db: 45.0 }.kernel()
}

/// The two planes the knobs are asked to reach. Built from the mosaic only.
fn target(mosaic: &Mosaic) -> Target {
    let phase = mosaic.phase.expect("bayer");
    let m = &mosaic.plane;
    let (c1_wide, c2a, c2b) = chroma_estimates(m, phase, &kernel(0.40));
    let (c1_narrow, _, _) = chroma_estimates(m, phase, &kernel(0.095));
    let (w, h) = (m.width, m.height);
    let n = w * h;
    let mut c1 = Plane::zeros(w, h);
    let mut c2 = Plane::zeros(w, h);
    let mut shared_e = 0.0;
    let mut copy_e = 0.0;
    let mut cont_e = 0.0;
    let mut wide_e = 0.0;
    for i in 0..n {
        let (a, b) = (c2a.data[i], c2b.data[i]);
        c2.data[i] = if a * b > 0.0 { a.signum() * a.abs().min(b.abs()) } else { 0.0 };
        shared_e += c2.data[i] * c2.data[i];
        copy_e += 0.5 * (a * a + b * b);
        let (narrow, wide) = (c1_narrow.data[i], c1_wide.data[i]);
        let continues = narrow * (wide - narrow) > 0.0;
        c1.data[i] = if continues { wide } else { narrow };
        cont_e += if continues { wide * wide } else { 0.0 };
        wide_e += wide * wide;
    }
    Target {
        c1,
        c2,
        c2_shared: if copy_e > 0.0 { shared_e / copy_e } else { 0.0 },
        c1_continued: if wide_e > 0.0 { cont_e / wide_e } else { 0.0 },
    }
}

/// −10·log10 of the mean square gap to the target, inside the border.
/// Higher is closer. The original is not an argument.
fn gap(mosaic: &Mosaic, p: &DuboisParams, t: &Target) -> f64 {
    let phase = mosaic.phase.expect("bayer");
    let sep = separate_dubois(mosaic, phase, p);
    let (w, h) = (sep.c1.width, sep.c1.height);
    let (x0, x1) = (BORDER, w.saturating_sub(BORDER));
    let (y0, y1) = (BORDER, h.saturating_sub(BORDER));
    let mut acc = 0.0;
    for y in y0..y1 {
        let (c1, c2) = (sep.c1.row(y), sep.c2.row(y));
        let (t1, t2) = (t.c1.row(y), t.c2.row(y));
        for x in x0..x1 {
            let d1 = c1[x] - t1[x];
            let d2 = c2[x] - t2[x];
            acc += d1 * d1 + d2 * d2;
        }
    }
    let n = ((x1 - x0) * (y1 - y0)) as f64;
    let mse = acc / n;
    if mse > 0.0 {
        -10.0 * mse.log10()
    } else {
        f64::INFINITY
    }
}

fn psnr(mosaic: &Mosaic, p: &DuboisParams, truth: &Plane) -> f64 {
    let phase = mosaic.phase.expect("bayer");
    let sep = separate_dubois(mosaic, phase, p);
    kodak::quality(&sep.lum, truth, BORDER).psnr_db
}

struct Row {
    stem: String,
    fixed: f64,
    after: f64,
    kept: Vec<(&'static str, f64)>,
    c2_shared: f64,
    c1_continued: f64,
    /// Coherence of the two C2 copies at a few offsets from the carrier,
    /// horizontal ones in `across` and vertical ones in `along`. The names
    /// fit the copy at (0.5, 0) only; for the other copy they are reversed.
    across: [f64; 3],
    along: [f64; 3],
}

/// `|S_ab| / sqrt(S_a S_b)` of the two demodulated C2 copies, Welch over
/// 64² blocks. The first list is for horizontal offsets from the carrier,
/// the second for vertical ones. Frequencies are cycles per pixel from the
/// carrier.
fn coherence(mosaic: &Mosaic, want: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let n = 64usize;
    let m = &mosaic.plane;
    let (w, h) = (m.width, m.height);
    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(n);
    let hann: Vec<f64> =
        (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()).collect();
    let bins = n * n;
    let mut sa = vec![0.0; bins];
    let mut sb = vec![0.0; bins];
    let mut re = vec![0.0; bins];
    let mut im = vec![0.0; bins];
    let mut blocks = 0.0;
    let mut y0 = 0;
    while y0 + n <= h {
        let mut x0 = 0;
        while x0 + n <= w {
            let mut a = vec![Complex::new(0.0, 0.0); bins];
            let mut b = vec![Complex::new(0.0, 0.0); bins];
            let mut mean_a = 0.0;
            let mut mean_b = 0.0;
            for y in 0..n {
                let row = m.row(y0 + y);
                let sy = sign_x(y0 + y);
                for x in 0..n {
                    let v = row[x0 + x];
                    let win = hann[y] * hann[x];
                    mean_a += v * sign_x(x0 + x) * win;
                    mean_b += v * sy * win;
                }
            }
            mean_a /= (n * n) as f64;
            mean_b /= (n * n) as f64;
            for y in 0..n {
                let row = m.row(y0 + y);
                let sy = sign_x(y0 + y);
                for x in 0..n {
                    let v = row[x0 + x];
                    let win = hann[y] * hann[x];
                    a[y * n + x] = Complex::new((v * sign_x(x0 + x) - mean_a) * win, 0.0);
                    b[y * n + x] = Complex::new((v * sy - mean_b) * win, 0.0);
                }
            }
            fft2(fft.as_ref(), &mut a, n);
            fft2(fft.as_ref(), &mut b, n);
            for i in 0..bins {
                sa[i] += a[i].norm_sqr();
                sb[i] += b[i].norm_sqr();
                let p = a[i] * b[i].conj();
                re[i] += p.re;
                im[i] += p.im;
            }
            blocks += 1.0;
            x0 += 32;
        }
        y0 += 32;
    }
    let _ = blocks;
    let freq = |i: usize| -> f64 {
        if i <= n / 2 {
            i as f64 / n as f64
        } else {
            (i as f64 - n as f64) / n as f64
        }
    };
    let gamma = |pred: &dyn Fn(f64, f64) -> bool| -> Vec<f64> {
        want.iter()
            .map(|&f| {
                let (mut num, mut den) = (0.0, 0.0);
                for y in 0..n {
                    for x in 0..n {
                        let (u, v) = (freq(x), freq(y));
                        if !pred(u, v)
                            || (u * u + v * v).sqrt() < f - 0.03
                            || (u * u + v * v).sqrt() > f + 0.03
                        {
                            continue;
                        }
                        let i = y * n + x;
                        let cross = (re[i] * re[i] + im[i] * im[i]).sqrt();
                        let pow = (sa[i] * sb[i]).sqrt();
                        num += cross;
                        den += pow;
                    }
                }
                if den > 0.0 {
                    num / den
                } else {
                    0.0
                }
            })
            .collect()
    };
    // Horizontal offsets: across the carrier of copy a, along that of copy b.
    let across = gamma(&|u, v| v.abs() <= u.abs());
    // Vertical offsets: along the carrier of copy a, across that of copy b.
    let along = gamma(&|u, v| u.abs() < v.abs());
    (across, along)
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

fn pass(case: &Case, knobs: &[Knob]) -> Row {
    let t = target(&case.mosaic);
    let want = [0.10, 0.18, 0.26];
    let (across_v, along_v) = coherence(&case.mosaic, &want);
    let across = [across_v[0], across_v[1], across_v[2]];
    let along = [along_v[0], along_v[1], along_v[2]];
    let base_params = DuboisParams::default();
    let base = gap(&case.mosaic, &base_params, &t);
    let mut candidates: Vec<(&Knob, f64)> = Vec::new();
    for knob in knobs {
        let mut best: Option<(f64, f64)> = None;
        for &v in &knob.values {
            if (v - knob.values[1]).abs() < 1e-12 {
                continue;
            }
            let mut trial = base_params;
            (knob.set)(&mut trial, v);
            if !legal(&trial) {
                continue;
            }
            let s = gap(&case.mosaic, &trial, &t);
            if s > base + LIFT && best.is_none_or(|(b, _)| s > b) {
                best = Some((s, v));
            }
        }
        if let Some((_, v)) = best {
            candidates.push((knob, v));
        }
    }
    let mut params = base_params;
    let mut cur = base;
    let mut kept = Vec::new();
    for (knob, v) in candidates {
        let mut trial = params;
        (knob.set)(&mut trial, v);
        if !legal(&trial) {
            continue;
        }
        let s = gap(&case.mosaic, &trial, &t);
        if s > cur + LIFT {
            params = trial;
            cur = s;
            kept.push((knob.name, v));
        }
    }
    Row {
        stem: case.stem.clone(),
        fixed: psnr(&case.mosaic, &base_params, &case.truth),
        after: psnr(&case.mosaic, &params, &case.truth),
        kept,
        c2_shared: t.c2_shared,
        c1_continued: t.c1_continued,
        across,
        along,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Held,
    Cliff,
    Quiet,
    Refuse,
}

impl Family {
    fn name(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::Cliff => "cliff",
            Self::Quiet => "quiet",
            Self::Refuse => "refuse",
        }
    }
}

/// Three shapes of the coherence curve. The cuts are round numbers on the
/// shapes, not a fit to the luminance.
fn classify(across: [f64; 3], along: [f64; 3]) -> Family {
    if across[1] >= 0.50 && along[1] >= 0.50 {
        return Family::Held;
    }
    // Both axes have to start high. A fall on one axis, while the other
    // was never agreed, is not a split of the two copies.
    let started = across[0] >= 0.60 && along[0] >= 0.60;
    let fell = across[1] <= 0.30 || along[1] <= 0.30;
    if started && fell {
        return Family::Cliff;
    }
    if across[0] <= 0.30 && along[0] <= 0.30 {
        return Family::Quiet;
    }
    Family::Refuse
}

fn apply_family(
    family: Family,
    across: [f64; 3],
    along: [f64; 3],
) -> (DuboisParams, Vec<(&'static str, f64)>) {
    let mut p = DuboisParams::default();
    let mut kept = Vec::new();
    match family {
        Family::Held => {
            p.c2_wide = 0.34;
            kept.push(("c2w", 0.34));
            if across[0] >= 0.70 && along[0] >= 0.70 {
                p.c2_narrow = 0.13;
                kept.push(("c2n", 0.13));
            }
        }
        Family::Cliff => {
            p.tensor_power = 2.2;
            p.ring_tensor = 0.4;
            p.c1_narrow = 0.13;
            p.c1_wide = 0.32;
            kept.extend([("tpow", 2.2), ("rten", 0.4), ("c1n", 0.13), ("c1w", 0.32)]);
        }
        Family::Quiet => {
            p.c2_wide = 0.18;
            p.ring_power = 2.5;
            kept.extend([("c2w", 0.18), ("rpow", 2.5)]);
        }
        Family::Refuse => {}
    }
    debug_assert!(legal(&p), "{across:?} {along:?}");
    (p, kept)
}

struct ReadRow {
    stem: String,
    family: Family,
    fixed: f64,
    after: f64,
    kept: Vec<(&'static str, f64)>,
    /// Luminance of each kept knob alone, minus the fixed set. The original
    /// is the microscope here. It does not choose.
    alone: Vec<f64>,
    across: [f64; 3],
    along: [f64; 3],
}

fn set_knob(p: &mut DuboisParams, name: &str, v: f64) {
    match name {
        "c1n" => p.c1_narrow = v,
        "c1w" => p.c1_wide = v,
        "c2n" => p.c2_narrow = v,
        "c2w" => p.c2_wide = v,
        "rpow" => p.ring_power = v,
        "tpow" => p.tensor_power = v,
        "rten" => p.ring_tensor = v,
        other => panic!("unknown knob {other}"),
    }
}

fn read_one(case: &Case) -> ReadRow {
    let want = [0.10, 0.18, 0.26];
    let (across_v, along_v) = coherence(&case.mosaic, &want);
    let across = [across_v[0], across_v[1], across_v[2]];
    let along = [along_v[0], along_v[1], along_v[2]];
    let family = classify(across, along);
    let (params, kept) = apply_family(family, across, along);
    let base = DuboisParams::default();
    let fixed = psnr(&case.mosaic, &base, &case.truth);
    let alone = kept
        .iter()
        .map(|(name, v)| {
            let mut one = base;
            set_knob(&mut one, name, *v);
            psnr(&case.mosaic, &one, &case.truth) - fixed
        })
        .collect();
    ReadRow {
        stem: case.stem.clone(),
        family,
        fixed,
        after: psnr(&case.mosaic, &params, &case.truth),
        kept,
        alone,
        across,
        along,
    }
}

fn print_read(cases: &[Case]) {
    let mut rows: Vec<ReadRow> = cases.par_iter().map(read_one).collect();
    rows.sort_by(|a, b| a.stem.cmp(&b.stem));
    let (mut fixed, mut after, mut rose, mut fell, mut stayed) = (0.0, 0.0, 0, 0, 0);
    println!("{:<10} {:>8} {:>8} {:>8}  {:<7} kept", "bild", "fest", "danach", "dB", "form");
    for r in &rows {
        let d = r.after - r.fixed;
        fixed += r.fixed;
        after += r.after;
        if d > 0.0005 {
            rose += 1;
        } else if d < -0.0005 {
            fell += 1;
        } else {
            stayed += 1;
        }
        let kept: Vec<String> =
            r.kept.iter().zip(&r.alone).map(|((n, v), a)| format!("{n} {} ({a:+.3})", fmt_val(*v))).collect();
        println!(
            "{:<10} {:8.3} {:8.3} {:+8.3}  {:<7} {}",
            r.stem,
            r.fixed,
            r.after,
            d,
            r.family.name(),
            if kept.is_empty() { "keiner".to_string() } else { kept.join("  ") }
        );
        println!(
            "           horizontal {:.2} {:.2} {:.2}   vertical {:.2} {:.2} {:.2}",
            r.across[0], r.across[1], r.across[2], r.along[0], r.along[1], r.along[2]
        );
    }
    let n = rows.len() as f64;
    println!(
        "{:<10} {:8.3} {:8.3} {:+8.3}   rose {rose}, fiel {fell}, blieb {stayed}",
        "mittel",
        fixed / n,
        after / n,
        (after - fixed) / n
    );
}

fn fmt_val(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

// ------------------------------------------------------------------ probe

const STATS: [&str; 10] = ["ga1", "ga2", "gl1", "gl2", "gl3", "gc", "one", "p1", "p2", "sat"];

/// The pairs written down before the probe ran: the reading, the knob it
/// should move, and the sign the correlation should have.
const DECLARED: [(&str, &str, f64); 8] = [
    ("ga1", "c2n", 1.0),
    ("gl2", "c2w", 1.0),
    ("gl3", "ring", 1.0),
    ("gc", "rpow", -1.0),
    ("gc", "rten", 1.0),
    ("one", "tpow", 1.0),
    ("p1", "c1n", 1.0),
    ("p2", "c1w", 1.0),
];

/// Ten readings of one mosaic, from its block spectra. The mean of each of
/// the four photosite kinds is taken out of a block first, so a flat colour
/// leaves nothing on the carriers.
///
/// `A(δ) = M(δ + (½, 0))` and `B(δ) = M(δ + (0, ½))` are the two C2 copies
/// at the offset `δ` from their carrier. The colour is in both, so the real
/// part of `A·conj(B)`, summed, is read as the colour's power, and what
/// `|A|²` has beyond it as what leaked into copy a. A horizontal offset is
/// across the carrier for copy a and along it for copy b; a vertical one
/// the reverse.
///
/// That reading has a second term. Copy a carries the luminance of the
/// frequency `δ + (½, 0)` and copy b carries C1 of the same frequency, with
/// the sign `ε`, so the sum also holds the luminance's co-spectrum with C1
/// there. Near the carrier the colour is the larger. From 0.13 c/px on the
/// readings `gl2`, `gl3`, `gc` and `p2` come out below zero and above one
/// on some pictures, which a share cannot be.
///
/// - `ga1`, `ga2`: colour's share of the copy across its carrier, at
///   0.06–0.13 and 0.13–0.20 c/px.
/// - `gl1`, `gl2`, `gl3`: the same along the carrier, and at 0.20–0.30.
/// - `gc`: the share at 0.13–0.30 of whichever copy has less there, block
///   by block.
/// - `one`: how one-sided the two copies are at 0.13–0.30, block by block.
/// - `p1`, `p2`: C1 has one copy. If its colour falls off as C2's does, the
///   share of that copy that is colour at 0.06–0.13 and at 0.13–0.30.
/// - `sat`: colour against luminance at 0.02–0.06 c/px.
fn measure(mosaic: &Mosaic) -> [f64; 10] {
    const N: usize = 64;
    const STEP: usize = 32;
    const BANDS: [(f64, f64); 3] = [(0.06, 0.13), (0.13, 0.20), (0.20, 0.30)];
    const STRIP: f64 = 0.05;
    let half = (N / 2) as isize;
    let m = &mosaic.plane;
    let c = mosaic.phase.expect("bayer").carriers();
    let sign = c.a * c.b;
    let (w, h) = (m.width, m.height);
    let fft = FftPlanner::<f64>::new().plan_fft_forward(N);
    let hann: Vec<f64> =
        (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()).collect();
    let band = |f: f64| BANDS.iter().position(|(lo, hi)| f >= *lo && f < *hi);

    // [band][strip]: strip 0 is the horizontal offset, 1 the vertical.
    let mut cross = [[0.0f64; 2]; 3];
    let mut paa = [[0.0f64; 2]; 3];
    let mut pbb = [[0.0f64; 2]; 3];
    let mut clean = [0.0f64; 3];
    let mut apart = [0.0f64; 3];
    // Square rings around the carrier: 0.02–0.06, 0.06–0.13, 0.13–0.30.
    let mut pd = [0.0f64; 3];
    let mut xc = [0.0f64; 3];
    let mut pl = 0.0f64;

    let mut data = vec![Complex::new(0.0, 0.0); N * N];
    let mut y0 = 0;
    while y0 + N <= h {
        let mut x0 = 0;
        while x0 + N <= w {
            let mut mean = [0.0f64; 4];
            for y in 0..N {
                let row = &m.row(y0 + y)[x0..x0 + N];
                for (x, v) in row.iter().enumerate() {
                    mean[((y0 + y) & 1) * 2 + ((x0 + x) & 1)] += v;
                }
            }
            for v in &mut mean {
                *v /= (N * N / 4) as f64;
            }
            for y in 0..N {
                let row = &m.row(y0 + y)[x0..x0 + N];
                for (x, v) in row.iter().enumerate() {
                    let site = ((y0 + y) & 1) * 2 + ((x0 + x) & 1);
                    data[y * N + x] = Complex::new((v - mean[site]) * hann[y] * hann[x], 0.0);
                }
            }
            fft2(fft.as_ref(), &mut data, N);
            let at = |du: isize, dv: isize| {
                data[dv.rem_euclid(N as isize) as usize * N + du.rem_euclid(N as isize) as usize]
            };
            let mut bx = [[0.0f64; 2]; 3];
            let mut ba = [[0.0f64; 2]; 3];
            let mut bb = [[0.0f64; 2]; 3];
            for dv in -half..half {
                for du in -half..half {
                    let (fu, fv) = (du.abs() as f64 / N as f64, dv.abs() as f64 / N as f64);
                    let a = at(du + half, dv);
                    let b = at(du, dv + half);
                    let x = sign * (a * b.conj()).re;
                    let strips = [(fv <= STRIP).then(|| band(fu)), (fu <= STRIP).then(|| band(fv))];
                    for (s, k) in strips.into_iter().enumerate() {
                        if let Some(Some(k)) = k {
                            bx[k][s] += x;
                            ba[k][s] += a.norm_sqr();
                            bb[k][s] += b.norm_sqr();
                        }
                    }
                    let r = fu.max(fv);
                    let ring = if (0.02..0.06).contains(&r) {
                        Some(0)
                    } else if (0.06..0.13).contains(&r) {
                        Some(1)
                    } else if (0.13..0.30).contains(&r) {
                        Some(2)
                    } else {
                        None
                    };
                    if let Some(q) = ring {
                        pd[q] += at(du + half, dv + half).norm_sqr();
                        xc[q] += x;
                        if q == 0 {
                            pl += at(du, dv).norm_sqr();
                        }
                    }
                }
            }
            for k in 0..3 {
                for s in 0..2 {
                    cross[k][s] += bx[k][s];
                    paa[k][s] += ba[k][s];
                    pbb[k][s] += bb[k][s];
                    clean[k] += ba[k][s].min(bb[k][s]);
                    apart[k] += (ba[k][s] - bb[k][s]).abs();
                }
            }
            x0 += STEP;
        }
        y0 += STEP;
    }

    let ratio = |n: f64, d: f64| if d > 0.0 { n / d } else { f64::NAN };
    let shared = |k: usize| cross[k][0] + cross[k][1];
    // Copy a is crossed by a horizontal offset, copy b by a vertical one.
    let across = |k: usize| ratio(shared(k), paa[k][0] + pbb[k][1]);
    let along = |k: usize| ratio(shared(k), pbb[k][0] + paa[k][1]);
    let both = |k: usize| paa[k][0] + paa[k][1] + pbb[k][0] + pbb[k][1];
    let c1_share = |q: usize| ratio(pd[0] * xc[q], xc[0] * pd[q]);
    [
        across(0),
        across(1),
        along(0),
        along(1),
        along(2),
        ratio(shared(1) + shared(2), clean[1] + clean[2]),
        ratio(apart[1] + apart[2], both(1) + both(2)),
        c1_share(1),
        c1_share(2),
        ratio(xc[0] + pd[0], pl),
    ]
}

struct Probe {
    stem: String,
    fixed: f64,
    stats: [f64; 10],
    /// Luminance of the low and of the high value of each knob alone, less
    /// the fixed set. The original measures here; nothing is chosen.
    lo: Vec<f64>,
    hi: Vec<f64>,
    /// Luminance of [`open_set`], less the fixed set.
    open: f64,
}

/// The set the majority of McMaster wrote in the report of 18 December
/// 2026: forced on every picture it raised McMaster by 0.469 dB and lowered
/// Kodak by 0.533 dB.
fn open_set() -> DuboisParams {
    DuboisParams {
        c1_narrow: 0.13,
        c1_wide: 0.32,
        ring_power: 1.0,
        ring_tensor: 0.4,
        ..DuboisParams::default()
    }
}

fn probe_one(case: &Case, knobs: &[Knob]) -> Probe {
    let base = DuboisParams::default();
    let fixed = psnr(&case.mosaic, &base, &case.truth);
    let alone = |knob: &Knob, v: f64| {
        let mut p = base;
        (knob.set)(&mut p, v);
        assert!(legal(&p), "{} {v}", knob.name);
        psnr(&case.mosaic, &p, &case.truth) - fixed
    };
    Probe {
        stem: case.stem.clone(),
        fixed,
        stats: measure(&case.mosaic),
        lo: knobs.iter().map(|k| alone(k, k.values[0])).collect(),
        hi: knobs.iter().map(|k| alone(k, k.values[2])).collect(),
        open: psnr(&case.mosaic, &open_set(), &case.truth) - fixed,
    }
}

/// One reading decides, picture by picture, between today's set and
/// [`open_set`]. `opens_above` says which side of the cut opens.
struct Gate {
    stat: &'static str,
    opens_above: bool,
}

const GATES: [Gate; 4] = [
    Gate { stat: "ga1", opens_above: true },
    Gate { stat: "gl1", opens_above: true },
    Gate { stat: "sat", opens_above: true },
    Gate { stat: "one", opens_above: false },
];

/// Mean luminance gain, pictures opened, and the worst opened picture.
fn gated<'a>(rows: &'a [Probe], s: usize, gate: &Gate, cut: f64) -> (f64, usize, Option<(&'a str, f64)>) {
    let mut sum = 0.0;
    let mut opened = 0;
    let mut worst: Option<(&str, f64)> = None;
    for r in rows {
        if (r.stats[s] >= cut) == gate.opens_above {
            sum += r.open;
            opened += 1;
            if worst.is_none_or(|(_, w)| r.open < w) {
                worst = Some((&r.stem, r.open));
            }
        }
    }
    (sum / rows.len() as f64, opened, worst)
}

/// The cut that earns most on `rows`: midway between two neighbouring
/// readings, or beyond either end. Of equal cuts, the one that opens fewer.
fn best_cut(rows: &[Probe], s: usize, gate: &Gate) -> f64 {
    let mut v: Vec<f64> = rows.iter().map(|r| r.stats[s]).collect();
    v.sort_by(f64::total_cmp);
    let mut cuts = vec![f64::NEG_INFINITY, f64::INFINITY];
    cuts.extend(v.windows(2).map(|p| 0.5 * (p[0] + p[1])));
    let mut best = (f64::NEG_INFINITY, usize::MAX, f64::NAN);
    for cut in cuts {
        let (mean, opened, _) = gated(rows, s, gate, cut);
        if mean > best.0 + 1e-12 || ((mean - best.0).abs() <= 1e-12 && opened < best.1) {
            best = (mean, opened, cut);
        }
    }
    best.2
}

fn print_gates(sets: &[(&str, Vec<Probe>)]) {
    println!(
        "\n== one reading opens a picture or leaves it: today's set, or the set McMaster's majority wrote"
    );
    for (name, rows) in sets {
        let n = rows.len() as f64;
        let all = rows.iter().map(|r| r.open).sum::<f64>() / n;
        let rise = rows.iter().filter(|r| r.open > 0.0).count();
        let with = rows.iter().map(|r| r.open.max(0.0)).sum::<f64>() / n;
        println!(
            "{name}: forced on all {all:+.3} dB, {rise}/{} rise; the original choosing {with:+.3} dB",
            rows.len()
        );
    }
    if sets.len() != 2 {
        return;
    }
    println!(
        "{:<5} {:<9} {:>7} {:>9} {:>7}   {:<9} {:>9} {:>7}  worst opened",
        "read", "cut from", "cut", "there dB", "opened", "judged on", "dB", "opened"
    );
    for gate in &GATES {
        let s = STATS.iter().position(|x| *x == gate.stat).expect("stat");
        for (from, to) in [(0, 1), (1, 0)] {
            let cut = best_cut(&sets[from].1, s, gate);
            let (there, n_there, _) = gated(&sets[from].1, s, gate, cut);
            let (mean, opened, worst) = gated(&sets[to].1, s, gate, cut);
            let worst = worst.map_or("none".to_string(), |(stem, d)| format!("{stem} {d:+.3}"));
            println!(
                "{:<5} {:<9} {:>7.3} {:>+9.3} {:>4}/{:<2}   {:<9} {:>+9.3} {:>4}/{:<2}  {}",
                gate.stat,
                sets[from].0,
                cut,
                there,
                n_there,
                sets[from].1.len(),
                sets[to].0,
                mean,
                opened,
                sets[to].1.len(),
                worst
            );
        }
    }
}

/// Ranks with ties given their mean rank.
fn ranks(v: &[f64]) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|&a, &b| v[a].total_cmp(&v[b]));
    let mut r = vec![0.0; v.len()];
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j + 1 < idx.len() && v[idx[j + 1]] == v[idx[i]] {
            j += 1;
        }
        let mean = (i + j) as f64 / 2.0 + 1.0;
        for &k in &idx[i..=j] {
            r[k] = mean;
        }
        i = j + 1;
    }
    r
}

fn spearman(a: &[f64], b: &[f64]) -> f64 {
    let (ra, rb) = (ranks(a), ranks(b));
    let n = a.len() as f64;
    let (ma, mb) = (ra.iter().sum::<f64>() / n, rb.iter().sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in ra.iter().zip(&rb) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    if saa > 0.0 && sbb > 0.0 {
        sab / (saa * sbb).sqrt()
    } else {
        f64::NAN
    }
}

/// `rho[stat][knob]` of one collection: each reading against what the knob
/// wants, the high value's luminance less the low value's.
fn probe(name: &str, cases: &[Case], knobs: &[Knob]) -> (Vec<Vec<f64>>, Vec<Probe>) {
    let mut rows: Vec<Probe> = cases.par_iter().map(|c| probe_one(c, knobs)).collect();
    rows.sort_by(|a, b| a.stem.cmp(&b.stem));
    let n = rows.len() as f64;
    println!(
        "\n== {name}: {} pictures, fixed {:.3} dB",
        rows.len(),
        rows.iter().map(|r| r.fixed).sum::<f64>() / n
    );

    println!("\nwhat one knob alone holds (the original picks low, high or today's):");
    println!("{:<6} {:>8} {:>6} {:>6}", "knob", "mean dB", "up", "down");
    for (i, k) in knobs.iter().enumerate() {
        let best: f64 = rows.iter().map(|r| r.lo[i].max(r.hi[i]).max(0.0)).sum::<f64>() / n;
        let up = rows.iter().filter(|r| r.hi[i] > LIFT && r.hi[i] >= r.lo[i]).count();
        let down = rows.iter().filter(|r| r.lo[i] > LIFT && r.lo[i] > r.hi[i]).count();
        println!("{:<6} {:>+8.3} {:>6} {:>6}", k.name, best, up, down);
    }

    println!("\nthe readings:");
    print!("{:<9}", "bild");
    for s in STATS {
        print!(" {s:>6}");
    }
    println!(" {:>8}", "open dB");
    for r in &rows {
        print!("{:<9}", r.stem);
        for v in r.stats {
            print!(" {v:>6.2}");
        }
        println!(" {:>+8.3}", r.open);
    }

    let rho: Vec<Vec<f64>> = (0..STATS.len())
        .map(|s| {
            let stat: Vec<f64> = rows.iter().map(|r| r.stats[s]).collect();
            (0..knobs.len())
                .map(|i| {
                    let wish: Vec<f64> = rows.iter().map(|r| r.hi[i] - r.lo[i]).collect();
                    spearman(&stat, &wish)
                })
                .collect()
        })
        .collect();
    println!("\nSpearman, reading against the knob's wish (high less low):");
    print!("{:<6}", "");
    for k in knobs {
        print!(" {:>6}", k.name);
    }
    println!();
    for (s, line) in STATS.iter().zip(&rho) {
        print!("{s:<6}");
        for v in line {
            print!(" {v:>+6.2}");
        }
        println!();
    }
    (rho, rows)
}

fn print_declared(sets: &[(&str, usize, Vec<Vec<f64>>)], knobs: &[Knob]) {
    println!("\n== the pairs written down before the run");
    print!("{:<6} {:<6} {:>5}", "read", "knob", "sign");
    for (name, n, _) in sets {
        print!(" {:>14}", format!("{name} (n={n})"));
    }
    println!();
    for (stat, knob, sign) in DECLARED {
        let s = STATS.iter().position(|x| *x == stat).expect("stat");
        let k = knobs.iter().position(|x| x.name == knob).expect("knob");
        print!("{stat:<6} {knob:<6} {:>5}", if sign > 0.0 { "+" } else { "-" });
        for (_, _, rho) in sets {
            print!(" {:>+14.2}", rho[s][k]);
        }
        println!();
    }
    println!("two-sided 5 %: |rho| above 0.40 at n=24, above 0.47 at n=18");
}

fn main() {
    if std::env::args().any(|a| a == "--probe") {
        let knobs = knobs();
        let mut sets = Vec::new();
        let mut probes = Vec::new();
        for (name, dir) in [("kodak", "testdata/kodak"), ("mcmaster", "testdata/mcmaster")] {
            if !std::path::Path::new(dir).is_dir() {
                eprintln!("{dir}: not there, left out");
                continue;
            }
            let cases = build(dir);
            let (rho, rows) = probe(name, &cases, &knobs);
            sets.push((name, cases.len(), rho));
            probes.push((name, rows));
        }
        print_declared(&sets, &knobs);
        print_gates(&probes);
        return;
    }
    let cases = build("testdata/kodak");
    eprintln!("{} pictures", cases.len());
    let grid = std::env::args().any(|a| a == "--grid");
    if !grid {
        print_read(&cases);
        return;
    }
    let knobs = knobs();
    let mut rows: Vec<Row> = cases.par_iter().map(|c| pass(c, &knobs)).collect();
    rows.sort_by(|a, b| a.stem.cmp(&b.stem));
    let (mut fixed, mut after, mut rose, mut fell, mut stayed) = (0.0, 0.0, 0, 0, 0);
    println!("{:<10} {:>8} {:>8} {:>8}  {:>5} {:>5}  kept", "bild", "fest", "danach", "dB", "c2%", "c1%");
    for r in &rows {
        let d = r.after - r.fixed;
        fixed += r.fixed;
        after += r.after;
        if d > 0.0005 {
            rose += 1;
        } else if d < -0.0005 {
            fell += 1;
        } else {
            stayed += 1;
        }
        let kept: Vec<String> = r.kept.iter().map(|(n, v)| format!("{n} {}", fmt_val(*v))).collect();
        println!(
            "{:<10} {:8.3} {:8.3} {:+8.3}  {:5.1} {:5.1}  {}",
            r.stem,
            r.fixed,
            r.after,
            d,
            100.0 * r.c2_shared,
            100.0 * r.c1_continued,
            if kept.is_empty() { "keiner".to_string() } else { kept.join("  ") }
        );
        println!(
            "           horizontal {:.2} {:.2} {:.2}   vertical {:.2} {:.2} {:.2}   (0.10 0.18 0.26)",
            r.across[0], r.across[1], r.across[2], r.along[0], r.along[1], r.along[2]
        );
    }
    let n = rows.len() as f64;
    println!(
        "{:<10} {:8.3} {:8.3} {:+8.3}   rose {rose}, fiel {fell}, blieb {stayed}",
        "mittel",
        fixed / n,
        after / n,
        (after - fixed) / n
    );
}
