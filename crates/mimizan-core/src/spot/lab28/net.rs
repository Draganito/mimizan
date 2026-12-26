//! CPU inference for the frozen spot-repair models. The public boundary
//! uses 97×97 sRGB patches in code values; the networks run in f32.

mod contour;
mod grain;
mod layers;
mod pixel;
#[cfg(test)]
mod tests;

use super::{Fields, Rgb};
use layers::{Image, Layer};
use rayon::prelude::*;

pub(super) fn contours(raw: &[Rgb]) -> Fields {
    contour::fields(raw)
}

/// RGB correction in unit-range coordinates, alpha, opacity, uncertainty.
pub(super) fn predict(raw: &[Rgb], r: usize) -> Vec<[f64; 6]> {
    grain::predict(raw, r)
}

/// Blend [original, current, protected, anchored, enriched] at 16-bit precision.
pub(super) fn mix(stack: [&[Rgb]; 5], r: usize) -> Vec<Rgb> {
    pixel::mix(stack, r)
}

fn index(side: usize, y: usize, x: usize) -> usize {
    let offset = (97 - side) / 2;
    (y + offset) * 97 + x + offset
}

fn distance(y: usize, x: usize) -> f32 {
    (y as f32 - 24.).hypot(x as f32 - 24.)
}

// Indexed collection restores view order before any floating-point
// reduction, independent of worker count or nested parallelism.
fn views<T: Send>(
    count: usize,
    predict: impl Fn(usize) -> T + Send + Sync,
) -> impl Iterator<Item = (usize, T)> {
    (0..count).into_par_iter().map(predict).collect::<Vec<_>>().into_iter().enumerate()
}

// Map coordinates in the model's transformed view back to the patch.
fn view(side: usize, y: usize, x: usize, k: usize) -> (usize, usize) {
    let (y, x) = if k & 4 != 0 { (x, y) } else { (y, x) };
    let flip = |i, bit| if k & bit != 0 { side - 1 - i } else { i };
    (flip(y, 1), flip(x, 2))
}

fn sigmoid(x: f32) -> f32 {
    1. / (1. + (-x).exp())
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    (r + 2. * g + b) * 0.25
}

fn pair<const I: usize, const O: usize>(x: &Image<I>, w: &[Layer], leak: f32) -> Image<O> {
    x.conv::<O>(&w[0], 1, leak).conv(&w[1], 1, leak)
}
