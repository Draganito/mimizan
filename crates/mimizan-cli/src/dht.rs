//! DHT for a Bayer mosaic, translated from LibRaw's scalar path.
//!
//! Copyright 2013 Anton Petrusevich. LibRaw offers that file under the LGPL
//! 2.1 or the CDDL 1.0. This copy is under GPL-3.0-or-later, as section 3 of
//! the LGPL 2.1 allows for a given copy, the same terms as the rest of
//! Mimizan Lab. The passes and their order are `dht_interpolate` in
//! `src/demosaic/dht_demosaic.cpp`. Rows that read a neighbour written in
//! the same pass run from the top of the frame downward, the way the file
//! runs with OpenMP left out. The four ordinary Bayer phases are the ones
//! LibRaw sends here.
//!
//! A missing sample stays 0.5, so a dark photosite of zero never divides by
//! zero. The channel limits are the samples' own minimum and maximum: the
//! mosaic is already the float the other demosaics see.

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

const HVSH: u8 = 1;
const HOR: u8 = 2;
const VER: u8 = 4;
const HORSH: u8 = HOR | HVSH;
const VERSH: u8 = VER | HVSH;
const DIASH: u8 = 8;
const LURD: u8 = 16;
const RULD: u8 = 32;
const LURDSH: u8 = LURD | DIASH;
const RULDSH: u8 = RULD | DIASH;
const HOT: u8 = 64;

const TOP: i32 = 4;
const LEFT: i32 = 4;

const MIN_SIDE: usize = 8;

/// The three channels DHT makes from a decoded Bayer frame, and how long
/// the demosaic took. The path of the file stays the RAW.
pub struct Opened {
    pub frame: RawFrame,
    /// Seconds in the demosaic itself.
    pub seconds: f64,
    /// Photosites that were at the sensor white.
    pub burnt: usize,
}

/// Bytes of the working mosaic, the direction byte, and the original
/// samples the hot photosites are restored from. They live for the
/// demosaic and are freed before the development.
pub fn working_bytes(width: usize, height: usize) -> u64 {
    let rows = (height as u64).saturating_add(8);
    let cols = (width as u64).saturating_add(8);
    let cells = rows.saturating_mul(cols);
    cells
        .saturating_mul(12 + 1)
        .saturating_add((width as u64).saturating_mul(height as u64).saturating_mul(4))
}

fn calc_dist(c1: f32, c2: f32) -> f32 {
    if c1 > c2 {
        c1 / c2
    } else {
        c2 / c1
    }
}

/// `sqrt` in the source is the C function, so it returns double. The
/// subtraction that follows stays in double and rounds back to float once.
fn scale_over(ec: f32, base: f32) -> f32 {
    let s = base * 0.4;
    let o = ec - base;
    let root = f64::from(s * (o + s)).sqrt();
    (f64::from(base) + root - f64::from(s)) as f32
}

fn scale_under(ec: f32, base: f32) -> f32 {
    let s = base * 0.6;
    let o = base - ec;
    let root = f64::from(s * (o + s)).sqrt();
    (f64::from(base) - root + f64::from(s)) as f32
}

