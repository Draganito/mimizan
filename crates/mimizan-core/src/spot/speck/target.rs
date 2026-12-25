//! Locate the speck independently of the write mask. A radius-dependent
//! anchor centres the density fit; fixed-scale peaks decide which speck
//! owns the result, even when the fit is repeated with a smaller brush.

use super::super::FLOOR;
use super::{density, math::*, Pixel, Source};
use std::cell::OnceCell;
use std::collections::{hash_map::Entry, HashMap};

type Point = (i32, i32);
const SCALES: [f64; 5] = [0.85, 1.3, 2.0, 3.0, 4.0];
const DIAMETERS: [f64; 5] = [13.5, 16.5, 19.5, 22.5, 23.5];

fn offset(a: Point, b: Point) -> (f64, f64) {
    ((a.0 - b.0) as f64, (a.1 - b.1) as f64)
}

fn distance(a: Point, b: Point) -> f64 {
    let (x, y) = offset(a, b);
    x.hypot(y)
}

fn falloff(dist: f64, width: f64) -> f64 {
    (-0.5 * (dist / width).powi(2)).exp()
}

#[derive(Clone, Copy)]
struct Peak {
    at: Point,
    scale: usize,
    value: f64,
}

impl Peak {
    fn size(self) -> f64 {
        SCALES[self.scale]
    }

    fn distinct(self, other: Peak) -> bool {
        distance(self.at, other.at) > 2.2_f64.max(1.42 * self.size().max(other.size()))
    }

    fn reach(self) -> f64 {
        self.size().powf(0.43) * self.value.abs().powf(0.21)
    }
}

// Preserve scale, row, column order on ties, including on reflected edges.
fn best(peaks: &[Peak], score: impl Fn(Peak) -> f64) -> Option<(Peak, f64)> {
    let mut high = 0.0;
    let mut result = None;
    for &peak in peaks {
        let q = score(peak);
        if q > high {
            high = q;
            result = Some((peak, q));
        }
    }
    result
}

enum Detector {
    Seeds,
    Anchor(f64),
}

fn detect(z: &[f64], at: Point, detector: Detector) -> Vec<Peak> {
    let (side, scales, outer, collar) = match detector {
        Detector::Seeds => (56, SCALES, 1.85, 2.65),
        Detector::Anchor(r) => {
            let ratio = (1.45_f64.max(0.41 * r) / 0.72).powf(0.25);
            (25, std::array::from_fn(|i| 0.72 * ratio.powi(i as i32)), 1.92, 2.85)
        }
    };
    let start = 48 - side / 2;
    let mut scores = Vec::with_capacity(scales.len() * side * side);
    for s in scales {
        let near = gaussian(z, s);
        let far = gaussian(z, outer * s);
        let rays: [_; 16] = std::array::from_fn(|i| {
            let (sin, cos) = (i as f64 * std::f64::consts::FRAC_PI_8).sin_cos();
            (cos * collar * s, sin * collar * s)
        });
        let steps = rays.map(|(x, y)| x.round_ties_even() as isize + 96 * y.round_ties_even() as isize);
        let scale_weight = match detector {
            Detector::Seeds => s.powf(0.30),
            Detector::Anchor(_) => s.powf(-0.65),
        };
        for y in start..start + side {
            for x in start..start + side {
                let i = 96 * y + x;
                let peak = near[i] - far[i];
                let strength = peak.abs();
                let denom = match detector {
                    Detector::Seeds => 0.017 + 1.5 * strength,
                    Detector::Anchor(_) => 0.02 + 1.65 * strength,
                };
                // Require support on both sides of each diameter. A ridge
                // loses support along its tangent; an edge loses one side.
                let mut cover = 0.0;
                for j in 0..8 {
                    let (a, b) = match detector {
                        Detector::Seeds => {
                            (near[i.wrapping_add_signed(steps[j])], near[i.wrapping_add_signed(-steps[j])])
                        }
                        Detector::Anchor(_) => {
                            let read = |(u, v)| sample(&near, x as f64 + u, y as f64 + v);
                            (read(rays[j]), read(rays[j + 8]))
                        }
                    };
                    let side = |v| peak.signum() * (near[i] - v);
                    cover += (side(a).min(side(b)) / denom).clamp(0.0, 1.0);
                }
                let support = (cover / 8.0).powi(2);
                scores.push(match detector {
                    Detector::Seeds => peak * (0.05 + 0.95 * support) / scale_weight,
                    Detector::Anchor(_) => strength * (0.08 + 0.92 * support) * scale_weight,
                });
            }
        }
    }

    // A local maximum in a 3 × 5 × 5 scale-space neighbourhood. At the
    // boundary reflection only repeats samples already inside the window.
    let mut peaks = Vec::new();
    for (i, &value) in scores.iter().enumerate() {
        if match detector {
            Detector::Seeds => value.abs() <= 0.004,
            Detector::Anchor(_) => value < 0.002,
        } {
            continue;
        }
        let (scale, y, x) = (i / (side * side), i / side % side, i % side);
        let higher = (scale.saturating_sub(1)..=(scale + 1).min(scales.len() - 1)).any(|k| {
            (y.saturating_sub(2)..=(y + 2).min(side - 1)).any(|row| {
                let base = (k * side + row) * side;
                scores[base + x.saturating_sub(2)..base + (x + 3).min(side)]
                    .iter()
                    .any(|q| q.abs() > value.abs())
            })
        });
        if !higher {
            let half = (side / 2) as i32;
            peaks.push(Peak { at: (at.0 + x as i32 - half, at.1 + y as i32 - half), scale, value });
        }
    }
    peaks
}

