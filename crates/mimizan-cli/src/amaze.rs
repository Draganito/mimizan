//! AMaZE for a Bayer mosaic, translated from RawTherapee's scalar path.
//!
//! Copyright (C) 2008–2010 Emil Martinec. Speed work by Ingo Weyrich, with
//! ideas from Luis Sanz Rodríguez and Paul Lee. The source is
//! `rtengine/amaze_demosaic_RT.cc` at revision `c6d04960e14f` (31 January
//! 2026), the branch without SSE. This program is free software under the
//! GNU General Public License, version 3 or any later version, the same
//! terms as the rest of Mimizan Lab.
//!
//! The names in the tile are the names in that file. The arithmetic is
//! theirs, including a division written there in double precision.
//! `xdivf(x, n)` divides by 2^n, by taking `n` off the exponent: the
//! neighbour weight calls it with `n` = 2, so the four neighbours are
//! averaged. Each tile starts from a clear buffer and the rows are done
//! together. On the Kodak pictures that was checked, this is the picture
//! the source's single buffer makes, apart from a few samples that differ
//! by less than one count. A Bayer file in RawTherapee has its border set
//! to 4, so the three-pixel border fill is not run, and it is not run here
//! either.

#![allow(clippy::similar_names)]
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::cast_possible_wrap)]
#![allow(clippy::cast_sign_loss)]
#![allow(clippy::cast_precision_loss)]
#![allow(clippy::suboptimal_flops)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::too_many_arguments)]
#![allow(clippy::explicit_counter_loop)]
// The Gaussian weights are the source's f32 literals. Shortening a digit
// would be a different number.
#![allow(clippy::excessive_precision)]

use crate::bayer_ls::{bayer_phase, BAYER6};
use mimizan_core::cfa::{BayerPhase, Color};
use mimizan_core::decode::{RawData, RawFrame, Rect, SensorKind};
use mimizan_lab_xtrans::convert::{Developed, Frame, WHITE};
use mimizan_lab_xtrans::xtrans::{Prior, XTile};
use rawler::{RawImage, RawImageData};
use rayon::prelude::*;

/// Red, green, and blue. One sample a photosite, on the scale the source uses.
pub type Planes = (Vec<f32>, Vec<f32>, Vec<f32>);

/// Tile side. The source forces this into a multiple of 32 in 96..=992.
const TS: usize = 160;
const TSH: usize = TS / 2;
const FULL: usize = TS * TS;
const HALF: usize = TS * TSH;
const TS_I: isize = TS as isize;
const V1: isize = TS_I;
const V2: isize = 2 * TS_I;
const V3: isize = 3 * TS_I;
const P1: isize = -TS_I + 1;
const P2: isize = -2 * TS_I + 2;
const P3: isize = -3 * TS_I + 3;
const M1: isize = TS_I + 1;
const M2: isize = 2 * TS_I + 2;
const M3: isize = 3 * TS_I + 3;

const EPS: f32 = 1e-5;
const EPSSQ: f32 = 1e-10;
const ARTHRESH: f32 = 0.75;
const GAUSS_ODD: [f32; 4] =
    [0.146_597_277_073_239_27, 0.103_592_713_382_435, 0.073_203_612_510_305_7, 0.036_554_354_838_949_5];
/// The source multiplies the gradient Gaussian by `nyqthresh` (0.5) once.
const GAUSS_GRAD: [f32; 6] = [
    0.5 * 0.073_844_118_934_211_03,
    0.5 * 0.062_075_119_681_714_89,
    0.5 * 0.052_181_819_474_780_6,
    0.5 * 0.036_874_192_867_335_95,
    0.5 * 0.030_997_322_040_578_46,
    0.5 * 0.018_413_194_161_458_882,
];
const GAUSS_EVEN: [f32; 2] = [0.137_194_944_357_974_22, 0.056_402_527_821_012_91];
const GQUINC: [f32; 4] = [0.169_917, 0.108_947, 0.069_855, 0.028_718_2];

/// A picture smaller than this cannot feed the 16-pixel mirror the tile builds.
const MIN_SIDE: usize = 64;

#[inline]
fn sqr(x: f32) -> f32 {
    x * x
}

/// `intp` in the source: `a` of the way from `c` to `b`.
#[inline]
fn intp(a: f32, b: f32, c: f32) -> f32 {
    a * (b - c) + c
}

#[inline]
fn xdiv2(x: f32) -> f32 {
    x * 0.5
}

#[inline]
fn xmul2(x: f32) -> f32 {
    x * 2.0
}

/// Middle of three. Ties return the tied value, as they do in the source.
#[inline]
fn median(a: f32, b: f32, c: f32) -> f32 {
    let (lo, hi) = if a > b { (b, a) } else { (a, b) };
    if c < lo {
        lo
    } else if c > hi {
        hi
    } else {
        c
    }
}

/// Colour at row `r`, column `c`: 0 red, 1 green, 2 blue.
#[inline]
fn fc(pat: [[u8; 2]; 2], r: isize, c: isize) -> u8 {
    pat[(r & 1) as usize][(c & 1) as usize]
}

/// Column and row of the red photosite inside the 2×2.
fn red_offset(pat: [[u8; 2]; 2]) -> (isize, isize) {
    if fc(pat, 0, 0) == 1 {
        if fc(pat, 0, 1) == 0 {
            (1, 0)
        } else {
            (0, 1)
        }
    } else if fc(pat, 0, 0) == 0 {
        (0, 0)
    } else {
        (1, 1)
    }
}

/// `cfa * 2.0 / den` as the source writes it: the quotient is double, then
/// stored as float.
#[inline]
fn ratio_double(num: f32, den: f32) -> f32 {
    ((f64::from(num) * 2.0) / f64::from(den)) as f32
}

struct Work {
    cfa: Vec<f32>,
    rgbgreen: Vec<f32>,
    delhvsqsum: Vec<f32>,
    dirwts0: Vec<f32>,
    dirwts1: Vec<f32>,
    vcd: Vec<f32>,
    hcd: Vec<f32>,
    vcdalt: Vec<f32>,
    hcdalt: Vec<f32>,
    cddiffsq: Vec<f32>,
    hvwt: Vec<f32>,
    dgrb0: Vec<f32>,
    dgrb1: Vec<f32>,
    delp: Vec<f32>,
    delm: Vec<f32>,
    rbint: Vec<f32>,
    dgrb2h: Vec<f32>,
    dgrb2v: Vec<f32>,
    dgintv: Vec<f32>,
    dginth: Vec<f32>,
    dgrbsq1m: Vec<f32>,
    dgrbsq1p: Vec<f32>,
    pmwt: Vec<f32>,
    rbm: Vec<f32>,
    rbp: Vec<f32>,
    nyquist: Vec<u8>,
    nyquist2: Vec<u8>,
    nyqutest: Vec<f32>,
}

impl Work {
    fn new() -> Self {
        Self {
            cfa: vec![0.0; FULL],
            rgbgreen: vec![0.0; FULL],
            delhvsqsum: vec![0.0; FULL],
            dirwts0: vec![0.0; FULL],
            dirwts1: vec![0.0; FULL],
            vcd: vec![0.0; FULL],
            hcd: vec![0.0; FULL],
            vcdalt: vec![0.0; FULL],
            hcdalt: vec![0.0; FULL],
            cddiffsq: vec![0.0; FULL],
            hvwt: vec![0.0; HALF],
            dgrb0: vec![0.0; HALF],
            dgrb1: vec![0.0; HALF],
            delp: vec![0.0; HALF],
            delm: vec![0.0; HALF],
            rbint: vec![0.0; HALF],
            dgrb2h: vec![0.0; HALF],
            dgrb2v: vec![0.0; HALF],
            dgintv: vec![0.0; FULL],
            dginth: vec![0.0; FULL],
            dgrbsq1m: vec![0.0; HALF],
            dgrbsq1p: vec![0.0; HALF],
            pmwt: vec![0.0; HALF],
            rbm: vec![0.0; HALF],
            rbp: vec![0.0; HALF],
            nyquist: vec![0; HALF],
            nyquist2: vec![0; HALF],
            nyqutest: vec![0.0; HALF],
        }
    }

    /// A tile that does not inherit the previous tile's margin.
    fn clear(&mut self) {
        self.cfa.fill(0.0);
        self.rgbgreen.fill(0.0);
        self.delhvsqsum.fill(0.0);
        self.dirwts0.fill(0.0);
        self.dirwts1.fill(0.0);
        self.vcd.fill(0.0);
        self.hcd.fill(0.0);
        self.vcdalt.fill(0.0);
        self.hcdalt.fill(0.0);
        self.cddiffsq.fill(0.0);
        self.hvwt.fill(0.0);
        self.dgrb0.fill(0.0);
        self.dgrb1.fill(0.0);
        self.delp.fill(0.0);
        self.delm.fill(0.0);
        self.rbint.fill(0.0);
        self.dgrb2h.fill(0.0);
        self.dgrb2v.fill(0.0);
        self.dgintv.fill(0.0);
        self.dginth.fill(0.0);
        self.dgrbsq1m.fill(0.0);
        self.dgrbsq1p.fill(0.0);
        self.pmwt.fill(0.0);
        self.rbm.fill(0.0);
        self.rbp.fill(0.0);
        self.nyquist.fill(0);
        self.nyquist2.fill(0);
        self.nyqutest.fill(0.0);
    }
}

struct Geom {
    top: isize,
    left: isize,
    rr1: isize,
    cc1: isize,
    rrmin: isize,
    rrmax: isize,
    ccmin: isize,
    ccmax: isize,
    width: isize,
    height: isize,
}

fn geom_of(top: isize, left: isize, width: isize, height: isize) -> Geom {
    let bottom = (top + TS_I).min(height + 16);
    let right = (left + TS_I).min(width + 16);
    let rr1 = bottom - top;
    let cc1 = right - left;
    Geom {
        top,
        left,
        rr1,
        cc1,
        rrmin: if top < 0 { 16 } else { 0 },
        rrmax: if bottom > height { height - top } else { rr1 },
        ccmin: if left < 0 { 16 } else { 0 },
        ccmax: if right > width { width - left } else { cc1 },
        width,
        height,
    }
}

