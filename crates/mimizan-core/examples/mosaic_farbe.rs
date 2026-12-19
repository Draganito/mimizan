//! What the open bands do to the pictures the program writes.
//!
//! `mosaic_lokal` judged the luminance. A separation is also the three
//! plates and the negative behind a contrast filter, each the luminance
//! plus a share of the two chrominances, and a wider band takes from
//! the luminance what it gives to them. This example judges every mix of
//! the two sets of bands a development can name, `Bands::PixelSharp` and
//! `Bands::Open`, through `separate`, the way the program takes: in tiles.
//!
//!     cargo run --release -p mimizan-core --example mosaic_farbe
//!     cargo run --release -p mimizan-core --example mosaic_farbe -- --shift testdata/shift/a7r3_indoor
//!     cargo run --release -p mimizan-core --example mosaic_farbe -- --seams testdata/shift/a7r3_indoor
//!     cargo run --release -p mimizan-core --example mosaic_farbe -- --look testdata/shift/a7r3_indoor 3000,2000,256,256 out
//!     cargo run --release -p mimizan-core --example mosaic_farbe -- --judges
//!
//! The mixes: `luminance`, the native negative; the negative behind each
//! contrast filter the program has, on the native weights; `red`, `green`
//! and `blue`, the balanced channels a plate is made of. Each is judged
//! as the bench judges the luminance: PSNR on sRGB 0..255, a border of 16.
//!
//! Without a flag the pictures of the three collections are judged,
//! sampled as an RGGB mosaic as they are and behind a Gaussian of 0.5 and
//! of 1 px. They have no noise but that of their eight bits.
//!
//! `--shift` judges exposures against their pixel-shift series
//! (`bench/pixel-shift/assemble.py`) in the 32 px cells in which the
//! scene held still, two ways. The first line of an exposure is every
//! photosite against the series. The series holds the exposure: at a
//! photosite the truth has the mosaic's own sample as its red, its blue
//! or one of its two greens. The second line is the row `apart` of
//! `mosaic_lokal`: the green photosites against a truth that holds
//! nothing of the exposure, red and blue of other frames and the green
//! of the other frame. That truth has the noise of one photosite in
//! every channel, which lowers every gain in dB. The change of the
//! squared error is said beside both.
//!
//! A separation gives back the mosaic: `green` at a green photosite,
//! `red` at a red and `blue` at a blue one are the sample itself, with
//! either set. `green` on the second line is therefore 0, and a plate is
//! judged at the photosites of the other colours alone, where the series
//! has it from another frame. The luminance has no such photosite. With
//! the part `a` of its photosite's noise in it and a quarter of that
//! noise in the truth, its squared error against the series is the one
//! against the scene less `a/2` of the noise's variance, and a set that
//! lowers `a` is told less than it gains.
//!
//! `--judges` shows that on a series made up: a collection picture
//! behind a Gaussian is the scene, four mosaics of it with shot and read
//! noise the frames, and both sets are judged against the scene, against
//! the series at every, at the green and at the red and blue photosites,
//! and against the truth apart.
//!
//! `--seams` asks whether the tiles show: the separation of an exposure
//! as the program makes it, tile by tile, against one of the whole
//! mosaic, sample by sample.
//!
//! `--look` writes a window of an exposure for the eye: the three
//! channels of either set and of the truth, 16 bit linear, as
//! `OUT.pixel-sharp.ppm`, `OUT.open.ppm` and `OUT.truth.ppm`.
//!
//! What came of it, `open` over `pixel-sharp` in dB, 18 December 2026.
//!
//! The collections as they are, which have no noise: Kodak loses 0.533
//! in the luminance and 22 of 24 fall, 0.670 in `red`, 0.881 in `green`,
//! 0.019 in `blue`; Urban100 loses 0.692, 89 of 100, and 0.602, 1.058 and
//! 0.490 in the plates; McMaster gains 0.469 and 3 of 18 fall. Behind
//! 0.5 px Kodak is even, −0.010, and Urban100 loses 0.301. Behind 1 px
//! every Kodak and McMaster picture gains, +1.221 and +1.544 in the
//! mean, and 8 of 100 of Urban100 fall, mean +0.795; the plates gain
//! +0.486, +1.979 and +0.957 on Kodak, and `red` falls on 5 of 24.
//!
//! The series made up of Kodak behind 1 px: the luminance gains +0.802
//! against the scene and +0.638 against the series, and its squared
//! error falls by 0.1077 and by 0.0828. At the green photosites it is
//! +0.600 against the scene, +0.505 against the series and +0.410
//! against the truth apart, and the squared error falls by 0.0641,
//! 0.0510 and 0.0642. The plates change against the series as against
//! the scene: 0.0264 and 0.0262 in `red`, 0.1311 and 0.1312 in `green`,
//! 0.5684 and 0.5691 in `blue`. Behind 0 px every judge says the same
//! loss, −0.470 against the scene and −0.491 against the series.
//!
//! The 109 exposures of PixelShift200 (a Sony A7R III at ISO 100), every
//! photosite against the series: the luminance +0.395 in the mean,
//! +0.372 in the median, +0.141 at the least, and none falls, as
//! `mosaic_lokal` has it. `green` +0.486, +0.452, +0.062, none falls.
//! `red` −0.010 in the mean and −0.057 in the median, 80 of the 109
//! fall, by 0.122 at the most; `blue` +0.046 and +0.011, 41 fall, by
//! 0.426 at the most. Behind the filters: yellow 8 +0.374, yellow-green
//! 11 +0.501, orange 16 +0.236, green 58 +0.523, and none falls; blue 47
//! +0.205 and 2 fall; red 25 +0.028 in the mean, −0.016 in the median,
//! 68 fall, by 0.090 at the most. The 97 with half of their cells still
//! say the same within 0.005 dB. At the green photosites against the
//! truth apart the luminance gains +0.177 and 3 fall, `red` loses 0.050
//! and 88 fall, `blue` loses 0.016 and 81 fall. The three exposures that
//! lose there in the luminance, the checkerboard chart, the fabric and
//! the grid of dots, lose most in `blue` at every photosite as well:
//! 0.426, 0.129 and 0.194.
//!
//! The nine exposures of raw.pixls.us, every photosite against the
//! series: the luminance +0.353 and none falls; `green` +0.339, none;
//! `red` +0.078, 3 fall, by 0.079 at the most; `blue` +0.045, 3 fall;
//! red 25 +0.111, 1 falls.
//!
//! The tiles do not show. On six exposures, of the Sony, the three
//! Pentax and two of PixelShift200, the separation in tiles is that of
//! the whole mosaic to the bit with either set, in the luminance and in
//! both chrominances.
//!
//! So `open` trades: on an exposure the luminance and the green gain,
//! what is behind a red filter and the red and blue plates stay or lose
//! a little, and a picture without noise that is sharp to the photosite
//! loses in all of them. What the luminance gains at the red and blue
//! photosites has no truth apart; the series says too little of it, not
//! too much. All 109 are one camera at one sensitivity, and the nine
//! are five scenes.

