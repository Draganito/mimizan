//! Frozen 25B click alignment and 24B reconstruction on 63×63 sRGB patches.

use super::{components, gauss, maximum, mean, quantize, ramp, Fields, Rgb};
use std::array::from_fn;

const SIDE: usize = 63;
const LEN: usize = SIDE * SIDE;

fn patch<T>(f: impl FnMut(usize) -> T) -> Vec<T> {
    (0..LEN).map(f).collect()
}

fn xy(i: usize) -> (i32, i32) {
    ((i % SIDE) as i32 - 31, (i / SIDE) as i32 - 31)
}

fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

fn light([r, g, b]: Rgb) -> f64 {
    (r + 2.0 * g + b) * 0.25
}

fn prediction(fields: &Fields) -> (Vec<f64>, Vec<Rgb>) {
    fields[0]
        .iter()
        .zip(&fields[1])
        .map(|(a, b)| {
            let blend = |c: usize| 0.4 * a[c] + 0.6 * b[c];
            (blend(0), from_fn(|c| blend(c + 1)))
        })
        .unzip()
}

// The frozen chooser accepts only the higher-threshold connected components.
// Every member already exceeds the chooser's probability floor of 0.42.
fn candidate(group: &[usize], amplitude: &[f64], peaks: &[f64]) -> Option<(i32, i32, f64)> {
    if group.len() < 2 {
        return None;
    }
    let mut near = false;
    let (mut xmin, mut xmax, mut ymin, mut ymax) = (31, -31, 31, -31);
    let (mut sx, mut sy, mut total) = (0.0, 0.0, 0.0);
    let (mut peak, mut strongest) = (0.0_f64, 0.0_f64);
    for &i in group {
        let (x, y) = xy(i);
        let d2 = x * x + y * y;
        if d2 > 18 * 18 {
            return None;
        }
        near |= d2 <= 7 * 7;
        xmin = xmin.min(x);
        xmax = xmax.max(x);
        ymin = ymin.min(y);
        ymax = ymax.max(y);
        let w = amplitude[i].powf(0.6);
        sx += x as f64 * w;
        sy += y as f64 * w;
        total += w;
        peak = peak.max(peaks[i]);
        strongest = strongest.max(amplitude[i]);
    }
    if !near || (xmax - xmin).max(ymax - ymin) > 22 {
        return None;
    }
    // Bias exact half-pixel ties toward the smaller coordinate, including negatives.
    let center = |lo: i32, hi: i32, sum: f64| {
        (0.6 * (lo + hi) as f64 * 0.5 + 0.4 * sum / total + 0.49999).floor() as i32
    };
    Some((center(xmin, xmax, sx), center(ymin, ymax, sy), peak + 0.25 * strongest))
}

/// Return the reconstruction offset (dx, dy) relative to the original click.
pub(super) fn anchor(raw: &[Rgb], fields: &Fields, r: usize) -> (i32, i32) {
    let (logits, rec) = prediction(fields);
    let luma = patch(|i| light(raw[i]));
    let low = gauss(&luma, 0.9);
    let dev = gauss(&patch(|i| (luma[i] - low[i]).abs().min(20.0)), 2.0);
    let mut polarity = vec![0; LEN];
    let amplitude = patch(|i| {
        let p = sigmoid(1.9 * (logits[i] + 0.75));
        // Alignment uses the unbounded prediction, unlike reconstruction.
        let step = luma[i] - light(rec[i]);
        let residual = step.abs();
        let strength = residual / (dev[i] + 4.0);
        if p > 0.72 && residual > 13.0 && strength > 1.15 {
            polarity[i] = if step > 0.0 { 1 } else { -1 };
        }
        p.powf(1.5) * residual.powf(0.65) * strength.min(5.0).powf(0.35)
    });
    let peaks = gauss(&amplitude, 1.05);
    let allowed = (0.48 * r as f64).min(3.25);
    let mut best = (0.0, 0.0, 0, 0);
    for sign in [-1, 1] {
        for group in components(&patch(|i| polarity[i] == sign)) {
            let Some((x, y, score)) = candidate(&group, &amplitude, &peaks) else {
                continue;
            };
            let d2 = (x * x + y * y) as f64;
            if d2 > allowed * allowed || score < 6.0 {
                continue;
            }
            let cost = score.powf(0.6) / (1.0 + 0.049 * d2);
            let key = (cost, score, -y, -x);
            if key > best {
                best = key;
            }
        }
    }
    (-best.3, -best.2)
}

