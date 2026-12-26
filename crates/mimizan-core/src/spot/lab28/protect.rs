//! 28C fallback when the dual estimate agrees with the base. Both stages work
//! in unit sRGB, with a 16-bit round trip between recovery and protection.
use super::{blur, gauss, maximum, percentile, quantize, ramp, Rgb};
use std::{array::from_fn, f64::consts::PI};

const FULL: usize = 97;
const CROP: usize = 69;

fn full_index(i: usize) -> usize {
    let pad = (FULL - CROP) / 2;
    (i / CROP + pad) * FULL + i % CROP + pad
}

fn crop<T: Copy>(pixels: &[T]) -> Vec<T> {
    (0..CROP * CROP).map(|i| pixels[full_index(i)]).collect()
}

fn coords(i: usize, side: usize) -> (f64, f64) {
    let center = (side / 2) as f64;
    ((i % side) as f64 - center, (i / side) as f64 - center)
}

fn taper(distance: f64, width: f64) -> f64 {
    let t = ramp(1.0 - distance, 0.0, width);
    t * t * (3.0 - 2.0 * t)
}

fn lum(rgb: Rgb) -> f64 {
    (rgb[0] + 2.0 * rgb[1] + rgb[2]) * 0.25
}

fn power(rgb: Rgb) -> f64 {
    (rgb[0] * rgb[0] + rgb[1] * rgb[1] + rgb[2] * rgb[2]) / 3.0
}

fn detail(src: &[Rgb], sigma: f64) -> Vec<Rgb> {
    let mut high = blur(src, sigma);
    for (h, pixel) in high.iter_mut().zip(src) {
        *h = from_fn(|c| pixel[c] - h[c]);
    }
    high
}

fn local_rms(high: &[Rgb], sigma: f64) -> Vec<f64> {
    let energy: Vec<_> = high.iter().copied().map(power).collect();
    gauss(&energy, sigma).into_iter().map(f64::sqrt).collect()
}

fn stddev(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt()
}

fn collar(src: &[Rgb], high: &[Rgb], ring: &[usize]) -> (f64, f64) {
    let levels: Vec<_> = ring.iter().map(|&i| lum(src[i])).collect();
    let rough = (ring.iter().map(|&i| power(high[i])).sum::<f64>() / ring.len() as f64).sqrt();
    (stddev(&levels), rough)
}

// Preserve variance at the crossover between two uncorrelated textures.
fn merge(a: f64, b: f64, t: f64) -> f64 {
    (a * (1.0 - t) + b * t) / (1.0 - 1.6 * t * (1.0 - t)).sqrt()
}

fn recover(src: &[Rgb], old: &[Rgb], pred: &[[f64; 6]], delta: &[Rgb], d: &[f64], r: f64) -> Vec<Rgb> {
    let ring: Vec<_> = (0..d.len()).filter(|&i| d[i] > 1.05 && d[i] < 1.60).collect();
    let (span, rough) = collar(src, &detail(src, 1.1), &ring);
    let richness = ramp(span, 0.012, 0.06);
    let floor = rough.hypot(0.003);
    let alpha = gauss(&pred.iter().map(|p| p[3]).collect::<Vec<_>>(), 0.60);
    let combined: Vec<_> = pred.iter().zip(alpha).map(|(p, a)| p[4].max(a)).collect();
    let support = gauss(&maximum(&combined, 3), 0.60);
    let peak = (0..d.len()).filter(|&i| d[i] < 0.79).map(|i| support[i]).fold(0.0, f64::max);
    let strong = ramp(peak, 0.43, 0.75);
    let net: Vec<Rgb> = (0..d.len())
        .map(|i| {
            let amount = ramp(support[i], 0.025, 0.13);
            from_fn(|c| src[i][c] + delta[i][c] * amount)
        })
        .collect();
    let old_hi = detail(old, 1.28);
    let new_hi = detail(&net, 1.28);
    let noise = local_rms(&new_hi, 1.35);
    let diff: Vec<Rgb> = (0..d.len()).map(|i| from_fn(|c| src[i][c] - old[i][c])).collect();
    let density = local_rms(&diff, 0.92);

    // Full-patch filtering above; only the inner square enters protection.
    (0..CROP * CROP)
        .map(|j| {
            let i = full_index(j);
            let limit = (1.15 * floor / noise[i].max(0.00001)).min(1.0);
            let opaque = ramp(support[i], 0.21, 0.69);
            let coverage =
                ramp(density[i], 1.7 * floor, 4.35 * floor + 0.006).max(ramp(support[i], 0.033, 0.203));
            let m = ramp(support[i], 0.065, 0.345);
            let guard = ramp(support[i], 0.025, 0.21) * strong;
            let weight = taper(d[i], 1.35 / r);
            let pixel = from_fn(|c| {
                let (s, b, n) = (src[i][c], old[i][c], net[i][c]);
                let (a, h) = (new_hi[i][c], old_hi[i][c]);
                let z = b - h + merge(a * limit, h, opaque);
                let covered = s + (z - s) * coverage;
                let mut retained = n + (b - n) * m;
                retained += merge(a, h, m) - (a * (1.0 - m) + h * m);
                retained += (b - retained) * guard;
                let mixed = covered * (1.0 - richness) + retained * richness;
                (s + weight * (mixed - s)) * 255.0
            });
            quantize(pixel).map(|v| v / 255.0)
        })
        .collect()
}

