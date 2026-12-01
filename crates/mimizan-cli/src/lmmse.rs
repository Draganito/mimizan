//! LMMSE for a Bayer mosaic, translated from RawTherapee's scalar path.
//!
//! Copyright (C) 2004–2019 Gábor Horváth, adapted for RawTherapee by
//! Jacques Desmis and sped up by Ingo Weyrich. The algorithm is
//! L. Zhang and X. Wu, “Color demosaicking via directional linear
//! minimum mean square-error estimation”, IEEE Trans. Image Processing,
//! vol. 14, pp. 2167–2178, 2005. The source is
//! `rtengine/lmmse_demosaic.cc` on RawTherapee's `dev` branch. This
//! program is free software under the GNU General Public License,
//! version 3 or any later version, the same terms as the rest of
//! Mimizan Lab.
//!
//! The window runs the setting the measurements used, two iterations.
//! That is the gamma of 2.4 with slope 17, one 3×3 median on the colour
//! differences, and no refinement pass. The SSE loops in the source are
//! the same arithmetic as the scalar tails; this is those tails, over
//! the whole row. `xdiv2f` is a half.

#![allow(clippy::similar_names)]
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::cast_possible_wrap)]
#![allow(clippy::cast_sign_loss)]
#![allow(clippy::cast_precision_loss)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::too_many_arguments)]
#![allow(clippy::suboptimal_flops)]

use std::sync::OnceLock;

use rayon::prelude::*;

use mimizan_core::cfa::{BayerPhase, Color};
use mimizan_core::decode::{RawData, RawFrame, Rect, SensorKind};
use mimizan_lab_xtrans::convert::WHITE;

/// Red, green, and blue, on the scale the mosaic was handed in.
pub type Planes = (Vec<f32>, Vec<f32>, Vec<f32>);

/// The source pads the frame by this many photosites, filled with zero.
const BORDER: usize = 10;
const LUT_N: usize = 65536;
/// Two iterations in RawTherapee's count: one median pass.
const MEDIAN_PASSES: usize = 1;

/// A picture smaller than this has no interior for the nine-wide window.
const MIN_SIDE: usize = 8;

/// The three channels LMMSE makes from a decoded Bayer frame, and how long
/// the demosaic took. The path of the file stays the RAW.
pub struct Opened {
    pub frame: RawFrame,
    /// Seconds in the demosaic itself.
    pub seconds: f64,
    /// Photosites that were at the sensor white.
    pub burnt: usize,
}

/// Bytes of the five working planes, including the ten-photosite border.
/// They live for the demosaic and are freed before the development.
pub fn working_bytes(width: usize, height: usize) -> u64 {
    let rows = (height + 2 * BORDER) as u64;
    let cols = (width + 2 * BORDER) as u64;
    rows.saturating_mul(cols).saturating_mul(5 * 4)
}

struct Tables {
    /// `gamma24_17(i / 65535)`, clipped at both ends when read.
    gamma: Vec<f32>,
    /// `65535 * igamma24_17(i / 65535)`, extrapolated when read.
    igamma: Vec<f32>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut gamma = vec![0.0; LUT_N];
        let mut igamma = vec![0.0; LUT_N];
        for i in 0..LUT_N {
            let x = i as f64 / 65535.0;
            gamma[i] = gamma24_17(x) as f32;
            igamma[i] = (65535.0 * igamma24_17(x)) as f32;
        }
        Tables { gamma, igamma }
    })
}

/// Gamma 2.4, slope 17, as `Color::gamma24_17`.
fn gamma24_17(x: f64) -> f64 {
    if x <= 0.001867 {
        x * 17.0
    } else {
        1.044445 * (x.ln() / 2.4).exp() - 0.044445
    }
}

/// The inverse, as `Color::igamma24_17`.
fn igamma24_17(x: f64) -> f64 {
    if x <= 0.031746 {
        x / 17.0
    } else {
        (((x + 0.044445) / 1.044445).ln() * 2.4).exp()
    }
}

/// Float index into the forward table. Above 65534 and below 0 the table clips.
fn gamma_at(index: f32) -> f32 {
    let lut = &tables().gamma;
    if index < 0.0 {
        return lut[0];
    }
    if index > 65534.0 {
        return lut[65535];
    }
    let idx = index as usize;
    let diff = index - idx as f32;
    let p1 = lut[idx];
    p1 + (lut[idx + 1] - p1) * diff
}

/// Float index into the inverse table. The source builds it with no clipping,
/// so past the last knot the last step continues.
fn igamma_at(index: f32) -> f32 {
    let lut = &tables().igamma;
    let idx = if index < 0.0 {
        0
    } else if index > 65534.0 {
        65534
    } else {
        index as usize
    };
    let diff = index - idx as f32;
    let p1 = lut[idx];
    p1 + (lut[idx + 1] - p1) * diff
}

fn fmin(a: f32, b: f32) -> f32 {
    if b < a {
        b
    } else {
        a
    }
}

fn fmax(a: f32, b: f32) -> f32 {
    if a < b {
        b
    } else {
        a
    }
}

fn median3(a: f32, b: f32, c: f32) -> f32 {
    fmax(fmin(a, b), fmin(c, fmax(a, b)))
}