fn difference(a: Rgb, b: Rgb) -> Rgb {
    from_fn(|c| a[c] - b[c])
}

fn power([r, g, b]: Rgb) -> f64 {
    (r * r + g * g + b * b) / 3.0
}

fn rms(power: f64) -> f64 {
    power.max(0.01).sqrt()
}

fn local_rms(size: usize, sample: impl Fn(usize) -> Rgb) -> Vec<f64> {
    mean(&patch(|i| power(sample(i))), size).into_iter().map(rms).collect()
}

fn high_pass(src: &[Rgb]) -> Vec<Rgb> {
    let mut high = src.to_vec();
    for c in 0..3 {
        let low = mean(&patch(|i| src[i][c]), 5);
        for (pixel, value) in high.iter_mut().zip(low) {
            pixel[c] -= value;
        }
    }
    high
}

fn noise(raw: &[Rgb], logits: &[f64]) -> Vec<f64> {
    // Estimate the grain floor from pixels unlikely to be damaged.
    let good = patch(|i| sigmoid(-logits[i] - 1.0));
    let high = high_pass(raw);
    let energy = mean(&patch(|i| good[i] * rms(power(high[i]))), 9);
    let mass = mean(&good, 9);
    patch(|i| (energy[i] / mass[i].max(0.15)).clamp(1.0, 35.0))
}

