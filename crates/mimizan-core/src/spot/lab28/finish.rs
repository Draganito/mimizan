//! 27B combines two registered proposals; 28C repairs remaining defects
//! with grain borrowed from a single nearby patch. All colours are sRGB.
use super::{blur, components, gauss, maximum, mean, quantize, ramp, Fields, Rgb};
use std::array::from_fn;

const SIDE: usize = 63;
const LEN: usize = SIDE * SIDE;

fn plane<T>(f: impl FnMut(usize) -> T) -> Vec<T> {
    (0..LEN).map(f).collect()
}

fn xy(i: usize) -> (f64, f64) {
    ((i % SIDE) as f64 - 31., (i / SIDE) as f64 - 31.)
}

fn shifted(i: usize, dx: isize, dy: isize) -> usize {
    let wrap = |p: usize, d: isize| (p as isize - d).rem_euclid(SIDE as isize) as usize;
    wrap(i / SIDE, dy) * SIDE + wrap(i % SIDE, dx)
}

fn sub(a: Rgb, b: Rgb) -> Rgb {
    from_fn(|c| a[c] - b[c])
}

fn dot(a: Rgb, b: Rgb) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(v: Rgb) -> f64 {
    (dot(v, v) / 3. + 0.001).sqrt()
}

fn residual(src: &[Rgb], low: &[Rgb]) -> Vec<Rgb> {
    plane(|i| sub(src[i], low[i]))
}

fn weave(raw: &[Rgb], a: &[Rgb], b: &[Rgb], distance: &[f64], r: f64) -> Vec<Rgb> {
    let ta = blur(a, 1.25);
    let tb = blur(b, 1.25);
    let da = residual(a, &ta);
    let db = residual(b, &tb);
    let covariance =
        blur(&plane(|i| [dot(da[i], da[i]) / 3., dot(db[i], db[i]) / 3., dot(da[i], db[i]) / 3.]), 1.6);

    // Back off the anchored proposal if it leaves the original defect intact.
    let mut support = vec![0.; LEN];
    let risk = plane(|i| {
        let [aa, bb, _] = covariance[i];
        let sigma = (0.5 * (aa + bb) + 1.).sqrt();
        let change = |v| {
            let d = sub(v, raw[i]);
            (dot(d, d) / 3. + 0.01).sqrt()
        };
        let ca = change(a[i]);
        let cb = change(b[i]);
        support[i] = ramp(ca.max(cb) / sigma, 0.15, 1.1);
        ramp((ca - cb) / sigma, 0.8, 3.) * (1. - ramp(cb / sigma, 0.25, 1.25))
    });
    let spread = gauss(&risk, 0.95);
    plane(|i| {
        let edge = ramp(r - distance[i], 0., 2.);
        if edge == 0. {
            return raw[i];
        }
        let w = edge * (1. - risk[i].max(spread[i]));
        // Account for the cross term so out-of-phase grain retains its contrast.
        let [aa, bb, ab] = covariance[i];
        let target = (1. - w) * aa + w * bb;
        let actual = target - w * (1. - w) * (aa + bb - 2. * ab).max(0.);
        let scale = ((target + 0.5) / (actual.max(0.) + 0.5)).sqrt();
        let factor = 1. + support[i] * (scale - 1.).clamp(0., 0.48);
        quantize(from_fn(|c| {
            let tone = ta[i][c] + 0.25 * w * (tb[i][c] - ta[i][c]);
            let grain = da[i][c] + w * (db[i][c] - da[i][c]);
            tone + grain * factor
        }))
    })
}

struct Ridge {
    quality: f64,
    normal: (f64, f64),
    centre: (f64, f64),
    width: f64,
    sign: f64,
}

