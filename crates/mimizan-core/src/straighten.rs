//! The straighten: a small turn of the upright negative about its centre,
//! and the largest window of the negative's own proportion inside the
//! turned picture. That window is the *frame*; the crop lives in it, and
//! everything after the crop sees a smaller negative and nothing else.
//!
//! The turn is the one step of the pipeline that interpolates before the
//! size step, so the two are done as one: [`warp`] maps every print pixel
//! back through the crop, the frame and the turn into the upright
//! negative and resamples there once: with the print's own kernel when
//! there is a size step, with [`STRAIGHTEN_KERNEL`] when the turn stands
//! alone ([`kernel_for`]), the support stretched by the reduction as
//! [`crate::resize`] stretches it.
//! At angle zero nothing here runs; the separable resize keeps its bytes.
//!
//! The angle is in degrees, clockwise positive on the screen (y down), and
//! is the turn given to the picture. A horizon that falls to the right is
//! put level by a negative angle.

use crate::plane::Plane;
use crate::recipe::CropRect;
use crate::resize::{PixelRect, PlaneWindow, ResampleKernel};
use rayon::prelude::*;

/// Widest turn a recipe accepts, degrees. Beyond it the picture is turned
/// by 90° instead.
pub const ANGLE_LIMIT: f64 = 45.0;

/// The kernel a turn without a size step resamples with. Measured
/// against a scene rendered at eight times the negative's resolution
/// (the truth for a level sensor) and on a real negative turned there and
/// back: the B-spline the print defaults to keeps half of the fine
/// detail's energy at scale 1 and a fifth less grain; Catmull-Rom has
/// the lowest total error at the usual 0.5–5° (0.0163 against 0.0276 for
/// the B-spline, RMSE on [0,1]), keeps 85–93 % of the detail, and
/// overshoots a hard highlight by under 1 %. Lanczos3 keeps 94–98 % but
/// overshoots by 2–4 %; Mitchell keeps 71–83 %; area aliases. At 1:1 the
/// picture was never resampled before, so the kernel nearest to that is
/// the one the turn takes.
pub const STRAIGHTEN_KERNEL: ResampleKernel = ResampleKernel::CatmullRom;

/// How far a map's scale may be from one and still be no size step: a
/// turn's sine and cosine give a scale of one to the last bits, not one.
const NO_SIZE_STEP: f64 = 1e-6;

/// The kernel the one warp through `map` uses for the picture: the
/// recipe's `resample` when the map has a size step, [`STRAIGHTEN_KERNEL`]
/// when it is a turn alone (both scales one). The mask keeps its own.
pub fn kernel_for(map: &Affine, resample: ResampleKernel) -> ResampleKernel {
    let (sx, sy) = map.scales();
    if (sx - 1.0).abs() < NO_SIZE_STEP && (sy - 1.0).abs() < NO_SIZE_STEP {
        STRAIGHTEN_KERNEL
    } else {
        resample
    }
}

/// `true` when `angle` asks for a turn at all. Angles below a thousandth
/// of a degree are zero: on a 10 000-pixel side that is less than a tenth
/// of a pixel at the corner.
pub fn turns(angle: f64) -> bool {
    angle.is_finite() && angle.abs() >= 1e-3
}

/// Scale of the frame against the upright negative: the largest rectangle
/// of the negative's proportion that fits inside the negative turned by
/// `angle`, as a fraction of the negative's sides. One at angle zero.
pub fn inscribed_scale(w: usize, h: usize, angle: f64) -> f64 {
    if !turns(angle) || w == 0 || h == 0 {
        return 1.0;
    }
    let (sin, cos) = angle.to_radians().abs().sin_cos();
    let (w, h) = (w as f64, h as f64);
    // Each corner of the inscribed rectangle, turned back, must lie inside
    // the negative: the width bound and the height bound.
    let by_w = w / (w * cos + h * sin);
    let by_h = h / (w * sin + h * cos);
    by_w.min(by_h).clamp(0.0, 1.0)
}

/// The frame: the upright negative's `w×h` turned by `angle` and cut to
/// the largest window of its own proportion, whole pixels, rounded down so
/// every corner stays inside the turned picture. `(w, h)` at angle zero.
pub fn frame_size(w: usize, h: usize, angle: f64) -> (usize, usize) {
    if !turns(angle) {
        return (w, h);
    }
    let s = inscribed_scale(w, h, angle);
    let fw = ((w as f64 * s).floor() as usize).clamp(1, w.max(1));
    let fh = ((h as f64 * s).floor() as usize).clamp(1, h.max(1));
    (fw, fh)
}

/// A map from one continuous pixel coordinate system to another:
/// `(x, y) ↦ (a·x + b·y + tx, c·x + d·y + ty)`. Pixel `i` spans
/// `[i, i+1)` and has its centre at `i + 0.5` on both sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Affine {
    /// The identity.
    pub const IDENTITY: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };

    /// Where `(x, y)` lands.
    #[inline]
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.b * y + self.tx, self.c * x + self.d * y + self.ty)
    }

    /// `self` after `inner`: `(self ∘ inner)(p) = self(inner(p))`.
    pub fn after(&self, inner: &Affine) -> Affine {
        Affine {
            a: self.a * inner.a + self.b * inner.c,
            b: self.a * inner.b + self.b * inner.d,
            c: self.c * inner.a + self.d * inner.c,
            d: self.c * inner.b + self.d * inner.d,
            tx: self.a * inner.tx + self.b * inner.ty + self.tx,
            ty: self.c * inner.tx + self.d * inner.ty + self.ty,
        }
    }

    /// Source distance covered by one destination pixel along x and y:
    /// above one when the map shrinks the picture.
    pub fn scales(&self) -> (f64, f64) {
        ((self.a * self.a + self.c * self.c).sqrt(), (self.b * self.b + self.d * self.d).sqrt())
    }

    /// The inverse, when there is one.
    pub fn inverse(&self) -> Option<Affine> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-300 || !det.is_finite() {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Affine { a, b, c, d, tx: -(a * self.tx + b * self.ty), ty: -(c * self.tx + d * self.ty) })
    }
}

