use super::{index, layers::layers, luma, sigmoid, view, views, Fields, Image, Layer, Rgb};
use std::sync::LazyLock;

static MODELS: LazyLock<[Vec<Layer>; 2]> = LazyLock::new(|| {
    [layers(include_bytes!("contour0-3000.bin")), layers(include_bytes!("contour2-2000.bin"))]
});

fn encode(raw: &Image<3>) -> (Image<18>, Image<3>) {
    let fine = raw.avg(3, 1, false);
    let mid = raw.avg(7, 1, false);
    let base = raw.avg(15, 1, false);
    let light = Image::new(81, |y, x| [luma(raw.at(y, x))]);
    let smooth = light.avg(3, 1, false);
    let chroma = Image::new(81, |y, x| {
        let a = raw.at(y, x);
        let l = light.at(y, x)[0];
        [((a[0] - l).abs() + (a[1] - l).abs() + (a[2] - l).abs()) / 3.]
    })
    .avg(5, 1, false);
    let noise = Image::new(81, |y, x| {
        let a = raw.at(y, x);
        let b = fine.at(y, x);
        [luma(std::array::from_fn(|c| a[c] - b[c])).abs()]
    })
    .avg(11, 1, false);
    let features = Image::new(81, |y, x| {
        let a = raw.at(y, x);
        let b = base.at(y, x);
        let scale = noise.at(y, x)[0] + 1.6;
        let norm = |v: f32| (v / scale).asinh() * 0.5;
        let mut f = [0.; 18];
        for c in 0..3 {
            f[c] = norm(a[c] - fine.at(y, x)[c]);
            f[3 + c] = norm(a[c] - mid.at(y, x)[c]);
            f[6 + c] = norm(a[c] - b[c]);
            f[10 + c] = (a[c] - b[c]) / 48.;
            f[13 + c] = (a[c] - 128.) / 128.;
        }
        f[9] = norm(smooth.at(y, x)[0] - luma(b));
        f[16] = (scale / 8.).ln();
        f[17] = (chroma.at(y, x)[0] + 1.).ln() * 0.35;
        f
    });
    (features, base)
}

fn forward(features: &Image<18>, w: &[Layer]) -> Image<6> {
    // Only the central 63×63 field is retained. After the first padded
    // convolution we can discard the halo as each layer consumes it:
    // 81 → 79 → 75 → 69 → 65 → 63. Crop the skip connection accordingly.
    let front = features.conv::<20>(&w[0], 1, 0.1).valid::<20>(&w[1], 1, 0.1);
    let wide = front.valid::<24>(&w[2], 2, 0.1).valid::<24>(&w[3], 3, 0.1).valid::<20>(&w[4], 2, 0.1);
    let skip = Image::new(65, |y, x| front.at(y + 7, x + 7));
    let both: Image<40> = skip.cat(&wide);
    both.valid::<24>(&w[5], 1, 0.1).conv(&w[6], 1, 1.)
}

pub(super) fn fields(raw: &[Rgb]) -> Fields {
    let mut fields = std::array::from_fn(|_| vec![[0.; 4]; 63 * 63]);
    let predictions = views(4, |k| {
        let input = Image::new(81, |y, x| {
            let (y, x) = view(81, y, x, k);
            raw[index(81, y, x)].map(|v| v as f32)
        });
        // Both networks see exactly the same features, including any
        // rounding from accumulating pooling windows in this orientation.
        let (features, base) = encode(&input);
        let (a, b) = rayon::join(|| forward(&features, &MODELS[0]), || forward(&features, &MODELS[1]));
        (input, base, [a, b])
    });
    for (k, (input, base, models)) in predictions {
        for (out, z) in fields.iter_mut().zip(models) {
            for y in 9..72 {
                for x in 9..72 {
                    let (v, u) = view(81, y, x, k);
                    let p = &mut out[(v - 9) * 63 + u - 9];
                    let h = z.at(y - 9, x - 9);
                    let a = input.at(y, x);
                    let b = base.at(y, x);
                    let alpha = sigmoid(h[1]);
                    p[0] += f64::from(h[0]) * 0.25;
                    for c in 0..3 {
                        let rec = a[c] + alpha * (b[c] - a[c]) + h[2] * 12. + h[c + 3] * 6.;
                        p[c + 1] += f64::from(rec) * 0.25;
                    }
                }
            }
        }
    }
    fields
}
