use super::{distance, index, layers::layers, pair, sigmoid, view, views, Image, Layer, Rgb};
use std::sync::LazyLock;

static MODEL: LazyLock<Vec<Layer>> = LazyLock::new(|| layers(include_bytes!("net4000.bin")));

fn encode(raw: &Image<3>, r: f32) -> Image<12> {
    let d = Image::new(48, |y, x| [distance(y, x) / r]);
    let mut sum = [0.; 3];
    let mut mass = 0.;
    for (a, &[dist]) in raw.data.iter().zip(&d.data) {
        let weight = f64::from(((dist - 1.) * 10.).clamp(0., 1.));
        mass += weight;
        for c in 0..3 {
            sum[c] += f64::from(a[c]) * weight;
        }
    }
    let dc = sum.map(|v| (v / mass) as f32);
    // The 5×5 baseline mirrors across the outermost pixel centres,
    // unlike the clipped box filters in the other two architectures.
    let reflect = |i: usize| {
        let j = i.abs_diff(2);
        j.min(2 * 47 - j)
    };
    Image::new(48, |y, x| {
        let mut local = [0.; 3];
        for v in y..y + 5 {
            for u in x..x + 5 {
                let p = raw.at(reflect(v), reflect(u));
                for c in 0..3 {
                    local[c] += p[c];
                }
            }
        }
        let a = raw.at(y, x);
        let dist = d.at(y, x)[0];
        let mut f = [0.; 12];
        for c in 0..3 {
            f[c] = a[c] * 2. - 1.;
            f[c + 3] = (a[c] - dc[c]) * 4.;
            f[c + 6] = (a[c] - local[c] / 25.) * 8.;
        }
        f[9] = dist.min(1.35);
        f[10] = ((1. - dist) * 5.).clamp(0., 1.);
        f[11] = ((a[0] + a[1] + a[2]) / 3.).max(0.003).ln() * 0.5;
        f
    })
}

fn forward(features: &Image<12>) -> Image<5> {
    let w = &MODEL;
    let a: Image<16> = pair(features, w, 0.1);
    let b: Image<24> = pair(&a.half(), &w[2..], 0.1);
    let c: Image<32> = pair(&b.half(), &w[4..], 0.1);
    let deep: Image<40> = pair(&c.half(), &w[6..], 0.1);
    let coarse: Image<32> = pair::<72, _>(&deep.up(false).cat(&c), &w[8..], 0.1);
    let mid: Image<24> = pair::<56, _>(&coarse.up(false).cat(&b), &w[10..], 0.1);
    let detail: Image<16> = pair::<40, _>(&mid.up(false).cat(&a), &w[12..], 0.1);
    detail.conv(&w[14], 1, 1.)
}

pub(super) fn predict(raw: &[Rgb], r: usize) -> Vec<[f64; 6]> {
    let mut out = vec![[0.; 6]; 97 * 97];
    let mut squares = vec![[0.; 3]; 49 * 49];
    let predictions = views(8, |k| {
        // Transform around the *pixel* at (24,24), then omit the last row
        // and column. The omitted predictions contribute zeros to the mean
        // and population variance, just as in the padded reference.
        let patch = Image::new(48, |y, x| {
            let (v, u) = view(49, y, x, k);
            raw[index(49, v, u)].map(|a| (a / 255.) as f32)
        });
        forward(&encode(&patch, r as f32))
    });
    for (k, pred) in predictions {
        for y in 0..48 {
            for x in 0..48 {
                let (v, u) = view(49, y, x, k);
                let p = &mut out[index(49, v, u)];
                let z = pred.at(y, x);
                for c in 0..3 {
                    let delta = f64::from(z[c] * 0.15);
                    p[c] += delta / 8.;
                    squares[v * 49 + u][c] += delta * delta / 8.;
                }
                p[3] += f64::from(sigmoid(z[3] - 3.)) / 8.;
                p[4] += f64::from(sigmoid(z[4] - 2.)) / 8.;
            }
        }
    }
    for (i, second) in squares.iter().enumerate() {
        let p = &mut out[index(49, i / 49, i % 49)];
        for c in 0..3 {
            p[5] += (second[c] - p[c] * p[c]).max(0.).sqrt() / 3.;
        }
    }
    out
}