/// The TIFF orientation as a map on continuous coordinates: from the
/// `w×h` sensor plane to the upright picture `orient(_, orientation)`
/// gives, pixel centres to pixel centres. Unknown values are upright.
pub fn orient_map(orientation: u16, w: usize, h: usize) -> Affine {
    let (w, h) = (w as f64, h as f64);
    let m = |a, b, c, d, tx, ty| Affine { a, b, c, d, tx, ty };
    match orientation {
        2 => m(-1.0, 0.0, 0.0, 1.0, w, 0.0),
        3 => m(-1.0, 0.0, 0.0, -1.0, w, h),
        4 => m(1.0, 0.0, 0.0, -1.0, 0.0, h),
        5 => m(0.0, 1.0, 1.0, 0.0, 0.0, 0.0),
        6 => m(0.0, -1.0, 1.0, 0.0, h, 0.0),
        7 => m(0.0, -1.0, -1.0, 0.0, h, w),
        8 => m(0.0, 1.0, -1.0, 0.0, 0.0, w),
        _ => Affine::IDENTITY,
    }
}

/// From the frame to the upright negative: the frame's centre is the
/// negative's centre, and the frame is turned back by `angle`. At angle
/// zero the frame is the negative and this is the identity.
pub fn frame_to_upright(w: usize, h: usize, angle: f64) -> Affine {
    if !turns(angle) {
        return Affine::IDENTITY;
    }
    let (fw, fh) = frame_size(w, h, angle);
    let (sin, cos) = angle.to_radians().sin_cos();
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let (fx, fy) = (fw as f64 / 2.0, fh as f64 / 2.0);
    // A picture turned clockwise by θ shows at frame point d the source
    // point R(−θ)·d: x' = x cos + y sin, y' = −x sin + y cos (y down).
    Affine { a: cos, b: sin, c: -sin, d: cos, tx: cx - fx * cos - fy * sin, ty: cy + fx * sin - fy * cos }
}

/// From a `dst_w×dst_h` picture to the window `(x, y, w, h)` it is the
/// fit of: the same centre mapping the separable resize uses.
pub fn window_to_frame(window: (usize, usize, usize, usize), dst_w: usize, dst_h: usize) -> Affine {
    let (x, y, w, h) = window;
    Affine {
        a: w as f64 / dst_w.max(1) as f64,
        b: 0.0,
        c: 0.0,
        d: h as f64 / dst_h.max(1) as f64,
        tx: x as f64,
        ty: y as f64,
    }
}

/// The print's map: from a `dst_w×dst_h` picture, through the crop window
/// on the frame and the frame's turn, into the upright `w×h` negative.
pub fn print_map(
    w: usize,
    h: usize,
    angle: f64,
    crop: Option<CropRect>,
    dst_w: usize,
    dst_h: usize,
) -> Affine {
    let (fw, fh) = frame_size(w, h, angle);
    let window = crate::print::source_window(fw, fh, crop);
    frame_to_upright(w, h, angle).after(&window_to_frame(window, dst_w, dst_h))
}

/// Taps along one axis for source centre `c` (index units), the kernel
/// stretched by `stretch`: first source index, then the folded weights.
/// Indices are clamped to `0..len` and their weights folded onto the edge
/// sample, as the separable resize does. A kernel that touches nothing
/// takes the nearest one.
/// The kernel is passed as its support and a function, so a warp's inner
/// loop runs one kernel without a match per tap.
#[inline]
fn axis_taps_with(
    c: f64,
    len: usize,
    kernel_support: f64,
    eval: &impl Fn(f64) -> f64,
    stretch: f64,
    w: &mut Vec<f64>,
) -> usize {
    w.clear();
    let support = kernel_support * stretch;
    // The kernels are zero at and beyond their support, so the taps are
    // the integers strictly inside `c ± support`: four for a cubic at
    // scale 1, not the six the rounded-out bounds would hold.
    let lo = (c - support).floor() as isize + 1;
    let hi = ((c + support).ceil() as isize - 1).max(lo);
    let last = len as isize - 1;
    let first = lo.clamp(0, last);
    let end = hi.clamp(0, last);
    let mut sum = 0.0;
    if lo >= 0 && hi <= last {
        // Interior: every tap its own sample, no folding.
        for j in lo..=hi {
            let d = j as f64 - c;
            let v = eval(if stretch == 1.0 { d } else { d / stretch });
            w.push(v);
            sum += v;
        }
    } else {
        w.resize((end - first + 1) as usize, 0.0);
        for j in lo..=hi {
            let d = j as f64 - c;
            let v = eval(if stretch == 1.0 { d } else { d / stretch });
            if v != 0.0 {
                let jc = j.clamp(0, last);
                w[(jc - first) as usize] += v;
                sum += v;
            }
        }
    }
    if sum.abs() < 1e-12 {
        w.clear();
        w.push(1.0);
        return c.round().clamp(0.0, last as f64) as usize;
    }
    for v in w.iter_mut() {
        *v /= sum;
    }
    first as usize
}

/// Taps of [`ResampleKernel::Area`] along one axis for source centre `c`
/// (index units), `stretch` being what one destination pixel covers on
/// that axis: first source index, then the weights.
///
/// Where the map reduces, the destination pixel covers `c ± stretch/2`
/// and every source pixel is weighed by the length it shares with that,
/// the span cut at the sensor's edge: the overlap weights of the
/// separable resize, to which this is equal at angle zero. Whole pixels
/// counted by their centres are not that: a box 2.5 wide then holds two
/// pixels or three, and the mean moves by up to a quarter of a pixel
/// from one print pixel to the next. Where the map does not reduce, the
/// tap is the pixel the centre falls in, the hold: a turn alone moves
/// no value, so a flag of the mask stays a flag.
#[inline]
fn area_axis_taps(c: f64, len: usize, stretch: f64, w: &mut Vec<f64>) -> usize {
    w.clear();
    let last = len as isize - 1;
    let nearest = |w: &mut Vec<f64>| {
        w.clear();
        w.push(1.0);
        c.round().clamp(0.0, last as f64) as usize
    };
    if stretch <= 1.0 + NO_SIZE_STEP {
        return nearest(w);
    }
    // Pixel `j` spans `j ± 1/2`.
    let left = (c - stretch / 2.0).max(-0.5);
    let right = (c + stretch / 2.0).min(len as f64 - 0.5);
    let first = ((left + 0.5).floor() as isize).clamp(0, last);
    let end = ((right + 0.5).ceil() as isize - 1).clamp(first, last);
    let mut sum = 0.0;
    for j in first..=end {
        let shared = (right.min(j as f64 + 0.5) - left.max(j as f64 - 0.5)).max(0.0);
        w.push(shared);
        sum += shared;
    }
    if sum < 1e-12 {
        return nearest(w);
    }
    for v in w.iter_mut() {
        *v /= sum;
    }
    first as usize
}

