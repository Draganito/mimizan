//! A fine wire may turn under a scratch. A straight translation then
//! misses one end, and the nearby background wins the patch vote.
//! Look for a ridge on three consecutive clear scanlines at each end,
//! or six for a longer span where tangent errors matter more.
//! Carry its cross-section along a cubic with the two measured tangents.

use super::{Anchor, Colour, Detail, Image};

mod band;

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

// A soft line can have both neighbours nearly as bright as its peak.
// Keep the measured shoulders (including their colour and asymmetry)
// rather than fitting the narrow Gaussian used for fine scratches.
struct Profile {
    x: f32,
    delta: f32,
    samples: [Colour; 9],
    height: f32,
}

impl Profile {
    fn new(x: usize, samples: [Colour; 9]) -> Option<Self> {
        let peak = samples[4].0;
        let height = peak - (samples[0].0 + samples[8].0) * 0.5;
        if height.abs() < 0.055 || (samples[0] - samples[8]).norm() > 0.9 * height * height {
            return None;
        }
        let l = (peak - samples[3].0) / height;
        let r = (peak - samples[5].0) / height;
        if l <= 0. || r < 0. || l + r < 0.08 {
            return None;
        }
        // A single ridge rises and falls just once. Reject texture, steps
        // and adjacent peaks even when the centre is a local extremum.
        let variation: f32 = samples.windows(2).map(|p| (p[0].0 - p[1].0).abs()).sum();
        if variation > 2.4 * height.abs() {
            return None;
        }
        let delta = 0.5 * (l - r) / (l + r);
        Some(Self { x: x as f32 + delta, delta, samples, height })
    }

    fn at(&self, d: f32) -> Colour {
        let pos = (4. + self.delta + d).clamp(0., 8.);
        let i = (pos as usize).min(7);
        self.samples[i] + (self.samples[i + 1] - self.samples[i]) * (pos - i as f32)
    }

    fn agrees(&self, other: &Self) -> bool {
        let scale = self.height * other.height;
        scale > 0.
            && (self.samples[4] - other.samples[4]).norm() < 0.16 * scale
            && (-4..=4).map(|d| (self.at(d as f32) - other.at(d as f32)).norm()).sum::<f32>() < scale
    }
}

impl Image {
    pub(super) fn wires(&self, missing: &[usize], crossings: &mut Vec<Anchor>, detail: Detail) {
        let mut curves = vec![None; missing.len()];
        for transpose in [false, true] {
            let (w, h) = if transpose { (self.h, self.w) } else { (self.w, self.h) };
            if w < 7 || h < 7 {
                continue;
            }
            let index = |x: usize, y: usize| if transpose { x * h + y } else { y * w + x };
            let coords = |i: usize| if transpose { (i / h, i % h) } else { (i % w, i / w) };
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
                    let (x, y) = coords(i);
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
            if detail == Detail::Texture {
                self.soft_lines(missing, &mut curves, w, h, index, coords);
            }
        }
        if detail == Detail::Texture && curves.iter().all(Option::is_none) {
            band::bridge(self, missing, &mut curves);
        }
        crossings.retain(|a| curves[a.k].is_none());
        for (k, curve) in curves.into_iter().enumerate() {
            if let Some((_, colour)) = curve {
                // A tracked line has stronger support than a two-point crossing.
                crossings.push(Anchor { k, colour, weight: 6. });
            }
        }
    }

