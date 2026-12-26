//! The two local RGB hypotheses in stack22, both starting from the same repair.

use super::{blur, components, gauss, maximum, percentile, quantize, ramp, Rgb};
use std::{array::from_fn, f64::consts::PI};

const SIDE: usize = 97;
const CENTER: usize = 48 * SIDE + 48;

pub(super) fn proposals(raw: &[Rgb], repaired: &[Rgb], r: usize) -> [Vec<Rgb>; 2] {
    let roi = window(CENTER, 49);
    let v: Vec<_> = roi.iter().map(|&i| raw[i]).collect();
    let mut result = [repaired.to_vec(), repaired.to_vec()];
    anchor(raw, &v, &mut result[0], r as f64);
    enrich(raw, &roi, &v, &mut result[1], r);
    result
}

fn window(center: usize, side: usize) -> Vec<usize> {
    let start = center - (side / 2) * (SIDE + 1);
    (0..side * side).map(|i| start + (i / side) * SIDE + i % side).collect()
}

fn xy(i: usize, side: usize) -> (f64, f64) {
    let mid = (side / 2) as f64;
    ((i % side) as f64 - mid, (i / side) as f64 - mid)
}

fn select(len: usize, test: impl Fn(usize) -> bool) -> Vec<usize> {
    (0..len).filter(|&i| test(i)).collect()
}

fn lum([r, g, b]: Rgb) -> f64 {
    0.25 * r + 0.5 * g + 0.25 * b
}

fn sub(a: Rgb, b: Rgb) -> Rgb {
    from_fn(|c| a[c] - b[c])
}

fn energy(a: Rgb) -> f64 {
    a.iter().map(|v| v * v).sum::<f64>()
}

fn hp(v: &[Rgb], sigma: f64) -> Vec<Rgb> {
    v.iter().zip(blur(v, sigma)).map(|(&a, b)| sub(a, b)).collect()
}

fn avg(points: &[usize], f: impl Fn(usize) -> f64) -> f64 {
    points.iter().copied().map(f).sum::<f64>() / points.len() as f64
}

fn rgb_rms(v: &[Rgb], points: &[usize]) -> f64 {
    (avg(points, |i| energy(v[i])) / 3.0).sqrt()
}

fn max_on(points: &[usize], f: impl Fn(usize) -> f64) -> f64 {
    points.iter().copied().map(f).fold(f64::NEG_INFINITY, f64::max)
}

fn quantile(points: &[usize], pct: f64, f: impl Fn(usize) -> f64) -> f64 {
    percentile(&points.iter().copied().map(f).collect::<Vec<_>>(), pct)
}

fn evaluate(beta: &[Rgb; 3], row: Rgb) -> Rgb {
    from_fn(|c| beta[0][c] + row[1] * beta[1][c] + row[2] * beta[2][c])
}

// The annulus spans both axes and all weights are positive. Solve the three
// weighted normal equations together, with the RGB right-hand sides attached.
fn solve(v: &[Rgb], design: &[Rgb], ring: &[usize], w2: impl Fn(usize) -> f64) -> [[f64; 3]; 3] {
    let mut a = [[0.0; 6]; 3];
    for &i in ring {
        let weight = w2(i);
        for (j, row) in a.iter_mut().enumerate() {
            let w = design[i][j] * weight;
            for k in 0..3 {
                row[k] += w * design[i][k];
                row[k + 3] += w * v[i][k];
            }
        }
    }
    for j in 0..3 {
        let pivot = a[j][j];
        let unit = a[j].map(|x| x / pivot);
        for (k, row) in a.iter_mut().enumerate() {
            if k == j {
                *row = unit;
            } else {
                let coeff = row[j];
                for (x, y) in row.iter_mut().zip(unit) {
                    *x -= coeff * y;
                }
            }
        }
    }
    a.map(|row| [row[3], row[4], row[5]])
}