/// How far from a destination pixel's centre its taps along one axis
/// lie, in source pixels, the kernel stretched by `stretch`. The area
/// kernel's span, where it reduces, cuts a source pixel at each end and
/// reads that pixel whole: half a pixel more than the span.
fn reach(kernel: ResampleKernel, stretch: f64) -> f64 {
    if kernel == ResampleKernel::Area && stretch > 1.0 + NO_SIZE_STEP {
        0.5 * stretch + 0.5
    } else {
        kernel.support() * stretch
    }
}

/// Source pixels `warp` reads for destination `rect` through `map` with
/// `kernel`: `(x0, y0, x1, y1)`, half-open, clamped to the `src_w×src_h`
/// source. The map is affine, so the extremes lie at the corners.
pub fn footprint(
    map: &Affine,
    kernel: ResampleKernel,
    rect: PixelRect,
    src_w: usize,
    src_h: usize,
) -> (usize, usize, usize, usize) {
    if rect.w == 0 || rect.h == 0 || src_w == 0 || src_h == 0 {
        return (0, 0, 0, 0);
    }
    let (sx, sy) = map.scales();
    let (stretch_x, stretch_y) = (sx.max(1.0), sy.max(1.0));
    let (support_x, support_y) = (reach(kernel, stretch_x), reach(kernel, stretch_y));
    let corners = [
        (rect.x as f64 + 0.5, rect.y as f64 + 0.5),
        ((rect.x + rect.w) as f64 - 0.5, rect.y as f64 + 0.5),
        (rect.x as f64 + 0.5, (rect.y + rect.h) as f64 - 0.5),
        ((rect.x + rect.w) as f64 - 0.5, (rect.y + rect.h) as f64 - 0.5),
    ];
    let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (x, y) in corners {
        let (u, v) = map.apply(x, y);
        u0 = u0.min(u);
        u1 = u1.max(u);
        v0 = v0.min(v);
        v1 = v1.max(v);
    }
    // Index centres are the continuous coordinates less a half.
    let clamp = |lo: f64, hi: f64, len: usize| {
        let last = len as f64 - 1.0;
        let a = (lo - 0.5 - 1.0).floor().clamp(0.0, last) as usize;
        let b = (hi - 0.5 + 1.0).ceil().clamp(0.0, last) as usize;
        (a, b + 1)
    };
    let (x0, x1) = clamp(u0 - support_x, u1 + support_x, src_w);
    let (y0, y1) = clamp(v0 - support_y, v1 + support_y, src_h);
    (x0, y0, x1, y1)
}

/// Destination pixels `rect` of the picture `map` is written for, read
/// from `src` through `map` and resampled with `kernel`. `src` must hold
/// [`footprint`] of `rect`; a window that does not is an error, never a
/// panic. The weights of one pixel are the kernel's along x times the
/// kernel's along y, each normalised to one, each stretched by what one
/// destination pixel covers on that axis when the map shrinks. The area
/// kernel has its own taps ([`area_axis_taps`]).
pub fn warp(
    src: PlaneWindow<'_>,
    map: &Affine,
    kernel: ResampleKernel,
    rect: PixelRect,
) -> crate::Result<Plane> {
    if rect.w == 0 || rect.h == 0 {
        return Err(crate::Error::Invalid("warp window is empty".into()));
    }
    if src.full_w == 0 || src.full_h == 0 || src.plane.width == 0 || src.plane.height == 0 {
        return Err(crate::Error::Invalid("warp of an empty plane".into()));
    }
    let samples = src.plane.width.checked_mul(src.plane.height).ok_or_else(|| {
        crate::Error::Invalid(format!("plane {}×{} does not fit", src.plane.width, src.plane.height))
    })?;
    if src.plane.data.len() != samples {
        return Err(crate::Error::Invalid(format!(
            "plane is {}×{} but has {} samples",
            src.plane.width,
            src.plane.height,
            src.plane.data.len()
        )));
    }
    let (x0, y0, x1, y1) = footprint(map, kernel, rect, src.full_w, src.full_h);
    let held_x1 = src.origin_x.saturating_add(src.plane.width);
    let held_y1 = src.origin_y.saturating_add(src.plane.height);
    if x0 < src.origin_x || y0 < src.origin_y || x1 > held_x1 || y1 > held_y1 {
        return Err(crate::Error::Invalid(format!(
            "warp window needs source {x0},{y0}..{x1},{y1} but the plane holds {},{}..{held_x1},{held_y1}",
            src.origin_x, src.origin_y
        )));
    }
    let support = kernel.support();
    // One closure per kernel, so the inner loop runs that kernel's taps
    // without a match per tap.
    macro_rules! sampled {
        ($k:expr) => {
            warp_with(src, map, rect, &|c, len, stretch, w| {
                axis_taps_with(c, len, support, &|x| $k.eval(x), stretch, w)
            })
        };
    }
    match kernel {
        ResampleKernel::Lanczos3 => sampled!(ResampleKernel::Lanczos3),
        ResampleKernel::Mitchell => sampled!(ResampleKernel::Mitchell),
        ResampleKernel::CatmullRom => sampled!(ResampleKernel::CatmullRom),
        ResampleKernel::BSpline => sampled!(ResampleKernel::BSpline),
        ResampleKernel::Area => warp_with(src, map, rect, &area_axis_taps),
    }
}

