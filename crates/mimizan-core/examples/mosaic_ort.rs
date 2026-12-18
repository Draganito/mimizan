//! Where in the picture a knob set belongs, read from the mosaic alone.
//!
//! `mosaic_satz` chose one set per picture and found a reading whose
//! direction holds on Kodak and on McMaster while its cut does not. This
//! example asks the same question of every 32 px cell: the picture is
//! separated with today's set and with another one, and a reading of the
//! mosaic around the cell decides which of the two luminances the cell
//! takes. A cell takes one luminance whole; nothing is blended.
//!
//! The original is not in the choice. It is the judge afterwards, the same
//! luminance PSNR as `mimizan bench kodak` (sRGB 0..255, border 16, RGGB,
//! no blur), and it says what a cell-by-cell choice could reach at most.
//!
//! The readings come from the 64 px Hann block around the cell, with the
//! mean of each of the four photosite kinds taken out. `A(δ)` and `B(δ)`
//! are the two C2 copies at the offset `δ` from their carrier, `D(δ)` the
//! C1 copy and `M(δ)` the baseband:
//! - `rho`: coherence of the two copies over the square ring from 0.095 to
//!   0.25 c/px, the ring the separation itself opens by its own local
//!   coherence over a few pixels.
//! - `ga1`, `gl1`: what the two copies share at 0.06–0.13 c/px, against the
//!   copy across its carrier and against the copy along it.
//! - `sat`: colour against luminance at 0.02–0.06 c/px.
//! - `one`: how one-sided the two copies are at 0.13–0.30 c/px.
//! - `k1`, `k2`: the block's own colour, |C1| and |C2| of its four
//!   photosite means against their luminance.
//! - `s1`, `s2`: if the colour were the luminance's texture times that
//!   ratio, the share of the C1 copy and of the C2 copies it would be over
//!   the ring 0.095–0.25.
//! - `m1`, `m2`: coherence of the C1 copy, and of the sum of the C2 copies,
//!   with the baseband over that ring.
//! - `f1`, `f2`: how the C1 copy, and the C2 copies, fall off from 0.02–0.06
//!   to the ring, against how the baseband falls off over the same offsets.
//! - `sh`: baseband at 0.13–0.25 against 0.02–0.06.
//!
//! Written down before each was run: the other set is taken where a reading
//! is high, except `one` and `sh`, where it is low. The first five were
//! there for the first run; the next six and the last three were added
//! after seeing the run before.
//!
//! A gate is a reading, a side and a cut. It is chosen on two collections,
//! as the one that raises the mean of their two mean gains most, and judged
//! on the third, which had no part in it.
//!
//! Run on 18 December 2026 on Kodak, McMaster and Urban100
//! (`testdata/urban100`, urb001 … urb100), today's set 39.387, 37.719 and
//! 35.335 dB. No gate carried over. The original, choosing cell by cell
//! among today's set and the three others, reaches +0.144 dB on Kodak,
//! +0.642 on McMaster and +0.124 on Urban100. Every reading goes with the
//! cell's gain in the written direction on Kodak and Urban100 (Spearman
//! 0.1 to 0.5) and `rho` against it on McMaster. For `open`, the best gate
//! of the other two collections gives Kodak −0.086, Urban100 −0.074 and
//! McMaster +0.167 of the +0.625 the original reaches there. One cut for
//! all three, chosen with all three, leaves Kodak between −0.055 and
//! +0.024 and Urban100 between −0.207 and +0.018, over the three sets and
//! every reading that found a cut. The cells of McMaster want the wider
//! set nearly everywhere and those of the other two nearly nowhere, at the
//! same readings. `mosaic_weich` takes that up.
//!
//!     cargo run --release -p mimizan-core --example mosaic_ort
//!     cargo run --release -p mimizan-core --example mosaic_ort -- --knobs

use mimizan_core::cfa::BayerPhase;
use mimizan_core::dubois::{separate_dubois, DuboisParams};
use mimizan_core::ingest::Mosaic;
use mimizan_core::kodak;
use mimizan_core::plane::Plane;
use rayon::prelude::*;
use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use std::path::{Path, PathBuf};

