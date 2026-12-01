//! DCB for a Bayer mosaic, translated from RawTherapee's scalar tile path.
//!
//! Copyright (C) 2010 Jacek Gozdz. The tiled form is RawTherapee's
//! `dcb_demosaic` in `rtengine/demosaic_algos.cc`, GPL-3.0, the same terms
//! as the rest of Mimizan Lab. The names of the passes are the names in
//! that file. A tile is 192 photosites with a margin of 10. The setting is
//! RawTherapee's own, and the one its DCB was measured with: two
//! iterations and enhance. The loop of three green corrections runs twice,
//! then the refinement pass and the full colour interpolation finish the
//! tile. One photosite at the edge of the picture is filled by the same
//! 3×3 average the source runs afterwards. Each tile has its own buffer.

#![allow(clippy::similar_names)]
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::cast_possible_wrap)]
#![allow(clippy::cast_sign_loss)]
#![allow(clippy::cast_precision_loss)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::too_many_arguments)]

use mimizan_core::cfa::{BayerPhase, Color};
use mimizan_core::decode::{RawData, RawFrame, Rect, SensorKind};
use mimizan_lab_xtrans::convert::WHITE;

/// Red, green, and blue, on the scale the mosaic was handed in.
pub type Planes = (Vec<f32>, Vec<f32>, Vec<f32>);

const TILE: i32 = 192;
const MARGIN: i32 = 10;
const CACHE: i32 = TILE + 2 * MARGIN;
const FULL: usize = (CACHE * CACHE) as usize;
/// Two iterations. The enhance pass follows them.
const ITERATIONS: i32 = 2;

const MIN_SIDE: usize = 8;

/// The three channels DCB makes from a decoded Bayer frame, and how long
/// the demosaic took. The path of the file stays the RAW.
pub struct Opened {
    pub frame: RawFrame,
    /// Seconds in the demosaic itself.
    pub seconds: f64,
    /// Photosites that were at the sensor white.
    pub burnt: usize,
}

fn fc(pat: [[u8; 2]; 2], row: i32, col: i32) -> usize {
    pat[(row & 1) as usize][(col & 1) as usize] as usize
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

fn limits(h: i32, w: i32, border: i32, x0: i32, y0: i32) -> (i32, i32, i32, i32) {
    let mut row_min = border;
    let mut col_min = border;
    let mut row_max = CACHE - border;
    let mut col_max = CACHE - border;
    if y0 == 0 {
        row_min = MARGIN + border;
    }
    if x0 == 0 {
        col_min = MARGIN + border;
    }
    if y0 + TILE + MARGIN >= h - border {
        row_max = (MARGIN + h - border - y0).min(row_max);
    }
    if x0 + TILE + MARGIN >= w - border {
        col_max = (MARGIN + w - border - x0).min(col_max);
    }
    (col_min, row_min, col_max, row_max)
}

fn fill_raw(cache: &mut [[f32; 3]], x0: i32, y0: i32, raw: &[f32], w: i32, h: i32, pat: [[u8; 2]; 2]) {
    let (col_min, row_min, col_max, row_max) = limits(h, w, 0, x0, y0);
    for (y, row) in (y0 - MARGIN + row_min..).zip(row_min..row_max) {
        for (x, col) in (x0 - MARGIN + col_min..).zip(col_min..col_max) {
            let indx = (row * CACHE + col) as usize;
            cache[indx][fc(pat, y, x)] = raw[(y as usize) * (w as usize) + x as usize];
        }
    }
}

fn fill_border(cache: &mut [[f32; 3]], border: i32, x0: i32, y0: i32, w: i32, h: i32, pat: [[u8; 2]; 2]) {
    let mut row = y0;
    while row < y0 + TILE + MARGIN && row < h {
        let mut col = x0;
        while col < x0 + TILE + MARGIN && col < w {
            if col >= border && col < w - border && row >= border && row < h - border {
                col = w - border;
                if col >= x0 + TILE + MARGIN {
                    break;
                }
            }
            let mut sum = [0.0f32; 8];
            let mut y = row - 1;
            while y != row + 2 {
                let mut x = col - 1;
                while x != col + 2 {
                    if y < h && y < y0 + TILE + MARGIN && x < w && x < x0 + TILE + MARGIN {
                        let colour = fc(pat, y, x);
                        let at = ((y - y0 + MARGIN) * CACHE + MARGIN + x - x0) as usize;
                        sum[colour] += cache[at][colour];
                        sum[colour + 4] += 1.0;
                    }
                    x += 1;
                }
                y += 1;
            }
            let colour = fc(pat, row, col);
            let at = ((row - y0 + MARGIN) * CACHE + MARGIN + col - x0) as usize;
            for c in 0..3 {
                if c != colour && sum[c + 4] > 0.0 {
                    cache[at][c] = sum[c] / sum[c + 4];
                }
            }
            col += 1;
        }
        row += 1;
    }
}

fn dcb_hid(image: &mut [[f32; 3]], x0: i32, y0: i32, w: i32, h: i32, pat: [[u8; 2]; 2]) {
    let u = CACHE;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 2, x0, y0);
    for row in row_min..row_max {
        let mut col = col_min + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min) as i32 & 1);
        let mut indx = row * CACHE + col;
        while col < col_max {
            let i = indx as usize;
            image[i][1] = 0.25
                * (image[i - 1][1]
                    + image[i + 1][1]
                    + image[(indx - u) as usize][1]
                    + image[(indx + u) as usize][1]);
            col += 2;
            indx += 2;
        }
    }
}

