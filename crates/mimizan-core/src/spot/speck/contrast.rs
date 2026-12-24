//! Fit a neutral change in log transmission against the local RGB noise spectrum.

use super::math::*;
use std::array;
use std::f64::consts::{PI, TAU};

const SIDE: usize = 32;
const AREA: usize = SIDE * SIDE;
const TILE: usize = 96;

pub(super) struct Proposal {
    pub(super) field: Vec<f64>,
    amplitude: f64,
    snr: f64,
    norm: f64,
    size: f64,
    stretch: f64,
    offset: f64,
    noise: f64,
    color: f64,
    low: f64,
    high: f64,
    closure: f64,
    spread: f64,
}

struct Gate {
    weight: f64,
    gain: f64,
}

impl Proposal {
    fn gate(&self) -> Gate {
        let scale = self.amplitude.abs() + 0.01;
        let mut quality = (self.snr - 3.0) / 2.4 + 0.26;
        quality += 0.24 * ramp((self.norm - 34.0) / 15.0);
        quality -= 1.4 * (0.92 - self.closure).max(0.0);
        quality -= 1.7 * (self.noise / scale - 0.34).max(0.0);
        quality -= 2.7 * (self.color / scale - 0.13).max(0.0);
        quality -= 0.88 * ((self.low - self.high).abs() / scale - 0.22).max(0.0);
        quality -= 1.7 * (self.size - 0.50).max(0.0) + 0.80 * (self.offset - 0.29).max(0.0);
        if self.stretch < 0.48 {
            quality -= 0.36;
        }
        quality *= ramp((0.14 - self.noise) / 0.075);
        quality *= ramp((0.31 - self.spread) / 0.17);
        quality *= ramp((0.83 - self.size) / 0.19);
        Gate { weight: ramp((quality - 0.13) / 0.66), gain: ramp(0.52 + quality * 0.39) }
    }

    /// Multipliers for the previous correction and this proposal, respectively.
    pub(super) fn combine(&self, prev_amp: f64, prev_snr: f64, prev_score: f64, active: bool) -> (f64, f64) {
        let Gate { weight, gain } = self.gate();
        let agreement = self.amplitude * prev_amp > 0.0;
        let original = ramp((prev_snr - 4.1) / 2.9) * ramp((prev_score - 3.8) / 2.7);
        let clean = ramp((0.078 - self.noise) / 0.04) * ramp((0.33 - self.amplitude.abs()) / 0.17);
        let rescue = clean * ramp((self.norm - 23.0) / 15.0) * ramp((weight - 0.10) / 0.34);
        let mut share = ramp(weight * 1.15) * if active { 1.0 } else { rescue };
        share *= 1.0 - 0.88 * original;
        let keep = if agreement { 1.0 } else { original };
        let accept = if agreement { 1.0 } else { ramp((self.snr - 5.6) / 2.5) };
        let a = if active { keep * (1.0 - share) } else { 0.0 };
        let b = accept * share * (0.25 + 0.75 * gain);
        (a, if b < 0.11 { 0.0 } else { b })
    }
}

/// Windowed spectra from the outer two rows/columns of the 9x9 patch grid.
/// Clip each patch's power per frequency, preserving relative RGB amplitudes.
fn background(z: &[Vec<f64>; 3]) -> Vec<[Vec<C>; 3]> {
    let window = hann();
    let sum = window.iter().sum::<f64>();
    let norm = window.iter().map(|v| v * v).sum::<f64>().sqrt();
    let mut patches = Vec::with_capacity(56);
    for y in (0..=TILE - SIDE).step_by(8) {
        for x in (0..=TILE - SIDE).step_by(8) {
            if x.abs_diff(32).max(y.abs_diff(32)) < 24 {
                continue;
            }
            patches.push(z.each_ref().map(|plane| {
                let mut patch: Vec<_> =
                    (0..AREA).map(|i| plane[(y + i / SIDE) * TILE + x + i % SIDE]).collect();
                let center = patch.iter().zip(&window).map(|(v, w)| v * w).sum::<f64>() / sum;
                for (v, w) in patch.iter_mut().zip(&window) {
                    *v = (*v - center) * w;
                }
                let mut spectrum = fft(&patch);
                for v in &mut spectrum {
                    *v /= norm;
                }
                spectrum
            }));
        }
    }
    let mut power = vec![0.0; patches.len()];
    for i in 0..AREA {
        for (p, patch) in power.iter_mut().zip(&patches) {
            *p = patch.iter().map(|f| f[i].norm_sqr()).sum::<f64>() / 3.0;
        }
        let limit = 4.0 * median(&power) + 0.00002;
        for (p, patch) in power.iter().zip(&mut patches) {
            let scale = (limit / p.max(1e-12)).min(1.0).sqrt();
            for f in patch {
                f[i] *= scale;
            }
        }
    }
    patches
}