fn fmin(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

fn fmax(a: f32, b: f32) -> f32 {
    if a < b {
        b
    } else {
        a
    }
}

struct Work {
    width: i32,
    height: i32,
    nr_width: i32,
    nraw: Vec<[f32; 3]>,
    ndir: Vec<u8>,
    channel_maximum: [f32; 3],
    channel_minimum: [f32; 3],
    pat: [[u8; 2]; 2],
    raw: Vec<f32>,
}

impl Work {
    fn colour(&self, row: i32, col: i32) -> usize {
        self.pat[(row & 1) as usize][(col & 1) as usize] as usize
    }

    fn at(&self, row: i32, col: i32) -> usize {
        (row * self.nr_width + col) as usize
    }

    fn new(raw: &[f32], width: i32, height: i32, pat: [[u8; 2]; 2]) -> Self {
        let nr_height = height + TOP * 2;
        let nr_width = width + LEFT * 2;
        let cells = (nr_height * nr_width) as usize;
        let mut work = Self {
            width,
            height,
            nr_width,
            nraw: vec![[0.5; 3]; cells],
            ndir: vec![0; cells],
            channel_maximum: [0.0; 3],
            channel_minimum: [0.0; 3],
            pat,
            raw: raw.to_vec(),
        };
        work.channel_minimum[work.colour(0, 0)] = raw[0];
        for i in 0..height {
            for j in 0..width {
                let l = work.colour(i, j);
                let c = raw[(i * width + j) as usize];
                if c != 0.0 {
                    if work.channel_maximum[l] < c {
                        work.channel_maximum[l] = c;
                    }
                    if work.channel_minimum[l] > c {
                        work.channel_minimum[l] = c;
                    }
                    let at = work.at(i + TOP, j + LEFT);
                    work.nraw[at][l] = c;
                }
            }
        }
        for minimum in &mut work.channel_minimum {
            *minimum += 0.5;
        }
        work
    }

    fn get_hv_grb(&self, x: i32, y: i32, kc: usize) -> u8 {
        let hv1 = 2.0 * self.nraw[self.at(y - 1, x)][1]
            / (self.nraw[self.at(y - 2, x)][kc] + self.nraw[self.at(y, x)][kc]);
        let hv2 = 2.0 * self.nraw[self.at(y + 1, x)][1]
            / (self.nraw[self.at(y + 2, x)][kc] + self.nraw[self.at(y, x)][kc]);
        let mut kv = calc_dist(hv1, hv2)
            * calc_dist(
                self.nraw[self.at(y, x)][kc] * self.nraw[self.at(y, x)][kc],
                self.nraw[self.at(y - 2, x)][kc] * self.nraw[self.at(y + 2, x)][kc],
            );
        kv *= kv;
        kv *= kv;
        kv *= kv;
        let dv = kv
            * calc_dist(
                self.nraw[self.at(y - 3, x)][1] * self.nraw[self.at(y + 3, x)][1],
                self.nraw[self.at(y - 1, x)][1] * self.nraw[self.at(y + 1, x)][1],
            );
        let hh1 = 2.0 * self.nraw[self.at(y, x - 1)][1]
            / (self.nraw[self.at(y, x - 2)][kc] + self.nraw[self.at(y, x)][kc]);
        let hh2 = 2.0 * self.nraw[self.at(y, x + 1)][1]
            / (self.nraw[self.at(y, x + 2)][kc] + self.nraw[self.at(y, x)][kc]);
        let mut kh = calc_dist(hh1, hh2)
            * calc_dist(
                self.nraw[self.at(y, x)][kc] * self.nraw[self.at(y, x)][kc],
                self.nraw[self.at(y, x - 2)][kc] * self.nraw[self.at(y, x + 2)][kc],
            );
        kh *= kh;
        kh *= kh;
        kh *= kh;
        let dh = kh
            * calc_dist(
                self.nraw[self.at(y, x - 3)][1] * self.nraw[self.at(y, x + 3)][1],
                self.nraw[self.at(y, x - 1)][1] * self.nraw[self.at(y, x + 1)][1],
            );
        let e = calc_dist(dh, dv);
        if dh < dv {
            if e > 256.0 {
                HORSH
            } else {
                HOR
            }
        } else if e > 256.0 {
            VERSH
        } else {
            VER
        }
    }

    fn get_hv_rbg(&self, x: i32, y: i32, hc: usize) -> u8 {
        let hv1 = 2.0 * self.nraw[self.at(y - 1, x)][hc ^ 2]
            / (self.nraw[self.at(y - 2, x)][1] + self.nraw[self.at(y, x)][1]);
        let hv2 = 2.0 * self.nraw[self.at(y + 1, x)][hc ^ 2]
            / (self.nraw[self.at(y + 2, x)][1] + self.nraw[self.at(y, x)][1]);
        let mut kv = calc_dist(hv1, hv2)
            * calc_dist(
                self.nraw[self.at(y, x)][1] * self.nraw[self.at(y, x)][1],
                self.nraw[self.at(y - 2, x)][1] * self.nraw[self.at(y + 2, x)][1],
            );
        kv *= kv;
        kv *= kv;
        kv *= kv;
        let dv = kv
            * calc_dist(
                self.nraw[self.at(y - 3, x)][hc ^ 2] * self.nraw[self.at(y + 3, x)][hc ^ 2],
                self.nraw[self.at(y - 1, x)][hc ^ 2] * self.nraw[self.at(y + 1, x)][hc ^ 2],
            );
        let hh1 = 2.0 * self.nraw[self.at(y, x - 1)][hc]
            / (self.nraw[self.at(y, x - 2)][1] + self.nraw[self.at(y, x)][1]);
        let hh2 = 2.0 * self.nraw[self.at(y, x + 1)][hc]
            / (self.nraw[self.at(y, x + 2)][1] + self.nraw[self.at(y, x)][1]);
        let mut kh = calc_dist(hh1, hh2)
            * calc_dist(
                self.nraw[self.at(y, x)][1] * self.nraw[self.at(y, x)][1],
                self.nraw[self.at(y, x - 2)][1] * self.nraw[self.at(y, x + 2)][1],
            );
        kh *= kh;
        kh *= kh;
        kh *= kh;
        let dh = kh
            * calc_dist(
                self.nraw[self.at(y, x - 3)][hc] * self.nraw[self.at(y, x + 3)][hc],
                self.nraw[self.at(y, x - 1)][hc] * self.nraw[self.at(y, x + 1)][hc],
            );
        let e = calc_dist(dh, dv);
        if dh < dv {
            if e > 256.0 {
                HORSH
            } else {
                HOR
            }
        } else if e > 256.0 {
            VERSH
        } else {
            VER
        }
    }

    fn get_diag_grb(&self, x: i32, y: i32, kc: usize) -> u8 {
        let hlu = self.nraw[self.at(y - 1, x - 1)][1] / self.nraw[self.at(y - 1, x - 1)][kc];
        let hrd = self.nraw[self.at(y + 1, x + 1)][1] / self.nraw[self.at(y + 1, x + 1)][kc];
        let dlurd = calc_dist(hlu, hrd)
            * calc_dist(
                self.nraw[self.at(y - 1, x - 1)][1] * self.nraw[self.at(y + 1, x + 1)][1],
                self.nraw[self.at(y, x)][1] * self.nraw[self.at(y, x)][1],
            );
        let druld = calc_dist(hlu, hrd)
            * calc_dist(
                self.nraw[self.at(y - 1, x + 1)][1] * self.nraw[self.at(y + 1, x - 1)][1],
                self.nraw[self.at(y, x)][1] * self.nraw[self.at(y, x)][1],
            );
        let e = calc_dist(dlurd, druld);
        if druld < dlurd {
            if e > 1.4 {
                RULDSH
            } else {
                RULD
            }
        } else if e > 1.4 {
            LURDSH
        } else {
            LURD
        }
    }

    fn get_diag_rbg(&self, x: i32, y: i32) -> u8 {
        let dlurd = calc_dist(
            self.nraw[self.at(y - 1, x - 1)][1] * self.nraw[self.at(y + 1, x + 1)][1],
            self.nraw[self.at(y, x)][1] * self.nraw[self.at(y, x)][1],
        );
        let druld = calc_dist(
            self.nraw[self.at(y - 1, x + 1)][1] * self.nraw[self.at(y + 1, x - 1)][1],
            self.nraw[self.at(y, x)][1] * self.nraw[self.at(y, x)][1],
        );
        let e = calc_dist(dlurd, druld);
        if druld < dlurd {
            if e > 1.4 {
                RULDSH
            } else {
                RULD
            }
        } else if e > 1.4 {
            LURDSH
        } else {
            LURD
        }
    }

    fn hide_hots(&mut self) {
        for i in 0..self.height {
            let js = self.colour(i, 0) as i32 & 1;
            let kc = self.colour(i, js);
            let mut j = js;
            while j < self.width {
                let x = j + LEFT;
                let y = i + TOP;
                let c = self.nraw[self.at(y, x)][kc];
                let hot = (c > self.nraw[self.at(y, x + 2)][kc]
                    && c > self.nraw[self.at(y, x - 2)][kc]
                    && c > self.nraw[self.at(y - 2, x)][kc]
                    && c > self.nraw[self.at(y + 2, x)][kc]
                    && c > self.nraw[self.at(y, x + 1)][1]
                    && c > self.nraw[self.at(y, x - 1)][1]
                    && c > self.nraw[self.at(y - 1, x)][1]
                    && c > self.nraw[self.at(y + 1, x)][1])
                    || (c < self.nraw[self.at(y, x + 2)][kc]
                        && c < self.nraw[self.at(y, x - 2)][kc]
                        && c < self.nraw[self.at(y - 2, x)][kc]
                        && c < self.nraw[self.at(y + 2, x)][kc]
                        && c < self.nraw[self.at(y, x + 1)][1]
                        && c < self.nraw[self.at(y, x - 1)][1]
                        && c < self.nraw[self.at(y - 1, x)][1]
                        && c < self.nraw[self.at(y + 1, x)][1]);
                if hot {
                    let mut avg = 0.0;
                    let mut k = -2;
                    while k < 3 {
                        let mut m = -2;
                        while m < 3 {
                            if !(m == 0 && k == 0) {
                                avg += self.nraw[self.at(y + k, x + m)][kc];
                            }
                            m += 2;
                        }
                        k += 2;
                    }
                    avg /= 8.0;
                    if calc_dist(c, avg) > 64.0 {
                        let at = self.at(y, x);
                        self.ndir[at] |= HOT;
                        let dv = calc_dist(
                            self.nraw[self.at(y - 2, x)][kc] * self.nraw[self.at(y - 1, x)][1],
                            self.nraw[self.at(y + 2, x)][kc] * self.nraw[self.at(y + 1, x)][1],
                        );
                        let dh = calc_dist(
                            self.nraw[self.at(y, x - 2)][kc] * self.nraw[self.at(y, x - 1)][1],
                            self.nraw[self.at(y, x + 2)][kc] * self.nraw[self.at(y, x + 1)][1],
                        );
                        self.nraw[at][kc] = if dv > dh {
                            (self.nraw[self.at(y, x + 2)][kc] + self.nraw[self.at(y, x - 2)][kc]) / 2.0
                        } else {
                            (self.nraw[self.at(y - 2, x)][kc] + self.nraw[self.at(y + 2, x)][kc]) / 2.0
                        };
                    }
                }
                j += 2;
            }
            j = js ^ 1;
            while j < self.width {
                let x = j + LEFT;
                let y = i + TOP;
                let c = self.nraw[self.at(y, x)][1];
                let hot = (c > self.nraw[self.at(y, x + 2)][1]
                    && c > self.nraw[self.at(y, x - 2)][1]
                    && c > self.nraw[self.at(y - 2, x)][1]
                    && c > self.nraw[self.at(y + 2, x)][1]
                    && c > self.nraw[self.at(y, x + 1)][kc]
                    && c > self.nraw[self.at(y, x - 1)][kc]
                    && c > self.nraw[self.at(y - 1, x)][kc ^ 2]
                    && c > self.nraw[self.at(y + 1, x)][kc ^ 2])
                    || (c < self.nraw[self.at(y, x + 2)][1]
                        && c < self.nraw[self.at(y, x - 2)][1]
                        && c < self.nraw[self.at(y - 2, x)][1]
                        && c < self.nraw[self.at(y + 2, x)][1]
                        && c < self.nraw[self.at(y, x + 1)][kc]
                        && c < self.nraw[self.at(y, x - 1)][kc]
                        && c < self.nraw[self.at(y - 1, x)][kc ^ 2]
                        && c < self.nraw[self.at(y + 1, x)][kc ^ 2]);
                if hot {
                    let mut avg = 0.0;
                    let mut k = -2;
                    while k < 3 {
                        let mut m = -2;
                        while m < 3 {
                            if !(k == 0 && m == 0) {
                                avg += self.nraw[self.at(y + k, x + m)][1];
                            }
                            m += 2;
                        }
                        k += 2;
                    }
                    avg /= 8.0;
                    if calc_dist(c, avg) > 64.0 {
                        let at = self.at(y, x);
                        self.ndir[at] |= HOT;
                        let dv = calc_dist(
                            self.nraw[self.at(y - 2, x)][1] * self.nraw[self.at(y - 1, x)][kc ^ 2],
                            self.nraw[self.at(y + 2, x)][1] * self.nraw[self.at(y + 1, x)][kc ^ 2],
                        );
                        let dh = calc_dist(
                            self.nraw[self.at(y, x - 2)][1] * self.nraw[self.at(y, x - 1)][kc],
                            self.nraw[self.at(y, x + 2)][1] * self.nraw[self.at(y, x + 1)][kc],
                        );
                        self.nraw[at][1] = if dv > dh {
                            (self.nraw[self.at(y, x + 2)][1] + self.nraw[self.at(y, x - 2)][1]) / 2.0
                        } else {
                            (self.nraw[self.at(y - 2, x)][1] + self.nraw[self.at(y + 2, x)][1]) / 2.0
                        };
                    }
                }
                j += 2;
            }
        }
    }

    fn make_hv_dline(&mut self, i: i32) {
        let js = self.colour(i, 0) as i32 & 1;
        let kc = self.colour(i, js);
        for j in 0..self.width {
            let x = j + LEFT;
            let y = i + TOP;
            let d = if (j & 1) == js { self.get_hv_grb(x, y, kc) } else { self.get_hv_rbg(x, y, kc) };
            let at = self.at(y, x);
            self.ndir[at] |= d;
        }
    }

    fn refine_hv_dirs(&mut self, i: i32, js: i32) {
        let mut j = js;
        while j < self.width {
            let x = j + LEFT;
            let y = i + TOP;
            let at = self.at(y, x);
            if self.ndir[at] & HVSH == 0 {
                let mut nv = i32::from(self.ndir[self.at(y - 1, x)] & VER)
                    + i32::from(self.ndir[self.at(y + 1, x)] & VER)
                    + i32::from(self.ndir[self.at(y, x - 1)] & VER)
                    + i32::from(self.ndir[self.at(y, x + 1)] & VER);
                let mut nh = i32::from(self.ndir[self.at(y - 1, x)] & HOR)
                    + i32::from(self.ndir[self.at(y + 1, x)] & HOR)
                    + i32::from(self.ndir[self.at(y, x - 1)] & HOR)
                    + i32::from(self.ndir[self.at(y, x + 1)] & HOR);
                let codir = if self.ndir[at] & VER != 0 {
                    self.ndir[self.at(y - 1, x)] & VER != 0 || self.ndir[self.at(y + 1, x)] & VER != 0
                } else {
                    self.ndir[self.at(y, x - 1)] & HOR != 0 || self.ndir[self.at(y, x + 1)] & HOR != 0
                };
                nv /= i32::from(VER);
                nh /= i32::from(HOR);
                if self.ndir[at] & VER != 0 && nh > 2 && !codir {
                    self.ndir[at] &= !VER;
                    self.ndir[at] |= HOR;
                }
                if self.ndir[at] & HOR != 0 && nv > 2 && !codir {
                    self.ndir[at] &= !HOR;
                    self.ndir[at] |= VER;
                }
            }
            j += 2;
        }
    }

    fn refine_ihv_dirs(&mut self, i: i32) {
        for j in 0..self.width {
            let x = j + LEFT;
            let y = i + TOP;
            let at = self.at(y, x);
            if self.ndir[at] & HVSH != 0 {
                continue;
            }
            let mut nv = i32::from(self.ndir[self.at(y - 1, x)] & VER)
                + i32::from(self.ndir[self.at(y + 1, x)] & VER)
                + i32::from(self.ndir[self.at(y, x - 1)] & VER)
                + i32::from(self.ndir[self.at(y, x + 1)] & VER);
            let mut nh = i32::from(self.ndir[self.at(y - 1, x)] & HOR)
                + i32::from(self.ndir[self.at(y + 1, x)] & HOR)
                + i32::from(self.ndir[self.at(y, x - 1)] & HOR)
                + i32::from(self.ndir[self.at(y, x + 1)] & HOR);
            nv /= i32::from(VER);
            nh /= i32::from(HOR);
            if self.ndir[at] & VER != 0 && nh > 3 {
                self.ndir[at] &= !VER;
                self.ndir[at] |= HOR;
            }
            if self.ndir[at] & HOR != 0 && nv > 3 {
                self.ndir[at] &= !HOR;
                self.ndir[at] |= VER;
            }
        }
    }

    fn make_hv_dirs(&mut self) {
        for i in 0..self.height {
            self.make_hv_dline(i);
        }
        for i in 0..self.height {
            self.refine_hv_dirs(i, i & 1);
        }
        for i in 0..self.height {
            self.refine_hv_dirs(i, (i & 1) ^ 1);
        }
        for i in 0..self.height {
            self.refine_ihv_dirs(i);
        }
    }

    fn make_gline(&mut self, i: i32) {
        let js = self.colour(i, 0) as i32 & 1;
        let kc = self.colour(i, js);
        let mut j = js;
        while j < self.width {
            let x = j + LEFT;
            let y = i + TOP;
            let (dx, dy, dx2, dy2, h1, h2) = if self.ndir[self.at(y, x)] & VER != 0 {
                let h1 = 2.0 * self.nraw[self.at(y - 1, x)][1]
                    / (self.nraw[self.at(y - 2, x)][kc] + self.nraw[self.at(y, x)][kc]);
                let h2 = 2.0 * self.nraw[self.at(y + 1, x)][1]
                    / (self.nraw[self.at(y + 2, x)][kc] + self.nraw[self.at(y, x)][kc]);
                (0, -1, 0, 1, h1, h2)
            } else {
                let h1 = 2.0 * self.nraw[self.at(y, x + 1)][1]
                    / (self.nraw[self.at(y, x + 2)][kc] + self.nraw[self.at(y, x)][kc]);
                let h2 = 2.0 * self.nraw[self.at(y, x - 1)][1]
                    / (self.nraw[self.at(y, x - 2)][kc] + self.nraw[self.at(y, x)][kc]);
                (1, 0, -1, 0, h1, h2)
            };
            let mut b1 =
                1.0 / calc_dist(self.nraw[self.at(y, x)][kc], self.nraw[self.at(y + dy * 2, x + dx * 2)][kc]);
            let mut b2 = 1.0
                / calc_dist(self.nraw[self.at(y, x)][kc], self.nraw[self.at(y + dy2 * 2, x + dx2 * 2)][kc]);
            b1 *= b1;
            b2 *= b2;
            let mut eg = self.nraw[self.at(y, x)][kc] * (b1 * h1 + b2 * h2) / (b1 + b2);
            let mut min =
                fmin(self.nraw[self.at(y + dy, x + dx)][1], self.nraw[self.at(y + dy2, x + dx2)][1]);
            let mut max =
                fmax(self.nraw[self.at(y + dy, x + dx)][1], self.nraw[self.at(y + dy2, x + dx2)][1]);
            min /= 1.2;
            max *= 1.2;
            if eg < min {
                eg = scale_under(eg, min);
            } else if eg > max {
                eg = scale_over(eg, max);
            }
            if eg > self.channel_maximum[1] {
                eg = self.channel_maximum[1];
            } else if eg < self.channel_minimum[1] {
                eg = self.channel_minimum[1];
            }
            let at = self.at(y, x);
            self.nraw[at][1] = eg;
            j += 2;
        }
    }

    fn make_diag_dline(&mut self, i: i32) {
        let js = self.colour(i, 0) as i32 & 1;
        let kc = self.colour(i, js);
        for j in 0..self.width {
            let x = j + LEFT;
            let y = i + TOP;
            let d = if (j & 1) == js { self.get_diag_grb(x, y, kc) } else { self.get_diag_rbg(x, y) };
            let at = self.at(y, x);
            self.ndir[at] |= d;
        }
    }

    fn refine_idiag_dirs(&mut self, i: i32) {
        for j in 0..self.width {
            let x = j + LEFT;
            let y = i + TOP;
            let at = self.at(y, x);
            if self.ndir[at] & DIASH != 0 {
                continue;
            }
            let mut nv = i32::from(self.ndir[self.at(y - 1, x)] & LURD)
                + i32::from(self.ndir[self.at(y + 1, x)] & LURD)
                + i32::from(self.ndir[self.at(y, x - 1)] & LURD)
                + i32::from(self.ndir[self.at(y, x + 1)] & LURD)
                + i32::from(self.ndir[self.at(y - 1, x - 1)] & LURD)
                + i32::from(self.ndir[self.at(y - 1, x + 1)] & LURD)
                + i32::from(self.ndir[self.at(y + 1, x - 1)] & LURD)
                + i32::from(self.ndir[self.at(y + 1, x + 1)] & LURD);
            let mut nh = i32::from(self.ndir[self.at(y - 1, x)] & RULD)
                + i32::from(self.ndir[self.at(y + 1, x)] & RULD)
                + i32::from(self.ndir[self.at(y, x - 1)] & RULD)
                + i32::from(self.ndir[self.at(y, x + 1)] & RULD)
                + i32::from(self.ndir[self.at(y - 1, x - 1)] & RULD)
                + i32::from(self.ndir[self.at(y - 1, x + 1)] & RULD)
                + i32::from(self.ndir[self.at(y + 1, x - 1)] & RULD)
                + i32::from(self.ndir[self.at(y + 1, x + 1)] & RULD);
            nv /= i32::from(LURD);
            nh /= i32::from(RULD);
            if self.ndir[at] & LURD != 0 && nh > 7 {
                self.ndir[at] &= !LURD;
                self.ndir[at] |= RULD;
            }
            if self.ndir[at] & RULD != 0 && nv > 7 {
                self.ndir[at] &= !RULD;
                self.ndir[at] |= LURD;
            }
        }
    }

    fn make_rbdiag(&mut self, i: i32) {
        let js = self.colour(i, 0) as i32 & 1;
        let uc = self.colour(i, js);
        let cl = uc ^ 2;
        let mut j = js;
        while j < self.width {
            let x = j + LEFT;
            let y = i + TOP;
            let (dx, dy, dx2, dy2) =
                if self.ndir[self.at(y, x)] & LURD != 0 { (-1, -1, 1, 1) } else { (-1, 1, 1, -1) };
            let mut g1 = 1.0 / calc_dist(self.nraw[self.at(y, x)][1], self.nraw[self.at(y + dy, x + dx)][1]);
            let mut g2 =
                1.0 / calc_dist(self.nraw[self.at(y, x)][1], self.nraw[self.at(y + dy2, x + dx2)][1]);
            g1 = g1 * (g1 * g1);
            g2 = g2 * (g2 * g2);
            let mut eg = self.nraw[self.at(y, x)][1]
                * (g1 * self.nraw[self.at(y + dy, x + dx)][cl] / self.nraw[self.at(y + dy, x + dx)][1]
                    + g2 * self.nraw[self.at(y + dy2, x + dx2)][cl]
                        / self.nraw[self.at(y + dy2, x + dx2)][1])
                / (g1 + g2);
            let mut min =
                fmin(self.nraw[self.at(y + dy, x + dx)][cl], self.nraw[self.at(y + dy2, x + dx2)][cl]);
            let mut max =
                fmax(self.nraw[self.at(y + dy, x + dx)][cl], self.nraw[self.at(y + dy2, x + dx2)][cl]);
            min /= 1.2;
            max *= 1.2;
            if eg < min {
                eg = scale_under(eg, min);
            } else if eg > max {
                eg = scale_over(eg, max);
            }
            if eg > self.channel_maximum[cl] {
                eg = self.channel_maximum[cl];
            } else if eg < self.channel_minimum[cl] {
                eg = self.channel_minimum[cl];
            }
            let at = self.at(y, x);
            self.nraw[at][cl] = eg;
            j += 2;
        }
    }

    fn make_rbhv(&mut self, i: i32) {
        let js = (self.colour(i, 0) as i32 & 1) ^ 1;
        let mut j = js;
        while j < self.width {
            let x = j + LEFT;
            let y = i + TOP;
            let (dx, dy, dx2, dy2) =
                if self.ndir[self.at(y, x)] & VER != 0 { (0, -1, 0, 1) } else { (1, 0, -1, 0) };
            let mut g1 = 1.0 / calc_dist(self.nraw[self.at(y, x)][1], self.nraw[self.at(y + dy, x + dx)][1]);
            let mut g2 =
                1.0 / calc_dist(self.nraw[self.at(y, x)][1], self.nraw[self.at(y + dy2, x + dx2)][1]);
            g1 *= g1;
            g2 *= g2;
            let mut eg_r = self.nraw[self.at(y, x)][1]
                * (g1 * self.nraw[self.at(y + dy, x + dx)][0] / self.nraw[self.at(y + dy, x + dx)][1]
                    + g2 * self.nraw[self.at(y + dy2, x + dx2)][0] / self.nraw[self.at(y + dy2, x + dx2)][1])
                / (g1 + g2);
            let mut eg_b = self.nraw[self.at(y, x)][1]
                * (g1 * self.nraw[self.at(y + dy, x + dx)][2] / self.nraw[self.at(y + dy, x + dx)][1]
                    + g2 * self.nraw[self.at(y + dy2, x + dx2)][2] / self.nraw[self.at(y + dy2, x + dx2)][1])
                / (g1 + g2);
            let mut min_r =
                fmin(self.nraw[self.at(y + dy, x + dx)][0], self.nraw[self.at(y + dy2, x + dx2)][0]);
            let mut max_r =
                fmax(self.nraw[self.at(y + dy, x + dx)][0], self.nraw[self.at(y + dy2, x + dx2)][0]);
            let mut min_b =
                fmin(self.nraw[self.at(y + dy, x + dx)][2], self.nraw[self.at(y + dy2, x + dx2)][2]);
            let mut max_b =
                fmax(self.nraw[self.at(y + dy, x + dx)][2], self.nraw[self.at(y + dy2, x + dx2)][2]);
            min_r /= 1.2;
            max_r *= 1.2;
            min_b /= 1.2;
            max_b *= 1.2;
            if eg_r < min_r {
                eg_r = scale_under(eg_r, min_r);
            } else if eg_r > max_r {
                eg_r = scale_over(eg_r, max_r);
            }
            if eg_b < min_b {
                eg_b = scale_under(eg_b, min_b);
            } else if eg_b > max_b {
                eg_b = scale_over(eg_b, max_b);
            }
            if eg_r > self.channel_maximum[0] {
                eg_r = self.channel_maximum[0];
            } else if eg_r < self.channel_minimum[0] {
                eg_r = self.channel_minimum[0];
            }
            if eg_b > self.channel_maximum[2] {
                eg_b = self.channel_maximum[2];
            } else if eg_b < self.channel_minimum[2] {
                eg_b = self.channel_minimum[2];
            }
            let at = self.at(y, x);
            self.nraw[at][0] = eg_r;
            self.nraw[at][2] = eg_b;
            j += 2;
        }
    }

    fn restore_hots(&mut self) {
        for i in 0..self.height {
            for j in 0..self.width {
                let at = self.at(i + TOP, j + LEFT);
                if self.ndir[at] & HOT != 0 {
                    let l = self.colour(i, j);
                    self.nraw[at][l] = self.raw[(i * self.width + j) as usize];
                }
            }
        }
    }

    fn run(mut self) -> Planes {
        let (width, height) = (self.width as usize, self.height as usize);
        self.hide_hots();
        self.make_hv_dirs();
        for i in 0..self.height {
            self.make_gline(i);
        }
        for i in 0..self.height {
            self.make_diag_dline(i);
        }
        for i in 0..self.height {
            self.refine_idiag_dirs(i);
        }
        for i in 0..self.height {
            self.make_rbdiag(i);
        }
        for i in 0..self.height {
            self.make_rbhv(i);
        }
        self.restore_hots();
        let mut red = vec![0.0; width * height];
        let mut green = vec![0.0; width * height];
        let mut blue = vec![0.0; width * height];
        for i in 0..self.height {
            for j in 0..self.width {
                let px = self.nraw[self.at(i + TOP, j + LEFT)];
                let o = i as usize * width + j as usize;
                red[o] = px[0];
                green[o] = px[1];
                blue[o] = px[2];
            }
        }
        (red, green, blue)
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
        return Err("the frame is too small for DHT".into());
    }
    if pat.as_flattened().iter().any(|c| *c > 2) {
        return Err("the mosaic is not a Bayer pattern".into());
    }
    Ok(Work::new(raw, width as i32, height as i32, pat).run())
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
/// RawTherapee applies it before a Bayer demosaic, the strongest channel's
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
        return Err("the frame is too small for DHT".into());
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
            // LibRaw hands DHT unsigned samples: one below black is zero
            // there, and zero is the sample DHT leaves out. A negative one
            // turns the ratios it works in upside down.
            let over_black = (sample - src.black_at(x0 + x, src_y)).max(0.0);
            linear[y * width + x] = over_black / (white - black);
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
                let spike = if x == w / 3 && y == h / 3 { 60000.0 } else { 0.0 };
                let bias = match (x % 2, y % 2) {
                    (0, 0) => 1.15,
                    (1, 1) => 0.72,
                    _ => 1.0,
                };
                (smooth + edge + fine + spike) * bias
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

    /// The scalar original, when `DHT_ORACLE` names the program built from
    /// it. Unset, the frozen signatures stand for it. A name with no file
    /// behind it is a mistake, not a reason to skip.
    fn oracle(raw: &[f32], w: usize, h: usize, pat: [[u8; 2]; 2]) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let path = std::env::var("DHT_ORACLE").ok()?;
        assert!(std::path::Path::new(&path).is_file(), "DHT_ORACLE names no file: {path}");
        let n = raw.len();
        // Tests run side by side, and two of them hand over the same mosaic.
        static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dht-oracle-{}-{call}", std::process::id()));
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
    fn the_scalar_path_matches_the_original_on_a_pattern() {
        let raw = pattern(128, 96);
        let (r, g, b) = demosaic(&raw, 128, 96, RGGB).unwrap();
        assert_eq!(signature(&r, &g, &b), 0x050b_629e_4d72_147d);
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
        (96, 96, RGGB, 0x725e_cb43_093b_bad6),
        (96, 96, BGGR, 0x8e56_3f3d_ee50_08b6),
        (96, 96, GRBG, 0xe0b7_1391_d04a_8905),
        (96, 96, GBRG, 0xd65f_22a2_ac17_3ded),
        (400, 300, RGGB, 0x6233_ecc6_fb84_c405),
        (135, 101, BGGR, 0x9ae0_695e_5245_c86c),
        (257, 143, GRBG, 0x60df_771c_ede4_e975),
        (64, 201, GBRG, 0xdb8c_4e99_7872_9203),
    ];

    /// These run everywhere, with no original beside them. With
    /// `DHT_ORACLE` set the original is run as well.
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
            "dht 4 kodak pictures in {} ms, {differing} of {samples} samples differ, worst {worst_all}; 2048×1536 in {wide_ms} ms",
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

    /// Read noise puts samples of a deep shadow under the black level. LibRaw
    /// clips them to zero before DHT. Left negative, they came out as specks
    /// near white.
    #[test]
    fn a_sample_under_black_is_black_and_not_a_speck() {
        let (w, h) = (96usize, 64usize);
        let black = 1008u16;
        let mut state = 0x2545_f491u32;
        // 20 counts under black to 43 over it.
        let recorded: Vec<u16> = (0..w * h)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                black - 20 + (state >> 26) as u16
            })
            .collect();
        assert!(recorded.iter().filter(|s| **s < black).count() > w * h / 8);
        let clipped: Vec<u16> = recorded.iter().map(|s| (*s).max(black)).collect();
        let frame = |samples: Vec<u16>| mimizan_core::decode::RawFrame {
            make: "test".into(),
            model: "test".into(),
            clean_make: "test".into(),
            clean_model: "test".into(),
            width: w,
            height: h,
            bits: 14,
            kind: mimizan_core::decode::SensorKind::Bayer(mimizan_core::cfa::BayerPhase::RGGB),
            black_tile: [f64::from(black); 4],
            white_rgb: [16383.0; 3],
            crop: mimizan_core::decode::Rect { x: 0, y: 0, w, h },
            orientation: 1,
            xyz_to_cam: None,
            illuminant: None,
            wb_as_shot: Some([2.0, 1.0, 1.5]),
            exposure: mimizan_core::decode::Exposure::default(),
            data: mimizan_core::decode::RawData::Integer(samples),
        };
        let levels = |samples: Vec<u16>| match rgb_frame(&frame(samples)).unwrap().frame.data {
            mimizan_core::decode::RawData::Integer(v) => v,
            mimizan_core::decode::RawData::Float(_) => panic!("integer samples"),
        };
        let got = levels(recorded);
        assert_eq!(got, levels(clipped), "a sample under black is not the same as one at black");
        // The brightest photosite, on the scale the picture comes back on.
        let brightest = 43.0 / (16383.0 - f64::from(black)) * f64::from(mimizan_lab_xtrans::convert::WHITE);
        let highest = f64::from(*got.iter().max().unwrap());
        assert!(highest < 2.0 * brightest, "a level of {highest} in a shadow that ends at {brightest}");
    }

    /// A real Bayer file, when `DHT_NEF` names one. Two crops against the
    /// scalar original.
    #[test]
    fn a_camera_file_matches_the_original() {
        let Ok(path) = std::env::var("DHT_NEF") else {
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
