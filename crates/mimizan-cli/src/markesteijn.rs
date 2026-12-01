//! Markesteijn for an X-Trans mosaic, translated from RawTherapee's scalar path.
//!
//! Copyright (C) 2014 Ingo Weyrich, from Frank Markesteijn's algorithm.
//! The scalar tile path is `RawImageSource::xtrans_interpolate` in
//! `rtengine/xtrans_demosaic.cc` (18 April 2018), GPL-3.0, the same terms
//! as the rest of Mimizan Lab. The false-colour pass is the scalar branch
//! of `processFalseColorCorrection` in `rtengine/rawimagesource.cc`.
//!
//! RawTherapee pairs the knobs. One pass uses YPbPr and a border of 11.
//! Three passes use CIELab, eight directions against the first four, and
//! a border of 8. False-colour suppression is a whole number of steps
//! from 0 to 5; 0 leaves the colour as the demosaic wrote it. The tile
//! is 114 photosites. Names of the passes are the names in that file.

#![allow(clippy::needless_range_loop)]
#![allow(clippy::similar_names)]
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::cast_possible_wrap)]
#![allow(clippy::cast_sign_loss)]
#![allow(clippy::cast_precision_loss)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::too_many_arguments)]

use mimizan_lab_xtrans::convert::{frame_of, WHITE};
use mimizan_lab_xtrans::xtrans::{Color, XTile};
use rawler::{RawImage, RawImageData};
use std::sync::OnceLock;

/// Red, green and blue, on the scale the mosaic was handed in.
pub type Planes = (Vec<f32>, Vec<f32>, Vec<f32>);

/// Tile side in the RawTherapee source.
const TS: i32 = 114;
const TSH: i32 = TS / 2;

/// One pass, the RawTherapee method "1-pass (medium)".
pub const PASS_MEDIUM: u8 = 1;
/// Three passes, the RawTherapee method "3-pass (best)".
pub const PASS_BEST: u8 = 3;
/// False-colour suppression stops at this step. 0 is none.
pub const SUPPRESSION_MAX: u8 = 5;

const ORTH: [i32; 12] = [1, 0, 0, 1, -1, 0, 0, -1, 1, 0, 0, 1];
const PATT: [[i32; 16]; 2] = [
    [0, 1, 0, -1, 2, 0, -1, 0, 1, 1, 1, -1, 0, 0, 0, 0],
    [0, 1, 0, -2, 1, 0, -2, 0, 1, 1, -2, -2, 1, -1, -1, 1],
];

/// sRGB to XYZ, as `xtrans_demosaic.cc` states it, then each row divided
/// by the D65 white. This is the matrix a 3-pass uses when the camera
/// has none of its own.
const XYZ_RGB: [[f32; 3]; 3] =
    [[0.412453, 0.357580, 0.180423], [0.212671, 0.715160, 0.072169], [0.019334, 0.119193, 0.950227]];
const D65: [f32; 3] = [0.950456, 1.0, 1.088754];

/// Bytes the demosaic holds beside the mosaic it was given: the three
/// colour planes and one tile of eight directions.
pub fn working_bytes(width: usize, height: usize) -> u64 {
    let px = (width as u64).saturating_mul(height as u64);
    let planes = px.saturating_mul(3 * 4);
    let tile = (TS as u64) * (TS as u64) * (8 * 3 + 16) * 4;
    planes.saturating_add(tile)
}

/// The same matrix in double, as dcraw states it.
const XYZ_RGB_DCRAW: [[f64; 3]; 3] =
    [[0.412453, 0.357580, 0.180423], [0.212671, 0.715160, 0.072169], [0.019334, 0.119193, 0.950227]];

/// CIELab's camera matrix from the file's XYZ to camera, the way
/// RawTherapee arrives at it. dcraw's `cam_xyz_coeff` multiplies the
/// file's matrix by sRGB, scales each camera channel until white is
/// (1, 1, 1), and inverts. `xtrans_interpolate` takes that on to XYZ and
/// divides by the D65 white. The mosaic is white-balanced when the
/// demosaic reads it, so a grey photosite is a grey in this Lab. Without
/// the scaling it is a colour, and the 3-pass weighs its directions in a
/// tinted space. A matrix that does not invert is `None`.
pub fn xyz_cam_from(xyz_to_cam: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    // The camera table is in ten-thousandths, as dcraw's is. The float it
    // came through is taken back to that number.
    let cam_xyz = xyz_to_cam.map(|row| row.map(|v| (f64::from(v) * 10000.0).round() / 10000.0));
    let mut cam_rgb = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            for k in 0..3 {
                cam_rgb[i][j] += cam_xyz[i][k] * XYZ_RGB_DCRAW[k][j];
            }
        }
    }
    for row in &mut cam_rgb {
        let mut num = 0.0f64;
        for v in *row {
            num += v;
        }
        for v in row {
            *v /= num;
        }
    }
    // dcraw inverts whatever it is given. Three channels that are not three
    // colours have no inverse to give.
    let c = cam_rgb;
    let det = c[0][0] * (c[1][1] * c[2][2] - c[1][2] * c[2][1])
        - c[0][1] * (c[1][0] * c[2][2] - c[1][2] * c[2][0])
        + c[0][2] * (c[1][0] * c[2][1] - c[1][1] * c[2][0]);
    if !det.is_finite() || det.abs() < 1.0e-6 {
        return None;
    }
    let inverse = pseudoinverse(cam_rgb);
    let mut m = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            for k in 0..3 {
                // `rgb_cam[k][j]` in the source is `inverse[j][k]`, as a float.
                m[i][j] += XYZ_RGB[i][k] * (inverse[j][k] as f32) / D65[i];
            }
        }
    }
    m.as_flattened().iter().all(|v| v.is_finite()).then_some(m)
}

/// dcraw's `pseudoinverse` for three colours: Gauss-Jordan on the normal
/// equations, in the order that file works them.
fn pseudoinverse(input: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut work = [[0.0f64; 6]; 3];
    for i in 0..3 {
        work[i][i + 3] = 1.0;
        for j in 0..3 {
            for k in 0..3 {
                work[i][j] += input[k][i] * input[k][j];
            }
        }
    }
    for i in 0..3 {
        let num = work[i][i];
        for j in 0..6 {
            work[i][j] /= num;
        }
        for k in 0..3 {
            if k == i {
                continue;
            }
            let num = work[k][i];
            for j in 0..6 {
                work[k][j] -= work[i][j] * num;
            }
        }
    }
    let mut out = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            for k in 0..3 {
                out[i][j] += work[j][k + 3] * input[i][k];
            }
        }
    }
    out
}

/// The matrix of an identity camera, sRGB itself.
pub fn xyz_cam_srgb() -> [[f32; 3]; 3] {
    let mut m = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = XYZ_RGB[i][j] / D65[i];
        }
    }
    m
}

/// The three channels Markesteijn makes. `passes` is 1 or 3, as
/// RawTherapee offers them; any other count is refused. `suppression`
/// is clamped to 0..=5 and is the false-colour pass, which RawTherapee
/// runs after either method. The mosaic is one value a photosite, in the
/// count scale the file uses after black has been taken off. `xtrans` is
/// the 6×6 tile at the origin of that mosaic: 0 red, 1 green, 2 blue.
pub fn demosaic(
    raw: &[f32],
    width: usize,
    height: usize,
    xtrans: [[u8; 6]; 6],
    xyz_cam: [[f32; 3]; 3],
    passes: u8,
    suppression: u8,
) -> Result<Planes, String> {
    if passes != PASS_MEDIUM && passes != PASS_BEST {
        return Err("Markesteijn is a 1-pass or a 3-pass".into());
    }
    if width < 16 || height < 16 || width > i32::MAX as usize || height > i32::MAX as usize {
        return Err(format!("a {width}x{height} mosaic is not a frame Markesteijn demosaics"));
    }
    if raw.len() != width.saturating_mul(height) {
        return Err("the mosaic does not have one value a photosite".into());
    }
    for row in xtrans {
        for c in row {
            if c > 2 {
                return Err("the X-Trans tile is not red, green and blue".into());
            }
        }
    }
    let steps = suppression.min(SUPPRESSION_MAX);
    let (mut red, mut green, mut blue) =
        interpolate(raw, width as i32, height as i32, &xtrans, &xyz_cam, i32::from(passes));
    if steps > 0 {
        suppress(&mut red, &mut green, &mut blue, width, height, steps);
    }
    Ok((red, green, blue))
}

/// The frame a Markesteijn DNG holds: the whole sensor, then the same crop
/// the least-squares DNG uses. Samples are black-subtracted counts scaled
/// into 0..=[`WHITE`](mimizan_lab_xtrans::convert::WHITE). The balance is
/// not applied to them.
pub struct DevelopedFrame {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub data: Vec<u16>,
    pub balance: [f64; 3],
    pub balance_from_file: bool,
    pub below: usize,
    pub burnt: usize,
}