/// The nine-wide sorting network in `median.h`.
fn median9(mut a: [f32; 9]) -> f32 {
    let mut tmp = fmin(a[1], a[2]);
    a[2] = fmax(a[1], a[2]);
    a[1] = tmp;
    tmp = fmin(a[4], a[5]);
    a[5] = fmax(a[4], a[5]);
    a[4] = tmp;
    tmp = fmin(a[7], a[8]);
    a[8] = fmax(a[7], a[8]);
    a[7] = tmp;
    tmp = fmin(a[0], a[1]);
    a[1] = fmax(a[0], a[1]);
    a[0] = tmp;
    tmp = fmin(a[3], a[4]);
    a[4] = fmax(a[3], a[4]);
    a[3] = tmp;
    tmp = fmin(a[6], a[7]);
    a[7] = fmax(a[6], a[7]);
    a[6] = tmp;
    tmp = fmin(a[1], a[2]);
    a[2] = fmax(a[1], a[2]);
    a[1] = tmp;
    tmp = fmin(a[4], a[5]);
    a[5] = fmax(a[4], a[5]);
    a[4] = tmp;
    tmp = fmin(a[7], a[8]);
    a[8] = fmax(a[7], a[8]);
    a[3] = fmax(a[0], a[3]);
    a[5] = fmin(a[5], a[8]);
    a[7] = fmax(a[4], tmp);
    tmp = fmin(a[4], tmp);
    a[6] = fmax(a[3], a[6]);
    a[4] = fmax(a[1], tmp);
    a[2] = fmin(a[2], a[5]);
    a[4] = fmin(a[4], a[7]);
    tmp = fmin(a[4], a[2]);
    a[2] = fmax(a[4], a[2]);
    a[4] = fmax(a[6], tmp);
    fmin(a[4], a[2])
}

fn fc(pat: [[u8; 2]; 2], row: isize, col: isize) -> usize {
    pat[(row & 1) as usize][(col & 1) as usize] as usize
}

fn half(x: f32) -> f32 {
    x * 0.5
}

fn lim(x: f32, low: f32, high: f32) -> f32 {
    x.clamp(low, high)
}

fn at(plane: &[f32], stride: isize, row: isize, col: isize) -> f32 {
    plane[(row * stride + col) as usize]
}

/// The five planes, shared by the row workers. A stage writes either a
/// different plane from the one it reads, or, in the two bilinear passes
/// and the median walk, columns of a row that no other row of that stage
/// writes. The median walk stays left to right inside its row.
struct Grid {
    ptr: [*mut f32; 5],
    stride: isize,
}

unsafe impl Send for Grid {}
unsafe impl Sync for Grid {}

impl Grid {
    fn new(plane: &mut [Vec<f32>; 5], stride: isize) -> Self {
        Self { ptr: plane.each_mut().map(|p| p.as_mut_ptr()), stride }
    }

    fn load(&self, plane: usize, row: isize, col: isize) -> f32 {
        let index = (row * self.stride + col) as usize;
        // Safety: the index is inside the plane, and no worker writes it
        // during this read.
        unsafe { *self.ptr[plane].add(index) }
    }

    fn store(&self, plane: usize, row: isize, col: isize, value: f32) {
        let index = (row * self.stride + col) as usize;
        // Safety: this row of `plane` belongs to the caller for this stage.
        unsafe { *self.ptr[plane].add(index) = value }
    }
}

/// The low-pass weights, `h0` at the centre through `h4` four photosites out.
fn weights() -> [f32; 5] {
    let h1 = (-1.0f32 / 8.0).exp();
    let h2 = (-4.0f32 / 8.0).exp();
    let h3 = (-9.0f32 / 8.0).exp();
    let h4 = (-16.0f32 / 8.0).exp();
    let hs = 1.0 + 2.0 * (h1 + h2 + h3 + h4);
    [1.0 / hs, h1 / hs, h2 / hs, h3 / hs, h4 / hs]
}

fn prepare(raw: &[f32], width: usize, height: usize, pat: [[u8; 2]; 2]) -> Result<(), String> {
    if width < MIN_SIDE || height < MIN_SIDE {
        return Err("the frame is too small for LMMSE".into());
    }
    if raw.len() != width.saturating_mul(height) {
        return Err("the mosaic does not have one value per photosite".into());
    }
    if pat.iter().flatten().any(|c| *c > 2) {
        return Err("the mosaic pattern is not red, green and blue".into());
    }
    Ok(())
}

