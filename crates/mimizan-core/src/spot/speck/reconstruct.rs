//! Reconstruct compact density peaks from opposing rays and nearby patches.

use super::math::*;
use std::array;
use std::f64::consts::PI;

type Planes = [Vec<f64>; 3];
type Color = [f64; 3];
type Direction = (f64, f64);

struct Pixel {
    x: f64,
    y: f64,
    tile: usize,
    out: usize,
}

fn direction(i: usize, count: usize) -> Direction {
    let (sin, cos) = (i as f64 * PI / count as f64).sin_cos();
    (cos, sin)
}

fn luminance(z: &Planes) -> Vec<f64> {
    (0..z[0].len()).map(|i| (z[0][i] + z[1][i] + z[2][i]) / 3.0).collect()
}

fn stats(lum: &[f64], radii: &[f64], side: usize, r: f64) -> (f64, Vec<f64>) {
    let low = gaussian(lum, 1.05);
    let high: Vec<_> = radii
        .iter()
        .enumerate()
        .filter(|&(_, &d)| d > r + 4.0 && d < r + 18.0)
        .map(|(i, _)| lum[i] - low[i])
        .collect();
    let noise = robust(&high).max(0.002);
    let threshold = (3.5 * noise).max(0.12);
    let v = gaussian(lum, 0.65);
    let offsets: [_; 8] = array::from_fn(|i| {
        let (dx, dy) = direction(i, 8);
        (dx * (r + 1.0), dy * (r + 1.0))
    });
    let mut bad = vec![0.0; lum.len()];
    for (i, &center) in v.iter().enumerate() {
        let (x, y) = (i % side, i / side);
        // Beating the fifth-smallest pair maximum means both samples
        // are below the peak on at least five of the eight axes.
        let mut hits = 0;
        for (k, &(dx, dy)) in offsets.iter().enumerate() {
            if center - sample(&v, x as f64 - dx, y as f64 - dy) > threshold
                && center - sample(&v, x as f64 + dx, y as f64 + dy) > threshold
            {
                hits += 1;
            }
            if hits == 5 {
                for row in y.saturating_sub(2)..=(y + 2).min(side - 1) {
                    let start = row * side;
                    bad[start + x.saturating_sub(2)..start + (x + 3).min(side)].fill(1.0);
                }
                break;
            }
            if k + 1 - hits == 4 {
                break;
            }
        }
    }
    (noise, bad)
}

/// Find the direction along which independent strips on opposite sides
/// of the brush show the strongest matching contour.
fn cross_profile(smooth: &Planes, r: f64, noise: f64, mid: f64) -> (Direction, f64) {
    let lum = luminance(smooth);
    let span = r.ceil() as usize;
    let mut left = vec![0.0; 2 * span + 1];
    let mut right = vec![0.0; left.len()];
    let mut best = f64::INFINITY;
    let mut axis = (1.0, 0.0);
    for i in 0..96 {
        let (dx, dy) = direction(i, 96);
        let mut error = 0.0;
        for k in 0..left.len() {
            let u = k as f64 - span as f64;
            let x = mid - u * dy;
            let y = mid + u * dx;
            let at = |t: f64| sample(&lum, x + t * dx, y + t * dy);
            let (f, g, h, j) = (at(-r - 4.0), at(-r - 1.0), at(r + 1.0), at(r + 4.0));
            left[k] = g;
            right[k] = h;
            error += (g - h).powi(2) + 0.32 * ((f - g).powi(2) + (h - j).powi(2));
        }
        let strength = std(&left).min(std(&right));
        let ratio = (error / left.len() as f64 + (0.018 + 1.3 * noise).powi(2)) / (strength.powi(2) + 1e-6);
        if ratio < best {
            best = ratio;
            axis = (dx, dy);
        }
    }
    (axis, ((1.25 - best) / 1.05).clamp(0.0, 0.99))
}

struct Endpoint {
    value: Color,
    distance: f64,
    penalty: f64,
}

struct Rays<'a> {
    smooth: &'a Planes,
    bad: &'a [f64],
    noise: f64,
    mid: f64,
    axes: [Direction; 32],
}