fn plane(v: &[Rgb], ring: &[usize], scale: f64, anchored: bool) -> (Vec<Rgb>, f64) {
    let design: Vec<_> = (0..v.len())
        .map(|i| {
            let (x, y) = xy(i, v.len().isqrt());
            [1.0, x / scale, y / scale]
        })
        .collect();
    let mut beta = if anchored {
        let median = from_fn(|c| quantile(ring, 50.0, |i| v[i][c]));
        [median, [0.0; 3], [0.0; 3]]
    } else {
        solve(v, &design, ring, |_| 1.0)
    };
    let mut spread = 0.0;
    for _ in 0..if anchored { 4 } else { 3 } {
        let residual = |i: usize| lum(sub(v[i], evaluate(&beta, design[i])));
        let mad = quantile(ring, 50.0, |i| residual(i).abs());
        spread = if anchored { (1.483 * mad).max(1.15) } else { (1.48 * mad).max(0.8) };
        let width = if anchored { 2.6 } else { 1.7 } * spread;
        beta = solve(v, &design, ring, |i| {
            let w = 1.0 / (1.0 + (residual(i) / width).powi(2));
            if anchored {
                w * w
            } else {
                w
            }
        });
    }
    (design.into_iter().map(|row| evaluate(&beta, row)).collect(), spread)
}

#[derive(Clone, Copy)]
enum Search {
    Anchor { cx: f64, cy: f64, radius: f64 },
    Pinhole { r: f64 },
}

struct Donor {
    shift: isize,
    bias: Rgb,
    cost: f64,
}

impl Donor {
    fn sample(&self, raw: &[Rgb], index: usize) -> Rgb {
        sub(raw[index.checked_add_signed(self.shift).unwrap()], self.bias)
    }
}

// Compare context first, then reject shortlisted donors whose interior has
// the wrong grain power or contains a second outlier. Keep RGB phase intact.
fn donor(
    raw: &[Rgb],
    roi: &[usize],
    band: &[usize],
    target: &[usize],
    background: &[Rgb],
    sigma: f64,
    search: Search,
) -> Option<Donor> {
    let (limit, step, penalty, take) = match search {
        Search::Anchor { .. } => (22, 2, 0.09, 16),
        Search::Pinhole { r } => (46 - (r * 1.15).ceil() as isize, 3, 0.31, 18),
    };
    let mut choices = Vec::new();
    for dy in (-limit..=limit).step_by(step) {
        for dx in (-limit..=limit).step_by(step) {
            let (x, y) = (dx as f64, dy as f64);
            let valid = match search {
                Search::Anchor { cx, cy, radius } => {
                    x.hypot(y) > 2.0 * radius + 5.0 && (cx + x).abs() < 32.0 && (cy + y).abs() < 32.0
                }
                Search::Pinhole { r } => x.hypot(y) > 2.0 * r + 3.0,
            };
            if !valid {
                continue;
            }
            let shift = dy * SIDE as isize + dx;
            let diff = |i: usize| sub(raw[roi[i].checked_add_signed(shift).unwrap()], raw[roi[i]]);
            let mut sum = [0.0; 3];
            for &i in band {
                for (s, value) in sum.iter_mut().zip(diff(i)) {
                    *s += value;
                }
            }
            let bias = sum.map(|s| s / band.len() as f64);
            let cost = (avg(band, |i| energy(sub(diff(i), bias))) + penalty * energy(bias)) / 3.0;
            choices.push(Donor { shift, bias, cost });
        }
    }
    if matches!(search, Search::Pinhole { .. }) && choices.len() < 6 {
        return None;
    }
    choices.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    for candidate in choices.iter_mut().take(take) {
        let diff = |i: usize| lum(sub(candidate.sample(raw, roi[i]), background[i]));
        let extra = match search {
            Search::Anchor { .. } => {
                let mean = avg(target, diff);
                let power = avg(target, |i| (diff(i) - mean).powi(2)).sqrt();
                let bad = (max_on(target, |i| diff(i).abs()) - 3.1 * sigma).max(0.0);
                0.86 * (power - sigma).abs() + 0.42 * bad
            }
            Search::Pinhole { .. } => {
                let power = avg(target, |i| diff(i).powi(2)).sqrt();
                let peak = quantile(target, 99.0, |i| diff(i).abs());
                0.76 * (power - sigma).abs() + 0.32 * (peak - 2.9 * sigma).max(0.0)
            }
        };
        candidate.cost = candidate.cost.sqrt() + extra;
    }
    choices.into_iter().take(take).min_by(|a, b| a.cost.total_cmp(&b.cost))
}

