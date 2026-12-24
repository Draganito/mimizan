//! Repair an anchored spot in optical density, then return only the separation
//! samples that changed inside both the fitted disk and the user's brush.

use super::{contour, contrast, math::*, reconstruct};
use std::array;

const PATCH: usize = 32;
const TILE: usize = 96;
const CHANGE: f64 = 0.0003;
type Planes = [Vec<f64>; 3];

fn density(transmission: f64) -> f64 {
    -transmission.max(1.0 / 1024.0).ln()
}

fn encode([l, u, v]: [f64; 3]) -> [f64; 3] {
    [l - u + 2.0 * v, l + u, l - u - 2.0 * v].map(density)
}

fn decode(z: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = z.map(|d| (-d).exp());
    let l = (r + 2.0 * g + b) * 0.25;
    [l, g - l, (r - b) * 0.25]
}

fn sample(planes: &Planes, i: usize) -> [f64; 3] {
    array::from_fn(|c| planes[c][i])
}

fn changed(delta: [f64; 3]) -> bool {
    delta.iter().any(|v| v.abs() > CHANGE)
}

struct Spot {
    fit: contour::Fit,
    r: f64,
    shape: Vec<f64>,
    distance: Vec<f64>,
}

impl Spot {
    fn region(&self, test: impl Fn(f64, f64) -> bool) -> Vec<usize> {
        (0..self.shape.len()).filter(|&i| test(self.distance[i], self.shape[i])).collect()
    }

    fn size(&self) -> f64 {
        self.fit.radius / self.r
    }

    fn max_shape(&self) -> f64 {
        self.shape.iter().copied().fold(0.0, f64::max)
    }

    // Allow the fitted silhouette to deform most at its shoulder. The
    // background precision kernel is periodic on the patch, not on the disk.
    fn optical_field(&self, weights: &[f64]) -> Option<Vec<f64>> {
        let core = self.region(|d, s| d <= self.r && s > 0.012);
        let mut field = self.fit.template.clone();
        let amplitude = self.fit.amplitude;
        if !core.is_empty() {
            let spectrum: Vec<_> = weights.iter().map(|&w| C::new(w, 0.0)).collect();
            let kernel = ifft(&spectrum);
            let mut precision = Vec::with_capacity(core.len() * core.len());
            for &i in &core {
                for &j in &core {
                    let y = (i / PATCH + PATCH - j / PATCH) % PATCH;
                    let x = (i % PATCH + PATCH - j % PATCH) % PATCH;
                    precision.push(kernel[y * PATCH + x]);
                }
            }
            let residual: Vec<_> = self.fit.centered.iter().zip(&field).map(|(z, t)| z - t).collect();
            let mut weighted = fft(&residual);
            for (v, w) in weighted.iter_mut().zip(weights) {
                *v *= *w;
            }
            let rhs = ifft(&weighted);
            for (row, &i) in core.iter().enumerate() {
                let s = self.shape[i];
                let sigma = (amplitude.abs() * (0.08 + 1.88 * s * (1.0 - s)) + 0.007) * 0.4 * ramp(s * 10.0);
                precision[row * (core.len() + 1)] += 1.0 / (sigma * sigma).max(1e-6);
            }
            let adjustment = solve(precision, core.iter().map(|&i| rhs[i]).collect())?;
            for (&i, change) in core.iter().zip(adjustment) {
                field[i] += change;
            }
        }
        let sign = amplitude.signum();
        for (v, &d) in field.iter_mut().zip(&self.distance) {
            *v = if d <= self.r {
                sign * (sign * *v).clamp(0.0, 3.0) * ramp((self.r - d + 0.35) / 1.05)
            } else {
                0.0
            };
        }
        Some(field)
    }
}

// Weighted least-squares amplitudes for the same spatial profile in R, G, B.
fn response(profile: &[f64], weights: &[f64], planes: &Planes) -> [f64; 3] {
    let mut filter = fft(profile);
    let mut norm = 0.0_f64;
    for (v, &w) in filter.iter_mut().zip(weights) {
        let h = v.conj() * w;
        norm += (*v * h).re;
        *v = h;
    }
    array::from_fn(|c| {
        fft(&planes[c]).iter().zip(&filter).map(|(v, h)| (v * h).re).sum::<f64>() / norm.max(0.001)
    })
}