/// Demosaic `raw`, one sample a photosite, on the 0..65535 scale the source
/// indexes its gamma table with. `pat` is the colour of the 2×2 at (0, 0),
/// (0, 1), (1, 0), (1, 1): 0 red, 1 green, 2 blue. The three planes come
/// back on that same scale.
pub fn demosaic(raw: &[f32], width: usize, height: usize, pat: [[u8; 2]; 2]) -> Result<Planes, String> {
    prepare(raw, width, height, pat)?;
    let rows = (height + 2 * BORDER) as isize;
    let cols = (width + 2 * BORDER) as isize;
    let stride = cols;
    let n = (rows * cols) as usize;
    let mut plane = [vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]];
    let ba = BORDER as isize;
    let w1 = stride;
    let width_i = width as isize;
    let height_i = height as isize;
    let h = weights();
    let grid = Grid::new(&mut plane, stride);

    (0..height_i).into_par_iter().for_each(|row| {
        for col in 0..width_i {
            grid.store(4, row + ba, col + ba, gamma_at(at(raw, width_i, row, col)));
        }
    });

    (2..rows - 2).into_par_iter().for_each(|rr| {
        let mut cc = 2 + (fc(pat, rr, 2) & 1) as isize;
        while cc < cols - 2 {
            let centre = grid.load(4, rr, cc);
            let v0 = 0.0625
                * (grid.load(4, rr, cc - w1 - 1)
                    + grid.load(4, rr, cc - w1 + 1)
                    + grid.load(4, rr, cc + w1 - 1)
                    + grid.load(4, rr, cc + w1 + 1))
                + 0.25 * centre;
            let mut horizontal = -0.25 * (grid.load(4, rr, cc - 2) + grid.load(4, rr, cc + 2))
                + half(grid.load(4, rr, cc - 1) + centre + grid.load(4, rr, cc + 1));
            let y = v0 + half(horizontal);
            horizontal = if centre > 1.75 * y {
                median3(horizontal, grid.load(4, rr, cc - 1), grid.load(4, rr, cc + 1))
            } else {
                lim(horizontal, 0.0, 1.0)
            };
            grid.store(0, rr, cc, horizontal - centre);

            let mut vertical = -0.25 * (grid.load(4, rr - 2, cc) + grid.load(4, rr + 2, cc))
                + half(grid.load(4, rr - 1, cc) + centre + grid.load(4, rr + 1, cc));
            let y = v0 + half(vertical);
            vertical = if centre > 1.75 * y {
                median3(vertical, grid.load(4, rr - 1, cc), grid.load(4, rr + 1, cc))
            } else {
                lim(vertical, 0.0, 1.0)
            };
            grid.store(1, rr, cc, vertical - centre);
            cc += 2;
        }

        let mut cc = 2 + (fc(pat, rr, 3) & 1) as isize;
        while cc < cols - 2 {
            let centre = grid.load(4, rr, cc);
            let horizontal = lim(
                0.25 * (grid.load(4, rr, cc - 2) + grid.load(4, rr, cc + 2))
                    - half(grid.load(4, rr, cc - 1) + centre + grid.load(4, rr, cc + 1)),
                -1.0,
                0.0,
            ) + centre;
            let vertical = lim(
                0.25 * (grid.load(4, rr - 2, cc) + grid.load(4, rr + 2, cc))
                    - half(grid.load(4, rr - 1, cc) + centre + grid.load(4, rr + 1, cc)),
                -1.0,
                0.0,
            ) + centre;
            grid.store(0, rr, cc, horizontal);
            grid.store(1, rr, cc, vertical);
            cc += 2;
        }
    });

    (4..rows - 4).into_par_iter().for_each(|rr| {
        for cc in 4..cols - 4 {
            let smooth = |src: usize, step: isize| {
                h[0] * grid.load(src, rr, cc)
                    + h[1] * (grid.load(src, rr, cc - step) + grid.load(src, rr, cc + step))
                    + h[2] * (grid.load(src, rr, cc - 2 * step) + grid.load(src, rr, cc + 2 * step))
                    + h[3] * (grid.load(src, rr, cc - 3 * step) + grid.load(src, rr, cc + 3 * step))
                    + h[4] * (grid.load(src, rr, cc - 4 * step) + grid.load(src, rr, cc + 4 * step))
            };
            let horizontal = smooth(0, 1);
            let vertical = smooth(1, w1);
            grid.store(2, rr, cc, horizontal);
            grid.store(3, rr, cc, vertical);
        }
    });

    (4..rows - 4).into_par_iter().for_each(|rr| {
        let mut cc = 4 + (fc(pat, rr, 4) & 1) as isize;
        while cc < cols - 4 {
            let along = |plane_i: usize, step: isize, k: isize| grid.load(plane_i, rr, cc + k * step);
            let estimate = |filtered: usize, raw_diff: usize, step: isize| {
                let mut p = [0.0; 9];
                for (k, slot) in p.iter_mut().enumerate() {
                    *slot = along(filtered, step, k as isize - 4);
                }
                let mu = (p[0] + p[1] + p[2] + p[3] + p[4] + p[5] + p[6] + p[7] + p[8]) / 9.0;
                let mut vx = 1e-7;
                for sample in p {
                    vx += (sample - mu) * (sample - mu);
                }
                let mut vn = 1e-7;
                for (k, sample) in p.iter().enumerate() {
                    let d = sample - along(raw_diff, step, k as isize - 4);
                    vn += d * d;
                }
                let x = (along(raw_diff, step, 0) * vx + along(filtered, step, 0) * vn) / (vx + vn);
                let v = vx * vn / (vx + vn);
                (x, v)
            };
            let (xh, vh) = estimate(2, 0, 1);
            let (xv, vv) = estimate(3, 1, w1);
            grid.store(4, rr, cc, (xh * vv + xv * vh) / (vh + vv));
            cc += 2;
        }
    });

    (0..rows).into_par_iter().for_each(|rr| {
        let row = rr - ba;
        for cc in 0..cols {
            let col = cc - ba;
            let colour = fc(pat, rr, cc);
            let sample = if row >= 0 && row < height_i && col >= 0 && col < width_i {
                gamma_at(at(raw, width_i, row, col))
            } else {
                0.0
            };
            grid.store(colour, rr, cc, sample);
            if colour != 1 {
                let green = sample + grid.load(4, rr, cc);
                grid.store(1, rr, cc, green);
            }
        }
    });

    (1..rows - 1).into_par_iter().for_each(|rr| {
        let mut cc = 1 + (fc(pat, rr, 2) & 1) as isize;
        while cc < cols - 1 {
            let green = grid.load(1, rr, cc);
            let horizontal = fc(pat, rr, cc + 1);
            let west = grid.load(horizontal, rr, cc - 1);
            let west_g = grid.load(1, rr, cc - 1);
            let east = grid.load(horizontal, rr, cc + 1);
            let east_g = grid.load(1, rr, cc + 1);
            grid.store(horizontal, rr, cc, green + half(((west - west_g) + east) - east_g));
            let vertical = 2 - horizontal;
            let north = grid.load(vertical, rr - 1, cc);
            let north_g = grid.load(1, rr - 1, cc);
            let south = grid.load(vertical, rr + 1, cc);
            let south_g = grid.load(1, rr + 1, cc);
            grid.store(vertical, rr, cc, green + half(((north - north_g) + south) - south_g));
            cc += 2;
        }
    });

    (1..rows - 1).into_par_iter().for_each(|rr| {
        let mut cc = 1 + (fc(pat, rr, 1) & 1) as isize;
        while cc < cols - 1 {
            let colour = 2 - fc(pat, rr, cc);
            let green = grid.load(1, rr, cc);
            let chain = grid.load(colour, rr, cc - w1) - grid.load(1, rr, cc - w1)
                + grid.load(colour, rr, cc - 1)
                - grid.load(1, rr, cc - 1)
                + grid.load(colour, rr, cc + 1)
                - grid.load(1, rr, cc + 1)
                + grid.load(colour, rr, cc + w1)
                - grid.load(1, rr, cc + w1);
            grid.store(colour, rr, cc, green + 0.25 * chain);
            cc += 2;
        }
    });

    for _pass in 0..MEDIAN_PASSES {
        (1..rows - 1).into_par_iter().for_each(|rr| {
            for colour in [0usize, 2] {
                let dest = colour + 3 - usize::from(colour != 0);
                for cc in 1..cols - 1 {
                    let diff = |dr: isize, dc: isize| {
                        grid.load(colour, rr + dr, cc + dc) - grid.load(1, rr + dr, cc + dc)
                    };
                    let med = median9([
                        diff(-1, -1),
                        diff(-1, 0),
                        diff(-1, 1),
                        diff(0, -1),
                        diff(0, 0),
                        diff(0, 1),
                        diff(1, -1),
                        diff(1, 0),
                        diff(1, 1),
                    ]);
                    grid.store(dest, rr, cc, med);
                }
            }
        });
        apply_median(&grid, stride, rows, pat);
    }

    let mut red = vec![0.0; width * height];
    let mut green = vec![0.0; width * height];
    let mut blue = vec![0.0; width * height];
    for row in 0..height_i {
        for col in 0..width_i {
            let colour = fc(pat, row, col);
            let dest = (row * width_i + col) as usize;
            let mut sample = [0.0; 3];
            for (channel, slot) in sample.iter_mut().enumerate() {
                *slot = if channel == colour {
                    at(raw, width_i, row, col).clamp(0.0, 65535.0)
                } else {
                    igamma_at(65535.0 * grid.load(channel, row + ba, col + ba)).max(0.0)
                };
            }
            red[dest] = sample[0];
            green[dest] = sample[1];
            blue[dest] = sample[2];
        }
    }
    Ok((red, green, blue))
}