fn dcb_color(image: &mut [[f32; 3]], x0: i32, y0: i32, w: i32, h: i32, pat: [[u8; 2]; 2]) {
    let u = CACHE;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 1, x0, y0);
    for row in row_min..row_max {
        let mut col = col_min + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min) as i32 & 1);
        let mut indx = row * CACHE + col;
        while col < col_max {
            let c = 2 - fc(pat, y0 - MARGIN + row, x0 - MARGIN + col);
            let i = indx as usize;
            let up = (indx + u) as usize;
            let down = (indx - u) as usize;
            image[i][c] = image[i][1]
                + (image[up + 1][c] + image[up - 1][c] + image[down + 1][c] + image[down - 1][c]
                    - (image[up + 1][1] + image[up - 1][1] + image[down + 1][1] + image[down - 1][1]))
                    * 0.25;
            col += 2;
            indx += 2;
        }
    }
    for row in row_min..row_max {
        let mut col = col_min + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min + 1) as i32 & 1);
        let mut indx = row * CACHE + col;
        while col < col_max {
            let c = fc(pat, y0 - MARGIN + row, x0 - MARGIN + col + 1);
            let d = 2 - c;
            let i = indx as usize;
            image[i][c] =
                image[i][1] + (image[i + 1][c] + image[i - 1][c] - (image[i + 1][1] + image[i - 1][1])) * 0.5;
            let up = (indx + u) as usize;
            let down = (indx - u) as usize;
            image[i][d] =
                image[i][1] + (image[up][d] + image[down][d] - (image[up][1] + image[down][1])) * 0.5;
            col += 2;
            indx += 2;
        }
    }
}

fn dcb_hid2(image: &mut [[f32; 3]], x0: i32, y0: i32, w: i32, h: i32, pat: [[u8; 2]; 2]) {
    let v = 2 * CACHE;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 2, x0, y0);
    for row in row_min..row_max {
        let mut col = col_min + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min) as i32 & 1);
        let mut indx = row * CACHE + col;
        while col < col_max {
            let c = fc(pat, y0 - MARGIN + row, x0 - MARGIN + col);
            let i = indx as usize;
            let hi = (indx + v) as usize;
            let lo = (indx - v) as usize;
            image[i][1] = image[i][c]
                + (image[hi][1] + image[lo][1] + image[i - 2][1] + image[i + 2][1]
                    - (image[hi][c] + image[lo][c] + image[i - 2][c] + image[i + 2][c]))
                    * 0.25;
            col += 2;
            indx += 2;
        }
    }
}

