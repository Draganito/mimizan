//! Paired, full-resolution spot checks on local photographs. From the workspace:
//! cargo run --release -p mimizan-core --example spot_check -- out/spots testdata/kodak/*.png
//! Pass camera RAWs instead to exercise the real separation. With `--sensor`
//! before the output directory the defects are introduced into a copy of
//! the sensor samples *before* separation: a hot pixel, a soft dust shadow
//! and a fine scratch instead of opaque discs and bands. No recipe is read
//! or written. The rows are fixed before repair, not selected by the scores.
//! Columns: clean, damaged, film repair, digital repair.
//! `--stability` followed by input files instead checks successive digital
//! brush edits at the same nine sites, without writing any images.

use image::{Rgb, RgbImage};
use mimizan_core::{
    plane::Plane,
    separate::{from_channels, Separation},
    spot::{lay, Film, FilmMut, Medium, Spot},
};
use std::{path::Path, time::Instant};

#[cfg(feature = "decode-rawler")]
fn raw(path: &Path, damage: bool) -> Separation {
    use mimizan_core::{
        decode::{RawData, SensorKind},
        ingest::even_crop,
        pipeline::{decode, negative_from_frame, NegativeParams},
    };
    let mut frame = decode(path).unwrap();
    if damage {
        let rect = match frame.kind {
            SensorKind::Bayer(_) => even_crop(frame.crop),
            SensorKind::Mono => frame.crop,
            _ => panic!("--sensor requires a Bayer or monochrome sensor"),
        };
        let RawData::Integer(data) = &mut frame.data else {
            panic!("--sensor requires integer sensor samples")
        };
        assert!(rect.w.min(rect.h) >= 768);
        for k in 0..9 {
            let (x, y, kind) = site(rect.w, rect.h, k);
            let (x, y) = (x + rect.x, y + rect.y);
            for b in y - 40..=y + 40 {
                for a in x - 40..=x + 40 {
                    let (u, v) = (a as f64 - x as f64, b as f64 - y as f64);
                    let i = b * frame.width + a;
                    let black = frame.black_tile[2 * (b % 2) + a % 2];
                    let t = ((u * 22. + v * 13.) / 653.).clamp(-1., 1.);
                    let opacity = match kind {
                        0 if x == a && y == b => {
                            data[i] = frame.white_rgb[1] as u16;
                            continue;
                        }
                        1 => 0.45 * (-(u * u + v * v) / 34.).exp(),
                        2 => 0.92 * (1.7 - (u - t * 22.).hypot(v - t * 13.)).clamp(0., 1.),
                        _ => 0.,
                    };
                    data[i] = (f64::from(data[i]) * (1. - opacity) + black * opacity).round() as u16;
                }
            }
        }
    }
    let p = NegativeParams { keep_separation: true, ..Default::default() };
    let n = negative_from_frame(&frame, &p, 0).unwrap();
    n.separation.unwrap_or_else(|| {
        let empty = Plane::zeros(n.plane.width, n.plane.height);
        Separation {
            lum: n.plane,
            c1: empty.clone(),
            c2: empty,
            mask_max: Plane::zeros(1, 1),
            rounds: 0,
            phase: mimizan_core::cfa::BayerPhase::RGGB,
        }
    })
}

#[cfg(not(feature = "decode-rawler"))]
fn raw(_: &Path, _: bool) -> Separation {
    panic!("RAW checks require decode-rawler")
}

fn site(w: usize, h: usize, k: usize) -> (usize, usize, usize) {
    (w * (k % 3 + 1) / 4, h * (k / 3 + 1) / 4, (k % 3 + k / 3) % 3)
}

fn load(path: &Path) -> Separation {
    if path.extension().is_some_and(|s| s == "png") {
        let img = image::open(path).unwrap().into_rgb8();
        let (w, h) = img.dimensions();
        let plane = |c: usize| {
            let values = img.pixels().map(|p| (f64::from(p.0[c]) / 255.).powf(2.2)).collect();
            Plane::from_vec(w as usize, h as usize, values)
        };
        from_channels([plane(0), plane(1), plane(2)], None)
    } else {
        raw(path, false)
    }
}

fn rgb(s: &Separation, i: usize) -> [f64; 3] {
    let (l, a, b) = (s.lum.data[i], s.c1.data[i], s.c2.data[i]);
    [l - a + 2. * b, l + a, l - a - 2. * b].map(|v| 255. * v.clamp(0., 1.).powf(1. / 2.2))
}