#[inline]
fn sample(raw: &[f32], width: isize, row: isize, col: isize) -> f32 {
    raw[(row * width + col) as usize]
}

fn fill_tile(w: &mut Work, raw: &[f32], g: &Geom) {
    let width = g.width;
    if g.rrmin > 0 {
        for rr in 0..16 {
            let row = 32 - rr + g.top;
            for cc in g.ccmin..g.ccmax {
                let v = sample(raw, width, row, cc + g.left) / 65535.0;
                let i = (rr * TS_I + cc) as usize;
                w.cfa[i] = v;
                w.rgbgreen[i] = v;
            }
        }
    }
    for rr in g.rrmin..g.rrmax {
        let row = rr + g.top;
        for cc in g.ccmin..g.ccmax {
            let i = (rr * TS_I + cc) as usize;
            let v = sample(raw, width, row, cc + g.left) / 65535.0;
            w.cfa[i] = v;
            w.rgbgreen[i] = v;
        }
    }
    if g.rrmax < g.rr1 {
        for rr in 0..16 {
            for cc in g.ccmin..g.ccmax {
                let v = sample(raw, width, g.height - rr - 2, g.left + cc) / 65535.0;
                let i = ((g.rrmax + rr) * TS_I + cc) as usize;
                w.cfa[i] = v;
                w.rgbgreen[i] = v;
            }
        }
    }
    if g.ccmin > 0 {
        for rr in g.rrmin..g.rrmax {
            let row = rr + g.top;
            for cc in 0..16 {
                let v = sample(raw, width, row, 32 - cc + g.left) / 65535.0;
                let i = (rr * TS_I + cc) as usize;
                w.cfa[i] = v;
                w.rgbgreen[i] = v;
            }
        }
    }
    if g.ccmax < g.cc1 {
        for rr in g.rrmin..g.rrmax {
            for cc in 0..16 {
                let v = sample(raw, width, g.top + rr, g.width - cc - 2) / 65535.0;
                let i = (rr * TS_I + g.ccmax + cc) as usize;
                w.cfa[i] = v;
                w.rgbgreen[i] = v;
            }
        }
    }
    if g.rrmin > 0 && g.ccmin > 0 {
        for rr in 0..16 {
            for cc in 0..16 {
                let v = sample(raw, width, 32 - rr, 32 - cc) / 65535.0;
                let i = (rr * TS_I + cc) as usize;
                w.cfa[i] = v;
                w.rgbgreen[i] = v;
            }
        }
    }
    if g.rrmax < g.rr1 && g.ccmax < g.cc1 {
        for rr in 0..16 {
            for cc in 0..16 {
                let v = sample(raw, width, g.height - rr - 2, g.width - cc - 2) / 65535.0;
                let i = ((g.rrmax + rr) * TS_I + g.ccmax + cc) as usize;
                w.cfa[i] = v;
                w.rgbgreen[i] = v;
            }
        }
    }
    if g.rrmin > 0 && g.ccmax < g.cc1 {
        for rr in 0..16 {
            for cc in 0..16 {
                let v = sample(raw, width, 32 - rr, g.width - cc - 2) / 65535.0;
                let i = (rr * TS_I + g.ccmax + cc) as usize;
                w.cfa[i] = v;
                w.rgbgreen[i] = v;
            }
        }
    }
    if g.rrmax < g.rr1 && g.ccmin > 0 {
        for rr in 0..16 {
            for cc in 0..16 {
                let v = sample(raw, width, g.height - rr - 2, 32 - cc) / 65535.0;
                let i = ((g.rrmax + rr) * TS_I + cc) as usize;
                w.cfa[i] = v;
                w.rgbgreen[i] = v;
            }
        }
    }
}

fn gradients(w: &mut Work, g: &Geom) {
    for rr in 2..g.rr1 - 2 {
        let mut indx = rr * TS_I + 2;
        for _cc in 2..g.cc1 - 2 {
            let delh = (w.cfa[(indx + 1) as usize] - w.cfa[(indx - 1) as usize]).abs();
            let delv = (w.cfa[(indx + V1) as usize] - w.cfa[(indx - V1) as usize]).abs();
            w.dirwts0[indx as usize] = EPS
                + (w.cfa[(indx + V2) as usize] - w.cfa[indx as usize]).abs()
                + (w.cfa[indx as usize] - w.cfa[(indx - V2) as usize]).abs()
                + delv;
            w.dirwts1[indx as usize] = EPS
                + (w.cfa[(indx + 2) as usize] - w.cfa[indx as usize]).abs()
                + (w.cfa[indx as usize] - w.cfa[(indx - 2) as usize]).abs()
                + delh;
            w.delhvsqsum[indx as usize] = sqr(delh) + sqr(delv);
            indx += 1;
        }
    }
}

fn cardinal(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2], clip_pt8: f32) {
    for rr in 4..g.rr1 - 4 {
        let mut fcswitch = fc(pat, rr, 4) & 1 != 0;
        let mut indx = rr * TS_I + 4;
        for _cc in 4..g.cc1 - 4 {
            let cfa_i = w.cfa[indx as usize];
            let cru = w.cfa[(indx - V1) as usize]
                * (w.dirwts0[(indx - V2) as usize] + w.dirwts0[indx as usize])
                / (w.dirwts0[(indx - V2) as usize] * (EPS + cfa_i)
                    + w.dirwts0[indx as usize] * (EPS + w.cfa[(indx - V2) as usize]));
            let crd = w.cfa[(indx + V1) as usize]
                * (w.dirwts0[(indx + V2) as usize] + w.dirwts0[indx as usize])
                / (w.dirwts0[(indx + V2) as usize] * (EPS + cfa_i)
                    + w.dirwts0[indx as usize] * (EPS + w.cfa[(indx + V2) as usize]));
            let crl = w.cfa[(indx - 1) as usize]
                * (w.dirwts1[(indx - 2) as usize] + w.dirwts1[indx as usize])
                / (w.dirwts1[(indx - 2) as usize] * (EPS + cfa_i)
                    + w.dirwts1[indx as usize] * (EPS + w.cfa[(indx - 2) as usize]));
            let crr = w.cfa[(indx + 1) as usize]
                * (w.dirwts1[(indx + 2) as usize] + w.dirwts1[indx as usize])
                / (w.dirwts1[(indx + 2) as usize] * (EPS + cfa_i)
                    + w.dirwts1[indx as usize] * (EPS + w.cfa[(indx + 2) as usize]));

            let guha = w.cfa[(indx - V1) as usize] + xdiv2(cfa_i - w.cfa[(indx - V2) as usize]);
            let gdha = w.cfa[(indx + V1) as usize] + xdiv2(cfa_i - w.cfa[(indx + V2) as usize]);
            let glha = w.cfa[(indx - 1) as usize] + xdiv2(cfa_i - w.cfa[(indx - 2) as usize]);
            let grha = w.cfa[(indx + 1) as usize] + xdiv2(cfa_i - w.cfa[(indx + 2) as usize]);

            let guar = if (1.0 - cru).abs() < ARTHRESH { cfa_i * cru } else { guha };
            let gdar = if (1.0 - crd).abs() < ARTHRESH { cfa_i * crd } else { gdha };
            let glar = if (1.0 - crl).abs() < ARTHRESH { cfa_i * crl } else { glha };
            let grar = if (1.0 - crr).abs() < ARTHRESH { cfa_i * crr } else { grha };

            let hwt = w.dirwts1[(indx - 1) as usize]
                / (w.dirwts1[(indx - 1) as usize] + w.dirwts1[(indx + 1) as usize]);
            let vwt = w.dirwts0[(indx - V1) as usize]
                / (w.dirwts0[(indx + V1) as usize] + w.dirwts0[(indx - V1) as usize]);
            let gintvha = vwt * gdha + (1.0 - vwt) * guha;
            let ginthha = hwt * grha + (1.0 - hwt) * glha;

            if fcswitch {
                w.vcd[indx as usize] = cfa_i - (vwt * gdar + (1.0 - vwt) * guar);
                w.hcd[indx as usize] = cfa_i - (hwt * grar + (1.0 - hwt) * glar);
                w.vcdalt[indx as usize] = cfa_i - gintvha;
                w.hcdalt[indx as usize] = cfa_i - ginthha;
            } else {
                w.vcd[indx as usize] = (vwt * gdar + (1.0 - vwt) * guar) - cfa_i;
                w.hcd[indx as usize] = (hwt * grar + (1.0 - hwt) * glar) - cfa_i;
                w.vcdalt[indx as usize] = gintvha - cfa_i;
                w.hcdalt[indx as usize] = ginthha - cfa_i;
            }
            fcswitch = !fcswitch;

            let (guar, gdar, glar, grar) = if cfa_i > clip_pt8 || gintvha > clip_pt8 || ginthha > clip_pt8 {
                w.vcd[indx as usize] = w.vcdalt[indx as usize];
                w.hcd[indx as usize] = w.hcdalt[indx as usize];
                (guha, gdha, glha, grha)
            } else {
                (guar, gdar, glar, grar)
            };
            w.dgintv[indx as usize] = sqr(guha - gdha).min(sqr(guar - gdar));
            w.dginth[indx as usize] = sqr(glha - grha).min(sqr(glar - grar));
            indx += 1;
        }
    }
}

