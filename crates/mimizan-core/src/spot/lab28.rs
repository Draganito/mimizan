//! 28C: estimate a defect on the original, before the mix. The model
//! boundary is a 16-bit sRGB patch (in 0..255 code values); the actual
//! negative stays in linear opponent coordinates. Only write differences.

use super::{
    digital, heal_step, speck, Film, Frame, Medium, Painted, Patch, Plane, Rect, Region, Spot, Spotted, Work,
};
use std::array::from_fn;

mod contour;
mod dual;
mod filters;
mod finish;
mod net;
mod priors;
mod protect;
#[cfg(test)]
mod tests;
use filters::*;

type Rgb = [f64; 3];
type Fields = [Vec<[f64; 4]>; 2];
const TILE: usize = 257;
const HALF: usize = TILE / 2;
const SIDE: usize = 63;
const MID: i32 = (SIDE / 2) as i32;

fn linear(v: f64) -> f64 {
    let v = v / 255.;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(v: f64) -> f64 {
    255. * if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1. / 2.4) - 0.055 }
}

fn quantize(p: Rgb) -> Rgb {
    p.map(|v| (v.clamp(0., 255.) * 257.).round_ties_even() / 257.)
}

fn opponent([r, g, b]: Rgb) -> Rgb {
    let l = (r + 2. * g + b) * 0.25;
    [l, g - l, (r - b) * 0.25]
}

fn rgb(planes: &[Vec<f64>], i: usize) -> Rgb {
    let l = planes[0][i];
    if planes.len() == 1 {
        return [l; 3];
    }
    let (a, b) = (planes[1][i], planes[2][i]);
    [l - a + 2. * b, l + a, l - a - 2. * b]
}

fn crop(src: &[Rgb], side: usize) -> Vec<Rgb> {
    let w = src.len().isqrt();
    let margin = (w - side) / 2;
    src.chunks_exact(w)
        .skip(margin)
        .take(side)
        .flat_map(|row| row[margin..margin + side].iter().copied())
        .collect()
}

/// Two conventional reconstructions on the same fixed support as in
/// training. These are estimates, never patches laid on the photograph.
fn candidates(tile: &[Rgb], medium: Medium, mono: bool, r: usize) -> (Vec<Rgb>, Vec<Rgb>) {
    let frame = Frame::of(TILE, TILE, 1).unwrap();
    let radius = r as f64;
    let center = HALF as f64 + 0.5;
    let mask = Painted::of(&[(center, center)], radius, TILE, TILE).unwrap();
    let mut planes = vec![Plane::zeros(TILE, TILE); if mono { 1 } else { 3 }];
    for (i, pixel) in tile.iter().enumerate() {
        for (plane, v) in planes.iter_mut().zip(opponent(pixel.map(linear))) {
            plane.data[i] = v;
        }
    }
    let film = Film { planes: planes.iter().collect() };
    let estimate = |original: bool| {
        let silver = r > 12 && (medium == Medium::Film || original && medium == Medium::ColourFilm);
        let region = if silver {
            let (_, window) = super::window(center, center, radius, TILE, TILE);
            Region::of(&[window.unwrap()]).unwrap()
        } else {
            mask.region()
        };
        let mut work = Work::new(&film, vec![], vec![], region);
        if silver {
            heal_step(&mut work, center, center, radius, &mut mask.clone(), &[], &[], &[], &mut Vec::new());
        } else if medium != Medium::Digital && r <= 12 {
            speck::Click {
                frame: &frame,
                painted: &mask,
                point: (HALF as i32, HALF as i32),
                diameter: (2. * radius).min(23.5),
            }
            .heal(&mut work, &[], &[], (!original).then_some(medium));
        } else {
            let detail = if original { digital::Detail::Gradient } else { digital::Detail::Texture };
            digital::reconstruct(&mut work, &mask, digital::padding(radius), medium, detail);
        }
        let area = Rect { x0: 80, y0: 80, x1: 177, y1: 177 };
        let out: Vec<_> = (0..work.planes()).map(|p| work.read(p, &area)).collect();
        (0..97 * 97).map(|i| quantize(rgb(&out, i).map(srgb))).collect::<Vec<_>>()
    };
    if medium == Medium::Film && r > 12 {
        let shared = estimate(true);
        (shared.clone(), shared)
    } else {
        rayon::join(|| estimate(true), || estimate(false))
    }
}

struct Estimate {
    raw: Vec<Rgb>,
    repair: Vec<Rgb>,
    fields: Fields,
}

fn estimate(tile: &[Rgb], medium: Medium, mono: bool, r: usize) -> Estimate {
    let raw = crop(tile, 97);
    let (fields, (release, prior)) = rayon::join(
        || net::contours(&raw),
        || {
            let (release, base) = candidates(tile, medium, mono, r);
            let repaired = dual::dual(&raw, &base, r)
                .unwrap_or_else(|| protect::protect(&raw, &base, &net::predict(&raw, r), r, mono));
            let [a, b] = priors::proposals(&raw, &repaired, r);
            (release, net::mix([&raw, &base, &repaired, &a, &b], r))
        },
    );
    let raw = crop(&raw, SIDE);
    let repair = contour::render(&raw, &crop(&release, SIDE), &crop(&prior, SIDE), &fields, r);
    Estimate { raw, repair, fields }
}

