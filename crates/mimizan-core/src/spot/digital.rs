//! Repair a camera image or a masked defect on film.
//! A stroke is one missing region, not a succession
//! of clones. A pyramid carries structure across it. At each scale, competing
//! translations of small patches vote on the missing samples (PatchMatch,
//! Barnes et al. 2009). At full size the votes also supply gradients: averaging
//! unrelated samples alone would wipe out fine texture.
//!
//! Samples under the current stroke are never observations, even at reduced
//! resolution. A finished repair is part of the picture for the next stroke.
//! All coordinates here are sensor pixels; no display or print curve enters.

use super::{Change, Film, Frame, Medium, Painted, Patch, Rect, Spot, Spotted, Work, FLOOR};

mod texture;
mod wires;

const TILE: usize = 384;
const R: usize = 3;
const SIDE: usize = 2 * R + 1;
const STRIDE: usize = 2;

pub(super) fn padding(radius: f64) -> usize {
    (6.0 * radius).ceil().clamp(24.0, 192.0) as usize
}

/// Keep the common prefix on the image. Appending a stroke never solves
/// an earlier one, and undoing the last stroke needs no solve at all.
/// At a divergence, read through the old suffix and replay the new one
/// in recipe order. This also handles several clicks arriving together.
pub(super) fn change(film: &Film, on: &[Patch], spots: &[Spot], frame: &Frame) -> Change {
    let mut kept = 0;
    let mut fresh: Vec<Patch> = Vec::new();
    for spot in spots {
        if fresh.is_empty()
            && on.get(kept).is_some_and(|p| {
                p.medium == Medium::Digital
                    && p.frame == frame.key()
                    && p.under.len() == film.planes.len()
                    && p.spots == std::slice::from_ref(spot)
            })
        {
            kept += 1;
            continue;
        }
        let (radius, path) = frame.brush(spot);
        let Some(painted) = Painted::of(&path, radius, frame.w, frame.h) else { continue };
        let pad = padding(radius);
        let area = painted.rect.grown(pad, frame.w, frame.h);
        let nearby = |p: &&Patch| p.region.bound.meets(&area);
        let under = on[kept..].iter().filter(nearby).collect();
        let over = fresh.iter().filter(nearby).collect();
        let mut work = Work::new(film, under, over, painted.region());
        let was = work.data.clone();
        let did = if let Some(click) = super::lab28::Click::new(spot, frame, radius) {
            let previous: Vec<_> = on[..kept].iter().chain(&fresh).filter(nearby).collect();
            click.heal(&mut work, on, &previous, Medium::Digital)
        } else {
            heal(&mut work, &painted, pad, Medium::Digital)
        };
        fresh.push(Patch {
            medium: Medium::Digital,
            ordered: true,
            frame: frame.key(),
            spots: vec![spot.clone()],
            beside: Vec::new(),
            looked: Vec::new(),
            region: work.region,
            under: was,
            over: work.data,
            did,
        });
    }
    Change { off: (kept..on.len()).collect(), on: fresh }
}

pub(super) fn heal(work: &mut Work, painted: &Painted, pad: usize, medium: Medium) -> Spotted {
    reconstruct(work, painted, pad, medium, Detail::Texture)
}

// 28C uses both estimates. The first has neither the soft line tracker
// nor the texture donor, matching the original v0.99.38 gradient vote.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Detail {
    Gradient,
    Texture,
}