// Keep the entire donor search, without copying a 24 MP RAW for each speck.
fn crop(s: &Separation, x: usize, y: usize) -> Separation {
    let xmin = x.saturating_sub(180);
    let ymin = y.saturating_sub(180);
    let xmax = (x + 181).min(s.lum.width);
    let ymax = (y + 181).min(s.lum.height);
    let part = |p: &Plane| {
        let data = (ymin..ymax).flat_map(|j| p.row(j)[xmin..xmax].iter().copied()).collect();
        Plane::from_vec(xmax - xmin, ymax - ymin, data)
    };
    Separation {
        lum: part(&s.lum),
        c1: part(&s.c1),
        c2: part(&s.c2),
        mask_max: Plane::zeros(1, 1),
        rounds: s.rounds,
        phase: s.phase,
    }
}

#[derive(Default)]
struct Score {
    squared: f64,
    gradient: f64,
    changed_outside: usize,
    ms: f64,
}

// Count pixels, not visible differences in the rendered 8-bit print.
fn changes<'a>(a: &'a Separation, b: &'a Separation) -> impl Iterator<Item = usize> + 'a {
    (0..a.lum.data.len()).filter(move |&i| {
        a.lum.data[i].to_bits() != b.lum.data[i].to_bits()
            || a.c1.data[i].to_bits() != b.c1.data[i].to_bits()
            || a.c2.data[i].to_bits() != b.c2.data[i].to_bits()
    })
}

fn stability(files: impl Iterator<Item = std::ffi::OsString>) {
    let (mut edits, mut outside, mut unstable) = (0, 0, 0);
    for file in files {
        let source = load(Path::new(&file));
        let (w, h) = (source.lum.width, source.lum.height);
        assert!(w.min(h) >= 724);
        for k in 0..9 {
            let (x, y, _) = site(w, h, k);
            let original = crop(&source, x, y);
            let mut live = original.clone();
            let mut patches = Vec::new();
            let mut list = Vec::new();
            // Neighbours, a separate mark in donor range, partial overlap,
            // a crossing and a second pass. Non-integral radii avoid ties.
            for (x, y, r, half) in [
                (0, 0, 3.25, 0),
                (7, 0, 3.25, 0),
                (14, 0, 3.25, 0),
                (0, 18, 2.25, 0),
                (2, 0, 2.25, 0),
                (7, 0, 1.75, 13),
                (0, 0, 3.25, 0),
            ] {
                let point = |dy: i32| [f64::from(x) / 361., f64::from(y + dy) / 361.];
                let points = if half == 0 { vec![point(0)] } else { vec![point(-half), point(half)] };
                list.push(Spot { adaptive: false, ordered: false, d: 2. * r / 361., points });
                let before = live.clone();
                let delta = Medium::Digital.change(&Film::of_separation(&live), &patches, &list, 1);
                lay(&mut FilmMut::of_separation(&mut live), &mut patches, delta);
                let n = changes(&live, &before)
                    .filter(|&i| {
                        let dx = (i % 361) as i32 - 180 - x;
                        let dy = (((i / 361) as i32 - 180 - y).abs() - half).max(0);
                        f64::from(dx * dx + dy * dy) > r * r
                    })
                    .count();
                outside += n;
                unstable += usize::from(n != 0);
                edits += 1;
            }
            let mut replay = original.clone();
            Medium::Digital.heal_separation(&mut replay, &list, 1);
            assert_eq!(changes(&live, &replay).count(), 0, "replay {file:?} site {k}");
            let undo = Medium::Digital.change(&Film::of_separation(&live), &patches, &[], 1);
            lay(&mut FilmMut::of_separation(&mut live), &mut patches, undo);
            assert_eq!(changes(&live, &original).count(), 0, "reset {file:?} site {k}");
        }
    }
    println!("{unstable}/{edits} edits changed {outside} pixels outside the new stroke");
    assert!(edits > 0 && outside == 0);
}