/// `0.5 * (((red - med_r) + blue) - med_b)`, the source's parentheses.
fn green_from_differences(grid: &Grid, row: isize, col: isize) -> f32 {
    0.5 * (((grid.load(0, row, col) - grid.load(3, row, col)) + grid.load(2, row, col))
        - grid.load(4, row, col))
}

fn apply_median(grid: &Grid, stride: isize, rows: isize, pat: [[u8; 2]; 2]) {
    (0..rows).into_par_iter().for_each(|rr| {
        let c0 = fc(pat, rr, 0);
        if c0 == 1 {
            let missing = 2 - fc(pat, rr, 1);
            let median_plane = missing + 3 - usize::from(missing != 0);
            let mut cc = 0isize;
            while cc < stride - 1 {
                let green = grid.load(1, rr, cc);
                grid.store(0, rr, cc, green + grid.load(3, rr, cc));
                grid.store(2, rr, cc, green + grid.load(4, rr, cc));
                cc += 1;
                let green = grid.load(1, rr, cc);
                grid.store(missing, rr, cc, green + grid.load(median_plane, rr, cc));
                grid.store(1, rr, cc, green_from_differences(grid, rr, cc));
                cc += 1;
            }
            if cc < stride {
                let green = grid.load(1, rr, cc);
                grid.store(0, rr, cc, green + grid.load(3, rr, cc));
                grid.store(2, rr, cc, green + grid.load(4, rr, cc));
            }
        } else {
            let missing = 2 - c0;
            let median_plane = missing + 3 - usize::from(missing != 0);
            let mut cc = 0isize;
            while cc < stride - 1 {
                let green = grid.load(1, rr, cc);
                grid.store(missing, rr, cc, green + grid.load(median_plane, rr, cc));
                grid.store(1, rr, cc, green_from_differences(grid, rr, cc));
                cc += 1;
                let green = grid.load(1, rr, cc);
                grid.store(0, rr, cc, green + grid.load(3, rr, cc));
                grid.store(2, rr, cc, green + grid.load(4, rr, cc));
                cc += 1;
            }
            if cc < stride {
                let green = grid.load(1, rr, cc);
                grid.store(missing, rr, cc, green + grid.load(median_plane, rr, cc));
                grid.store(1, rr, cc, green_from_differences(grid, rr, cc));
            }
        }
    });
}