/// Markesteijn on a decoded X-Trans file. `passes` is 1 or 3. `suppression`
/// is the false-colour steps, clamped to 0..=5. The mosaic is scaled by
/// the camera white balance the way RawTherapee scales it. The samples
/// written back are not: the balance stays a tag.
pub fn develop_image(img: &RawImage, passes: u8, suppression: u8) -> Result<DevelopedFrame, String> {
    let frame = frame_of(img)?;
    let RawImageData::Integer(raw) = &img.data else {
        return Err("the mosaic is not in whole numbers".into());
    };
    if img.cpp != 1 || raw.len() != img.width * img.height {
        return Err("the mosaic does not have one value per photosite".into());
    }
    let white = f64::from(*img.whitelevel.0.first().ok_or("the file gives no white level")?);
    let levels = &img.blacklevel;
    if levels.cpp != 1 || levels.levels.len() != levels.width * levels.height || levels.levels.is_empty() {
        return Err("the file's black levels are not per photosite".into());
    }
    let blacks: Vec<f64> = levels.levels.iter().map(|l| f64::from(l.as_f32())).collect();
    let black = blacks.iter().sum::<f64>() / blacks.len() as f64;
    if !(white.is_finite() && black.is_finite() && white > black && black >= 0.0 && white <= 65535.0) {
        return Err(format!("black {black} and white {white} are no range"));
    }
    let span = white - black;
    let black_at = |x: usize, y: usize| blacks[(y % levels.height) * levels.width + x % levels.width];
    let sensor = sensor_tile(img)?;
    let xtrans = pattern_at_origin(&sensor);
    // RawTherapee multiplies the mosaic by the camera white balance and
    // stretches white to 65535 before Markesteijn. The direction choice
    // reads those values. Dividing the same factor out afterwards leaves
    // the stored samples unbalanced: the balance stays a tag.
    let scale = channel_scale([img.wb_coeffs[0], img.wb_coeffs[1], img.wb_coeffs[2]], span);
    let mut mosaic = vec![0.0f32; img.width * img.height];
    for y in 0..img.height {
        for x in 0..img.width {
            let sample = (f64::from(raw[y * img.width + x]) - black_at(x, y)).max(0.0);
            let channel = xtrans[y % 6][x % 6] as usize;
            mosaic[y * img.width + x] = sample as f32 * scale[channel];
        }
    }
    let xyz = camera_xyz(img);
    let (red, green, blue) = demosaic(&mosaic, img.width, img.height, xtrans, xyz, passes, suppression)?;
    let balance = balance_of(img, raw, frame.x, frame.y, frame.width, frame.height, &sensor, span, &black_at);
    let mut data = vec![0u16; frame.width * frame.height * 3];
    let mut below = 0usize;
    let planes = [&red, &green, &blue];
    for y in 0..frame.height {
        for x in 0..frame.width {
            let src = (frame.y + y) * img.width + frame.x + x;
            let at = (y * frame.width + x) * 3;
            for c in 0..3 {
                let (level, under) = level_of(planes[c][src] / scale[c], span);
                below += usize::from(under);
                data[at + c] = level;
            }
        }
    }
    let burnt = (0..frame.height)
        .map(|y| {
            raw[(frame.y + y) * img.width + frame.x..][..frame.width]
                .iter()
                .filter(|v| f64::from(**v) >= white - 1.0)
                .count()
        })
        .sum();
    Ok(DevelopedFrame {
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
        data,
        balance: balance.0,
        balance_from_file: balance.1,
        below,
        burnt,
    })
}

/// The per-channel factor RawTherapee applies before the demosaic.
/// The largest camera multiplier stays 1, and white lands on 65535.
fn channel_scale(wb: [f32; 3], span: f64) -> [f32; 3] {
    let gain = if wb.iter().all(|v| v.is_finite() && *v > 0.0) {
        let max_wb = wb[0].max(wb[1]).max(wb[2]);
        wb.map(|w| w / max_wb)
    } else {
        [1.0; 3]
    };
    gain.map(|g| g * 65535.0 / span as f32)
}

fn sensor_tile(img: &RawImage) -> Result<XTile, String> {
    let rawler::rawimage::RawPhotometricInterpretation::Cfa(config) = &img.photometric else {
        return Err("the file holds no mosaic".into());
    };
    XTile::from_name(&config.cfa.name)
        .ok_or_else(|| format!("not an X-Trans mosaic (its tile is {})", config.cfa.name))
}

/// The 6×6 tile at the sensor origin: 0 red, 1 green, 2 blue.
pub fn pattern_at_origin(sensor: &XTile) -> [[u8; 6]; 6] {
    let mut xtrans = [[1u8; 6]; 6];
    for (y, row) in xtrans.iter_mut().enumerate() {
        for (x, cell) in row.iter_mut().enumerate() {
            *cell = match sensor.color_at(x as isize, y as isize) {
                Color::R => 0,
                Color::G => 1,
                Color::B => 2,
            };
        }
    }
    xtrans
}

/// The matrix the 3-pass chooses a direction with, from the file's XYZ to
/// camera. A file without one, or with one that does not invert, falls
/// back to sRGB.
fn camera_xyz(img: &RawImage) -> [[f32; 3]; 3] {
    use rawler::imgop::xyz::Illuminant;
    let from_flat = |m: &[f32]| -> Option<[[f32; 3]; 3]> {
        if m.len() < 9 || m.iter().take(9).all(|v| *v == 0.0) {
            return None;
        }
        let row = |i: usize| [m[3 * i], m[3 * i + 1], m[3 * i + 2]];
        Some([row(0), row(1), row(2)])
    };
    let preferred =
        [Illuminant::D65, Illuminant::D55, Illuminant::Daylight, Illuminant::D50, Illuminant::D75];
    let xyz_to_cam = preferred
        .iter()
        .find_map(|k| img.color_matrix.get(k).and_then(|m| from_flat(m)))
        .or_else(|| img.color_matrix.values().find_map(|m| from_flat(m)));
    xyz_to_cam.and_then(xyz_cam_from).unwrap_or_else(xyz_cam_srgb)
}

/// The file's balance, or the one that makes the frame's mean grey.
fn balance_of(
    img: &RawImage,
    raw: &[u16],
    frame_x: usize,
    frame_y: usize,
    frame_w: usize,
    frame_h: usize,
    sensor: &XTile,
    span: f64,
    black_at: &dyn Fn(usize, usize) -> f64,
) -> ([f64; 3], bool) {
    let from_file = [img.wb_coeffs[0], img.wb_coeffs[1], img.wb_coeffs[2]].map(f64::from);
    if from_file.iter().all(|v| v.is_finite() && *v > 0.0) {
        return ([from_file[0] / from_file[1], 1.0, from_file[2] / from_file[1]], true);
    }
    let mut sums = [(0.0f64, 0.0f64); 3];
    for y in 0..frame_h {
        for x in 0..frame_w {
            let sample = (f64::from(raw[(frame_y + y) * img.width + frame_x + x])
                - black_at(frame_x + x, frame_y + y))
                / span;
            let channel = match sensor.color_at((frame_x + x) as isize, (frame_y + y) as isize) {
                Color::R => 0,
                Color::G => 1,
                Color::B => 2,
            };
            sums[channel] = (sums[channel].0 + sample, sums[channel].1 + 1.0);
        }
    }
    let mean = sums.map(|(s, n)| (s / n).max(1e-6));
    ([mean[1] / mean[0], 1.0, mean[1] / mean[2]], false)
}

fn level_of(value: f32, span: f64) -> (u16, bool) {
    if !value.is_finite() || !span.is_finite() || span <= 0.0 {
        return (0, true);
    }
    let level = f64::from(value) / span * f64::from(WHITE);
    let below = level < 0.0;
    let stored = level.round().clamp(0.0, f64::from(WHITE)) as u16;
    (stored, below)
}

fn rt_min(a: f32, b: f32) -> f32 {
    if b < a {
        b
    } else {
        a
    }
}

fn rt_max(a: f32, b: f32) -> f32 {
    if a < b {
        b
    } else {
        a
    }
}

fn lim(val: f32, low: f32, high: f32) -> f32 {
    rt_max(low, rt_min(val, high))
}

fn sqr(x: f32) -> f32 {
    x * x
}

fn is_green(xtrans: &[[u8; 6]; 6], row: i32, col: i32) -> bool {
    xtrans[row.rem_euclid(3) as usize][col.rem_euclid(3) as usize] & 1 == 1
}

fn fcol(xtrans: &[[u8; 6]; 6], row: i32, col: i32) -> i32 {
    i32::from(xtrans[row.rem_euclid(6) as usize][col.rem_euclid(6) as usize])
}

fn raw_at(raw: &[f32], w: i32, n: i32, row: i32, col: i32, off: i32) -> f32 {
    let i = row * w + col + off;
    if i < 0 || i >= n {
        0.0
    } else {
        raw[i as usize]
    }
}

