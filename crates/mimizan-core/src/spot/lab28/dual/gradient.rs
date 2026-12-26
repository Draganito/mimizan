//! Independent confirmation from changes in density between pixel pairs.

use super::{luminance, median, subsample, Field, Fit, Loss, Patch, Point, CENTER, PI, SIDE};
use std::array::from_fn;

struct Pair {
    i: usize,
    j: usize,
    delta: f64,
    scale: f64,
}

struct Tile {
    indices: Vec<usize>,
    points: Vec<Point>,
    density: Vec<f64>,
    pairs: Vec<Pair>,
}

impl Tile {
    fn new(patch: &Patch) -> Self {
        let r = patch.radius;
        let half = (1.35 * r) as usize + 1;
        let side = 2 * half + 1;
        let indices: Vec<_> =
            (0..side * side).map(|i| (CENTER - half + i / side) * SIDE + CENTER - half + i % side).collect();
        let points: Vec<_> = indices.iter().map(|&i| patch.points[i]).collect();
        let density: Vec<_> = indices.iter().map(|&i| -luminance(patch.image[i]).max(0.00005).ln()).collect();
        let mut pairs = Vec::new();
        let mut steps = vec![1, (r * 0.25).round_ties_even() as usize, (r * 0.52).round_ties_even() as usize];
        steps.dedup();
        for step in steps {
            for stride in [step * side, step] {
                let mut sample: Vec<_> = (stride..points.len())
                    .filter(|&i| {
                        (stride != step || i % side >= step)
                            && points[i].d < 1.21
                            && points[i - stride].d < 1.21
                    })
                    .collect();
                subsample(&mut sample, 255);
                for i in sample {
                    let j = i - stride;
                    let sep = (points[i].x - points[j].x).hypot(points[i].y - points[j].y);
                    pairs.push(Pair { i, j, delta: density[i] - density[j], scale: 1.0 + sep });
                }
            }
        }
        let noise = median(
            pairs.iter().filter(|p| points[p.i].d > 0.75 && points[p.j].d > 0.75).map(|p| p.delta.abs()),
        );
        for p in &mut pairs {
            p.scale *= (noise * 1.1).clamp(0.018, 0.18);
        }
        Self { indices, points, density, pairs }
    }

    fn level(&self, mask: impl Fn(f64) -> bool) -> f64 {
        median(self.points.iter().enumerate().filter(|(_, p)| mask(p.d)).map(|(i, _)| self.density[i]))
    }

    // N=8 for the Gaussian fit, N=9 when the exponent is free. Cache each
    // endpoint's derivatives once per evaluation, not once per pair.
    fn fit<const N: usize>(&self, initial: [f64; N], spec: Fit<N>) -> Option<[f64; N]> {
        let mut values = vec![(0.0, [0.0; N]); self.points.len()];
        spec.run(initial, |p, model| {
            let exponent = p.get(8).copied();
            for (val, &point) in values.iter_mut().zip(&self.points) {
                if point.d >= 1.21 {
                    continue;
                }
                let f = Field::new(&p, point, exponent);
                let [a, x, y, u, v, k, t] = f.derivatives(&p, exponent);
                let jac = [a, x, y, u, v, k, point.x, point.y, t];
                *val = (f.h + p[6] * point.x + p[7] * point.y, from_fn(|i| jac[i]));
            }
            for pair in &self.pairs {
                let (a, da) = values[pair.i];
                let (b, db) = values[pair.j];
                model.add((a - b - pair.delta) / pair.scale, from_fn(|i| (da[i] - db[i]) / pair.scale));
            }
        })
    }

    fn estimate(&self) -> Option<([f64; 8], [f64; 9])> {
        let amp = (1.0 - (self.level(|d| d > 0.9) - self.level(|d| d < 0.19)).exp()).clamp(0.27, 0.88);
        let prior = [0.50, 0.0, 0.0, 0.28, 0.28, 0.0, 0.0, 0.0, 1.0];
        let width = [0.26, 0.18, 0.18, 0.115, 0.115, 0.39, 0.35, 0.35, 0.23];
        let lower = [0.04, -0.38, -0.38, 0.085, 0.085, -0.65, -1.5, -1.5, 0.69];
        let upper = [0.985, 0.38, 0.38, 0.55, 0.55, 0.65, 1.5, 1.5, 1.8];
        let first = self.fit(
            [amp, 0.0, 0.0, 0.29, 0.29, 0.0, 0.0, 0.0],
            Fit {
                prior: from_fn(|i| prior[i]),
                width: from_fn(|i| width[i]),
                lower: from_fn(|i| lower[i]),
                upper: from_fn(|i| upper[i]),
                loss: Loss::SoftL1,
                evaluations: 24,
            },
        )?;
        let mut initial = prior;
        initial[..8].copy_from_slice(&first);
        let second =
            self.fit(initial, Fit { prior, width, lower, upper, loss: Loss::Cauchy, evaluations: 28 })?;
        Some((first, second))
    }