fn red_site(phase: BayerPhase) -> (usize, usize) {
    let i = phase.tile().iter().position(|c| *c == Color::R).unwrap_or(0);
    (i % 2, i / 2)
}

fn channel_at(x: usize, y: usize) -> usize {
    match (x % 2, y % 2) {
        (0, 0) => 0,
        (1, 1) => 2,
        _ => 1,
    }
}

fn balance_of(as_shot: Option<[f64; 3]>, linear: &[f64], width: usize) -> [f64; 3] {
    if let Some(from_file) = as_shot {
        if from_file.iter().all(|v| v.is_finite() && *v > 0.0) {
            return [from_file[0] / from_file[1], 1.0, from_file[2] / from_file[1]];
        }
    }
    let mut sums = [(0.0, 0.0); 3];
    for (i, v) in linear.iter().enumerate() {
        let c = channel_at(i % width, i / width);
        sums[c] = (sums[c].0 + v, sums[c].1 + 1.0);
    }
    let mean = sums.map(|(s, n)| (s / n).max(1e-6));
    [mean[1] / mean[0], 1.0, mean[1] / mean[2]]
}

/// Demosaic `src` and hand back three channels in the camera's own colours.
/// The frame's corner is a red photosite. White balance goes in the way
/// RawTherapee applies it before this demosaic, the strongest channel's
/// white at 1, and comes back out, so the samples stay the camera's.
pub fn rgb_frame(src: &RawFrame) -> Result<Opened, String> {
    let SensorKind::Bayer(phase) = src.kind else {
        return Err("the file holds no Bayer mosaic".into());
    };
    if !src.holds_its_samples() {
        return Err("the mosaic does not have one value per photosite".into());
    }
    let crop = src.crop;
    if crop.x + crop.w > src.width || crop.y + crop.h > src.height || crop.w == 0 || crop.h == 0 {
        return Err("the file's crop lies outside its mosaic".into());
    }
    let (rx, ry) = red_site(phase);
    let x0 = crop.x + usize::from(crop.x % 2 != rx);
    let y0 = crop.y + usize::from(crop.y % 2 != ry);
    let width = (crop.x + crop.w).saturating_sub(x0);
    let height = (crop.y + crop.h).saturating_sub(y0);
    if width < MIN_SIDE || height < MIN_SIDE {
        return Err("the frame is too small for LMMSE".into());
    }
    let white = src.white_rgb[0];
    let black = src.black_tile.iter().sum::<f64>() / src.black_tile.len() as f64;
    if !(white.is_finite() && black.is_finite() && white > black && black >= 0.0 && white <= 65535.0) {
        return Err(format!("black {black} and white {white} are no range"));
    }
    let mut linear = vec![0.0f64; width * height];
    let mut burnt = 0usize;
    for y in 0..height {
        let src_y = y0 + y;
        for x in 0..width {
            let sample = src.data.get(src_y * src.width + x0 + x);
            linear[y * width + x] = (sample - src.black_at(x0 + x, src_y)) / (white - black);
            burnt += usize::from(sample >= white - 1.0);
        }
    }
    let balance = balance_of(src.wb_as_shot, &linear, width);
    let peak = balance.into_iter().fold(0.0_f64, f64::max);
    let pre = balance.map(|b| b / peak);
    let mut mosaic = vec![0.0f32; width * height];
    for (i, v) in linear.iter().enumerate() {
        mosaic[i] = (*v * pre[channel_at(i % width, i / width)] * 65535.0) as f32;
    }
    let started = std::time::Instant::now();
    let (red, green, blue) = demosaic(&mosaic, width, height, [[0, 1], [1, 2]])?;
    let seconds = started.elapsed().as_secs_f64();
    let mut data = vec![0u16; width * height * 3];
    let planes = [&red, &green, &blue];
    for y in 0..height {
        for x in 0..width {
            for c in 0..3 {
                let level = (f64::from(planes[c][y * width + x]) / 65535.0 * peak / balance[c]
                    * f64::from(WHITE))
                .round();
                data[(y * width + x) * 3 + c] = level.clamp(0.0, f64::from(WHITE)) as u16;
            }
        }
    }
    let white_out = f64::from(WHITE);
    Ok(Opened {
        frame: RawFrame {
            make: src.make.clone(),
            model: src.model.clone(),
            clean_make: src.clean_make.clone(),
            clean_model: src.clean_model.clone(),
            width,
            height,
            bits: 16,
            kind: SensorKind::Rgb,
            black_tile: [0.0; 4],
            white_rgb: [white_out; 3],
            crop: Rect { x: 0, y: 0, w: width, h: height },
            orientation: src.orientation,
            xyz_to_cam: src.xyz_to_cam,
            illuminant: src.illuminant,
            wb_as_shot: Some(balance),
            exposure: src.exposure.clone(),
            data: RawData::Integer(data),
        },
        seconds,
        burnt,
    })
}

