//! Small square filters for the film brush. The observed tile is 96²,
//! the fitted patch 32². All spectra retain both halves, in FFT order.
use rustfft::{Fft, FftPlanner};
use std::f64::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};

pub(super) type C = rustfft::num_complex::Complex64;

pub(super) fn ramp(x: f64) -> f64 {
    x.clamp(0., 1.)
}

pub(super) fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

pub(super) fn std(v: &[f64]) -> f64 {
    let m = mean(v);
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
}

pub(super) fn percentile(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.;
    }
    let mut data = v.to_vec();
    let pos = (data.len() - 1) as f64 * p / 100.;
    let (_, &mut lo, high) = data.select_nth_unstable_by(pos as usize, f64::total_cmp);
    if pos.fract() == 0. {
        return lo;
    }
    lo + (high.iter().copied().fold(f64::INFINITY, f64::min) - lo) * pos.fract()
}

pub(super) fn median(v: &[f64]) -> f64 {
    percentile(v, 50.)
}

pub(super) fn robust(v: &[f64]) -> f64 {
    let m = median(v);
    1.4826 * median(&v.iter().map(|x| (x - m).abs()).collect::<Vec<_>>())
}

pub(super) fn xy(i: usize) -> (f64, f64) {
    ((i % 32) as f64 - 16., (i / 32) as f64 - 16.)
}

pub(super) fn freq(i: usize) -> (f64, f64) {
    let bin = |k: usize| ((k + 16) % 32) as f64 - 16.;
    (bin(i), bin(i / 32))
}

pub(super) fn middle(a: &[f64]) -> Vec<f64> {
    (32..64).flat_map(|y| a[y * 96 + 32..y * 96 + 64].iter().copied()).collect()
}

pub(super) fn sample(a: &[f64], x: f64, y: f64) -> f64 {
    let w = a.len().isqrt();
    let x = x.clamp(0., (w - 1) as f64);
    let y = y.clamp(0., (w - 1) as f64);
    let (u, v) = (x as usize, y as usize);
    let row = |j: usize| {
        let p = a[j * w + u];
        p + (a[j * w + (u + 1).min(w - 1)] - p) * x.fract()
    };
    let top = row(v);
    top + (row((v + 1).min(w - 1)) - top) * y.fract()
}

fn filter(a: &[f64], sigma: f64, periodic: bool) -> Vec<f64> {
    let n = a.len().isqrt();
    let r = (4. * sigma).round() as isize;
    let mut kernel: Vec<_> = (-r..=r).map(|i| (-0.5 * (i as f64 / sigma).powi(2)).exp()).collect();
    let norm = kernel.iter().sum::<f64>();
    for k in &mut kernel {
        *k /= norm;
    }
    // Mirror spatial samples about the outer pixel edge. Frequencies wrap.
    let indices: Vec<_> = (-r..n as isize + r)
        .map(|i| {
            if periodic {
                i.rem_euclid(n as isize) as usize
            } else {
                let k = i.rem_euclid(2 * n as isize) as usize;
                k.min(2 * n - 1 - k)
            }
        })
        .collect();
    let pass = |src: &[f64]| {
        let mut dst = vec![0.; a.len()];
        for (y, row) in dst.chunks_exact_mut(n).enumerate() {
            for (k, &weight) in kernel.iter().enumerate() {
                let start = indices[y + k] * n;
                for (out, &v) in row.iter_mut().zip(&src[start..start + n]) {
                    *out += weight * v;
                }
            }
        }
        transpose(&mut dst, n);
        dst
    };
    pass(&pass(a))
}

pub(super) fn gaussian(a: &[f64], sigma: f64) -> Vec<f64> {
    filter(a, sigma, false)
}

pub(super) fn wrap_gaussian(a: &[f64], sigma: f64) -> Vec<f64> {
    filter(a, sigma, true)
}

fn transpose<T>(data: &mut [T], n: usize) {
    for y in 1..n {
        for x in 0..y {
            data.swap(y * n + x, x * n + y);
        }
    }
}

fn transform(data: &mut [C], inverse: bool) {
    struct Plans {
        forward: Arc<dyn Fft<f64>>,
        inverse: Arc<dyn Fft<f64>>,
    }
    static SMALL: OnceLock<Plans> = OnceLock::new();
    static LARGE: OnceLock<Plans> = OnceLock::new();
    let n = data.len().isqrt();
    debug_assert!(n == 32 || n == 96);
    let plans = if n == 32 { &SMALL } else { &LARGE }.get_or_init(|| {
        let mut planner = FftPlanner::new();
        Plans { forward: planner.plan_fft_forward(n), inverse: planner.plan_fft_inverse(n) }
    });
    let plan = if inverse { &plans.inverse } else { &plans.forward };
    let mut scratch = vec![C::default(); plan.get_inplace_scratch_len()];
    for _ in 0..2 {
        plan.process_with_scratch(data, &mut scratch);
        transpose(data, n);
    }
}

pub(super) fn fft(a: &[f64]) -> Vec<C> {
    let mut data: Vec<_> = a.iter().map(|&v| C::new(v, 0.)).collect();
    transform(&mut data, false);
    data
}

pub(super) fn ifft(a: &[C]) -> Vec<f64> {
    let mut data = a.to_vec();
    transform(&mut data, true);
    data.iter().map(|v| v.re / a.len() as f64).collect()
}