// Fit the principal axis to a single connected component in the raw patch.
fn fit(indices: &[usize], prob: &[f64], r: f64, sign: f64) -> Option<Ridge> {
    let n = indices.len() as f64;
    let (mut mx, mut my, mut confidence) = (0., 0., 0.);
    for &i in indices {
        let (x, y) = xy(i);
        mx += x;
        my += y;
        confidence += prob[i];
    }
    mx /= n;
    my /= n;
    let (mut xx, mut yy, mut cross) = (0., 0., 0.);
    for &i in indices {
        let (x, y) = xy(i);
        xx += (x - mx).powi(2);
        yy += (y - my).powi(2);
        cross += (x - mx) * (y - my);
    }
    // Analytic eigensystem of the 2x2 sample covariance.
    let gap = (xx - yy).hypot(2. * cross);
    let minor = ((xx + yy - gap) / (2. * (n - 1.))).max(0.);
    let major = (xx + yy + gap) / (2. * (n - 1.));
    let elongation = ((major + 0.12) / (minor + 0.12)).sqrt();
    if elongation < 3. || minor.sqrt() > 2.25 {
        return None;
    }
    let (sin, cos) = (0.5 * (2. * cross).atan2(xx - yy)).sin_cos();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &i in indices {
        let (x, y) = xy(i);
        let along = x * cos + y * sin;
        lo = lo.min(along);
        hi = hi.max(along);
    }
    let span = hi - lo;
    if span < 1.65 * r || lo > -0.54 * r || hi < 0.54 * r {
        return None;
    }
    let offset = (my * cos - mx * sin).abs();
    Some(Ridge {
        quality: span * elongation.min(12.) * (confidence / n) / (1. + offset),
        normal: (-sin, cos),
        centre: (mx, my),
        width: (2.35 * minor.sqrt()).max(1.55),
        sign,
    })
}

fn ridge_mask(
    clean: &[Rgb],
    prob: &[f64],
    delta: &[f64],
    sigma: &[f64],
    distance: &[f64],
    r: f64,
) -> Vec<f64> {
    let mut best: Option<Ridge> = None;
    for sign in [-1., 1.] {
        let valid = plane(|i| {
            prob[i] > 0.76 && delta[i] * sign > (sigma[i] * 1.2).max(5.) && distance[i] < (1.62 * r).min(21.)
        });
        for group in components(&valid) {
            if (group.len() as f64) < (1.5 * r).max(10.) || !group.iter().any(|&i| distance[i] < 0.45 * r) {
                continue;
            }
            if let Some(line) = fit(&group, prob, r, sign) {
                if best.as_ref().is_none_or(|b| line.quality > b.quality) {
                    best = Some(line);
                }
            }
        }
    }
    let Some(line) = best else { return vec![0.; LEN] };
    let (nx, ny) = line.normal;
    let (mx, my) = line.centre;
    let shift = |v: f64| (v * (line.width + 3.5)).round_ties_even() as isize;
    let (dx, dy) = (shift(nx), shift(ny));
    // A real tone boundary on opposite sides vetoes the stronger line repair.
    let low = blur(clean, 1.45);
    plane(|i| {
        let (x, y) = xy(i);
        let off = (x - mx) * nx + (y - my) * ny;
        let level = norm(sub(low[shifted(i, dx, dy)], low[shifted(i, -dx, -dy)])) / (sigma[i] + 2.);
        ramp(line.width + 1.45 - off.abs(), 0., 1.4)
            * ramp(line.sign * delta[i], 0., 4.)
            * (1. - ramp(level, 1.8, 4.8))
    })
}

fn clean_patch(raw: &[Rgb], rec: &[Rgb], prob: &[f64]) -> Vec<Rgb> {
    plane(|i| from_fn(|c| raw[i][c] + (rec[i][c] - raw[i][c]) * prob[i]))
}