fn choose_variance(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2], clip_pt: f32) {
    for rr in 4..g.rr1 - 4 {
        let mut green_site = fc(pat, rr, 4) & 1 == 1;
        let mut indx = rr * TS_I + 4;
        for _cc in 4..g.cc1 - 4 {
            let hcd = w.hcd[indx as usize];
            let hcd_l = w.hcd[(indx - 2) as usize];
            let hcd_r = w.hcd[(indx + 2) as usize];
            let hcdvar = 3.0 * (sqr(hcd_l) + sqr(hcd) + sqr(hcd_r)) - sqr(hcd_l + hcd + hcd_r);
            let ha = w.hcdalt[indx as usize];
            let ha_l = w.hcdalt[(indx - 2) as usize];
            let ha_r = w.hcdalt[(indx + 2) as usize];
            let hcdaltvar = 3.0 * (sqr(ha_l) + sqr(ha) + sqr(ha_r)) - sqr(ha_l + ha + ha_r);
            let vcd = w.vcd[indx as usize];
            let vcd_u = w.vcd[(indx - V2) as usize];
            let vcd_d = w.vcd[(indx + V2) as usize];
            let vcdvar = 3.0 * (sqr(vcd_u) + sqr(vcd) + sqr(vcd_d)) - sqr(vcd_u + vcd + vcd_d);
            let va = w.vcdalt[indx as usize];
            let va_u = w.vcdalt[(indx - V2) as usize];
            let va_d = w.vcdalt[(indx + V2) as usize];
            let vcdaltvar = 3.0 * (sqr(va_u) + sqr(va) + sqr(va_d)) - sqr(va_u + va + va_d);
            if hcdaltvar < hcdvar {
                w.hcd[indx as usize] = w.hcdalt[indx as usize];
            }
            if vcdaltvar < vcdvar {
                w.vcd[indx as usize] = w.vcdalt[indx as usize];
            }
            let cfa_i = w.cfa[indx as usize];
            if green_site {
                let mut hcd = w.hcd[indx as usize];
                let mut vcd = w.vcd[indx as usize];
                let ginth = -hcd + cfa_i;
                let gintv = -vcd + cfa_i;
                if hcd > 0.0 {
                    let med = -median(ginth, w.cfa[(indx - 1) as usize], w.cfa[(indx + 1) as usize]) + cfa_i;
                    if 3.0 * hcd > (ginth + cfa_i) {
                        hcd = med;
                    } else {
                        let hwt = 1.0 - 3.0 * hcd / (EPS + ginth + cfa_i);
                        hcd = hwt * hcd + (1.0 - hwt) * med;
                    }
                }
                if vcd > 0.0 {
                    let med =
                        -median(gintv, w.cfa[(indx - V1) as usize], w.cfa[(indx + V1) as usize]) + cfa_i;
                    if 3.0 * vcd > (gintv + cfa_i) {
                        vcd = med;
                    } else {
                        let vwt = 1.0 - 3.0 * vcd / (EPS + gintv + cfa_i);
                        vcd = vwt * vcd + (1.0 - vwt) * med;
                    }
                }
                if ginth > clip_pt {
                    hcd = -median(ginth, w.cfa[(indx - 1) as usize], w.cfa[(indx + 1) as usize]) + cfa_i;
                }
                if gintv > clip_pt {
                    vcd = -median(gintv, w.cfa[(indx - V1) as usize], w.cfa[(indx + V1) as usize]) + cfa_i;
                }
                w.hcd[indx as usize] = hcd;
                w.vcd[indx as usize] = vcd;
            } else {
                let mut hcd = w.hcd[indx as usize];
                let mut vcd = w.vcd[indx as usize];
                let ginth = hcd + cfa_i;
                let gintv = vcd + cfa_i;
                if hcd < 0.0 {
                    let med = median(ginth, w.cfa[(indx - 1) as usize], w.cfa[(indx + 1) as usize]) - cfa_i;
                    if 3.0 * hcd < -(ginth + cfa_i) {
                        hcd = med;
                    } else {
                        let hwt = 1.0 + 3.0 * hcd / (EPS + ginth + cfa_i);
                        hcd = hwt * hcd + (1.0 - hwt) * med;
                    }
                }
                if vcd < 0.0 {
                    let med = median(gintv, w.cfa[(indx - V1) as usize], w.cfa[(indx + V1) as usize]) - cfa_i;
                    if 3.0 * vcd < -(gintv + cfa_i) {
                        vcd = med;
                    } else {
                        let vwt = 1.0 + 3.0 * vcd / (EPS + gintv + cfa_i);
                        vcd = vwt * vcd + (1.0 - vwt) * med;
                    }
                }
                if ginth > clip_pt {
                    hcd = median(ginth, w.cfa[(indx - 1) as usize], w.cfa[(indx + 1) as usize]) - cfa_i;
                }
                if gintv > clip_pt {
                    vcd = median(gintv, w.cfa[(indx - V1) as usize], w.cfa[(indx + V1) as usize]) - cfa_i;
                }
                w.hcd[indx as usize] = hcd;
                w.vcd[indx as usize] = vcd;
                w.cddiffsq[indx as usize] = sqr(vcd - hcd);
            }
            green_site = !green_site;
            indx += 1;
        }
    }
}

fn direction_weights(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2]) {
    for rr in 6..g.rr1 - 6 {
        let mut cc = 6 + isize::from(fc(pat, rr, 2) & 1);
        let mut indx = rr * TS_I + cc;
        while cc < g.cc1 - 6 {
            let uave = w.vcd[indx as usize]
                + w.vcd[(indx - V1) as usize]
                + w.vcd[(indx - V2) as usize]
                + w.vcd[(indx - V3) as usize];
            let dave = w.vcd[indx as usize]
                + w.vcd[(indx + V1) as usize]
                + w.vcd[(indx + V2) as usize]
                + w.vcd[(indx + V3) as usize];
            let lave = w.hcd[indx as usize]
                + w.hcd[(indx - 1) as usize]
                + w.hcd[(indx - 2) as usize]
                + w.hcd[(indx - 3) as usize];
            let rave = w.hcd[indx as usize]
                + w.hcd[(indx + 1) as usize]
                + w.hcd[(indx + 2) as usize]
                + w.hcd[(indx + 3) as usize];
            let mut bv_u = sqr(w.vcd[indx as usize] - uave)
                + sqr(w.vcd[(indx - V1) as usize] - uave)
                + sqr(w.vcd[(indx - V2) as usize] - uave)
                + sqr(w.vcd[(indx - V3) as usize] - uave);
            let mut bv_d = sqr(w.vcd[indx as usize] - dave)
                + sqr(w.vcd[(indx + V1) as usize] - dave)
                + sqr(w.vcd[(indx + V2) as usize] - dave)
                + sqr(w.vcd[(indx + V3) as usize] - dave);
            let mut bh_l = sqr(w.hcd[indx as usize] - lave)
                + sqr(w.hcd[(indx - 1) as usize] - lave)
                + sqr(w.hcd[(indx - 2) as usize] - lave)
                + sqr(w.hcd[(indx - 3) as usize] - lave);
            let mut bh_r = sqr(w.hcd[indx as usize] - rave)
                + sqr(w.hcd[(indx + 1) as usize] - rave)
                + sqr(w.hcd[(indx + 2) as usize] - rave)
                + sqr(w.hcd[(indx + 3) as usize] - rave);
            let hwt = w.dirwts1[(indx - 1) as usize]
                / (w.dirwts1[(indx - 1) as usize] + w.dirwts1[(indx + 1) as usize]);
            let vwt = w.dirwts0[(indx - V1) as usize]
                / (w.dirwts0[(indx + V1) as usize] + w.dirwts0[(indx - V1) as usize]);
            let vcdvar = EPSSQ + vwt * bv_d + (1.0 - vwt) * bv_u;
            let hcdvar = EPSSQ + hwt * bh_r + (1.0 - hwt) * bh_l;
            bv_u = w.dgintv[indx as usize] + w.dgintv[(indx - V1) as usize] + w.dgintv[(indx - V2) as usize];
            bv_d = w.dgintv[indx as usize] + w.dgintv[(indx + V1) as usize] + w.dgintv[(indx + V2) as usize];
            bh_l = w.dginth[indx as usize] + w.dginth[(indx - 1) as usize] + w.dginth[(indx - 2) as usize];
            bh_r = w.dginth[indx as usize] + w.dginth[(indx + 1) as usize] + w.dginth[(indx + 2) as usize];
            let vcdvar1 = EPSSQ + vwt * bv_d + (1.0 - vwt) * bv_u;
            let hcdvar1 = EPSSQ + hwt * bh_r + (1.0 - hwt) * bh_l;
            let varwt = hcdvar / (vcdvar + hcdvar);
            let diffwt = hcdvar1 / (vcdvar1 + hcdvar1);
            let half = (indx >> 1) as usize;
            w.hvwt[half] =
                if (0.5 - varwt) * (0.5 - diffwt) > 0.0 && (0.5 - diffwt).abs() < (0.5 - varwt).abs() {
                    varwt
                } else {
                    diffwt
                };
            cc += 2;
            indx += 2;
        }
    }
}