fn interpolate(
    raw: &[f32],
    width: i32,
    height: i32,
    xtrans: &[[u8; 6]; 6],
    xyz_cam: &[[f32; 3]; 3],
    passes: i32,
) -> Planes {
    let n = width * height;
    let mut red = vec![0.0f32; n as usize];
    let mut green = vec![0.0f32; n as usize];
    let mut blue = vec![0.0f32; n as usize];

    let mut allhex = [[[[0i32; 8]; 3]; 3]; 2];
    let mut sgrow = 0i32;
    let mut sgcol = 0i32;
    for row in 0..3 {
        for col in 0..3 {
            let gint = i32::from(is_green(xtrans, row, col));
            let mut ng = 0i32;
            let mut d = 0i32;
            while d < 10 {
                let rr = row + ORTH[d as usize] + 6;
                let cc = col + ORTH[d as usize + 2] + 6;
                if is_green(xtrans, rr, cc) {
                    ng = 0;
                } else {
                    ng += 1;
                }
                if ng == 4 {
                    sgrow = row;
                    sgcol = col;
                }
                if ng == gint + 1 {
                    for c in 0..8 {
                        let v = ORTH[d as usize] * PATT[gint as usize][c * 2]
                            + ORTH[d as usize + 1] * PATT[gint as usize][c * 2 + 1];
                        let h = ORTH[d as usize + 2] * PATT[gint as usize][c * 2]
                            + ORTH[d as usize + 3] * PATT[gint as usize][c * 2 + 1];
                        let slot = ((c as i32) ^ ((gint * 2) & d)) as usize;
                        allhex[0][row as usize][col as usize][slot] = h + v * width;
                        allhex[1][row as usize][col as usize][slot] = h + v * TS;
                    }
                }
                d += 2;
            }
        }
    }

    let ndir = if passes > 1 { 8 } else { 4 };
    let mut right_shift = [0i32; 3];
    for row in 0..3 {
        let mut greens = 0i32;
        for col in 0..3 {
            greens += i32::from(is_green(xtrans, row, col));
        }
        right_shift[row as usize] = i32::from(greens == 2);
    }

    let dir_px = (TS * TS) as usize;
    let mut rgb = vec![0.0f32; 8 * dir_px * 3];
    let lab_w = (TS - 8) as usize;
    let mut lab = vec![0.0f32; 3 * lab_w * lab_w];
    let drv_w = (TS - 10) as usize;
    let mut drv = vec![0.0f32; ndir * drv_w * drv_w];
    // One allocation, as in the original: green limits, then the colour
    // conversion, then the homogeneity map, all over the same bytes.
    let mut hmem = vec![0u8; 3 * lab_w * lab_w * 4];
    let mut homosum = vec![0u8; ndir * (TS as usize) * (TS as usize)];
    let mut homosummax = vec![0u8; (TS as usize) * (TS as usize)];
    let mut gmin = vec![0.0f32; (TS as usize) * (TSH as usize)];
    let mut gmax = vec![0.0f32; (TS as usize) * (TSH as usize)];

    let mut top = 3i32;
    while top < height - 19 {
        let mut left = 3i32;
        while left < width - 19 {
            let mrow_abs = (top + TS).min(height - 3);
            let mcol_abs = (left + TS).min(width - 3);
            rgb.fill(0.0);
            lab.fill(0.0);
            drv.fill(0.0);

            let mut row = top;
            while row < mrow_abs {
                let mut leftstart = left;
                while leftstart < mcol_abs && is_green(xtrans, row, leftstart) {
                    leftstart += 1;
                }
                if leftstart >= mcol_abs {
                    row += 1;
                    continue;
                }
                let coloffset = if right_shift[row.rem_euclid(3) as usize] == 1 {
                    3
                } else {
                    1 + (fcol(xtrans, row, leftstart + 1) & 1)
                };
                if coloffset == 3 {
                    let hex = allhex[0][row.rem_euclid(3) as usize][leftstart.rem_euclid(3) as usize];
                    let mut col = leftstart;
                    while col < mcol_abs {
                        let mut minval = f32::MAX;
                        let mut maxval = 0.0f32;
                        for c in 0..6 {
                            let val = raw_at(raw, width, n, row, col, hex[c]);
                            minval = if minval < val { minval } else { val };
                            maxval = if maxval > val { maxval } else { val };
                        }
                        gset(&mut gmin, &mut gmax, &mut hmem, row - top, (col - left) >> 1, minval, maxval);
                        col += coloffset;
                    }
                } else {
                    let mut col = leftstart;
                    if coloffset == 2 {
                        let hex = allhex[0][row.rem_euclid(3) as usize][col.rem_euclid(3) as usize];
                        let (minval, maxval) = green_span(raw, width, n, row, col, &hex);
                        gset(&mut gmin, &mut gmax, &mut hmem, row - top, (col - left) >> 1, minval, maxval);
                        col += 2;
                    }
                    let hex = allhex[0][row.rem_euclid(3) as usize][col.rem_euclid(3) as usize];
                    while col < mcol_abs - 1 {
                        let (minval, maxval) = green_span(raw, width, n, row, col, &hex);
                        gset(&mut gmin, &mut gmax, &mut hmem, row - top, (col - left) >> 1, minval, maxval);
                        gset(
                            &mut gmin,
                            &mut gmax,
                            &mut hmem,
                            row - top,
                            (col + 1 - left) >> 1,
                            minval,
                            maxval,
                        );
                        col += 3;
                    }
                    if col < mcol_abs {
                        let (minval, maxval) = green_span(raw, width, n, row, col, &hex);
                        gset(&mut gmin, &mut gmax, &mut hmem, row - top, (col - left) >> 1, minval, maxval);
                    }
                }
                row += 1;
            }

            let mut row = top;
            while row < mrow_abs {
                let mut col = left;
                while col < mcol_abs {
                    let f = fcol(xtrans, row, col) as usize;
                    sdir(&mut rgb, 0, row - top, col - left, 0, f, raw_at(raw, width, n, row, col, 0));
                    col += 1;
                }
                row += 1;
            }
            let block = dir_px * 3;
            for c in 1..4 {
                rgb.copy_within(0..block, c * block);
            }

            let mut row = top;
            while row < mrow_abs {
                let mut leftstart = left;
                while leftstart < mcol_abs && is_green(xtrans, row, leftstart) {
                    leftstart += 1;
                }
                if leftstart >= mcol_abs {
                    row += 1;
                    continue;
                }
                let mut coloffset = if right_shift[row.rem_euclid(3) as usize] == 1 {
                    3
                } else {
                    1 + (fcol(xtrans, row, leftstart + 1) & 1)
                };
                if coloffset == 3 {
                    let hex = allhex[0][row.rem_euclid(3) as usize][leftstart.rem_euclid(3) as usize];
                    let mut col = leftstart;
                    while col < mcol_abs {
                        let color = green_color(raw, width, n, row, col, &hex);
                        for c in 0..4 {
                            let (lo, hi) = gget(&gmin, &gmax, row - top, (col - left) >> 1);
                            sdir(&mut rgb, c as i32, row - top, col - left, 0, 1, lim(color[c], lo, hi));
                        }
                        col += coloffset;
                    }
                } else {
                    let hexmod = [
                        allhex[0][row.rem_euclid(3) as usize][leftstart.rem_euclid(3) as usize],
                        allhex[0][row.rem_euclid(3) as usize][(leftstart + coloffset).rem_euclid(3) as usize],
                    ];
                    let mut col = leftstart;
                    let mut hexindex = 0usize;
                    while col < mcol_abs {
                        let hex = hexmod[hexindex];
                        let color = green_color(raw, width, n, row, col, &hex);
                        for c in 0..4 {
                            let (lo, hi) = gget(&gmin, &gmax, row - top, (col - left) >> 1);
                            sdir(
                                &mut rgb,
                                (c ^ 1) as i32,
                                row - top,
                                col - left,
                                0,
                                1,
                                lim(color[c], lo, hi),
                            );
                        }
                        col += coloffset;
                        coloffset ^= 3;
                        hexindex ^= 1;
                    }
                }
                row += 1;
            }

            let mut base = 0i32;
            for pass in 0..passes {
                if pass == 1 {
                    let bytes = 4 * block;
                    rgb.copy_within(0..bytes, bytes);
                    base = 4;
                }
                if pass > 0 {
                    let mut row = top + 2;
                    while row < mrow_abs - 2 {
                        let mut leftstart = left + 2;
                        while leftstart < mcol_abs - 2 && is_green(xtrans, row, leftstart) {
                            leftstart += 1;
                        }
                        if leftstart >= mcol_abs - 2 {
                            row += 1;
                            continue;
                        }
                        let mut coloffset = if right_shift[row.rem_euclid(3) as usize] == 1 {
                            3
                        } else {
                            1 + (fcol(xtrans, row, leftstart + 1) & 1)
                        };
                        if coloffset == 3 {
                            let mut f = fcol(xtrans, row, leftstart);
                            let hex = allhex[1][row.rem_euclid(3) as usize][leftstart.rem_euclid(3) as usize];
                            let mut col = leftstart;
                            while col < mcol_abs - 2 {
                                for d in 3..6 {
                                    let dir = base + (d - 2);
                                    let val = 0.33333333f32
                                        * (gdir(&rgb, dir, row - top, col - left, -2 * hex[d as usize], 1)
                                            + 2.0
                                                * (gdir(
                                                    &rgb,
                                                    dir,
                                                    row - top,
                                                    col - left,
                                                    hex[d as usize],
                                                    1,
                                                ) - gdir(
                                                    &rgb,
                                                    dir,
                                                    row - top,
                                                    col - left,
                                                    hex[d as usize],
                                                    f as usize,
                                                ))
                                            - gdir(
                                                &rgb,
                                                dir,
                                                row - top,
                                                col - left,
                                                -2 * hex[d as usize],
                                                f as usize,
                                            ))
                                        + gdir(&rgb, dir, row - top, col - left, 0, f as usize);
                                    let (lo, hi) = gget(&gmin, &gmax, row - top, (col - left) >> 1);
                                    sdir(&mut rgb, dir, row - top, col - left, 0, 1, lim(val, lo, hi));
                                }
                                col += coloffset;
                                f ^= 2;
                            }
                        } else {
                            let mut f = fcol(xtrans, row, leftstart);
                            let hexmod = [
                                allhex[1][row.rem_euclid(3) as usize][leftstart.rem_euclid(3) as usize],
                                allhex[1][row.rem_euclid(3) as usize]
                                    [(leftstart + coloffset).rem_euclid(3) as usize],
                            ];
                            let mut col = leftstart;
                            let mut hexindex = 0usize;
                            while col < mcol_abs - 2 {
                                let hex = hexmod[hexindex];
                                for d in 3..6 {
                                    let dir = base + ((d - 2) ^ 1);
                                    let val = 0.33333333f32
                                        * (gdir(&rgb, dir, row - top, col - left, -2 * hex[d as usize], 1)
                                            + 2.0
                                                * (gdir(
                                                    &rgb,
                                                    dir,
                                                    row - top,
                                                    col - left,
                                                    hex[d as usize],
                                                    1,
                                                ) - gdir(
                                                    &rgb,
                                                    dir,
                                                    row - top,
                                                    col - left,
                                                    hex[d as usize],
                                                    f as usize,
                                                ))
                                            - gdir(
                                                &rgb,
                                                dir,
                                                row - top,
                                                col - left,
                                                -2 * hex[d as usize],
                                                f as usize,
                                            ))
                                        + gdir(&rgb, dir, row - top, col - left, 0, f as usize);
                                    let (lo, hi) = gget(&gmin, &gmax, row - top, (col - left) >> 1);
                                    sdir(&mut rgb, dir, row - top, col - left, 0, 1, lim(val, lo, hi));
                                }
                                col += coloffset;
                                coloffset ^= 3;
                                f ^= coloffset & 2;
                                hexindex ^= 1;
                            }
                        }
                        row += 1;
                    }
                }

                let sgstartcol = (left - sgcol + 4) / 3 * 3 + sgcol;
                let mut color = [[0.0f32; 6]; 3];
                let mut row = (top - sgrow + 4) / 3 * 3 + sgrow;
                while row < mrow_abs - 2 {
                    let mut col = sgstartcol;
                    let mut h = fcol(xtrans, row, col + 1);
                    while col < mcol_abs - 2 {
                        let mut diff = [0.0f32; 6];
                        let mut i = 1i32;
                        let mut d = 0i32;
                        let mut dir = base;
                        while d < 6 {
                            let mut c = 0i32;
                            while c < 2 {
                                let shift = i << c;
                                let g = 2.0 * gdir(&rgb, dir, row - top, col - left, 0, 1)
                                    - gdir(&rgb, dir, row - top, col - left, shift, 1)
                                    - gdir(&rgb, dir, row - top, col - left, -shift, 1);
                                color[h as usize][d as usize] = g
                                    + gdir(&rgb, dir, row - top, col - left, shift, h as usize)
                                    + gdir(&rgb, dir, row - top, col - left, -shift, h as usize);
                                if d > 1 {
                                    diff[d as usize] += sqr(gdir(&rgb, dir, row - top, col - left, shift, 1)
                                        - gdir(&rgb, dir, row - top, col - left, -shift, 1)
                                        - gdir(&rgb, dir, row - top, col - left, shift, h as usize)
                                        + gdir(&rgb, dir, row - top, col - left, -shift, h as usize))
                                        + sqr(g);
                                }
                                h ^= 2;
                                c += 1;
                            }
                            if d > 2 && (d & 1) == 1 && diff[(d - 1) as usize] < diff[d as usize] {
                                for c in 0..2 {
                                    color[c * 2][d as usize] = color[c * 2][(d - 1) as usize];
                                }
                            }
                            if (d & 1) == 1 || d < 2 {
                                for c in 0..2 {
                                    sdir(
                                        &mut rgb,
                                        dir,
                                        row - top,
                                        col - left,
                                        0,
                                        c * 2,
                                        0.5 * color[c * 2][d as usize],
                                    );
                                }
                                dir += 1;
                            }
                            d += 1;
                            i ^= TS ^ 1;
                            h ^= 2;
                        }
                        col += 3;
                        h ^= 2;
                    }
                    row += 3;
                }

                let mut row = top + 3;
                while row < mrow_abs - 3 {
                    let mut leftstart = left + 3;
                    while leftstart < mcol_abs - 1 && is_green(xtrans, row, leftstart) {
                        leftstart += 1;
                    }
                    if leftstart >= mcol_abs - 1 {
                        row += 1;
                        continue;
                    }
                    let mut coloffset = if right_shift[row.rem_euclid(3) as usize] == 1 { 3 } else { 1 };
                    let cstep = if (row - sgrow) % 3 != 0 { TS } else { 1 };
                    let hstep = 3 * (cstep ^ TS ^ 1);
                    if coloffset == 3 {
                        let mut f = 2 - fcol(xtrans, row, leftstart);
                        let mut col = leftstart;
                        while col < mcol_abs - 3 {
                            for d in 0..4 {
                                let dir = base + d;
                                let along = if d > 1
                                    || ((d ^ cstep) & 1) != 0
                                    || (gdir(&rgb, dir, row - top, col - left, 0, 1)
                                        - gdir(&rgb, dir, row - top, col - left, cstep, 1))
                                    .abs()
                                        + (gdir(&rgb, dir, row - top, col - left, 0, 1)
                                            - gdir(&rgb, dir, row - top, col - left, -cstep, 1))
                                        .abs()
                                        < 2.0
                                            * ((gdir(&rgb, dir, row - top, col - left, 0, 1)
                                                - gdir(&rgb, dir, row - top, col - left, hstep, 1))
                                            .abs()
                                                + (gdir(&rgb, dir, row - top, col - left, 0, 1)
                                                    - gdir(&rgb, dir, row - top, col - left, -hstep, 1))
                                                .abs())
                                {
                                    cstep
                                } else {
                                    hstep
                                };
                                let val = gdir(&rgb, dir, row - top, col - left, 0, 1)
                                    + 0.5
                                        * (gdir(&rgb, dir, row - top, col - left, along, f as usize)
                                            + gdir(&rgb, dir, row - top, col - left, -along, f as usize)
                                            - gdir(&rgb, dir, row - top, col - left, along, 1)
                                            - gdir(&rgb, dir, row - top, col - left, -along, 1));
                                sdir(&mut rgb, dir, row - top, col - left, 0, f as usize, val);
                            }
                            col += coloffset;
                            f ^= 2;
                        }
                    } else {
                        coloffset = if fcol(xtrans, row, leftstart + 1) == 1 { 2 } else { 1 };
                        let mut f = 2 - fcol(xtrans, row, leftstart);
                        let mut col = leftstart;
                        while col < mcol_abs - 3 {
                            for d in 0..4 {
                                let dir = base + d;
                                let along = if d > 1
                                    || ((d ^ cstep) & 1) != 0
                                    || (gdir(&rgb, dir, row - top, col - left, 0, 1)
                                        - gdir(&rgb, dir, row - top, col - left, cstep, 1))
                                    .abs()
                                        + (gdir(&rgb, dir, row - top, col - left, 0, 1)
                                            - gdir(&rgb, dir, row - top, col - left, -cstep, 1))
                                        .abs()
                                        < 2.0
                                            * ((gdir(&rgb, dir, row - top, col - left, 0, 1)
                                                - gdir(&rgb, dir, row - top, col - left, hstep, 1))
                                            .abs()
                                                + (gdir(&rgb, dir, row - top, col - left, 0, 1)
                                                    - gdir(&rgb, dir, row - top, col - left, -hstep, 1))
                                                .abs())
                                {
                                    cstep
                                } else {
                                    hstep
                                };
                                let val = gdir(&rgb, dir, row - top, col - left, 0, 1)
                                    + 0.5
                                        * (gdir(&rgb, dir, row - top, col - left, along, f as usize)
                                            + gdir(&rgb, dir, row - top, col - left, -along, f as usize)
                                            - gdir(&rgb, dir, row - top, col - left, along, 1)
                                            - gdir(&rgb, dir, row - top, col - left, -along, 1));
                                sdir(&mut rgb, dir, row - top, col - left, 0, f as usize, val);
                            }
                            col += coloffset;
                            coloffset ^= 3;
                            f ^= coloffset & 2;
                        }
                    }
                    row += 1;
                }

                let mut topstart = top + 2;
                while topstart < mrow_abs - 2 && (topstart - sgrow) % 3 == 0 {
                    topstart += 1;
                }
                let mut leftstart = left + 2;
                while leftstart < mcol_abs - 2 && (leftstart - sgcol) % 3 == 0 {
                    leftstart += 1;
                }
                if topstart < mrow_abs - 2 && leftstart < mcol_abs - 2 {
                    let coloffsetstart = 2 - (fcol(xtrans, topstart, leftstart + 1) & 1);
                    let mut row = topstart;
                    while row < mrow_abs - 2 {
                        if (row - sgrow) % 3 != 0 {
                            let hexmod = [
                                allhex[1][row.rem_euclid(3) as usize][leftstart.rem_euclid(3) as usize],
                                allhex[1][row.rem_euclid(3) as usize]
                                    [(leftstart + coloffsetstart).rem_euclid(3) as usize],
                            ];
                            let mut col = leftstart;
                            let mut coloffset = coloffsetstart;
                            let mut hexindex = 0usize;
                            while col < mcol_abs - 2 {
                                let hex = hexmod[hexindex];
                                let mut d = 0i32;
                                let mut dir = base;
                                while d < ndir as i32 {
                                    if hex[d as usize] + hex[d as usize + 1] != 0 {
                                        let g = 3.0 * gdir(&rgb, dir, row - top, col - left, 0, 1)
                                            - 2.0
                                                * gdir(&rgb, dir, row - top, col - left, hex[d as usize], 1)
                                            - gdir(&rgb, dir, row - top, col - left, hex[d as usize + 1], 1);
                                        for c in (0..4).step_by(2) {
                                            let val = (g
                                                + 2.0
                                                    * gdir(
                                                        &rgb,
                                                        dir,
                                                        row - top,
                                                        col - left,
                                                        hex[d as usize],
                                                        c,
                                                    )
                                                + gdir(
                                                    &rgb,
                                                    dir,
                                                    row - top,
                                                    col - left,
                                                    hex[d as usize + 1],
                                                    c,
                                                ))
                                                * 0.33333333f32;
                                            sdir(&mut rgb, dir, row - top, col - left, 0, c, val);
                                        }
                                    } else {
                                        let g = 2.0 * gdir(&rgb, dir, row - top, col - left, 0, 1)
                                            - gdir(&rgb, dir, row - top, col - left, hex[d as usize], 1)
                                            - gdir(&rgb, dir, row - top, col - left, hex[d as usize + 1], 1);
                                        for c in (0..4).step_by(2) {
                                            let val = (g
                                                + gdir(&rgb, dir, row - top, col - left, hex[d as usize], c)
                                                + gdir(
                                                    &rgb,
                                                    dir,
                                                    row - top,
                                                    col - left,
                                                    hex[d as usize + 1],
                                                    c,
                                                ))
                                                * 0.5;
                                            sdir(&mut rgb, dir, row - top, col - left, 0, c, val);
                                        }
                                    }
                                    d += 2;
                                    dir += 1;
                                }
                                col += coloffset;
                                coloffset ^= 3;
                                hexindex ^= 1;
                            }
                        }
                        row += 1;
                    }
                }
            }

            let mut mrow = mrow_abs - top;
            let mut mcol = mcol_abs - left;
            let use_lab = passes > 1;
            if use_lab {
                for d in 0..ndir {
                    cielab(&rgb, d as i32, &mut lab, lab_w, mrow - 8, xyz_cam);
                    let f = dir_off(d);
                    for row in 5..mrow - 5 {
                        for col in 5..mcol - 5 {
                            let l0 = lat(&lab, 0, lab_w, row - 4, col - 4, 0);
                            let g = 2.0 * l0
                                - lat(&lab, 0, lab_w, row - 4, col - 4, f)
                                - lat(&lab, 0, lab_w, row - 4, col - 4, -f);
                            let a = 2.0 * lat(&lab, 1, lab_w, row - 4, col - 4, 0)
                                - lat(&lab, 1, lab_w, row - 4, col - 4, f)
                                - lat(&lab, 1, lab_w, row - 4, col - 4, -f)
                                + g * 2.1551724;
                            let b = 2.0 * lat(&lab, 2, lab_w, row - 4, col - 4, 0)
                                - lat(&lab, 2, lab_w, row - 4, col - 4, f)
                                - lat(&lab, 2, lab_w, row - 4, col - 4, -f)
                                - g * 0.86206896;
                            dset(&mut drv, drv_w, d, row - 5, col - 5, sqr(g) + sqr(a) + sqr(b));
                        }
                    }
                }
            } else {
                for d in 0..ndir {
                    for row in 4..mrow - 4 {
                        for col in 4..mcol - 4 {
                            let r = gdir(&rgb, d as i32, row, col, 0, 0);
                            let g = gdir(&rgb, d as i32, row, col, 0, 1);
                            let b = gdir(&rgb, d as i32, row, col, 0, 2);
                            let y = 0.2627 * r + 0.6780 * g + 0.0593 * b;
                            lset(&mut lab, lab_w, 0, row - 4, col - 4, y);
                            lset(&mut lab, lab_w, 1, row - 4, col - 4, (b - y) * 0.56433);
                            lset(&mut lab, lab_w, 2, row - 4, col - 4, (r - y) * 0.67815);
                        }
                    }
                    let f = dir_off(d);
                    for row in 5..mrow - 5 {
                        for col in 5..mcol - 5 {
                            let y = sqr(2.0 * lat(&lab, 0, lab_w, row - 4, col - 4, 0)
                                - lat(&lab, 0, lab_w, row - 4, col - 4, f)
                                - lat(&lab, 0, lab_w, row - 4, col - 4, -f));
                            let u = sqr(2.0 * lat(&lab, 1, lab_w, row - 4, col - 4, 0)
                                - lat(&lab, 1, lab_w, row - 4, col - 4, f)
                                - lat(&lab, 1, lab_w, row - 4, col - 4, -f));
                            let v = sqr(2.0 * lat(&lab, 2, lab_w, row - 4, col - 4, 0)
                                - lat(&lab, 2, lab_w, row - 4, col - 4, f)
                                - lat(&lab, 2, lab_w, row - 4, col - 4, -f));
                            dset(&mut drv, drv_w, d, row - 5, col - 5, y + u + v);
                        }
                    }
                }
            }

            // Cells the map does not write keep whatever this buffer already holds:
            // the green limits, with this direction's colour conversion over them.
            let wrote_rows = (mrow - 8).max(0);
            let wrote_cols = if use_lab { lab_w as i32 } else { (mcol - 8).max(0) };
            stamp_lab(&mut hmem, &lab, lab_w, wrote_rows, wrote_cols);

            for row in 6..mrow - 6 {
                for col in 6..mcol - 6 {
                    let mut tr = rt_min(
                        dget(&drv, drv_w, 0, row - 5, col - 5),
                        dget(&drv, drv_w, 1, row - 5, col - 5),
                    );
                    for d in 2..ndir {
                        tr = rt_min(dget(&drv, drv_w, d, row - 5, col - 5), tr);
                    }
                    tr *= 8.0;
                    for d in 0..ndir {
                        let mut temp = 0u8;
                        for v in -1..=1 {
                            for h in -1..=1 {
                                if dget(&drv, drv_w, d, row + v - 5, col + h - 5) <= tr {
                                    temp += 1;
                                }
                            }
                        }
                        hset(&mut hmem, d, row, col, temp);
                    }
                }
            }

            if height - top < TS + 4 {
                mrow = height - top + 2;
            }
            if width - left < TS + 4 {
                mcol = width - left + 2;
            }

            let startcol = left.min(8);
            for d in 0..ndir {
                let mut row = top.min(8);
                while row < mrow - 8 {
                    let mut col = startcol;
                    if col < mcol - 8 {
                        let mut v5 = [0i32; 5];
                        for v in -2..=2 {
                            for h in -2..=2 {
                                v5[(2 + h) as usize] += i32::from(hget(&hmem, d, row + v, col + h));
                            }
                        }
                        let mut block = v5.iter().sum::<i32>();
                        hset(&mut homosum, d, row, col, block as u8);
                        col += 1;
                        let mut voffset = 0i32;
                        while col < mcol - 8 {
                            if voffset == 5 {
                                voffset = 0;
                            }
                            let mut colsum = 0i32;
                            for v in -2..=2 {
                                colsum += i32::from(hget(&hmem, d, row + v, col + 2));
                            }
                            block -= v5[voffset as usize];
                            block += colsum;
                            v5[voffset as usize] = colsum;
                            hset(&mut homosum, d, row, col, block as u8);
                            col += 1;
                            voffset += 1;
                        }
                    }
                    row += 1;
                }
            }

            let mut row = top.min(8);
            while row < mrow - 8 {
                let mut col = startcol;
                while col < mcol - 8 {
                    let mut maxval = hget(&homosum, 0, row, col);
                    for d in 1..ndir {
                        let v = hget(&homosum, d, row, col);
                        if maxval < v {
                            maxval = v;
                        }
                    }
                    maxval -= maxval >> 3;
                    homosummax[(row as usize) * (TS as usize) + col as usize] = maxval;
                    let alias = (ndir - 1) * (TS as usize) * (TS as usize)
                        + (row as usize) * (TS as usize)
                        + col as usize;
                    if alias < hmem.len() {
                        hmem[alias] = maxval;
                    }
                    col += 1;
                }
                row += 1;
            }

            let mut row = top.min(8);
            while row < mrow - 8 {
                let mut col = left.min(8);
                while col < mcol - 8 {
                    let mut hm = [0u8; 8];
                    for d in 0..4 {
                        hm[d] = hget(&homosum, d, row, col);
                    }
                    for d in 4..ndir {
                        hm[d] = hget(&homosum, d, row, col);
                        if hm[d - 4] < hm[d] {
                            hm[d - 4] = 0;
                        } else if hm[d - 4] > hm[d] {
                            hm[d] = 0;
                        }
                    }
                    let mut avg = [0.0f32; 4];
                    let maxval = homosummax[(row as usize) * (TS as usize) + col as usize];
                    for d in 0..ndir {
                        if hm[d] >= maxval {
                            for c in 0..3 {
                                avg[c] += gdir(&rgb, d as i32, row, col, 0, c);
                            }
                            avg[3] += 1.0;
                        }
                    }
                    let at = (row + top) * width + (col + left);
                    if at >= 0 && at < n {
                        red[at as usize] = rt_max(0.0, avg[0] / avg[3]);
                        green[at as usize] = rt_max(0.0, avg[1] / avg[3]);
                        blue[at as usize] = rt_max(0.0, avg[2] / avg[3]);
                    }
                    col += 1;
                }
                row += 1;
            }

            left += TS - 16;
        }
        top += TS - 16;
    }

    let border = if passes > 1 { 8 } else { 11 };
    xtrans_border(raw, &mut red, &mut green, &mut blue, width, height, xtrans, border);
    (red, green, blue)
}

