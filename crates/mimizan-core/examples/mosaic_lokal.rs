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
//! Every picture is taken seven ways: blurred with a Gaussian of 0, 0.5,
//! 0.75 and 1 px, and three ways with its sharpness mixed. `mid` keeps an
//! ellipse of a fifth of the area in the middle sharp and has the rest
//! 1 px soft, `rim` is the other way round, and `ramp` goes from sharp at
//! the left edge to 1.5 px soft at the right.
//!
//! The three cuts of a reading, from which a cell gets `ring`, `open` and
//! `soft`, lie on a grid of 0.01 from 0.30 to 1.00. They are the ones
//! that raise the mean of two collections' mean gains most, over all
//! seven ways, and they are judged on the third collection. The original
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
//! The softness of the fields is a Gaussian laid over the camera's own.
//! A cell that takes another set than its neighbour leaves a seam, which
//! this does not judge, and nothing here measures the colour.
//!
//!     cargo run --release -p mimizan-core --example mosaic_lokal
//!     cargo run --release -p mimizan-core --example mosaic_lokal -- --raw testdata/nikon/*.NEF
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

const KINDS: [&str; 7] = ["0", "0.5", "0.75", "1", "mid", "rim", "ramp"];
/// The readings: the whole picture, then blocks around the cell.
const READS: [&str; 4] = ["whole", "64 px", "128 px", "192 px"];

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

/// For every block, in the two strips at 0.06–0.13 c/px: what the two C2
/// copies share, and the copy across its carrier. The mean of each of the
/// four photosite kinds is taken out of a block first.
fn blocks(mosaic: &Mosaic, nx: usize, ny: usize) -> (Vec<f64>, Vec<f64>) {
    const STRIP: f64 = 0.05;
    let half = (N / 2) as isize;
    let m = &mosaic.plane;
    let c = mosaic.phase.expect("bayer").carriers();
    let sign = c.a * c.b;
    let fft = FftPlanner::<f64>::new().plan_fft_forward(N);
    let hann: Vec<f64> =
        (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()).collect();
    let (mut shared, mut across) = (vec![0.0; nx * ny], vec![0.0; nx * ny]);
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
            let (mut s, mut a_sum) = (0.0, 0.0);
            for dv in -half..half {
                for du in -half..half {
                    let (fu, fv) = (du.abs() as f64 / N as f64, dv.abs() as f64 / N as f64);
                    let a = at(du + half, dv);
                    let b = at(du, dv + half);
                    let x = sign * (a * b.conj()).re;
                    // Copy a is crossed by a horizontal offset, copy b by a vertical one.
                    for (off, other, copy) in [(fu, fv, a.norm_sqr()), (fv, fu, b.norm_sqr())] {
                        if other <= STRIP && (0.06..0.13).contains(&off) {
                            s += x;
                            a_sum += copy;
                        }
                    }
                }
            }
            shared[by * nx + bx] = s;
            across[by * nx + bx] = a_sum;
        }
    }
    (shared, across)
}

/// One picture taken one way, cell by cell.
struct Pic {
    stem: String,
    kind: usize,
    /// Pixels inside the border.
    n: f64,
    nx: usize,
    ny: usize,
    /// Squared error of each set in each cell, sRGB 0..255: `[set][cell]`.
    sse: [Vec<f64>; 4],
    shared: Vec<f64>,
    across: Vec<f64>,
}

impl Pic {
    fn new(rgb: &Rgb, noise: NoiseModel, stem: &str, kind: usize) -> Pic {
        let truth = rgb.luminance();
        let phase = BayerPhase::RGGB;
        let mosaic = kodak::mosaic_rgb(rgb, phase, noise, stem).mosaic;
        let (w, h) = (truth.width, truth.height);
        let (nx, ny) = (cells(w), cells(h));
        let n = ((w - 2 * BORDER) * (h - 2 * BORDER)) as f64;
        let sse = sets().map(|p| cell_sse(&separate_dubois(&mosaic, phase, &p).lum, &truth, nx, ny));
        let (shared, across) = blocks(&mosaic, nx, ny);
        Pic { stem: stem.to_string(), kind, n, nx, ny, sse, shared, across }
    }

    fn total(&self, set: usize) -> f64 {
        self.sse[set].iter().sum()
    }

    /// dB over today's set of a squared error summed over the picture.
    fn gain(&self, sse: f64) -> f64 {
        let today = self.total(0);
        db(sse, self.n) - db(today, self.n)
    }