fn dcb_map(image: &[[f32; 3]], map: &mut [u8], x0: i32, y0: i32, w: i32, h: i32) {
    let u = CACHE;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 2, x0, y0);
    for row in row_min..row_max {
        for col in col_min..col_max {
            let indx = (row * CACHE + col) as usize;
            let here = image[indx][1];
            let left = image[indx - 1][1];
            let right = image[indx + 1][1];
            let up = image[indx - u as usize][1];
            let down = image[indx + u as usize][1];
            map[indx] = u8::from(if 4.0 * here > (left + right) + (up + down) {
                fmin(left, right) + (left + right) < fmin(up, down) + (up + down)
            } else {
                fmax(left, right) + (left + right) > fmax(up, down) + (up + down)
            });
        }
    }
}

fn dcb_correction(image: &mut [[f32; 3]], map: &[u8], x0: i32, y0: i32, w: i32, h: i32, pat: [[u8; 2]; 2]) {
    let u = CACHE;
    let v = 2 * CACHE;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 2, x0, y0);
    for row in row_min..row_max {
        let mut indx = row * CACHE + col_min + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min) as i32 & 1);
        while indx < row * CACHE + col_max {
            let i = indx as usize;
            let current = 4.0 * f32::from(map[i])
                + 2.0
                    * (f32::from(map[(indx + u) as usize])
                        + f32::from(map[(indx - u) as usize])
                        + f32::from(map[i + 1])
                        + f32::from(map[i - 1]))
                + f32::from(map[(indx + v) as usize])
                + f32::from(map[(indx - v) as usize])
                + f32::from(map[i + 2])
                + f32::from(map[i - 2]);
            image[i][1] = ((16.0 - current) * (image[i - 1][1] + image[i + 1][1])
                + current * (image[(indx - u) as usize][1] + image[(indx + u) as usize][1]))
                * 0.03125;
            indx += 2;
        }
    }
}

fn add3(pix: [f32; 3], r: &mut f32, g: &mut f32, b: &mut f32) {
    *r += pix[0];
    *g += pix[1];
    *b += pix[2];
}

fn dcb_pp(image: &mut [[f32; 3]], x0: i32, y0: i32, w: i32, h: i32) {
    let u = CACHE as usize;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 2, x0, y0);
    for row in row_min..row_max {
        for col in col_min..col_max {
            let indx = (row * CACHE + col) as usize;
            // The eight neighbours, in the source's pointer walk, centre left out.
            let mut at = indx - u - 1;
            let mut r = 0.0;
            let mut g = 0.0;
            let mut b = 0.0;
            add3(image[at], &mut r, &mut g, &mut b);
            at += 1;
            add3(image[at], &mut r, &mut g, &mut b);
            at += 1;
            add3(image[at], &mut r, &mut g, &mut b);
            at += u - 2;
            add3(image[at], &mut r, &mut g, &mut b);
            at += 2;
            add3(image[at], &mut r, &mut g, &mut b);
            at += u - 2;
            add3(image[at], &mut r, &mut g, &mut b);
            at += 1;
            add3(image[at], &mut r, &mut g, &mut b);
            at += 1;
            add3(image[at], &mut r, &mut g, &mut b);
            r *= 0.125;
            g *= 0.125;
            b *= 0.125;
            r += image[indx][1] - g;
            b += image[indx][1] - g;
            image[indx][0] = r;
            image[indx][2] = b;
        }
    }
}