const BORDER: usize = 16;
const N: usize = 64;
const STEP: usize = 32;
const R: usize = 14;
const READS: [&str; R] =
    ["rho", "ga1", "gl1", "sat", "one", "k1", "k2", "s1", "s2", "m1", "m2", "f1", "f2", "sh"];
/// The side written down before the run: the other set where the reading
/// is at or above the cut.
const EXPECT_ABOVE: [bool; R] =
    [true, true, true, true, false, true, true, true, true, true, true, true, true, false];
/// A picture rose or fell when it moved by more than this, dB.
const MOVED: f64 = 0.0005;

struct Case {
    stem: String,
    mosaic: Mosaic,
    truth: Plane,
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

fn build(file: &Path) -> Case {
    let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
    let rgb = kodak::load_srgb8(file).expect("png");
    let truth = rgb.luminance();
    let fb = kodak::mosaic_rgb(&rgb, BayerPhase::RGGB, kodak::quantisation_noise(), &stem);
    Case { stem, mosaic: fb.mosaic, truth }
}

struct Alt {
    name: String,
    p: DuboisParams,
}

type Setter = fn(&mut DuboisParams, f64);

/// The sets a cell may take instead of today's. `open` is the set the
/// majority of McMaster wrote on 18 December 2026; `c1` and `ring` are its
/// two halves.
fn alts(knobs: bool) -> Vec<Alt> {
    let d = DuboisParams::default();
    let mut v = vec![
        Alt {
            name: "open".into(),
            p: DuboisParams { c1_narrow: 0.13, c1_wide: 0.32, ring_power: 1.0, ring_tensor: 0.4, ..d },
        },
        Alt { name: "c1".into(), p: DuboisParams { c1_narrow: 0.13, c1_wide: 0.32, ..d } },
        Alt { name: "ring".into(), p: DuboisParams { ring_power: 1.0, ring_tensor: 0.4, ..d } },
    ];
    if knobs {
        let one: [(&str, [f64; 2], Setter); 11] = [
            ("c1n", [0.06, 0.13], |p, v| p.c1_narrow = v),
            ("c1w", [0.16, 0.32], |p, v| p.c1_wide = v),
            ("c2n", [0.06, 0.13], |p, v| p.c2_narrow = v),
            ("c2w", [0.18, 0.34], |p, v| p.c2_wide = v),
            ("rwide", [0.18, 0.34], |p, v| p.ring_wide = v),
            ("rpow", [1.0, 2.5], |p, v| p.ring_power = v),
            ("tpow", [0.8, 2.2], |p, v| p.tensor_power = v),
            ("tband", [0.25, 0.45], |p, v| p.tensor_band = v),
            ("tsig", [0.45, 1.2], |p, v| p.tensor_sigma = v),
            ("rten", [0.0, 0.4], |p, v| p.ring_tensor = v),
            ("esig", [3.0, 7.0], |p, v| p.energy_sigma = v),
        ];
        for (name, values, set) in one {
            for value in values {
                let mut p = d;
                set(&mut p, value);
                v.push(Alt { name: format!("{name} {value}"), p });
            }
        }
    }
    v
}

/// One picture, cell by cell.
struct Pic {
    stem: String,
    /// Pixels inside the border.
    n: f64,
    /// Squared error of today's set in each cell, sRGB 0..255.
    fixed: Vec<f64>,
    /// The same for each other set: `[set][cell]`.
    alt: Vec<Vec<f64>>,
    reads: Vec<[f64; R]>,
}

fn db(sse: f64, n: f64) -> f64 {
    10.0 * (255.0 * 255.0 * n / sse).log10()
}

impl Pic {
    fn fixed_sse(&self) -> f64 {
        self.fixed.iter().sum()
    }