fn green_span(raw: &[f32], w: i32, n: i32, row: i32, col: i32, hex: &[i32; 8]) -> (f32, f32) {
    let mut minval = f32::MAX;
    let mut maxval = 0.0f32;
    for c in 0..6 {
        let val = raw_at(raw, w, n, row, col, hex[c]);
        minval = if minval < val { minval } else { val };
        maxval = if maxval > val { maxval } else { val };
    }
    (minval, maxval)
}

fn green_color(raw: &[f32], w: i32, n: i32, row: i32, col: i32, hex: &[i32; 8]) -> [f32; 4] {
    let pix = |off: i32| raw_at(raw, w, n, row, col, off);
    let mut color = [0.0f32; 4];
    color[0] = 0.6796875 * (pix(hex[1]) + pix(hex[0])) - 0.1796875 * (pix(2 * hex[1]) + pix(2 * hex[0]));
    color[1] = 0.87109375 * pix(hex[3]) + pix(hex[2]) * 0.12890625 + 0.359375 * (pix(0) - pix(-hex[2]));
    for c in 0..2 {
        color[2 + c] = 0.640625 * pix(hex[4 + c])
            + 0.359375 * pix(-2 * hex[4 + c])
            + 0.12890625 * (2.0 * pix(0) - pix(3 * hex[4 + c]) - pix(-3 * hex[4 + c]));
    }
    color
}