fn precompute_nyquist(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2]) {
    for rr in 6..g.rr1 - 6 {
        let mut cc = 6 + isize::from(fc(pat, rr, 2) & 1);
        let mut indx = rr * TS_I + cc;
        while cc < g.cc1 - 6 {
            let half = (indx >> 1) as usize;
            w.nyqutest[half] = (GAUSS_ODD[0] * w.cddiffsq[indx as usize]
                + GAUSS_ODD[1]
                    * (w.cddiffsq[(indx - M1) as usize]
                        + w.cddiffsq[(indx + P1) as usize]
                        + w.cddiffsq[(indx - P1) as usize]
                        + w.cddiffsq[(indx + M1) as usize])
                + GAUSS_ODD[2]
                    * (w.cddiffsq[(indx - V2) as usize]
                        + w.cddiffsq[(indx - 2) as usize]
                        + w.cddiffsq[(indx + 2) as usize]
                        + w.cddiffsq[(indx + V2) as usize])
                + GAUSS_ODD[3]
                    * (w.cddiffsq[(indx - M2) as usize]
                        + w.cddiffsq[(indx + P2) as usize]
                        + w.cddiffsq[(indx - P2) as usize]
                        + w.cddiffsq[(indx + M2) as usize]))
                - (GAUSS_GRAD[0] * w.delhvsqsum[indx as usize]
                    + GAUSS_GRAD[1]
                        * (w.delhvsqsum[(indx - V1) as usize]
                            + w.delhvsqsum[(indx + 1) as usize]
                            + w.delhvsqsum[(indx - 1) as usize]
                            + w.delhvsqsum[(indx + V1) as usize])
                    + GAUSS_GRAD[2]
                        * (w.delhvsqsum[(indx - M1) as usize]
                            + w.delhvsqsum[(indx + P1) as usize]
                            + w.delhvsqsum[(indx - P1) as usize]
                            + w.delhvsqsum[(indx + M1) as usize])
                    + GAUSS_GRAD[3]
                        * (w.delhvsqsum[(indx - V2) as usize]
                            + w.delhvsqsum[(indx - 2) as usize]
                            + w.delhvsqsum[(indx + 2) as usize]
                            + w.delhvsqsum[(indx + V2) as usize])
                    + GAUSS_GRAD[4]
                        * (w.delhvsqsum[(indx - V2 - 1) as usize]
                            + w.delhvsqsum[(indx - V2 + 1) as usize]
                            + w.delhvsqsum[(indx - TS_I - 2) as usize]
                            + w.delhvsqsum[(indx - TS_I + 2) as usize]
                            + w.delhvsqsum[(indx + TS_I - 2) as usize]
                            + w.delhvsqsum[(indx + TS_I + 2) as usize]
                            + w.delhvsqsum[(indx + V2 - 1) as usize]
                            + w.delhvsqsum[(indx + V2 + 1) as usize])
                    + GAUSS_GRAD[5]
                        * (w.delhvsqsum[(indx - M2) as usize]
                            + w.delhvsqsum[(indx + P2) as usize]
                            + w.delhvsqsum[(indx - P2) as usize]
                            + w.delhvsqsum[(indx + M2) as usize]));
            cc += 2;
            indx += 2;
        }
    }
}

struct Nyquist {
    active: bool,
    row0: isize,
    row1: isize,
    col0: isize,
    col1: isize,
}

fn mark_nyquist(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2]) -> Nyquist {
    let mut row0 = 0isize;
    let mut row1 = 0isize;
    let mut col0 = TS_I + 1;
    let mut col1 = 0isize;
    for rr in 6..g.rr1 - 6 {
        let mut cc = 6 + isize::from(fc(pat, rr, 2) & 1);
        let mut indx = rr * TS_I + cc;
        while cc < g.cc1 - 6 {
            if w.nyqutest[(indx >> 1) as usize] > 0.0 {
                w.nyquist[(indx >> 1) as usize] = 1;
                if row0 == 0 {
                    row0 = rr;
                }
                row1 = rr;
                if col0 > cc {
                    col0 = cc;
                }
                if col1 < cc {
                    col1 = cc;
                }
            }
            cc += 2;
            indx += 2;
        }
    }
    let active = row0 != row1 && col0 != col1;
    if !active {
        return Nyquist { active, row0, row1, col0, col1 };
    }
    let row0 = row0.max(8);
    let row1 = (row1 + 1).min(g.rr1 - 8);
    let mut col0 = col0.max(8);
    let col1 = (col1 + 1).min(g.cc1 - 8);
    col0 -= col0 & 1;
    let start = 4 * TSH;
    let len = (TS - 8) * TSH;
    w.nyquist2[start..start + len].fill(0);
    for rr in row0..row1 {
        let mut indx = rr * TS_I + col0 + isize::from(fc(pat, rr, 2) & 1);
        let end = rr * TS_I + col1;
        while indx < end {
            let votes = u32::from(w.nyquist[((indx - V2) >> 1) as usize])
                + u32::from(w.nyquist[((indx - M1) >> 1) as usize])
                + u32::from(w.nyquist[((indx + P1) >> 1) as usize])
                + u32::from(w.nyquist[((indx - 2) >> 1) as usize])
                + u32::from(w.nyquist[((indx + 2) >> 1) as usize])
                + u32::from(w.nyquist[((indx - P1) >> 1) as usize])
                + u32::from(w.nyquist[((indx + M1) >> 1) as usize])
                + u32::from(w.nyquist[((indx + V2) >> 1) as usize]);
            let half = (indx >> 1) as usize;
            w.nyquist2[half] = if votes > 4 {
                1
            } else if votes < 4 {
                0
            } else {
                w.nyquist[half]
            };
            indx += 2;
        }
    }
    for rr in row0..row1 {
        let mut indx = rr * TS_I + col0 + isize::from(fc(pat, rr, 2) & 1);
        let end = rr * TS_I + col1;
        while indx < end {
            if w.nyquist2[(indx >> 1) as usize] != 0 {
                let mut sumcfa = 0.0;
                let mut sumh = 0.0;
                let mut sumv = 0.0;
                let mut sumsqh = 0.0;
                let mut sumsqv = 0.0;
                let mut areawt = 0.0;
                for i in (-6..7).step_by(2) {
                    let mut indx1 = indx + i * TS_I - 6;
                    for _j in (-6..7).step_by(2) {
                        if w.nyquist2[(indx1 >> 1) as usize] != 0 {
                            let cfatemp = w.cfa[indx1 as usize];
                            sumcfa += cfatemp;
                            sumh += w.cfa[(indx1 - 1) as usize] + w.cfa[(indx1 + 1) as usize];
                            sumv += w.cfa[(indx1 - V1) as usize] + w.cfa[(indx1 + V1) as usize];
                            sumsqh += sqr(cfatemp - w.cfa[(indx1 - 1) as usize])
                                + sqr(cfatemp - w.cfa[(indx1 + 1) as usize]);
                            sumsqv += sqr(cfatemp - w.cfa[(indx1 - V1) as usize])
                                + sqr(cfatemp - w.cfa[(indx1 + V1) as usize]);
                            areawt += 1.0;
                        }
                        indx1 += 2;
                    }
                }
                sumh = sumcfa - xdiv2(sumh);
                sumv = sumcfa - xdiv2(sumv);
                areawt = xdiv2(areawt);
                let hcdvar = EPSSQ + (areawt * sumsqh - sumh * sumh).abs();
                let vcdvar = EPSSQ + (areawt * sumsqv - sumv * sumv).abs();
                w.hvwt[(indx >> 1) as usize] = hcdvar / (vcdvar + hcdvar);
            }
            indx += 2;
        }
    }
    Nyquist { active, row0, row1, col0, col1 }
}

fn green_at_red_blue(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2]) {
    for rr in 8..g.rr1 - 8 {
        let mut indx = rr * TS_I + 8 + isize::from(fc(pat, rr, 2) & 1);
        let end = rr * TS_I + g.cc1 - 8;
        while indx < end {
            // xdivf(sum, 2) is the mean: the helper divides by 2².
            let alt = (w.hvwt[((indx - M1) >> 1) as usize]
                + w.hvwt[((indx + P1) >> 1) as usize]
                + w.hvwt[((indx - P1) >> 1) as usize]
                + w.hvwt[((indx + M1) >> 1) as usize])
                * 0.25;
            let half = (indx >> 1) as usize;
            if (0.5 - w.hvwt[half]).abs() < (0.5 - alt).abs() {
                w.hvwt[half] = alt;
            }
            w.dgrb0[half] = intp(w.hvwt[half], w.vcd[indx as usize], w.hcd[indx as usize]);
            w.rgbgreen[indx as usize] = w.cfa[indx as usize] + w.dgrb0[half];
            if w.nyquist2[half] != 0 {
                w.dgrb2h[half] = sqr(w.rgbgreen[indx as usize]
                    - xdiv2(w.rgbgreen[(indx - 1) as usize] + w.rgbgreen[(indx + 1) as usize]));
                w.dgrb2v[half] = sqr(w.rgbgreen[indx as usize]
                    - xdiv2(w.rgbgreen[(indx - V1) as usize] + w.rgbgreen[(indx + V1) as usize]));
            } else {
                w.dgrb2h[half] = 0.0;
                w.dgrb2v[half] = 0.0;
            }
            indx += 2;
        }
    }
}

fn refine_nyquist(w: &mut Work, _g: &Geom, pat: [[u8; 2]; 2], ny: &Nyquist) {
    if !ny.active {
        return;
    }
    for rr in ny.row0..ny.row1 {
        let mut indx = rr * TS_I + ny.col0 + isize::from(fc(pat, rr, 2) & 1);
        let end = rr * TS_I + ny.col1;
        while indx < end {
            let half = (indx >> 1) as usize;
            if w.nyquist2[half] != 0 {
                let gvarh = EPSSQ
                    + (GQUINC[0] * w.dgrb2h[half]
                        + GQUINC[1]
                            * (w.dgrb2h[((indx - M1) >> 1) as usize]
                                + w.dgrb2h[((indx + P1) >> 1) as usize]
                                + w.dgrb2h[((indx - P1) >> 1) as usize]
                                + w.dgrb2h[((indx + M1) >> 1) as usize])
                        + GQUINC[2]
                            * (w.dgrb2h[((indx - V2) >> 1) as usize]
                                + w.dgrb2h[((indx - 2) >> 1) as usize]
                                + w.dgrb2h[((indx + 2) >> 1) as usize]
                                + w.dgrb2h[((indx + V2) >> 1) as usize])
                        + GQUINC[3]
                            * (w.dgrb2h[((indx - M2) >> 1) as usize]
                                + w.dgrb2h[((indx + P2) >> 1) as usize]
                                + w.dgrb2h[((indx - P2) >> 1) as usize]
                                + w.dgrb2h[((indx + M2) >> 1) as usize]));
                let gvarv = EPSSQ
                    + (GQUINC[0] * w.dgrb2v[half]
                        + GQUINC[1]
                            * (w.dgrb2v[((indx - M1) >> 1) as usize]
                                + w.dgrb2v[((indx + P1) >> 1) as usize]
                                + w.dgrb2v[((indx - P1) >> 1) as usize]
                                + w.dgrb2v[((indx + M1) >> 1) as usize])
                        + GQUINC[2]
                            * (w.dgrb2v[((indx - V2) >> 1) as usize]
                                + w.dgrb2v[((indx - 2) >> 1) as usize]
                                + w.dgrb2v[((indx + 2) >> 1) as usize]
                                + w.dgrb2v[((indx + V2) >> 1) as usize])
                        + GQUINC[3]
                            * (w.dgrb2v[((indx - M2) >> 1) as usize]
                                + w.dgrb2v[((indx + P2) >> 1) as usize]
                                + w.dgrb2v[((indx - P2) >> 1) as usize]
                                + w.dgrb2v[((indx + M2) >> 1) as usize]));
                w.dgrb0[half] =
                    (w.hcd[indx as usize] * gvarv + w.vcd[indx as usize] * gvarh) / (gvarv + gvarh);
                w.rgbgreen[indx as usize] = w.cfa[indx as usize] + w.dgrb0[half];
            }
            indx += 2;
        }
    }
}