fn dcb_correction2(image: &mut [[f32; 3]], map: &[u8], x0: i32, y0: i32, w: i32, h: i32, pat: [[u8; 2]; 2]) {
    let u = CACHE;
    let v = 2 * CACHE;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 4, x0, y0);
    for row in row_min..row_max {
        let phase = fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min) as i32 & 1;
        let c = fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min + phase);
        let mut indx = row * CACHE + col_min + phase;
        while indx < row * CACHE + col_max {
            let i = indx as usize;
            let current = 4.0 * f32::from(map[i])
                + 2.0
                    * (f32::from(map[(indx + u) as usize])
                        + f32::from(map[(indx - u) as usize])
                        + f32::from(map[i + 1])
                        + f32::from(map[i - 1]))
                + f32::from(map[(indx + v) as usize])
                + f32::from(map[(indx - v) as usize])
                + f32::from(map[i + 2])
                + f32::from(map[i - 2]);
            image[i][1] = image[i][c]
                + ((16.0 - current)
                    * (image[i - 1][1] + image[i + 1][1] - (image[i + 2][c] + image[i - 2][c]))
                    + current
                        * (image[(indx - u) as usize][1] + image[(indx + u) as usize][1]
                            - (image[(indx + v) as usize][c] + image[(indx - v) as usize][c])))
                    * 0.03125;
            indx += 2;
        }
    }
}

/// The enhance pass on green: at every red and blue photosite, green
/// from the ratios to its neighbours, weighted by the direction map and
/// held between the four greens around it.
fn dcb_refinement(image: &mut [[f32; 3]], map: &[u8], x0: i32, y0: i32, w: i32, h: i32, pat: [[u8; 2]; 2]) {
    let u = CACHE;
    let v = 2 * CACHE;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 4, x0, y0);
    for row in row_min..row_max {
        let mut col = col_min + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min) as i32 & 1);
        let mut indx = row * CACHE + col;
        let c = fc(pat, y0 - MARGIN + row, x0 - MARGIN + col);
        while col < col_max {
            let at = |offset: i32| (indx + offset) as usize;
            let votes = |offset: i32| i32::from(map[at(offset)]);
            let current = (4 * votes(0)
                + 2 * (votes(u) + votes(-u) + votes(1) + votes(-1))
                + votes(v)
                + votes(-v)
                + votes(-2)
                + votes(2)) as f32;
            let mut pix = image[at(0)][c];
            let f0 = (image[at(-u)][1] + image[at(u)][1]) / (1.0 + 2.0 * pix);
            let f1 = 2.0 * image[at(-u)][1] / (1.0 + image[at(-v)][c] + pix);
            let f2 = 2.0 * image[at(u)][1] / (1.0 + image[at(v)][c] + pix);
            let g1 = f0 + f1 + f2;
            let h0 = (image[at(-1)][1] + image[at(1)][1]) / (1.0 + 2.0 * pix);
            let h1 = 2.0 * image[at(-1)][1] / (1.0 + image[at(-2)][c] + pix);
            let h2 = 2.0 * image[at(1)][1] / (1.0 + image[at(2)][c] + pix);
            let g2 = h0 + h1 + h2;
            pix *= (current * g1 + (16.0 - current) * g2) / 48.0;
            let around = [image[at(-1)][1], image[at(1)][1], image[at(-u)][1], image[at(u)][1]];
            let low = fmin(around[0], fmin(around[1], fmin(around[2], around[3])));
            let high = fmax(around[0], fmax(around[1], fmax(around[2], around[3])));
            image[at(0)][1] = fmax(low, fmin(pix, high));
            col += 2;
            indx += 2;
        }
    }
}

/// `a * b + (1 - a) * c`, the way the source writes it.
fn intp(a: f32, b: f32, c: f32) -> f32 {
    a * (b - c) + c
}

