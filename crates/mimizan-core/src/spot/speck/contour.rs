//! Fit a soft elliptical stain of either sign to the density under a click.
//! The profile search and the continuous fit use the same background spectrum.

use super::math::*;
use std::f64::consts::PI;

const PIXELS: usize = 32 * 32;
const PARAMETERS: usize = 7;

pub(super) struct Fit {
    pub(super) centered: Vec<f64>,
    pub(super) template: Vec<f64>,
    pub(super) snr: f64,
    pub(super) coverage: f64,
    pub(super) reach: f64,
    pub(super) offset: f64,
    pub(super) spread: f64,
    pub(super) noise: f64,
    pub(super) amplitude: f64,
    pub(super) radius: f64,
    pub(super) blur: f64,
}

/// Centre relative to the click, semi-axis in pixels, and signed optical density.
#[derive(Clone, Copy)]
struct Contour {
    x: f64,
    y: f64,
    radius: f64,
    ratio: f64,
    angle: f64,
    blur: f64,
    amplitude: f64,
}

struct Candidate {
    contour: Contour,
    score: f64,
}

/// `lum` is the 96 × 96 negative log luminance tile. Only the central 32 × 32
/// enters the fit; the caller estimates `weights` from the surrounding tiles.
pub(super) fn measure(lum: &[f64], r: f64, weights: &[f64], bank: &[Profile]) -> Option<Fit> {
    if lum.len() != 96 * 96 || weights.len() != PIXELS || !r.is_finite() || r <= 0.0 {
        return None;
    }
    let mid = middle(lum);
    let smooth = gaussian(&mid, 0.62);
    let mut ring = Vec::new();
    let mut residuals = Vec::new();
    let mut background = Vec::new();
    let mut centered = Vec::with_capacity(PIXELS);
    for i in 0..PIXELS {
        let (x, y) = xy(i);
        let distance = x.hypot(y);
        if distance > r + 0.4 && distance < r + 5.0 {
            ring.push(mid[i]);
            residuals.push(mid[i] - smooth[i]);
            background.push(smooth[i]);
        }
        centered.push(((15.5 - distance) / (14.0 - r).max(1.0)).clamp(0.0, 1.0));
    }
    if ring.is_empty() {
        return None;
    }
    let noise = robust(&residuals);
    let spread = robust(&background);
    let base = median(&ring);
    for (value, pixel) in centered.iter_mut().zip(mid) {
        *value *= pixel - base;
    }

    let spectrum = fft(&centered);
    let mut candidates = search(&spectrum, r, weights, bank);
    for candidate in &mut candidates {
        let coverage = candidate.contour.support(&smooth, noise);
        let reach = candidate.contour.footprint() / r;
        candidate.score *= (0.27 + 0.73 * coverage) * (-3.3 * (reach - 0.97).max(0.0)).exp();
    }
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));

    let mut best_score = f64::NEG_INFINITY;
    let mut best = None;
    for candidate in candidates.into_iter().take(6) {
        let contour = candidate.contour.refine(&centered, r, weights)?;
        let template: Vec<_> = contour.profile().map(|(value, _)| value).collect();
        let model = fft(&template);
        let benefit = inner(&model, &spectrum, weights);
        let size = inner(&model, &model, weights).sqrt();
        let snr = benefit / size.max(1e-6);
        let coverage = contour.support(&smooth, noise);
        let reach = contour.footprint() / r;
        let offset = contour.x.hypot(contour.y) / r;
        let score =
            snr * (0.24 + 0.76 * coverage) * (-2.8 * offset.powi(2) - 3.0 * (reach - 0.95).max(0.0)).exp();
        if score > best_score {
            best_score = score;
            best = Some((contour, template, snr, coverage, reach, offset));
        }
    }
    let (contour, template, snr, coverage, reach, offset) = best?;
    Some(Fit {
        centered,
        template,
        snr,
        coverage,
        reach,
        offset,
        spread,
        noise,
        amplitude: contour.amplitude,
        radius: contour.radius,
        blur: contour.blur,
    })
}

/// Real inner product after whitening both spectra by sqrt(weight / 1024).
fn inner(a: &[C], b: &[C], weights: &[f64]) -> f64 {
    a.iter().zip(b).zip(weights).map(|((a, b), w)| (a.re * b.re + a.im * b.im) * w).sum::<f64>()
        / PIXELS as f64
}