fn diagonal_gradients(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2]) {
    for rr in 6..g.rr1 - 6 {
        if fc(pat, rr, 2) & 1 == 0 {
            let mut indx = rr * TS_I + 6;
            for _cc in (6..g.cc1 - 6).step_by(2) {
                let half = (indx >> 1) as usize;
                w.delp[half] = (w.cfa[(indx + P1) as usize] - w.cfa[(indx - P1) as usize]).abs();
                w.delm[half] = (w.cfa[(indx + M1) as usize] - w.cfa[(indx - M1) as usize]).abs();
                w.dgrbsq1p[half] = sqr(w.cfa[(indx + 1) as usize] - w.cfa[(indx + 1 - P1) as usize])
                    + sqr(w.cfa[(indx + 1) as usize] - w.cfa[(indx + 1 + P1) as usize]);
                w.dgrbsq1m[half] = sqr(w.cfa[(indx + 1) as usize] - w.cfa[(indx + 1 - M1) as usize])
                    + sqr(w.cfa[(indx + 1) as usize] - w.cfa[(indx + 1 + M1) as usize]);
                indx += 2;
            }
        } else {
            let mut indx = rr * TS_I + 6;
            for _cc in (6..g.cc1 - 6).step_by(2) {
                let half = (indx >> 1) as usize;
                w.dgrbsq1p[half] = sqr(w.cfa[indx as usize] - w.cfa[(indx - P1) as usize])
                    + sqr(w.cfa[indx as usize] - w.cfa[(indx + P1) as usize]);
                w.dgrbsq1m[half] = sqr(w.cfa[indx as usize] - w.cfa[(indx - M1) as usize])
                    + sqr(w.cfa[indx as usize] - w.cfa[(indx + M1) as usize]);
                w.delp[half] = (w.cfa[(indx + 1 + P1) as usize] - w.cfa[(indx + 1 - P1) as usize]).abs();
                w.delm[half] = (w.cfa[(indx + 1 + M1) as usize] - w.cfa[(indx + 1 - M1) as usize]).abs();
                indx += 2;
            }
        }
    }
}

/// Variance of the diagonal colour difference, the Gaussian the source uses.
fn diag_var(sq: &[f32], indx: isize) -> f32 {
    EPSSQ
        + (GAUSS_EVEN[0]
            * (sq[((indx - V1) >> 1) as usize]
                + sq[((indx - 1) >> 1) as usize]
                + sq[((indx + 1) >> 1) as usize]
                + sq[((indx + V1) >> 1) as usize])
            + GAUSS_EVEN[1]
                * (sq[((indx - V2 - 1) >> 1) as usize]
                    + sq[((indx - V2 + 1) >> 1) as usize]
                    + sq[((indx - 2 - V1) >> 1) as usize]
                    + sq[((indx + 2 - V1) >> 1) as usize]
                    + sq[((indx - 2 + V1) >> 1) as usize]
                    + sq[((indx + 2 + V1) >> 1) as usize]
                    + sq[((indx + V2 - 1) >> 1) as usize]
                    + sq[((indx + V2 + 1) >> 1) as usize]))
}

fn diagonal_red_blue(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2], clip_pt: f32) {
    for rr in 8..g.rr1 - 8 {
        let mut cc = 8 + isize::from(fc(pat, rr, 2) & 1);
        let mut indx = rr * TS_I + cc;
        let mut indx1 = indx >> 1;
        while cc < g.cc1 - 8 {
            let cfa_i = w.cfa[indx as usize];
            let crse = xmul2(w.cfa[(indx + M1) as usize]) / (EPS + cfa_i + w.cfa[(indx + M2) as usize]);
            let crnw = xmul2(w.cfa[(indx - M1) as usize]) / (EPS + cfa_i + w.cfa[(indx - M2) as usize]);
            let crne = xmul2(w.cfa[(indx + P1) as usize]) / (EPS + cfa_i + w.cfa[(indx + P2) as usize]);
            let crsw = xmul2(w.cfa[(indx - P1) as usize]) / (EPS + cfa_i + w.cfa[(indx - P2) as usize]);
            let rbse = if (1.0 - crse).abs() < ARTHRESH {
                cfa_i * crse
            } else {
                w.cfa[(indx + M1) as usize] + xdiv2(cfa_i - w.cfa[(indx + M2) as usize])
            };
            let rbnw = if (1.0 - crnw).abs() < ARTHRESH {
                cfa_i * crnw
            } else {
                w.cfa[(indx - M1) as usize] + xdiv2(cfa_i - w.cfa[(indx - M2) as usize])
            };
            let rbne = if (1.0 - crne).abs() < ARTHRESH {
                cfa_i * crne
            } else {
                w.cfa[(indx + P1) as usize] + xdiv2(cfa_i - w.cfa[(indx + P2) as usize])
            };
            let rbsw = if (1.0 - crsw).abs() < ARTHRESH {
                cfa_i * crsw
            } else {
                w.cfa[(indx - P1) as usize] + xdiv2(cfa_i - w.cfa[(indx - P2) as usize])
            };
            let i1 = indx1 as usize;
            let wtse =
                EPS + w.delm[i1] + w.delm[((indx + M1) >> 1) as usize] + w.delm[((indx + M2) >> 1) as usize];
            let wtnw =
                EPS + w.delm[i1] + w.delm[((indx - M1) >> 1) as usize] + w.delm[((indx - M2) >> 1) as usize];
            let wtne =
                EPS + w.delp[i1] + w.delp[((indx + P1) >> 1) as usize] + w.delp[((indx + P2) >> 1) as usize];
            let wtsw =
                EPS + w.delp[i1] + w.delp[((indx - P1) >> 1) as usize] + w.delp[((indx - P2) >> 1) as usize];
            w.rbm[i1] = (wtse * rbnw + wtnw * rbse) / (wtse + wtnw);
            w.rbp[i1] = (wtne * rbsw + wtsw * rbne) / (wtne + wtsw);
            let rbvarm = diag_var(&w.dgrbsq1m, indx);
            w.pmwt[i1] = rbvarm / (diag_var(&w.dgrbsq1p, indx) + rbvarm);

            if w.rbp[i1] < cfa_i {
                if xmul2(w.rbp[i1]) < cfa_i {
                    w.rbp[i1] = median(w.rbp[i1], w.cfa[(indx - P1) as usize], w.cfa[(indx + P1) as usize]);
                } else {
                    let pwt = xmul2(cfa_i - w.rbp[i1]) / (EPS + w.rbp[i1] + cfa_i);
                    w.rbp[i1] = pwt * w.rbp[i1]
                        + (1.0 - pwt)
                            * median(w.rbp[i1], w.cfa[(indx - P1) as usize], w.cfa[(indx + P1) as usize]);
                }
            }
            if w.rbm[i1] < cfa_i {
                if xmul2(w.rbm[i1]) < cfa_i {
                    w.rbm[i1] = median(w.rbm[i1], w.cfa[(indx - M1) as usize], w.cfa[(indx + M1) as usize]);
                } else {
                    let mwt = xmul2(cfa_i - w.rbm[i1]) / (EPS + w.rbm[i1] + cfa_i);
                    w.rbm[i1] = mwt * w.rbm[i1]
                        + (1.0 - mwt)
                            * median(w.rbm[i1], w.cfa[(indx - M1) as usize], w.cfa[(indx + M1) as usize]);
                }
            }
            if w.rbp[i1] > clip_pt {
                w.rbp[i1] = median(w.rbp[i1], w.cfa[(indx - P1) as usize], w.cfa[(indx + P1) as usize]);
            }
            if w.rbm[i1] > clip_pt {
                w.rbm[i1] = median(w.rbm[i1], w.cfa[(indx - M1) as usize], w.cfa[(indx + M1) as usize]);
            }
            cc += 2;
            indx += 2;
            indx1 += 1;
        }
    }
}

fn diagonal_combine(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2]) {
    for rr in 10..g.rr1 - 10 {
        let mut cc = 10 + isize::from(fc(pat, rr, 2) & 1);
        let mut indx = rr * TS_I + cc;
        let mut indx1 = indx >> 1;
        while cc < g.cc1 - 10 {
            // xdivf(sum, 2), the mean of the four diagonal neighbours.
            let alt = (w.pmwt[((indx - M1) >> 1) as usize]
                + w.pmwt[((indx + P1) >> 1) as usize]
                + w.pmwt[((indx - P1) >> 1) as usize]
                + w.pmwt[((indx + M1) >> 1) as usize])
                * 0.25;
            let i1 = indx1 as usize;
            if (0.5 - w.pmwt[i1]).abs() < (0.5 - alt).abs() {
                w.pmwt[i1] = alt;
            }
            w.rbint[i1] =
                xdiv2(w.cfa[indx as usize] + w.rbm[i1] * (1.0 - w.pmwt[i1]) + w.rbp[i1] * w.pmwt[i1]);
            cc += 2;
            indx += 2;
            indx1 += 1;
        }
    }
}