fn repair_weights(
    raw: &[Rgb],
    base: &[Rgb],
    rec: &[Rgb],
    fields: &Fields,
    distance: &[f64],
    r: f64,
) -> Vec<f64> {
    let [u, v] = fields;
    let prob = plane(|i| 1. / (1. + (-1.9 * (u[i][0].min(v[i][0]) + 0.3)).exp()));
    let clean = clean_patch(raw, rec, &prob);
    let low = blur(&clean, 1.1);
    let mut sigma = mean(&plane(|i| norm(sub(clean[i], low[i])).min(25.)), 7);
    for s in &mut sigma {
        *s = (*s * 1.25).max(1.5);
    }
    let delta = plane(|i| {
        let [red, green, blue] = sub(raw[i], rec[i]);
        (red + blue + 2. * green) * 0.25
    });
    let mask = ridge_mask(&clean, &prob, &delta, &sigma, distance, r);
    plane(|i| {
        if distance[i] >= r {
            return 0.;
        }
        let scale = sigma[i] + 1.;
        let diff = from_fn(|c| u[i][c + 1] - v[i][c + 1]);
        let agreement = 1. - ramp(norm(diff) / scale, 0.42, 1.8);
        let sure = ramp(prob[i], 0.74, 0.985) * agreement * ramp(delta[i].abs() / scale, 0.85, 2.7);
        // Only act on the remaining error in the direction of the prediction.
        let step = sub(raw[i], rec[i]);
        let missing = dot(sub(base[i], rec[i]), step) / (dot(step, step) + 1.);
        let fraction = missing * norm(step) / scale;
        let weight = sure * ramp(missing, 0.12, 0.57) * ramp(fraction, 0.45, 1.75);
        weight * mask[i].max(0.45) * ramp(r - distance[i], 0., 1.35)
    })
}

// The 9x9 coverage filter, unlike the weighted numerator, has float32 input.
// Its two separable passes accumulate in double but store single precision.
fn donor_coverage(valid: &[f64]) -> Vec<f64> {
    let pass = |src: &[f64], stride: usize| {
        plane(|i| {
            let pos = (i / stride) % SIDE;
            let sum: f64 = (pos..pos + 9)
                .map(|k| {
                    let j = if k < 4 { 3 - k } else { k - 4 };
                    src[i - pos * stride + j.min(2 * SIDE - 1 - j) * stride]
                })
                .sum();
            (sum / 9.) as f32 as f64
        })
    };
    pass(&pass(valid, SIDE), 1)
}

fn donor(raw: &[Rgb], rec: &[Rgb], fields: &Fields) -> Vec<Rgb> {
    // Unlike assessment, the donor pass evaluates its sigmoid on the original
    // float32 logits, then promotes the probabilities for the colour blend.
    let prob = plane(|i| {
        let logit = fields[0][i][0].max(fields[1][i][0]) as f32;
        (1. / (1. + (-1.9 * (logit + 0.4)).exp())) as f64
    });
    let clean = clean_patch(raw, rec, &prob);
    let high = residual(&clean, &blur(&clean, 1.25));
    let low = blur(&clean, 1.65);
    let defect = maximum(&prob, 3);
    let amplitude = plane(|i| norm(high[i]));
    let energy = mean(&plane(|i| amplitude[i].powi(2)), 5);
    let valid = plane(|i| (1. - prob[i] as f32) as f64);
    let coverage = donor_coverage(&valid);
    let weighted = mean(&plane(|i| amplitude[i] * valid[i]), 9);
    let strength = plane(|i| weighted[i] / coverage[i].max(0.22_f32 as f64));

    // Compare nearby patches by tone, energy and defect risk. Keep the first
    // minimum: averaging tied donors would cancel their high frequencies.
    let mut best = vec![f64::INFINITY; LEN];
    let mut chosen = vec![[0.; 3]; LEN];
    for (dx, dy) in [(0, 6), (0, -6), (6, 0), (-6, 0), (5, 5), (-5, -5), (-5, 5), (5, -5)] {
        let error = plane(|i| {
            let j = shifted(i, dx, dy);
            let tone = norm(sub(low[j], low[i])) / (strength[i] + 2.);
            let local = energy[j].max(0.5).sqrt();
            let mismatch = ((local + 1.) / (strength[i] + 1.)).ln().abs();
            tone + 1.6 * mismatch + 2. * defect[j]
        });
        for (i, cost) in mean(&error, 5).into_iter().enumerate() {
            let j = shifted(i, dx, dy);
            let score = cost + (3. * defect[j] as f32) as f64;
            if score < best[i] {
                best[i] = score;
                chosen[i] = high[j];
            }
        }
    }
    let local = mean(&plane(|i| norm(chosen[i])), 5);
    plane(|i| {
        let gain =
            (1. - ramp(best[i], 1.5, 4.5)) * ((strength[i] + 0.35) / (local[i] + 0.35)).clamp(0.5, 1.65);
        let detail = chosen[i].map(|v| v * gain);
        let limit = ((2. * strength[i] + 0.5) / norm(detail)).min(1.);
        detail.map(|v| v * limit)
    })
}