fn align(raw: &[Rgb], shifted: &[Rgb], r: usize, dx: i32, dy: i32) -> Vec<Rgb> {
    let mut aligned = raw.to_vec();
    for (i, p) in aligned.iter_mut().enumerate() {
        let (x, y) = ((i % SIDE) as i32, (i / SIDE) as i32);
        let d = f64::from(x - MID).hypot(f64::from(y - MID));
        if d < r as f64 {
            let q = shifted[(y - dy) as usize * SIDE + (x - dx) as usize];
            let w = (r as f64 - d).min(1.);
            *p = quantize(from_fn(|c| p[c] + (q[c] - p[c]) * w));
        }
    }
    aligned
}

pub(super) struct Click {
    x: i32,
    y: i32,
    r: usize,
}

impl Click {
    pub(super) fn new(spot: &Spot, frame: &Frame, radius: f64) -> Option<Self> {
        if !spot.adaptive || !(7. - 1e-10..=21. + 1e-10).contains(&radius) {
            return None;
        }
        let (x, y) = frame.click(spot)?;
        Some(Self { x, y, r: radius.round() as usize })
    }

    pub(super) fn heal(&self, work: &mut Work, on: &[Patch], previous: &[&Patch], medium: Medium) -> Spotted {
        let &Self { x, y, r } = self;
        // Reflect at the actual image edges, including the halo for
        // a possible second estimate at the measured defect centre.
        let area = Rect { x0: x as usize, y0: y as usize, x1: x as usize + 1, y1: y as usize + 1 }.grown(
            HALF + 4,
            work.w,
            work.h,
        );
        let under: Vec<_> = on.iter().filter(|p| p.region.bound.meets(&area)).collect();
        let planes: Vec<_> =
            (0..work.planes()).map(|p| Work::original(work.film, &under, p, &area)).collect();
        if planes.iter().all(|p| p.iter().all(|&v| v == p[0])) {
            return Spotted::default();
        }
        let mono = planes.len() == 1;
        // Preserve headroom and negative sensor values via a common
        // reversible scale; never clip the actual scan to display white.
        let mut low: f64 = 0.;
        let mut high: f64 = 1.;
        for i in 0..planes[0].len() {
            for v in rgb(&planes, i) {
                if !v.is_finite() {
                    return Spotted::default();
                }
                low = low.min(v);
                high = high.max(v);
            }
        }
        let span = high - low;
        if !span.is_finite() {
            return Spotted::default();
        }
        let reflect = |i: i32, n: usize| {
            if n == 1 {
                return 0;
            }
            let period = 2 * (n as i32 - 1);
            let j = i.rem_euclid(period);
            j.min(period - j) as usize
        };
        let at = |dx: i32, dy: i32| {
            let mut tile = Vec::with_capacity(TILE * TILE);
            for b in -128..=128 {
                let row = (reflect(y + dy + b, work.h) - area.y0) * area.w();
                for a in -128..=128 {
                    let i = row + reflect(x + dx + a, work.w) - area.x0;
                    tile.push(quantize(rgb(&planes, i).map(|v| srgb((v - low) / span))));
                }
            }
            estimate(&tile, medium, mono, r)
        };
        let Estimate { raw, repair, fields } = at(0, 0);
        let (dx, dy) = contour::anchor(&raw, &fields, r);
        let aligned;
        let anchored = if (dx, dy) == (0, 0) {
            &repair
        } else {
            aligned = align(&raw, &at(dx, dy).repair, r, dx, dy);
            &aligned
        };
        let result = finish::finish(&raw, &repair, anchored, &fields, r);
        let mut count = 0;
        // Intersect the integer model support with the precise, possibly
        // fractional brush mask. A neighbour keeps its own changed pixels.
        work.region.each(&work.region.bound, |j, left, right, start| {
            for i in left..right {
                let (a, b) = (i as i32 - x, j as i32 - y);
                if a * a + b * b >= (r * r) as i32 {
                    continue;
                }
                let k = (b + MID) as usize * SIDE + (a + MID) as usize;
                if result[k] == raw[k] || previous.iter().any(|p| speck::changed(p, i, j)) {
                    continue;
                }
                let delta = opponent(from_fn(|c| span * (linear(result[k][c]) - linear(raw[k][c]))));
                let index = (j - area.y0) * area.w() + i - area.x0;
                if !planes.iter().zip(delta).all(|(p, d)| (p[index] + d).is_finite()) {
                    continue;
                }
                for ((out, p), d) in work.data.iter_mut().zip(&planes).zip(delta) {
                    out[start + i - left] = p[index] + d;
                }
                count += 1;
            }
        });
        Spotted { moved: usize::from(count > 0), closed: 0, pixels: count }
    }
}