fn diagonal_green(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2], clip_pt: f32) {
    for rr in 12..g.rr1 - 12 {
        let mut cc = 12 + isize::from(fc(pat, rr, 2) & 1);
        let mut indx = rr * TS_I + cc;
        let mut indx1 = indx >> 1;
        while cc < g.cc1 - 12 {
            if (0.5 - w.pmwt[(indx >> 1) as usize]).abs() < (0.5 - w.hvwt[(indx >> 1) as usize]).abs() {
                cc += 2;
                indx += 2;
                indx1 += 1;
                continue;
            }
            let i1 = indx1 as usize;
            let den_u = EPS + w.rbint[i1] + w.rbint[(indx1 - V1) as usize];
            let den_d = EPS + w.rbint[i1] + w.rbint[(indx1 + V1) as usize];
            let den_l = EPS + w.rbint[i1] + w.rbint[(indx1 - 1) as usize];
            let den_r = EPS + w.rbint[i1] + w.rbint[(indx1 + 1) as usize];
            let cru = ratio_double(w.cfa[(indx - V1) as usize], den_u);
            let crd = ratio_double(w.cfa[(indx + V1) as usize], den_d);
            let crl = ratio_double(w.cfa[(indx - 1) as usize], den_l);
            let crr = ratio_double(w.cfa[(indx + 1) as usize], den_r);
            let gu = if (1.0 - cru).abs() < ARTHRESH {
                w.rbint[i1] * cru
            } else {
                w.cfa[(indx - V1) as usize] + xdiv2(w.rbint[i1] - w.rbint[(indx1 - V1) as usize])
            };
            let gd = if (1.0 - crd).abs() < ARTHRESH {
                w.rbint[i1] * crd
            } else {
                w.cfa[(indx + V1) as usize] + xdiv2(w.rbint[i1] - w.rbint[(indx1 + V1) as usize])
            };
            let gl = if (1.0 - crl).abs() < ARTHRESH {
                w.rbint[i1] * crl
            } else {
                w.cfa[(indx - 1) as usize] + xdiv2(w.rbint[i1] - w.rbint[(indx1 - 1) as usize])
            };
            let gr = if (1.0 - crr).abs() < ARTHRESH {
                w.rbint[i1] * crr
            } else {
                w.cfa[(indx + 1) as usize] + xdiv2(w.rbint[i1] - w.rbint[(indx1 + 1) as usize])
            };
            let mut gintv = (w.dirwts0[(indx - V1) as usize] * gd + w.dirwts0[(indx + V1) as usize] * gu)
                / (w.dirwts0[(indx + V1) as usize] + w.dirwts0[(indx - V1) as usize]);
            let mut ginth = (w.dirwts1[(indx - 1) as usize] * gr + w.dirwts1[(indx + 1) as usize] * gl)
                / (w.dirwts1[(indx - 1) as usize] + w.dirwts1[(indx + 1) as usize]);
            if gintv < w.rbint[i1] {
                if 2.0 * gintv < w.rbint[i1] {
                    gintv = median(gintv, w.cfa[(indx - V1) as usize], w.cfa[(indx + V1) as usize]);
                } else {
                    let vwt = ratio_double(w.rbint[i1] - gintv, EPS + gintv + w.rbint[i1]);
                    gintv = vwt * gintv
                        + (1.0 - vwt)
                            * median(gintv, w.cfa[(indx - V1) as usize], w.cfa[(indx + V1) as usize]);
                }
            }
            if ginth < w.rbint[i1] {
                if 2.0 * ginth < w.rbint[i1] {
                    ginth = median(ginth, w.cfa[(indx - 1) as usize], w.cfa[(indx + 1) as usize]);
                } else {
                    let hwt = ratio_double(w.rbint[i1] - ginth, EPS + ginth + w.rbint[i1]);
                    ginth = hwt * ginth
                        + (1.0 - hwt) * median(ginth, w.cfa[(indx - 1) as usize], w.cfa[(indx + 1) as usize]);
                }
            }
            if ginth > clip_pt {
                ginth = median(ginth, w.cfa[(indx - 1) as usize], w.cfa[(indx + 1) as usize]);
            }
            if gintv > clip_pt {
                gintv = median(gintv, w.cfa[(indx - V1) as usize], w.cfa[(indx + V1) as usize]);
            }
            w.rgbgreen[indx as usize] = ginth * (1.0 - w.hvwt[i1]) + gintv * w.hvwt[i1];
            w.dgrb0[(indx >> 1) as usize] = w.rgbgreen[indx as usize] - w.cfa[indx as usize];
            cc += 2;
            indx += 2;
            indx1 += 1;
        }
    }
}

fn dgrb_at(w: &Work, plane: usize, at: isize) -> f32 {
    let buf = if plane == 0 { &w.dgrb0 } else { &w.dgrb1 };
    buf[(at >> 1) as usize]
}

fn chrominance(w: &mut Work, g: &Geom, pat: [[u8; 2]; 2], ex: isize, ey: isize) {
    let mut rr = 13 - ey;
    while rr < g.rr1 - 12 {
        let mut indx1 = (rr * TS_I + 13 - ex) >> 1;
        let end = (rr * TS_I + g.cc1 - 12) >> 1;
        while indx1 < end {
            w.dgrb1[indx1 as usize] = w.dgrb0[indx1 as usize];
            w.dgrb0[indx1 as usize] = 0.0;
            indx1 += 1;
        }
        rr += 2;
    }
    for rr in 14..g.rr1 - 14 {
        let mut cc = 14 + isize::from(fc(pat, rr, 2) & 1);
        let mut indx = rr * TS_I + cc;
        let plane = (1 - fc(pat, rr, cc) / 2) as usize;
        while cc < g.cc1 - 14 {
            let wtnw = 1.0
                / (EPS
                    + (dgrb_at(w, plane, indx - M1) - dgrb_at(w, plane, indx + M1)).abs()
                    + (dgrb_at(w, plane, indx - M1) - dgrb_at(w, plane, indx - M3)).abs()
                    + (dgrb_at(w, plane, indx + M1) - dgrb_at(w, plane, indx - M3)).abs());
            let wtne = 1.0
                / (EPS
                    + (dgrb_at(w, plane, indx + P1) - dgrb_at(w, plane, indx - P1)).abs()
                    + (dgrb_at(w, plane, indx + P1) - dgrb_at(w, plane, indx + P3)).abs()
                    + (dgrb_at(w, plane, indx - P1) - dgrb_at(w, plane, indx + P3)).abs());
            let wtsw = 1.0
                / (EPS
                    + (dgrb_at(w, plane, indx - P1) - dgrb_at(w, plane, indx + P1)).abs()
                    + (dgrb_at(w, plane, indx - P1) - dgrb_at(w, plane, indx + M3)).abs()
                    + (dgrb_at(w, plane, indx + P1) - dgrb_at(w, plane, indx - P3)).abs());
            let wtse = 1.0
                / (EPS
                    + (dgrb_at(w, plane, indx + M1) - dgrb_at(w, plane, indx - M1)).abs()
                    + (dgrb_at(w, plane, indx + M1) - dgrb_at(w, plane, indx - P3)).abs()
                    + (dgrb_at(w, plane, indx - M1) - dgrb_at(w, plane, indx + M3)).abs());
            let acc = wtnw
                * (1.325 * dgrb_at(w, plane, indx - M1)
                    - 0.175 * dgrb_at(w, plane, indx - M3)
                    - 0.075 * dgrb_at(w, plane, indx - M1 - 2)
                    - 0.075 * dgrb_at(w, plane, indx - M1 - V2))
                + wtne
                    * (1.325 * dgrb_at(w, plane, indx + P1)
                        - 0.175 * dgrb_at(w, plane, indx + P3)
                        - 0.075 * dgrb_at(w, plane, indx + P1 + 2)
                        - 0.075 * dgrb_at(w, plane, indx + P1 + V2))
                + wtsw
                    * (1.325 * dgrb_at(w, plane, indx - P1)
                        - 0.175 * dgrb_at(w, plane, indx - P3)
                        - 0.075 * dgrb_at(w, plane, indx - P1 - 2)
                        - 0.075 * dgrb_at(w, plane, indx - P1 - V2))
                + wtse
                    * (1.325 * dgrb_at(w, plane, indx + M1)
                        - 0.175 * dgrb_at(w, plane, indx + M3)
                        - 0.075 * dgrb_at(w, plane, indx + M1 + 2)
                        - 0.075 * dgrb_at(w, plane, indx + M1 + V2));
            let dest = (indx >> 1) as usize;
            let value = acc / (wtnw + wtne + wtsw + wtse);
            if plane == 0 {
                w.dgrb0[dest] = value;
            } else {
                w.dgrb1[dest] = value;
            }
            cc += 2;
            indx += 2;
        }
    }
}

fn mix_chroma(w: &Work, indx: isize, plane: &[f32]) -> (f32, f32) {
    let temp = 1.0
        / (w.hvwt[((indx - V1) >> 1) as usize] + 2.0
            - w.hvwt[((indx + 1) >> 1) as usize]
            - w.hvwt[((indx - 1) >> 1) as usize]
            + w.hvwt[((indx + V1) >> 1) as usize]);
    let mixed = w.hvwt[((indx - V1) >> 1) as usize] * plane[((indx - V1) >> 1) as usize]
        + (1.0 - w.hvwt[((indx + 1) >> 1) as usize]) * plane[((indx + 1) >> 1) as usize]
        + (1.0 - w.hvwt[((indx - 1) >> 1) as usize]) * plane[((indx - 1) >> 1) as usize]
        + w.hvwt[((indx + V1) >> 1) as usize] * plane[((indx + V1) >> 1) as usize];
    let green = w.rgbgreen[indx as usize];
    ((65535.0 * (green - mixed * temp)).max(0.0), temp)
}

fn direct_chroma(w: &Work, indx: isize) -> (f32, f32) {
    let green = w.rgbgreen[indx as usize];
    let half = (indx >> 1) as usize;
    ((65535.0 * (green - w.dgrb0[half])).max(0.0), (65535.0 * (green - w.dgrb1[half])).max(0.0))
}

fn put(plane: &mut [f32], stride: usize, row: isize, col: isize, value: f32) {
    plane[(row * stride as isize + col) as usize] = value;
}