struct Features {
    chroma: f64,
    sharpness: f64,
    context: f64,
    side: f64,
}

fn features(spot: &Spot, weights: &[f64], patch: &Planes, neutral: &[f64]) -> Features {
    let channel = response(&spot.shape, weights, patch);
    let half = 0.5 * spot.max_shape();
    let mut core = spot.region(|d, s| d <= spot.r && s > half);
    if core.is_empty() {
        core = spot.region(|d, _| d <= spot.r);
    }
    let mut surround = spot.region(|d, s| s < 0.12 && d < spot.r + 3.0);
    if surround.len() < 8 {
        surround = spot.region(|d, _| d >= spot.r + 1.0 && d < spot.r + 4.0);
    }
    let energy = |smooth: &[f64], region: &[usize]| {
        let sum = region.iter().map(|&i| (neutral[i] - smooth[i]).powi(2)).sum::<f64>();
        (sum / region.len() as f64 + 0.00001).sqrt()
    };
    let medium = gaussian(neutral, 1.6);
    let core_energy = energy(&medium, &core);
    let mut sides: Vec<_> = surround.iter().map(|&i| neutral[i]).collect();
    let background = median(&sides);
    let sign = spot.fit.amplitude.signum();
    for value in &mut sides {
        *value = sign * (*value - background);
    }
    let signal = core.iter().map(|&i| sign * (neutral[i] - background)).sum::<f64>() / core.len() as f64;
    Features {
        chroma: std(&channel) / mean(&channel).abs().max(0.04),
        sharpness: core_energy / energy(&gaussian(neutral, 3.5), &core),
        context: energy(&medium, &surround) / core_energy,
        side: percentile(&sides, 93.0) / signal.max(0.05),
    }
}

// A single compact peak can support reconstruction. Broad, soft or crowded
// contours can instead be part of the photographed scene.
fn strength(spot: &Spot, f: &Features, peak: f64) -> (f64, f64) {
    let fit = &spot.fit;
    let reliable = fit.snr
        * (0.18 + 0.82 * fit.coverage.powi(2))
        * (-2.3 * fit.offset.powi(2)).exp()
        * ramp(peak / 0.016)
        * (-3.4 * (fit.reach - 0.76).max(0.0)).exp()
        * (-1.45 * (f.context - 0.48).max(0.0) - 2.5 * (f.chroma - 0.16).max(0.0)).exp();
    let soft = ramp((fit.blur - 1.10) / 0.36);
    let crowded = ramp((f.side - 0.25) / 0.39) + ramp((f.context - 0.35) / 0.32);
    let blur_guard = soft * ramp((fit.amplitude.abs() - 0.94) / 0.48) * ramp((0.48 - f.sharpness) / 0.12);
    let crowd_guard =
        ramp(crowded) * ramp((0.50 - f.sharpness) / 0.15 + soft * 0.54) * ramp((f.context - 0.17) / 0.24);
    let size_guard = ramp((spot.size() - 0.51) / 0.19) * ramp((fit.spread - 0.07) / 0.14 + crowded * 0.5);
    let guard = blur_guard.max(crowd_guard).max(size_guard);
    let trust = ramp((reliable - 1.1) / 1.30) * ramp(1.12 - 1.14 * guard);
    let boost = ramp((6.1 - fit.snr) / 2.85)
        * ramp((0.69 - f.context) / 0.28)
        * ramp((fit.spread - 0.02) / 0.05 + 0.35);
    (trust, boost)
}