impl Rays<'_> {
    fn endpoint(&self, p: &Pixel, (dx, dy): Direction, t: f64) -> Endpoint {
        let at = |d: f64| -> (Color, f64) {
            let x = self.mid + p.x + dx * d;
            let y = self.mid + p.y + dy * d;
            (array::from_fn(|c| sample(&self.smooth[c], x, y)), sample(self.bad, x, y))
        };
        let (u, g) = at(t);
        let (v, j) = at(t + 2.0);
        let (w, k) = at(t + 4.0);
        // Extend the endpoint past compact peaks, including a raised
        // shoulder that the binary peak mask missed.
        let diff = |a: Color, b: Color| ((a[0] - b[0]) + (a[1] - b[1]) + (a[2] - b[2])) / 3.0;
        let shoulder = diff(u, v) - (0.5 * self.noise).max(diff(v, w).abs());
        let g = g.max(ramp((shoulder - 0.012) / (0.07 + self.noise)));
        Endpoint {
            value: array::from_fn(|c| {
                let next = v[c] + (w[c] - v[c]) * j;
                u[c] + (next - u[c]) * g
            }),
            distance: t + 2.0 * g + 2.0 * g * j,
            penalty: 1.0 + 6.0 * ((0.12 + g * j * 1.5 + g * k) / 1.12),
        }
    }

    fn interpolate(&self, p: &Pixel, r: f64) -> Color {
        let mut sum = [0.0; 3];
        let mut total = 0.0;
        let floor = (0.025 + 1.6 * self.noise).powi(2);
        for &(dx, dy) in &self.axes {
            let proj = p.x * dx + p.y * dy;
            let dist = (proj * proj + (r + 0.75).powi(2) - (p.x * p.x + p.y * p.y)).max(0.0).sqrt();
            let a = self.endpoint(p, (-dx, -dy), dist + proj);
            let b = self.endpoint(p, (dx, dy), dist - proj);
            let length = a.distance + b.distance;
            let delta = (0..3).map(|c| (a.value[c] - b.value[c]).powi(2)).sum::<f64>() / 3.0;
            let weight = 1.0 / (length.powf(1.4) * (delta + floor).powf(0.85) * a.penalty * b.penalty);
            for (c, sum) in sum.iter_mut().enumerate() {
                *sum += (a.value[c] * b.distance + b.value[c] * a.distance) / length * weight;
            }
            total += weight;
        }
        sum.map(|s| s / total)
    }
}

struct Donor {
    shift: isize,
    bias: f64,
    loss: f64,
}

const DONORS: usize = 20;

fn donors(lum: &[f64], radii: &[f64], bad: &[f64], side: usize, r: f64) -> Vec<Donor> {
    let mid = side / 2;
    let bound = (3.0 * r + 9.0).min(mid as f64 - r - 7.0) as isize;
    if (bound as f64) < 2.0 * r + 4.0 {
        return Vec::new();
    }
    let collar = |gap: f64, exclude_bad: bool| -> Vec<_> {
        radii
            .iter()
            .enumerate()
            .filter(|&(i, &d)| d > r + gap && d < r + gap + 3.5 && (!exclude_bad || bad[i] == 0.0))
            .map(|(i, _)| i)
            .collect()
    };
    let mut ring = collar(1.0, true);
    if ring.len() < 15 {
        ring = collar(2.0, false);
    }
    let smooth = gaussian(lum, 0.8);
    let size = (1.5 * r) as usize + 1;
    let mut ranked = Vec::new();
    for dy in -bound..=bound {
        for dx in -bound..=bound {
            let d = (dx as f64).hypot(dy as f64);
            if d < 2.0 * r + 4.0 || d > bound as f64 {
                continue;
            }
            let shift = dy * side as isize + dx;
            let (mut sum, mut squares) = (0.0, 0.0);
            for &i in &ring {
                let diff = smooth[i.wrapping_add_signed(shift)] - smooth[i];
                sum += diff;
                squares += diff * diff;
            }
            let bias = sum / ring.len() as f64;
            let energy = squares / ring.len() as f64 - 0.6 * bias * bias;
            // The even-sized maximum filter extends one pixel farther
            // towards negative coordinates than towards positive ones.
            let x = mid.wrapping_add_signed(dx) - size / 2;
            let y = mid.wrapping_add_signed(dy) - size / 2;
            let avoid = (y..y + size).any(|row| bad[row * side + x..row * side + x + size].contains(&1.0));
            ranked.push(Donor { shift, bias, loss: energy + if avoid { 0.08 } else { 0.0 } });
        }
    }
    ranked.sort_by(|a, b| a.loss.total_cmp(&b.loss));
    ranked.truncate(DONORS);
    ranked
}

/// Keep only clipped, zero-mean high frequencies from the best match.
fn grain(z: &Planes, disk: &[Pixel], donor: Option<&Donor>, noise: f64) -> Vec<Color> {
    let mut grain = vec![[0.0; 3]; disk.len()];
    let Some(donor) = donor else { return grain };
    for (c, channel) in z.iter().enumerate() {
        let low = gaussian(channel, 1.25);
        let mut sum = 0.0;
        for (g, p) in grain.iter_mut().zip(disk) {
            let i = p.tile.wrapping_add_signed(donor.shift);
            g[c] = (channel[i] - low[i]).clamp(-3.0 * noise, 3.0 * noise);
            sum += g[c];
        }
        let bias = sum / disk.len() as f64;
        for g in &mut grain {
            g[c] -= bias;
        }
    }
    grain
}