pub(super) fn reconstruct(
    work: &mut Work,
    painted: &Painted,
    pad: usize,
    medium: Medium,
    detail: Detail,
) -> Spotted {
    let mut did = Spotted::default();
    let bound = painted.rect;
    // Bound temporary storage even for a diagonal stroke across a full RAW.
    // The halo is solved too, but only the tile's own pixels are written.
    for y0 in (bound.y0..bound.y1).step_by(TILE) {
        for x0 in (bound.x0..bound.x1).step_by(TILE) {
            let tile = Rect { x0, y0, x1: (x0 + TILE).min(bound.x1), y1: (y0 + TILE).min(bound.y1) };
            if !painted.meets(&tile) {
                continue;
            }
            let area = tile.grown(pad, work.w, work.h);
            let (w, h) = (area.w(), area.h());
            let mut mask = vec![0; w * h];
            painted.block(&area, &mut mask);
            let mut write = Vec::new();
            for y in tile.y0..tile.y1 {
                for x in tile.x0..tile.x1 {
                    let i = (y - area.y0) * w + x - area.x0;
                    if mask[i] != 0 {
                        write.push(i);
                    }
                }
            }
            let planes: Vec<_> = (0..work.planes()).map(|p| work.read(p, &area)).collect();
            let mut range = [(f64::MAX, f64::MIN); 3];
            let mut values = vec![Colour::default(); w * h];
            for i in 0..w * h {
                if mask[i] != 0 || planes.iter().any(|p| !p[i].is_finite()) {
                    mask[i] = 1;
                    continue;
                }
                let mut v = [0.; 3];
                for (p, plane) in planes.iter().enumerate() {
                    v[p] = plane[i];
                    range[p].0 = range[p].0.min(v[p]);
                    range[p].1 = range[p].1.max(v[p]);
                }
                values[i] = if medium == Medium::Digital { Colour::encode(v) } else { Colour::from_film(v) };
            }
            if range[0].0 > range[0].1 {
                continue;
            }
            let mut image = Image { w, h, mask, values };
            if image.solve(true, detail).is_some() {
                did.moved += 1;
            } else {
                did.closed += 1;
            }
            did.pixels += write.len();
            for i in write {
                let v = if medium == Medium::Digital {
                    image.values[i].decode()
                } else {
                    image.values[i].to_film()
                };
                for p in 0..planes.len() {
                    work.set(p, area.x0 + i % w, area.y0 + i / w, v[p].clamp(range[p].0, range[p].1));
                }
            }
        }
    }
    did
}

/// Approximately perceptual distances without assuming a camera profile.
/// Compress luminance and scale both signed opponent channels by its local
/// derivative. A red/blue transition can be entirely invisible in luminance.
#[derive(Clone, Copy, Debug, Default)]
struct Colour(f32, f32, f32);

impl Colour {
    // Work in optical density on film: the same grain in the highlights
    // and shadows should have the same weight. Use opponent coordinates
    // as on digital, with luminance first for the line and edge guides.
    fn from_film([l, a, b]: [f64; 3]) -> Self {
        let [r, g, b] = [l - a + 2. * b, l + a, l - a - 2. * b].map(|v| v.max(FLOOR).ln() as f32 * 0.25);
        let y = (r + 2. * g + b) * 0.25;
        Self(y, g - y, (r - b) * (0.5 * std::f32::consts::FRAC_1_SQRT_2))
    }

    fn to_film(self) -> [f64; 3] {
        let Self(y, u, v) = self;
        let v = std::f32::consts::SQRT_2 * v;
        let [r, g, b] = [y - u + v, y + u, y - u - v].map(|v| (4. * f64::from(v)).exp());
        let l = (r + 2. * g + b) * 0.25;
        [l, g - l, (r - b) * 0.25]
    }

    fn encode([l, a, b]: [f64; 3]) -> Self {
        let y = (l.abs().min(1e9) + FLOOR).sqrt();
        let chroma = |x: f64| (x / y).clamp(-2. * y, 2. * y) as f32;
        Self(y.copysign(l) as f32, 0.5 * chroma(a), std::f32::consts::FRAC_1_SQRT_2 * chroma(b))
    }

    fn decode(self) -> [f64; 3] {
        let y = f64::from(self.0);
        [
            (y * y - FLOOR).max(0.).copysign(y),
            2. * f64::from(self.1) * y.abs(),
            std::f64::consts::SQRT_2 * f64::from(self.2) * y.abs(),
        ]
    }

    fn norm(self) -> f32 {
        self.0 * self.0 + self.1 * self.1 + self.2 * self.2
    }
}

impl std::ops::Add for Colour {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl std::ops::Sub for Colour {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self(self.0 - b.0, self.1 - b.1, self.2 - b.2)
    }
}
impl std::ops::Mul<f32> for Colour {
    type Output = Self;
    fn mul(self, b: f32) -> Self {
        Self(self.0 * b, self.1 * b, self.2 * b)
    }
}

struct Image {
    w: usize,
    h: usize,
    mask: Vec<u8>,
    values: Vec<Colour>,
}

struct Anchor {
    /// Index in the list of missing pixels.
    k: usize,
    colour: Colour,
    weight: f32,
}

#[derive(Clone, Copy, Default)]
struct Match {
    dx: i32,
    dy: i32,
    cost: f32,
    bias: Colour,
}

