//! A fine wire may turn under a scratch. A straight translation then
//! misses one end, and the nearby background wins the patch vote.
//! Look for a ridge on three consecutive clear scanlines at each end.
//! Carry its cross-section along a cubic with the two measured tangents.

use super::{Anchor, Colour, Image};

#[derive(Clone, Copy)]
struct Ridge {
    x: f32,
    peak: Colour,
    base: Colour,
    width: f32,
}

impl Ridge {
    fn height(self) -> f32 {
        self.peak.0 - self.base.0
    }

    fn agrees(self, other: Self) -> bool {
        let h = self.height();
        (0.5..=2.).contains(&(other.height() / h))
            && (self.base - other.base).norm() + (self.peak - other.peak).norm() < 0.32 * h * h
    }

    fn at(self, distance: f32) -> Colour {
        self.base + (self.peak - self.base) * (-distance * distance / self.width).exp()
    }
}

struct End {
    ridge: Ridge,
    slope: f32,
}

impl Image {
    pub(super) fn wires(&self, missing: &[usize], crossings: &mut Vec<Anchor>) {
        let mut curves = vec![None; missing.len()];
        for transpose in [false, true] {
            let (w, h) = if transpose { (self.h, self.w) } else { (self.w, self.h) };
            if w < 7 || h < 7 {
                continue;
            }
            let index = |x: usize, y: usize| if transpose { x * h + y } else { y * w + x };
            let ridge = |x: usize, y: usize| {
                if x < 2 || x + 2 >= w || (x - 1..=x + 1).any(|a| self.mask[index(a, y)] != 0) {
                    return None;
                }
                let [b, c, d] = [x - 1, x, x + 1].map(|a| self.values[index(a, y)]);
                // A diagonal brush can cover one shoulder at the rim.
                let flank = |x| (self.mask[index(x, y)] == 0).then(|| self.values[index(x, y)]);
                let (left, right) = (flank(x - 2), flank(x + 2));
                let (a, e) = (left.or(right)?, right.or(left)?);
                let base = (a + e) * 0.5;
                let height = c.0 - base.0;
                if height.abs() < 0.055 || (a - e).norm() > 0.25 * height * height {
                    return None;
                }
                let (l, r) = ((b.0 - base.0) / height, (d.0 - base.0) / height);
                if l >= 1. || r > 1. || l + r > 1.5 || l.min(r) < -0.35 {
                    return None;
                }
                let delta = 0.5 * (r - l) / (2. - l - r);
                let width = -1. / (0.5 * (l + r)).clamp(0.07, 0.65).ln();
                Some(Ridge { x: x as f32 + delta, peak: c, base, width })
            };
            // The last observed ridge before the brush.
            let ends = |forward: bool| {
                let mut rows: Vec<Vec<End>> = (0..h).map(|_| Vec::new()).collect();
                for &i in missing {
                    let (x, y) = if transpose { (i / h, i % h) } else { (i % w, i / w) };
                    if (forward && y < 3) || (!forward && y + 3 >= h) {
                        continue;
                    }
                    let row = |d| if forward { y - d } else { y + d };
                    if self.mask[index(x, row(1))] != 0 {
                        continue;
                    }
                    for col in x.saturating_sub(2)..=(x + 2).min(w - 1) {
                        let Some(p) = ridge(col, row(1)) else { continue };
                        // In a grating there are many plausible pairs of ends.
                        // Leave those to the patch search, which sees the period.
                        let isolated = (3..=5).all(|gap| {
                            [col.wrapping_sub(gap), col + gap].into_iter().all(|a| {
                                a >= w
                                    || self.mask[index(a, row(1))] != 0
                                    || (self.values[index(a, row(1))].0 - p.base.0).abs()
                                        < 0.55 * p.height().abs()
                            })
                        });
                        if !isolated {
                            continue;
                        }
                        let next = |c: usize, d| {
                            (c - 1..=c + 1).find_map(|a| ridge(a, row(d)).filter(|q| p.agrees(*q)))
                        };
                        let Some(q) = next(col, 2) else { continue };
                        let Some(r) = next(q.x.round() as usize, 3) else { continue };
                        if (p.x - 2. * q.x + r.x).abs() > 0.6 {
                            continue;
                        }
                        let ends = &mut rows[row(1)];
                        if ends.last().is_none_or(|e| e.ridge.x != p.x) {
                            let slope = (p.x - r.x) * if forward { 0.5 } else { -0.5 };
                            ends.push(End { ridge: p, slope });
                        }
                    }
                }
                rows
            };
            let below = ends(false);
            for (y, row) in ends(true).iter().enumerate() {
                for a in row {
                    for (z, candidates) in below.iter().enumerate().take(y + 25).skip(y + 3) {
                        let length = (z - y) as f32;
                        for b in candidates {
                            let slope = (b.ridge.x - a.ridge.x) / length;
                            if !a.ridge.agrees(b.ridge)
                                || (slope - a.slope).abs().max((slope - b.slope).abs()) > 0.95
                                || (slope - 0.5 * (a.slope + b.slope)).abs() > 0.35
                            {
                                continue;
                            }
                            let centre = |j: usize| {
                                let t = (j - y) as f32 / length;
                                let bend = (1. - t) * (a.slope - slope) - t * (b.slope - slope);
                                a.ridge.x + length * t * (slope + (1. - t) * bend)
                            };
                            // Do not join unrelated lines across open space.
                            let margin = (z - y).div_ceil(4);
                            if !(y + margin..=z - margin).all(|j| {
                                let x = centre(j).round() as usize;
                                x < w && self.mask[index(x, j)] != 0
                            }) {
                                continue;
                            }
                            for j in y + 1..z {
                                let t = (j - y) as f32 / length;
                                let c = centre(j);
                                for x in (c - 1.5).ceil() as usize..=((c + 1.5) as usize).min(w - 1) {
                                    let Ok(k) = missing.binary_search(&index(x, j)) else { continue };
                                    let d = x as f32 - c;
                                    let v = a.ridge.at(d) * (1. - t) + b.ridge.at(d) * t;
                                    let cost = length + d.abs();
                                    if curves[k].is_none_or(|(old, _)| cost < old) {
                                        curves[k] = Some((cost, v));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        crossings.retain(|a| curves[a.k].is_none());
        for (k, curve) in curves.into_iter().enumerate() {
            if let Some((_, colour)) = curve {
                // Six measured sections, versus two for a straight crossing.
                crossings.push(Anchor { k, colour, weight: 6. });
            }
        }
    }
}
