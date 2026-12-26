//! Dual transmission estimate (freeze18). A faint, well-supported surface
//! can stand alone; stronger shadows require a second fit to pixel pairs.

use super::{blur, gauss, linear, percentile, quantize, srgb, Rgb};
use std::array::from_fn;
use std::f64::consts::PI;

mod fit;
mod gradient;

use fit::{plane, Fit, Loss};

const SIDE: usize = 97;
const CENTER: usize = SIDE / 2;

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
    d: f64,
}

impl Point {
    fn new(index: usize, radius: f64) -> Self {
        let x = ((index % SIDE) as f64 - CENTER as f64) / radius;
        let y = ((index / SIDE) as f64 - CENTER as f64) / radius;
        Self { x, y, d: x.hypot(y) }
    }

    fn ring(self) -> bool {
        self.d > 1.08 && self.d < 1.56
    }

    fn at(self, plane: [f64; 3]) -> f64 {
        plane[0] + plane[1] * self.x + plane[2] * self.y
    }
}

fn luminance([r, g, b]: Rgb) -> f64 {
    (r + 2.0 * g + b) * 0.25
}

fn median(values: impl Iterator<Item = f64>) -> f64 {
    percentile(&values.collect::<Vec<_>>(), 50.0)
}

// Match the integer indices of a positive linspace, including its endpoint.
fn subsample<T: Copy>(values: &mut Vec<T>, count: usize) {
    if values.len() > count {
        let last = values.len() - 1;
        let step = last as f64 / (count - 1) as f64;
        for i in 1..count - 1 {
            values[i] = values[(i as f64 * step) as usize];
        }
        values[count - 1] = values[last];
        values.truncate(count);
    }
}

// Generalized elliptical Gaussian in optical density. The gradient model
// starts with an ordinary Gaussian and then frees the exponent.
struct Field {
    h: f64,
    g: f64,
    u: f64,
    v: f64,
    b: f64,
    q: f64,
}

impl Field {
    fn new(p: &[f64], point: Point, exponent: Option<f64>) -> Self {
        let u = (point.x - p[1]) / p[3];
        let v = (point.y - p[2]) / p[4];
        let mut b = u * u + v * v + 2.0 * p[5] * u * v;
        let q = if let Some(t) = exponent {
            b += 1e-10;
            b.powf(t)
        } else {
            b
        };
        let g = (-0.5 * q).exp();
        Self { h: -(-p[0] * g).ln_1p(), g, u, v, b, q }
    }

    fn derivatives(&self, p: &[f64], exponent: Option<f64>) -> [f64; 7] {
        let w = p[0] * self.g / (1.0 - p[0] * self.g);
        let m = if let Some(t) = exponent { w * t * self.q / self.b } else { w };
        let dx = m * (self.u + p[5] * self.v) / p[3];
        let dy = m * (self.v + p[5] * self.u) / p[4];
        let dt = if exponent.is_some() { -0.5 * w * self.q * self.b.ln() } else { 0.0 };
        [w / p[0], dx, dy, dx * self.u, dy * self.v, -m * self.u * self.v, dt]
    }
}

struct Patch {
    radius: f64,
    points: Vec<Point>,
    image: Vec<Rgb>,
    density: Vec<f64>,
    ring: Vec<usize>,
}

impl Patch {
    fn new(raw: &[Rgb], radius: f64) -> Self {
        let points: Vec<_> = (0..raw.len()).map(|i| Point::new(i, radius)).collect();
        let ring = (0..raw.len()).filter(|&i| points[i].ring()).collect();
        let image: Vec<_> = raw.iter().map(|rgb| rgb.map(linear)).collect();
        let density = image.iter().map(|&rgb| -luminance(rgb).max(0.0001).ln()).collect();
        Self { radius, points, image, density, ring }
    }

    fn background(&self, z: &[f64], weight: impl Fn(usize) -> f64) -> Option<[f64; 3]> {
        plane(self.ring.iter().map(|&i| {
            let point = self.points[i];
            ([1.0, point.x, point.y], z[i], weight(i))
        }))
    }