// pinhole19.enrich: brush-relative detection with a separate native-scale
// puncture test for impulses too small to form a connected region.
fn enrich(raw: &[Rgb], roi: &[usize], v: &[Rgb], out: &mut [Rgb], r: usize) {
    let r = r as f64;
    let d: Vec<_> = (0..v.len())
        .map(|i| {
            let (x, y) = xy(i, 49);
            x.hypot(y) / r
        })
        .collect();
    let ring = select(v.len(), |i| d[i] > 1.06 && d[i] < 1.72);
    let (back, spread) = plane(v, &ring, r, false);
    let res: Vec<_> = (0..v.len()).map(|i| lum(sub(v[i], back[i]))).collect();
    let signal = gauss(&res, 0.70);
    let detail = |i: usize| (res[i] - signal[i]).abs();
    let sigma = (1.4826 * quantile(&ring, 50.0, |i| signal[i].abs())).max(0.85);
    let texture = (1.4826 * quantile(&ring, 50.0, detail)).max(0.85);
    let sn: Vec<_> =
        (0..v.len()).map(|i| (res[i].abs() / spread / 1.42).max(signal[i].abs() / sigma)).collect();
    let pick: Vec<_> = (0..v.len()).map(|i| sn[i] > 2.24 && d[i] < 0.90).collect();
    let mut good = vec![0.0; v.len()];
    let mut peak = 0.0_f64;
    for group in components(&pick) {
        if group.len() < 3 || group.len() as f64 > 0.72 * PI * r * r || !group.iter().any(|&i| d[i] < 0.48) {
            continue;
        }
        let mag = max_on(&group, |i| sn[i]);
        if mag >= 3.45 {
            peak = peak.max(mag);
            for i in group {
                good[i] = 1.0;
            }
        }
    }
    for i in 0..v.len() {
        if detail(i) / texture > 4.8 && res[i].abs() / spread > 3.8 && d[i] < 0.6 {
            good[i] = 1.0;
            peak = peak.max(sn[i]);
        }
    }
    let flat = ((28.0 - spread) / 16.0).clamp(0.0, 1.0);
    let f = ramp(peak, 3.45, 5.55) * (0.15 + 0.85 * flat);
    if f == 0.0 {
        return;
    }
    let band = select(v.len(), |i| d[i] > 1.0 && d[i] < 1.15);
    let target = select(v.len(), |i| d[i] < 1.0);
    let Some(source) = donor(raw, roi, &band, &target, &back, spread, Search::Pinhole { r }) else {
        return;
    };
    let mut patch = back.clone();
    for &i in &target {
        patch[i] = source.sample(raw, roi[i]);
    }
    let grain = hp(&patch, 0.96);
    let region = gauss(&maximum(&good, 3), 0.60);
    let reach = gauss(&maximum(&good, 5), 0.52);
    for i in target {
        let confidence = region[i].max(reach[i] * ramp(sn[i], 1.06, 2.51));
        let alpha = confidence * f * ((1.0 - d[i]) * r / 1.5).clamp(0.0, 1.0);
        let prev = out[roi[i]];
        out[roi[i]] = quantize(from_fn(|c| {
            let blend = back[i][c] + 0.36 * (patch[i][c] - back[i][c]) + 0.63 * grain[i][c];
            prev[c] + (blend - prev[c]) * alpha
        }));
    }
}

// anchor21.locate: only the central search disk can win. Its 9x9 median
// footprint lies wholly inside the reference's 29x29 crop.
fn locate(v: &[Rgb], r: f64) -> Option<(usize, f64)> {
    let lum: Vec<_> = v.iter().copied().map(lum).collect();
    let soft = gauss(&lum, 0.68);
    let mut best = 0.0;
    let mut found = None;
    for i in 0..v.len() {
        let (x, y) = xy(i, 49);
        let d = x.hypot(y);
        if d > (0.54 * r + 1.15).min(8.8) {
            continue;
        }
        let neighborhood: [f64; 81] = from_fn(|k| soft[i - 4 * 50 + k / 9 * 49 + k % 9]);
        let diff = soft[i] - percentile(&neighborhood, 50.0);
        let z = diff.abs() + 0.28 * (lum[i] - soft[i]).abs();
        let score = (1.0 - 0.10 * ramp(d, 1.0, 5.0)) * z;
        if score > best {
            best = score;
            let center = (CENTER as isize + y as isize * SIDE as isize + x as isize) as usize;
            found = (z >= 5.0 && diff != 0.0).then_some((center, diff.signum()));
        }
    }
    found
}