// Fit a local plane outside the silhouette and measure its unexplained grain.
fn roughness(spot: &Spot, signal: &[f64]) -> Option<f64> {
    let cutoff = 0.09 * spot.max_shape();
    let mut ring = spot.region(|d, s| d <= spot.r + 2.0 && s < cutoff);
    if ring.len() < 8 {
        ring = spot.region(|d, _| d > spot.r + 1.0 && d <= spot.r + 4.0);
    }
    let mut normal = vec![0.0; 9];
    let mut rhs = vec![0.0; 3];
    for &i in &ring {
        let (x, y) = xy(i);
        let basis = [x, y, 1.0];
        for row in 0..3 {
            rhs[row] += basis[row] * signal[i];
            for col in 0..3 {
                normal[row * 3 + col] += basis[row] * basis[col];
            }
        }
    }
    let plane = solve(normal, rhs)?;
    let residual: Vec<_> = ring
        .iter()
        .map(|&i| {
            let (x, y) = xy(i);
            signal[i] - (plane[0] * x + plane[1] * y + plane[2])
        })
        .collect();
    Some(robust(&residual))
}

struct Evidence {
    contrast: f64,
    noise: f64,
    agreement_error: f64,
    sidelobe: f64,
    roughness: f64,
}

fn evidence(spot: &Spot, lum: &[f64], weights: &[f64]) -> Option<Evidence> {
    // Repeat each frequency bin three ways along both axes, aligning the
    // middle of the DC bin with the origin before periodic smoothing.
    let bin = |i: usize| ((i + 1) % TILE) / 3;
    let mut expanded = Vec::with_capacity(lum.len());
    let mut kernel = vec![0.0; lum.len()];
    let mut ring = Vec::new();
    let mut local = Vec::new();
    let mut taper = Vec::with_capacity(lum.len());
    let mut frequency = Vec::with_capacity(lum.len());
    for i in 0..lum.len() {
        let (x, y) = (i % TILE, i / TILE);
        expanded.push(weights[bin(y) * PATCH + bin(x)]);
        let d = (x as f64 - 48.0).hypot(y as f64 - 48.0);
        if d > spot.r + 5.0 && d < 36.0 {
            ring.push(i);
        }
        if d > spot.r * 0.86 + 2.0 && d < spot.r + 9.0 {
            local.push(i);
        }
        taper.push(ramp((47.0 - d) / 7.0));
        frequency.push((x.min(TILE - x) as f64).hypot(y.min(TILE - y) as f64) / TILE as f64);
    }
    let mut precision = wrap_gaussian(&expanded, 1.0);
    precision[0] = 0.0;
    // Place the profile centre at zero lag (ifftshift after zero padding).
    let shift = |i: usize| (TILE + i - PATCH / 2) % TILE;
    for (i, &s) in spot.shape.iter().enumerate() {
        kernel[shift(i / PATCH) * TILE + shift(i % PATCH)] = s;
    }
    let background = |a: &[f64]| ring.iter().map(|&i| a[i]).collect::<Vec<_>>();
    let baseline = median(&background(lum));
    for (v, &z) in taper.iter_mut().zip(lum) {
        *v *= z - baseline;
    }
    let profile = fft(&kernel);
    let data = fft(&taper);
    let matched = |band: fn(f64) -> f64| {
        let mut norm = 0.0;
        let mut spectrum = Vec::with_capacity(lum.len());
        for i in 0..lum.len() {
            let h = profile[i].conj() * precision[i] * band(frequency[i]);
            norm += (h * profile[i]).re;
            spectrum.push(h * data[i]);
        }
        let scale = (norm / lum.len() as f64).max(1e-7);
        let mut field = ifft(&spectrum);
        for v in &mut field {
            *v /= scale;
        }
        let bg = background(&field);
        let center = spot.fit.amplitude.signum() * (field[(TILE + 1) * (TILE / 2)] - median(&bg));
        (center, bg, field)
    };
    let (center, bg, field) = matched(|_| 1.0);
    let sigma = (0.72 * robust(&bg) + 0.28 * std(&bg)).max(0.004);
    let mut nearby: Vec<_> = local.iter().map(|&i| field[i]).collect();
    let here = robust(&nearby).max(0.004);
    for v in &mut nearby {
        *v = v.abs();
    }
    let (low, low_bg, _) = matched(|k| (-(k / 0.16).powi(2)).exp());
    let (high, high_bg, _) = matched(|k| 1.0 - (-(k / 0.19).powi(2)).exp());
    let uncertainty = robust(&low_bg).max(0.003).hypot(robust(&high_bg).max(0.003));
    Some(Evidence {
        contrast: center / (0.55 * sigma + 0.45 * here),
        noise: sigma + here,
        agreement_error: (low - high).abs() / (0.012 + 0.25 * center.abs() + uncertainty),
        sidelobe: percentile(&nearby, 94.0) / center.abs().max(0.025),
        roughness: roughness(spot, &middle(lum))?,
    })
}