/// Cholesky elimination for regularized normal equations. A failed fit
/// is a reason to leave the film alone, never to write a non-finite value.
pub(super) fn solve(mut a: Vec<f64>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for i in 0..n {
        for j in 0..=i {
            let row = &a[i * n..i * n + j];
            let col = &a[j * n..j * n + j];
            let rest = a[i * n + j] - row.iter().zip(col).map(|(x, y)| x * y).sum::<f64>();
            a[i * n + j] = if i == j {
                if rest <= 0. || !rest.is_finite() {
                    return None;
                }
                rest.sqrt()
            } else {
                rest / a[j * n + j]
            };
        }
        b[i] = (b[i] - (0..i).map(|k| a[i * n + k] * b[k]).sum::<f64>()) / a[i * n + i];
    }
    for i in (0..n).rev() {
        b[i] = (b[i] - (i + 1..n).map(|k| a[k * n + i] * b[k]).sum::<f64>()) / a[i * n + i];
    }
    b.iter().all(|x| x.is_finite()).then_some(b)
}

pub(super) fn hann() -> Vec<f64> {
    let h = |x: usize| 0.5 - 0.5 * (2. * PI * x as f64 / 31.).cos();
    (0..1024).map(|i| h(i % 32) * h(i / 32)).collect()
}

/// Inverse background power, estimated on the sixteen outer patches.
/// The central speck must not become part of the grain estimate.
pub(super) fn spectral(lum: &[f64]) -> Vec<f64> {
    let win = hann();
    let sum = win.iter().sum::<f64>();
    let energy = win.iter().map(|w| w * w).sum::<f64>();
    let mut samples = vec![[0.; 16]; 1024];
    let mut j = 0;
    for y in 0..5 {
        for x in 0..5 {
            if x != 0 && y != 0 && x != 4 && y != 4 {
                continue;
            }
            let at = |i: usize| lum[(y * 16 + i / 32) * 96 + x * 16 + i % 32];
            let m = (0..1024).map(|i| at(i) * win[i]).sum::<f64>() / sum;
            let tile: Vec<_> = (0..1024).map(|i| (at(i) - m) * win[i]).collect();
            for (s, v) in samples.iter_mut().zip(fft(&tile)) {
                s[j] = v.norm_sqr() / energy;
            }
            j += 1;
        }
    }
    let power: Vec<_> = samples.iter().map(|s| 0.6 * median(s) / 0.70 + 0.4 * mean(s)).collect();
    let mut w = wrap_gaussian(&power, 0.65);
    let frequency = |i| {
        let (x, y) = freq(i);
        x.hypot(y) / 32.
    };
    let high: Vec<_> = (0..1024).filter(|&i| frequency(i) > 0.27).map(|i| w[i]).collect();
    let floor = (0.45 * median(&high)).max(1e-5);
    for (i, v) in w.iter_mut().enumerate() {
        let k = frequency(i);
        *v = (-((k - 0.43).max(0.) / 0.08).powi(2)).exp()
            / (*v + floor + 0.00008 / (k * k + 0.001).powf(1.35));
    }
    w[0] = 0.;
    w
}

pub(super) struct Profile {
    pub radius: f64,
    pub ratio: f64,
    pub angle: f64,
    pub blur: f64,
    pub spectrum: Vec<C>,
}

/// Six sizes, two edge widths and seventeen shapes. The spectra depend
/// on the radius alone; keep a small bounded cache, not a copy per stroke.
pub(super) fn library(r: f64) -> Arc<Vec<Profile>> {
    type Bank = (f64, Arc<Vec<Profile>>);
    static CACHE: Mutex<Vec<Bank>> = Mutex::new(Vec::new());
    if let Some((_, bank)) = CACHE.lock().unwrap().iter().find(|(key, _)| *key == r) {
        return bank.clone();
    }
    let mut profiles = Vec::with_capacity(204);
    let min = (r * 0.19).max(1.3);
    for j in 0..6 {
        let radius = min * (r * 0.95 / min).powf(f64::from(j) / 5.);
        for ratio in [1., 0.65, 0.39] {
            for k in 0..if ratio == 1. { 1 } else { 8 } {
                let angle = f64::from(k) * PI / 8.;
                let (s, c) = angle.sin_cos();
                for blur in [0.4, 0.94] {
                    let shape: Vec<_> = (0..1024)
                        .map(|i| {
                            let (x, y) = xy(i);
                            let rho = (x * c + y * s).hypot((y * c - x * s) / ratio);
                            1. / (1. + ((rho - radius) / blur).clamp(-30., 30.).exp())
                        })
                        .collect();
                    profiles.push(Profile { radius, ratio, angle, blur, spectrum: fft(&shape) });
                }
            }
        }
    }
    let bank = Arc::new(profiles);
    let mut cache = CACHE.lock().unwrap();
    if cache.len() >= 6 {
        cache.remove(0);
    }
    cache.push((r, bank.clone()));
    bank
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectra_are_in_sensor_order_and_invertible() {
        for n in [32, 96] {
            let mut a = vec![0.; n * n];
            a[n] = 1.;
            let spectrum = fft(&a);
            assert!((spectrum[1].re - 1.).abs() < 1e-12);
            assert!((spectrum[n / 4 * n].im + 1.).abs() < 1e-12);
            assert!(ifft(&spectrum).iter().zip(a).all(|(x, y)| (x - y).abs() < 1e-12));
        }
        assert_eq!(median(&[0., 2., 1., 7.]), 1.5);
        assert!(solve(vec![1., 1., 1., 1.], vec![0., 0.]).is_none());
    }
}