struct Fit {
    plane: Vec<Rgb>,
    core: Vec<usize>,
    z: Vec<f64>,
    cx: f64,
    cy: f64,
    radius: f64,
    peak: f64,
    sigma: f64,
    certainty: f64,
    clear: f64,
    hard: f64,
}

fn fit(v: &[Rgb], sign: f64) -> Option<Fit> {
    const MID: usize = 16 * 33 + 16;
    let distance = |i| {
        let (x, y) = xy(i, 33);
        x.hypot(y)
    };
    let ring = select(v.len(), |i| (5.5..12.5).contains(&distance(i)));
    let (plane, sigma) = plane(v, &ring, 8.0, true);
    let err: Vec<_> = (0..v.len()).map(|i| sign * lum(sub(v[i], plane[i]))).collect();
    let smooth = gauss(&err, 0.7);
    let detail = |i: usize| (err[i] - smooth[i]).abs();
    let n = (1.483 * quantile(&ring, 50.0, |i| smooth[i].abs())).max(1.15);
    let dev = (1.483 * quantile(&ring, 50.0, detail)).max(0.95);
    let z: Vec<_> = (0..v.len()).map(|i| (err[i] / (sigma * 1.32)).max(smooth[i] / n)).collect();
    let peak = z[MID];
    if peak < 3.2 {
        return None;
    }
    let threshold = (peak * 0.115).clamp(2.0, 3.75);
    let mask: Vec<_> = z.iter().map(|&s| s > threshold).collect();
    let core = components(&mask).into_iter().find(|group| group.contains(&MID))?;
    if !(2..=180).contains(&core.len()) || max_on(&core, distance) >= 13.5 {
        return None;
    }
    let midpoint = |axis: fn(usize) -> f64| {
        ((max_on(&core, axis) - max_on(&core, |i| -axis(i))) * 0.5).round_ties_even()
    };
    let cx = midpoint(|i| xy(i, 33).0);
    let cy = midpoint(|i| xy(i, 33).1);
    let dist = |i| {
        let (x, y) = xy(i, 33);
        (x - cx).hypot(y - cy)
    };
    let radius = max_on(&core, dist);
    if radius > 10.5 {
        return None;
    }
    let surround = select(v.len(), |i| dist(i) > radius + 1.55 && dist(i) < radius + 6.55);
    let sharp = max_on(&core, detail) / dev;
    let other = quantile(&surround, 96.0, |i| smooth[i].abs()) / n;
    let mut chroma = 0.0;
    for c in 0..3 {
        let diff = |i: usize| v[i][c] - plane[i][c];
        let mean = avg(&surround, diff);
        chroma += avg(&surround, |i| (diff(i) - mean).powi(2)).sqrt() / 3.0;
    }
    let strong = ramp(peak, 3.2, 6.4) * ramp(max_on(&core, |i| err[i]), 8.0, 20.0);
    let certainty = (strong * (1.0 - ramp(sigma, 11.0, 25.0)) * (1.0 - ramp(chroma, 15.0, 38.0)))
        .max(ramp(peak, 11.0, 20.0) * ramp(sharp, 4.0, 6.0));
    let hard = ramp(sharp, 2.3, 6.0);
    if certainty * hard == 0.0 {
        return None;
    }
    Some(Fit {
        plane,
        core,
        z,
        cx,
        cy,
        radius,
        peak,
        sigma,
        certainty,
        clear: 1.0 - ramp(other, 3.3, 7.5),
        hard,
    })
}

