use super::{distance, index, layers::layers, luma, pair, view, views, Image, Layer, Rgb};
use std::{array::from_fn, sync::LazyLock};

static MODEL: LazyLock<Vec<Layer>> = LazyLock::new(|| layers(include_bytes!("m1-800.bin")));

fn encode(stack: [&[Rgb]; 5], r: f32) -> Image<21> {
    let light = Image::new(49, |y, x| {
        let i = index(49, y, x);
        stack.map(|a| luma(a[i].map(|v| v as f32)))
    });
    let fine = light.avg(3, 1, false);
    let broad = light.avg(9, 1, false);
    let difference = Image::new(49, |y, x| {
        let v = light.at(y, x);
        [v[0] - v[1]]
    })
    .avg(5, 1, false);
    let mut sum = 0.;
    let mut count = 0.;
    for y in 0..49 {
        for x in 0..49 {
            if (r..r + 5.).contains(&distance(y, x)) {
                sum += f64::from((light.at(y, x)[0] - fine.at(y, x)[0]).abs());
                count += 1.;
            }
        }
    }
    let noise = ((sum / count) as f32).clamp(1.25, 25.);
    let norm = |v: f32| (v / (noise + 2.)).asinh() * 0.6;
    Image::new(49, |y, x| {
        let i = index(49, y, x);
        let v = light.at(y, x);
        let mut f = [0.; 21];
        for (j, c) in [0, 2, 3, 4].into_iter().enumerate() {
            f[j] = norm(v[c] - v[1]);
        }
        for c in 0..5 {
            f[4 + c] = norm(v[c] - fine.at(y, x)[c]);
            f[9 + c] = norm(v[c] - broad.at(y, x)[c]);
        }
        for c in 0..3 {
            f[14 + c] = norm(stack[0][i][c] as f32 - stack[1][i][c] as f32);
        }
        f[17] = norm(difference.at(y, x)[0]);
        f[18] = (distance(y, x) / r - 0.6).clamp(-1., 1.);
        f[19] = v[0] / 128. - 1.;
        f[20] = noise / 8. - 1.;
        f
    })
}

fn forward(features: &Image<21>) -> Image<5> {
    let w = &MODEL;
    let local: Image<16> = pair(features, w, 0.12);
    let context: Image<24> = pair(&local.avg(3, 2, true), &w[2..], 0.12);
    let both: Image<40> = local.cat(&context.up(true));
    pair::<40, 16>(&both, &w[4..], 0.12).conv(&w[6], 1, 1.)
}

pub(super) fn mix(stack: [&[Rgb]; 5], r: usize) -> Vec<Rgb> {
    let features = encode(stack, r as f32);
    let mut logits = vec![[0.; 5]; 49 * 49];
    let predictions = views(4, |k| {
        let input = Image::new(49, |y, x| {
            let (v, u) = view(49, y, x, k);
            features.at(v, u)
        });
        forward(&input)
    });
    for (k, pred) in predictions {
        for y in 0..49 {
            for x in 0..49 {
                let (v, u) = view(49, y, x, k);
                for (a, b) in logits[v * 49 + u].iter_mut().zip(pred.at(y, x)) {
                    *a += 0.25 * b;
                }
            }
        }
    }
    let mut out = stack[0].to_vec();
    for (j, z) in logits.iter().enumerate() {
        let (y, x) = (j / 49, j % 49);
        let cover = (r as f32 - distance(y, x)).clamp(0., 1.);
        if cover == 0. {
            continue;
        }
        let i = index(49, y, x);
        let peak = z.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let weights = z.map(|a| (a - peak).exp());
        let total = weights.iter().sum::<f32>();
        out[i] = from_fn(|c| {
            let raw = stack[0][i][c] as f32;
            let mut shift = 0.;
            for t in 1..5 {
                shift += (stack[t][i][c] as f32 - raw) * (weights[t] / total);
            }
            let code = (raw + shift * cover).clamp(0., 255.);
            f64::from((code * 257.).round_ties_even()) / 257.
        });
    }
    out
}