fn gset(gmin: &mut [f32], gmax: &mut [f32], mem: &mut [u8], row: i32, half: i32, minval: f32, maxval: f32) {
    if row < 0 || half < 0 || row >= TS || half >= TSH {
        return;
    }
    let i = (row * TSH + half) as usize;
    gmin[i] = minval;
    gmax[i] = maxval;
    let off = i * 8;
    if off + 8 <= mem.len() {
        mem[off..off + 4].copy_from_slice(&minval.to_le_bytes());
        mem[off + 4..off + 8].copy_from_slice(&maxval.to_le_bytes());
    }
}

fn stamp_lab(mem: &mut [u8], lab: &[f32], lab_w: usize, rows: i32, cols: i32) {
    if rows <= 0 || cols <= 0 {
        return;
    }
    let w = lab_w;
    for plane in 0..3 {
        for row in 0..rows as usize {
            for col in 0..cols as usize {
                let at = plane * w * w + row * w + col;
                let off = at * 4;
                if at < lab.len() && off + 4 <= mem.len() {
                    mem[off..off + 4].copy_from_slice(&lab[at].to_le_bytes());
                }
            }
        }
    }
}

fn gget(gmin: &[f32], gmax: &[f32], row: i32, half: i32) -> (f32, f32) {
    if row < 0 || half < 0 || row >= TS || half >= TSH {
        return (0.0, 0.0);
    }
    let i = (row * TSH + half) as usize;
    (gmin[i], gmax[i])
}