fn precision(z: &[Vec<f64>; 3], k: &[f64]) -> Option<Vec<[f64; 3]>> {
    let patches = background(z);
    let mut covariance = vec![[[0.0; 3]; 3]; AREA];
    for c in 0..3 {
        for d in 0..=c {
            let mut power = vec![0.0; AREA];
            for patch in &patches {
                for (i, v) in power.iter_mut().enumerate() {
                    *v += (patch[c][i] * patch[d][i].conj()).re;
                }
            }
            for v in &mut power {
                *v /= patches.len() as f64;
            }
            for (matrix, v) in covariance.iter_mut().zip(wrap_gaussian(&power, 0.80)) {
                matrix[c][d] = v;
                matrix[d][c] = v;
            }
        }
    }
    let base: Vec<_> = covariance.iter().map(|m| m.iter().flatten().sum::<f64>() / 9.0).collect();
    let tail: Vec<_> = (0..AREA).filter(|&i| k[i] > 0.27).map(|i| base[i]).collect();
    let floor = (0.21 * median(&tail)).max(0.000001);
    let mono = z[0] == z[1] && z[0] == z[2];
    // Leave DC at zero. Smooth neutral power couples all channels; only the
    // independent noise floor belongs exclusively on the diagonal.
    let mut weights = vec![[0.0; 3]; AREA];
    for i in 1..AREA {
        let smooth = 0.0000015 / (k[i] * k[i] + 0.002).powf(1.35);
        let high = (-((k[i] - 0.41).max(0.0) / 0.077).powi(2)).exp();
        let noise = floor * 1.8 + 0.022 * base[i] + 0.24 * smooth;
        if mono {
            weights[i] = [high / (base[i] + smooth + noise / 3.0) / 3.0; 3];
        } else {
            let mut matrix = covariance[i];
            for (c, row) in matrix.iter_mut().enumerate() {
                row[c] += noise;
                for v in row {
                    *v += smooth;
                }
            }
            let rgb = solve(matrix.into_iter().flatten().collect(), vec![1.0; 3])?;
            weights[i] = array::from_fn(|c| rgb[c] * high);
        }
    }
    Some(weights)
}

struct Fit<'a> {
    profile: &'a Profile,
    shift: usize,
    offset: f64,
    amplitude: f64,
    snr: f64,
    norm: f64,
}

fn best_fit<'a>(bank: &'a [Profile], r: f64, signal: &[C], w: &[f64]) -> Option<Fit<'a>> {
    let offsets: Vec<_> = (0..AREA)
        .filter_map(|i| {
            let (x, y) = freq(i);
            let d = x.hypot(y);
            (d < 0.72 * r).then_some((i, d / r))
        })
        .collect();
    let mut best = None;
    let mut best_score = f64::NEG_INFINITY;
    let mut product = vec![C::default(); AREA];
    for profile in bank {
        let mut power = 0.0;
        for (i, &f) in profile.spectrum.iter().enumerate() {
            power += f.norm_sqr() * w[i];
            product[i] = signal[i] * f.conj();
        }
        let norm = (power / AREA as f64).sqrt();
        if norm <= 0.0 || !norm.is_finite() {
            continue;
        }
        let response = ifft(&product);
        let major = profile.radius / r;
        for &(shift, offset) in &offsets {
            let reliability = (-1.5 * offset.powi(2)
                - 3.0 * (offset + major - 0.96).max(0.0)
                - 2.5 * (major - 0.65).max(0.0))
            .exp();
            let raw = response[shift] / norm;
            let score = raw.abs() * reliability;
            if score > best_score {
                best_score = score;
                best = Some(Fit { profile, shift, offset, amplitude: raw / norm, snr: raw.abs(), norm });
            }
        }
    }
    best
}

/// Fraction of populated sectors in which the core-to-rim change has the
/// expected sign and magnitude. A straight edge usually fails this check.
fn closure(fit: &Fit<'_>, shape: &[f64], lum: &[f64], rr: &[f64], r: f64) -> f64 {
    const SECTORS: usize = 12;
    if fit.amplitude == 0.0 {
        return 0.0;
    }
    let (dx, dy) = freq(fit.shift);
    let peak = shape.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut inner = [0.0; SECTORS];
    let mut outer = [0.0; SECTORS];
    let mut ni = [0; SECTORS];
    let mut no = [0; SECTORS];
    for i in 0..AREA {
        let (x, y) = xy(i);
        let angle = (y - dy).atan2(x - dx);
        let s = (((angle + PI) * SECTORS as f64 / TAU).floor() as usize) % SECTORS;
        if shape[i] > 0.52 * peak {
            inner[s] += lum[i];
            ni[s] += 1;
        } else if shape[i] < 0.18 * peak && shape[i] > 0.006 * peak && rr[i] <= r + 2.0 {
            outer[s] += lum[i];
            no[s] += 1;
        }
    }
    let mut good = 0;
    let mut covered = 0;
    for s in 0..SECTORS {
        if ni[s] > 0 && no[s] > 0 {
            good += 1;
            let delta = inner[s] / ni[s] as f64 - outer[s] / no[s] as f64;
            if delta * fit.amplitude.signum() > 0.12 * fit.amplitude.abs() {
                covered += 1;
            }
        }
    }
    covered as f64 / good.max(1) as f64
}