    fn soft_lines(
        &self,
        missing: &[usize],
        curves: &mut [Option<(f32, Colour)>],
        w: usize,
        h: usize,
        index: impl Fn(usize, usize) -> usize,
        coords: impl Fn(usize) -> (usize, usize),
    ) {
        let profile = |x: usize, y| {
            if x < 4 || x + 4 >= w || (x - 4..=x + 4).any(|a| self.mask[index(a, y)] != 0) {
                return None;
            }
            Profile::new(x, std::array::from_fn(|i| self.values[index(x - 4 + i, y)]))
        };
        // At the first complete section on either side, follow the peak
        // *away* from the hole. Fit a tangent over six rows: a fraction of
        // a pixel of error on a two-row baseline can miss by many pixels.
        let ends = |forward: bool| {
            let mut rows: Vec<Vec<(Profile, f32)>> = (0..h).map(|_| Vec::new()).collect();
            for &i in missing {
                let (x, y) = coords(i);
                if (forward && y < 6) || (!forward && y + 6 >= h) {
                    continue;
                }
                let row = |d| if forward { y - d } else { y + d };
                if self.mask[index(x, row(1))] != 0 {
                    continue;
                }
                'peak: for col in x.saturating_sub(4)..=(x + 4).min(w - 1) {
                    let Some(p) = profile(col, row(1)) else { continue };
                    let ends = &mut rows[row(1)];
                    if ends.last().is_some_and(|(q, _)| q.x == p.x) {
                        continue;
                    }
                    let mut centres = [p.x; 6];
                    let mut c = col;
                    for (k, centre) in centres.iter_mut().enumerate().skip(1) {
                        let Some(q) =
                            (c - 1..=c + 1).find_map(|a| profile(a, row(k + 1)).filter(|q| p.agrees(q)))
                        else {
                            continue 'peak;
                        };
                        *centre = q.x;
                        c = (q.x - q.delta).round() as usize;
                    }
                    // Check for a grating well back from the rim where
                    // the brush is least likely to hide adjacent stripes.
                    let repeats = (5..=10).any(|gap| {
                        [c.wrapping_sub(gap), c + gap].into_iter().all(|x| {
                            x < w
                                && self.mask[index(x, row(6))] == 0
                                && (self.values[index(x, row(6))] - p.samples[4]).norm()
                                    < 0.09 * p.height * p.height
                        })
                    });
                    if repeats {
                        continue;
                    }
                    // Least-squares slope; sum((k - 2.5)^2) = 17.5.
                    let slope =
                        centres.iter().enumerate().map(|(k, x)| (k as f32 - 2.5) * x).sum::<f32>() / 17.5;
                    if centres.iter().enumerate().all(|(k, x)| (x - p.x - slope * k as f32).abs() < 0.35) {
                        ends.push((p, if forward { -slope } else { slope }));
                    }
                }
            }
            rows
        };
        let below = ends(false);
        for (y, row) in ends(true).iter().enumerate() {
            for (a, da) in row {
                // A short crossing already sees both ends. For longer
                // ones bound the extrapolation to eight tangent windows.
                for (z, candidates) in below.iter().enumerate().take(y + 49).skip(y + 18) {
                    let length = (z - y) as f32;
                    for (b, db) in candidates {
                        let slope = (b.x - a.x) / length;
                        if (slope - da).abs().max((slope - db).abs()) > 0.16
                            || (slope - 0.5 * (da + db)).abs() * length > 2.
                            || !a.agrees(b)
                        {
                            continue;
                        }
                        let centre = |t: f32| {
                            let bend = (1. - t) * (da - slope) - t * (db - slope);
                            a.x + length * t * (slope + (1. - t) * bend)
                        };
                        // The first fully visible profile may be a few
                        // rows back from the rim. Require a continuous gap
                        // and verify the peak wherever still visible.
                        if !(y + 1..z).all(|j| {
                            let t = (j - y) as f32 / length;
                            let c = centre(t);
                            let x = c.round() as usize;
                            if x >= w {
                                return false;
                            }
                            let i = index(x, j);
                            let expected = if t < 0.5 { a } else { b };
                            self.mask[i] != 0
                                || ((j - y).min(z - j) <= 4
                                    && (self.values[i] - expected.at(x as f32 - c)).norm()
                                        < 0.1 * a.height * b.height)
                        }) {
                            continue;
                        }
                        for j in y + 1..z {
                            let t = (j - y) as f32 / length;
                            let c = centre(t);
                            for x in (c - 4.).ceil() as usize..=((c + 4.) as usize).min(w - 1) {
                                let Ok(k) = missing.binary_search(&index(x, j)) else { continue };
                                let d = x as f32 - c;
                                let cost = length + d.abs();
                                if curves[k].is_none_or(|(old, _)| cost < old) {
                                    curves[k] = Some((cost, a.at(d) * (1. - t) + b.at(d) * t));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn damaged(transpose: bool, pixel: impl Fn(f32, f32) -> Colour) -> Image {
        let (w, h) = (105, 97);
        let mut image = Image { w, h, values: vec![Colour::default(); w * h], mask: vec![0; w * h] };
        for i in 0..w * h {
            let (x, y) = ((i % w) as f32 - 52., (i / w) as f32 - 48.);
            if x.hypot(y) <= 18. {
                image.mask[i] = 1;
            } else {
                image.values[i] = if transpose { pixel(y, x) } else { pixel(x, y) };
            }
        }
        image
    }

    #[test]
    fn soft_line_keeps_its_peak_and_colour_through_a_wide_spot() {
        let centre = |y: f32| 0.22 * y - 0.003 * y * y;
        for colour in [false, true] {
            let (base, contrast) = if colour {
                (Colour(0.2, 0., 0.), Colour(0.5, 0.05, -0.04))
            } else {
                (Colour(0.7, 0., 0.), Colour(-0.5, 0., 0.))
            };
            let mut image = damaged(colour, |x, y| base + contrast * (-(x - centre(y)).powi(2) / 5.).exp());
            let missing: Vec<_> = (0..image.mask.len()).filter(|&i| image.mask[i] != 0).collect();
            assert!(image.continuation(&missing).is_none());
            image.solve(true, Detail::Texture).unwrap();
            for y in -14..=14 {
                let x = centre(y as f32).round() as i32;
                let at = |x: i32| {
                    let (x, y) = if colour { (y, x) } else { (x, y) };
                    image.values[(y + 48) as usize * image.w + (x + 52) as usize]
                };
                let peak = at(x) - base;
                assert!(peak.0 / contrast.0 > 0.75, "at {y}: {peak:?}");
                assert!((peak.1 - contrast.1).abs() < 0.015 && (peak.2 - contrast.2).abs() < 0.015);
                for shoulder in [x - 5, x + 5] {
                    assert!((at(shoulder) - base).norm() < 0.01);
                }
            }
        }
    }

    #[test]
    fn a_tapered_diagonal_can_be_traced_without_a_sharp_peak() {
        for transpose in [false, true] {
            let mut image = damaged(transpose, |x, y| {
                let t = (x - y) * std::f32::consts::FRAC_1_SQRT_2;
                let d = (x + y) * std::f32::consts::FRAC_1_SQRT_2 - 3.;
                let width = 2.5 + 0.036 * t;
                Colour(0.65, 0., 0.) - Colour(0.38, 0.04, 0.) * (width + 0.75 - d.abs()).clamp(0., 1.)
            });
            let missing: Vec<_> = (0..image.mask.len()).filter(|&i| image.mask[i] != 0).collect();
            let mut curves = vec![None; missing.len()];
            band::bridge(&image, &missing, &mut curves);
            assert!(curves.iter().any(Option::is_some));
            image.solve(true, Detail::Texture).unwrap();
            for x in -8..=8 {
                let i = (48 + 4 - x) as usize * image.w + (52 + x) as usize;
                assert!(image.values[i].0 < 0.4);
                assert!(image.values[i + 9].0 > 0.54);
            }
        }
    }

    #[test]
    fn unrelated_ends_do_not_anchor_a_line() {
        for case in 0..5 {
            let image = damaged(false, |x, y| {
                if case == 4 {
                    return Colour(0.5 + 0.3 * (std::f32::consts::FRAC_PI_4 * x).cos(), 0., 0.);
                }
                let (x, strength) = match case {
                    0 if y > 0. => (x, 0.),                   // one end only
                    1 if y > 0. => (x - 4., 1.),              // parallel but offset
                    2 if y > 0. => (x, -1.),                  // opposite polarity
                    3 if y > 0. => (x - 0.4 * (y - 19.), 1.), // wrong tangent
                    _ => (x, 1.),
                };
                Colour(0.5 + strength * 0.4 * (-x * x / 5.).exp(), 0., 0.)
            });
            let missing: Vec<_> = (0..image.mask.len()).filter(|&i| image.mask[i] != 0).collect();
            let mut anchors = Vec::new();
            image.wires(&missing, &mut anchors, Detail::Texture);
            assert!(anchors.is_empty(), "joined unrelated ends in case {case}");
        }
    }
}