#[cfg(test)]
mod tests {
    use super::{demosaic, rgb_frame, MIN_SIDE};
    use std::time::Instant;

    const RGGB: [[u8; 2]; 2] = [[0, 1], [1, 2]];
    /// `pattern(128, 96)`, as the scalar original writes it.
    const PATTERN_SIGNATURE: u64 = 0x7f16_79e6_58e4_0382;

    fn pattern(w: usize, h: usize) -> Vec<f32> {
        (0..h * w)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let smooth = (x as f32 / w as f32) * 20000.0 + (y as f32 / h as f32) * 15000.0 + 3000.0;
                let edge = if x * 3 > w && x * 3 < w + 24 { 40000.0 } else { 0.0 };
                let fine = if x > w / 2 && y > h / 2 {
                    if (x + y) % 2 == 0 {
                        9000.0
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                let bias = match (x % 2, y % 2) {
                    (0, 0) => 1.15,
                    (1, 1) => 0.72,
                    _ => 1.0,
                };
                (smooth + edge + fine) * bias
            })
            .collect()
    }

    fn signature(r: &[f32], g: &[f32], b: &[f32]) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for plane in [r, g, b] {
            for v in plane {
                h ^= u64::from(v.to_bits());
                h = h.wrapping_mul(0x100_0000_01b3);
            }
        }
        h
    }

    fn max_abs(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max)
    }

    /// The scalar original, when `LMMSE_ORACLE` names the program built from
    /// it. Unset, the frozen signatures stand for it. A name with no file
    /// behind it is a mistake, not a reason to skip.
    fn oracle(raw: &[f32], w: usize, h: usize, pat: [[u8; 2]; 2]) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let path = std::env::var("LMMSE_ORACLE").ok()?;
        assert!(std::path::Path::new(&path).is_file(), "LMMSE_ORACLE names no file: {path}");
        let n = raw.len();
        // Tests run side by side, and two of them hand over the same mosaic.
        static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("lmmse-oracle-{}-{call}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let input = dir.join("in.f32");
        let output = dir.join("out.f32");
        let bytes: Vec<u8> = raw.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(&input, bytes).unwrap();
        let status = std::process::Command::new(&path)
            .args([
                input.to_str().unwrap(),
                output.to_str().unwrap(),
                &w.to_string(),
                &h.to_string(),
                &pat[0][0].to_string(),
                &pat[0][1].to_string(),
                &pat[1][0].to_string(),
                &pat[1][1].to_string(),
            ])
            .status()
            .expect("the scalar original runs");
        assert!(status.success(), "the scalar original failed");
        let got = std::fs::read(&output).unwrap();
        assert_eq!(got.len(), n * 3 * 4);
        let plane = |k: usize| {
            (0..n)
                .map(|i| f32::from_le_bytes(got[k * n * 4 + i * 4..][..4].try_into().unwrap()))
                .collect::<Vec<_>>()
        };
        let _ = std::fs::remove_dir_all(&dir);
        Some((plane(0), plane(1), plane(2)))
    }

    #[test]
    fn a_small_frame_is_refused() {
        let raw = vec![0.0; (MIN_SIDE - 1) * (MIN_SIDE - 1)];
        assert!(demosaic(&raw, MIN_SIDE - 1, MIN_SIDE - 1, RGGB).is_err());
    }

    #[test]
    fn the_same_mosaic_comes_back_the_same() {
        let raw = pattern(96, 80);
        let once = demosaic(&raw, 96, 80, RGGB).unwrap();
        let twice = demosaic(&raw, 96, 80, RGGB).unwrap();
        assert_eq!(once.0, twice.0);
        assert_eq!(once.1, twice.1);
        assert_eq!(once.2, twice.2);
        assert!(once.1.iter().any(|v| *v > 0.0));
        assert!(once.0.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn the_scalar_path_matches_the_original_on_a_pattern() {
        let raw = pattern(128, 96);
        let (r, g, b) = demosaic(&raw, 128, 96, RGGB).unwrap();
        assert_eq!(signature(&r, &g, &b), PATTERN_SIGNATURE);
        let Some((or, og, ob)) = oracle(&raw, 128, 96, RGGB) else {
            return;
        };
        let worst = max_abs(&r, &or).max(max_abs(&g, &og)).max(max_abs(&b, &ob));
        assert_eq!(worst, 0.0, "the port and the scalar original differ");
    }

    #[test]
    fn each_bayer_phase_matches_the_original() {
        let raw = pattern(96, 96);
        let phases = [[[0, 1], [1, 2]], [[2, 1], [1, 0]], [[1, 0], [2, 1]], [[1, 2], [0, 1]]];
        for pat in phases {
            let (r, g, b) = demosaic(&raw, 96, 96, pat).unwrap();
            let Some((or, og, ob)) = oracle(&raw, 96, 96, pat) else {
                return;
            };
            let worst = max_abs(&r, &or).max(max_abs(&g, &og)).max(max_abs(&b, &ob));
            assert_eq!(worst, 0.0, "phase {pat:?} differs");
        }
    }

    const BGGR: [[u8; 2]; 2] = [[2, 1], [1, 0]];
    const GRBG: [[u8; 2]; 2] = [[1, 0], [2, 1]];
    const GBRG: [[u8; 2]; 2] = [[1, 2], [0, 1]];

    /// `pattern` at a size and a phase, and the signature of the picture the
    /// scalar original made of it.
    const FROZEN: [(usize, usize, [[u8; 2]; 2], u64); 8] = [
        (96, 96, RGGB, 0x6e5f_de90_51ab_5379),
        (96, 96, BGGR, 0x8930_97f0_4f47_3828),
        (96, 96, GRBG, 0x1dac_3005_3dcd_e927),
        (96, 96, GBRG, 0xb98d_bd9c_650a_346d),
        (400, 300, RGGB, 0x12f2_4709_890c_037d),
        (135, 101, BGGR, 0xfe2f_8ba6_7130_b382),
        (257, 143, GRBG, 0x9e51_aa2a_bd71_3b40),
        (64, 201, GBRG, 0x9cda_8a97_3287_df49),
    ];

    /// These run everywhere, with no original beside them. With
    /// `LMMSE_ORACLE` set the original is run as well.
    #[test]
    fn the_frozen_pictures_are_the_originals() {
        let mut changed = Vec::new();
        for (w, h, pat, frozen) in FROZEN {
            let raw = pattern(w, h);
            let (r, g, b) = demosaic(&raw, w, h, pat).unwrap();
            if let Some((or, og, ob)) = oracle(&raw, w, h, pat) {
                let same = [(&r, &or), (&g, &og), (&b, &ob)].iter().all(|(ours, theirs)| {
                    ours.iter().zip(theirs.iter()).all(|(p, q)| p.to_bits() == q.to_bits())
                });
                assert!(same, "{w}×{h} {pat:?} differs from the scalar original");
            }
            let got = signature(&r, &g, &b);
            if got != frozen {
                changed.push(format!("({w}, {h}, {pat:?}, {got:#018x})"));
            }
        }
        assert!(changed.is_empty(), "these pictures changed:\n{}", changed.join("\n"));
    }

    fn kodak_dir() -> Option<std::path::PathBuf> {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kodak");
        dir.join("kodim01.png").is_file().then_some(dir)
    }

    fn kodak_mosaic(name: &str) -> Option<(Vec<f32>, usize, usize)> {
        let path = kodak_dir()?.join(name);
        let rgb = mimizan_core::kodak::load_srgb8(&path).ok()?;
        let fake = mimizan_core::kodak::mosaic_rgb(
            &rgb,
            mimizan_core::cfa::BayerPhase::RGGB,
            mimizan_core::kodak::quantisation_noise(),
            "kodim",
        );
        let raw = fake.samples.iter().map(|s| f32::from(*s)).collect();
        Some((raw, rgb.width(), rgb.height()))
    }

    #[test]
    fn kodak_pictures_match_the_original() {
        let Some(dir) = kodak_dir() else {
            return;
        };
        let mut worst_all = 0.0f32;
        let mut differing = 0usize;
        let mut samples = 0usize;
        let mut rust = std::time::Duration::ZERO;
        let names = ["kodim01.png", "kodim08.png", "kodim19.png", "kodim23.png"];
        for name in names {
            let (raw, w, h) = kodak_mosaic(name).unwrap_or_else(|| panic!("{name} in {}", dir.display()));
            let t = Instant::now();
            let (r, g, b) = demosaic(&raw, w, h, RGGB).unwrap();
            rust += t.elapsed();
            samples += r.len() * 3;
            let Some((or, og, ob)) = oracle(&raw, w, h, RGGB) else {
                continue;
            };
            for (a, bplane) in [(&r, &or), (&g, &og), (&b, &ob)] {
                for (p, q) in a.iter().zip(bplane) {
                    let d = (p - q).abs();
                    if d > 0.0 {
                        differing += 1;
                        worst_all = worst_all.max(d);
                    }
                }
            }
        }
        let (wide, high) = (2048, 1536);
        let frame = pattern(wide, high);
        let t = Instant::now();
        demosaic(&frame, wide, high, RGGB).unwrap();
        let wide_ms = t.elapsed().as_millis();
        eprintln!(
            "lmmse {} kodak pictures in {} ms, {differing} of {samples} samples differ, worst {worst_all}; {wide}×{high} in {wide_ms} ms",
            names.len(),
            rust.as_millis(),
        );
        assert!(worst_all < 1.0, "a Kodak sample differs from the scalar original by {worst_all}");
    }

    fn bayer_frame(
        w: usize,
        h: usize,
        samples: Vec<u16>,
        wb: Option<[f64; 3]>,
    ) -> mimizan_core::decode::RawFrame {
        mimizan_core::decode::RawFrame {
            make: "Test".into(),
            model: "Bayer".into(),
            clean_make: String::new(),
            clean_model: String::new(),
            width: w,
            height: h,
            bits: 14,
            kind: SensorKind::Bayer(mimizan_core::cfa::BayerPhase::RGGB),
            black_tile: [0.0; 4],
            white_rgb: [65535.0; 3],
            crop: mimizan_core::decode::Rect { x: 0, y: 0, w, h },
            orientation: 1,
            xyz_to_cam: None,
            illuminant: None,
            wb_as_shot: wb,
            exposure: Default::default(),
            data: mimizan_core::decode::RawData::Integer(samples),
        }
    }

    #[test]
    fn a_bayer_frame_comes_back_as_its_three_channels() {
        let (w, h) = (80usize, 64usize);
        let samples: Vec<u16> = pattern(w, h).into_iter().map(|v| v.clamp(0.0, 60000.0) as u16).collect();
        let frame = bayer_frame(w, h, samples.clone(), Some([1.2, 1.0, 0.8]));
        let opened = rgb_frame(&frame).unwrap();
        assert_eq!(opened.frame.kind, SensorKind::Rgb);
        assert_eq!((opened.frame.width, opened.frame.height), (w, h));
        assert_eq!(opened.frame.data.len(), w * h * 3);
        let balance = [1.2, 1.0, 0.8];
        let peak = balance.into_iter().fold(0.0, f64::max);
        let pre = balance.map(|b| b / peak);
        let mosaic: Vec<f32> = samples
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let c = match (i % w % 2, i / w % 2) {
                    (0, 0) => 0,
                    (1, 1) => 2,
                    _ => 1,
                };
                (f64::from(*s) / 65535.0 * pre[c] * 65535.0) as f32
            })
            .collect();
        let (r, g, b) = demosaic(&mosaic, w, h, RGGB).unwrap();
        let white = mimizan_lab_xtrans::convert::WHITE;
        for (i, ((rv, gv), bv)) in r.iter().zip(&g).zip(&b).enumerate() {
            for (c, sample) in [rv, gv, bv].into_iter().enumerate() {
                let level = (f64::from(*sample) / 65535.0 * peak / balance[c] * f64::from(white))
                    .round()
                    .clamp(0.0, f64::from(white));
                assert_eq!(opened.frame.data.get(i * 3 + c), level, "sample {i} channel {c}");
            }
        }
    }

    #[test]
    fn a_frame_that_is_not_a_mosaic_is_refused() {
        let mut frame = bayer_frame(80, 64, vec![1; 80 * 64], None);
        frame.kind = SensorKind::Rgb;
        frame.data = mimizan_core::decode::RawData::Integer(vec![1; 80 * 64 * 3]);
        assert!(rgb_frame(&frame).is_err());
    }

    /// A real Bayer file, when `LMMSE_NEF` names one. Two crops and the whole
    /// frame, against the scalar original.
    #[test]
    fn a_camera_file_matches_the_original() {
        let Ok(path) = std::env::var("LMMSE_NEF") else {
            return;
        };
        if !std::path::Path::new(&path).is_file() {
            return;
        }
        let frame = mimizan_core::pipeline::decode(std::path::Path::new(&path)).expect("the file decodes");
        let SensorKind::Bayer(phase) = frame.kind else {
            panic!("the file is not a Bayer mosaic");
        };
        let tile = phase.tile();
        let n = |c: mimizan_core::cfa::Color| match c {
            mimizan_core::cfa::Color::R => 0,
            mimizan_core::cfa::Color::G => 1,
            mimizan_core::cfa::Color::B => 2,
        };
        let pat = [[n(tile[0]), n(tile[1])], [n(tile[2]), n(tile[3])]];
        let crop = |x0: usize, y0: usize, w: usize, h: usize| {
            let mut raw = Vec::with_capacity(w * h);
            for y in 0..h {
                for x in 0..w {
                    raw.push(frame.data.get((y0 + y) * frame.width + x0 + x) as f32);
                }
            }
            raw
        };
        let check = |raw: &[f32], w: usize, h: usize, what: &str| {
            let (r, g, b) = demosaic(raw, w, h, pat).unwrap();
            let (or_, og, ob) = oracle(raw, w, h, pat).expect("the scalar original is built");
            let worst = max_abs(&r, &or_).max(max_abs(&g, &og)).max(max_abs(&b, &ob));
            assert_eq!(worst, 0.0, "{what} differs from the scalar original");
        };
        if frame.width >= 3024 + 256 && frame.height >= 2016 + 256 {
            check(&crop(3024, 2016, 256, 256), 256, 256, "the dark crop");
        }
        if frame.width >= 2176 + 192 && frame.height >= 1248 + 192 {
            check(&crop(2176, 1248, 192, 192), 192, 192, "the mid crop");
        }
        let whole = crop(0, 0, frame.width, frame.height);
        check(&whole, frame.width, frame.height, "the whole frame");
    }

    use mimizan_core::decode::SensorKind;
}
