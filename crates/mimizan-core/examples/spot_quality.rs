//! Offline, paired first-click benchmark. No input files or recipe required:
//! cargo run --offline --release --locked -p mimizan-core --example spot_quality
//! Add `-- --detail` to see every case, including losses and no-ops.
//!
//! All errors are in linear RGB (one plane repeated for B&W), without clipping.
//! Each scene × seed × defect has equal weight, irrespective of the brush area.
//! Measure the actual damage separately from collateral changes inside the click.
//! This complements `spot_check` on photographs; it is not a sensor simulation.

use mimizan_core::{
    plane::Plane,
    separate::{from_channels, Separation},
    spot::{Medium, Spot},
};

// Odd dimensions put the origin on a pixel centre. Even the largest click is
// a valid recipe (diameter <= 2% of the long side). Keep the full search halo.
const W: usize = 1201;
const H: usize = 193;

fn xy(i: usize) -> (f64, f64) {
    ((i % W) as f64 - (W / 2) as f64, (i / W) as f64 - (H / 2) as f64)
}

#[derive(Clone, Copy, Debug)]
enum Scene {
    Ramp,
    Grain,
    Edge,
    Wire,
    Weave,
}

fn original(scene: Scene, mut seed: u32, colour: bool) -> Separation {
    // Fixed generator and draw order, independent of thread count and mode.
    let mut noise = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        f64::from(seed) / 2147483648. - 1.
    };
    let mut rgb = [(); 3].map(|_| Plane::zeros(W, H));
    for i in 0..W * H {
        let (x, y) = xy(i);
        let t = x - 0.63 * y;
        let (mut l, tint, grain) = match scene {
            Scene::Ramp => (0.42 + 0.22 * ((x + y) / 48.).tanh(), 0.08 * (y / 40.).tanh(), 0.003),
            Scene::Grain => (0.38, 0.05, 0.065),
            // Isoluminant red/blue edge on colour, tonal step on monochrome.
            Scene::Edge if colour => (0.43, 0.24 * t.tanh(), 0.01),
            Scene::Edge => (0.43 + 0.24 * t.tanh(), 0., 0.01),
            Scene::Wire => (0.55 - 0.36 * (-t * t / 1.8).exp(), -0.06, 0.013),
            Scene::Weave => (0.4 + 0.1 * (1.4 * t).sin() * (0.9 * y).cos(), 0.1 * (x + y).sin(), 0.02),
        };
        l += grain * noise();
        let (a, b) = (grain * noise() * 0.5, grain * noise() * 0.5);
        let values = if colour { [l + tint + a, l + b, l - tint - a] } else { [l; 3] };
        for (plane, v) in rgb.iter_mut().zip(values) {
            plane.data[i] = v;
        }
    }
    from_channels(rgb, None)
}

#[derive(Clone, Copy, Debug)]
enum Defect {
    Hot,
    Dust,
    Shadow,
    Scratch,
    Blot,
}

impl Defect {
    fn radius(self) -> f64 {
        match self {
            Self::Hot => 2.25,
            Self::Dust => 5.25,
            Self::Shadow => 7.25,
            Self::Scratch => 9.25,
            Self::Blot => 11.75,
        }
    }

    // Signed opacity: positive blocks light, negative mixes in white.
    fn opacity(self, x: f64, y: f64) -> f64 {
        match self {
            Self::Hot => -f64::from(x == 0. && y == 0.),
            Self::Dust => 0.9 * (3.2 - (x - 0.8).hypot(y + 0.6)).clamp(0., 1.),
            Self::Shadow => 0.35 * (1. - ((x + 1.).powi(2) + y * y) / 36.).max(0.).powi(2),
            Self::Scratch => -0.85 * (1.5 - (x - 0.5 * y).abs()).clamp(0., 1.) * (7. - y.abs()).clamp(0., 1.),
            Self::Blot => 0.99 * (8.5 - x.hypot(y)).clamp(0., 1.),
        }
    }
}

fn rgb(s: &Separation, i: usize) -> [f64; 3] {
    let (l, a, b) = (s.lum.data[i], s.c1.data[i], s.c2.data[i]);
    [l - a + 2. * b, l + a, l - a - 2. * b]
}

#[derive(Default)]
struct Energy {
    sum: f64,
    n: usize,
}

impl Energy {
    fn add(&mut self, v: f64) {
        self.sum += v * v;
        self.n += 1;
    }

    fn rms(&self) -> f64 {
        (self.sum / self.n as f64).sqrt()
    }
}

#[derive(Default)]
struct Scores {
    before: Energy,
    after: Energy,
    collateral: Energy,
    seam: Energy,
    original_detail: Energy,
    repaired_detail: Energy,
}