    /// dB over today's set when the cells `open` names take their error
    /// from `other` (one squared error per cell).
    fn gain(&self, other: impl Fn(usize) -> Option<f64>) -> f64 {
        let f = self.fixed_sse();
        let moved: f64 = (0..self.fixed.len()).filter_map(|c| other(c).map(|e| e - self.fixed[c])).sum();
        db(f + moved, self.n) - db(f, self.n)
    }
}

/// Cells across `len` pixels: one per block that fits, the last one
/// reaching to the border.
fn cells(len: usize) -> usize {
    (len - N) / STEP + 1
}

fn cell_sse(lum: &Plane, truth: &Plane, nx: usize, ny: usize) -> Vec<f64> {
    let (w, h) = (lum.width, lum.height);
    let mut sse = vec![0.0; nx * ny];
    for y in BORDER..h - BORDER {
        let cy = ((y - BORDER) / STEP).min(ny - 1);
        let (l, t) = (lum.row(y), truth.row(y));
        for x in BORDER..w - BORDER {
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

/// The five readings of every cell, from the mosaic alone.
fn readings(mosaic: &Mosaic, nx: usize, ny: usize) -> Vec<[f64; R]> {
    const STRIP: f64 = 0.05;
    let half = (N / 2) as isize;
    let m = &mosaic.plane;
    let c = mosaic.phase.expect("bayer").carriers();
    let sign = c.a * c.b;
    let fft = FftPlanner::<f64>::new().plan_fft_forward(N);
    let hann: Vec<f64> =
        (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()).collect();
    let ratio = |n: f64, d: f64| if d > 0.0 { n / d } else { f64::NAN };
    let mut data = vec![Complex::new(0.0, 0.0); N * N];
    let mut out = Vec::with_capacity(nx * ny);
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
            // The block's own colour: sites 0..3 are (sx, sy) = (+,+), (−,+), (+,−), (−,−).
            let l_dc = 0.25 * (mean[0] + mean[1] + mean[2] + mean[3]);
            let c1_dc = c.eps * 0.25 * (mean[0] - mean[1] - mean[2] + mean[3]);
            let c2_dc = 0.125
                * (c.a * (mean[0] - mean[1] + mean[2] - mean[3])
                    + c.b * (mean[0] + mean[1] - mean[2] - mean[3]));
            let (k1, k2) = (ratio(c1_dc, l_dc), ratio(c2_dc, l_dc));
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
            // Ring 0.095–0.25: shared, copy a, copy b.
            let mut ring = [0.0f64; 3];
            // The same ring: baseband, C1 copy, C1 copy with the baseband,
            // sum of the C2 copies, that sum with the baseband.
            let mut base = [0.0f64; 5];
            // Ring 0.02–0.06: shared, C1 copy, luminance.
            let mut low = [0.0f64; 3];
            // Ring 0.02–0.06: mean of the two C2 copies. Ring 0.095–0.32:
            // baseband, C1 copy. Ring 0.13–0.25: baseband.
            let mut low_c2 = 0.0f64;
            let mut wide = [0.0f64; 2];
            let mut mid = 0.0f64;
            // [strip][shared, copy a, copy b] at 0.06–0.13; strip 0 is the
            // horizontal offset, 1 the vertical.
            let mut near = [[0.0f64; 3]; 2];
            // [strip][copy a, copy b] at 0.13–0.30.
            let mut far = [[0.0f64; 2]; 2];
            for dv in -half..half {
                for du in -half..half {
                    let (fu, fv) = (du.abs() as f64 / N as f64, dv.abs() as f64 / N as f64);
                    let a = at(du + half, dv);
                    let b = at(du, dv + half);
                    let x = sign * (a * b.conj()).re;
                    let (pa, pb) = (a.norm_sqr(), b.norm_sqr());
                    let r = fu.max(fv);
                    if (0.095..0.25).contains(&r) {
                        ring[0] += x;
                        ring[1] += pa;
                        ring[2] += pb;
                        let l = at(du, dv);
                        let d = at(du + half, dv + half) * c.eps;
                        let s = a * c.a + b * c.b;
                        base[0] += l.norm_sqr();
                        base[1] += d.norm_sqr();
                        base[2] += (d * l.conj()).re;
                        base[3] += s.norm_sqr();
                        base[4] += (s * l.conj()).re;
                    }
                    if (0.095..0.32).contains(&r) {
                        wide[0] += at(du, dv).norm_sqr();
                        wide[1] += at(du + half, dv + half).norm_sqr();
                    }
                    if (0.13..0.25).contains(&r) {
                        mid += at(du, dv).norm_sqr();
                    }
                    if (0.02..0.06).contains(&r) {
                        low_c2 += 0.5 * (pa + pb);
                        low[0] += x;
                        low[1] += at(du + half, dv + half).norm_sqr();
                        low[2] += at(du, dv).norm_sqr();
                    }
                    for (s, (off, other)) in [(fu, fv), (fv, fu)].into_iter().enumerate() {
                        if other > STRIP {
                            continue;
                        }
                        if (0.06..0.13).contains(&off) {
                            near[s][0] += x;
                            near[s][1] += pa;
                            near[s][2] += pb;
                        } else if (0.13..0.30).contains(&off) {
                            far[s][0] += pa;
                            far[s][1] += pb;
                        }
                    }
                }
            }
            let shared = near[0][0] + near[1][0];
            out.push([
                ratio(ring[0], (ring[1] * ring[2]).sqrt()),
                // Copy a is crossed by a horizontal offset, copy b by a vertical one.
                ratio(shared, near[0][1] + near[1][2]),
                ratio(shared, near[0][2] + near[1][1]),
                ratio(low[0] + low[1], low[2]),
                ratio(
                    (far[0][0] - far[0][1]).abs() + (far[1][0] - far[1][1]).abs(),
                    far[0][0] + far[0][1] + far[1][0] + far[1][1],
                ),
                k1.abs(),
                k2.abs(),
                ratio(k1 * k1 * base[0], base[1]),
                ratio(k2 * k2 * base[0], 0.5 * (ring[1] + ring[2])),
                ratio(base[2].abs(), (base[0] * base[1]).sqrt()),
                ratio(base[4].abs(), (base[0] * base[3]).sqrt()),
                ratio(low[1] * wide[0], low[2] * wide[1]),
                ratio(low_c2 * base[0], low[2] * 0.5 * (ring[1] + ring[2])),
                ratio(mid, low[2]),
            ]);
        }
    }
    out
}

fn pic(file: &Path, alts: &[Alt]) -> Pic {
    let case = build(file);
    let phase = case.mosaic.phase.expect("bayer");
    let (w, h) = (case.truth.width, case.truth.height);
    let (nx, ny) = (cells(w), cells(h));
    let n = ((w - 2 * BORDER) * (h - 2 * BORDER)) as f64;
    let lum = separate_dubois(&case.mosaic, phase, &DuboisParams::default()).lum;
    let fixed = cell_sse(&lum, &case.truth, nx, ny);
    let bench = kodak::quality(&lum, &case.truth, BORDER).psnr_db;
    let here = db(fixed.iter().sum(), n);
    assert!((bench - here).abs() < 1e-6, "{}: cells give {here}, the bench {bench}", case.stem);
    let alt = alts
        .iter()
        .map(|a| cell_sse(&separate_dubois(&case.mosaic, phase, &a.p).lum, &case.truth, nx, ny))
        .collect();
    Pic { stem: case.stem, n, fixed, alt, reads: readings(&case.mosaic, nx, ny) }
}

#[derive(Clone, Copy)]
struct Gate {
    read: usize,
    above: bool,
    cut: f64,
}

impl Gate {
    fn opens(&self, reads: &[f64; R]) -> bool {
        let r = reads[self.read];
        r.is_finite() && ((r >= self.cut) == self.above)
    }

    fn side(&self) -> &'static str {
        if self.above {
            ">="
        } else {
            "< "
        }
    }
}

fn mean(v: impl Iterator<Item = f64>) -> f64 {
    let (mut s, mut n) = (0.0, 0usize);
    for x in v {
        s += x;
        n += 1;
    }
    s / n as f64
}

/// Mean gain of one collection when `gate` hands cells to set `a`.
fn gated(pics: &[Pic], a: usize, gate: &Gate) -> f64 {
    mean(pics.iter().map(|p| p.gain(|c| gate.opens(&p.reads[c]).then_some(p.alt[a][c]))))
}

/// The side and cut of reading `read` that raise the mean of the
/// collections' mean gains most, and that mean. `None` when no cut earns
/// anything. Cuts are 200 quantiles of the reading over all the cells.
fn fit(train: &[&[Pic]], a: usize, read: usize) -> Option<(Gate, f64)> {
    let mut v: Vec<f64> = train
        .iter()
        .flat_map(|pics| pics.iter().flat_map(|p| p.reads.iter().map(|r| r[read])))
        .filter(|r| r.is_finite())
        .collect();
    v.sort_by(f64::total_cmp);
    let mut cuts: Vec<f64> = (0..200).map(|i| v[i * (v.len() - 1) / 199]).collect();
    cuts.dedup();
    let scored: Vec<(Gate, f64)> = cuts
        .par_iter()
        .flat_map_iter(|&cut| {
            [true, false].into_iter().map(move |above| {
                let gate = Gate { read, above, cut };
                (gate, mean(train.iter().map(|pics| gated(pics, a, &gate))))
            })
        })
        .collect();
    scored.into_iter().filter(|(_, g)| *g > 1e-6).max_by(|x, y| x.1.total_cmp(&y.1))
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
        let rank = (i + j) as f64 / 2.0 + 1.0;
        for &k in &idx[i..=j] {
            r[k] = rank;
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

/// What the original could reach with set `a`: on every picture, on the
/// pictures it helps, and on the cells it helps.
fn reach(pics: &[Pic], a: usize) -> (f64, f64, f64) {
    let all = mean(pics.iter().map(|p| p.gain(|c| Some(p.alt[a][c]))));
    let picture = mean(pics.iter().map(|p| p.gain(|c| Some(p.alt[a][c])).max(0.0)));
    let cell = mean(pics.iter().map(|p| p.gain(|c| Some(p.alt[a][c].min(p.fixed[c])))));
    (all, picture, cell)
}

fn print_reach(sets: &[(&str, Vec<Pic>)], alts: &[Alt]) {
    println!("\n== what the original reaches with each set: on all, picture by picture, cell by cell (dB)");
    print!("{:<11}", "set");
    for (name, _) in sets {
        print!("   {:<24}", name);
    }
    println!();
    for (a, alt) in alts.iter().enumerate() {
        print!("{:<11}", alt.name);
        for (_, pics) in sets {
            let (all, picture, cell) = reach(pics, a);
            print!("   {all:>+7.3} {picture:>+7.3} {cell:>+7.3} ");
        }
        println!();
    }
    print!("{:<11}", "any of them");
    for (_, pics) in sets {
        let best = mean(pics.iter().map(|p| {
            p.gain(|c| Some(alts.iter().enumerate().map(|(a, _)| p.alt[a][c]).fold(p.fixed[c], f64::min)))
        }));
        print!("   {:>7} {:>7} {best:>+7.3} ", "", "");
    }
    println!();
}

fn print_rho(sets: &[(&str, Vec<Pic>)], alts: &[Alt]) {
    println!("\n== Spearman over the cells: reading against what the cell gains from the set");
    for (name, pics) in sets {
        println!("{name}: {} cells", pics.iter().map(|p| p.fixed.len()).sum::<usize>());
        print!("{:<11}", "set");
        for r in READS {
            print!(" {r:>6}");
        }
        println!();
        for (a, alt) in alts.iter().enumerate() {
            print!("{:<11}", alt.name);
            for read in 0..R {
                let (mut x, mut y) = (Vec::new(), Vec::new());
                for p in pics {
                    for c in 0..p.fixed.len() {
                        if p.reads[c][read].is_finite() {
                            x.push(p.reads[c][read]);
                            y.push(p.fixed[c] - p.alt[a][c]);
                        }
                    }
                }
                print!(" {:>+6.2}", spearman(&x, &y));
            }
            println!();
        }
    }
}

/// One line of a judged gate: what it earned where it was chosen, and on
/// the collection it never saw.
fn judge(label: &str, train_gain: f64, gate: &Gate, held: (&str, &[Pic]), a: usize) {
    let (name, pics) = held;
    let gains: Vec<f64> =
        pics.iter().map(|p| p.gain(|c| gate.opens(&p.reads[c]).then_some(p.alt[a][c]))).collect();
    let cells: usize = pics.iter().map(|p| p.fixed.len()).sum();
    let opened: usize = pics.iter().map(|p| p.reads.iter().filter(|r| gate.opens(r)).count()).sum();
    let worst = pics.iter().zip(&gains).min_by(|x, y| x.1.total_cmp(y.1)).expect("pictures");
    println!(
        "  {label:<8} {:<4} {} {:>7.3}   chosen {:>+6.3}   on {name:<9} {:>+6.3}   cells {:>3.0} %   rose {:>3} fell {:>3}   worst {} {:+.3}",
        READS[gate.read],
        gate.side(),
        gate.cut,
        train_gain,
        mean(gains.iter().copied()),
        100.0 * opened as f64 / cells as f64,
        gains.iter().filter(|g| **g > MOVED).count(),
        gains.iter().filter(|g| **g < -MOVED).count(),
        worst.0.stem,
        worst.1
    );
}

fn print_gates(sets: &[(&str, Vec<Pic>)], alts: &[Alt], every_reading: bool) {
    println!("\n== a gate chosen on the other collections, judged on the one it never saw (dB)");
    for (a, alt) in alts.iter().enumerate() {
        println!("{}:", alt.name);
        for (held, (name, pics)) in sets.iter().enumerate() {
            let train: Vec<&[Pic]> =
                sets.iter().enumerate().filter(|(i, _)| *i != held).map(|(_, s)| s.1.as_slice()).collect();
            let (all, picture, cell) = reach(pics, a);
            println!(" {name}: on all {all:+.3}, picture by picture {picture:+.3}, cell by cell {cell:+.3}");
            let fits: Vec<Option<(Gate, f64)>> = (0..R).map(|read| fit(&train, a, read)).collect();
            if every_reading {
                for (read, f) in fits.iter().enumerate() {
                    match f {
                        Some((gate, g)) => {
                            let label = if gate.above == EXPECT_ABOVE[read] { "" } else { "turned" };
                            judge(label, *g, gate, (name, pics), a);
                        }
                        None => println!(
                            "  {:<8} {:<4} no cut earns anything where it was chosen",
                            "", READS[read]
                        ),
                    }
                }
            }
            match fits.iter().flatten().max_by(|x, y| x.1.total_cmp(&y.1)) {
                Some((gate, g)) => judge("the best", *g, gate, (name, pics), a),
                None => println!("  the best: none, the set stays shut"),
            }
        }
    }
}

/// One cut for every collection, chosen with all of them. A ceiling for a
/// reading, not a judgement: nothing here was held out.
fn print_ceiling(sets: &[(&str, Vec<Pic>)], alts: &[Alt]) {
    println!("\n== one cut for all collections, chosen with all of them: a ceiling, nothing held out (dB)");
    let train: Vec<&[Pic]> = sets.iter().map(|s| s.1.as_slice()).collect();
    for (a, alt) in alts.iter().enumerate() {
        println!("{}:", alt.name);
        for (read, name) in READS.iter().enumerate() {
            match fit(&train, a, read) {
                Some((gate, g)) => {
                    print!("  {name:<4} {} {:>7.3}   mean {g:>+6.3}  ", gate.side(), gate.cut);
                    for (name, pics) in sets {
                        print!(" {name} {:>+6.3}", gated(pics, a, &gate));
                    }
                    println!();
                }
                None => println!("  {name:<4} no cut earns anything"),
            }
        }
    }
}

fn main() {
    let knobs = std::env::args().any(|a| a == "--knobs");
    let alts = alts(knobs);
    let mut sets: Vec<(&str, Vec<Pic>)> = Vec::new();
    for (name, dir) in
        [("kodak", "testdata/kodak"), ("mcmaster", "testdata/mcmaster"), ("urban100", "testdata/urban100")]
    {
        if !std::path::Path::new(dir).is_dir() {
            eprintln!("{dir}: not there, left out");
            continue;
        }
        let pics: Vec<Pic> = png_files(dir).par_iter().map(|f| pic(f, &alts)).collect();
        println!(
            "{name}: {} pictures, {} cells, today's set {:.3} dB",
            pics.len(),
            pics.iter().map(|p| p.fixed.len()).sum::<usize>(),
            mean(pics.iter().map(|p| db(p.fixed_sse(), p.n)))
        );
        sets.push((name, pics));
    }
    print_reach(&sets, &alts);
    print_rho(&sets, &alts);
    if sets.len() >= 2 {
        print_ceiling(&sets, &alts);
        print_gates(&sets, &alts, !knobs);
    }
}