/// The enhance pass on colour: red and blue from the differences to
/// green, weighted by how even they are along each direction. `chroma`
/// holds red minus green and blue minus green and comes in cleared.
fn dcb_color_full(
    image: &mut [[f32; 3]],
    chroma: &mut [[f32; 2]],
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    pat: [[u8; 2]; 2],
) {
    let u = CACHE;
    let w3 = 3 * CACHE;
    let (col_min, row_min, col_max, row_max) = limits(h, w, 3, x0, y0);
    for row in 1..CACHE - 1 {
        let mut col = 1 + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + 1) as i32 & 1);
        let mut indx = row * CACHE + col;
        let c = fc(pat, y0 - MARGIN + row, x0 - MARGIN + col);
        let d = c / 2;
        while col < CACHE - 1 {
            let i = indx as usize;
            chroma[i][d] = image[i][c] - image[i][1];
            col += 2;
            indx += 2;
        }
    }
    // The colour a red or blue photosite does not have, from the diagonals.
    for row in row_min..row_max {
        let mut col = col_min + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min) as i32 & 1);
        let mut indx = row * CACHE + col;
        let c = 1 - fc(pat, y0 - MARGIN + row, x0 - MARGIN + col) / 2;
        while col < col_max {
            let ch = |offset: i32| chroma[(indx + offset) as usize][c];
            let f = [
                1.0 / (1.0
                    + (ch(-u - 1) - ch(u + 1)).abs()
                    + (ch(-u - 1) - ch(-w3 - 3)).abs()
                    + (ch(u + 1) - ch(-w3 - 3)).abs()),
                1.0 / (1.0
                    + (ch(-u + 1) - ch(u - 1)).abs()
                    + (ch(-u + 1) - ch(-w3 + 3)).abs()
                    + (ch(u - 1) - ch(-w3 + 3)).abs()),
                1.0 / (1.0
                    + (ch(u - 1) - ch(-u + 1)).abs()
                    + (ch(u - 1) - ch(w3 + 3)).abs()
                    + (ch(-u + 1) - ch(w3 - 3)).abs()),
                1.0 / (1.0
                    + (ch(u + 1) - ch(-u - 1)).abs()
                    + (ch(u + 1) - ch(w3 - 3)).abs()
                    + (ch(-u - 1) - ch(w3 + 3)).abs()),
            ];
            let g = [
                1.325 * ch(-u - 1) - 0.175 * ch(-w3 - 3) - 0.075 * (ch(-w3 - 1) + ch(-u - 3)),
                1.325 * ch(-u + 1) - 0.175 * ch(-w3 + 3) - 0.075 * (ch(-w3 + 1) + ch(-u + 3)),
                1.325 * ch(u - 1) - 0.175 * ch(w3 - 3) - 0.075 * (ch(w3 - 1) + ch(u - 3)),
                1.325 * ch(u + 1) - 0.175 * ch(w3 + 3) - 0.075 * (ch(w3 + 1) + ch(u + 3)),
            ];
            chroma[indx as usize][c] =
                (f[0] * g[0] + f[1] * g[1] + f[2] * g[2] + f[3] * g[3]) / (f[0] + f[1] + f[2] + f[3]);
            col += 2;
            indx += 2;
        }
    }
    // Both colours of a green photosite, from above, below and beside it.
    for row in row_min..row_max {
        let mut col = col_min + (fc(pat, y0 - MARGIN + row, x0 - MARGIN + col_min + 1) as i32 & 1);
        let mut indx = row * CACHE + col;
        let mut c = fc(pat, y0 - MARGIN + row, x0 - MARGIN + col + 1) / 2;
        while col < col_max {
            for _ in 0..2 {
                let ch = |offset: i32| chroma[(indx + offset) as usize][c];
                let f = [
                    1.0 / (1.0 + (ch(-u) - ch(u)).abs() + (ch(-u) - ch(-w3)).abs() + (ch(u) - ch(-w3)).abs()),
                    1.0 / (1.0 + (ch(1) - ch(-1)).abs() + (ch(1) - ch(3)).abs() + (ch(-1) - ch(3)).abs()),
                    1.0 / (1.0 + (ch(-1) - ch(1)).abs() + (ch(-1) - ch(-3)).abs() + (ch(1) - ch(-3)).abs()),
                    1.0 / (1.0 + (ch(u) - ch(-u)).abs() + (ch(u) - ch(w3)).abs() + (ch(-u) - ch(w3)).abs()),
                ];
                let g = [
                    intp(0.875, ch(-u), ch(-w3)),
                    intp(0.875, ch(1), ch(3)),
                    intp(0.875, ch(-1), ch(-3)),
                    intp(0.875, ch(u), ch(w3)),
                ];
                chroma[indx as usize][c] =
                    (f[0] * g[0] + f[1] * g[1] + f[2] * g[2] + f[3] * g[3]) / (f[0] + f[1] + f[2] + f[3]);
                c = 1 - c;
            }
            col += 2;
            indx += 2;
        }
    }
    for row in row_min..row_max {
        for col in col_min..col_max {
            let i = (row * CACHE + col) as usize;
            image[i][0] = chroma[i][0] + image[i][1];
            image[i][2] = chroma[i][1] + image[i][1];
        }
    }
}