fn measure(clean: &Separation, medium: Medium, colour: bool, defect: Defect) -> Scores {
    let r = defect.radius();
    let spot = Spot { ordered: true, d: 2. * r / W as f64, points: vec![[0., 0.]] };
    spot.validate().unwrap();
    let mut bad = clean.clone();
    let mut damaged = vec![false; W * H];
    for (i, hit) in damaged.iter_mut().enumerate() {
        let (x, y) = xy(i);
        let a = defect.opacity(x, y);
        if a != 0. {
            assert!(x * x + y * y < r * r);
            *hit = true;
            bad.lum.data[i] = bad.lum.data[i] * (1. - a.abs()) + (-a).max(0.);
            bad.c1.data[i] *= 1. - a.abs();
            bad.c2.data[i] *= 1. - a.abs();
        }
    }
    let mut healed = bad.clone();
    if colour {
        medium.heal_separation(&mut healed, &[spot], 1);
    } else {
        medium.heal_plane(&mut healed.lum, &[spot], 1);
    }

    let mut scores = Scores::default();
    let inside = |i| {
        let (x, y) = xy(i);
        x * x + y * y <= r * r
    };
    for i in 0..W * H {
        if !inside(i) {
            for (p, q) in [(&healed.lum, &bad.lum), (&healed.c1, &bad.c1), (&healed.c2, &bad.c2)] {
                assert_eq!(p.data[i].to_bits(), q.data[i].to_bits(), "{medium:?} {defect:?} outside {i}");
            }
            continue;
        }
        let (src, input, out) = (rgb(clean, i), rgb(&bad, i), rgb(&healed, i));
        for c in 0..3 {
            assert!((0.0..=1.0).contains(&out[c]), "{medium:?} {defect:?} RGB {out:?} at {i}");
            if damaged[i] {
                scores.before.add(input[c] - src[c]);
                scores.after.add(out[c] - src[c]);
            } else {
                scores.collateral.add(out[c] - src[c]);
            }
            // Compare gradients across both the defect and brush outlines
            // against the true edge there. Texture uses only interior pairs.
            for j in [i - 1, i + 1, i - W, i + W] {
                let a = src[c] - rgb(clean, j)[c];
                let b = out[c] - rgb(&healed, j)[c];
                if !inside(j) || (damaged[i] && !damaged[j]) {
                    scores.seam.add(b - a);
                } else if damaged[i] && damaged[j] && i < j {
                    scores.original_detail.add(a);
                    scores.repaired_detail.add(b);
                }
            }
        }
    }
    scores
}

fn main() {
    use Defect::*;
    use Scene::*;
    let detail = std::env::args().any(|s| s == "--detail");
    println!("Mean linear RMSE on damage (before -> after), clean brush area, and seam gradients.");
    println!("Texture mismatch: mean |clean - repaired| / max(clean, repaired) for interior");
    println!("RMS gradients (excludes single pixels). Lower errors are better.");
    for (name, medium, colour) in [
        ("Film B&W", Medium::Film, false),
        ("Film RGB", Medium::ColourFilm, true),
        ("Digital B&W", Medium::Digital, false),
        ("Digital RGB", Medium::Digital, true),
    ] {
        let (mut n, mut improved, mut halved, mut textured) = (0, 0, 0, 0);
        let (mut before, mut after, mut collateral, mut seam, mut texture) = (0., 0., 0., 0., 0.);
        for seed in [17, 811, 9451] {
            for scene in [Ramp, Grain, Edge, Wire, Weave] {
                let clean = original(scene, seed, colour);
                for defect in [Hot, Dust, Shadow, Scratch, Blot] {
                    let s = measure(&clean, medium, colour, defect);
                    let (a, b, c, d) = (s.before.rms(), s.after.rms(), s.collateral.rms(), s.seam.rms());
                    n += 1;
                    improved += usize::from(b < a);
                    halved += usize::from(b <= 0.5 * a);
                    before += a;
                    after += b;
                    collateral += c;
                    seam += d;
                    let ratio =
                        (s.original_detail.n > 0).then(|| s.repaired_detail.rms() / s.original_detail.rms());
                    if let Some(r) = ratio {
                        textured += 1;
                        // Penalise smoothing and oversharpening symmetrically;
                        // a near-flat ramp must not dominate the whole suite.
                        texture += 100. * (r - 1.).abs() / r.max(1.);
                    }
                    if detail {
                        let ratio = ratio.map_or_else(|| "-".into(), |r| format!("{r:.3}"));
                        println!(
                            "{name} {seed} {scene:?} {defect:?}: {a:.6} -> {b:.6} \
                             collateral {c:.6} seam {d:.6} texture ratio {ratio}"
                        );
                    }
                }
            }
        }
        let count = f64::from(n);
        println!(
            "{name:11} {improved}/{n} improved ({halved} at least halved)  {:.6} -> {:.6}  \
             collateral {:.6}  seam {:.6}  texture {:.2}%",
            before / count,
            after / count,
            collateral / count,
            seam / count,
            texture / f64::from(textured)
        );
        assert!(after < before && (collateral + seam + texture).is_finite(), "{name}");
    }
}