    fn profile(&self) -> Option<Vec<f64>> {
        let points = &self.points;
        let r = self.radius;
        let smooth = gauss(&self.density, 0.62_f64.max(r * 0.047));
        let mut bg = self.background(&smooth, |_| 1.0)?;
        let mut spread = 0.0;
        for _ in 0..2 {
            let error = |i: usize| smooth[i] - points[i].at(bg);
            spread = (1.48 * median(self.ring.iter().map(|&i| error(i).abs()))).max(0.0005);
            bg = self.background(&smooth, |i| 1.0 / (1.0 + (error(i) / (2.0 * spread)).powi(2)))?;
        }
        let noise = 1.48 * median(self.ring.iter().map(|&i| (self.density[i] - smooth[i]).abs()));
        let scale = 0.0015_f64.max(spread).max(0.18 * noise);
        let residual: Vec<_> = points.iter().enumerate().map(|(i, p)| smooth[i] - p.at(bg)).collect();
        let mut sample: Vec<_> = (0..points.len()).filter(|&i| points[i].d < 1.38).collect();
        let center = median(sample.iter().filter(|&&i| points[i].d < 0.26).map(|&i| residual[i]));
        let amplitude = (1.0 - (-center.max(0.0)).exp()).clamp(0.015, 0.86);
        subsample(&mut sample, 1800);
        let initial = [amplitude, 0.0, 0.0, 0.385, 0.385, 0.0, 1.25, 0.0, 0.0, 0.0];
        let fit = Fit {
            prior: initial,
            width: [2.0, 0.34, 0.34, 0.31, 0.31, 0.58, 1.2, scale, scale, scale],
            lower: [0.002, -0.43, -0.43, 0.09, 0.09, -0.65, 0.59, -2.0, -2.0, -2.0],
            upper: [0.96, 0.43, 0.43, 0.85, 0.85, 0.65, 5.0, 2.0, 2.0, 2.0],
            loss: Loss::SoftL1,
            evaluations: 22,
        };
        let p = fit.run(initial, |p, model| {
            for &i in &sample {
                let point = points[i];
                let field = Field::new(&p, point, Some(p[6]));
                let e = field.h + p[7] + p[8] * point.x + p[9] * point.y - residual[i];
                let [a, x, y, u, v, k, t] = field.derivatives(&p, Some(p[6]));
                model.add(e / scale, [a, x, y, u, v, k, t, 1.0, point.x, point.y].map(|d| d / scale));
            }
        })?;
        self.vote(p, &residual, scale)
    }