fn store(
    w: &Work,
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    g: &Geom,
    pat: [[u8; 2]; 2],
    row_base: isize,
) {
    let stride = g.width as usize;
    for rr in 16..g.rr1 - 16 {
        let row = rr + g.top - row_base;
        let mut col = g.left + 16;
        let mut indx = rr * TS_I + 16;
        let end = rr * TS_I + g.cc1 - 16 - (g.cc1 & 1);
        if fc(pat, rr, 2) & 1 == 1 {
            while indx < end {
                let (r, _) = mix_chroma(w, indx, &w.dgrb0);
                let (b, _) = mix_chroma(w, indx, &w.dgrb1);
                put(red, stride, row, col, r);
                put(blue, stride, row, col, b);
                indx += 1;
                col += 1;
                let (r, b) = direct_chroma(w, indx);
                put(red, stride, row, col, r);
                put(blue, stride, row, col, b);
                indx += 1;
                col += 1;
            }
            if g.cc1 & 1 == 1 {
                let (r, _) = mix_chroma(w, indx, &w.dgrb0);
                let (b, _) = mix_chroma(w, indx, &w.dgrb1);
                put(red, stride, row, col, r);
                put(blue, stride, row, col, b);
            }
        } else {
            while indx < end {
                let (r, b) = direct_chroma(w, indx);
                put(red, stride, row, col, r);
                put(blue, stride, row, col, b);
                indx += 1;
                col += 1;
                let (r, _) = mix_chroma(w, indx, &w.dgrb0);
                let (b, _) = mix_chroma(w, indx, &w.dgrb1);
                put(red, stride, row, col, r);
                put(blue, stride, row, col, b);
                indx += 1;
                col += 1;
            }
            if g.cc1 & 1 == 1 {
                let (r, b) = direct_chroma(w, indx);
                put(red, stride, row, col, r);
                put(blue, stride, row, col, b);
            }
        }
    }
    for rr in 16..g.rr1 - 16 {
        let row = rr + g.top - row_base;
        for cc in 16..g.cc1 - 16 {
            let value = (65535.0 * w.rgbgreen[(rr * TS_I + cc) as usize]).max(0.0);
            put(green, stride, row, cc + g.left, value);
        }
    }
}

fn one_tile(
    work: &mut Work,
    raw: &[f32],
    red: &mut [f32],
    green: &mut [f32],
    blue: &mut [f32],
    top: isize,
    left: isize,
    width: isize,
    height: isize,
    pat: [[u8; 2]; 2],
    clip_pt: f32,
    clip_pt8: f32,
    ex: isize,
    ey: isize,
    row_base: isize,
) {
    // The source clears this span only. The rest of the buffer stays, which
    // is what a tile later in the same pass reads at its own margin.
    let start = 3 * TSH;
    let len = (TS - 6) * TSH;
    work.nyquist[start..start + len].fill(0);
    let g = geom_of(top, left, width, height);
    fill_tile(work, raw, &g);
    gradients(work, &g);
    cardinal(work, &g, pat, clip_pt8);
    choose_variance(work, &g, pat, clip_pt);
    direction_weights(work, &g, pat);
    precompute_nyquist(work, &g, pat);
    let ny = mark_nyquist(work, &g, pat);
    green_at_red_blue(work, &g, pat);
    refine_nyquist(work, &g, pat, &ny);
    diagonal_gradients(work, &g, pat);
    diagonal_red_blue(work, &g, pat, clip_pt);
    diagonal_combine(work, &g, pat);
    diagonal_green(work, &g, pat, clip_pt);
    chrominance(work, &g, pat, ex, ey);
    store(work, red, green, blue, &g, pat, row_base);
}

/// The source's own order: one buffer, reused from tile to tile. The
/// picture from [`demosaic`] is checked against this.
#[cfg(test)]
fn demosaic_serial(
    raw: &[f32],
    width: usize,
    height: usize,
    pat: [[u8; 2]; 2],
    initial_gain: f64,
) -> Result<Planes, String> {
    if width < MIN_SIDE || height < MIN_SIDE {
        return Err("the frame is too small for AMaZE".into());
    }
    if raw.len() != width.saturating_mul(height) {
        return Err("the mosaic does not have one value per photosite".into());
    }
    if !(initial_gain.is_finite() && initial_gain > 0.0) {
        return Err("AMaZE was given no gain".into());
    }
    if pat.iter().flatten().any(|c| *c > 2) {
        return Err("the mosaic pattern is not red, green and blue".into());
    }
    let clip_pt = (1.0 / initial_gain) as f32;
    let clip_pt8 = (0.8 / initial_gain) as f32;
    let (ex, ey) = red_offset(pat);
    let mut red = vec![0.0; width * height];
    let mut green = vec![0.0; width * height];
    let mut blue = vec![0.0; width * height];
    let mut work = Work::new();
    let (width_i, height_i) = (width as isize, height as isize);
    let mut top = -16isize;
    while top < height_i {
        let mut left = -16isize;
        while left < width_i {
            one_tile(
                &mut work, raw, &mut red, &mut green, &mut blue, top, left, width_i, height_i, pat, clip_pt,
                clip_pt8, ex, ey, 0,
            );
            left += TS_I - 32;
        }
        top += TS_I - 32;
    }
    Ok((red, green, blue))
}

/// Demosaic `raw`, one sample a photosite, on the scale the source divides
/// by 65535. `pat` is the colour of the 2×2 at (0, 0), (0, 1), (1, 0),
/// (1, 1): 0 red, 1 green, 2 blue. `initial_gain` is RawTherapee's, and the
/// clip point is `1 / initial_gain`. The three planes come back on that
/// same scale. Each tile starts from a clear buffer; on the pictures this
/// was checked against, that is the picture the source's single buffer makes.
pub fn demosaic(
    raw: &[f32],
    width: usize,
    height: usize,
    pat: [[u8; 2]; 2],
    initial_gain: f64,
) -> Result<Planes, String> {
    if width < MIN_SIDE || height < MIN_SIDE {
        return Err("the frame is too small for AMaZE".into());
    }
    if raw.len() != width.saturating_mul(height) {
        return Err("the mosaic does not have one value per photosite".into());
    }
    if !(initial_gain.is_finite() && initial_gain > 0.0) {
        return Err("AMaZE was given no gain".into());
    }
    if pat.iter().flatten().any(|c| *c > 2) {
        return Err("the mosaic pattern is not red, green and blue".into());
    }
    let clip_pt = (1.0 / initial_gain) as f32;
    let clip_pt8 = (0.8 / initial_gain) as f32;
    let (ex, ey) = red_offset(pat);
    let mut red = vec![0.0; width * height];
    let mut green = vec![0.0; width * height];
    let mut blue = vec![0.0; width * height];
    let band = TS - 32;
    let width_i = width as isize;
    let height_i = height as isize;
    red.par_chunks_mut(band * width)
        .zip(green.par_chunks_mut(band * width))
        .zip(blue.par_chunks_mut(band * width))
        .enumerate()
        .for_each(|(i, ((red_b, green_b), blue_b))| {
            let row_base = (i * band) as isize;
            let top = row_base - 16;
            let mut left = -16isize;
            let mut work = Work::new();
            while left < width_i {
                work.clear();
                one_tile(
                    &mut work, raw, red_b, green_b, blue_b, top, left, width_i, height_i, pat, clip_pt,
                    clip_pt8, ex, ey, row_base,
                );
                left += band as isize;
            }
        });
    Ok((red, green, blue))
}

/// Column and row, inside the 2×2, of the red photosite.
fn red_site(phase: BayerPhase) -> (usize, usize) {
    let i = phase.tile().iter().position(|c| *c == Color::R).unwrap_or(0);
    (i % 2, i / 2)
}

fn crop_of(img: &RawImage) -> Result<(usize, usize, usize, usize), String> {
    let crop = img
        .crop_area
        .or(img.active_area)
        .map_or((0, 0, img.width, img.height), |r| (r.p.x, r.p.y, r.d.w, r.d.h));
    if crop.0 + crop.2 > img.width || crop.1 + crop.3 > img.height || crop.2 == 0 || crop.3 == 0 {
        return Err("the file's crop lies outside its mosaic".into());
    }
    Ok(crop)
}

/// 0 red, 1 green, 2 blue, on a frame whose corner is red.
fn channel_at(x: usize, y: usize) -> usize {
    match (x % 2, y % 2) {
        (0, 0) => 0,
        (1, 1) => 2,
        _ => 1,
    }
}

