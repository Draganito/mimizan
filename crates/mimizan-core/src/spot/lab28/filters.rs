//! Patch operations shared by the estimators. Reflect at the half pixel,
//! including the last sample twice, as in the calibration runs.

pub(super) fn ramp(v: f64, low: f64, high: f64) -> f64 {
    ((v - low) / (high - low)).clamp(0., 1.)
}

pub(super) fn percentile(data: &[f64], pct: f64) -> f64 {
    let mut a = data.to_vec();
    let t = (a.len() - 1) as f64 * (pct / 100.);
    let (_, &mut x, rest) = a.select_nth_unstable_by(t as usize, f64::total_cmp);
    if t.fract() == 0. {
        return x;
    }
    x + t.fract() * (rest.iter().copied().fold(f64::INFINITY, f64::min) - x)
}

fn reflected(n: usize, half: usize) -> Vec<usize> {
    let n = n as isize;
    let h = half as isize;
    (-h..n + h).map(|x| x.rem_euclid(2 * n)).map(|x| x.min(2 * n - 1 - x) as usize).collect()
}

// Convolve down columns and transpose at each pass. Rows of the
// temporary are contiguous even when filtering a one-channel map.
fn filter<const C: usize>(src: &[[f64; C]], kernel: &[f64]) -> Vec<[f64; C]> {
    let n = src.len().isqrt();
    debug_assert_eq!(src.len(), n * n);
    let idx = reflected(n, kernel.len() / 2);
    let pass = |a: &[[f64; C]]| {
        let mut out = vec![[0.; C]; a.len()];
        let mut row = vec![[0.; C]; n];
        for y in 0..n {
            row.fill([0.; C]);
            for (&w, &j) in kernel.iter().zip(&idx[y..]) {
                for (dst, p) in row.iter_mut().zip(&a[j * n..]) {
                    for k in 0..C {
                        dst[k] += w * p[k];
                    }
                }
            }
            for x in 0..n {
                out[x * n + y] = row[x];
            }
        }
        out
    };
    pass(&pass(src))
}

pub(super) fn blur<const C: usize>(src: &[[f64; C]], sigma: f64) -> Vec<[f64; C]> {
    let half = (4. * sigma).round() as i32;
    let mut k: Vec<_> = (-half..=half).map(|i| (-0.5 * (i as f64 / sigma).powi(2)).exp()).collect();
    let total = k.iter().sum::<f64>();
    for w in &mut k {
        *w /= total;
    }
    filter(src, &k)
}

pub(super) fn gauss(src: &[f64], sigma: f64) -> Vec<f64> {
    blur(src.as_chunks::<1>().0, sigma).into_flattened()
}

pub(super) fn mean(src: &[f64], size: usize) -> Vec<f64> {
    filter(src.as_chunks::<1>().0, &vec![1. / size as f64; size]).into_flattened()
}

pub(super) fn maximum(src: &[f64], size: usize) -> Vec<f64> {
    let n = src.len().isqrt();
    let half = size / 2;
    let pass = |a: &[f64]| {
        let mut out = vec![f64::NEG_INFINITY; a.len()];
        for (y, row) in a.chunks_exact(n).enumerate() {
            for x in 0..n {
                out[x * n + y] = row[x.saturating_sub(half)..(x + half + 1).min(n)]
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, f64::max);
            }
        }
        out
    };
    pass(&pass(src))
}

/// Eight-connected components, in raster order for deterministic ties.
pub(super) fn components(mask: &[bool]) -> Vec<Vec<usize>> {
    let n = mask.len().isqrt();
    let mut remaining = mask.to_vec();
    let mut result = Vec::new();
    for i in 0..mask.len() {
        if !std::mem::take(&mut remaining[i]) {
            continue;
        }
        let mut group = vec![i];
        let mut at = 0;
        while at < group.len() {
            let (x, y) = (group[at] % n, group[at] / n);
            for b in y.saturating_sub(1)..=(y + 1).min(n - 1) {
                for a in x.saturating_sub(1)..=(x + 1).min(n - 1) {
                    if std::mem::take(&mut remaining[b * n + a]) {
                        group.push(b * n + a);
                    }
                }
            }
            at += 1;
        }
        group.sort_unstable();
        result.push(group);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflected_edges_and_diagonal_connections() {
        let v = [1., 0., 0., 0., 0., 0., 0., 0., 0.];
        assert_eq!(mean(&v, 3)[0], 4. / 9.);
        assert_eq!(maximum(&v, 3), [1., 1., 0., 1., 1., 0., 0., 0., 0.]);
        assert!((gauss(&v, 1.25).iter().sum::<f64>() - 1.).abs() < 1e-12);
        assert_eq!(
            components(&[true, false, false, false, true, false, false, false, true]),
            [vec![0, 4, 8]]
        );
        assert_eq!(percentile(&[3., 1., 2., 0.], 25.), 0.75);
    }
}