/// `z` contains three 96x96 planes of -ln(RGB), already encoded by the caller.
pub(super) fn proposal(z: &[Vec<f64>; 3], r: f64, bank: &[Profile]) -> Option<Proposal> {
    if !r.is_finite()
        || r <= 0.0
        || bank.is_empty()
        || z.iter().any(|p| p.len() != TILE * TILE || p.iter().any(|v| !v.is_finite()))
        || bank.iter().any(|p| p.spectrum.len() != AREA)
    {
        return None;
    }
    let rr: Vec<_> = (0..AREA)
        .map(|i| {
            let (x, y) = xy(i);
            x.hypot(y)
        })
        .collect();
    let ring: Vec<_> = (0..AREA).filter(|&i| rr[i] > r + 0.5 && rr[i] < r + 4.0).collect();
    if ring.is_empty() {
        return None;
    }
    let k: Vec<_> = (0..AREA)
        .map(|i| {
            let (x, y) = freq(i);
            x.hypot(y) / SIDE as f64
        })
        .collect();
    let weights = precision(z, &k)?;
    let w: Vec<f64> = weights.iter().map(|v| v.iter().sum()).collect();
    let center = z.each_ref().map(|p| middle(p));
    let taper: Vec<_> = rr.iter().map(|d| ramp((15.8 - d) / (14.0 - r).max(1.0))).collect();
    let spectra = center.each_ref().map(|p| {
        let level = median(&ring.iter().map(|&i| p[i]).collect::<Vec<_>>());
        let patch: Vec<_> = (0..AREA).map(|i| (p[i] - level) * taper[i]).collect();
        fft(&patch)
    });
    let signal: Vec<C> = (0..AREA).map(|i| (0..3).map(|c| spectra[c][i] * weights[i][c]).sum()).collect();
    let fit = best_fit(bank, r, &signal, &w)?;
    let kernel = &fit.profile.spectrum;
    let norm2 = fit.norm.powi(2);
    let sign = if fit.amplitude == 0.0 { 0.0 } else { fit.amplitude.signum() };

    // Evaluate this same profile in the surrounding ring. The checkerboard
    // moves the zero-shift response to the centre of the image.
    let matched: Vec<_> = (0..AREA).map(|i| kernel[i].conj() * signal[i]).collect();
    let centered: Vec<_> = (0..AREA)
        .map(|i| {
            let phase = if (i / SIDE + i % SIDE).is_multiple_of(2) { 1.0 } else { -1.0 };
            matched[i] * phase / norm2
        })
        .collect();
    let response = ifft(&centered);
    let noise = percentile(&ring.iter().map(|&i| response[i].abs()).collect::<Vec<_>>(), 90.0);
    let chroma = spectra.each_ref().map(|f| {
        let product: Vec<_> = (0..AREA).map(|i| f[i] * kernel[i].conj() * w[i]).collect();
        ifft(&product)[fit.shift] / norm2
    });
    let band = |filter: fn(f64) -> f64| {
        let mut power = 0.0;
        let mut product = Vec::with_capacity(AREA);
        for i in 0..AREA {
            let q = filter(k[i]);
            power += q * kernel[i].norm_sqr() * w[i];
            product.push(matched[i] * q);
        }
        ifft(&product)[fit.shift] / (power / AREA as f64) * sign
    };
    let low = band(|k| (-(k / 0.145).powi(2)).exp());
    let high = band(|k| 1.0 - (-(k / 0.18).powi(2)).exp());

    let template = ifft(kernel);
    let shape: Vec<_> = (0..AREA)
        .map(|i| {
            let y = (i / SIDE + SIDE - fit.shift / SIDE) % SIDE;
            let x = (i % SIDE + SIDE - fit.shift % SIDE) % SIDE;
            template[y * SIDE + x]
        })
        .collect();
    let lum: Vec<_> = (0..AREA).map(|i| (center[0][i] + center[1][i] + center[2][i]) / 3.0).collect();
    let spread = robust(&ring.iter().map(|&i| lum[i]).collect::<Vec<_>>());
    let closure = closure(&fit, &shape, &lum, &rr, r);
    let field = (0..AREA)
        .map(|i| if rr[i] <= r { shape[i] * fit.amplitude * ramp((r + 0.5 - rr[i]) / 1.1) } else { 0.0 })
        .collect();
    Some(Proposal {
        field,
        amplitude: fit.amplitude,
        snr: fit.snr,
        norm: fit.norm,
        size: fit.profile.radius / r,
        stretch: fit.profile.ratio,
        offset: fit.offset,
        noise,
        color: std(&chroma),
        low,
        high,
        closure,
        spread,
    })
}