// Cache only within a click. The source may change between clicks, but
// guard, assignment and both diameter fits can share the same detections.
struct Site {
    at: Point,
    tile: [Vec<f64>; 3],
    z: Vec<f64>,
    peaks: OnceCell<Vec<Peak>>,
}

impl Site {
    fn seeds(&self) -> &[Peak] {
        self.peaks.get_or_init(|| detect(&self.z, self.at, Detector::Seeds))
    }

    fn anchor(&self, r: f64) -> (Point, f64) {
        let peaks = detect(&self.z, self.at, Detector::Anchor(r));
        let choice = best(&peaks, |p| {
            let dist = distance(p.at, self.at);
            if dist > 2.0_f64.max(0.73 * r) {
                return 0.0;
            }
            p.value * (-4.5 * ((dist - 1.0).max(0.0) / r).powi(2)).exp()
        });
        match choice {
            Some((p, weight)) if weight >= 0.002 => (p.at, p.value),
            _ => (self.at, 0.0),
        }
    }

    fn near_peak(&self, d: f64) -> Option<Point> {
        best(self.seeds(), |p| {
            let dist = distance(p.at, self.at);
            if dist > 0.26 * d {
                return 0.0;
            }
            p.value.abs().powf(0.75) * falloff(dist, 0.123 * d + 0.35)
        })
        .map(|(p, _)| p.at)
    }

    fn focus(&self, d: f64, empty: bool) -> Option<Peak> {
        let outside: Vec<_> = self
            .seeds()
            .iter()
            .filter(|p| distance(p.at, self.at) > 0.63 * d)
            .map(|p| p.value.abs())
            .collect();
        let norm = if outside.is_empty() { 0.005 } else { percentile(&outside, 75.0).max(0.005) };
        let (peak, score) = best(self.seeds(), |p| {
            let dist = distance(p.at, self.at);
            if dist > 0.27 * d + 0.15 || p.value.abs() <= 0.65 * norm {
                return 0.0;
            }
            (p.value.abs() / norm).ln_1p().powf(1.15) * falloff(dist, 0.16 * d + 0.2)
        })?;
        let quality = peak.value.abs() / norm;
        (quality >= if empty { 2.8 } else { 1.7 } && score > 0.43).then_some(peak)
    }

    fn split(&self, changes: &[Change], d: f64) -> Option<Peak> {
        let (cx, cy, sign) = centroid(changes, self.at, |c| c.delta, Some(94.0))?;
        best(self.seeds(), |p| {
            let (x, y) = offset(p.at, self.at);
            let dist = (x - cx).hypot(y - cy);
            if dist >= 0.30 * d {
                return 0.0;
            }
            let polarity = if p.value.signum() == sign { 1.75 } else { 1.0 };
            p.value.abs() * falloff(dist, 0.65 + 0.105 * d) * polarity
        })
        .map(|(p, _)| p)
    }

    fn guard(&self, changes: &[Change], d: f64, target: Option<Peak>) -> Guard {
        let Some((cx, cy, _)) = centroid(changes, self.at, |c| c.ratio, Some(95.0)) else {
            return Guard::Keep;
        };
        let drift = cx.hypot(cy);
        if drift < 0.285 * d && target.is_none_or(|p| distance(p.at, self.at) < 0.34 * d) {
            return Guard::Keep;
        }
        let Some(near) = self.near_peak(d) else {
            return if drift <= 0.34 * d { Guard::Keep } else { Guard::Reject };
        };
        let (x, y) = offset(near, self.at);
        if (x - cx).hypot(y - cy) < 0.22 * d {
            Guard::Keep
        } else {
            Guard::Retry(near)
        }
    }
}

enum Guard {
    Keep,
    Reject,
    Retry(Point),
}

#[derive(Clone, Copy)]
struct Change {
    pixel: Pixel,
    ratio: f64,
    delta: f64,
}

impl Change {
    fn at(&self) -> Point {
        (self.pixel.x, self.pixel.y)
    }
}