/// The checked `warp` for one kernel, `taps` being that kernel's along
/// one axis: source centre, source length, stretch, the weights to fill;
/// it returns the first source index.
fn warp_with(
    src: PlaneWindow<'_>,
    map: &Affine,
    rect: PixelRect,
    taps: &(impl Fn(f64, usize, f64, &mut Vec<f64>) -> usize + Sync),
) -> crate::Result<Plane> {
    let (sx, sy) = map.scales();
    let (stretch_x, stretch_y) = (sx.max(1.0), sy.max(1.0));
    let (full_w, full_h) = (src.full_w, src.full_h);
    let (ox, oy) = (src.origin_x, src.origin_y);
    let plane = src.plane;
    let mut out = Plane::zeros(rect.w, rect.h);
    out.data.par_chunks_mut(rect.w).enumerate().for_each(|(row_i, row)| {
        let mut wx = Vec::with_capacity(8);
        let mut wy = Vec::with_capacity(8);
        let y = (rect.y + row_i) as f64 + 0.5;
        for (col_i, o) in row.iter_mut().enumerate() {
            let x = (rect.x + col_i) as f64 + 0.5;
            let (u, v) = map.apply(x, y);
            let jx = taps(u - 0.5, full_w, stretch_x, &mut wx);
            let jy = taps(v - 0.5, full_h, stretch_y, &mut wy);
            let mut acc = 0.0;
            for (ky, wyk) in wy.iter().enumerate() {
                let s = &plane.row(jy + ky - oy)[jx - ox..jx - ox + wx.len()];
                let mut line = 0.0;
                for (wxk, sk) in wx.iter().zip(s) {
                    line += wxk * sk;
                }
                acc += wyk * line;
            }
            *o = acc;
        }
    });
    Ok(out)
}

/// Destination pixels `rect` through a map that need not be affine: every
/// print pixel names the source sample it reads. `empty_outside` writes 0
/// where that sample lies off the `full_w×full_h` source, instead of
/// folding the taps onto the edge. The kernel is stretched by the local
/// scale of the map.
pub fn warp_samples(
    src: PlaneWindow<'_>,
    kernel: ResampleKernel,
    rect: PixelRect,
    map: &(impl Fn(f64, f64) -> (f64, f64) + Sync),
    empty_outside: bool,
) -> crate::Result<Plane> {
    if rect.w == 0 || rect.h == 0 {
        return Err(crate::Error::Invalid("warp window is empty".into()));
    }
    if src.full_w == 0 || src.full_h == 0 || src.plane.width == 0 || src.plane.height == 0 {
        return Err(crate::Error::Invalid("warp of an empty plane".into()));
    }
    let samples = src.plane.width.checked_mul(src.plane.height).ok_or_else(|| {
        crate::Error::Invalid(format!("plane {}×{} does not fit", src.plane.width, src.plane.height))
    })?;
    if src.plane.data.len() != samples {
        return Err(crate::Error::Invalid(format!(
            "plane is {}×{} but has {} samples",
            src.plane.width,
            src.plane.height,
            src.plane.data.len()
        )));
    }
    let (x0, y0, x1, y1) = footprint_samples(map, kernel, rect, src.full_w, src.full_h);
    let held_x1 = src.origin_x.saturating_add(src.plane.width);
    let held_y1 = src.origin_y.saturating_add(src.plane.height);
    if x0 < src.origin_x || y0 < src.origin_y || x1 > held_x1 || y1 > held_y1 {
        return Err(crate::Error::Invalid(format!(
            "warp window needs source {x0},{y0}..{x1},{y1} but the plane holds {},{}..{held_x1},{held_y1}",
            src.origin_x, src.origin_y
        )));
    }
    let support = kernel.support();
    macro_rules! sampled {
        ($k:expr) => {
            warp_samples_with(src, rect, map, empty_outside, &|c, len, stretch, w| {
                axis_taps_with(c, len, support, &|x| $k.eval(x), stretch, w)
            })
        };
    }
    match kernel {
        ResampleKernel::Lanczos3 => sampled!(ResampleKernel::Lanczos3),
        ResampleKernel::Mitchell => sampled!(ResampleKernel::Mitchell),
        ResampleKernel::CatmullRom => sampled!(ResampleKernel::CatmullRom),
        ResampleKernel::BSpline => sampled!(ResampleKernel::BSpline),
        ResampleKernel::Area => warp_samples_with(src, rect, map, empty_outside, &area_axis_taps),
    }
}

fn warp_samples_with(
    src: PlaneWindow<'_>,
    rect: PixelRect,
    map: &(impl Fn(f64, f64) -> (f64, f64) + Sync),
    empty_outside: bool,
    taps: &(impl Fn(f64, usize, f64, &mut Vec<f64>) -> usize + Sync),
) -> crate::Result<Plane> {
    let (full_w, full_h) = (src.full_w, src.full_h);
    let (ox, oy) = (src.origin_x, src.origin_y);
    let plane = src.plane;
    let mut out = Plane::zeros(rect.w, rect.h);
    out.data.par_chunks_mut(rect.w).enumerate().for_each(|(row_i, row)| {
        let mut wx = Vec::with_capacity(8);
        let mut wy = Vec::with_capacity(8);
        let y = (rect.y + row_i) as f64 + 0.5;
        for (col_i, o) in row.iter_mut().enumerate() {
            let x = (rect.x + col_i) as f64 + 0.5;
            let (u, v) = map(x, y);
            if empty_outside && (u < 0.0 || v < 0.0 || u > full_w as f64 || v > full_h as f64) {
                *o = 0.0;
                continue;
            }
            let (u2, _) = map(x + 1.0, y);
            let (_, v2) = map(x, y + 1.0);
            let stretch_x = (u2 - u).abs().max(1.0);
            let stretch_y = (v2 - v).abs().max(1.0);
            let jx = taps(u - 0.5, full_w, stretch_x, &mut wx);
            let jy = taps(v - 0.5, full_h, stretch_y, &mut wy);
            if jx < ox || jy < oy || jx + wx.len() > ox + plane.width || jy + wy.len() > oy + plane.height {
                *o = 0.0;
                continue;
            }
            let mut acc = 0.0;
            for (ky, wyk) in wy.iter().enumerate() {
                let s = &plane.row(jy + ky - oy)[jx - ox..jx - ox + wx.len()];
                let mut line = 0.0;
                for (wxk, sk) in wx.iter().zip(s) {
                    line += wxk * sk;
                }
                acc += wyk * line;
            }
            *o = acc;
        }
    });
    Ok(out)
}