fn dir_index(dir: i32, row: i32, col: i32, off: i32) -> i32 {
    let pix = row * TS + col + off;
    dir * TS * TS + pix
}

fn gdir(rgb: &[f32], dir: i32, row: i32, col: i32, off: i32, ch: usize) -> f32 {
    let i = dir_index(dir, row, col, off);
    let n = rgb.len() as i32 / 3;
    if i < 0 || i >= n {
        0.0
    } else {
        rgb[(i as usize) * 3 + ch]
    }
}

fn sdir(rgb: &mut [f32], dir: i32, row: i32, col: i32, off: i32, ch: usize, v: f32) {
    let i = dir_index(dir, row, col, off);
    let n = rgb.len() as i32 / 3;
    if i >= 0 && i < n {
        rgb[(i as usize) * 3 + ch] = v;
    }
}

fn dir_off(d: usize) -> i32 {
    let dir = [1, TS, TS + 1, TS - 1];
    let f = dir[d & 3];
    if f == 1 {
        1
    } else {
        f - 8
    }
}

fn lset(lab: &mut [f32], w: usize, plane: usize, row: i32, col: i32, v: f32) {
    if row < 0 || col < 0 || row >= w as i32 || col >= w as i32 {
        return;
    }
    lab[plane * w * w + (row as usize) * w + col as usize] = v;
}

fn lat(lab: &[f32], plane: usize, w: usize, row: i32, col: i32, off: i32) -> f32 {
    let i = row * w as i32 + col + off;
    let plane_n = (w * w) as i32;
    let at = plane as i32 * plane_n + i;
    if i < 0 || i >= plane_n {
        0.0
    } else {
        lab[at as usize]
    }
}

fn dset(drv: &mut [f32], w: usize, d: usize, row: i32, col: i32, v: f32) {
    if row < 0 || col < 0 || row >= w as i32 || col >= w as i32 {
        return;
    }
    drv[d * w * w + (row as usize) * w + col as usize] = v;
}

fn dget(drv: &[f32], w: usize, d: usize, row: i32, col: i32) -> f32 {
    if row < 0 || col < 0 || row >= w as i32 || col >= w as i32 || d * w * w >= drv.len() {
        return 0.0;
    }
    drv[d * w * w + (row as usize) * w + col as usize]
}

fn hset(homo: &mut [u8], d: usize, row: i32, col: i32, v: u8) {
    let side = TS as usize;
    if row < 0 || col < 0 || row >= TS || col >= TS {
        return;
    }
    homo[d * side * side + (row as usize) * side + col as usize] = v;
}

fn hget(homo: &[u8], d: usize, row: i32, col: i32) -> u8 {
    let side = TS as usize;
    if row < 0 || col < 0 || row >= TS || col >= TS || d * side * side >= homo.len() {
        return 0;
    }
    homo[d * side * side + (row as usize) * side + col as usize]
}

fn cbrt_lut() -> &'static [f32] {
    static LUT: OnceLock<Vec<f32>> = OnceLock::new();
    LUT.get_or_init(|| {
        (0..0x14000)
            .map(|i| {
                let r = f64::from(i) / 65535.0;
                let y = if r > 216.0 / 24389.0 { r.cbrt() } else { (24389.0 / 27.0 * r + 16.0) / 116.0 };
                y as f32
            })
            .collect()
    })
}

/// Scalar tail of `RawImageSource::cielab`. The table is the one that
/// file builds for `i / 65535`. `LUTf::operator[]` clips an index onto
/// that table, and so does this.
fn cielab(rgb: &[f32], dir: i32, lab: &mut [f32], lab_w: usize, rows: i32, xyz_cam: &[[f32; 3]; 3]) {
    let lut = cbrt_lut();
    let last = (lut.len() - 1) as i32;
    for i in 0..rows {
        for j in 0..(TS - 8) {
            let mut xyz = [0.5f32; 3];
            for c in 0..3 {
                let val = gdir(rgb, dir, 4 + i, 4 + j, 0, c);
                xyz[0] += xyz_cam[0][c] * val;
                xyz[1] += xyz_cam[1][c] * val;
                xyz[2] += xyz_cam[2][c] * val;
            }
            let cube = |v: f32| {
                let k = (v as i32).clamp(0, last) as usize;
                lut[k]
            };
            let x = cube(xyz[0]);
            let y = cube(xyz[1]);
            let z = cube(xyz[2]);
            lset(lab, lab_w, 0, i, j, 116.0 * y - 16.0);
            lset(lab, lab_w, 1, i, j, 500.0 * (x - y));
            lset(lab, lab_w, 2, i, j, 200.0 * (y - z));
        }
    }
}

fn xtrans_border(
    raw: &[f32],
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    width: i32,
    height: i32,
    xtrans: &[[u8; 6]; 6],
    border: i32,
) {
    let n = width * height;
    let weight = [[0.25f32, 0.5, 0.25], [0.5, 0.0, 0.5], [0.25, 0.5, 0.25]];
    for row in 0..height {
        let mut col = 0i32;
        while col < width {
            if col == border && row >= border && row < height - border {
                col = width - border;
                if col >= width {
                    break;
                }
            }
            let mut sum = [0.0f32; 6];
            // The source starts y at max(0, row-1) and v at 0 on the first
            // row, else -1, and steps them together.
            let mut y = if row == 0 { 0 } else { row - 1 };
            let mut v = if row == 0 { 0 } else { -1 };
            let y_end = (row + 1).min(height - 1);
            while y <= y_end {
                let mut x = if col == 0 { 0 } else { col - 1 };
                let mut h = if col == 0 { 0 } else { -1 };
                let x_end = (col + 1).min(width - 1);
                while x <= x_end {
                    let f = fcol(xtrans, y, x) as usize;
                    let sample = raw_at(raw, width, n, y, x, 0);
                    let w = weight[(v + 1) as usize][(h + 1) as usize];
                    sum[f] += sample * w;
                    sum[f + 3] += w;
                    x += 1;
                    h += 1;
                }
                y += 1;
                v += 1;
            }
            let at = (row * width + col) as usize;
            match fcol(xtrans, row, col) {
                0 => {
                    red[at] = raw_at(raw, width, n, row, col, 0);
                    green[at] = sum[1] / sum[4];
                    blue[at] = sum[2] / sum[5];
                }
                1 => {
                    if sum[3] == 0.0 {
                        let v = raw_at(raw, width, n, row, col, 0);
                        red[at] = v;
                        green[at] = v;
                        blue[at] = v;
                    } else {
                        red[at] = sum[0] / sum[3];
                        green[at] = raw_at(raw, width, n, row, col, 0);
                        blue[at] = sum[2] / sum[5];
                    }
                }
                _ => {
                    red[at] = sum[0] / sum[3];
                    green[at] = sum[1] / sum[4];
                    blue[at] = raw_at(raw, width, n, row, col, 0);
                }
            }
            col += 1;
        }
    }
}

fn median7(mut a: [f32; 7]) -> f32 {
    let mut tmp = rt_min(a[0], a[5]);
    a[5] = rt_max(a[0], a[5]);
    a[0] = tmp;
    tmp = rt_min(a[0], a[3]);
    a[3] = rt_max(a[0], a[3]);
    a[0] = tmp;
    tmp = rt_min(a[1], a[6]);
    a[6] = rt_max(a[1], a[6]);
    a[1] = tmp;
    tmp = rt_min(a[2], a[4]);
    a[4] = rt_max(a[2], a[4]);
    a[2] = tmp;
    a[1] = rt_max(a[0], a[1]);
    tmp = rt_min(a[3], a[5]);
    a[5] = rt_max(a[3], a[5]);
    a[3] = tmp;
    tmp = rt_min(a[2], a[6]);
    a[6] = rt_max(a[2], a[6]);
    a[3] = rt_max(tmp, a[3]);
    a[3] = rt_min(a[3], a[6]);
    tmp = rt_min(a[4], a[5]);
    a[4] = rt_max(a[1], tmp);
    tmp = rt_min(a[1], tmp);
    a[3] = rt_max(tmp, a[3]);
    rt_min(a[3], a[4])
}

fn middle4of6(a: [f32; 6]) -> [f32; 4] {
    let mut res = [0.0f32; 4];
    res[0] = rt_min(a[1], a[2]);
    res[1] = rt_max(a[1], a[2]);
    let mut left = rt_min(a[0], res[1]);
    res[1] = rt_max(a[0], res[1]);
    let mut tmp = rt_min(left, res[0]);
    res[0] = rt_max(left, res[0]);
    left = tmp;
    res[3] = rt_min(a[4], a[5]);
    let mut right = rt_max(a[4], a[5]);
    res[2] = rt_min(a[3], right);
    right = rt_max(a[3], right);
    tmp = rt_min(res[2], res[3]);
    res[3] = rt_max(res[2], res[3]);
    res[2] = rt_max(left, tmp);
    res[1] = rt_min(res[1], right);
    res
}

fn yiq(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    let i = 0.596 * r - 0.275 * g - 0.321 * b;
    let q = 0.212 * r - 0.523 * g + 0.311 * b;
    (y, i, q)
}

fn to_rgb(y: f32, i: f32, q: f32) -> (f32, f32, f32) {
    (y + 0.956 * i + 0.621 * q, y - 0.272 * i - 0.647 * q, y - 1.105 * i + 1.702 * q)
}

fn suppress(red: &mut [f32], green: &mut [f32], blue: &mut [f32], width: usize, height: usize, steps: u8) {
    if height < 4 || width < 4 || steps == 0 {
        return;
    }
    let mut conv_y = vec![0.0f32; 3 * width];
    let mut conv_i = vec![0.0f32; 3 * width];
    let mut conv_q = vec![0.0f32; 3 * width];
    let mut out_i = vec![0.0f32; 3 * width];
    let mut out_q = vec![0.0f32; 3 * width];
    for _ in 0..steps {
        false_color_pass(
            red,
            green,
            blue,
            width,
            height,
            &mut conv_y,
            &mut conv_i,
            &mut conv_q,
            &mut out_i,
            &mut out_q,
        );
    }
}