// Density energy locates the correction. Guard and target assignment cap
// the largest changes separately so a single outlier cannot pull the centre.
fn centroid(
    changes: &[Change],
    origin: Point,
    field: impl Fn(&Change) -> f64,
    clip: Option<f64>,
) -> Option<(f64, f64, f64)> {
    if changes.is_empty() {
        return None;
    }
    let cap = clip.map_or(f64::INFINITY, |p| {
        percentile(&changes.iter().map(|c| field(c).abs()).collect::<Vec<_>>(), p)
    });
    let (mut x, mut y, mut total, mut signed) = (0.0, 0.0, 0.0, 0.0);
    for c in changes {
        let (dx, dy) = offset(c.at(), origin);
        let v = field(c);
        let w = v.abs().min(cap).powi(2);
        x += dx * w;
        y += dy * w;
        total += w;
        signed += v * w;
    }
    let sign = if signed == 0.0 { 0.0 } else { signed.signum() };
    (total > 0.0 && (total >= 1e-10 || clip.is_none())).then_some((x / total, y / total, sign))
}

fn error(changes: &[Change], at: Point) -> f64 {
    centroid(changes, at, |c| c.ratio, None).map_or(f64::INFINITY, |(x, y, _)| x.hypot(y))
}

fn crop(changes: &mut Vec<Change>, at: Point, radius: f64) {
    changes.retain(|c| distance(c.at(), at) <= radius);
}

struct Search<'a> {
    source: &'a Source<'a>,
    sites: HashMap<Point, Site>,
}