/// Input and output are optical densities. Work in the selected polarity,
/// but preserve the original 32×32 centre exactly wherever trust is one.
pub(super) fn predict(z: &[Vec<f64>; 3], r: f64, sign: f64) -> [Vec<f64>; 3] {
    let half = 46.max((r * 3.0).ceil() as usize + 11);
    let side = 2 * half;
    let mid = half as f64;
    let mut out = z.each_ref().map(|plane| middle(plane));
    let z = z.each_ref().map(|plane| {
        (48 - half..48 + half)
            .flat_map(|y| &plane[y * 96 + 48 - half..y * 96 + 48 + half])
            .map(|v| v * sign)
            .collect()
    });
    let radii: Vec<_> =
        (0..side * side).map(|i| ((i % side) as f64 - mid).hypot((i / side) as f64 - mid)).collect();
    let disk: Vec<_> = (0..32 * 32)
        .filter_map(|out| {
            let (x, y) = xy(out);
            let tile = (mid + y) as usize * side + (mid + x) as usize;
            (radii[tile] <= r).then_some(Pixel { x, y, tile, out })
        })
        .collect();
    let lum = luminance(&z);
    let (noise, bad) = stats(&lum, &radii, side, r);
    let smooth = z.each_ref().map(|plane| gaussian(plane, 0.7));
    let rays = Rays { smooth: &smooth, bad: &bad, noise, mid, axes: array::from_fn(|i| direction(i, 32)) };
    let patches = donors(&lum, &radii, &bad, side, r);
    let ((dx, dy), weight) = cross_profile(&smooth, r, noise, mid);
    let mut trial = Vec::with_capacity(disk.len());
    let mut signal = vec![0.0; 32 * 32];
    let mut mask = vec![0.0; 32 * 32];
    for p in &disk {
        let base = rays.interpolate(p, r);
        let along = p.x * dx + p.y * dy;
        let x = mid + p.x - along * dx;
        let y = mid + p.y - along * dy;
        let estimate: Color = array::from_fn(|c| {
            // Some large brushes leave no legal translations. In that
            // case use the ray estimate alone and borrow no grain.
            let mut value = base[c];
            if !patches.is_empty() {
                let mut values = [0.0; DONORS];
                for (v, patch) in values.iter_mut().zip(&patches) {
                    *v = z[c][p.tile.wrapping_add_signed(patch.shift)] - 0.85 * patch.bias;
                }
                value = 0.8 * value + 0.2 * median(&values[..patches.len()]);
            }
            let at = |t: f64| sample(&smooth[c], x + t * dx, y + t * dy);
            let (a, b) = (at(-r - 1.0), at(r + 1.0));
            let cross = 0.5 * (a + b) + 0.5 * (b - a) * along / (r + 1.0);
            value * (1.0 - weight) + cross * weight
        });
        signal[p.out] = (0..3).map(|c| z[c][p.tile] - estimate[c]).sum::<f64>() / 3.0;
        mask[p.out] = 1.0;
        trial.push(estimate);
    }

    let grain = grain(&z, &disk, patches.first(), noise);
    let grain_lum: Vec<_> = grain.iter().map(|g| mean(g)).collect();
    let gain = (1.12 * noise / std(&grain_lum).max(0.0001)).min(1.8);
    let error = gaussian(&signal, 0.92);
    let coverage = gaussian(&mask, 0.92);
    let n = noise.max(0.008);
    for ((p, estimate), g) in disk.iter().zip(trial).zip(grain) {
        let raw = signal[p.out];
        let local = error[p.out] / coverage[p.out].max(0.02);
        let trust =
            1.0 / (1.0 + (raw / (0.045 + n * 3.7)).powi(4)) / (1.0 + (local / (0.031 + n * 1.7)).powi(4));
        let intact = ((-raw - 0.8 * n) / (0.035 + 2.0 * n)).clamp(0.0, 0.96);
        let dark = (raw * 0.55 + local * 0.45).max(0.0);
        let dust = ramp((dark - 0.012 - 0.8 * noise) / (0.07 + 2.0 * noise));
        let trust = trust.max(intact).max(1.0 - dust);
        if trust < 1.0 {
            for c in 0..3 {
                let value = estimate[c] + g[c] * gain + 0.2 * g[c];
                out[c][p.out] = (value + (z[c][p.tile] - value) * trust) * sign;
            }
        }
    }
    out
}