use mimizan_core::cfa::BayerPhase;
use mimizan_core::dubois::{separate_dubois, Bands};
use mimizan_core::ingest::{Mosaic, NoiseModel};
use mimizan_core::kodak;
use mimizan_core::mix::{ColorFilter, Weights};
use mimizan_core::plane::Plane;
use mimizan_core::separate::{separate, SeparateParams, Separation};
use mimizan_core::synth::{Rgb, Rng};
use mimizan_core::usm::gaussian_blur;
use rayon::prelude::*;
use std::io::Write;
use std::path::{Path, PathBuf};

const BORDER: usize = 16;
/// Side of the cells an exposure's still photosites are counted in.
const CELL: usize = 32;
/// Less than this, in dB, is no change.
const MOVED: f64 = 0.0005;
/// The share of still cells from which an exposure is summed up again.
const HALF: f64 = 0.5;
/// How soft a collection picture is taken: σ of a Gaussian, px.
const SOFT: [f64; 3] = [0.0, 0.5, 1.0];
/// The noise of the series `--judges` makes up: the variance of a balanced
/// channel is `SHOT` times its multiplier times its value, plus what
/// `READ` times the multiplier leaves when squared. A sensor that holds
/// 40 000 electrons at white and reads to two and a half of them.
const SHOT: f64 = 2.5e-5;
const READ: f64 = 6e-5;
/// The multipliers of red, green and blue in that series.
const BALANCE: [f64; 3] = [2.0, 1.0, 1.5];