pub(super) fn finish(raw: &[Rgb], centred: &[Rgb], anchored: &[Rgb], fields: &Fields, r: usize) -> Vec<Rgb> {
    let distance = plane(|i| {
        let (x, y) = xy(i);
        x.hypot(y)
    });
    // Assessment deliberately starts from the quantized 27B result.
    let mut out = weave(raw, centred, anchored, &distance, r as f64);
    let rec = plane(|i| from_fn(|c| (0.4 * fields[0][i][c + 1] + 0.6 * fields[1][i][c + 1]).clamp(0., 255.)));
    let weight = repair_weights(raw, &out, &rec, fields, &distance, r as f64);
    if weight.iter().any(|&w| w > 0.) {
        let detail = donor(raw, &rec, fields);
        let mono = raw.iter().all(|&[r, g, b]| r == g && g == b);
        for (i, pixel) in out.iter_mut().enumerate() {
            if weight[i] > 0. {
                let y: Rgb = from_fn(|c| pixel[c] + (rec[i][c] + 2.35 * detail[i][c] - pixel[c]) * weight[i]);
                *pixel = quantize(if mono { [y.iter().sum::<f64>() / 3.; 3] } else { y });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reproducible inputs to fixed27.render27 (27B) and fixed28.render28 (28C).
    // The two proposals leave different amounts of the defect in different grain.
    fn example(mono: bool) -> Vec<[u16; 3]> {
        let tone = if mono { [114.; 3] } else { [105., 140., 115.] };
        let defect = plane(|i| {
            let (x, y) = xy(i);
            if mono {
                if x * x + y * y <= 10. {
                    -34.
                } else {
                    0.
                }
            } else if (2. * x - y).abs() <= 2. {
                43.
            } else {
                0.
            }
        });
        let raw = plane(|i| tone.map(|v| v + (i * i % 23 % 9) as f64 - 4. + defect[i]));
        let centred = plane(|i| tone.map(|v| v + (i * 7 % 11) as f64 - 5. + (defect[i] / 2.).floor()));
        let anchored = plane(|i| tone.map(|v| v + (i * 19 % 13) as f64 - 6. + (defect[i] / 3.).floor()));
        let [red, green, blue] = tone;
        let fields = [0., 1.].map(|d| {
            plane(|i| {
                let logit = if defect[i] == 0. { -2.5 } else { 2. };
                [logit, red + d, green - d, blue]
            })
        });
        let out = finish(&raw, &centred, &anchored, &fields, 10);
        for (i, &rgb) in out.iter().enumerate() {
            let (x, y) = xy(i);
            if x.hypot(y) >= 10. {
                assert_eq!(rgb, raw[i]);
            }
        }
        out.iter().map(|rgb| rgb.map(|v| (v * 257.).round() as u16)).collect()
    }

    const CENTRE: usize = LEN / 2;

    #[test]
    fn oblique_colour_scratch() {
        let out = example(false);
        assert_eq!(out[CENTRE], [26563, 35314, 29011]);
        assert_eq!(out[CENTRE - 4 * SIDE - 2], [27564, 36350, 30029]);
        assert_eq!(out[CENTRE + 9 * SIDE + 4], [33033, 41993, 35585]);
        assert_eq!(out[CENTRE - 3 * SIDE + 4], [26912, 35907, 29482]);
    }

    #[test]
    fn dark_monochrome_spot() {
        let out = example(true);
        assert!(out.iter().all(|&[r, g, b]| r == g && g == b));
        assert_eq!(out[CENTRE], [26984; 3]);
        assert_eq!(out[CENTRE + 2 * SIDE + 1], [26592; 3]);
        assert_eq!(out[CENTRE + 3 * SIDE], [27242; 3]);
        assert_eq!(out[CENTRE + 8 * SIDE - 5], [27909; 3]);
    }
}