    /// The reading of every cell.
    fn readings(&self, read: usize) -> Vec<f64> {
        let ratio = |s: f64, a: f64| if a > 0.0 { s / a } else { f64::NAN };
        if read == 0 {
            let r = ratio(self.shared.iter().sum(), self.across.iter().sum());
            return vec![r; self.nx * self.ny];
        }
        let reach = (read - 1) as isize;
        let mut out = Vec::with_capacity(self.nx * self.ny);
        for cy in 0..self.ny as isize {
            for cx in 0..self.nx as isize {
                let (mut s, mut a) = (0.0, 0.0);
                for y in (cy - reach).max(0)..=(cy + reach).min(self.ny as isize - 1) {
                    for x in (cx - reach).max(0)..=(cx + reach).min(self.nx as isize - 1) {
                        s += self.shared[y as usize * self.nx + x as usize];
                        a += self.across[y as usize * self.nx + x as usize];
                    }
                }
                out.push(ratio(s, a));
            }
        }
        out
    }

    /// What the best single set of the picture gives, and what the best set
    /// of every cell gives.
    fn best(&self) -> (f64, f64) {
        let whole = (0..4).map(|s| self.total(s)).fold(f64::INFINITY, f64::min);
        let cell: f64 = (0..self.nx * self.ny)
            .map(|c| (0..4).map(|s| self.sse[s][c]).fold(f64::INFINITY, f64::min))
            .sum();
        (self.gain(whole), self.gain(cell))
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

fn cut_value(step: usize) -> f64 {
    if step > CUTS {
        f64::INFINITY
    } else {
        CUT_FROM + CUT_STEP * (step - 1) as f64
    }
}

/// One picture under one reading: for each set, the squared error of all
/// the cells below each step of the grid.
struct Table {
    below: [Vec<f64>; 4],
    today: f64,
    n: f64,
}

impl Table {
    fn new(pic: &Pic, read: usize) -> Table {
        let steps: Vec<usize> = pic.readings(read).into_iter().map(step_of).collect();
        let below = [0, 1, 2, 3].map(|set| {
            let mut at = vec![0.0; CUTS + 1];
            for (c, step) in steps.iter().enumerate() {
                at[*step] += pic.sse[set][c];
            }
            let mut below = vec![0.0; CUTS + 2];
            for k in 0..=CUTS {
                below[k + 1] = below[k] + at[k];
            }
            below
        });
        Table { today: pic.total(0), n: pic.n, below }
    }

    /// dB over today's set when every cell takes the set its step names.
    fn gain(&self, cuts: Cuts) -> f64 {
        let b = &self.below;
        let sse = b[0][cuts[0]]
            + (b[1][cuts[1]] - b[1][cuts[0]])
            + (b[2][cuts[2]] - b[2][cuts[1]])
            + (b[3][CUTS + 1] - b[3][cuts[2]]);
        db(sse, self.n) - db(self.today, self.n)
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

/// The three cuts that raise the mean of the collections' mean gains most.
fn fit(train: &[&[Table]]) -> Cuts {
    let score = |cuts: Cuts| mean(train.iter().map(|tables| mean(tables.iter().map(|t| t.gain(cuts)))));
    (1..=CUTS + 1)
        .into_par_iter()
        .map(|ring| {
            let mut best = ([CUTS + 1; 3], 0.0);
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
        .reduce(|| ([CUTS + 1; 3], 0.0), |x, y| if y.1 > x.1 { y } else { x })
        .0
}

fn cuts_text(cuts: Cuts) -> String {
    format!("ring {:.2}, open {:.2}, soft {:.2}", cut_value(cuts[0]), cut_value(cuts[1]), cut_value(cuts[2]))
}

/// The seven ways a picture is taken.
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
    vec![sharp.clone(), b05, b075, b10, mid, rim, ramp]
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
    pics: Vec<Pic>,
    /// `[reading][picture]`.
    tables: Vec<Vec<Table>>,
}

fn print_folds(all: &[Set]) {
    println!(
        "== cuts chosen on two collections, judged on the third: mean dB over today's set, by the way the picture is taken"
    );
    for (held, set) in all.iter().enumerate() {
        let cuts: Vec<Cuts> = (0..READS.len())
            .map(|read| {
                let train: Vec<&[Table]> = all
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != held)
                    .map(|(_, s)| s.tables[read].as_slice())
                    .collect();
                fit(&train)
            })
            .collect();
        println!("\n{}", set.name);
        for (read, c) in cuts.iter().enumerate() {
            println!("  {:<7} {}", READS[read], cuts_text(*c));
        }
        print!("  {:<6} {:>8}", "", "today");
        for r in READS {
            print!(" {r:>8}");
        }
        println!(" {:>14} {:>12}", "picture's best", "cell's best");
        let line = |label: &str, keep: &dyn Fn(&Pic) -> bool| {
            let rows: Vec<usize> = (0..set.pics.len()).filter(|i| keep(&set.pics[*i])).collect();
            print!(
                "  {label:<6} {:>8.3}",
                mean(rows.iter().map(|i| db(set.pics[*i].total(0), set.pics[*i].n)))
            );
            for (read, c) in cuts.iter().enumerate() {
                print!(" {:>+8.3}", mean(rows.iter().map(|i| set.tables[read][*i].gain(*c))));
            }
            println!(
                " {:>+14.3} {:>+12.3}",
                mean(rows.iter().map(|i| set.pics[*i].best().0)),
                mean(rows.iter().map(|i| set.pics[*i].best().1))
            );
        };
        for (kind, label) in KINDS.iter().enumerate() {
            line(label, &|p| p.kind == kind);
        }
        line("all", &|_| true);
        print!("  {:<6} {:>8}", "fell", "");
        for (read, c) in cuts.iter().enumerate() {
            print!(" {:>8}", set.tables[read].iter().filter(|t| t.gain(*c) < -MOVED).count());
        }
        println!("   of {}", set.pics.len());
        for (read, c) in cuts.iter().enumerate() {
            let (i, g) = set.tables[read]
                .iter()
                .map(|t| t.gain(*c))
                .enumerate()
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .expect("rows");
            println!(
                "  worst by {:<7} {} {} {g:+.3}",
                READS[read], set.pics[i].stem, KINDS[set.pics[i].kind]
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

fn print_raw(files: &[PathBuf], cuts: &[Cuts]) {
    println!(
        "\n== camera files at a quarter, colours on one spot, with the cuts of all the collections (dB over today's set)"
    );
    print!("{:<26} {:>8} {:>6}", "", "today", "reads");
    for r in READS {
        print!(" {r:>8}");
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
            let mut row = vec![db(pic.total(0), pic.n), pic.readings(0)[0]];
            row.extend(cuts.iter().enumerate().map(|(read, c)| Table::new(&pic, read).gain(*c)));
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

fn print_raw_row(label: &str, row: &[f64]) {
    print!("{label:<26} {:>8.3} {:>6.3}", row[0], row[1]);
    for g in &row[2..2 + READS.len()] {
        print!(" {g:>+8.3}");
    }
    print!(" {:>+14.3} {:>+12.3}  ", row[2 + READS.len()], row[3 + READS.len()]);
    for g in &row[4 + READS.len()..] {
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
        let pics: Vec<Pic> = png_files(dir).par_iter().flat_map_iter(|f| pics_of(f)).collect();
        eprintln!("{name}: {} pictures", pics.len() / KINDS.len());
        let tables =
            (0..READS.len()).map(|read| pics.par_iter().map(|p| Table::new(p, read)).collect()).collect();
        all.push(Set { name, pics, tables });
    }
    if args.iter().any(|a| a == "--rows") {
        println!("set\tbild\tkind\ttoday\twhole");
        for set in &all {
            for p in &set.pics {
                let today = db(p.total(0), p.n);
                println!("{}\t{}\t{}\t{today:.4}\t{:.6}", set.name, p.stem, KINDS[p.kind], p.readings(0)[0]);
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
    let cuts: Vec<Cuts> = (0..READS.len())
        .map(|read| fit(&all.iter().map(|s| s.tables[read].as_slice()).collect::<Vec<_>>()))
        .collect();
    println!("\n== cuts chosen on all the collections");
    for (read, c) in cuts.iter().enumerate() {
        println!("  {:<7} {}", READS[read], cuts_text(*c));
    }
    if let Some(i) = args.iter().position(|a| a == "--raw") {
        let files: Vec<PathBuf> = args[i + 1..].iter().map(PathBuf::from).collect();
        print_raw(&files, &cuts);
    }
}