// An edge crossing only a few sectors is poor evidence for boosting grain.
fn homogeneity(high: &[Rgb], ring: &[usize]) -> f64 {
    let mut sum = [0.0; 8];
    let mut count = [0usize; 8];
    for &i in ring {
        let (x, y) = coords(i, CROP);
        let sector = ((y.atan2(x) + PI) * 4.0 / PI).floor() as usize % 8;
        sum[sector] += power(high[i]);
        count[sector] += 1;
    }
    let log_energy: [f64; 8] = from_fn(|i| ((sum[i] / count[i].max(1) as f64).sqrt() + 0.00075).ln());
    1.0 - ramp(stddev(&log_energy), 0.13, 0.65)
}

pub(super) fn protect(raw: &[Rgb], base: &[Rgb], pred: &[[f64; 6]], r: usize, mono: bool) -> Vec<Rgb> {
    debug_assert!((7..=21).contains(&r));
    debug_assert_eq!(raw.len(), FULL * FULL);
    debug_assert_eq!(base.len(), raw.len());
    debug_assert_eq!(pred.len(), raw.len());
    let r = r as f64;
    let unit = |pixels: &[Rgb]| pixels.iter().map(|p| p.map(|v| v / 255.0)).collect::<Vec<_>>();
    let src = unit(raw);
    let base = unit(base);
    let d: Vec<_> = (0..raw.len())
        .map(|i| {
            let (x, y) = coords(i, FULL);
            x.hypot(y) / r
        })
        .collect();
    let delta: Vec<_> = pred
        .iter()
        .map(|p| if mono { [(p[0] + p[1] + p[2]) / 3.0; 3] } else { [p[0], p[1], p[2]] })
        .collect();
    let recovered = recover(&src, &base, pred, &delta, &d, r);
    let (src, base, d) = (crop(&src), crop(&base), crop(&d));
    let ring: Vec<_> = (0..d.len()).filter(|&i| d[i] > 1.06 && d[i] < 1.59).collect();
    let high = detail(&src, 1.25);
    let (span, rough) = collar(&src, &high, &ring);
    let burden: Vec<_> = (0..d.len())
        .map(|i| {
            let p = pred[full_index(i)];
            p[3].max(p[4])
        })
        .collect();
    let support = gauss(&maximum(&burden, 3), 0.52);
    let center: Vec<_> = (0..d.len()).filter(|&i| d[i] < 0.8).collect();
    let strong = percentile(&center.iter().map(|&i| support[i]).collect::<Vec<_>>(), 98.0);
    let change: Vec<_> = center.iter().map(|&i| lum(delta[full_index(i)]).abs()).collect();
    let disagreement: Vec<_> = center.iter().map(|&i| pred[full_index(i)][5]).collect();
    let amount = percentile(&change, 97.0);
    let uncertainty = percentile(&disagreement, 97.0) / (amount + 0.0008);
    let ratio = amount / (span + 0.006);
    let mut evidence =
        ramp(ratio, 0.46, 2.15).max(ramp(strong, 0.38, 0.72)).max(1.0 - ramp(uncertainty, 0.054, 0.165));
    evidence *= ramp(strong, 0.048, 0.22).max(ramp(ratio, 0.45, 1.65)).max(0.06);

    // Weak evidence permits only a bounded, common-mode adjustment.
    let permitted = ramp(ratio, 0.045, 0.50) * ramp(strong, 0.032, 0.11);
    let blend = ramp(evidence, 0.0, 0.84);
    let edge: Vec<_> = d.iter().map(|&v| taper(v, 1.3 / r)).collect();
    let mut z: Vec<Rgb> = (0..d.len())
        .map(|i| {
            let correction = lum(delta[full_index(i)]).clamp(-0.032, 0.032)
                * ramp(support[i], 0.014, 0.08)
                * edge[i]
                * permitted;
            from_fn(|c| {
                let weak = src[i][c] + correction;
                weak + (recovered[i][c] - weak) * blend
            })
        })
        .collect();

    // Suppress compact residues that exceed both donor and collar contrast.
    let base_hi = detail(&base, 1.25);
    let suppress = ramp(strong, 0.28, 0.64);
    if suppress > 0.0 {
        let local = local_rms(&detail(&z, 1.25), 1.15);
        let nearby = local_rms(&base_hi, 1.35);
        let floor = rough.hypot(0.0018);
        let expanded = maximum(&support, 5);
        for i in 0..d.len() {
            let extra = ramp(local[i] / (0.55 * floor + 0.55 * nearby[i]).max(0.001), 1.55, 3.1);
            let factor = suppress * edge[i] * extra * ramp(expanded[i], 0.033, 0.19);
            z[i] = from_fn(|c| z[i][c] + (base[i][c] - z[i][c]) * factor);
        }
    }

    // Restore grain on the suppressed result, with the same support weighting
    // for its energy and the donor's. Do not amplify ambiguous detail.
    let weights: Vec<_> = (0..d.len()).map(|i| ramp(support[i], 0.014, 0.145) * edge[i]).collect();
    let mask: Vec<_> = weights.iter().map(|w| w.powf(1.45)).collect();
    let mass = mask.iter().sum::<f64>();
    if mass >= 8.0 && evidence >= 0.25 {
        let h = detail(&z, 1.25);
        let energy = |pixels: &[Rgb]| {
            let sum = pixels.iter().zip(&mask).map(|(&p, w)| power(p) * w).sum::<f64>();
            (sum / mass + 1e-7).sqrt()
        };
        let reference = energy(&base_hi);
        let agree = (-1.7 * ((reference + 0.0004) / (rough + 0.0004)).ln().abs()).exp();
        let aim = (0.5 * reference.ln() + 0.5 * rough.max(0.00025).ln()).exp();
        let hom = homogeneity(&high, &ring);
        let scale = 1.35 * (0.12 + 0.57 * hom + 0.31 * agree) * ramp(evidence, 0.25, 0.85);
        let gain = ((aim / energy(&h) - 1.0) * scale).clamp(-0.59, 0.43);
        for i in 0..d.len() {
            z[i] = from_fn(|c| z[i][c] + h[i][c] * gain * weights[i]);
        }
    }

    let mut out = raw.to_vec();
    for (i, pixel) in z.into_iter().enumerate() {
        out[full_index(i)] = quantize(pixel.map(|v| v * 255.0));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python_repair_across_a_sharp_edge() {
        // uint16 sums from protect19.repair(raw, base, base, pred, 13, k).
        for (scale, mono, expected) in [
            (1.0, false, [319743221, 319710062, 319677275]),
            (0.55, true, [319833463, 319833660, 319834503]),
            (0.09, true, [318333073, 318333560, 318333197]),
        ] {
            let (mut raw, mut base, mut pred) = (Vec::new(), Vec::new(), Vec::new());
            for i in 0..FULL * FULL {
                let (x, y) = coords(i, FULL);
                let d2 = x * x + y * y;
                let edge = usize::from(x > 0.0);
                let dust = usize::from(d2 < 23.0);
                raw.push(from_fn(|c| {
                    (30000 + (i * 711 + c * 743) % 850 + edge * 7100 - dust * 15000) as f64 / 257.0
                }));
                base.push(from_fn(|c| (31300 + (i * 439 + c * 769) % 700 + edge * 6800) as f64 / 257.0));
                let change = (120.0 - d2).max(0.0) * scale;
                pred.push([
                    0.003 * change,
                    0.002 * change,
                    0.001 * change,
                    (80.0 - d2).max(0.0) / 100.0 * scale,
                    (48.0 - d2).max(0.0) / 85.0 * scale,
                    0.008,
                ]);
            }
            let result = protect(&raw, &base, &pred, 13, mono);
            let sums: [u64; 3] = from_fn(|c| result.iter().map(|p| (p[c] * 257.0).round() as u64).sum());
            assert_eq!(sums, expected);
        }
    }
}