// Keep strong repairs, but use only optical compensation for faint marks
// whose contrast is supported by both frequency bands.
fn mix(spot: &Spot, f: &Features, e: &Evidence, trust: f64) -> (f64, f64) {
    let fit = &spot.fit;
    let amplitude = fit.amplitude.abs();
    let confidence = (e.contrast - 2.6) / 2.5 + 0.75 * (fit.coverage - 0.83)
        - 0.70 * (e.sidelobe - 0.45).max(0.0)
        - 2.0 * (f.chroma - 0.12).max(0.0)
        - (e.agreement_error - 0.32).max(0.0)
        - 1.9 * (fit.reach - 0.74).max(0.0)
        - 1.7 * (f.context - 0.53).max(0.0);
    let structure = ramp((f.sharpness - 0.31) / 0.12)
        * ramp((0.78 - spot.size()) / 0.17)
        * ramp((1.2 - fit.reach) / 0.29);
    let consistency = ramp((0.064 - 0.5 * e.noise) / 0.033)
        * ramp((0.165 - e.roughness) / 0.098)
        * ramp((0.32 - f.chroma) / 0.15)
        * ramp((2.3 - f.side) / 1.08);
    let gain = ramp((confidence - 0.15) * 1.35) * structure * consistency;
    let faint = ramp((0.44 - amplitude) / 0.19) * ramp((5.5 - fit.snr) / 1.9);
    let risk = ramp((f.side - 0.68) / 0.57) * ramp((e.noise - 0.15) / 0.10);
    let supported = ramp((e.contrast - 4.0) / 1.75)
        * ramp((fit.snr - 2.55) / 0.95)
        * ramp((fit.coverage - 0.80) / 0.17)
        * trust;
    let transition = faint.max(ramp((0.18 - amplitude) / 0.08)) * (1.0 - supported * (1.0 - gain));
    let prior = (1.0 - transition) * (1.0 - risk);
    let optical = transition * gain;
    let accept = ramp((prior * trust + optical - 0.12) / 0.20);
    (prior * accept, optical * accept)
}

fn reconstruction_mix(spot: &Spot, lum: &[f64], field: &[f64]) -> f64 {
    let visible: Vec<_> = middle(lum).iter().zip(field).map(|(z, t)| z - t).collect();
    let smooth = gaussian(&visible, 0.8);
    let residual: Vec<_> =
        spot.region(|d, _| d <= spot.r).iter().map(|&i| (visible[i] - smooth[i]).abs()).collect();
    let fit = &spot.fit;
    let tail = percentile(&residual, 90.0) / (fit.noise + 0.009);
    let reliable = ramp((fit.snr - 5.0) / 10.0);
    let broad = ramp((spot.size() - 0.48) / 0.18);
    ramp((0.07 - fit.spread) / 0.05)
        .max(ramp((tail - 1.85) / 1.6) * reliable)
        .max(ramp((fit.amplitude.abs() - 0.64) / 0.32) * broad)
        .max(broad * reliable)
        * ramp((fit.snr - 2.0) / 2.2)
}

// The level-one render tests activity in density space before round-tripping
// through the separation. The transmission floor can change a restored channel.
fn raw_delta(source: [f64; 3], correction: [f64; 3], full: [f64; 3], alpha: f64, strength: f64) -> [f64; 3] {
    let rendered = array::from_fn(|c| {
        let infill = full[c] - source[c];
        source[c] + (correction[c] * (1.0 - alpha) * strength + infill * alpha)
    });
    if !changed(array::from_fn(|c| rendered[c] - source[c])) {
        return [0.0; 3];
    }
    let clipped = encode(decode(rendered));
    array::from_fn(|c| clipped[c] - source[c])
}