    fn supported(&self, p: &[f64; 9], field: &[Field]) -> bool {
        let mut before = 0.0_f64;
        let mut after = 0.0_f64;
        // The four quadrants, and all pairs wholly inside the core.
        let mut weight = [0.0_f64; 5];
        let mut good = [0.0; 5];
        for pair in &self.pairs {
            let a = self.points[pair.i];
            let b = self.points[pair.j];
            let est = field[pair.i].h - field[pair.j].h;
            let rel = pair.delta - (a.x - b.x) * p[6] - (a.y - b.y) * p[7];
            let err = (rel - est).abs();
            let cap = (1.5 * est.abs()).max(0.1);
            before += rel.abs().min(cap);
            after += err.min(cap);
            let w = (est.abs() / pair.scale).min(3.0);
            let mut add = |i: usize| {
                weight[i] += w;
                if err < est.abs() * 0.7 {
                    good[i] += w;
                }
            };
            if a.d < 0.85 && b.d < 0.85 {
                add(4);
            }
            let angle = ((a.y + b.y) * 0.5 - p[2]).atan2((a.x + b.x) * 0.5 - p[1]);
            for sector in -2..2 {
                if angle >= sector as f64 * PI / 2.0 && angle < (sector + 1) as f64 * PI / 2.0 {
                    add((sector + 2) as usize);
                }
            }
        }
        let agreement = |i: usize| good[i] / weight[i].max(0.01);
        1.0 - after / before.max(1e-8) >= 0.245
            && agreement(4) >= 0.66
            && (0..4).all(|i| agreement(i) >= 0.48)
    }
}

impl Patch {
    pub(super) fn gradient(&self, surface: [f64; 3]) -> Option<Vec<f64>> {
        let tile = Tile::new(self);
        let (first, p) = tile.estimate()?;
        let [a, x, y, sx, sy, k, _, _, t] = p;
        if !(a > 0.16
            && a < 0.89
            && x.hypot(y) < 0.32
            && sx.max(sy) < 0.455
            && sx.min(sy) > 0.09
            && k.abs() < 0.6
            && (a - surface[0]).abs() < 0.115
            && (x - surface[1]).hypot(y - surface[2]) < 0.084)
        {
            return None;
        }
        let field: Vec<_> = tile.points.iter().map(|&point| Field::new(&p, point, Some(t))).collect();
        if !tile.supported(&p, &field) {
            return None;
        }
        let max_g = field.iter().map(|f| f.g).fold(0.0, f64::max);
        let mut h = vec![0.0; self.points.len()];
        let mut center = Vec::new();
        let mut clipped = 0;
        let mut channels = 0;
        let mut change = 0.0;
        let mut energy = 0.0_f64;
        for (i, f) in field.iter().enumerate() {
            let point = tile.points[i];
            let j = tile.indices[i];
            h[j] = f.h * ((1.0 - point.d) * self.radius / 1.5).clamp(0.0, 1.0);
            change += (Field::new(&first, point, None).h - f.h).powi(2);
            energy += f.h * f.h;
            if f.g >= max_g.min(0.66) {
                center.push(tile.density[i] - f.h);
            }
            if f.g >= max_g.min(0.4) {
                let gain = h[j].exp();
                clipped += self.image[j].iter().filter(|&&v| v * gain > 1.03).count();
                channels += 3;
            }
        }
        // The 0.14 residual cap in vote is tighter than guard's adaptive
        // threshold (always >= 0.18), so no additional percentile is needed.
        let peak = median(center.into_iter()) - tile.level(|d| d > 0.88);
        if peak.abs() > 0.14
            || clipped as f64 >= 0.02 * channels as f64
            || (change / energy.max(0.01)).sqrt() > 0.24
        {
            return None;
        }
        Some(h)
    }
}