/// Patch centres are on a two-pixel grid. Only the centres whose support
/// meets the hole participate. Store offsets, so an entire edge can move
/// together even though its patches are matched separately.
struct Field {
    width: usize,
    matches: Vec<Option<Match>>,
    active: Vec<usize>,
}

impl Image {
    fn reduced(&self) -> Self {
        let (w, h) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let mut out = Self { w, h, mask: vec![0; w * h], values: vec![Colour::default(); w * h] };
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let mut n = 0;
                for yy in 2 * y..(2 * y + 2).min(self.h) {
                    for xx in 2 * x..(2 * x + 2).min(self.w) {
                        let j = yy * self.w + xx;
                        out.mask[i] |= self.mask[j];
                        out.values[i] = out.values[i] + self.values[j];
                        n += 1;
                    }
                }
                out.values[i] = out.values[i] * (1. / n as f32);
            }
        }
        out
    }

    fn upsample(&self, x: usize, y: usize) -> Colour {
        let axis = |x: usize, n: usize| {
            let other = if x.is_multiple_of(2) { x.saturating_sub(1) / 2 } else { x.div_ceil(2).min(n - 1) };
            (x / 2, other)
        };
        let (a, b) = axis(x, self.w);
        let row = |y: usize| {
            let v = &self.values[y * self.w..];
            v[a] * 0.75 + v[b] * 0.25
        };
        let (d, e) = axis(y, self.h);
        row(d) * 0.75 + row(e) * 0.25
    }

    /// Initialise the coarsest holes from their visible ends. Prefer
    /// opposite ends of the same colour (e.g. along a wire, not across it).
    fn bridge(&self, i: usize) -> Colour {
        let (x, y) = (i % self.w, i / self.w);
        let mut sum = Colour::default();
        let mut weight = 0.;
        for (dx, dy) in [(1, 0), (0, 1), (1, 1), (-1, 1), (2, 1), (-2, 1), (1, 2), (-1, 2)] {
            let end = |sign: i32| {
                for d in 1..=self.w.max(self.h) as i32 {
                    let (a, b) = ((x as i32 + sign * dx * d) as usize, (y as i32 + sign * dy * d) as usize);
                    if a >= self.w || b >= self.h {
                        break;
                    }
                    let j = b * self.w + a;
                    if self.mask[j] == 0 {
                        return Some((self.values[j], d as f32));
                    }
                }
                None
            };
            let (colour, cost) = match (end(-1), end(1)) {
                (Some((a, p)), Some((b, q))) => {
                    ((a * q + b * p) * (1. / (p + q)), (0.0001 + (a - b).norm()) * (p + q))
                }
                (Some((a, p)), None) | (None, Some((a, p))) => (a, 0.004 * p),
                _ => continue,
            };
            let w = 1. / (cost * (dx * dx + dy * dy) as f32);
            sum = sum + colour * w;
            weight += w;
        }
        if weight > 0. {
            sum * (1. / weight)
        } else {
            Colour::default()
        }
    }

    /// Look across a narrow scratch for two matching cross-sections of
    /// the same feature. Unlike one translation of the whole brush, the
    /// direction may change along the stroke. Only a distinct profile at
    /// both ends is evidence; two flat ends are not a line.
    fn crossing(&self, i: usize, directions: &[(f32, f32)]) -> Option<(Colour, f32)> {
        let (x, y) = ((i % self.w) as f32, (i / self.w) as f32);
        let sample = |x: f32, y: f32| {
            if x < 0. || y < 0. || x >= (self.w - 1) as f32 || y >= (self.h - 1) as f32 {
                return None;
            }
            let j = y as usize * self.w + x as usize;
            if self.mask[j] | self.mask[j + 1] | self.mask[j + self.w] | self.mask[j + self.w + 1] != 0 {
                return None;
            }
            let (u, v) = (x.fract(), y.fract());
            let row = |j: usize| self.values[j] * (1. - u) + self.values[j + 1] * u;
            Some(row(j) * (1. - v) + row(j + self.w) * v)
        };
        let mut limit = 0.14;
        let mut best = None;
        for &(dx, dy) in directions {
            let end = |sign: f32| {
                (1..=18).find_map(|k| {
                    let d = k as f32 * sign;
                    sample(x + dx * d, y + dy * d).map(|v| (d, v))
                })
            };
            let (Some((a, p)), Some((b, q))) = (end(-1.), end(1.)) else { continue };
            let mut error = (p - q).norm();
            let mut contrast = 0.;
            let mut n = 0;
            for t in [-3., -2., -1., 1., 2., 3.] {
                let profile = |d| sample(x + dx * d - dy * t, y + dy * d + dx * t);
                if let (Some(u), Some(v)) = (profile(a), profile(b)) {
                    contrast += (p - u).norm().min((q - v).norm());
                    error += (u - v).norm();
                    n += 1;
                }
            }
            if n >= 4 && contrast > 0.002 {
                let score = (error + 0.0002) / contrast + 0.003 * (b - a);
                if score < limit {
                    limit = score;
                    best = Some(((p * b - q * a) * (1. / (b - a)), 1. - score / 0.14));
                }
            }
        }
        best
    }

    fn bounds(&self, missing: &[usize]) -> Rect {
        let (w, h) = (self.w, self.h);
        let mut bound = Rect { x0: w, y0: h, x1: 0, y1: 0 };
        for &i in missing {
            let (x, y) = (i % w, i / w);
            bound.x0 = bound.x0.min(x);
            bound.x1 = bound.x1.max(x + 1);
            bound.y0 = bound.y0.min(y);
            bound.y1 = bound.y1.max(y + 1);
        }
        bound
    }

    /// One line can be thinner than a pixel on the coarsest grid. If a
    /// single translation agrees on *both* sides of the hole at full
    /// resolution, let it compete with the upsampled guesses. Check the
    /// complete rim before accepting a sparse match (periodic textures).
    fn continuation(&self, missing: &[usize]) -> Option<(i32, i32)> {
        let (w, h) = (self.w, self.h);
        let bound = self.bounds(missing);
        let outer = bound.grown(R, w, h);
        if outer.w() >= w / 2 && outer.h() >= h / 2 {
            return None;
        }
        let mut rim = Vec::new();
        for y in outer.y0..outer.y1 {
            for x in outer.x0..outer.x1 {
                let i = y * w + x;
                if self.mask[i] == 0
                    && (y.saturating_sub(R)..=(y + R).min(h - 1)).any(|b| {
                        self.mask[b * w + x.saturating_sub(R)..b * w + (x + R + 1).min(w)].contains(&1)
                    })
                {
                    rim.push(i);
                }
            }
        }
        if rim.len() < 12 {
            return None;
        }
        let mean = rim.iter().fold(Colour::default(), |v, &i| v + self.values[i]) * (1. / rim.len() as f32);
        let var = rim.iter().map(|&i| (self.values[i] - mean).norm()).sum::<f32>() / rim.len() as f32;
        if var < 1e-6 {
            return None;
        }
        let sparse = super::thinned(rim.clone(), 96);
        let mut limit = 0.2 * var;
        let mut best = None;
        for y in 0..=h - outer.h() {
            for x in 0..=w - outer.w() {
                let shifted = Rect { x0: x, y0: y, x1: x + outer.w(), y1: y + outer.h() };
                if shifted.meets(&bound) {
                    continue;
                }
                let (dx, dy) = (x as i32 - outer.x0 as i32, y as i32 - outer.y0 as i32);
                let offset = dy as isize * w as isize + dx as isize;
                let score = |sample: &[usize], max: f32| {
                    let mut err = 0.;
                    for &i in sample {
                        err += (self.values[i] - self.values[i.wrapping_add_signed(offset)]).norm();
                        if err > max * sample.len() as f32 {
                            return f32::INFINITY;
                        }
                    }
                    err / sample.len() as f32
                };
                if score(&sparse, limit * 1.5) > limit * 1.5 {
                    continue;
                }
                let cost = score(&rim, limit);
                if cost < limit {
                    limit = cost;
                    best = Some((dx, dy));
                    if cost == 0. {
                        return best;
                    }
                }
            }
        }
        best
    }

    // The smoother of two perpendicular second differences sees texture
    // without treating a straight edge or a lighting gradient as grain.
    // Average over a patch, then extend the measurement from known samples
    // into the hole. Otherwise a smooth patch wins on a noisy wall simply
    // because its random errors are smaller.
    fn texture(&self) -> Vec<f32> {
        let (w, h) = (self.w, self.h);
        let mut detail = vec![0.; w * h];
        let mut count = vec![0u32; w * h];
        for y in 1..h {
            let mut sum = 0.;
            let mut n = 0;
            for x in 1..w {
                let i = y * w + x;
                if x + 1 < w
                    && y + 1 < h
                    && [i, i - 1, i + 1, i - w, i + w].iter().all(|&j| self.mask[j] == 0)
                {
                    let residual = |step: usize| {
                        (self.values[i].0 - 0.5 * (self.values[i - step].0 + self.values[i + step].0)).abs()
                    };
                    sum += residual(1).min(residual(w));
                    n += 1;
                }
                detail[i] = sum + detail[i - w];
                count[i] = n + count[i - w];
            }
        }
        let mut result = vec![0.; w * h];
        for (i, v) in result.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            let mut r = R - 1;
            while r <= w.max(h) {
                let (a, b) = (x.saturating_sub(r + 1), (x + r).min(w - 1));
                let (c, d) = (y.saturating_sub(r + 1) * w, (y + r).min(h - 1) * w);
                let n = (count[d + b] - count[c + b]) - (count[d + a] - count[c + a]);
                if n >= 12 {
                    *v = ((detail[d + b] - detail[c + b]) - (detail[d + a] - detail[c + a])).max(0.)
                        / n as f32;
                    break;
                }
                r += r / 2;
            }
        }
        result
    }

    fn solve(&mut self, full: bool, detail: Detail) -> Option<Field> {
        let missing: Vec<_> = (0..self.mask.len()).filter(|&i| self.mask[i] != 0).collect();
        let mut field = Field::new(self);
        // Reduce until a patch can see across most of the damage. Preserve
        // enough clean area for at least one whole source patch.
        let mut parent = None;
        let continuation = if full { self.continuation(&missing) } else { None };
        let thick = || {
            missing.iter().any(|&i| {
                let (x, y) = (i % self.w, i / self.w);
                (y.saturating_sub(R)..=(y + R).min(self.h - 1)).all(|b| {
                    !self.mask[b * self.w + x.saturating_sub(R)..b * self.w + (x + R + 1).min(self.w)]
                        .contains(&0)
                })
            })
        };
        if continuation.is_none() && self.w.min(self.h) >= 32 && thick() {
            let mut small = self.reduced();
            if small.mask.contains(&0) {
                parent = small.solve(false, detail);
                for &i in &missing {
                    self.values[i] = small.upsample(i % self.w, i / self.w);
                }
            }
        }
        if let Some((dx, dy)) = continuation {
            let offset = dy as isize * self.w as isize + dx as isize;
            for &i in &missing {
                self.values[i] = self.values[i.wrapping_add_signed(offset)];
            }
        } else if parent.is_none() {
            for &i in &missing {
                self.values[i] = self.bridge(i);
            }
        }
        let mut crossings = Vec::new();
        if full && continuation.is_none() {
            let directions: Vec<_> =
                (0..32).map(|k| (k as f32 * std::f32::consts::PI / 32.).sin_cos()).collect();
            for (k, &i) in missing.iter().enumerate() {
                if let Some((colour, confidence)) = self.crossing(i, &directions) {
                    crossings.push(Anchor { k, colour, weight: 2. * confidence });
                }
            }
            self.wires(&missing, &mut crossings, detail);
            for a in &crossings {
                self.values[missing[a.k]] = a.colour;
            }
        }
        let mut valid = vec![false; self.mask.len()];
        for y in R..self.h.saturating_sub(R) {
            for x in R..self.w.saturating_sub(R) {
                valid[y * self.w + x] =
                    (y - R..=y + R).all(|b| !self.mask[b * self.w + x - R..=b * self.w + x + R].contains(&1));
            }
        }
        let first = valid.iter().position(|&v| v)?;
        let texture = self.texture();
        let mut random = 1u32;
        for pass in 0..3 {
            for reverse in [false, true] {
                for k in 0..field.active.len() {
                    let idx = field.active[if reverse { field.active.len() - 1 - k } else { k }];
                    let (x, y) = ((idx % field.width) * STRIDE, (idx / field.width) * STRIDE);
                    let mut search = Search::new(self, &valid, &texture, x, y, [0.12, 0.35, 0.6][pass]);
                    if let Some((dx, dy)) = continuation {
                        search.try_at(dx, dy);
                    }
                    if let Some(m) = field.matches[idx] {
                        search.try_at(m.dx, m.dy);
                    } else if let Some(p) = &parent {
                        let j = (y / 2 / STRIDE) * p.width + x / 2 / STRIDE;
                        if let Some(m) = p.matches[j] {
                            for b in -1..=1 {
                                for a in -1..=1 {
                                    search.try_at(2 * m.dx + a, 2 * m.dy + b);
                                }
                            }
                        }
                    } else if continuation.is_none()
                        && self.mask.len().saturating_mul(field.active.len()) < 250_000
                    {
                        for b in R..self.h - R {
                            for a in R..self.w - R {
                                search.try_at(a as i32 - x as i32, b as i32 - y as i32);
                            }
                        }
                    }
                    let direction = if reverse { 1 } else { -1 };
                    for step in [direction, direction * field.width as isize] {
                        let j = idx.wrapping_add_signed(step);
                        if step == direction && idx / field.width != j / field.width {
                            continue;
                        }
                        if let Some(Some(m)) = field.matches.get(j) {
                            search.try_at(m.dx, m.dy);
                        }
                    }
                    // Shrinking random search around the best displacement.
                    // A local fixed sequence makes preview, undo and export identical.
                    let mut radius = self.w.max(self.h) as i32;
                    while radius > 0 {
                        let mut jitter = || {
                            random ^= random << 13;
                            random ^= random >> 17;
                            random ^= random << 5;
                            (random % (2 * radius + 1) as u32) as i32 - radius
                        };
                        search.try_at(search.best.dx + jitter(), search.best.dy + jitter());
                        radius /= 2;
                    }
                    if !search.best.cost.is_finite() {
                        search.try_at((first % self.w) as i32 - x as i32, (first / self.w) as i32 - y as i32);
                    }
                    field.matches[idx] = Some(search.best);
                }
            }
            field.vote(
                self,
                &missing,
                &crossings,
                full && pass == 2,
                detail == Detail::Texture && continuation.is_none(),
            );
        }
        Some(field)
    }
}