pub(super) fn repair(
    tile: &[Vec<f64>; 3],
    r: f64,
    peak: f64,
    allow: &[bool],
) -> Option<Vec<(usize, [f64; 3])>> {
    if tile.iter().any(|p| p.len() != TILE * TILE || p.iter().any(|v| !v.is_finite()))
        || allow.len() != PATCH * PATCH
        || !(2.25..=11.75).contains(&r)
        || !peak.is_finite()
    {
        return None;
    }
    // A later contrast proposal can rescue a mark even if every initial
    // correction is zero. Keep the entire writable intersection until then.
    let distance: Vec<_> = (0..PATCH * PATCH)
        .map(|i| {
            let (x, y) = xy(i);
            x.hypot(y)
        })
        .collect();
    let mut previous: Vec<_> =
        (0..allow.len()).filter(|&i| allow[i] && distance[i] <= r).map(|i| (i, [0.0; 3])).collect();
    if previous.is_empty() {
        return Some(previous);
    }
    let lum: Vec<_> = tile[0].iter().copied().map(density).collect();
    let weights = spectral(&lum);
    let bank = library(r);
    let fit = contour::measure(&lum, r, &weights, &bank)?;
    let spot =
        Spot { shape: fit.template.iter().map(|t| ramp(t / fit.amplitude)).collect(), distance, fit, r };
    let mut z: Planes = array::from_fn(|_| Vec::with_capacity(lum.len()));
    for i in 0..lum.len() {
        for (plane, value) in z.iter_mut().zip(encode(sample(tile, i))) {
            plane.push(value);
        }
    }
    let patch: Planes = array::from_fn(|c| middle(&z[c]));
    let neutral: Vec<_> = (0..PATCH * PATCH).map(|i| mean(&sample(&patch, i))).collect();
    let features = features(&spot, &weights, &patch, &neutral);
    let (trust, boost) = strength(&spot, &features, peak);
    let evidence = evidence(&spot, &lum, &weights)?;
    let (prior, optical) = mix(&spot, &features, &evidence, trust);
    let fit = &spot.fit;
    if prior * trust > 0.0 || optical > 0.0 {
        let field = spot.optical_field(&weights)?;
        let offsets = array::from_fn(|c| patch[c].iter().zip(&neutral).map(|(z, m)| z - m).collect());
        let color = response(&field, &weights, &offsets)
            .map(|v| 1.0 + v.clamp(-0.38, 0.38) * ramp((fit.snr - 3.0) / 7.0));
        let mix = reconstruction_mix(&spot, &lum, &field);
        let full = (mix * prior * trust * (1.0 - boost) > 0.0)
            .then(|| reconstruct::predict(&z, r, fit.amplitude.signum()));
        let likely = ramp((fit.snr - 9.0) / 9.0);
        let strength = ((fit.snr - 2.0) / 5.0).clamp(0.16, 1.0);
        for &mut (i, ref mut delta) in &mut previous {
            let source = sample(&patch, i);
            let correction = array::from_fn(|c| (source[c] - color[c] * field[i]) - source[c]);
            let alpha = mix * (likely + (1.0 - likely) * ramp(spot.shape[i] * 8.0));
            let infill = full.as_ref().map_or(source, |p| sample(p, i));
            let raw = raw_delta(source, correction, infill, alpha, strength);
            *delta = array::from_fn(|c| {
                let blended = trust * ((1.0 - boost) * raw[c] + boost * correction[c]);
                prior * blended + optical * correction[c]
            });
        }
    }
    let active = previous.iter().any(|&(_, delta)| changed(delta));
    let proposal = contrast::proposal(&z, r, &bank)?;
    let (keep, apply) = proposal.combine(fit.amplitude, evidence.contrast, fit.snr, active);
    let mut writes = Vec::new();
    for (i, prev) in previous {
        let delta = prev.map(|v| keep * v - apply * proposal.field[i]);
        if changed(delta) {
            let pixel = decode(array::from_fn(|c| patch[c][i] + delta[c]));
            if !pixel.iter().all(|v| v.is_finite()) {
                return None;
            }
            writes.push((i, pixel));
        }
    }
    Some(writes)
}