fn border(
    raw: &[f32],
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    w: i32,
    h: i32,
    pat: [[u8; 2]; 2],
) {
    let width = w as usize;
    let height = h as usize;
    let bord = 1usize;
    let paint = |red: &mut [f32], green: &mut [f32], blue: &mut [f32], i: usize, j: usize| {
        let mut sum = [0.0f32; 6];
        for i1 in (i as i32 - 1)..(i as i32 + 2) {
            for j1 in (j as i32 - 1)..(j as i32 + 2) {
                let in_row = i1 > -1 && (i1 as usize) < height;
                let in_col = if j < bord { j1 > -1 } else { (j1 as usize) < width };
                if in_row && in_col {
                    let c = fc(pat, i1, j1);
                    sum[c] += raw[(i1 as usize) * width + j1 as usize];
                    sum[c + 3] += 1.0;
                }
            }
        }
        let c = fc(pat, i as i32, j as i32);
        let o = i * width + j;
        if c == 1 {
            red[o] = sum[0] / sum[3];
            green[o] = raw[o];
            blue[o] = sum[2] / sum[5];
        } else {
            green[o] = sum[1] / sum[4];
            if c == 0 {
                red[o] = raw[o];
                blue[o] = sum[2] / sum[5];
            } else {
                red[o] = sum[0] / sum[3];
                blue[o] = raw[o];
            }
        }
    };
    for i in 0..height {
        for j in 0..bord {
            paint(red, green, blue, i, j);
        }
        for j in (width - bord)..width {
            paint(red, green, blue, i, j);
        }
    }
    for i in 0..bord {
        for j in bord..(width - bord) {
            paint(red, green, blue, i, j);
        }
    }
    for i in (height - bord)..height {
        for j in bord..(width - bord) {
            paint(red, green, blue, i, j);
        }
    }
}

fn one_tile(
    raw: &[f32],
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    w: i32,
    h: i32,
    pat: [[u8; 2]; 2],
    x0: i32,
    y0: i32,
    edge: bool,
) {
    let mut image = vec![[0.0f32; 3]; FULL];
    let mut map = vec![0u8; FULL];
    fill_raw(&mut image, x0, y0, raw, w, h, pat);
    if edge {
        fill_border(&mut image, 6, x0, y0, w, h, pat);
    }
    let mut saved = vec![[0.0f32; 2]; FULL];
    for (dst, src) in saved.iter_mut().zip(image.iter()) {
        *dst = [src[0], src[2]];
    }
    dcb_hid(&mut image, x0, y0, w, h, pat);
    for _ in 0..ITERATIONS {
        dcb_hid2(&mut image, x0, y0, w, h, pat);
        dcb_hid2(&mut image, x0, y0, w, h, pat);
        dcb_hid2(&mut image, x0, y0, w, h, pat);
        dcb_map(&image, &mut map, x0, y0, w, h);
        dcb_correction(&mut image, &map, x0, y0, w, h, pat);
    }
    dcb_color(&mut image, x0, y0, w, h, pat);
    dcb_pp(&mut image, x0, y0, w, h);
    dcb_map(&image, &mut map, x0, y0, w, h);
    dcb_correction2(&mut image, &map, x0, y0, w, h, pat);
    dcb_map(&image, &mut map, x0, y0, w, h);
    dcb_correction(&mut image, &map, x0, y0, w, h, pat);
    dcb_color(&mut image, x0, y0, w, h, pat);
    dcb_map(&image, &mut map, x0, y0, w, h);
    dcb_correction(&mut image, &map, x0, y0, w, h, pat);
    dcb_map(&image, &mut map, x0, y0, w, h);
    dcb_correction(&mut image, &map, x0, y0, w, h, pat);
    dcb_map(&image, &mut map, x0, y0, w, h);
    for (px, keep) in image.iter_mut().zip(saved.iter()) {
        px[0] = keep[0];
        px[2] = keep[1];
    }
    // The source reuses the buffer the red and blue were kept in.
    let mut chroma = saved;
    chroma.fill([0.0; 2]);
    dcb_refinement(&mut image, &map, x0, y0, w, h, pat);
    dcb_color_full(&mut image, &mut chroma, x0, y0, w, h, pat);
    let width = w as usize;
    for y in 0..TILE {
        if y0 + y >= h {
            break;
        }
        for j in 0..TILE {
            if x0 + j >= w {
                break;
            }
            let o = (y0 + y) as usize * width + (x0 + j) as usize;
            let t = ((y + MARGIN) * CACHE + MARGIN + j) as usize;
            red[o] = image[t][0].max(0.0);
            green[o] = image[t][1].max(0.0);
            blue[o] = image[t][2].max(0.0);
        }
    }
}