fn main() {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.next_if(|v| v == "--stability").is_some() {
        return stability(args);
    }
    let sensor = args.next_if(|v| v == "--sensor").is_some();
    let dest = args.next().expect("output folder followed by input images");
    assert!(args.peek().is_some(), "provide at least one image");
    std::fs::create_dir_all(&dest).unwrap();
    let mut total = [Score::default(), Score::default()];
    let (mut pixels, mut count, mut better, mut texture) = (0, 0, 0, 0.);
    for file in args {
        let path = Path::new(&file);
        let source = load(path);
        let damaged = sensor.then(|| raw(path, true));
        let (width, height) = (source.lum.width, source.lum.height);
        assert!(width.min(height) >= 192, "images must be at least 192 pixels across");
        let mut sheet = RgbImage::new(4 * 96, 9 * 96);
        for k in 0..9 {
            let (x, y, kind) = site(width, height, k);
            let clean = crop(&source, x, y);
            let mut bad = damaged.as_ref().map_or_else(|| clean.clone(), |s| crop(s, x, y));
            let (x, y) = (x.min(180), y.min(180));
            let (w, h) = (clean.lum.width, clean.lum.height);
            let unit = w.max(h) as f64;
            let (r, dx, dy) = match kind {
                0 => (5, 0, 0),
                1 => (12, 0, 0),
                _ => (4, 22, 13),
            };
            let point = |x: usize, y: usize| {
                [(x as f64 + 0.5 - w as f64 / 2.) / unit, (y as f64 + 0.5 - h as f64 / 2.) / unit]
            };
            let mut points = vec![point(x - dx, y - dy)];
            if dx > 0 {
                points.push(point(x + dx, y + dy));
            }
            // Keep the pixel centres right on the circumference inside even
            // after the round trip through normalised coordinates.
            let spot = Spot { adaptive: false, ordered: true, d: (2. * r as f64 + 0.0001) / unit, points };
            let mut region = Vec::new();
            for b in y - 48..y + 48 {
                for a in x - 48..x + 48 {
                    let (u, v) = (a as f64 - x as f64, b as f64 - y as f64);
                    let t =
                        ((u * dx as f64 + v * dy as f64) / (dx * dx + dy * dy).max(1) as f64).clamp(-1., 1.);
                    let d = (u - t * dx as f64).hypot(v - t * dy as f64);
                    let i = b * w + a;
                    if !sensor && d <= r as f64 - 1. {
                        bad.lum.data[i] = if k % 2 == 0 { 1. } else { 0. };
                        bad.c1.data[i] = 0.;
                        bad.c2.data[i] = 0.;
                    }
                    if d <= r as f64 + 1e-8 {
                        pixels += 1;
                    }
                    region.push((i, d <= r as f64 + 1e-8));
                }
            }
            let mut draw = |s: &Separation, col: usize| {
                for (j, &(i, _)) in region.iter().enumerate() {
                    sheet.put_pixel(
                        (col * 96 + j % 96) as u32,
                        (k * 96 + j / 96) as u32,
                        Rgb(rgb(s, i).map(|v| v.round() as u8)),
                    );
                }
            };
            draw(&clean, 0);
            draw(&bad, 1);
            let mut errors = [0.; 2];
            for (j, medium) in [Medium::Film, Medium::Digital].into_iter().enumerate() {
                let mut healed = bad.clone();
                let now = Instant::now();
                medium.heal_separation(&mut healed, std::slice::from_ref(&spot), 1);
                total[j].ms += now.elapsed().as_secs_f64() * 1000.;
                draw(&healed, j + 2);
                for &(i, inside) in &region {
                    let (orig, got) = (rgb(&clean, i), rgb(&healed, i));
                    if !inside {
                        total[j].changed_outside += usize::from(rgb(&bad, i) != got);
                        continue;
                    }
                    for c in 0..3 {
                        errors[j] += (orig[c] - got[c]).powi(2);
                    }
                    for adj in [i + 1, i + w] {
                        let (a, b) = (rgb(&clean, adj), rgb(&healed, adj));
                        for c in 0..3 {
                            if j == 0 {
                                texture += (a[c] - orig[c]).abs();
                            }
                            total[j].gradient += (b[c] - got[c]).abs();
                        }
                    }
                }
                total[j].squared += errors[j];
            }
            better += usize::from(errors[1] < errors[0]);
            count += 1;
        }
        let name = format!("{}.png", path.file_stem().unwrap().to_string_lossy());
        sheet.save(Path::new(&dest).join(name)).unwrap();
    }
    println!("Digital lower error on {better}/{count} repairs ({pixels} painted pixels)");
    for (i, s) in total.iter().enumerate() {
        println!(
            "{}: RGB RMSE {:.3}/255, gradient {:.1}% of original, outside changed {}, {:.2} ms/repair",
            ["film", "digital"][i],
            (s.squared / (3 * pixels) as f64).sqrt(),
            100. * s.gradient / texture,
            s.changed_outside,
            s.ms / count as f64
        );
    }
}