fn search(spectrum: &[C], r: f64, weights: &[f64], bank: &[Profile]) -> Vec<Candidate> {
    let weighted: Vec<_> = spectrum.iter().zip(weights).map(|(&z, &w)| z * w).collect();
    // Correlation is indexed by signed FFT lags, not by the image coordinates
    // of the profile. Zero displacement is at index 0, not pixel (16, 16).
    let mut shifts = Vec::new();
    for i in 0..PIXELS {
        let (x, y) = freq(i);
        if x.hypot(y) <= 0.63 * r {
            let prior = (-2.55 * ((x * x + y * y) / (r * r))).exp();
            shifts.push((i, x, y, prior));
        }
    }

    // Keep each polarity's strongest location per profile before comparing
    // different scales. A strong ridge must not crowd out the opposite sign.
    let mut picks = [Vec::new(), Vec::new()];
    let mut product = Vec::with_capacity(PIXELS);
    for profile in bank {
        let norm = inner(&profile.spectrum, &profile.spectrum, weights).sqrt();
        if !norm.is_finite() || norm == 0.0 {
            continue;
        }
        product.clear();
        product.extend(profile.spectrum.iter().zip(&weighted).map(|(p, &z)| p.conj() * z));
        let correlation = ifft(&product);
        let scale_prior = (-3.0 * (profile.radius / r - 0.69).max(0.0).powf(1.2)).exp();
        let mut peaks = [(0, 0.0); 2];
        for (j, &(i, _, _, prior)) in shifts.iter().enumerate() {
            let value = correlation[i] / norm;
            let score = value.abs() * prior * scale_prior;
            let peak = &mut peaks[usize::from(value < 0.0)];
            if score > peak.1 {
                *peak = (j, score);
            }
        }
        for (group, (j, score)) in picks.iter_mut().zip(peaks) {
            let (i, x, y, _) = shifts[j];
            let contour = Contour {
                x,
                y,
                radius: profile.radius,
                ratio: profile.ratio,
                angle: profile.angle,
                blur: profile.blur,
                amplitude: correlation[i] / norm / norm,
            };
            group.push(Candidate { contour, score });
        }
    }
    for group in &mut picks {
        group.sort_by(|a, b| b.score.total_cmp(&a.score));
        group.truncate(28);
    }
    let [mut positive, negative] = picks;
    positive.extend(negative);
    positive
}

impl Contour {
    /// Outermost sampled point of the ellipse, including its soft rim.
    fn footprint(self) -> f64 {
        let (s, c) = self.angle.sin_cos();
        let mut extent = 0.0_f64;
        for i in 0..20 {
            let (sin, cos) = (i as f64 * PI / 10.0).sin_cos();
            let u = self.radius * cos;
            let v = self.ratio * self.radius * sin;
            extent = extent.max((self.x + u * c - v * s).hypot(self.y + u * s + v * c));
        }
        extent + 0.75 * self.blur
    }

    /// Test contrast across the rim at two distances. Requiring evidence on
    /// opposite arcs distinguishes a closed stain from a single passing edge.
    fn support(self, smooth: &[f64], noise: f64) -> f64 {
        let (s, c) = self.angle.sin_cos();
        let step = (0.85 * self.radius).min(1.0 + 1.1 * self.blur);
        let sign = if self.amplitude == 0.0 { 0.0 } else { self.amplitude.signum() };
        let threshold =
            (0.035 + noise * 0.9).max(0.27 * self.amplitude.abs() * (step / (self.blur * 2.2)).min(1.0));
        let mut arcs = [0.0; 24];
        for (i, arc) in arcs.iter_mut().enumerate() {
            let (v, u) = (i as f64 * PI / 12.0).sin_cos();
            let dx = u * c - v * s * self.ratio;
            let dy = u * s + v * c * self.ratio;
            let at = |t: f64| sample(smooth, 16.0 + self.x + t * dx, 16.0 + self.y + t * dy);
            let contrast = |d| (at(self.radius - d) - at(self.radius + d)) * sign;
            let evidence = contrast(step).min(2.8 * contrast(step * 0.28)) / threshold;
            *arc = ((evidence + 0.2) / 1.45).clamp(0.0, 1.0);
        }
        let opposite = (0..12).map(|i| arcs[i].min(arcs[i + 12])).sum::<f64>() / 12.0;
        0.52 * mean(&arcs) + 0.48 * opposite
    }

