//! RCD for a Bayer mosaic, translated from RawTherapee's scalar path.
//!
//! Copyright (C) 2017–2020 Luis Sanz Rodríguez and Ingo Weyrich. The
//! source is `rtengine/rcd_demosaic.cc` on RawTherapee's `dev` branch,
//! release 2.3 of the algorithm, the tiled form. The original program is
//! <https://github.com/LuisSR/RCD-Demosaicing>, GPL-3.0. This program is
//! free software under the GNU General Public License, version 3 or any
//! later version, the same terms as the rest of Mimizan Lab.
//!
//! The names in the tile are the names in that file. A tile is 194
//! photosites and steps 176, so the nine photosites it shares with the
//! next tile are the margin the directions need. The nine photosites at
//! the edge of the picture are filled by the same 3×3 average the source
//! runs afterwards. The low pass and the diagonal weight share one buffer
//! there; they share one here. The buffer is kept from tile to tile, in
//! the source's order, because a tile reads a margin it does not recompute.

#![allow(clippy::similar_names)]
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::cast_possible_wrap)]
#![allow(clippy::cast_sign_loss)]
#![allow(clippy::cast_precision_loss)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::too_many_arguments)]
#![allow(clippy::explicit_counter_loop)]

use mimizan_core::cfa::{BayerPhase, Color};
use mimizan_core::decode::{RawData, RawFrame, Rect, SensorKind};
use mimizan_lab_xtrans::convert::WHITE;

/// Red, green, and blue, on the scale the mosaic was handed in.
pub type Planes = (Vec<f32>, Vec<f32>, Vec<f32>);

/// Tile side. The step is this minus the nine-photosite margin on each side.
const TILE: usize = 194;
const MARGIN: usize = 9;
const STEP: usize = TILE - 2 * MARGIN;
const FULL: usize = TILE * TILE;
const HALF: usize = FULL / 2;
const W1: isize = TILE as isize;
const W2: isize = 2 * W1;
const W3: isize = 3 * W1;
const W4: isize = 4 * W1;

const EPS: f32 = 1e-5;
const EPSSQ: f32 = 1e-10;
/// The source divides the mosaic by this, and multiplies the channels back.
const SCALE: f32 = 65536.0;

/// A picture smaller than this cannot feed the four-photosite high pass
/// inside the nine-photosite border.
const MIN_SIDE: usize = 32;

/// The three channels RCD makes from a decoded Bayer frame, and how long
/// the demosaic took. The path of the file stays the RAW.
pub struct Opened {
    pub frame: RawFrame,
    /// Seconds in the demosaic itself.
    pub seconds: f64,
    /// Photosites that were at the sensor white.
    pub burnt: usize,
}

struct Work {
    cfa: Vec<f32>,
    rgb: [Vec<f32>; 3],
    vh_dir: Vec<f32>,
    /// Low pass first, then the diagonal weight. The source uses one buffer.
    pq: Vec<f32>,
    p_hpf: Vec<f32>,
    q_hpf: Vec<f32>,
    vertical: [Vec<f32>; 3],
    horizontal: Vec<f32>,
}

impl Work {
    fn new() -> Self {
        Self {
            cfa: vec![0.0; FULL],
            rgb: [vec![0.0; FULL], vec![0.0; FULL], vec![0.0; FULL]],
            vh_dir: vec![0.0; FULL],
            pq: vec![0.0; HALF],
            p_hpf: vec![0.0; HALF],
            q_hpf: vec![0.0; HALF],
            vertical: [vec![0.0; TILE - 8], vec![0.0; TILE - 8], vec![0.0; TILE - 8]],
            horizontal: vec![0.0; TILE - 6],
        }
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.cfa.fill(0.0);
        for plane in &mut self.rgb {
            plane.fill(0.0);
        }
        self.vh_dir.fill(0.0);
        self.pq.fill(0.0);
        self.p_hpf.fill(0.0);
        self.q_hpf.fill(0.0);
        for row in &mut self.vertical {
            row.fill(0.0);
        }
        self.horizontal.fill(0.0);
    }
}