/// The picture, in the camera's own channels. The frame's corner is a red
/// photosite, so the crop is the one a Bayer file uses. White balance goes in the way RawTherapee applies it
/// before this demosaic, the strongest channel's white at 1, and comes
/// back out, so the file keeps the camera's channels. `tell` hears the step.
pub fn develop(img: &RawImage, tell: &dyn Fn(String)) -> Result<Developed, String> {
    let (rx, ry) = red_site(bayer_phase(img).ok_or("the file holds no Bayer mosaic")?);
    let (cx, cy, cw, ch) = crop_of(img)?;
    let x0 = cx + usize::from(cx % 2 != rx);
    let y0 = cy + usize::from(cy % 2 != ry);
    let width = (cx + cw).saturating_sub(x0);
    let height = (cy + ch).saturating_sub(y0);
    if width < MIN_SIDE || height < MIN_SIDE {
        return Err("the frame is too small for AMaZE".into());
    }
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
    let black_at = |x: usize, y: usize| blacks[(y % levels.height) * levels.width + x % levels.width];
    let black = blacks.iter().sum::<f64>() / blacks.len() as f64;
    if !(white.is_finite() && black.is_finite() && white > black && black >= 0.0 && white <= 65535.0) {
        return Err(format!("black {black} and white {white} are no range"));
    }
    let from_file = [img.wb_coeffs[0], img.wb_coeffs[1], img.wb_coeffs[2]].map(f64::from);
    let balance_from_file = from_file.iter().all(|v| v.is_finite() && *v > 0.0);
    let mut linear = vec![0.0f64; width * height];
    for y in 0..height {
        let src = y0 + y;
        let line = &raw[src * img.width + x0..][..width];
        for (x, sample) in line.iter().enumerate() {
            linear[y * width + x] = (f64::from(*sample) - black_at(x0 + x, src)) / (white - black);
        }
    }
    let burnt = (0..height)
        .map(|y| {
            let src = y0 + y;
            raw[src * img.width + x0..][..width].iter().filter(|v| f64::from(**v) >= white - 1.0).count()
        })
        .sum::<usize>();
    let balance = if balance_from_file {
        [from_file[0] / from_file[1], 1.0, from_file[2] / from_file[1]]
    } else {
        let mut sums = [(0.0, 0.0); 3];
        for (i, v) in linear.iter().enumerate() {
            let c = channel_at(i % width, i / width);
            sums[c] = (sums[c].0 + v, sums[c].1 + 1.0);
        }
        let mean = sums.map(|(s, n)| (s / n).max(1e-6));
        [mean[1] / mean[0], 1.0, mean[1] / mean[2]]
    };
    // RawTherapee divides the multipliers by their largest, so the strongest
    // channel's white is 1, and the gain is that white over the weakest.
    let peak = balance.into_iter().fold(0.0_f64, f64::max);
    let pre = balance.map(|b| b / peak);
    let initial_gain = 1.0 / pre.into_iter().fold(f64::INFINITY, f64::min);
    let mut mosaic = vec![0.0f32; width * height];
    for (i, v) in linear.iter().enumerate() {
        mosaic[i] = (*v * pre[channel_at(i % width, i / width)] * 65535.0) as f32;
    }
    tell("demosaicing with AMaZE".into());
    let started = std::time::Instant::now();
    // The frame's corner is red: the pattern AMaZE sees is RGGB.
    let (red, green, blue) = demosaic(&mosaic, width, height, [[0, 1], [1, 2]], initial_gain)?;
    let seconds = started.elapsed().as_secs_f64();
    let mut data = vec![0u16; width * height * 3];
    let planes = [&red, &green, &blue];
    let mut below = 0usize;
    for y in 0..height {
        for x in 0..width {
            for c in 0..3 {
                let level = (f64::from(planes[c][y * width + x]) / 65535.0 * peak / balance[c]
                    * f64::from(WHITE))
                .round();
                below += usize::from(level < 0.0);
                data[(y * width + x) * 3 + c] = level.clamp(0.0, f64::from(WHITE)) as u16;
            }
        }
    }
    let tile = XTile::from_name(BAYER6).expect("the Bayer tile");
    Ok(Developed {
        frame: Frame { x: x0, y: y0, width, height, tile },
        data,
        below,
        balance,
        balance_from_file,
        prior: Prior::default(),
        burnt,
        sums: [0.0; 3],
        seconds: [seconds, 0.0, 0.0],
    })
}

/// The three channels AMaZE makes from a decoded Bayer frame, and how long
/// the demosaic took. The path of the file stays the RAW: this is the
/// picture, not a DNG.
pub struct Opened {
    pub frame: RawFrame,
    /// Seconds in the demosaic itself.
    pub seconds: f64,
    /// Photosites that were at the sensor white.
    pub burnt: usize,
}

/// Demosaic `src` and hand back three channels in the camera's own colours.
/// The frame's corner is a red photosite. White balance goes in the way RawTherapee applies it, the
/// strongest channel's white at 1, and comes back out into `wb_as_shot`,
/// so the samples stay the camera's. A frame that is not a Bayer mosaic,
/// or is smaller than the tile margin, is an error.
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
        return Err("the frame is too small for AMaZE".into());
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
    let initial_gain = 1.0 / pre.into_iter().fold(f64::INFINITY, f64::min);
    let mut mosaic = vec![0.0f32; width * height];
    for (i, v) in linear.iter().enumerate() {
        mosaic[i] = (*v * pre[channel_at(i % width, i / width)] * 65535.0) as f32;
    }
    let started = std::time::Instant::now();
    let (red, green, blue) = demosaic(&mosaic, width, height, [[0, 1], [1, 2]], initial_gain)?;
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

/// The camera's balance with green at 1, or the one that makes this crop grey.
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

#[cfg(test)]
mod tests {
    use super::{demosaic, demosaic_serial, median, rgb_frame, MIN_SIDE};
    use std::time::Instant;

    const RGGB: [[u8; 2]; 2] = [[0, 1], [1, 2]];
    /// The pattern below, gain 1.2, as the scalar original writes it.
    const PATTERN_SIGNATURE: u64 = 0x1cc6_bd75_65b8_0ff3;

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

    /// Bits of the three planes, so a one-ulp change is a different picture.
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

    fn oracle(
        raw: &[f32],
        w: usize,
        h: usize,
        pat: [[u8; 2]; 2],
        gain: f64,
    ) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let path = std::env::var("AMAZE_ORACLE").unwrap_or_else(|_| "/tmp/amaze_oracle".into());
        if !std::path::Path::new(&path).is_file() {
            return None;
        }
        let n = raw.len();
        let dir = std::env::temp_dir().join(format!(
            "amaze-oracle-{}-{}",
            std::process::id(),
            signature(raw, raw, raw)
        ));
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
                &format!("{gain}"),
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
    fn the_middle_of_three_is_the_median() {
        assert_eq!(median(1.0, 3.0, 2.0), 2.0);
        assert_eq!(median(3.0, 3.0, 1.0), 3.0);
        assert_eq!(median(-1.0, -4.0, -2.0), -2.0);
    }

    #[test]
    fn a_small_frame_is_refused() {
        let raw = vec![0.0; (MIN_SIDE - 1) * (MIN_SIDE - 1)];
        assert!(demosaic(&raw, MIN_SIDE - 1, MIN_SIDE - 1, RGGB, 1.0).is_err());
    }

    #[test]
    fn the_same_mosaic_comes_back_the_same() {
        let raw = pattern(96, 80);
        let once = demosaic(&raw, 96, 80, RGGB, 1.0).unwrap();
        let twice = demosaic(&raw, 96, 80, RGGB, 1.0).unwrap();
        assert_eq!(once.0, twice.0);
        assert_eq!(once.1, twice.1);
        assert_eq!(once.2, twice.2);
        assert!(once.1.iter().any(|v| *v > 0.0), "the picture is black");
        assert!(once.0.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn the_scalar_path_matches_the_original_on_a_pattern() {
        let raw = pattern(128, 96);
        let (r, g, b) = demosaic(&raw, 128, 96, RGGB, 1.2).unwrap();
        assert_eq!(signature(&r, &g, &b), PATTERN_SIGNATURE);
        let (sr, sg, sb) = demosaic_serial(&raw, 128, 96, RGGB, 1.2).unwrap();
        assert_eq!((&r[..], &g[..], &b[..]), (&sr[..], &sg[..], &sb[..]));
        let Some((or, og, ob)) = oracle(&raw, 128, 96, RGGB, 1.2) else {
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
            let (r, g, b) = demosaic(&raw, 96, 96, pat, 1.0).unwrap();
            let Some((or, og, ob)) = oracle(&raw, 96, 96, pat, 1.0) else {
                return;
            };
            let worst = max_abs(&r, &or).max(max_abs(&g, &og)).max(max_abs(&b, &ob));
            assert_eq!(worst, 0.0, "phase {pat:?} differs");
        }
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
        // kodim19 is the picture where a few blue samples differ from the
        // scalar original; the other twenty were compared the same way.
        let mut worst_all = 0.0f32;
        let mut differing = 0usize;
        let mut samples = 0usize;
        let mut rust = std::time::Duration::ZERO;
        let names = ["kodim01.png", "kodim08.png", "kodim19.png", "kodim23.png"];
        for name in names {
            let (raw, w, h) = kodak_mosaic(name).unwrap_or_else(|| panic!("{name} in {}", dir.display()));
            let t = Instant::now();
            let (r, g, b) = demosaic(&raw, w, h, RGGB, 1.0).unwrap();
            rust += t.elapsed();
            samples += r.len() * 3;
            let Some((or, og, ob)) = oracle(&raw, w, h, RGGB, 1.0) else {
                let (sr, sg, sb) = demosaic_serial(&raw, w, h, RGGB, 1.0).unwrap();
                assert_eq!((&r[..], &g[..], &b[..]), (&sr[..], &sg[..], &sb[..]), "{name}");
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
        // A frame the size of a small camera file, so the time is not only
        // the Kodak pictures. The mosaic is the one the signature test builds.
        let (wide, high) = (2048, 1536);
        let frame = pattern(wide, high);
        let t = Instant::now();
        demosaic(&frame, wide, high, RGGB, 1.2).unwrap();
        let wide_ms = t.elapsed().as_millis();
        eprintln!(
            "amaze {} kodak pictures in {} ms, {differing} of {samples} samples differ, worst {worst_all}; {wide}×{high} in {wide_ms} ms",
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
            kind: mimizan_core::decode::SensorKind::Bayer(mimizan_core::cfa::BayerPhase::RGGB),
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
        assert_eq!(opened.frame.kind, mimizan_core::decode::SensorKind::Rgb);
        assert_eq!((opened.frame.width, opened.frame.height), (w, h));
        assert_eq!(opened.frame.data.len(), w * h * 3);
        let balance = [1.2, 1.0, 0.8];
        let peak = balance.into_iter().fold(0.0, f64::max);
        let pre = balance.map(|b| b / peak);
        let gain = 1.0 / pre.into_iter().fold(f64::INFINITY, f64::min);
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
        let (r, g, b) = demosaic(&mosaic, w, h, RGGB, gain).unwrap();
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
        frame.kind = mimizan_core::decode::SensorKind::Rgb;
        frame.data = mimizan_core::decode::RawData::Integer(vec![1; 80 * 64 * 3]);
        assert!(rgb_frame(&frame).is_err());
        frame.kind = mimizan_core::decode::SensorKind::Bayer(mimizan_core::cfa::BayerPhase::RGGB);
        frame.width = 40;
        frame.height = 40;
        frame.crop.w = 40;
        frame.crop.h = 40;
        frame.data = mimizan_core::decode::RawData::Integer(vec![1; 40 * 40]);
        match rgb_frame(&frame) {
            Err(reason) => assert!(reason.contains("too small"), "{reason}"),
            Ok(_) => panic!("a small frame was demosaiced"),
        }
    }
}