/// The pictures the program writes of one separation.
fn mixes() -> Vec<(&'static str, Weights)> {
    let behind = |f: ColorFilter| Weights::default().filtered(f);
    let only = |r: f64, g: f64, b: f64| Weights { r, g, b };
    vec![
        ("luminance", Weights::default()),
        ("yellow 8", behind(ColorFilter::Yellow8)),
        ("y-green 11", behind(ColorFilter::YellowGreen11)),
        ("orange 16", behind(ColorFilter::Orange16)),
        ("red 25", behind(ColorFilter::Red25)),
        ("green 58", behind(ColorFilter::Green58)),
        ("blue 47", behind(ColorFilter::Blue47)),
        ("red", only(1.0, 0.0, 0.0)),
        ("green", only(0.0, 1.0, 0.0)),
        ("blue", only(0.0, 0.0, 1.0)),
    ]
}

/// The separation of `mosaic` with `bands`, as a development makes it.
fn separation(mosaic: &Mosaic, bands: Bands) -> Separation {
    let p = SeparateParams { dubois: bands.params(), ..SeparateParams::default() };
    separate(mosaic, &p).expect("a Bayer mosaic")
}

/// Squared error of every mix, sRGB 0..255, and the photosites it is of.
#[derive(Clone)]
struct Judged {
    sse: Vec<f64>,
    n: f64,
}

impl Judged {
    fn db(&self, mix: usize) -> f64 {
        10.0 * (255.0 * 255.0 * self.n / self.sse[mix]).log10()
    }

    fn mse(&self, mix: usize) -> f64 {
        self.sse[mix] / self.n
    }
}

/// Every mix of `sep` against the same mix of `truth`, at the photosites
/// inside the border that `truth` gives a value for.
fn judge(
    sep: &Separation,
    mixes: &[(&str, Weights)],
    truth: &(dyn Fn(usize, usize) -> Option<[f64; 3]> + Sync),
) -> Judged {
    let (w, h) = (sep.lum.width, sep.lum.height);
    let none = || Judged { sse: vec![0.0; mixes.len()], n: 0.0 };
    (BORDER..h - BORDER)
        .into_par_iter()
        .map(|y| {
            let mut sum = none();
            let (l, c1, c2) = (sep.lum.row(y), sep.c1.row(y), sep.c2.row(y));
            for x in BORDER..w - BORDER {
                let Some([r, g, b]) = truth(x, y) else { continue };
                for (sse, (_, m)) in sum.sse.iter_mut().zip(mixes) {
                    // `mix::mix`, one pixel of it.
                    let is = l[x] + (m.g - m.r - m.b) * c1[x] + 2.0 * (m.r - m.b) * c2[x];
                    let want = m.r * r + m.g * g + m.b * b;
                    let d = 255.0 * (kodak::srgb_encode(is) - kodak::srgb_encode(want));
                    *sse += d * d;
                }
                sum.n += 1.0;
            }
            sum
        })
        .reduce(none, |mut a, b| {
            a.sse.iter_mut().zip(&b.sse).for_each(|(a, b)| *a += b);
            a.n += b.n;
            a
        })
}

/// One picture under both sets: the pixel-sharp bands, then the open ones.
struct Pair {
    stem: String,
    sets: [Judged; 2],
    /// The share of its cells that count; 1 for a collection picture.
    share: f64,
}

impl Pair {
    fn gain(&self, mix: usize) -> f64 {
        self.sets[1].db(mix) - self.sets[0].db(mix)
    }

    /// What the open bands add to the squared error of a photosite.
    fn more(&self, mix: usize) -> f64 {
        self.sets[1].mse(mix) - self.sets[0].mse(mix)
    }
}