/// 24B (mode 6): refine the 22A prior and restore missing detail from the
/// release repair. This taper belongs to the reconstruction's own center.
pub(super) fn render(raw: &[Rgb], release: &[Rgb], prior: &[Rgb], fields: &Fields, r: usize) -> Vec<Rgb> {
    let (logits, mut rec) = prediction(fields);
    for pixel in &mut rec {
        *pixel = pixel.map(|v| v.clamp(0.0, 255.0));
    }
    let sigma = noise(raw, &logits);
    let seed = maximum(&logits, 5);
    let disagreement = local_rms(3, |i| from_fn(|c| fields[0][i][c + 1] - fields[1][i][c + 1]));
    let cover = patch(|i| {
        let (x, y) = xy(i);
        (r as f64 - (x as f64).hypot(y as f64)).clamp(0.0, 1.0)
    });

    // Project the remaining error onto the predicted correction direction.
    let weight = patch(|i| {
        let step = difference(rec[i], raw[i]);
        let magnitude = rms(power(step));
        let residual =
            (0..3).map(|c| (rec[i][c] - prior[i][c]) * (step[c] / (magnitude + 0.1))).sum::<f64>() / 3.0;
        let evidence = (residual / (sigma[i] + 1.5)).clamp(-5.0, 10.0);
        let left = residual / (magnitude + 0.3);
        let active = ramp(evidence - 0.18, 0.0, 1.25) * ramp(left, 0.06, 0.75);
        let mask = sigmoid((logits[i] + 0.85) * 1.9) * sigmoid((seed[i] + 0.85 - 0.7) * 2.5);
        mask * (0.42 + 0.58 * active)
    });
    let repaired = patch(|i| {
        let guard = 1.0 - 0.75 * ramp(disagreement[i] / (sigma[i] + 1.3), 0.65, 2.4);
        from_fn(|c| {
            let old = release[i][c];
            let target = old + (rec[i][c] - old) * guard * 0.65;
            prior[i][c] + (target - prior[i][c]) * weight[i] * cover[i] * 0.95
        })
    });

    // Mode 6 uses the release high-pass both to estimate and to fill the
    // energy gap. Never use the original defect itself as a detail donor.
    let high = high_pass(&repaired);
    let energy = local_rms(5, |i| high[i]);
    let detail = high_pass(release);
    let native = local_rms(5, |i| detail[i]);
    let support = mean(&weight, 3);
    let mono = raw.iter().all(|p| p[0] == p[1] && p[0] == p[2]);
    patch(|i| {
        let desired = (sigma[i] * 1.23).min((native[i] * sigma[i]).sqrt() * 1.1);
        let gap = (desired * desired - energy[i] * energy[i]).max(0.0).sqrt();
        let gain = (gap / (native[i] + 0.25)).clamp(0.0, 1.65);
        let adjust = ramp(weight[i].max(support[i]), 0.03, 0.60) * cover[i] * 0.8 * gain;
        let rgb: Rgb = from_fn(|c| repaired[i][c] + adjust * detail[i][c]);
        if mono {
            quantize([rgb.iter().sum::<f64>() / 3.0; 3])
        } else {
            quantize(rgb)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> usize {
        (y + 31) as usize * SIDE + (x + 31) as usize
    }

    #[test]
    fn anchor_separates_signs_and_limits_shift_by_radius() {
        let raw = vec![[128.0; 3]; LEN];
        let mut fields = from_fn(|_| vec![[4.0, 128.0, 128.0, 128.0]; LEN]);
        for field in &mut fields {
            field[at(2, -1)] = [4.0, 28.0, 28.0, 28.0];
            field[at(3, -1)] = [4.0, 228.0, 228.0, 228.0];
        }
        // Opposite singletons cannot form one component.
        assert_eq!(anchor(&raw, &fields, 10), (0, 0));
        for field in &mut fields {
            field[at(3, 0)] = field[at(2, -1)];
        }
        // A diagonal pair centered on (2.5, -0.5) rounds down on both axes.
        assert_eq!(anchor(&raw, &fields, 10), (2, -1));
        assert_eq!(anchor(&raw, &fields, 4), (0, 0));
    }

    #[test]
    fn matches_24b_texture_and_taper() {
        let texture = |i: usize| (i * 31 % 17) as f64 - 8.0;
        let raw = patch(|i| [160.0, 120.0, 110.0].map(|v| v + texture(i)));
        let mut release = raw.clone();
        let mut prior = raw.clone();
        for i in 0..LEN {
            let (x, y) = xy(i);
            if x * x + y * y < 64 {
                release[i] = [115.0, 102.0, 99.0].map(|v| v + texture(i));
                prior[i] = [131.0, 111.0, 104.0];
            }
        }
        let fields = [vec![[0.25, 104.0, 103.0, 107.0]; LEN], vec![[-1.0, 114.0, 100.0, 94.0]; LEN]];
        let out = render(&raw, &release, &prior, &fields, 8);
        // uint16 reference samples from method24.render, allowing one code
        // value for the difference between NumPy float32 and Rust f64.
        for (x, y, expected) in [
            (0, 0, [33509, 28636, 26975]),
            (2, 3, [32693, 27862, 26222]),
            (-2, 2, [32434, 27615, 25982]),
            (7, -3, [33328, 28311, 26576]),
        ] {
            for (v, code) in out[at(x, y)].iter().zip(expected) {
                assert!((v * 257.0 - code as f64).abs() <= 1.000001);
            }
        }
        assert_eq!(out[at(0, 8)], raw[at(0, 8)]);
    }

    #[test]
    fn monochrome_stays_neutral_despite_colored_predictions() {
        let raw = vec![[160.0; 3]; LEN];
        let fields = from_fn(|_| vec![[4.0, 40.0, 60.0, 80.0]; LEN]);
        let out = render(&raw, &raw, &raw, &fields, 9);
        assert!(out[at(0, 0)][0] < 160.0);
        assert!(out.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
    }
}