// anchor21.variants[0]: locate and fit at a fixed image scale, independent
// of the brush. Only the coverage and final acceptance use the click again.
fn anchor(raw: &[Rgb], middle: &[Rgb], out: &mut [Rgb], r: f64) {
    let Some((center, sign)) = locate(middle, r) else { return };
    let roi = window(center, 33);
    let v: Vec<_> = roi.iter().map(|&i| raw[i]).collect();
    let Some(fit) = fit(&v, sign) else { return };
    let (x0, y0) = xy(center, SIDE);
    let coverage = |i| {
        let (x, y) = xy(i, 33);
        (x0 + x).hypot(y0 + y)
    };
    if max_on(&fit.core, coverage) > r + 1.0 {
        return;
    }
    let offset = (x0 + avg(&fit.core, |i| xy(i, 33).0)).hypot(y0 + avg(&fit.core, |i| xy(i, 33).1));
    let focus = 1.0 - ramp(offset, 1.90, 3.45);
    if focus == 0.0 {
        return;
    }
    let mut core = vec![0.0; v.len()];
    for &i in &fit.core {
        core[i] = 1.0;
    }
    let grow = maximum(&core, 3);
    let residual: Vec<_> = (0..v.len()).map(|i| sub(v[i], fit.plane[i])).collect();
    let clean: Vec<_> = (0..v.len())
        .map(|i| (1.0 - grow[i]) * (1.0 - ramp(lum(residual[i]).abs() / fit.sigma, 1.6, 3.6)))
        .collect();
    let dist = |i| {
        let (x, y) = xy(i, 33);
        (x - fit.cx).hypot(y - fit.cy)
    };
    let band =
        select(v.len(), |i| dist(i) >= fit.radius + 1.6 && dist(i) < fit.radius + 4.2 && clean[i] > 0.3);
    if band.len() < 18 {
        return;
    }
    let target = select(v.len(), |i| dist(i) < fit.radius + 2.5);
    let scale = (0.68 * fit.radius).max(1.9);
    let den = gauss(&clean, scale);
    let weighted: Vec<_> = (0..v.len()).map(|i| residual[i].map(|v| v * clean[i])).collect();
    let mut mean = blur(&weighted, scale);
    for (i, m) in mean.iter_mut().enumerate() {
        *m = from_fn(|c| fit.plane[i][c] + m[c] / den[i].max(0.045));
    }
    let search = Search::Anchor { cx: x0 + fit.cx, cy: y0 + fit.cy, radius: fit.radius };
    let Some(source) = donor(raw, &roi, &band, &target, &mean, fit.sigma, search) else { return };
    let delta = fit.cy as isize * SIDE as isize + fit.cx as isize;
    let patch_center = center.checked_add_signed(source.shift + delta).unwrap();
    let patch: Vec<_> = window(patch_center, 33).into_iter().map(|i| raw[i]).collect();
    let detail = hp(&patch, 1.75);
    let mut grain = vec![[0.0; 3]; v.len()];
    for &i in &target {
        grain[i] = detail[(i as isize - fit.cy as isize * 33 - fit.cx as isize) as usize];
    }
    let wide = maximum(&core, 7);
    let quiet: Vec<_> = band.iter().copied().filter(|&i| wide[i] == 0.0).collect();
    let quiet = if quiet.len() < 12 { &band } else { &quiet };
    let gain = (rgb_rms(&hp(&v, 1.75), quiet) / rgb_rms(&grain, &target).max(0.3)).clamp(0.52, 1.36);
    for &i in &target {
        grain[i] = grain[i].map(|a| a * gain);
    }
    let now: Vec<_> = roi.iter().map(|&i| out[i]).collect();
    let step = |i: usize| lum(sub(mean[i], now[i]));
    let change = avg(&fit.core, |i| step(i).powi(2)).sqrt();
    let first = avg(&fit.core, |i| (step(i) + lum(sub(v[i], mean[i]))).powi(2)).sqrt();
    let full: Vec<_> = (0..v.len()).map(|i| from_fn(|c| mean[i][c] + grain[i][c])).collect();
    let target_power = rgb_rms(&hp(&full, 1.25), &fit.core);
    let power = rgb_rms(&hp(&now, 1.25), &fit.core) / target_power.max(0.55);
    let strength = ramp(fit.peak, 5.0, 7.0) * ramp(fit.core.len() as f64, 5.0, 11.0);
    let trust =
        (ramp(first, 3.0, 12.0) * ramp(fit.peak, 4.2, 6.2)).max(strength * ramp(fit.peak, 10.0, 16.0));
    let edge = (0.88 * fit.clear + 0.12).max(ramp(fit.peak, 8.0, 12.0));
    let level = fit.certainty * trust * edge * fit.hard * focus;
    let tight = ramp(change / fit.sigma, 1.50, 2.25).max(ramp(power, 1.45, 2.1));
    let narrow = 1.0 - ramp(fit.core.len() as f64 / (PI * r * r), 0.22, 0.44);
    let high = level * narrow * ramp(first, 6.0, 15.0) * ramp(fit.sigma, 2.0, 5.2);
    let weight = high.max(level * tight) * ramp(change, 3.0, 9.0);
    if weight == 0.0 {
        return;
    }
    let mut mask = gauss(&grow, 0.62);
    let rim = gauss(&maximum(&core, 5), 0.61);
    let mut result = Vec::with_capacity(v.len());
    for i in 0..v.len() {
        mask[i] = mask[i].max(rim[i] * ramp(fit.z[i], 0.8, 2.2)) * ramp(r - coverage(i), 0.0, 1.30);
        let (x, y) = xy(i, 33);
        let collar = 1.0 - ramp(x.hypot(y), 12.0, 16.0);
        let alpha = mask[i] * weight;
        result.push(from_fn(|c| {
            let prev = now[i][c];
            prev + (mean[i][c] + grain[i][c] * 0.97 - prev) * alpha
                + (v[i][c] - prev) * (1.0 - mask[i]) * weight * 0.78 * collar
        }));
    }
    let stable = hp(&result, 1.25);
    let factor = (target_power / rgb_rms(&stable, &fit.core).max(0.45) - 1.0).clamp(-0.14, 0.48);
    for i in 0..v.len() {
        out[roi[i]] = quantize(from_fn(|c| result[i][c] + stable[i][c] * 0.8 * factor * mask[i] * weight));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Quantized RGB at the damage center and per-channel total absolute
    // change over the whole image, from anchor21.variants[0] and pinhole19.enrich.
    fn check(r: usize, size: i32, damage: i32, expected: [([i32; 3], [i32; 3]); 2]) {
        let image = |amount: i32| -> Vec<Rgb> {
            (0..SIDE * SIDE)
                .map(|i| {
                    let (x, y) = ((i % SIDE) as i32, (i / SIDE) as i32);
                    let spot = (x - 49).pow(2) + (y - 47).pow(2) <= size * size;
                    from_fn(|c| {
                        let c = c as i32;
                        let grain = (x * 619 + y * 941 + x * y * 73 + c * 397) % 2609 - 1304;
                        let base = 21500 + 6800 * c + 71 * y + 18 * x + grain;
                        (base + if spot { amount } else { 0 }) as f64 / 257.0
                    })
                })
                .collect()
        };
        let repaired = image(damage / 3);
        for (out, (center, total)) in proposals(&image(damage), &repaired, r).into_iter().zip(expected) {
            assert_eq!(out[47 * SIDE + 49].map(|v| (v * 257.0).round() as i32), center);
            let change = from_fn(|c| {
                out.iter()
                    .zip(&repaired)
                    .map(|(a, b)| ((a[c] - b[c]).abs() * 257.0).round() as i32)
                    .sum::<i32>()
            });
            assert_eq!(change, total);
        }
    }

    #[test]
    fn python_bright_spot_and_single_pixel() {
        check(
            10,
            3,
            14000,
            [
                ([26475, 31503, 38635], [189546, 188145, 182427]),
                ([25528, 32808, 39880], [204412, 214897, 215271]),
            ],
        );
        check(
            15,
            0,
            16000,
            [([27743, 34984, 42102], [13140, 12433, 13305]), ([25749, 32704, 39682], [19382, 21358, 24993])],
        );
    }

    #[test]
    fn python_dark_spots_at_brush_limits() {
        check(
            7,
            1,
            -15000,
            [([24526, 31724, 39067], [51509, 43482, 52929]), ([24800, 31982, 39214], [60306, 58392, 57818])],
        );
        // No eligible pinhole donors at this radius.
        check(
            21,
            3,
            -18000,
            [([26468, 31509, 38641], [218134, 221979, 225748]), ([18455, 25652, 32849], [0, 0, 0])],
        );
    }
}