    fn vote(&self, p: [f64; 10], residual: &[f64], scale: f64) -> Option<Vec<f64>> {
        let [a, x, y, sx, sy, k, t, dc, bx, by] = p;
        // Intersect the approval and weak-shadow thresholds, then test the
        // conditions shared with the gradient vote before doing the second fit.
        let weak = a > 0.013
            && a < 0.19
            && x.hypot(y) < 0.36
            && k.abs() < 0.61
            && sx.min(sy) > 0.1
            && sx.max(sy) < 0.76
            && t > 0.63
            && t < 4.97
            && a > 3.0 * scale
            && dc.abs() < a * 0.12
            && scale < 0.032;
        if dc.abs() >= 0.05 {
            return None;
        }
        let mut h = vec![0.0; self.points.len()];
        let mut core = Vec::new();
        let mut peak = Vec::new();
        let mut colours = Vec::new();
        let mut remainder = Vec::new();
        let mut angles = Vec::new();
        let mut total = 0.0;
        let mut saturated = 0;
        let mut max_h = 0.0_f64;
        for (i, &point) in self.points.iter().enumerate() {
            // Outside this disk h tapers to zero and G cannot exceed 0.5:
            // even at the parameter bounds |center| + max(sigma) *
            // sqrt((2 ln 2)^(1/t) / (1 - |k|)) < 2.6.
            if point.d > 2.6 {
                continue;
            }
            let field = Field::new(&p, point, Some(t));
            let w = ((1.0 - point.d) * self.radius / (1.8_f64.max(self.radius * 0.155))).clamp(0.0, 1.0);
            h[i] = field.h * w * w * (3.0 - 2.0 * w);
            max_h = max_h.max(h[i]);
            let local = residual[i] - point.at([dc, bx, by]);
            let err = local - h[i];
            if field.g > 0.56 {
                peak.push(err);
            }
            if field.g > 0.5 {
                colours.push(i);
            }
            if point.d < 0.85 {
                core.push(i);
                total += local.abs();
                remainder.push(err.abs());
                if self.image[i].into_iter().fold(0.0, f64::max) * h[i].exp() > 1.005 {
                    saturated += 1;
                }
            }
            if h[i] > 0.0 {
                let good = err.abs() < 0.48 * h[i] + 1.7 * scale && h[i] > 1.25 * scale;
                angles.push((field.v.atan2(field.u), h[i], good));
            }
        }
        let strength = 1.0 - remainder.iter().sum::<f64>() / total.max(0.001);
        if strength <= 0.29 || saturated as f64 >= 0.005 * core.len() as f64 || colours.is_empty() {
            return None;
        }
        let over = percentile(&remainder, 97.0) / scale;
        if over >= 4.3 {
            return None;
        }
        let mut support = 1.0_f64;
        for sector in -3..3 {
            let mut count = 0;
            let mut agree = 0;
            for &(angle, v, good) in &angles {
                if angle >= sector as f64 * PI / 3.0
                    && angle < (sector + 1) as f64 * PI / 3.0
                    && v > max_h * 0.26
                {
                    count += 1;
                    agree += usize::from(good);
                }
            }
            support = support.min(agree as f64 / count.max(1) as f64);
        }
        if support <= 0.44 {
            return None;
        }
        let mut colour = 0.0_f64;
        for c in 0..3 {
            let chroma = |&i: &usize| self.image[i][c].max(0.0002).ln() + self.density[i];
            colour =
                colour.max((median(colours.iter().map(chroma)) - median(self.ring.iter().map(chroma))).abs());
        }
        if colour >= 0.08 {
            return None;
        }
        let low = gauss(&self.density, 0.86);
        let detail: Vec<_> = self.ring.iter().map(|&i| (self.density[i] - low[i]).abs()).collect();
        let corrected: Vec<_> = self.density.iter().zip(&h).map(|(z, h)| z - h).collect();
        let smooth = gauss(&corrected, 0.86);
        let high: Vec<_> = core.iter().map(|&i| (corrected[i] - smooth[i]).abs()).collect();
        let delta = percentile(&high, 90.0) / percentile(&detail, 90.0).max(0.001);
        if weak
            && strength > 0.60
            && over < 3.65
            && support > 0.80
            && colour < 0.045
            && delta > 0.50
            && delta < 1.46
            && !peak.is_empty()
            && percentile(&peak, 50.0).abs() / scale < 1.75
        {
            return Some(h);
        }
        if delta >= 1.25 {
            return None;
        }
        self.gradient([a, x, y])
    }

