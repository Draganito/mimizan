use super::*;
use crate::spot::{lay, FilmMut};

const W: usize = 2101;
const H: usize = 257;

fn fixture(colour: bool, mono: bool) -> Vec<Plane> {
    let mut planes = vec![Plane::zeros(W, H); if mono { 1 } else { 3 }];
    for y in 0..H as i32 {
        for i in 0..W {
            let x = (i as i32 - (W / 2) as i32 + 128).rem_euclid(257);
            let mark = (32 - (x - 129).pow(2) - 2 * (y - 128).pow(2)).max(0);
            let pixel = from_fn(|c| {
                let c = if colour { c as i32 } else { 0 };
                let grain = (x * 619 + y * 941 + x * y * 73 + c * 397) % 2609 - 1304;
                linear(f64::from(21500 + 6800 * c + 71 * y + 18 * x + grain - mark * 640) / 257.)
            });
            for (p, v) in planes.iter_mut().zip(opponent(pixel)) {
                p.data[y as usize * W + i] = v;
            }
        }
    }
    planes
}

fn film(planes: &[Plane]) -> Film<'_> {
    Film { planes: planes.iter().collect() }
}

fn apply(medium: Medium, planes: &mut [Plane], on: &mut Vec<Patch>, spots: &[Spot]) {
    let plan = medium.change(&film(planes), on, spots, 1);
    lay(&mut FilmMut { planes: planes.iter_mut().collect() }, on, plan);
}

#[test]
fn reads_old_spots_without_upgrading_and_keeps_paths_on_their_solver() {
    let json = r#"{"d":0.01,"points":[[0.0,0.0]],"ordered":true}"#;
    let old: Spot = serde_json::from_str(json).unwrap();
    assert!(!old.adaptive);
    assert_eq!(serde_json::to_string(&old).unwrap(), json);
    let new = Spot::stroke(old.d, old.points.clone(), true);
    let path = Spot::stroke(old.d, vec![[0., 0.], [0.01, 0.]], true);
    assert!(!path.adaptive);
    let frame = Frame::of(W, H, 1).unwrap();
    for radius in [6.99, 7., 12., 21., 21.01] {
        assert!(Click::new(&old, &frame, radius).is_none());
        assert!(Click::new(&path, &frame, radius).is_none());
        assert_eq!(Click::new(&new, &frame, radius).is_some(), (7.0..=21.0).contains(&radius));
    }
}

#[test]
fn a_fractional_click_at_the_corner_preserves_headroom_and_the_exact_mask() {
    let original = Plane::from_vec(W, 17, vec![1.75; W * 17]);
    let diameter = 23.7;
    let click = Spot::stroke(
        diameter / W as f64,
        vec![[(0.2 - W as f64 / 2.) / W as f64, (0.4 - 8.5) / W as f64]],
        true,
    );
    let mut plane = original.clone();
    let heal = |p: &mut Plane| Medium::Film.heal_plane(p, std::slice::from_ref(&click), 1);
    assert_eq!(heal(&mut plane).pixels, 0);
    assert!(plane == original);
    plane.data[0] = -0.002;
    let damaged = plane.clone();
    assert!(heal(&mut plane).pixels > 0);
    for (i, &v) in plane.data.iter().enumerate() {
        assert!(v.is_finite());
        let distance = (i as f64 % W as f64 + 0.3).hypot((i / W) as f64 + 0.1);
        if distance >= diameter / 2. {
            assert_eq!(v.to_bits(), damaged.data[i].to_bits());
        }
    }
    assert!(plane.data[0] > 1.);
}

// From the independent 28C pipeline on a textured ramp with a defect
// one pixel off centre. Check the rendered codes and total change,
// not just that the model ran. Allow for f32 convolution rounding.
#[test]
fn matches_lab_and_repeats_without_accumulation() {
    for (medium, mono, r, center, total) in [
        (Medium::Digital, false, 7, [33282, 40210, 43788], [738406, 743278, 727808]),
        (Medium::Digital, true, 12, [30910; 3], [718555; 3]),
        (Medium::ColourFilm, false, 15, [32689, 39814, 46035], [804442, 810060, 815481]),
        (Medium::Film, false, 21, [32736; 3], [724547; 3]),
    ] {
        let mut planes = fixture(!mono && medium != Medium::Film, mono);
        let original = planes.clone();
        let click = Spot::stroke(2. * r as f64 / W as f64, vec![[0., 0.]], medium != Medium::Digital);
        click.validate().unwrap();
        let json = serde_json::to_string(&click).unwrap();
        let restored: Spot = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, click);
        let mut on = vec![];
        apply(medium, &mut planes, &mut on, &[restored]);
        assert!(on[0].did().pixels > 0);
        let code = |p: &[Plane], i| {
            let l = p[0].data[i];
            let (a, b) = if mono { (0., 0.) } else { (p[1].data[i], p[2].data[i]) };
            [l - a + 2. * b, l + a, l - a - 2. * b].map(|v| (srgb(v) * 257.).round() as i32)
        };
        let mut changed = [0; 3];
        for i in 0..W * H {
            if (i % W).abs_diff(W / 2).pow(2) + (i / W).abs_diff(H / 2).pow(2) >= r * r {
                for (a, b) in planes.iter().zip(&original) {
                    assert_eq!(a.data[i].to_bits(), b.data[i].to_bits());
                }
            } else {
                let delta = code(&planes, i);
                let before = code(&original, i);
                for c in 0..3 {
                    changed[c] += (delta[c] - before[c]).abs();
                }
            }
        }
        let got = code(&planes, W * H / 2);
        for c in 0..3 {
            assert!((got[c] - center[c]).abs() <= 2, "{medium:?}: {got:?} vs {center:?}");
            assert!((changed[c] - total[c]).abs() <= 100, "{medium:?}: {changed:?} vs {total:?}");
        }
        let repeats = vec![click; 100];
        assert!(medium.change(&film(&planes), &on, &repeats, 1).is_empty());
        apply(medium, &mut planes, &mut on, &[]);
        assert!(on.is_empty() && planes == original);
    }
}