/// Source pixels a sample map reads for `rect`. The extremes of a
/// nonlinear map need not lie at the corners, so the rim is walked.
pub fn footprint_samples(
    map: &(impl Fn(f64, f64) -> (f64, f64) + Sync),
    kernel: ResampleKernel,
    rect: PixelRect,
    src_w: usize,
    src_h: usize,
) -> (usize, usize, usize, usize) {
    if rect.w == 0 || rect.h == 0 || src_w == 0 || src_h == 0 {
        return (0, 0, 0, 0);
    }
    let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    let mut consider = |x: f64, y: f64| {
        let (u, v) = map(x, y);
        if u.is_finite() && v.is_finite() {
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
    };
    let x_a = rect.x as f64 + 0.5;
    let x_b = (rect.x + rect.w) as f64 - 0.5;
    let y_a = rect.y as f64 + 0.5;
    let y_b = (rect.y + rect.h) as f64 - 0.5;
    let steps_x = rect.w.clamp(1, 32);
    let steps_y = rect.h.clamp(1, 32);
    for i in 0..=steps_x {
        let x = x_a + (x_b - x_a) * (i as f64) / (steps_x as f64);
        consider(x, y_a);
        consider(x, y_b);
    }
    for j in 0..=steps_y {
        let y = y_a + (y_b - y_a) * (j as f64) / (steps_y as f64);
        consider(x_a, y);
        consider(x_b, y);
    }
    let (sx, sy) = {
        let (u, v) = map(x_a, y_a);
        let (u2, _) = map(x_a + 1.0, y_a);
        let (_, v2) = map(x_a, y_a + 1.0);
        ((u2 - u).abs().max(1.0), (v2 - v).abs().max(1.0))
    };
    let (support_x, support_y) = (reach(kernel, sx), reach(kernel, sy));
    let clamp = |lo: f64, hi: f64, len: usize| {
        let last = len as f64 - 1.0;
        let a = (lo - 0.5 - 1.0).floor().clamp(0.0, last) as usize;
        let b = (hi - 0.5 + 1.0).ceil().clamp(0.0, last) as usize;
        (a, b + 1)
    };
    let (x0, x1) = clamp(u0 - support_x, u1 + support_x, src_w);
    let (y0, y1) = clamp(v0 - support_y, v1 + support_y, src_h);
    (x0, y0, x1, y1)
}

/// The whole `dst_w×dst_h` picture of `src` through a sample map.
pub fn warp_plane_samples(
    src: &Plane,
    dst_w: usize,
    dst_h: usize,
    kernel: ResampleKernel,
    map: &(impl Fn(f64, f64) -> (f64, f64) + Sync),
    empty_outside: bool,
) -> Plane {
    if dst_w == 0 || dst_h == 0 || src.width == 0 || src.height == 0 {
        return Plane::zeros(dst_w, dst_h);
    }
    warp_samples(
        PlaneWindow::full(src),
        kernel,
        PixelRect { x: 0, y: 0, w: dst_w, h: dst_h },
        map,
        empty_outside,
    )
    .unwrap_or_else(|_| Plane::zeros(dst_w, dst_h))
}

/// The whole `dst_w×dst_h` picture of `src` through `map`.
pub fn warp_plane(src: &Plane, map: &Affine, dst_w: usize, dst_h: usize, kernel: ResampleKernel) -> Plane {
    if dst_w == 0 || dst_h == 0 || src.width == 0 || src.height == 0 {
        return Plane::zeros(dst_w, dst_h);
    }
    warp(PlaneWindow::full(src), map, kernel, PixelRect { x: 0, y: 0, w: dst_w, h: dst_h })
        .unwrap_or_else(|_| Plane::zeros(dst_w, dst_h))
}

/// The upright negative `w×h` straightened: the frame, pixel for pixel,
/// no size step. What the linear exports write before the crop.
pub fn straighten(src: &Plane, angle: f64, kernel: ResampleKernel) -> Plane {
    if !turns(angle) {
        return src.clone();
    }
    let (fw, fh) = frame_size(src.width, src.height, angle);
    warp_plane(src, &frame_to_upright(src.width, src.height, angle), fw, fh, kernel)
}

/// Fractional positions a [`PhasedKernel`] holds weights for.
const PHASES: usize = 4096;

/// A cubic kernel's four tap weights at `PHASES` fractional positions,
/// normalised: the weights `warp_phased` reads instead of evaluating the
/// kernel per pixel. The position is rounded to the nearest 1/4096 px,
/// which moves a sample by under 1/8192 px: within a 16-bit step on a
/// smooth picture, a few on a hard edge, nothing at 8 bits. A screen
/// preview does not see it; the exports and the 1:1 windows use `warp`.
pub struct PhasedKernel {
    weights: Vec<[f64; 4]>,
}

impl PhasedKernel {
    /// `kernel` must have support 2 (the cubics); others are an error.
    pub fn new(kernel: ResampleKernel) -> crate::Result<Self> {
        if kernel.support() != 2.0 {
            return Err(crate::Error::Invalid(format!("{kernel:?} is not a four-tap kernel")));
        }
        let weights = (0..PHASES)
            .map(|p| {
                let f = p as f64 / PHASES as f64;
                let mut w =
                    [kernel.eval(-1.0 - f), kernel.eval(-f), kernel.eval(1.0 - f), kernel.eval(2.0 - f)];
                let sum: f64 = w.iter().sum();
                for v in &mut w {
                    *v /= sum;
                }
                w
            })
            .collect();
        Ok(Self { weights })
    }

    /// First source index and the weights for source centre `c`.
    #[inline]
    fn taps(&self, c: f64) -> (isize, &[f64; 4]) {
        let base = c.floor();
        let p = ((c - base) * PHASES as f64).round() as usize;
        if p >= PHASES {
            return (base as isize, &self.weights[0]);
        }
        (base as isize - 1, &self.weights[p])
    }
}

/// `warp_plane` for a map without a size step (a turn, a shift), the
/// kernel read from `phased`; edge taps take the edge sample. The small
/// preview's straighten.
pub fn warp_phased(src: &Plane, map: &Affine, dst_w: usize, dst_h: usize, phased: &PhasedKernel) -> Plane {
    let mut out = Plane::zeros(dst_w, dst_h);
    if src.width == 0 || src.height == 0 {
        return out;
    }
    let (last_x, last_y) = (src.width as isize - 1, src.height as isize - 1);
    out.data.par_chunks_mut(dst_w).enumerate().for_each(|(row_i, row)| {
        let y = row_i as f64 + 0.5;
        for (col_i, o) in row.iter_mut().enumerate() {
            let x = col_i as f64 + 0.5;
            let (u, v) = map.apply(x, y);
            let (jx, wx) = phased.taps(u - 0.5);
            let (jy, wy) = phased.taps(v - 0.5);
            let xs = [jx, jx + 1, jx + 2, jx + 3].map(|j| j.clamp(0, last_x) as usize);
            let mut acc = 0.0;
            for (k, wyk) in wy.iter().enumerate() {
                let s = src.row((jy + k as isize).clamp(0, last_y) as usize);
                let line = wx[0] * s[xs[0]] + wx[1] * s[xs[1]] + wx[2] * s[xs[2]] + wx[3] * s[xs[3]];
                acc += wyk * line;
            }
            *o = acc;
        }
    });
    out
}

/// `straighten` through `warp_phased`: the small preview's turn.
pub fn straighten_phased(src: &Plane, angle: f64, phased: &PhasedKernel) -> Plane {
    if !turns(angle) {
        return src.clone();
    }
    let (fw, fh) = frame_size(src.width, src.height, angle);
    warp_phased(src, &frame_to_upright(src.width, src.height, angle), fw, fh, phased)
}

/// The turn that puts the line from `(x0, y0)` to `(x1, y1)` (screen
/// coordinates, y down) level, or upright when it is nearer to vertical:
/// degrees, clockwise positive, as `angle` takes it. `None` for a line
/// too short to have a direction.
pub fn angle_of_line(x0: f64, y0: f64, x1: f64, y1: f64) -> Option<f64> {
    let (dx, dy) = (x1 - x0, y1 - y0);
    if dx.hypot(dy) < 1e-9 || !dx.is_finite() || !dy.is_finite() {
        return None;
    }
    // The line's own tilt, clockwise from horizontal.
    let tilt = dy.atan2(dx).to_degrees();
    // Reduce to (−45, 45]: the nearest of horizontal and vertical.
    let mut t = tilt.rem_euclid(90.0);
    if t > 45.0 {
        t -= 90.0;
    }
    // Turning the picture by −t puts the line on that axis.
    Some(-t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::print::orient;

    fn ramp(w: usize, h: usize) -> Plane {
        let mut p = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                p.set(x, y, (x * 7 + y * 13) as f64 / (w * 7 + h * 13) as f64);
            }
        }
        p
    }

    /// The phased straighten is the exact one to well under a 16-bit step
    /// on a smooth picture, edges included, and refuses a wider kernel.
    #[test]
    fn the_phased_turn_reads_as_the_exact_one() {
        let src = {
            let mut p = Plane::zeros(90, 70);
            for y in 0..70 {
                for x in 0..90 {
                    p.set(x, y, 0.5 + 0.4 * ((x as f64) * 0.21).sin() * ((y as f64) * 0.17).cos());
                }
            }
            p
        };
        let phased = PhasedKernel::new(STRAIGHTEN_KERNEL).unwrap();
        for angle in [0.0, 1.5, -7.0, 30.0] {
            let exact = straighten(&src, angle, STRAIGHTEN_KERNEL);
            let fast = straighten_phased(&src, angle, &phased);
            assert_eq!((exact.width, exact.height), (fast.width, fast.height));
            let worst = exact.data.iter().zip(&fast.data).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert!(worst < 1.0 / 65535.0, "angle {angle}: off by {worst}");
        }
        assert!(PhasedKernel::new(ResampleKernel::Lanczos3).is_err());
    }

    #[test]
    fn frame_follows_the_formula() {
        assert_eq!(frame_size(6000, 4000, 0.0), (6000, 4000));
        assert_eq!(frame_size(6000, 4000, 0.0001), (6000, 4000));
        let (w, h) = frame_size(6000, 4000, 2.0);
        assert_eq!((w, h), (5704, 3803));
        // The proportion is kept to the pixel the rounding allows.
        assert!((w as f64 / h as f64 - 1.5).abs() < 1e-3);
        // Square at 45°: 1/√2 of the side.
        let (w, h) = frame_size(1000, 1000, 45.0);
        assert_eq!((w, h), (707, 707));
        // The sign does not matter to the frame.
        assert_eq!(frame_size(6000, 4000, -2.0), frame_size(6000, 4000, 2.0));
        // Portrait and landscape agree.
        let (a, b) = frame_size(4000, 6000, 3.0);
        assert_eq!((b, a), frame_size(6000, 4000, 3.0));
    }

    #[test]
    fn frame_corners_lie_inside_the_negative() {
        for &(w, h) in &[(6000usize, 4000usize), (4000, 6000), (997, 991), (10, 3)] {
            for angle in [-45.0, -17.3, -2.0, 0.5, 7.0, 30.0, 45.0] {
                let (fw, fh) = frame_size(w, h, angle);
                let m = frame_to_upright(w, h, angle);
                for (x, y) in [(0.0, 0.0), (fw as f64, 0.0), (0.0, fh as f64), (fw as f64, fh as f64)] {
                    let (u, v) = m.apply(x, y);
                    assert!(u >= -1e-6 && u <= w as f64 + 1e-6, "{w}x{h} {angle}°: u {u}");
                    assert!(v >= -1e-6 && v <= h as f64 + 1e-6, "{w}x{h} {angle}°: v {v}");
                }
            }
        }
    }

    #[test]
    fn ninety_degrees_is_the_orientation_turn() {
        // The map at 90° clockwise, written for an h×w picture, is
        // `orient(_, 6)`: the warp with any interpolating kernel reads
        // exactly one pixel and copies it.
        let src = ramp(13, 7);
        let (w, h) = (src.width, src.height);
        let (sin, cos) = (90.0f64).to_radians().sin_cos();
        let m = Affine {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            tx: w as f64 / 2.0 - (h as f64 / 2.0) * cos - (w as f64 / 2.0) * sin,
            ty: h as f64 / 2.0 + (h as f64 / 2.0) * sin - (w as f64 / 2.0) * cos,
        };
        for kernel in [ResampleKernel::Lanczos3, ResampleKernel::CatmullRom, ResampleKernel::Area] {
            let turned = warp_plane(&src, &m, h, w, kernel);
            let reference = orient(&src, 6);
            assert_eq!((turned.width, turned.height), (reference.width, reference.height));
            for (a, b) in turned.data.iter().zip(&reference.data) {
                assert!((a - b).abs() < 1e-9, "{kernel:?}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn identity_map_copies_with_an_interpolating_kernel() {
        let src = ramp(31, 17);
        let out = warp_plane(&src, &Affine::IDENTITY, 31, 17, ResampleKernel::CatmullRom);
        for (a, b) in out.data.iter().zip(&src.data) {
            assert!((a - b).abs() < 1e-12);
        }
    }

    #[test]
    fn flat_stays_flat_through_any_turn() {
        let src = Plane::from_vec(120, 80, vec![0.37; 9600]);
        for kernel in ResampleKernel::ALL {
            for angle in [-30.0, -3.0, 1.5, 44.0] {
                let out = straighten(&src, angle, kernel);
                let (fw, fh) = frame_size(120, 80, angle);
                assert_eq!((out.width, out.height), (fw, fh));
                for v in &out.data {
                    assert!((v - 0.37).abs() < 1e-9, "{kernel:?} {angle}: {v}");
                }
            }
        }
    }

    #[test]
    fn a_turn_and_its_reverse_meet_in_the_middle() {
        // Turning by θ, then the frame by −θ, lands on the original picture
        // in the middle, where no edge was folded; a smooth picture
        // survives two B-spline passes to a few percent.
        let w = 200;
        let h = 140;
        let mut src = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                let fx = x as f64 / w as f64 * 6.0;
                let fy = y as f64 / h as f64 * 6.0;
                src.set(x, y, 0.5 + 0.25 * fx.sin() + 0.2 * fy.cos());
            }
        }
        let once = straighten(&src, 5.0, ResampleKernel::CatmullRom);
        let back = straighten(&once, -5.0, ResampleKernel::CatmullRom);
        // The result is centred on the original; compare the middle.
        let (bw, bh) = (back.width, back.height);
        let (ox, oy) = ((w - bw) / 2, (h - bh) / 2);
        let mut worst: f64 = 0.0;
        for y in bh / 4..3 * bh / 4 {
            for x in bw / 4..3 * bw / 4 {
                worst = worst.max((back.at(x, y) - src.at(x + ox, y + oy)).abs());
            }
        }
        assert!(worst < 0.02, "{worst}");
    }

    #[test]
    fn the_print_map_at_angle_zero_is_the_separable_resize() {
        // Through the same centre mapping, the warp of the whole frame to
        // a size gives the separable resize: both normalise the same taps,
        // both stretch the kernel by the reduction, both fold the edge.
        let src = ramp(97, 61);
        let (dw, dh) = (45, 30);
        let m = print_map(97, 61, 0.0, None, dw, dh);
        let warped = warp_plane(&src, &m, dw, dh, ResampleKernel::BSpline);
        let resized = crate::resize::resize_with(&src, dw, dh, ResampleKernel::BSpline);
        for (a, b) in warped.data.iter().zip(&resized.data) {
            assert!((a - b).abs() < 1e-9, "{a} vs {b}");
        }
        // With a crop the two agree inside; at the window's edge the
        // separable resize folds onto the edge pixel of the cut window,
        // the warp reads the negative's real neighbours beyond it.
        let crop = CropRect { x: 10, y: 5, w: 60, h: 40 };
        let m = print_map(97, 61, 0.0, Some(crop), dw, dh);
        let warped = warp_plane(&src, &m, dw, dh, ResampleKernel::BSpline);
        let window = crate::print::window_plane(&src, crop);
        let resized = crate::resize::resize_with(&window, dw, dh, ResampleKernel::BSpline);
        for y in 4..dh - 4 {
            for x in 4..dw - 4 {
                let (a, b) = (warped.at(x, y), resized.at(x, y));
                assert!((a - b).abs() < 1e-9, "{x},{y}: {a} vs {b}");
            }
        }
    }

    /// The area kernel through the warp is the area kernel: at angle zero
    /// a reduction gives the separable resize's overlap weights, and
    /// through a turn a ramp stays the ramp, every print pixel the mean
    /// of the square it covers and not of however many whole pixels have
    /// their centre in it.
    #[test]
    fn the_area_kernel_through_the_warp_weighs_by_overlap() {
        let src = ramp(97, 61);
        let mut worst: f64 = 0.0;
        for (dw, dh) in [(45, 30), (39, 24), (60, 11), (96, 60)] {
            let m = print_map(97, 61, 0.0, None, dw, dh);
            let warped = warp_plane(&src, &m, dw, dh, ResampleKernel::Area);
            let resized = crate::resize::resize_with(&src, dw, dh, ResampleKernel::Area);
            for (a, b) in warped.data.iter().zip(&resized.data) {
                worst = worst.max((a - b).abs());
            }
        }
        assert!(worst < 1e-12, "angle zero: off the separable resize by {worst}");

        // A plane that rises by one per pixel along x, turned and reduced
        // by 2.5: the mean of the covered square is the value at its
        // centre, to what the pixel steps inside a box that wide leave.
        let (w, h) = (400usize, 300usize);
        let mut slope = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                slope.set(x, y, x as f64);
            }
        }
        let (fw, fh) = frame_size(w, h, 3.0);
        let (dw, dh) = ((fw as f64 / 2.5) as usize, (fh as f64 / 2.5) as usize);
        let m = print_map(w, h, 3.0, None, dw, dh);
        let out = warp_plane(&slope, &m, dw, dh, ResampleKernel::Area);
        let mut worst: f64 = 0.0;
        for y in 2..dh - 2 {
            for x in 2..dw - 2 {
                let (u, _) = m.apply(x as f64 + 0.5, y as f64 + 0.5);
                worst = worst.max((out.at(x, y) - (u - 0.5)).abs());
            }
        }
        assert!(worst < 0.06, "through the turn: a ramp is off by {worst} px");
    }

    #[test]
    fn footprint_covers_what_the_warp_reads() {
        let src = ramp(300, 200);
        let m = print_map(300, 200, 7.0, Some(CropRect { x: 20, y: 10, w: 200, h: 150 }), 160, 120);
        for kernel in ResampleKernel::ALL {
            let rect = PixelRect { x: 30, y: 40, w: 50, h: 20 };
            let (x0, y0, x1, y1) = footprint(&m, kernel, rect, 300, 200);
            let cut = crate::print::window_plane(
                &src,
                CropRect { x: x0 as u32, y: y0 as u32, w: (x1 - x0) as u32, h: (y1 - y0) as u32 },
            );
            let window = PlaneWindow { plane: &cut, origin_x: x0, origin_y: y0, full_w: 300, full_h: 200 };
            let part = warp(window, &m, kernel, rect).expect("the footprint covers the taps");
            let whole = warp_plane(&src, &m, 160, 120, kernel);
            for y in 0..rect.h {
                for x in 0..rect.w {
                    let a = part.at(x, y);
                    let b = whole.at(rect.x + x, rect.y + y);
                    assert!((a - b).abs() < 1e-12, "{kernel:?} at {x},{y}: {a} vs {b}");
                }
            }
        }
    }

    #[test]
    fn a_short_window_is_refused() {
        let src = ramp(100, 100);
        let m = frame_to_upright(100, 100, 10.0);
        let cut = crate::print::window_plane(&src, CropRect { x: 40, y: 40, w: 10, h: 10 });
        let window = PlaneWindow { plane: &cut, origin_x: 40, origin_y: 40, full_w: 100, full_h: 100 };
        assert!(warp(window, &m, ResampleKernel::BSpline, PixelRect { x: 0, y: 0, w: 50, h: 50 }).is_err());
    }

    /// A turn alone takes the straighten's kernel whatever the recipe
    /// says; a turn with a size step takes the recipe's.
    #[test]
    fn the_turn_alone_has_its_own_kernel() {
        let (w, h) = (4032usize, 6048usize);
        let (fw, fh) = frame_size(w, h, -2.5);
        let one_to_one = print_map(w, h, -2.5, None, fw, fh);
        assert_eq!(kernel_for(&one_to_one, ResampleKernel::BSpline), STRAIGHTEN_KERNEL);
        assert_eq!(kernel_for(&one_to_one, ResampleKernel::Lanczos3), STRAIGHTEN_KERNEL);
        let crop = crate::recipe::CropRect { x: 100, y: 200, w: 3000, h: 4000 };
        let cut = print_map(w, h, -2.5, Some(crop), 3000, 4000);
        assert_eq!(kernel_for(&cut, ResampleKernel::BSpline), STRAIGHTEN_KERNEL);
        let reduced = print_map(w, h, -2.5, Some(crop), 1500, 2000);
        assert_eq!(kernel_for(&reduced, ResampleKernel::BSpline), ResampleKernel::BSpline);
        let enlarged = print_map(w, h, -2.5, None, fw * 2, fh * 2);
        assert_eq!(kernel_for(&enlarged, ResampleKernel::Lanczos3), ResampleKernel::Lanczos3);
    }

    #[test]
    fn line_angles() {
        // A horizon falling to the right by 2°: the picture turns back by 2°.
        let a = angle_of_line(0.0, 0.0, 100.0, 100.0 * (2.0f64).to_radians().tan()).unwrap();
        assert!((a + 2.0).abs() < 1e-9, "{a}");
        // Drawn the other way round, the same.
        let b = angle_of_line(100.0, 100.0 * (2.0f64).to_radians().tan(), 0.0, 0.0).unwrap();
        assert!((b + 2.0).abs() < 1e-9, "{b}");
        // A pole leaning right at the top is turned clockwise by 3°: the
        // picture turns back, anticlockwise.
        let c = angle_of_line(0.0, 100.0, 100.0 * (3.0f64).to_radians().tan(), 0.0).unwrap();
        assert!((c + 3.0).abs() < 1e-9, "{c}");
        // Level and plumb lines ask for nothing.
        assert!(angle_of_line(0.0, 5.0, 50.0, 5.0).unwrap().abs() < 1e-12);
        assert!(angle_of_line(5.0, 0.0, 5.0, 50.0).unwrap().abs() < 1e-12);
        assert!(angle_of_line(1.0, 1.0, 1.0, 1.0).is_none());
    }

    #[test]
    fn orient_map_follows_orient() {
        let (w, h) = (13usize, 9usize);
        let mut src = Plane::zeros(w, h);
        for (i, v) in src.data.iter_mut().enumerate() {
            *v = i as f64;
        }
        for o in 1..=8u16 {
            let up = orient(&src, o);
            let m = orient_map(o, w, h);
            for sy in 0..h {
                for sx in 0..w {
                    let (ux, uy) = m.apply(sx as f64 + 0.5, sy as f64 + 0.5);
                    let (ux, uy) = ((ux - 0.5).round() as usize, (uy - 0.5).round() as usize);
                    assert_eq!(up.at(ux, uy), src.at(sx, sy), "orientation {o} at {sx},{sy}");
                }
            }
        }
    }

    #[test]
    fn affine_composition_and_inverse() {
        let m = frame_to_upright(640, 480, 12.5);
        let inv = m.inverse().unwrap();
        let (x, y) = (123.4, 56.7);
        let (u, v) = m.apply(x, y);
        let (bx, by) = inv.apply(u, v);
        assert!((bx - x).abs() < 1e-9 && (by - y).abs() < 1e-9);
        let both = m.after(&inv);
        let (px, py) = both.apply(x, y);
        assert!((px - x).abs() < 1e-9 && (py - y).abs() < 1e-9);
    }
}