    fn parameters(self) -> [f64; PARAMETERS] {
        [self.x, self.y, self.radius, self.ratio, self.angle, self.blur, self.amplitude]
    }

    /// Logistic profile and its analytic derivatives in `parameters` order.
    fn profile(self) -> impl Iterator<Item = (f64, [f64; PARAMETERS])> {
        let (s, c) = self.angle.sin_cos();
        let k = self.ratio;
        (0..PIXELS).map(move |i| {
            let (x, y) = xy(i);
            let u = (x - self.x) * c + (y - self.y) * s;
            let v = (y - self.y) * c - (x - self.x) * s;
            let rho = u.hypot(v / k).max(0.001);
            let sigma = 1.0 / (1.0 + ((rho - self.radius) / self.blur).clamp(-30.0, 30.0).exp());
            let value = self.amplitude * sigma;
            let g = value * (1.0 - sigma) / self.blur;
            let jacobian = [
                g * (u * c - v * s / k.powi(2)) / rho,
                g * (u * s + v * c / k.powi(2)) / rho,
                g,
                g * v * v / (rho * k.powi(3)),
                g * u * v * (1.0 / k.powi(2) - 1.0) / rho,
                g * (rho - self.radius) / self.blur,
                sigma,
            ];
            (value, jacobian)
        })
    }

    /// Four damped Gauss–Newton steps. Regularize toward the original seed
    /// and preserve its sign so the contour cannot jump to a nearby ridge.
    fn refine(self, centered: &[f64], r: f64, weights: &[f64]) -> Option<Self> {
        const REGULAR: [f64; PARAMETERS] = [0.85, 0.85, 0.53, 2.0, 1.0, 1.0, 0.04];
        const BOUND: [f64; PARAMETERS] = [0.65, 0.65, 0.76, 0.12, 0.22, 0.21, 0.42];
        let lower = [-0.62 * r, -0.62 * r, 0.97, 0.25, -4.0, 0.17, -3.0];
        let upper = [0.62 * r, 0.62 * r, 0.97 * r, 1.20, 6.3, 1.5, 3.0];
        let sign = if self.amplitude < 0.0 { -1.0 } else { 1.0 };
        let seed = self.parameters();
        let mut contour = self;
        let mut residual = vec![0.0; PIXELS];
        let mut jacobian = [(); PARAMETERS].map(|_| vec![0.0; PIXELS]);
        for _ in 0..4 {
            for (i, (value, derivatives)) in contour.profile().enumerate() {
                residual[i] = centered[i] - value;
                for (column, derivative) in jacobian.iter_mut().zip(derivatives) {
                    column[i] = derivative;
                }
            }
            let error = fft(&residual);
            let columns = jacobian.each_ref().map(|column| fft(column));
            let mut hessian = vec![0.0; PARAMETERS * PARAMETERS];
            let mut gradient = vec![0.0; PARAMETERS];
            let mut params = contour.parameters();
            for i in 0..PARAMETERS {
                gradient[i] = inner(&columns[i], &error, weights) - REGULAR[i] * (params[i] - seed[i]);
                for j in 0..=i {
                    let h = inner(&columns[i], &columns[j], weights);
                    hessian[i * PARAMETERS + j] = h;
                    hessian[j * PARAMETERS + i] = h;
                }
                let diag = &mut hessian[i * PARAMETERS + i];
                *diag = 1.05 * *diag + REGULAR[i] + 0.05;
            }
            let step = solve(hessian, gradient)?;
            for i in 0..PARAMETERS {
                params[i] += step[i].clamp(-BOUND[i], BOUND[i]);
                params[i] = params[i].max(lower[i]).min(upper[i]);
            }
            let [x, y, radius, ratio, angle, blur, amplitude] = params;
            let amplitude = (sign * amplitude).max(0.001) * sign;
            contour = Self { x, y, radius, ratio, angle, blur, amplitude };
        }
        Some(contour)
    }
}