fn lim01(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

/// `a * b + (1 - a) * c`, as the source writes it.
fn intp(a: f32, b: f32, c: f32) -> f32 {
    a * (b - c) + c
}

fn fc(pat: [[u8; 2]; 2], row: isize, col: isize) -> u8 {
    pat[(row & 1) as usize][(col & 1) as usize]
}

fn at(buf: &[f32], index: isize) -> f32 {
    buf[index as usize]
}

fn one_tile(
    work: &mut Work,
    raw: &[f32],
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    width: isize,
    height: isize,
    pat: [[u8; 2]; 2],
    tile_row: isize,
    tile_col: isize,
) {
    let row_start = tile_row * STEP as isize;
    let row_end = (row_start + TILE as isize).min(height);
    // A strip only as tall as the two margins has nothing inside it.
    if row_start + MARGIN as isize == row_end - MARGIN as isize {
        return;
    }
    let col_start = tile_col * STEP as isize;
    let col_end = (col_start + TILE as isize).min(width);
    if col_start + MARGIN as isize == col_end - MARGIN as isize {
        return;
    }
    let tile_rows = (row_end - row_start).min(TILE as isize);
    let tile_cols = (col_end - col_start).min(TILE as isize);

    for row in row_start..row_end {
        let c0 = fc(pat, row, col_start) as usize;
        let c1 = fc(pat, row, col_start + 1) as usize;
        let mut index = (row - row_start) * W1;
        for col in col_start..col_end {
            let value = lim01(at(raw, row * width + col) / SCALE);
            work.cfa[index as usize] = value;
            work.rgb[c0][index as usize] = value;
            work.rgb[c1][index as usize] = value;
            index += 1;
        }
    }

    // The first two rows of the vertical high pass. The third is written
    // as the discrimination walks down.
    for row in 3..tile_rows.saturating_sub(3).min(5) {
        let mut index = row * W1 + 4;
        for col in 4..tile_cols - 4 {
            let high = (at(&work.cfa, index - W3) - at(&work.cfa, index - W1) - at(&work.cfa, index + W1)
                + at(&work.cfa, index + W3))
                - 3.0 * (at(&work.cfa, index - W2) + at(&work.cfa, index + W2))
                + 6.0 * at(&work.cfa, index);
            work.vertical[(row - 3) as usize][(col - 4) as usize] = high * high;
            index += 1;
        }
    }

    let mut slot = [0usize, 1, 2];
    for row in 4..tile_rows - 4 {
        let mut index = row * W1 + 3;
        for col in 3..tile_cols - 3 {
            let high = (at(&work.cfa, index - 3) - at(&work.cfa, index - 1) - at(&work.cfa, index + 1)
                + at(&work.cfa, index + 3))
                - 3.0 * (at(&work.cfa, index - 2) + at(&work.cfa, index + 2))
                + 6.0 * at(&work.cfa, index);
            work.horizontal[(col - 3) as usize] = high * high;
            index += 1;
        }
        let mut index = (row + 1) * W1 + 4;
        for col in 4..tile_cols - 4 {
            let high = (at(&work.cfa, index - W3) - at(&work.cfa, index - W1) - at(&work.cfa, index + W1)
                + at(&work.cfa, index + W3))
                - 3.0 * (at(&work.cfa, index - W2) + at(&work.cfa, index + W2))
                + 6.0 * at(&work.cfa, index);
            work.vertical[slot[2]][(col - 4) as usize] = high * high;
            index += 1;
        }
        let mut index = row * W1 + 4;
        for col in 4..tile_cols - 4 {
            let v_stat = EPSSQ.max(
                work.vertical[slot[0]][(col - 4) as usize]
                    + work.vertical[slot[1]][(col - 4) as usize]
                    + work.vertical[slot[2]][(col - 4) as usize],
            );
            let h_stat = EPSSQ.max(
                work.horizontal[(col - 4) as usize]
                    + work.horizontal[(col - 3) as usize]
                    + work.horizontal[(col - 2) as usize],
            );
            work.vh_dir[index as usize] = v_stat / (v_stat + h_stat);
            index += 1;
        }
        slot.swap(0, 2);
        slot.swap(0, 1);
    }

    for row in 2..tile_rows - 2 {
        let mut col = 2 + isize::from(fc(pat, row, 0) & 1);
        let mut index = row * W1 + col;
        let mut half = index / 2;
        while col < tile_cols - 2 {
            work.pq[half as usize] = at(&work.cfa, index)
                + 0.5
                    * (at(&work.cfa, index - W1)
                        + at(&work.cfa, index + W1)
                        + at(&work.cfa, index - 1)
                        + at(&work.cfa, index + 1))
                + 0.25
                    * (at(&work.cfa, index - W1 - 1)
                        + at(&work.cfa, index - W1 + 1)
                        + at(&work.cfa, index + W1 - 1)
                        + at(&work.cfa, index + W1 + 1));
            col += 2;
            index += 2;
            half += 1;
        }
    }

    for row in 4..tile_rows - 4 {
        let mut col = 4 + isize::from(fc(pat, row, 0) & 1);
        let mut index = row * W1 + col;
        let mut half = index / 2;
        while col < tile_cols - 4 {
            let here = at(&work.cfa, index);
            // The pairs are the source's parentheses. A different sum can
            // tip the direction the other way on an edge.
            let north = EPS
                + ((at(&work.cfa, index - W1) - at(&work.cfa, index + W1)).abs()
                    + (here - at(&work.cfa, index - W2)).abs())
                + ((at(&work.cfa, index - W1) - at(&work.cfa, index - W3)).abs()
                    + (at(&work.cfa, index - W2) - at(&work.cfa, index - W4)).abs());
            let south = EPS
                + ((at(&work.cfa, index - W1) - at(&work.cfa, index + W1)).abs()
                    + (here - at(&work.cfa, index + W2)).abs())
                + ((at(&work.cfa, index + W1) - at(&work.cfa, index + W3)).abs()
                    + (at(&work.cfa, index + W2) - at(&work.cfa, index + W4)).abs());
            let west = EPS
                + ((at(&work.cfa, index - 1) - at(&work.cfa, index + 1)).abs()
                    + (here - at(&work.cfa, index - 2)).abs())
                + ((at(&work.cfa, index - 1) - at(&work.cfa, index - 3)).abs()
                    + (at(&work.cfa, index - 2) - at(&work.cfa, index - 4)).abs());
            let east = EPS
                + ((at(&work.cfa, index - 1) - at(&work.cfa, index + 1)).abs()
                    + (here - at(&work.cfa, index + 2)).abs())
                + ((at(&work.cfa, index + 1) - at(&work.cfa, index + 3)).abs()
                    + (at(&work.cfa, index + 2) - at(&work.cfa, index + 4)).abs());
            let low = at(&work.pq, half);
            let n_est = at(&work.cfa, index - W1) * (low + low) / (EPS + low + at(&work.pq, half - W1));
            let s_est = at(&work.cfa, index + W1) * (low + low) / (EPS + low + at(&work.pq, half + W1));
            let w_est = at(&work.cfa, index - 1) * (low + low) / (EPS + low + at(&work.pq, half - 1));
            let e_est = at(&work.cfa, index + 1) * (low + low) / (EPS + low + at(&work.pq, half + 1));
            let vertical = (south * n_est + north * s_est) / (north + south);
            let horizontal = (west * e_est + east * w_est) / (east + west);
            let central = at(&work.vh_dir, index);
            let neighbourhood = 0.25
                * ((at(&work.vh_dir, index - W1 - 1) + at(&work.vh_dir, index - W1 + 1))
                    + (at(&work.vh_dir, index + W1 - 1) + at(&work.vh_dir, index + W1 + 1)));
            let disc =
                if (0.5 - central).abs() < (0.5 - neighbourhood).abs() { neighbourhood } else { central };
            work.rgb[1][index as usize] = intp(disc, horizontal, vertical);
            col += 2;
            index += 2;
            half += 1;
        }
    }

    for row in 3..tile_rows - 3 {
        let mut col = 3;
        let mut index = row * W1 + col;
        let mut half = index / 2;
        while col < tile_cols - 3 {
            let p = (at(&work.cfa, index - W3 - 3)
                - at(&work.cfa, index - W1 - 1)
                - at(&work.cfa, index + W1 + 1)
                + at(&work.cfa, index + W3 + 3))
                - 3.0 * (at(&work.cfa, index - W2 - 2) + at(&work.cfa, index + W2 + 2))
                + 6.0 * at(&work.cfa, index);
            let q = (at(&work.cfa, index - W3 + 3)
                - at(&work.cfa, index - W1 + 1)
                - at(&work.cfa, index + W1 - 1)
                + at(&work.cfa, index + W3 - 3))
                - 3.0 * (at(&work.cfa, index - W2 + 2) + at(&work.cfa, index + W2 - 2))
                + 6.0 * at(&work.cfa, index);
            work.p_hpf[half as usize] = p * p;
            work.q_hpf[half as usize] = q * q;
            col += 2;
            index += 2;
            half += 1;
        }
    }

    for row in 4..tile_rows - 4 {
        let mut col = 4 + isize::from(fc(pat, row, 0) & 1);
        let index = row * W1 + col;
        let mut half = index / 2;
        let mut up = (index - W1 - 1) / 2;
        let mut down = (index + W1 - 1) / 2;
        while col < tile_cols - 4 {
            let p_stat = EPSSQ.max(at(&work.p_hpf, up) + at(&work.p_hpf, half) + at(&work.p_hpf, down + 1));
            let q_stat = EPSSQ.max(at(&work.q_hpf, up + 1) + at(&work.q_hpf, half) + at(&work.q_hpf, down));
            work.pq[half as usize] = p_stat / (p_stat + q_stat);
            col += 2;
            half += 1;
            up += 1;
            down += 1;
        }
    }

    for row in 4..tile_rows - 4 {
        let mut col = 4 + isize::from(fc(pat, row, 0) & 1);
        let mut index = row * W1 + col;
        while col < tile_cols - 4 {
            let colour = (2 - fc(pat, row, col)) as usize;
            let half = index / 2;
            let up = (index - W1 - 1) / 2;
            let down = (index + W1 - 1) / 2;
            let central = at(&work.pq, half);
            let neighbourhood = 0.25
                * (at(&work.pq, up) + at(&work.pq, up + 1) + at(&work.pq, down) + at(&work.pq, down + 1));
            let disc =
                if (0.5 - central).abs() < (0.5 - neighbourhood).abs() { neighbourhood } else { central };
            let value = {
                let plane = &work.rgb[colour];
                let green = &work.rgb[1];
                let nw_grad = EPS
                    + (at(plane, index - W1 - 1) - at(plane, index + W1 + 1)).abs()
                    + (at(plane, index - W1 - 1) - at(plane, index - W3 - 3)).abs()
                    + (at(green, index) - at(green, index - W2 - 2)).abs();
                let ne_grad = EPS
                    + (at(plane, index - W1 + 1) - at(plane, index + W1 - 1)).abs()
                    + (at(plane, index - W1 + 1) - at(plane, index - W3 + 3)).abs()
                    + (at(green, index) - at(green, index - W2 + 2)).abs();
                let sw_grad = EPS
                    + (at(plane, index - W1 + 1) - at(plane, index + W1 - 1)).abs()
                    + (at(plane, index + W1 - 1) - at(plane, index + W3 - 3)).abs()
                    + (at(green, index) - at(green, index + W2 - 2)).abs();
                let se_grad = EPS
                    + (at(plane, index - W1 - 1) - at(plane, index + W1 + 1)).abs()
                    + (at(plane, index + W1 + 1) - at(plane, index + W3 + 3)).abs()
                    + (at(green, index) - at(green, index + W2 + 2)).abs();
                let nw = at(plane, index - W1 - 1) - at(green, index - W1 - 1);
                let ne = at(plane, index - W1 + 1) - at(green, index - W1 + 1);
                let sw = at(plane, index + W1 - 1) - at(green, index + W1 - 1);
                let se = at(plane, index + W1 + 1) - at(green, index + W1 + 1);
                let p_est = (nw_grad * se + se_grad * nw) / (nw_grad + se_grad);
                let q_est = (ne_grad * sw + sw_grad * ne) / (ne_grad + sw_grad);
                at(green, index) + intp(disc, q_est, p_est)
            };
            work.rgb[colour][index as usize] = value;
            col += 2;
            index += 2;
        }
    }

    for row in 4..tile_rows - 4 {
        let mut col = 4 + isize::from(fc(pat, row, 1) & 1);
        let mut index = row * W1 + col;
        while col < tile_cols - 4 {
            let central = at(&work.vh_dir, index);
            let neighbourhood = 0.25
                * ((at(&work.vh_dir, index - W1 - 1) + at(&work.vh_dir, index - W1 + 1))
                    + (at(&work.vh_dir, index + W1 - 1) + at(&work.vh_dir, index + W1 + 1)));
            let disc =
                if (0.5 - central).abs() < (0.5 - neighbourhood).abs() { neighbourhood } else { central };
            let green_here = at(&work.rgb[1], index);
            let north = EPS + (green_here - at(&work.rgb[1], index - W2)).abs();
            let south = EPS + (green_here - at(&work.rgb[1], index + W2)).abs();
            let west = EPS + (green_here - at(&work.rgb[1], index - 2)).abs();
            let east = EPS + (green_here - at(&work.rgb[1], index + 2)).abs();
            let green_n = at(&work.rgb[1], index - W1);
            let green_s = at(&work.rgb[1], index + W1);
            let green_w = at(&work.rgb[1], index - 1);
            let green_e = at(&work.rgb[1], index + 1);
            for colour in [0usize, 2] {
                let value = {
                    let plane = &work.rgb[colour];
                    let sn = (at(plane, index - W1) - at(plane, index + W1)).abs();
                    let ew = (at(plane, index - 1) - at(plane, index + 1)).abs();
                    let n_grad = north + sn + (at(plane, index - W1) - at(plane, index - W3)).abs();
                    let s_grad = south + sn + (at(plane, index + W1) - at(plane, index + W3)).abs();
                    let w_grad = west + ew + (at(plane, index - 1) - at(plane, index - 3)).abs();
                    let e_grad = east + ew + (at(plane, index + 1) - at(plane, index + 3)).abs();
                    let n_est = at(plane, index - W1) - green_n;
                    let s_est = at(plane, index + W1) - green_s;
                    let w_est = at(plane, index - 1) - green_w;
                    let e_est = at(plane, index + 1) - green_e;
                    let vertical = (n_grad * s_est + s_grad * n_est) / (n_grad + s_grad);
                    let horizontal = (e_grad * w_est + w_grad * e_est) / (e_grad + w_grad);
                    green_here + intp(disc, horizontal, vertical)
                };
                work.rgb[colour][index as usize] = value;
            }
            col += 2;
            index += 2;
        }
    }

    // The picture's own border and the margin a tile keeps are both nine,
    // so every tile writes the same inset. The border fill covers the nine
    // photosites the first and last tiles leave.
    let first_row = row_start + MARGIN as isize;
    let last_row = row_end - MARGIN as isize;
    let first_col = col_start + MARGIN as isize;
    let last_col = col_end - MARGIN as isize;
    let stride = width as usize;
    for row in first_row..last_row {
        for col in first_col..last_col {
            let index = ((row - row_start) * W1 + (col - col_start)) as usize;
            let dest = (row * stride as isize + col) as usize;
            red[dest] = (work.rgb[0][index] * SCALE).max(0.0);
            green[dest] = (work.rgb[1][index] * SCALE).max(0.0);
            blue[dest] = (work.rgb[2][index] * SCALE).max(0.0);
        }
    }
}

fn border(
    raw: &[f32],
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    width: isize,
    height: isize,
    pat: [[u8; 2]; 2],
) {
    let bord = MARGIN as isize;
    let stride = width as usize;
    let paint = |red: &mut [f32], green: &mut [f32], blue: &mut [f32], row: isize, col: isize| {
        let mut sum = [0.0f32; 6];
        for dr in -1..2 {
            for dc in -1..2 {
                let rr = row + dr;
                let cc = col + dc;
                let inside_row = rr > -1 && rr < height;
                // The source checks the column against the side it is filling.
                let inside_col = if col < bord {
                    cc > -1
                } else if col >= width - bord {
                    cc < width
                } else {
                    true
                };
                if inside_row && inside_col && cc > -1 && cc < width {
                    let colour = fc(pat, rr, cc) as usize;
                    sum[colour] += at(raw, rr * width + cc);
                    sum[colour + 3] += 1.0;
                }
            }
        }
        let colour = fc(pat, row, col);
        let dest = (row * stride as isize + col) as usize;
        let here = at(raw, row * width + col);
        if colour == 1 {
            red[dest] = sum[0] / sum[3];
            green[dest] = here;
            blue[dest] = sum[2] / sum[5];
        } else {
            green[dest] = sum[1] / sum[4];
            if colour == 0 {
                red[dest] = here;
                blue[dest] = sum[2] / sum[5];
            } else {
                red[dest] = sum[0] / sum[3];
                blue[dest] = here;
            }
        }
    };
    for row in 0..height {
        for col in 0..bord {
            paint(red, green, blue, row, col);
        }
        for col in (width - bord)..width {
            paint(red, green, blue, row, col);
        }
    }
    for row in 0..bord {
        for col in bord..width - bord {
            paint(red, green, blue, row, col);
        }
    }
    for row in (height - bord)..height {
        for col in bord..width - bord {
            paint(red, green, blue, row, col);
        }
    }
}

fn tiles_of(side: isize) -> isize {
    let step = STEP as isize;
    side / step + isize::from(side % step != 0)
}

fn prepare(raw: &[f32], width: usize, height: usize, pat: [[u8; 2]; 2]) -> Result<(isize, isize), String> {
    if width < MIN_SIDE || height < MIN_SIDE {
        return Err("the frame is too small for RCD".into());
    }
    if raw.len() != width.saturating_mul(height) {
        return Err("the mosaic does not have one value per photosite".into());
    }
    if pat.iter().flatten().any(|c| *c > 2) {
        return Err("the mosaic pattern is not red, green and blue".into());
    }
    Ok((width as isize, height as isize))
}

/// The same tiles, each one cleared first. A picture can change, because a
/// tile reads sites the previous tile left behind.
#[cfg(test)]
fn demosaic_cleared(raw: &[f32], width: usize, height: usize, pat: [[u8; 2]; 2]) -> Result<Planes, String> {
    let (width_i, height_i) = prepare(raw, width, height, pat)?;
    let mut red = vec![0.0; width * height];
    let mut green = vec![0.0; width * height];
    let mut blue = vec![0.0; width * height];
    let tiles_down = tiles_of(height_i);
    let tiles_across = tiles_of(width_i);
    let mut work = Work::new();
    for tile_row in 0..tiles_down {
        for tile_col in 0..tiles_across {
            work.clear();
            one_tile(
                &mut work, raw, &mut red, &mut green, &mut blue, width_i, height_i, pat, tile_row, tile_col,
            );
        }
    }
    border(raw, &mut red, &mut green, &mut blue, width_i, height_i, pat);
    Ok((red, green, blue))
}

/// Demosaic `raw`, one sample a photosite, on the scale the source divides
/// by 65536. `pat` is the colour of the 2×2 at (0, 0), (0, 1), (1, 0),
/// (1, 1): 0 red, 1 green, 2 blue. The three planes come back on that same
/// scale. Tiles share one buffer, in the source's order.
pub fn demosaic(raw: &[f32], width: usize, height: usize, pat: [[u8; 2]; 2]) -> Result<Planes, String> {
    let (width_i, height_i) = prepare(raw, width, height, pat)?;
    let mut red = vec![0.0; width * height];
    let mut green = vec![0.0; width * height];
    let mut blue = vec![0.0; width * height];
    let tiles_down = tiles_of(height_i);
    let tiles_across = tiles_of(width_i);
    // One buffer, kept from tile to tile, in row-then-column order. The
    // source does the same. A tile reads a few sites it does not recompute,
    // and those still hold the previous tile.
    let mut work = Work::new();
    for tile_row in 0..tiles_down {
        for tile_col in 0..tiles_across {
            one_tile(
                &mut work, raw, &mut red, &mut green, &mut blue, width_i, height_i, pat, tile_row, tile_col,
            );
        }
    }
    border(raw, &mut red, &mut green, &mut blue, width_i, height_i, pat);
    Ok((red, green, blue))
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
        return Err("the frame is too small for RCD".into());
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
    // RawTherapee's raw plane is this scale. RCD then divides by 65536.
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
    use super::{demosaic, demosaic_cleared, rgb_frame, MIN_SIDE};
    use std::time::Instant;

    const RGGB: [[u8; 2]; 2] = [[0, 1], [1, 2]];
    /// `pattern(128, 96)`, as the scalar original writes it.
    const PATTERN_SIGNATURE: u64 = 0x1fa5_d28d_9634_2c42;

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

    /// The scalar original, when `RCD_ORACLE` names the program built from
    /// it. Unset, the frozen signatures stand for it. A name with no file
    /// behind it is a mistake, not a reason to skip.
    fn oracle(raw: &[f32], w: usize, h: usize, pat: [[u8; 2]; 2]) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let path = std::env::var("RCD_ORACLE").ok()?;
        assert!(std::path::Path::new(&path).is_file(), "RCD_ORACLE names no file: {path}");
        let n = raw.len();
        // Tests run side by side, and two of them hand over the same mosaic.
        static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rcd-oracle-{}-{call}", std::process::id()));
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
    fn clearing_a_tile_is_not_the_source_picture() {
        let Some((raw, w, h)) = kodak_mosaic("kodim08.png") else {
            return;
        };
        let (r, g, b) = demosaic(&raw, w, h, RGGB).unwrap();
        let (cr, cg, cb) = demosaic_cleared(&raw, w, h, RGGB).unwrap();
        let worst = max_abs(&r, &cr).max(max_abs(&g, &cg)).max(max_abs(&b, &cb));
        assert!(worst > 1.0, "clearing the buffer still matched the source picture");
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
        let raw = pattern(400, 300);
        let (r, g, b) = demosaic(&raw, 400, 300, RGGB).unwrap();
        let (or, og, ob) = oracle(&raw, 400, 300, RGGB).unwrap();
        let worst = max_abs(&r, &or).max(max_abs(&g, &og)).max(max_abs(&b, &ob));
        assert_eq!(worst, 0.0, "a later tile differs");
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
        (96, 96, RGGB, 0x814f_fbc5_3d70_330d),
        (96, 96, BGGR, 0xba2e_6cec_8244_195d),
        (96, 96, GRBG, 0xc52c_160f_5ebc_7cca),
        (96, 96, GBRG, 0x38dd_69e5_cb65_c632),
        (400, 300, RGGB, 0x6820_233f_3f4c_ba77),
        (135, 101, BGGR, 0x7ecc_c816_21cc_a4b1),
        (257, 143, GRBG, 0xc12c_8ae9_0aed_4958),
        (64, 201, GBRG, 0xd166_5409_6796_b4bd),
    ];

    /// These run everywhere, with no original beside them. With
    /// `RCD_ORACLE` set the original is run as well.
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
            "rcd {} kodak pictures in {} ms, {differing} of {samples} samples differ, worst {worst_all}; {wide}×{high} in {wide_ms} ms",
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
        let again = rgb_frame(&frame).unwrap();
        assert_eq!(opened.frame.data.get(0), again.frame.data.get(0));
    }

    #[test]
    fn a_frame_that_is_not_a_mosaic_is_refused() {
        let mut frame = bayer_frame(80, 64, vec![1; 80 * 64], None);
        frame.kind = SensorKind::Rgb;
        frame.data = mimizan_core::decode::RawData::Integer(vec![1; 80 * 64 * 3]);
        assert!(rgb_frame(&frame).is_err());
        frame.kind = SensorKind::Bayer(mimizan_core::cfa::BayerPhase::RGGB);
        frame.width = 24;
        frame.height = 24;
        frame.crop.w = 24;
        frame.crop.h = 24;
        frame.data = mimizan_core::decode::RawData::Integer(vec![1; 24 * 24]);
        match rgb_frame(&frame) {
            Err(reason) => assert!(reason.contains("too small"), "{reason}"),
            Ok(_) => panic!("a small frame was demosaiced"),
        }
    }

    /// A real Bayer file, when `RCD_NEF` names one. Two crops and the whole
    /// frame, against the scalar original.
    #[test]
    fn a_camera_file_matches_the_original() {
        let Ok(path) = std::env::var("RCD_NEF") else {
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
            let (or, og, ob) = oracle(raw, w, h, pat).expect("the scalar original is built");
            let worst = max_abs(&r, &or).max(max_abs(&g, &og)).max(max_abs(&b, &ob));
            assert_eq!(worst, 0.0, "{what} differs from the scalar original");
        };
        check(&crop(3024, 2016, 256, 256), 256, 256, "the dark crop");
        check(&crop(2176, 1248, 192, 192), 192, 192, "the mid crop");
        let whole = crop(0, 0, frame.width, frame.height);
        check(&whole, frame.width, frame.height, "the whole frame");
    }

    use mimizan_core::decode::SensorKind;
}