impl Search<'_> {
    fn inside(&self, (x, y): Point) -> bool {
        (0..self.source.width).contains(&x) && (0..self.source.height).contains(&y)
    }

    fn site(&mut self, at: Point) -> Option<&Site> {
        match self.sites.entry(at) {
            Entry::Occupied(e) => Some(e.into_mut()),
            Entry::Vacant(e) => {
                let tile = self.source.tile(at.0, at.1);
                if !tile.iter().flatten().all(|v| v.is_finite()) {
                    return None;
                }
                let z = tile[0].iter().map(|v| -v.max(FLOOR).ln()).collect();
                Some(e.insert(Site { at, tile, z, peaks: OnceCell::new() }))
            }
        }
    }

    fn repair(&mut self, at: Point, d: f64) -> Option<Vec<Change>> {
        let r = d * 0.5;
        let ((x, y), peak) = self.site(at)?.anchor(r);
        let (w, h) = (self.source.width, self.source.height);
        let anchor = (x.clamp(0, w - 1), y.clamp(0, h - 1));
        let tile = &self.site(anchor)?.tile;
        let (dx, dy) = offset(anchor, at);
        let allow: [_; 1024] = std::array::from_fn(|i| {
            let (u, v) = xy(i);
            (u + dx).powi(2) + (v + dy).powi(2) <= r * r
        });
        let mut changes = Vec::new();
        for (i, value) in density::repair(tile, r, peak, &allow)? {
            let (u, v) = xy(i);
            let (x, y) = (anchor.0 + u as i32, anchor.1 + v as i32);
            if !(0..w).contains(&x) || !(0..h).contains(&y) {
                continue;
            }
            let j = (32 + i / 32) * 96 + 32 + i % 32;
            if tile.iter().zip(value).all(|(plane, v)| plane[j].to_bits() == v.to_bits()) {
                continue;
            }
            let before = tile[0][j].max(FLOOR);
            let after = value[0].max(FLOOR);
            changes.push(Change {
                pixel: Pixel { x, y, value },
                ratio: (before / after).ln(),
                delta: after.ln() - before.ln(),
            });
        }
        Some(changes)
    }

    fn prepare(&mut self, at: Point, d: f64) -> Option<(Vec<Change>, Option<Peak>)> {
        let mut changes = self.repair(at, d)?;
        let site = self.site(at)?;
        let mut target = site.split(&changes, d);

        // If the correction drifted, retry around a nearby extremum. Only
        // the fit moves; ownership is still decided from the original site.
        match site.guard(&changes, d, target) {
            Guard::Keep => {}
            Guard::Reject => return Some((Vec::new(), None)),
            Guard::Retry(near) => {
                if !self.inside(near) {
                    return Some((Vec::new(), None));
                }
                let size = ((0.68 * d).round_ties_even() + 0.5).max(5.5);
                changes = self.repair(near, size)?;
                crop(&mut changes, at, 0.5 * d);
                target = self.site(at)?.split(&changes, d);
            }
        }

        if let Some(owner) = target {
            let candidates: Vec<_> = self
                .site(at)?
                .seeds()
                .iter()
                .copied()
                .filter(|&p| {
                    p.at == owner.at && p.scale == owner.scale
                        || (p.distinct(owner) && p.value.abs() >= 0.08 * owner.value.abs())
                })
                .map(|p| (p.at, p.reach()))
                .collect();
            if candidates.len() > 1 {
                changes.retain(|c| {
                    let score = |(point, reach): &(Point, f64)| distance(c.at(), *point) / reach;
                    candidates
                        .iter()
                        .min_by(|a, b| score(a).total_cmp(&score(b)))
                        .is_some_and(|&(point, _)| point == owner.at)
                });
            }
        } else {
            crop(&mut changes, at, 0.29 * d);
        }
        Some((changes, target))
    }

    fn target(&mut self, at: Point, d: f64) -> Option<Vec<Change>> {
        let (mut changes, mut target) = self.prepare(at, d)?;
        let (mut site, mut size) = (at, d);
        let limit = 0.24 * d + 0.25;
        if !changes.is_empty() && target.is_some_and(|p| distance(p.at, at) > limit) {
            let Some(near) = self.site(at)?.near_peak(d) else { return Some(Vec::new()) };
            if target.is_some_and(|p| p.at == near) || !self.inside(near) {
                return Some(Vec::new());
            }
            site = near;
            size = ((0.57 * d).round_ties_even() + 0.5).max(5.5);
            (changes, target) = self.prepare(site, size)?;
            if target.is_some_and(|p| distance(p.at, site) > 0.24 * size + 0.25 || distance(p.at, at) > limit)
            {
                return Some(Vec::new());
            }
        }

        let Some(owner) = target else {
            crop(&mut changes, at, 0.5 * 0.43 * d);
            return Some(changes);
        };
        // Reserve a margin for smaller neighbours without eroding the core.
        let peaks = self.site(site)?.seeds();
        let strengths: Vec<_> = peaks.iter().map(|p| p.value.abs()).collect();
        let threshold = (0.08 * owner.value.abs()).max(0.8 * percentile(&strengths, 75.0));
        let rivals: Vec<_> = peaks
            .iter()
            .copied()
            .filter(|&p| {
                p.distinct(owner)
                    && distance(p.at, owner.at) < 1.35 * size
                    && p.value.abs() >= threshold
                    && p.value.abs() <= 1.45 * owner.value.abs()
            })
            .map(|p| (p.at, (owner.size() / p.size()).powf(0.21)))
            .collect();
        changes.retain(|c| {
            let own = distance(c.at(), owner.at);
            own < 1.72 * owner.size()
                || rivals.iter().all(|&(p, scale)| own + 0.62 < distance(c.at(), p) * scale)
        });
        crop(&mut changes, at, 0.5 * d);
        Some(changes)
    }

    fn selective(&mut self, at: Point, d: f64) -> Option<Vec<Change>> {
        let old = self.target(at, d)?;
        let Some(focus) = self.site(at)?.focus(d, old.is_empty()) else { return Some(old) };
        let center = focus.at;
        if !self.inside(center) {
            return Some(old);
        }
        let snapped;
        let full = if center == at {
            &old
        } else {
            let Some(candidate) = self.target(center, d) else { return Some(old) };
            snapped = candidate;
            &snapped
        };
        let mut stable = full.clone();
        crop(&mut stable, at, d * 0.5);
        let energy: f64 = stable.iter().map(|c| c.ratio.powi(2)).sum();
        if energy < 1e-10 || error(&stable, center) >= 0.16 * d {
            return Some(old);
        }

        // Only compare diameters for an unambiguous target. Compare the two
        // full corrections before clipping either to the user's circle.
        let size = DIAMETERS[focus.scale];
        if size == d
            || self.site(center)?.seeds().iter().filter(|p| distance(p.at, center) <= 2.2).count() != 1
        {
            return Some(stable);
        }
        if let Some(mut other) = self.target(center, size) {
            if agrees(full, &other) && error(&other, center) <= 0.14 * size.min(d) {
                crop(&mut other, at, 0.5 * d);
                return Some(other);
            }
        }
        Some(stable)
    }
}

fn agrees(a: &[Change], b: &[Change]) -> bool {
    let norm = |v: &[Change]| v.iter().map(|c| c.ratio.powi(2)).sum::<f64>().sqrt();
    let product = norm(a) * norm(b);
    if product <= 1e-10 {
        return false;
    }
    let field: HashMap<_, _> = a.iter().map(|c| (c.at(), c.ratio)).collect();
    let dot: f64 = b.iter().filter_map(|c| field.get(&c.at()).map(|f| f * c.ratio)).sum();
    dot >= 0.985 * product
}

pub(super) fn propose(source: &Source<'_>, x: i32, y: i32, d: f64) -> Option<Vec<Pixel>> {
    let mut search = Search { source, sites: HashMap::new() };
    Some(search.selective((x, y), d)?.into_iter().map(|c| c.pixel).collect())
}