fn put_slot(buf: &mut [f32], w: usize, which: usize, src: &[f32]) {
    let a = which * w;
    buf[a..a + w].copy_from_slice(src);
}

fn convert_row(
    red: &[f32],
    green: &[f32],
    blue: &[f32],
    w: usize,
    row: usize,
    y: &mut [f32],
    i: &mut [f32],
    q: &mut [f32],
) {
    for j in 0..w {
        let (yy, ii, qq) = yiq(red[row * w + j], green[row * w + j], blue[row * w + j]);
        y[j] = yy;
        i[j] = ii;
        q[j] = qq;
    }
}

/// Scalar `processFalseColorCorrectionThread` over the whole frame, the
/// build without OpenMP: one pass from row 1 up to the last but one.
/// The closing row reads the converted colour of the row below it, not
/// that row's median.
fn false_color_pass(
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    w: usize,
    h: usize,
    conv_y: &mut [f32],
    conv_i: &mut [f32],
    conv_q: &mut [f32],
    out_i: &mut [f32],
    out_q: &mut [f32],
) {
    let row_from = 1usize;
    let row_to = h - 1;
    let mut yy = vec![0.0f32; w];
    let mut ii = vec![0.0f32; w];
    let mut qq = vec![0.0f32; w];

    let px = (row_from - 1) % 3;
    let cx = row_from % 3;
    convert_row(red, green, blue, w, row_from - 1, &mut yy, &mut ii, &mut qq);
    put_slot(conv_y, w, px, &yy);
    put_slot(conv_i, w, px, &ii);
    put_slot(conv_q, w, px, &qq);
    put_slot(out_i, w, px, &ii);
    put_slot(out_q, w, px, &qq);
    convert_row(red, green, blue, w, row_from, &mut yy, &mut ii, &mut qq);
    put_slot(conv_y, w, cx, &yy);
    put_slot(conv_i, w, cx, &ii);
    put_slot(conv_q, w, cx, &qq);

    for i in row_from..row_to {
        let px = (i - 1) % 3;
        let cx = i % 3;
        let nx = (i + 1) % 3;
        convert_row(red, green, blue, w, i + 1, &mut yy, &mut ii, &mut qq);
        put_slot(conv_y, w, nx, &yy);
        put_slot(conv_i, w, nx, &ii);
        put_slot(conv_q, w, nx, &qq);
        median_channel(conv_i, out_i, w, px, cx, nx);
        median_channel(conv_q, out_q, w, px, cx, nx);
        if i > row_from {
            paint_row(red, green, blue, w, i - 1, conv_y, out_i, out_q, None, px, px, cx, nx);
        }
    }
    let px = (row_to - 2) % 3;
    let cx = (row_to - 1) % 3;
    let nx = row_to % 3;
    paint_row(red, green, blue, w, row_to - 1, conv_y, out_i, out_q, Some((conv_i, conv_q)), cx, px, cx, nx);
}

fn median_channel(conv: &[f32], out: &mut [f32], w: usize, px: usize, cx: usize, nx: usize) {
    let mut pre1 = [conv[px * w], conv[cx * w], conv[nx * w]];
    let mut pre2 = [conv[px * w + 1], conv[cx * w + 1], conv[nx * w + 1]];
    out[cx * w] = conv[cx * w];
    let mut j = 1usize;
    while j < w - 2 {
        let post1 = [conv[px * w + j + 1], conv[cx * w + j + 1], conv[nx * w + j + 1]];
        let middle = middle4of6([pre2[0], pre2[1], pre2[2], post1[0], post1[1], post1[2]]);
        out[cx * w + j] = median7([pre1[0], pre1[1], pre1[2], middle[0], middle[1], middle[2], middle[3]]);
        let post2 = [conv[px * w + j + 2], conv[cx * w + j + 2], conv[nx * w + j + 2]];
        out[cx * w + j + 1] =
            median7([post2[0], post2[1], post2[2], middle[0], middle[1], middle[2], middle[3]]);
        pre1 = post1;
        pre2 = post2;
        j += 2;
    }
    out[cx * w + w - 1] = conv[cx * w + w - 1];
    out[cx * w + w - 2] = conv[cx * w + w - 2];
}