/// A clipped target patch; the donor is always complete. Samples observed
/// by the sensor have more weight than the current guess under the brush.
struct Search<'a> {
    image: &'a Image,
    valid: &'a [bool],
    texture: &'a [f32],
    x: i32,
    y: i32,
    samples: [(usize, f32); SIDE * SIDE],
    n: usize,
    inv: f32,
    best: Match,
}

impl<'a> Search<'a> {
    fn new(image: &'a Image, valid: &'a [bool], texture: &'a [f32], x: usize, y: usize, guess: f32) -> Self {
        let mut samples = [(0, 0.); SIDE * SIDE];
        let mut n = 0;
        let mut total = 0.;
        for b in y.saturating_sub(R)..=(y + R).min(image.h - 1) {
            for a in x.saturating_sub(R)..=(x + R).min(image.w - 1) {
                let i = b * image.w + a;
                let weight = if image.mask[i] == 0 { 1. } else { guess };
                samples[n] = (i, weight);
                n += 1;
                total += weight;
            }
        }
        Self {
            image,
            valid,
            texture,
            x: x as i32,
            y: y as i32,
            samples,
            n,
            inv: 1. / total,
            best: Match { cost: f32::INFINITY, ..Default::default() },
        }
    }

    fn try_at(&mut self, dx: i32, dy: i32) {
        let (x, y) = ((self.x + dx) as usize, (self.y + dy) as usize);
        let im = self.image;
        if x >= im.w || y >= im.h || !self.valid[y * im.w + x] {
            return;
        }
        let offset = dy as isize * im.w as isize + dx as isize;
        let mut mean = Colour::default();
        let mut error = 0.;
        for &(i, w) in &self.samples[..self.n] {
            let d = im.values[i] - im.values[i.wrapping_add_signed(offset)];
            mean = mean + d * w;
            error += d.norm() * w;
        }
        // Permit a shift in illumination but don't turn a flat wall into
        // the best source for a differently coloured wall across the frame.
        mean = mean * self.inv;
        let bias = mean * 0.8;
        let distance = (dx * dx + dy * dy) as f32 / (im.w * im.h) as f32;
        let target = self.texture[self.y as usize * im.w + self.x as usize];
        let deficit = (target - self.texture[y * im.w + x]).max(0.);
        // Reduce the penalty at the noise floor: matching the amplitude of
        // random noise too closely can import an unrelated small feature.
        let texture_weight = 6. + 10. * (target * 100.).min(1.);
        let cost = (error * self.inv - 0.8 * mean.norm() + texture_weight * deficit * deficit + 1e-8)
            * (1. + distance);
        if cost < self.best.cost {
            self.best = Match { dx, dy, cost, bias };
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Vote {
    sum: Colour,
    weight: f32,
    strongest: f32,
    offset: isize,
}

impl Field {
    fn new(image: &Image) -> Self {
        let width = image.w.div_ceil(STRIDE);
        let mut active = Vec::new();
        let matches = vec![None; width * image.h.div_ceil(STRIDE)];
        for i in 0..matches.len() {
            let (x, y) = ((i % width) * STRIDE, (i / width) * STRIDE);
            let hit = (y.saturating_sub(R)..=(y + R).min(image.h - 1)).any(|b| {
                image.mask[b * image.w + x.saturating_sub(R)..b * image.w + (x + R + 1).min(image.w)]
                    .contains(&1)
            });
            if hit {
                active.push(i);
            }
        }
        Self { width, matches, active }
    }

    fn vote(
        &self,
        image: &mut Image,
        missing: &[usize],
        crossings: &[Anchor],
        detail: bool,
        seek_texture: bool,
    ) {
        let (w, h) = (image.w, image.h);
        let mut votes = vec![Vote::default(); w * h];
        for &idx in &self.active {
            let (x, y) = ((idx % self.width) * STRIDE, (idx / self.width) * STRIDE);
            let m = self.matches[idx].unwrap();
            let offset = m.dy as isize * w as isize + m.dx as isize;
            let confidence = 1. / (1e-6 + m.cost);
            for b in y.saturating_sub(R)..=(y + R).min(h - 1) {
                for a in x.saturating_sub(R)..=(x + R).min(w - 1) {
                    let i = b * w + a;
                    if image.mask[i] == 0 {
                        continue;
                    }
                    let v = &mut votes[i];
                    let d2 = (x.abs_diff(a).pow(2) + y.abs_diff(b).pow(2)) as f32;
                    let weight = confidence / (1. + 0.12 * d2);
                    v.sum = v.sum + (image.values[i.wrapping_add_signed(offset)] + m.bias) * weight;
                    v.weight += weight;
                    // Leave room in the patch for the four neighbours.
                    if weight > v.strongest && x.abs_diff(a) < R && y.abs_diff(b) < R {
                        v.strongest = weight;
                        v.offset = offset;
                    }
                }
            }
        }
        for &i in missing {
            let v = &votes[i];
            image.values[i] = v.sum * (1. / v.weight);
        }
        // A short, well-supported crossing remains evidence when the
        // surrounding patches would otherwise vote a thin line away.
        for a in crossings {
            let i = missing[a.k];
            image.values[i] = image.values[i] + (a.colour - image.values[i]) * (0.5 * a.weight).min(1.);
        }
        if !detail {
            return;
        }
        let source = if seek_texture { image.texture_source(missing) } else { None };
        // Screened Poisson reconstruction. Keep the voted large-scale
        // colour, but take gradients from individual matching patches,
        // symmetrically on each edge. The untouched rim is fixed.
        let neighbours = |i: usize| {
            let (x, y) = (i % w, i / w);
            [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)]
                .into_iter()
                .filter_map(|(ok, j)| ok.then_some(j))
        };
        // Keep the geometric constraints on lines in either case.
        let mut screen = vec![source.as_ref().map_or(0.12, |s| s.screen); missing.len()];
        for a in crossings {
            screen[a.k] += a.weight;
        }
        let rhs: Vec<_> = missing
            .iter()
            .zip(screen)
            .map(|(&i, weight)| {
                let mut b = image.values[i] * weight;
                let mut n = weight;
                for j in neighbours(i) {
                    n += 1.;
                    if let Some(src) = &source {
                        b = b + src.gradient(image, i, j);
                        continue;
                    }
                    let gradient = |o: isize| {
                        image.values[i.wrapping_add_signed(o)] - image.values[j.wrapping_add_signed(o)]
                    };
                    let g = gradient(votes[i].offset);
                    b = b + if image.mask[j] != 0 && votes[i].offset != votes[j].offset {
                        (g + gradient(votes[j].offset)) * 0.5
                    } else {
                        g
                    };
                }
                (b, 1. / n)
            })
            .collect();
        for _ in 0..18 {
            for (&i, &(b, inv)) in missing.iter().zip(&rhs) {
                let sum = neighbours(i).fold(b, |s, j| s + image.values[j]);
                image.values[i] = image.values[i] + (sum * inv - image.values[i]) * 1.5;
            }
        }
    }
}