fn mean(v: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut n) = (0.0, 0usize);
    for x in v {
        sum += x;
        n += 1;
    }
    sum / n.max(1) as f64
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => f64::NAN,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}

/// The pictures `of` together, a row for every mix.
fn print_over(title: &str, mixes: &[(&str, Weights)], of: &[&Pair]) {
    println!("{title}, {} of them (pixel-sharp in dB, open over it):", of.len());
    println!(
        "  {:<11} {:>8} {:>8} {:>8} {:>8} {:>8} {:>5} {:>9} {:>9}",
        "", "sharp", "mean", "median", "lowest", "highest", "fall", "error", "its change"
    );
    for (m, (name, _)) in mixes.iter().enumerate() {
        let gains: Vec<f64> = of.iter().map(|p| p.gain(m)).collect();
        println!(
            "  {name:<11} {:>8.3} {:>+8.3} {:>+8.3} {:>+8.3} {:>+8.3} {:>5} {:>9.4} {:>+9.4}",
            mean(of.iter().map(|p| p.sets[0].db(m))),
            mean(gains.iter().copied()),
            median(gains.clone()),
            gains.iter().copied().fold(f64::INFINITY, f64::min),
            gains.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            gains.iter().filter(|g| **g < -MOVED).count(),
            mean(of.iter().map(|p| p.sets[0].mse(m))),
            mean(of.iter().map(|p| p.more(m))),
        );
    }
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

fn print_collections(mixes: &[(&str, Weights)]) {
    for (name, dir) in
        [("kodak", "testdata/kodak"), ("mcmaster", "testdata/mcmaster"), ("urban100", "testdata/urban100")]
    {
        if !Path::new(dir).is_dir() {
            eprintln!("{dir}: not there, left out");
            continue;
        }
        let files = png_files(dir);
        for sigma in SOFT {
            let pairs: Vec<Pair> = files
                .par_iter()
                .map(|file| {
                    let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
                    let rgb = soft(kodak::load_srgb8(file).expect("png"), sigma);
                    let mosaic =
                        kodak::mosaic_rgb(&rgb, BayerPhase::RGGB, kodak::quantisation_noise(), &stem).mosaic;
                    let truth = |x: usize, y: usize| Some([rgb.r.at(x, y), rgb.g.at(x, y), rgb.b.at(x, y)]);
                    let sets = Bands::NAMED.map(|bands| judge(&separation(&mosaic, bands), mixes, &truth));
                    Pair { stem, sets, share: 1.0 }
                })
                .collect();
            let title = if sigma > 0.0 {
                format!("\n== {name} behind a Gaussian of {sigma} px")
            } else {
                format!("\n== {name} as it is")
            };
            print_over(&title, mixes, &pairs.iter().collect::<Vec<_>>());
        }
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

    /// The exposure as the mosaic a development is given, RGGB.
    fn mosaic(&self, stem: &str) -> Mosaic {
        let mut mosaic =
            kodak::mosaic_rgb(&Rgb::new(0, 0), BayerPhase::RGGB, NoiseModel::default(), stem).mosaic;
        let mut plane = Plane::zeros(self.w, self.h);
        plane.data.par_iter_mut().enumerate().for_each(|(i, v)| *v = word(&self.mosaic, i));
        mosaic.plane = plane;
        mosaic.saturated = vec![0u8; self.w * self.h];
        mosaic
    }

    /// The truth at a photosite, with the exposure's own sample in it.
    fn whole(&self, x: usize, y: usize) -> [f64; 3] {
        let i = y * self.w + x;
        [word(&self.truth, 3 * i), word(&self.truth, 3 * i + 1), word(&self.truth, 3 * i + 2)]
    }

    /// The truth at a green photosite with nothing of the exposure in it:
    /// red and blue are of other frames there, and of the two greens the
    /// one the exposure did not take.
    fn apart(&self, x: usize, y: usize) -> [f64; 3] {
        let [r, g, b] = self.whole(x, y);
        [r, 2.0 * g - word(&self.mosaic, y * self.w + x), b]
    }

    /// Cells along a side of `len` photosites: one per `CELL` inside the
    /// border, the last one reaching to it.
    fn cells(len: usize) -> usize {
        ((len - 2 * BORDER) / CELL).max(1)
    }

    /// Which cells held still, row by row, and how many there are across.
    fn still_cells(&self) -> (Vec<bool>, usize) {
        let (nx, ny) = (Self::cells(self.w), Self::cells(self.h));
        let span = |c: usize, n: usize, len: usize| {
            BORDER + c * CELL..if c + 1 == n { len - BORDER } else { BORDER + (c + 1) * CELL }
        };
        let cells = (0..nx * ny)
            .into_par_iter()
            .map(|c| {
                span(c / nx, ny, self.h)
                    .all(|y| span(c % nx, nx, self.w).all(|x| self.still[y * self.w + x] == 255))
            })
            .collect();
        (cells, nx)
    }
}

fn stem_of(name: &Path) -> String {
    name.file_name().unwrap().to_string_lossy().into_owned()
}

/// Whether `(x, y)` of an RGGB mosaic is a green photosite.
fn green(x: usize, y: usize) -> bool {
    (x + y) % 2 == 1
}

/// The two ways an exposure is judged.
const WAYS: [&str; 2] = ["every photosite against the series", "green photosites against a truth apart"];

fn print_shift(names: &[PathBuf], mixes: &[(&str, Weights)]) {
    println!("\n== exposures against their pixel-shift series (open over pixel-sharp, dB)");
    println!("   first line: {}; second line: {}", WAYS[0], WAYS[1]);
    print!("{:<18} {:>6}", "", "still");
    for (name, _) in mixes {
        print!(" {name:>10}");
    }
    println!();
    let mut pairs: [Vec<Pair>; 2] = Default::default();
    for name in names {
        let exposure = match Exposure::read(name) {
            Ok(e) => e,
            Err(e) => {
                println!("{e}, left out");
                continue;
            }
        };
        let stem = stem_of(name);
        let (cells, nx) = exposure.still_cells();
        let share = cells.iter().filter(|c| **c).count() as f64 / cells.len() as f64;
        if share == 0.0 {
            println!("{stem}: nothing held still, left out");
            continue;
        }
        let cell = |v: usize, n: usize| ((v - BORDER) / CELL).min(n - 1);
        let still = |x: usize, y: usize| cells[cell(y, cells.len() / nx) * nx + cell(x, nx)];
        let whole = |x: usize, y: usize| still(x, y).then(|| exposure.whole(x, y));
        let apart = |x: usize, y: usize| (green(x, y) && still(x, y)).then(|| exposure.apart(x, y));
        let mosaic = exposure.mosaic(&stem);
        let judged = Bands::NAMED.map(|bands| {
            let sep = separation(&mosaic, bands);
            [judge(&sep, mixes, &whole), judge(&sep, mixes, &apart)]
        });
        for (way, pairs) in pairs.iter_mut().enumerate() {
            let pair =
                Pair { stem: stem.clone(), sets: [judged[0][way].clone(), judged[1][way].clone()], share };
            if way == 0 {
                print!("{:<18} {:>5.1}%", pair.stem, 100.0 * share);
            } else {
                print!("{:<25}", "");
            }
            for m in 0..mixes.len() {
                print!(" {:>+10.3}", pair.gain(m));
            }
            println!();
            pairs.push(pair);
        }
    }
    for (way, pairs) in WAYS.iter().zip(&pairs) {
        let all: Vec<&Pair> = pairs.iter().collect();
        let half: Vec<&Pair> = pairs.iter().filter(|p| p.share >= HALF).collect();
        print_over(&format!("\n{way}: the exposures"), mixes, &all);
        if half.len() < all.len() {
            print_over(&format!("\n{way}: the exposures with half of their cells still"), mixes, &half);
        }
    }
}

/// The judges of `--judges`: the name, and the truth at a photosite.
type Judge<'a> = (&'static str, Box<dyn Fn(usize, usize) -> Option<[f64; 3]> + Sync + 'a>);

/// A series made up of a picture that is known: what the four frames read
/// at every photosite, and the exposure that is the first of them.
struct Series {
    scene: Rgb,
    /// Red and blue, and the green the exposure takes: what it reads.
    taken: Rgb,
    /// The green of the frame the exposure is not.
    other: Plane,
}

impl Series {
    fn of(scene: Rgb, seed: u64) -> Series {
        let mut rng = Rng::new(seed);
        let mut read = |p: &Plane, channel: usize| {
            let mut out = p.clone();
            for v in out.data.iter_mut() {
                let k = BALANCE[channel];
                let sigma = (SHOT * k * v.max(0.0) + (READ * k).powi(2)).sqrt();
                *v = (*v + sigma * rng.gaussian()).clamp(0.0, 1.0);
            }
            out
        };
        let taken = Rgb { r: read(&scene.r, 0), g: read(&scene.g, 1), b: read(&scene.b, 2) };
        let other = read(&scene.g, 1);
        Series { scene, taken, other }
    }

    fn judges(&self) -> Vec<Judge<'_>> {
        let scene =
            |x: usize, y: usize| [self.scene.r.at(x, y), self.scene.g.at(x, y), self.scene.b.at(x, y)];
        let series = |x: usize, y: usize| {
            [
                self.taken.r.at(x, y),
                (self.taken.g.at(x, y) + self.other.at(x, y)) / 2.0,
                self.taken.b.at(x, y),
            ]
        };
        let apart = |x: usize, y: usize| [self.taken.r.at(x, y), self.other.at(x, y), self.taken.b.at(x, y)];
        vec![
            ("the scene, every photosite", Box::new(move |x, y| Some(scene(x, y)))),
            ("the scene, green", Box::new(move |x, y| green(x, y).then(|| scene(x, y)))),
            ("the scene, red and blue", Box::new(move |x, y| (!green(x, y)).then(|| scene(x, y)))),
            ("the series, every photosite", Box::new(move |x, y| Some(series(x, y)))),
            ("the series, green", Box::new(move |x, y| green(x, y).then(|| series(x, y)))),
            ("the series, red and blue", Box::new(move |x, y| (!green(x, y)).then(|| series(x, y)))),
            ("apart, green", Box::new(move |x, y| green(x, y).then(|| apart(x, y)))),
        ]
    }
}

/// What each judge of an exposure says where the scene is known.
fn print_judges(mixes: &[(&str, Weights)]) {
    let dir = "testdata/kodak";
    if !Path::new(dir).is_dir() {
        eprintln!("{dir}: not there");
        return;
    }
    let files = png_files(dir);
    for sigma in SOFT {
        // Per picture, per judge: the pair of the two sets.
        let pictures: Vec<Vec<(&str, Pair)>> = files
            .par_iter()
            .enumerate()
            .map(|(i, file)| {
                let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
                let series =
                    Series::of(soft(kodak::load_srgb8(file).expect("png"), sigma), 0x9e37_79b9 + i as u64);
                let mosaic =
                    kodak::mosaic_rgb(&series.taken, BayerPhase::RGGB, NoiseModel::default(), &stem).mosaic;
                let seps = Bands::NAMED.map(|bands| separation(&mosaic, bands));
                let judged: Vec<(&str, Pair)> = series
                    .judges()
                    .iter()
                    .map(|(name, truth)| {
                        let sets = [judge(&seps[0], mixes, truth), judge(&seps[1], mixes, truth)];
                        (*name, Pair { stem: stem.clone(), sets, share: 1.0 })
                    })
                    .collect();
                judged
            })
            .collect();
        println!(
            "\n== a series made up of kodak behind a Gaussian of {sigma} px: what each judge says of open over pixel-sharp"
        );
        for (what, of) in [("dB", 0), ("squared error", 1)] {
            print!("  {what:<30}");
            for (name, _) in mixes {
                print!(" {name:>10}");
            }
            println!();
            for j in 0..pictures[0].len() {
                print!("  {:<30}", pictures[0][j].0);
                for m in 0..mixes.len() {
                    let pairs = pictures.iter().map(|p| &p[j].1);
                    if of == 0 {
                        print!(" {:>+10.3}", mean(pairs.map(|p| p.gain(m))));
                    } else {
                        print!(" {:>+10.4}", mean(pairs.map(|p| p.more(m))));
                    }
                }
                println!();
            }
        }
    }
}

/// The separation in tiles against the separation of the whole mosaic.
fn print_seams(names: &[PathBuf]) {
    println!("\n== the separation in tiles against the separation of the whole mosaic");
    for name in names {
        let exposure = match Exposure::read(name) {
            Ok(e) => e,
            Err(e) => {
                println!("{e}, left out");
                continue;
            }
        };
        let stem = stem_of(name);
        let mosaic = exposure.mosaic(&stem);
        for bands in Bands::NAMED {
            let tiled = separation(&mosaic, bands);
            let whole = separate_dubois(&mosaic, BayerPhase::RGGB, &bands.params());
            let differ = |a: &Plane, b: &Plane| a.data.iter().zip(&b.data).filter(|(a, b)| a != b).count();
            println!(
                "{stem} {}x{}, {}: of {} samples differ {} of the luminance, {} of C1, {} of C2",
                exposure.w,
                exposure.h,
                bands.name(),
                exposure.w * exposure.h,
                differ(&tiled.lum, &whole.lum),
                differ(&tiled.c1, &whole.c1),
                differ(&tiled.c2, &whole.c2),
            );
        }
    }
}

/// A window of the three channels, 16 bit linear, as a binary PPM.
fn write_ppm(path: &Path, w: usize, h: usize, at: &dyn Fn(usize, usize) -> [f64; 3]) -> std::io::Result<()> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(out, "P6\n{w} {h}\n65535\n")?;
    for y in 0..h {
        for x in 0..w {
            for v in at(x, y) {
                out.write_all(&((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_be_bytes())?;
            }
        }
    }
    out.flush()
}

fn look(name: &Path, window: &str, out: &str) -> Result<(), String> {
    let exposure = Exposure::read(name)?;
    let v: Vec<usize> = window.split(',').filter_map(|t| t.trim().parse().ok()).collect();
    let [x0, y0, w, h] = v[..] else { return Err(format!("'{window}' is not x,y,w,h")) };
    if x0 + w > exposure.w || y0 + h > exposure.h {
        return Err(format!("{window} is not inside {}x{}", exposure.w, exposure.h));
    }
    let said = |e: std::io::Error| e.to_string();
    let mosaic = exposure.mosaic(&stem_of(name));
    for bands in Bands::NAMED {
        let sep = separation(&mosaic, bands);
        let at = |x: usize, y: usize| {
            let (l, c1, c2) =
                (sep.lum.at(x0 + x, y0 + y), sep.c1.at(x0 + x, y0 + y), sep.c2.at(x0 + x, y0 + y));
            [l - c1 + 2.0 * c2, l + c1, l - c1 - 2.0 * c2]
        };
        write_ppm(Path::new(&format!("{out}.{}.ppm", bands.name())), w, h, &at).map_err(said)?;
    }
    write_ppm(Path::new(&format!("{out}.truth.ppm")), w, h, &|x, y| exposure.whole(x0 + x, y0 + y))
        .map_err(said)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The names that follow a flag, up to the next flag.
    let after = |flag: &str| -> Option<Vec<PathBuf>> {
        let i = args.iter().position(|a| a == flag)?;
        Some(args[i + 1..].iter().take_while(|a| !a.starts_with("--")).map(PathBuf::from).collect())
    };
    let mixes = mixes();
    if let Some(i) = args.iter().position(|a| a == "--look") {
        match &args[i + 1..] {
            [name, window, out, ..] => {
                if let Err(e) = look(Path::new(name), window, out) {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
            _ => eprintln!("--look NAME x,y,w,h OUT"),
        }
        return;
    }
    let (shift, seams, judges) = (after("--shift"), after("--seams"), args.iter().any(|a| a == "--judges"));
    if shift.is_none() && seams.is_none() && !judges {
        print_collections(&mixes);
    }
    if judges {
        print_judges(&mixes);
    }
    if let Some(names) = seams {
        print_seams(&names);
    }
    if let Some(names) = shift {
        print_shift(&names, &mixes);
    }
}