/// Blur one row back to RGB. `y_slot` is the luminance row. `px`, `cx`
/// and `nx` are the three median rows. `raw_nx`, when set, is the
/// converted colour of the row below, which the closing row uses in
/// place of a median.
fn paint_row(
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    w: usize,
    row: usize,
    conv_y: &[f32],
    out_i: &[f32],
    out_q: &[f32],
    raw_nx: Option<(&[f32], &[f32])>,
    y_slot: usize,
    px: usize,
    cx: usize,
    nx: usize,
) {
    let onebynine = 1.0f32 / 9.0;
    let store = |red: &mut [f32], green: &mut [f32], blue: &mut [f32], j: usize, y: f32, i: f32, q: f32| {
        let (r, g, b) = to_rgb(y, i, q);
        red[row * w + j] = r;
        green[row * w + j] = g;
        blue[row * w + j] = b;
    };
    store(red, green, blue, 0, conv_y[y_slot * w], out_i[y_slot * w], out_q[y_slot * w]);
    for j in 1..w - 1 {
        let (ni0, ni1, ni2, nq0, nq1, nq2) = if let Some((ci, cq)) = raw_nx {
            (
                ci[nx * w + j - 1],
                ci[nx * w + j],
                ci[nx * w + j + 1],
                cq[nx * w + j - 1],
                cq[nx * w + j],
                cq[nx * w + j + 1],
            )
        } else {
            (
                out_i[nx * w + j - 1],
                out_i[nx * w + j],
                out_i[nx * w + j + 1],
                out_q[nx * w + j - 1],
                out_q[nx * w + j],
                out_q[nx * w + j + 1],
            )
        };
        // Nine terms, left to right, as the original writes the blur.
        let ii = (out_i[px * w + j - 1]
            + out_i[px * w + j]
            + out_i[px * w + j + 1]
            + out_i[cx * w + j - 1]
            + out_i[cx * w + j]
            + out_i[cx * w + j + 1]
            + ni0
            + ni1
            + ni2)
            * onebynine;
        let qq = (out_q[px * w + j - 1]
            + out_q[px * w + j]
            + out_q[px * w + j + 1]
            + out_q[cx * w + j - 1]
            + out_q[cx * w + j]
            + out_q[cx * w + j + 1]
            + nq0
            + nq1
            + nq2)
            * onebynine;
        store(red, green, blue, j, conv_y[y_slot * w + j], ii, qq);
    }
    store(
        red,
        green,
        blue,
        w - 1,
        conv_y[y_slot * w + w - 1],
        out_i[y_slot * w + w - 1],
        out_q[y_slot * w + w - 1],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fuji() -> [[u8; 6]; 6] {
        let name = b"GGRGGBGGBGGRBRGRBGGGBGGRGGRGGBRBGBRG";
        let mut t = [[0u8; 6]; 6];
        for (i, c) in name.iter().enumerate() {
            t[i / 6][i % 6] = match c {
                b'R' => 0,
                b'B' => 2,
                _ => 1,
            };
        }
        t
    }

    fn mosaic(w: usize, h: usize, xtrans: [[u8; 6]; 6]) -> Vec<f32> {
        let mut raw = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let c = xtrans[y % 6][x % 6];
                let smooth = 2000.0 + 30.0 * x as f32 + 12.0 * y as f32;
                let edge = if x * 3 > w { 1500.0 } else { 0.0 };
                let fine = ((x * 5 + y * 3) % 17) as f32 * 20.0;
                let bias = match c {
                    0 => 1.15,
                    2 => 0.72,
                    _ => 1.0,
                };
                raw[y * w + x] = (smooth + edge + fine) * bias;
            }
        }
        raw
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

    #[test]
    fn the_origin_tile_is_the_fuji_pattern_and_black_stays_black() {
        let sensor = mimizan_lab_xtrans::xtrans::XTile::from_name(mimizan_lab_xtrans::xtrans::FUJI).unwrap();
        assert_eq!(pattern_at_origin(&sensor)[0], [1, 1, 0, 1, 1, 2]);
        let (mid, under) = level_of(500.0, 1000.0);
        assert!(!under);
        assert_eq!(mid, (500.0 / 1000.0 * f64::from(WHITE)).round() as u16);
        let (zero, below) = level_of(-2.0, 1000.0);
        assert!(below);
        assert_eq!(zero, 0);
    }

    /// What dcraw's `cam_xyz_coeff` and RawTherapee's lines after it make of
    /// the camera tables of the X-T3, the X-T2 and the X-Pro1, bit for bit.
    /// Each row adds up to one: a grey photosite of the balanced mosaic is
    /// a grey in Lab.
    // 0.5235 is the X-T2's table, not a sixth of π.
    #[allow(clippy::approx_constant)]
    #[test]
    fn the_lab_matrix_is_rawtherapees_and_keeps_grey_grey() {
        let cameras: [([[f32; 3]; 3], [u32; 9]); 3] = [
            (
                [[1.3426, -0.6334, -0.1177], [-0.4244, 1.2136, 0.2371], [-0.058, 0.1303, 0.598]],
                [
                    0x3ef7_34c3,
                    0x3f06_3d4f,
                    0xbbeb_d880,
                    0x3e22_567d,
                    0x3f8b_bb20,
                    0xbe80_17c1,
                    0x3c15_f816,
                    0xbe32_4057,
                    0x3f95_1c1a,
                ],
            ),
            (
                [[1.1434, -0.4948, -0.121], [-0.3746, 1.2042, 0.1903], [-0.0666, 0.1479, 0.5235]],
                [
                    0x3efa_fe89,
                    0x3ee6_7348,
                    0x3d74_7168,
                    0x3e11_5107,
                    0x3f86_1923,
                    0xbe42_1a20,
                    0x3c90_57c3,
                    0xbe63_30a0,
                    0x3f9a_24b5,
                ],
            ),
            (
                [[1.0413, -0.3996, -0.0993], [-0.3721, 1.164, 0.2361], [-0.0733, 0.154, 0.6011]],
                [
                    0x3f0e_3a1e,
                    0x3ed5_95d4,
                    0x3cdf_5f00,
                    0x3e28_38cf,
                    0x3f8b_9959,
                    0xbe82_81cb,
                    0x3ca7_d200,
                    0xbe59_5228,
                    0x3f98_8afc,
                ],
            ),
        ];
        for (xyz_to_cam, bits) in cameras {
            let m = xyz_cam_from(xyz_to_cam).expect("the table inverts");
            let got: Vec<u32> = m.as_flattened().iter().map(|v| v.to_bits()).collect();
            assert_eq!(got, bits, "{xyz_to_cam:?}");
            for row in m {
                assert!((row[0] + row[1] + row[2] - 1.0).abs() < 1.0e-5, "white is not white: {row:?}");
            }
        }
        assert!(xyz_cam_from([[0.0; 3]; 3]).is_none());
        assert!(xyz_cam_from([[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [1.0, 0.0, 1.0]]).is_none());
    }

    #[test]
    fn the_middle_of_seven_is_the_median() {
        assert_eq!(median7([1.0, 9.0, 3.0, 7.0, 5.0, 4.0, 8.0]), 5.0);
    }

    #[test]
    fn a_small_frame_is_refused() {
        let raw = vec![0.0; 8 * 8];
        assert!(demosaic(&raw, 8, 8, fuji(), xyz_cam_srgb(), PASS_MEDIUM, 0).is_err());
    }

    #[test]
    fn another_pass_count_is_refused() {
        let raw = mosaic(48, 48, fuji());
        assert!(demosaic(&raw, 48, 48, fuji(), xyz_cam_srgb(), 2, 0).is_err());
    }

    #[test]
    fn the_same_mosaic_comes_back_the_same() {
        let xtrans = fuji();
        let raw = mosaic(96, 80, xtrans);
        let once = demosaic(&raw, 96, 80, xtrans, xyz_cam_srgb(), PASS_BEST, 0).unwrap();
        let twice = demosaic(&raw, 96, 80, xtrans, xyz_cam_srgb(), PASS_BEST, 0).unwrap();
        assert_eq!(once.0, twice.0);
        assert!(once.1.iter().any(|v| *v > 0.0));
        assert!(once.0.iter().chain(&once.1).chain(&once.2).all(|v| v.is_finite()));
        let one = demosaic(&raw, 96, 80, xtrans, xyz_cam_srgb(), PASS_MEDIUM, 0).unwrap();
        assert_ne!(signature(&one.0, &one.1, &one.2), signature(&once.0, &once.1, &once.2));
        let cleaned = demosaic(&raw, 96, 80, xtrans, xyz_cam_srgb(), PASS_BEST, 3).unwrap();
        assert!(cleaned.0.iter().all(|v| v.is_finite()));
    }

    fn max_abs(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max)
    }

    /// The scalar original, when `MARKESTEIJN_ORACLE` names the program
    /// built from RawTherapee's own file. Unset, the frozen signatures stand
    /// for it. A name with no file behind it is a mistake, not a reason to
    /// skip.
    fn oracle(
        raw: &[f32],
        w: usize,
        h: usize,
        xtrans: [[u8; 6]; 6],
        xyz: [[f32; 3]; 3],
        passes: u8,
        steps: u8,
    ) -> Option<Planes> {
        let path = std::env::var("MARKESTEIJN_ORACLE").ok()?;
        assert!(std::path::Path::new(&path).is_file(), "MARKESTEIJN_ORACLE names no file: {path}");
        // Tests run side by side, and two of them ask for the same size.
        static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("markesteijn-oracle-{}-{call}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let input = dir.join("in.bin");
        let output = dir.join("out.bin");
        let mut bytes = Vec::new();
        for v in [w as u32, h as u32, u32::from(passes), u32::from(passes > 1), u32::from(steps)] {
            bytes.extend(v.to_le_bytes());
        }
        for row in xtrans {
            bytes.extend(row);
        }
        for row in xyz {
            for v in row {
                bytes.extend(v.to_le_bytes());
            }
        }
        for v in raw {
            bytes.extend(v.to_le_bytes());
        }
        std::fs::write(&input, bytes).unwrap();
        let status = std::process::Command::new(&path)
            .arg(&input)
            .arg(&output)
            .status()
            .expect("the scalar original runs");
        assert!(status.success(), "the scalar original failed");
        let got = std::fs::read(&output).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let n = w * h;
        assert_eq!(got.len(), n * 3 * 4);
        let plane = |k: usize| {
            (0..n)
                .map(|i| f32::from_le_bytes(got[k * n * 4 + i * 4..][..4].try_into().unwrap()))
                .collect::<Vec<_>>()
        };
        Some((plane(0), plane(1), plane(2)))
    }

    fn matches_the_original(w: usize, h: usize, passes: u8, steps: u8) {
        let xtrans = fuji();
        let raw = mosaic(w, h, xtrans);
        matches_given(&raw, w, h, xtrans, passes, steps);
    }

    fn matches_given(raw: &[f32], w: usize, h: usize, xtrans: [[u8; 6]; 6], passes: u8, steps: u8) {
        let xyz = xyz_cam_srgb();
        let (r, g, b) = demosaic(raw, w, h, xtrans, xyz, passes, steps).unwrap();
        let Some((or, og, ob)) = oracle(raw, w, h, xtrans, xyz, passes, steps) else {
            return;
        };
        let worst = max_abs(&r, &or).max(max_abs(&g, &og)).max(max_abs(&b, &ob));
        if worst != 0.0 {
            let mut n = 0usize;
            let mut shown = 0;
            for (name, a, b) in [("r", &r, &or), ("g", &g, &og), ("b", &b, &ob)] {
                for (i, (p, q)) in a.iter().zip(b).enumerate() {
                    if p != q {
                        n += 1;
                        if shown < 8 {
                            eprintln!("{name} y {} x {} ours {p} original {q}", i / w, i % w);
                            shown += 1;
                        }
                    }
                }
            }
            panic!("{w}x{h} passes {passes} suppression {steps}: {n} samples, worst {worst}");
        }
    }

    #[test]
    fn the_scalar_path_matches_the_original() {
        matches_the_original(96, 80, PASS_MEDIUM, 0);
        matches_the_original(96, 80, PASS_BEST, 0);
        matches_the_original(96, 80, PASS_BEST, 3);
        matches_the_original(216, 180, PASS_BEST, 0);
        matches_the_original(216, 180, PASS_MEDIUM, 5);
        // Values outside the CIELab table. The source clips the index.
        let xtrans = fuji();
        let mut raw = mosaic(96, 80, xtrans);
        for y in 24..44 {
            for x in 24..44 {
                raw[y * 96 + x] = 400_000.0;
            }
        }
        for y in 50..66 {
            for x in 50..66 {
                raw[y * 96 + x] = -8_000.0;
            }
        }
        matches_given(&raw, 96, 80, xtrans, PASS_BEST, 0);
    }

    /// `mosaic` at a size, a pass count and a suppression step, and the
    /// signature of the picture the scalar original made of it.
    const FROZEN: [(usize, usize, u8, u8, u64); 6] = [
        (96, 80, PASS_MEDIUM, 0, 0x316f_3848_fab1_f427),
        (96, 80, PASS_BEST, 0, 0x667d_dac6_086d_9c65),
        (96, 80, PASS_BEST, 3, 0x11a9_c15e_f7c8_646a),
        (216, 180, PASS_BEST, 0, 0x6397_cdb5_fdfc_b06b),
        (216, 180, PASS_MEDIUM, 5, 0xe0a5_cb45_5dce_c2a6),
        (131, 245, PASS_BEST, 2, 0xc82d_0868_11b4_97cb),
    ];

    /// These run everywhere, with no original beside them. With
    /// `MARKESTEIJN_ORACLE` set the original is run as well.
    #[test]
    fn the_frozen_pictures_are_the_originals() {
        let xtrans = fuji();
        let mut changed = Vec::new();
        for (w, h, passes, steps, frozen) in FROZEN {
            let raw = mosaic(w, h, xtrans);
            matches_given(&raw, w, h, xtrans, passes, steps);
            let (r, g, b) = demosaic(&raw, w, h, xtrans, xyz_cam_srgb(), passes, steps).unwrap();
            let got = signature(&r, &g, &b);
            if got != frozen {
                changed.push(format!("({w}, {h}, {passes}, {steps}, {got:#018x})"));
            }
        }
        assert!(changed.is_empty(), "these pictures changed:\n{}", changed.join("\n"));
    }

    /// RawTherapee multiplies each photosite by the camera balance, with the
    /// largest multiplier left at 1, and puts white at 65535. Dividing that
    /// factor out returns the count. A missing balance scales every channel
    /// the same.
    #[test]
    fn the_scale_is_rawtherapees_and_comes_back_out() {
        let wb = [1.9768212f32, 1.0, 1.5066226];
        let span = 15360.0f64;
        let scale = channel_scale(wb, span);
        let full = 65535.0f32 / span as f32;
        assert!((scale[0] - full).abs() < 1e-4, "the largest multiplier stays one");
        assert!((scale[1] - full * wb[1] / wb[0]).abs() < 1e-4);
        assert!((scale[2] - full * wb[2] / wb[0]).abs() < 1e-4);
        let count = 4000.0f32;
        assert!((count * scale[1] / scale[1] - count).abs() < 1e-3);
        for broken in [[f32::NAN, 1.0, 1.0], [0.0, 1.0, 1.0], [-1.0, 1.0, 2.0]] {
            let plain = channel_scale(broken, span);
            assert_eq!(plain[0], plain[1]);
            assert_eq!(plain[1], plain[2]);
            assert!((plain[0] - full).abs() < 1e-4);
        }
    }
}