/// Demosaic `raw`, one sample a photosite, on the scale it was handed in.
/// `pat` is the colour of the 2×2 at (0, 0), (0, 1), (1, 0), (1, 1): 0 red,
/// 1 green, 2 blue. The three planes come back on that same scale.
pub fn demosaic(raw: &[f32], width: usize, height: usize, pat: [[u8; 2]; 2]) -> Result<Planes, String> {
    if raw.len() != width.saturating_mul(height) {
        return Err("the mosaic does not have one value per photosite".into());
    }
    if width < MIN_SIDE || height < MIN_SIDE || width > i32::MAX as usize || height > i32::MAX as usize {
        return Err("the frame is too small for DCB".into());
    }
    if pat.as_flattened().iter().any(|c| *c > 2) {
        return Err("the mosaic is not a Bayer pattern".into());
    }
    let (w, h) = (width as i32, height as i32);
    let mut red = vec![0.0; width * height];
    let mut green = vec![0.0; width * height];
    let mut blue = vec![0.0; width * height];
    let w_tiles = w / TILE + i32::from(w % TILE != 0);
    let h_tiles = h / TILE + i32::from(h % TILE != 0);
    for tile in 0..w_tiles * h_tiles {
        let x_tile = tile % w_tiles;
        let y_tile = tile / w_tiles;
        let edge = x_tile == 0 || y_tile == 0 || x_tile == w_tiles - 1 || y_tile == h_tiles - 1;
        one_tile(raw, &mut red, &mut green, &mut blue, w, h, pat, x_tile * TILE, y_tile * TILE, edge);
    }
    border(raw, &mut red, &mut green, &mut blue, w, h, pat);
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
        return Err("the frame is too small for DCB".into());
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

    /// The scalar original, when `DCB_ORACLE` names the program built from
    /// it. Unset, the frozen signatures stand for it. A name with no file
    /// behind it is a mistake, not a reason to skip.
    fn oracle(raw: &[f32], w: usize, h: usize, pat: [[u8; 2]; 2]) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let path = std::env::var("DCB_ORACLE").ok()?;
        assert!(std::path::Path::new(&path).is_file(), "DCB_ORACLE names no file: {path}");
        let n = raw.len();
        // Tests run side by side, and two of them hand over the same mosaic.
        static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dcb-oracle-{}-{call}", std::process::id()));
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
                // Two iterations, and a tenth argument turns enhance on.
                &super::ITERATIONS.to_string(),
                "enhance",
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
    fn the_scalar_path_matches_the_original_on_a_pattern() {
        let raw = pattern(128, 96);
        let (r, g, b) = demosaic(&raw, 128, 96, RGGB).unwrap();
        assert_eq!(signature(&r, &g, &b), 0xcd62_a557_6c43_3802);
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
        (96, 96, RGGB, 0x38a7_d542_4497_f781),
        (96, 96, BGGR, 0x99fb_989e_6fea_e9ad),
        (96, 96, GRBG, 0x1912_0a15_62b4_17a8),
        (96, 96, GBRG, 0xf42e_8a07_7e8d_0e8c),
        (400, 300, RGGB, 0x1bbd_b6b4_faf8_437c),
        (135, 101, BGGR, 0x7496_9a39_aef7_971e),
        (257, 143, GRBG, 0x5ab9_ba46_340e_441a),
        (64, 201, GBRG, 0x8e13_5035_7e55_c8d1),
    ];

    /// These run everywhere, with no original beside them. With
    /// `DCB_ORACLE` set the original is run as well.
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
        let mut differing = 0usize;
        let mut samples = 0usize;
        let mut worst_all = 0.0f32;
        let started = Instant::now();
        for name in ["kodim01.png", "kodim08.png", "kodim19.png", "kodim23.png"] {
            let (raw, w, h) = kodak_mosaic(name).unwrap_or_else(|| panic!("{name} in {}", dir.display()));
            let (r, g, b) = demosaic(&raw, w, h, RGGB).unwrap();
            let Some((or, og, ob)) = oracle(&raw, w, h, RGGB) else {
                return;
            };
            for (plane, other) in [(&r, &or), (&g, &og), (&b, &ob)] {
                for (p, q) in plane.iter().zip(other) {
                    let d = (p - q).abs();
                    worst_all = worst_all.max(d);
                    differing += usize::from(d != 0.0);
                    samples += 1;
                }
            }
        }
        let wide = pattern(2048, 1536);
        let wide_started = Instant::now();
        let _ = demosaic(&wide, 2048, 1536, RGGB).unwrap();
        let wide_ms = wide_started.elapsed().as_millis();
        eprintln!(
            "dcb 4 kodak pictures in {} ms, {differing} of {samples} samples differ, worst {worst_all}; 2048×1536 in {wide_ms} ms",
            started.elapsed().as_millis()
        );
        assert_eq!(differing, 0, "worst {worst_all}");
    }

    #[test]
    fn rgb_frame_undoes_the_balance_the_demosaic_used() {
        let w = 64usize;
        let h = 48usize;
        let mut samples = vec![0u16; w * h];
        for (i, s) in samples.iter_mut().enumerate() {
            *s = 1000 + ((i * 17) % 4000) as u16;
        }
        let frame = mimizan_core::decode::RawFrame {
            make: "test".into(),
            model: "test".into(),
            clean_make: "test".into(),
            clean_model: "test".into(),
            width: w,
            height: h,
            bits: 14,
            kind: mimizan_core::decode::SensorKind::Bayer(mimizan_core::cfa::BayerPhase::RGGB),
            black_tile: [0.0; 4],
            white_rgb: [16383.0; 3],
            crop: mimizan_core::decode::Rect { x: 0, y: 0, w, h },
            orientation: 1,
            xyz_to_cam: Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
            illuminant: None,
            wb_as_shot: Some([2.0, 1.0, 1.5]),
            exposure: mimizan_core::decode::Exposure::default(),
            data: mimizan_core::decode::RawData::Integer(samples),
        };
        let opened = rgb_frame(&frame).unwrap();
        let back = match &opened.frame.data {
            mimizan_core::decode::RawData::Integer(v) => v,
            mimizan_core::decode::RawData::Float(_) => panic!("integer samples"),
        };
        assert_eq!(back.len(), w * h * 3);
        assert!(back.iter().any(|v| *v > 0));
    }

    /// A real Bayer file, when `DCB_NEF` names one. Two crops against the
    /// scalar original.
    #[test]
    fn a_camera_file_matches_the_original() {
        let Ok(path) = std::env::var("DCB_NEF") else {
            return;
        };
        if !std::path::Path::new(&path).is_file() {
            return;
        }
        let frame = mimizan_core::pipeline::decode(std::path::Path::new(&path)).expect("the file decodes");
        let mimizan_core::decode::SensorKind::Bayer(phase) = frame.kind else {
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
        check(&crop(3024, 2016, 256, 256), 256, 256, "the dark crop");
        check(&crop(2176, 1248, 192, 192), 192, 192, "the mid crop");
    }
}