    // Compare all three patches to the same raw collar. Reject a bright
    // island, residual shadow, or a newly introduced high-frequency rim.
    fn check(&self, candidate: &[Rgb], base: &[Rgb]) -> Option<()> {
        let bg = self.background(&self.density, |_| 1.0)?;
        let log_luma = |rgb: Rgb| luminance(rgb.map(linear)).max(0.0001).ln();
        let errors: Vec<_> = self
            .points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let offset = p.at(bg);
                [log_luma(candidate[i]) + offset, log_luma(base[i]) + offset, offset - self.density[i]]
            })
            .collect();
        let smooth = blur(&errors, 0.82_f64.max(0.061 * self.radius));
        let n = self.ring.len() as f64;
        let mean = self.ring.iter().map(|&i| smooth[i][2]).sum::<f64>() / n;
        let sigma =
            (self.ring.iter().map(|&i| (smooth[i][2] - mean).powi(2)).sum::<f64>() / n).sqrt().max(0.002);
        let peaks: Rgb = from_fn(|c| {
            let values: Vec<_> = self
                .points
                .iter()
                .enumerate()
                .filter(|(_, p)| p.d < 0.84)
                .map(|(i, _)| smooth[i][c].abs())
                .collect();
            percentile(&values, 98.0)
        });
        if peaks[0] > (peaks[1] * 1.36).max(2.6 * sigma) || peaks[0] > 0.92 * peaks[2] {
            return None;
        }
        let low = blur(&errors, 0.85);
        let boundary: Vec<_> =
            (0..self.points.len()).filter(|&i| self.points[i].d > 0.82 && self.points[i].d < 1.02).collect();
        let rms = |c: usize, indices: &[usize]| {
            (indices.iter().map(|&i| (errors[i][c] - low[i][c]).powi(2)).sum::<f64>() / indices.len() as f64)
                .sqrt()
        };
        let reference = rms(1, &boundary).max(rms(2, &boundary)).max(rms(2, &self.ring));
        (rms(0, &boundary) < (1.25 * reference).max(0.0003)).then_some(())
    }
}

pub(super) fn dual(raw: &[Rgb], base: &[Rgb], r: usize) -> Option<Vec<Rgb>> {
    if raw.len() != SIDE * SIDE || base.len() != raw.len() || !(7..=21).contains(&r) {
        return None;
    }
    let patch = Patch::new(raw, r as f64);
    let density = patch.profile()?;
    let mut out = raw.to_vec();
    for (i, h) in density.into_iter().enumerate() {
        if h > 0.0 {
            let gain = h.exp();
            out[i] = quantize(patch.image[i].map(|v| srgb((v * gain).min(1.0))));
        }
    }
    patch.check(&out, base)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Quantized synthetic crop: gently sloping background, deterministic
    // grain, off-center tilted dust. Expected codes from the Python dual fit.
    fn fixture(amplitude: f64) -> (Vec<Rgb>, Vec<Rgb>) {
        (0..SIDE * SIDE)
            .map(|i| {
                let Point { x, y, .. } = Point::new(i, 15.0);
                let noise = (((i * 1221 + 34) % 9409) as f64 / 9409.0 - 0.5) * 0.008;
                let clean = [0.35, 0.4, 0.45].map(|v| v + 0.005 * x + noise);
                let u = (x - 0.041) / 0.32;
                let v = (y + 0.03) / 0.28;
                let g = (-0.5 * (u * u + v * v + 0.2 * u * v).powf(1.25)).exp();
                (quantize(clean.map(|a| srgb(a * (1.0 - amplitude * g)))), quantize(clean.map(srgb)))
            })
            .unzip()
    }

    #[test]
    fn faint_surface_and_strong_gradient_match_reference() {
        for (amplitude, center, off_axis) in [
            (0.12, [40962, 43516, 45889], [41222, 43760, 46121]),
            (0.55, [41000, 43556, 45931], [41237, 43777, 46139]),
        ] {
            let (raw, base) = fixture(amplitude);
            let out = dual(&raw, &base, 15).expect("supported dust");
            let codes = |rgb: Rgb| rgb.map(|v| (v * 257.0).round() as i32);
            assert_eq!(codes(out[48 * SIDE + 48]), center);
            assert_eq!(codes(out[52 * SIDE + 49]), off_axis);
            for (i, pixel) in out.iter().enumerate() {
                if Point::new(i, 15.0).d >= 1.0 {
                    assert_eq!(*pixel, raw[i]);
                }
            }
        }
    }

    #[test]
    fn no_shadow_or_new_bright_island_falls_back() {
        let (raw, base) = fixture(0.0);
        assert!(dual(&raw, &base, 15).is_none());
        let mut bad = base.clone();
        for (i, rgb) in bad.iter_mut().enumerate() {
            if Point::new(i, 15.0).d < 0.4 {
                *rgb = [255.0; 3];
            }
        }
        assert!(Patch::new(&raw, 15.0).check(&bad, &base).is_none());
    }
}
