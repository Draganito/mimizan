use super::{contours, index, mix, predict, Rgb};
use std::array::from_fn;

// All outputs, not just a handful of sampled pixels, from export.py
// --reference. No Python or torch dependency in the Rust test suite.
const REFERENCE: &[u8] = include_bytes!("reference.bin");
const GRAIN_END: usize = 49 * 49 * 6 * 4;
const PIXEL_END: usize = GRAIN_END + 49 * 49 * 3 * 2;

fn patch(amount: i32) -> Vec<Rgb> {
    (0..97 * 97)
        .map(|i: i32| {
            let (y, x) = (i / 97, i % 97);
            let mark = (49 - (x - 50).pow(2) - 2 * (y - 47).pow(2)).max(0);
            from_fn(|c| {
                let c = c as i32;
                let texture = (x * 677 + y * 157 * (c + 1)) % 1979;
                let base = 15000 + x * 131 + y * 97 + c * 2023 + texture;
                f64::from(base - mark * amount) / 257.
            })
        })
        .collect()
}

fn check_floats(actual: impl Iterator<Item = f64>, bytes: &[u8], tolerance: f64) {
    let mut expected = bytes.as_chunks::<4>().0.iter();
    let mut peak: f64 = 0.;
    for value in actual {
        let reference = f32::from_le_bytes(*expected.next().unwrap());
        let error = (value - f64::from(reference)).abs();
        assert!(error.is_finite());
        peak = peak.max(error);
    }
    assert_eq!(expected.len(), 0);
    assert!(peak <= tolerance, "maximum absolute error: {peak}");
}

#[test]
fn residual_and_uncertainty_match_eval18() {
    let out = predict(&patch(430), 15);
    assert_eq!(out.len(), 97 * 97);
    for (i, p) in out.iter().enumerate() {
        if !(24..73).contains(&(i / 97)) || !(24..73).contains(&(i % 97)) {
            assert_eq!(*p, [0.; 6]);
        }
    }
    let crop = (0..49 * 49).flat_map(|i| out[index(49, i / 49, i % 49)]);
    check_floats(crop, &REFERENCE[..GRAIN_END], 0.00001);
}

#[test]
fn blending_matches_pixel22() {
    let stack = [430, 240, 70, 0, -50].map(patch);
    let out = mix(stack.each_ref().map(Vec::as_slice), 15);
    assert_eq!(out.len(), 97 * 97);
    let mut expected = REFERENCE[GRAIN_END..PIXEL_END].as_chunks::<2>().0.iter();
    for (i, p) in out.iter().enumerate() {
        let (y, x) = (i / 97, i % 97);
        if y.abs_diff(48).pow(2) + x.abs_diff(48).pow(2) >= 15 * 15 {
            assert_eq!(*p, stack[0][i]);
        }
        if (24..73).contains(&y) && (24..73).contains(&x) {
            for &value in p {
                let reference = u16::from_le_bytes(*expected.next().unwrap());
                assert!(((value * 257.).round() - f64::from(reference)).abs() <= 1.);
            }
        }
    }
    assert_eq!(expected.len(), 0);
}

#[test]
fn both_fields_match_method24() {
    let out = contours(&patch(430));
    assert!(out.iter().all(|field| field.len() == 63 * 63));
    check_floats(out.into_iter().flatten().flatten(), &REFERENCE[PIXEL_END..], 0.001);
}
