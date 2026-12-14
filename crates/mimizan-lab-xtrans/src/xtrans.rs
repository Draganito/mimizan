//! Carrier separation of a Fuji X-Trans mosaic.
//!
//! Grown as an experiment beside mimizan (its branch `xtrans-experiment`,
//! November 2026), where the Bayer separation it is measured against
//! lives. What was tried there is kept below, with the code of the steps
//! that were left behind, since the tests still hold them to account.
//!
//! # The mosaic
//!
//! The 6×6 tile has green on a 3×3 period (five of nine photosites) and
//! red and blue exchanging places on the rest. With `g = 5/9` the mosaic is
//!
//! `m = L + C1·(m_G − g) + C2·(m_R − m_B)`,
//! `L = g·G + (1 − g)·(R + B)/2`, `C1 = G − (R + B)/2`, `C2 = (R − B)/2`.
//!
//! `m_G − g` has eight carriers, `(±1/3, ±1/3)` with amplitude 2/9 and
//! `(±1/3, 0)`, `(0, ±1/3)` with 1/9: four independent copies of `C1` in
//! four directions (Bayer has one, on the diagonal Nyquist). `m_R − m_B`
//! has four, `(1/2, ±1/6)` and `(±1/6, 1/2)` with amplitude 1/3: two
//! copies of `C2` like Bayer's, but 1/6 c/px beside the horizontal and
//! vertical Nyquist instead of on it
//! (`the_tile_has_the_carriers_the_header_names`).
//!
//! # What was tried
//!
//! 1. One low-pass per copy, as the Bayer separation has it
//!    ([`tile_copies`], [`combine`]). No carrier sits at Nyquist, so a
//!    demodulated copy is complex; the chrominance is real, so after
//!    division by the carrier's coefficient the imaginary part (the
//!    quadrature) holds nothing but what leaked into the band, measured
//!    free of the chrominance ([`Weighting::Quadrature`]). A Bayer carrier
//!    is ±1 and has no quadrature. It works as a weight, but the carriers
//!    lie 0.24 c/px apart where Bayer's lie 0.5 apart, and a band narrow
//!    enough to keep the neighbours out loses the colour's detail: about
//!    9 dB behind Bayer on the Kodak set behind a lens.
//! 2. Rings and sectors around every copy, each sector measured by every
//!    copy on both sides of its carrier and averaged with the inverse of
//!    the variances their differences give. Worse than 1; taken out.
//! 3. The least-squares demultiplexer ([`Prior`]): luminance and both
//!    chrominances of the 36 frequencies the tile ties together, solved at
//!    once. It takes the chrominance of one kind out of the copies of the
//!    other, which no filter per copy can. The prior is searched on the
//!    mosaic itself ([`fit_prior`]), and several priors can be weighed
//!    against each other per pixel by how well each explains the mosaic
//!    around it ([`separate_bank`]): more or less colour, and a picture
//!    that varies along one direction only ([`Prior::oriented`]), which
//!    is what a straight edge is and what lets the colour keep its width
//!    across the edge. This is the first step.
//! 4. Choosing between the priors by the roughness of the luminance each
//!    leaves, instead of by the evidence. Worse: a prior with much colour
//!    takes luminance for colour and is rewarded for the smoother rest.
//!    Taken out.
//! 5. The second step ([`Refine`]): where the picture has two colours,
//!    every photosite measures the same scalar through its own gain, and
//!    the colour is as sharp as the mosaic. The first step's colour is
//!    band-limited, and at a hard edge of colour what it misses stands in
//!    the luminance as the tile's pattern, dots along the edge; this
//!    takes them out. Kept only where the luminance comes out smoother,
//!    which here (one candidate against the first step, not many against
//!    each other) is a test that holds.
//! 6. Under a tone curve ([`Curve`]). A curve applied photosite by
//!    photosite to the mosaic gives the mosaic of the picture under that
//!    curve, so the separation can run there and each channel be taken
//!    back. Under the sRGB curve the photon noise is nearly the same at
//!    every level, shadows and lights of one frame come closer together
//!    (one prior has to serve both), and the error is made small where it
//!    is measured and seen. Linear pictures from a camera gain about 1 dB,
//!    the Kodak pictures 2 to 5 dB (they were made under such a curve).
//!    A Bayer mosaic gains as much.
//! 7. The search for the prior from several starts ([`fit_prior`]). Little
//!    noise behind no lens explains a noisy mosaic nearly as well as the
//!    noise does, and the search from one start ended there on some
//!    frames and on some parts of a frame. The most probable of four ends
//!    is taken. On a mosaic with heavy noise this prior measures 0.5 dB
//!    below the less probable one: a prior that denies the noise lets the
//!    colour take part of it out of the luminance.
//! 8. One level per window of the search instead of one for all: a frame
//!    at ISO 3200 then gets hardly any noise and no lens. Taken out.
//! 9. A noise of its own at red, green and blue photosites, which the
//!    balance gives them. The evidence is higher and the search finds the
//!    noise more surely, but the picture is 0.1 to 0.5 dB worse and the
//!    noisier photosites stand in the luminance as a dotted grain. Taken
//!    out, and back with 12.
//! 10. The same arithmetic in less time, 170 s to 36 s on 26 million
//!     photosites. A set's system depends on the prior and the tile's
//!     size and not on the picture: it is factored once per prior
//!     ([`Ready`]) and not once per tile, and once for all the windows of
//!     the search. Half the sets are solved, the other half holds the
//!     conjugates. Four tiles go through a set side by side, and the two
//!     chrominances come back in one transform. The picture is the same
//!     but for a prior with a direction at half the sampling rate, which
//!     had told `+½` from `−½` ([`Prior::bin_power`]): one step of 255 at
//!     one value in ten thousand.
//! 11. The walls of the search ([`fit_prior`]). A dark frame at ISO 12800
//!     with most of it out of focus (DSCF4535, an X-T2) ended at three of
//!     them: both exponents at 1, and the noise at the highest it could
//!     be, the luminance's own power at 0.25 c/px. The frame has two
//!     hundred times that. What could not be noise was colour as white
//!     as noise is, beside which the picture's own slow colour counts for
//!     next to nothing: of the 8.0 % of the luminance that the mosaic has
//!     as colour in blocks of 24 px, the picture kept 1.4. The noise's
//!     wall is now where no frame has reached it ([`NOISE_TOP`]). That
//!     alone leaves the same frame with a share of 0.0001 for one colour:
//!     under so much noise the mosaic says next to nothing about the
//!     shares or about the colour's exponent, and both are held weakly
//!     to where they usually are ([`SHARES_USUAL`], [`EXPONENTS_USUAL`]).
//! 12. The noise of each colour again (9). The balance multiplies red
//!     and blue and their noise with them, and with one noise for all
//!     the search has nothing but colour for what they scatter beyond
//!     green, a `C2` that is the same at every frequency. With all else
//!     as it is now, DSCF4535 still ends with both exponents at 1, and a
//!     studio card at ISO 51200 and a dark frame at ISO 6400 with the
//!     colour at 1 and a share of 8 for `C2`. The balance is given to the
//!     search, and the power of it the noise has is searched with the
//!     rest ([`Prior::noise_rb`]). The five frames measured from ISO 4000
//!     on end between 1.1 and 1.4 and at no wall; a frame at ISO 200 ends
//!     with the power at 0, and is separated as it was. What was missing
//!     in 9: the luminance is what the colour leaves of the mosaic, so a
//!     red photosite's luminance had a red photosite's noise. What red
//!     and blue have beyond green now goes to `C2` ([`own_noise`]), and the
//!     grain is the same on every photosite: 0.6 to 1.3 dB on Kodak
//!     pictures under the noise of ISO 12800 and 51200. DSCF4535 keeps
//!     7.6 of its 8.0 %; the card had 16.6 % of the luminance as colour
//!     finer than 24 px, and has 8.6.
//! 13. What is slow in the picture held ([`separate_held`]). The
//!     demultiplexer gives back as much of a colour as its prior makes
//!     probable, and the photosites measure the slow colour themselves.
//!     Each photosite less the mean of its own colour's photosites
//!     around it is what is separated, and the three means are put back
//!     as colour, whatever the prior: on DSCF4535 with the prior at its
//!     walls that alone gives 7.6 %. A tinted zone plate measures 32.9 dB
//!     for 24.6. A grey one measures 47.5 for 34.1, and 89.8 with nothing
//!     held, the search finding that it has no colour: the means take
//!     what luminance a picture has at the carriers. The Kodak set, which
//!     has no balance and of 11 to 14 gets this and the search's holds,
//!     measures 39.85 dB for 39.81 at the pixel and 50.97 for 50.97
//!     behind a lens.
//! 14. The means in light ([`hold_means`]). A colour between its
//!     photosites scatters less than its photosites do, and a mean under
//!     the curve of 6 comes back the darker the less it scatters. Under
//!     noise the picture is green, its shadows most, whatever the prior:
//!     as published the card at ISO 51200 has red 26 % short of its
//!     photosites where it has 0.9 % of white and 4 % at 8 % of white,
//!     the card at ISO 12800 9 % and 1.5 %, the card at ISO 200 0.3 % at
//!     the most.
//!     Between its photosites each colour is lifted by what the frame
//!     itself says it lacks, one number for a colour: 7 % and 0.2 % are
//!     left at ISO 51200, 3 % and 0.3 % at ISO 12800. The number is held
//!     between nothing and what the colour's photosites themselves
//!     scatter with where the frame is flattest: in a frame with hardly
//!     any noise it is the picture's detail the blocks say, three to
//!     fifteen times that on three such frames.
//! 15. The same arithmetic in less time again, 47 s to 29 s on the 26
//!     million photosites of an X-T3, and 26 to 16, 32 to 20, 45 to 29
//!     and 46 to 29 s on four more frames of 12 to 24 million, on eight
//!     cores held at 1.8 GHz. The first step waits for memory more than
//!     for arithmetic: under each of the twenty-one priors a tile's
//!     planes were written and read several times over. Each is now
//!     written once and read once. What a batch of tiles has of the
//!     mosaic is laid out by sets, the solved half only ([`Sets`]); what
//!     sixteen sets give is gathered before it goes to the tiles' rows
//!     ([`STAGED`]), and a row is transformed back while it is at hand;
//!     a tile's columns are weighed in strips as the transform leaves
//!     them, without a plane of energy or of scores in between
//!     ([`bank_by_columns`], [`Scorer`]). `G⁻¹m` of two tiles comes back
//!     in one transform, one in the real part and one in the imaginary
//!     ([`Beside::Paired`]). With `sharp` at 20 a weight is the tenth
//!     power of a ratio of two levels, by products and without a
//!     logarithm or an exponential at a pixel ([`Weigher::Powers`]). A
//!     colour's count of photosites is the same in every period of six
//!     rows and is taken from six ([`count_on`]). The entries of a set's
//!     covariance are listed once and its lower triangle alone is filled
//!     ([`Entries`]); the search keeps the sets it counts side by side
//!     ([`Samples`]) and its four starts run at once; the second step
//!     takes eight pixels through its iteration together ([`refine_by`]).
//!     All of it gives the bits it gave, the two tiles in one transform
//!     and the whole powers excepted: 10⁻¹² of the mosaic and 3·10⁻¹⁶ of
//!     a weight where the tests measure them. Of the five frames two are
//!     the same in every value of sixteen bits. Three differ by one step
//!     at 286, 520 and 1152 values of 36, 72 and 48 million, each a
//!     level that lies exactly between two steps, half of white, a tenth
//!     of it or another odd thirtieth, where the last bit of a sum says
//!     which step it is. The prior found is the same to the
//!     bit, and the Kodak set measures what it did in every picture.
//!     On the graphics card the first step is the card's and the picture
//!     is the same in every value: 38 s to 33 s on the X-T3 frame.
//!
//! What 11 to 14 cost and bring, on Kodak pictures under the noise
//! measured on an X-T2, against the separation as it was: sharp, 35.36
//! to 35.47 dB at ISO 12800 and 26.72 to 26.13 at ISO 51200; sharp and
//! dark at ISO 12800, 35.05 to 34.75; out of focus but for a subject,
//! 35.61 to 34.91; out of focus altogether, 33.38 to 35.12, with 0.97 of
//! the slow colour kept for 0.53. The colour's error is 4 to 58 % smaller in
//! all of them. A prior at the walls counts noise as colour and takes it
//! out of the luminance (7), which measures well and is coloured speckle
//! to the eye. Without noise, 53.36 to 53.35.
//!
//! The filters are applied by FFT on tiles: a tool for finding the
//! method, not the form a release would have.

use crate::filter::{
    convolve_cols_signed_into, convolve_rows, convolve_rows_mod_into, gaussian_kernel, lowpass, reflect,
};
use crate::plane::{Plane, Rgb};
use rayon::prelude::*;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::cell::RefCell;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(feature = "gpu")]
pub mod gpu;

type C64 = Complex<f64>;

/// Colour of one photosite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    R,
    G,
    B,
}

/// The tile of every X-Trans sensor rawler reads, row-major, as the X-Pro3
/// has it at its sensor origin.
pub const FUJI: &str = "GGRGGBGGBGGRBRGRBGGGBGGRGGRGGBRBGBRG";

/// A 6×6 colour tile, `[y][x]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XTile(pub [[Color; 6]; 6]);

impl XTile {
    /// From 36 letters, row-major.
    pub fn from_name(name: &str) -> Option<Self> {
        let b = name.as_bytes();
        if b.len() != 36 {
            return None;
        }
        let mut t = [[Color::G; 6]; 6];
        for (i, c) in b.iter().enumerate() {
            t[i / 6][i % 6] = match c {
                b'R' => Color::R,
                b'G' => Color::G,
                b'B' => Color::B,
                _ => return None,
            };
        }
        Some(Self(t))
    }

    #[inline]
    pub fn color_at(&self, x: isize, y: isize) -> Color {
        self.0[y.rem_euclid(6) as usize][x.rem_euclid(6) as usize]
    }

    /// The tile seen from an origin moved by `(dx, dy)`.
    pub fn shifted(&self, dx: isize, dy: isize) -> Self {
        let mut t = [[Color::G; 6]; 6];
        for (y, row) in t.iter_mut().enumerate() {
            for (x, c) in row.iter_mut().enumerate() {
                *c = self.color_at(x as isize + dx, y as isize + dy);
            }
        }
        Self(t)
    }

    /// Whether mirroring a `w × h` frame at its edges (reflect-101)
    /// continues the tile: the first and last column and row must be
    /// symmetry lines of it.
    pub fn mirrors(&self, w: usize, h: usize) -> bool {
        let (w1, h1) = (w as isize - 1, h as isize - 1);
        (0..6).all(|y| {
            (1..6).all(|d| {
                self.color_at(-d, y) == self.color_at(d, y)
                    && self.color_at(w1 + d, y) == self.color_at(w1 - d, y)
            })
        }) && (0..6).all(|x| {
            (1..6).all(|d| {
                self.color_at(x, -d) == self.color_at(x, d)
                    && self.color_at(x, h1 + d) == self.color_at(x, h1 - d)
            })
        })
    }

    /// The modulation patterns and their Fourier coefficients.
    pub fn pattern(&self) -> Pattern {
        let mut g = 0.0;
        for row in &self.0 {
            for c in row {
                if *c == Color::G {
                    g += 1.0 / 36.0;
                }
            }
        }
        let mut pg = [[0.0; 6]; 6];
        let mut pd = [[0.0; 6]; 6];
        for y in 0..6 {
            for x in 0..6 {
                let c = self.0[y][x];
                pg[y][x] = if c == Color::G { 1.0 - g } else { -g };
                pd[y][x] = match c {
                    Color::R => 1.0,
                    Color::B => -1.0,
                    Color::G => 0.0,
                };
            }
        }
        let dft = |p: &[[f64; 6]; 6]| {
            let mut a = [[C64::new(0.0, 0.0); 6]; 6];
            for (l, row) in a.iter_mut().enumerate() {
                for (k, v) in row.iter_mut().enumerate() {
                    for (y, line) in p.iter().enumerate() {
                        for (x, value) in line.iter().enumerate() {
                            let ph = -2.0 * PI * ((k * x + l * y) % 6) as f64 / 6.0;
                            *v += C64::from_polar(value / 36.0, ph);
                        }
                    }
                }
            }
            a
        };
        Pattern { g, a1: dft(&pg), a2: dft(&pd), pg, pd }
    }
}

/// `m = L + C1·pg + C2·pd`, and the coefficients of `pg`, `pd` on the
/// carriers `(k/6, l/6)`, indexed `[l][k]`.
#[derive(Clone, Debug)]
pub struct Pattern {
    /// Share of green photosites.
    pub g: f64,
    pub pg: [[f64; 6]; 6],
    pub pd: [[f64; 6]; 6],
    pub a1: [[C64; 6]; 6],
    pub a2: [[C64; 6]; 6],
}

/// Half-amplitude cutoffs of one pass band, c/px, along and across the
/// direction named for the copy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub along: f64,
    pub across: f64,
}

/// How the copies of one chrominance are put together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weighting {
    /// By the carrier's power alone (least squares for white noise).
    Fixed,
    /// Inverse of the leak variance measured in the quadrature.
    Quadrature,
    /// Inverse of the copy's own local energy (Dubois' rule, which holds
    /// the chrominance too).
    Energy,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XParams {
    /// `C1` copies at `(±1/3, ±1/3)`: along the diagonal through the
    /// origin, across it.
    pub c1_diag: Band,
    /// `C1` copies at `(1/3, 0)`, `(0, 1/3)`: along their axis, across
    /// it. `None` leaves them out.
    pub c1_axis: Option<Band>,
    /// `C2` copies: along the Nyquist axis they lie beside, across it.
    pub c2: Band,
    /// Width of every band edge (raised cosine), c/px.
    pub transition: f64,
    /// Gaussian σ (px) of the local leak estimate.
    pub sigma: f64,
    pub weight: Weighting,
    /// Noise floor of the weights, in units of the mosaic.
    pub floor: f64,
    /// Exponent on the inverse variance.
    pub power: f64,
    /// Core size and margin of the FFT tiles, px.
    pub tile: usize,
    pub margin: usize,
    /// `Some`: the least-squares demultiplexer ([`Prior`]) instead of one
    /// band per copy.
    pub lmmse: Option<Prior>,
}

/// The spectra the least-squares demultiplexer assumes, as power against
/// frequency `f` (c/px): luminance `((f0² + f²)/(f0² + 1/16))^(−α/2)`,
/// each chrominance the same law with its own exponent and share, white
/// noise beside them, all behind a Gaussian lens.
///
/// The mosaic's spectrum at one frequency is the luminance there plus
/// every chrominance copy that falls there. The 36 frequencies that differ
/// by multiples of 1/6 are tied to one another by the tile and to nothing
/// else; with these spectra as the prior, the most probable luminance and
/// chrominance of each such set is one 36×36 solve. It is the best any
/// fixed set of filters can do for pictures with these spectra: it takes
/// every copy and both side bands of each with the weight their
/// neighbourhood allows, and it takes the chrominance of one kind out of
/// the copies of the other. It works on any 6×6 tile, a Bayer one too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prior {
    /// Exponent of the luminance power law.
    pub alpha: f64,
    /// Exponent of the chrominance power law.
    pub alpha_c: f64,
    /// Knee of both laws, c/px.
    pub f0: f64,
    /// Power of `C1` and of `C2` against the luminance's at one frequency.
    pub chroma: [f64; 2],
    /// White noise against the luminance's power at 0.25 c/px.
    pub noise: f64,
    /// Gaussian σ (px) of the lens in front of the sensor; 0 = none.
    pub lens: f64,
    /// The noise of the red and of the blue photosites against the green
    /// ones', as variances; `noise` is the green ones'. The balance
    /// multiplies red and blue and their noise with them. `[1, 1]` is one
    /// noise for all three. Given to [`fit_prior`] it is the balance, and
    /// what comes back is the power of it the mosaic is most probable
    /// with. With one noise for all, the search has nothing but colour to
    /// explain what red and blue scatter beyond green: it finds a colour
    /// that is the same at every frequency, and the picture's own colour
    /// is weighed against that.
    pub noise_rb: [f64; 2],
    /// A luminance (and chrominance) that varies along one direction
    /// only: the angle of that direction (radians, 0 = along x) and the
    /// exponent of `cos²` that holds the spectrum to it. The slow part of
    /// the picture, below 0.03 c/px, is left as it is without a direction.
    pub oriented: Option<(f64, f64)>,
}

impl Default for Prior {
    fn default() -> Self {
        Self {
            alpha: 3.0,
            alpha_c: 3.0,
            f0: 0.01,
            chroma: [0.05, 0.05],
            noise: 1e-4,
            lens: 0.0,
            noise_rb: [1.0, 1.0],
            oriented: None,
        }
    }
}

/// Frequency (c/px) from which an oriented prior holds its direction.
const ORIENTED_FROM: f64 = 0.03;

impl Prior {
    /// Luminance power and the common factor of the chrominance powers.
    fn power(&self, fu: f64, fv: f64) -> (f64, f64) {
        let r2 = fu * fu + fv * fv;
        let base = (self.f0 * self.f0 + r2) / (self.f0 * self.f0 + 0.0625);
        let lens = (-4.0 * PI * PI * self.lens * self.lens * r2).exp();
        let dir = match self.oriented {
            Some((theta, k)) if r2 > 0.0 => {
                let c = (fu * theta.cos() + fv * theta.sin()) / r2.sqrt();
                let d = (c * c).powf(k).max(1e-3);
                // The direction holds for the detail only. Below
                // `ORIENTED_FROM` the spectrum is the plain one: the level
                // of a flat area has no direction, and a prior that denies
                // the slow colour across its angle moves that level (red
                // +4.8 %, blue -3.9 % in a noisy dark patch at ISO 3200).
                let detail = r2 / (r2 + ORIENTED_FROM * ORIENTED_FROM);
                detail * d + (1.0 - detail)
            }
            _ => 1.0,
        };
        (lens * dir * base.powf(-self.alpha / 2.0), lens * dir * base.powf(-self.alpha_c / 2.0))
    }
}

impl Prior {
    /// The powers at bin `(u, v)` of a `tw × th` transform. A bin at half
    /// the sampling rate stands for `+½` and `−½` alike, which an oriented
    /// prior tells apart: it gets the mean of the two, so that the bin and
    /// its mirror agree and the estimate is a real picture.
    fn bin_power(&self, u: usize, v: usize, tw: usize, th: usize) -> (f64, f64) {
        let (fu, fv) = (bin_freq(u, tw), bin_freq(v, th));
        let p = self.power(fu, fv);
        if self.oriented.is_none() || (2 * u != tw && 2 * v != th) {
            return p;
        }
        let q = if 2 * u == tw { self.power(-fu, fv) } else { self.power(fu, -fv) };
        (0.5 * (p.0 + q.0), 0.5 * (p.1 + q.1))
    }
}

impl Default for XParams {
    fn default() -> Self {
        Self {
            c1_diag: Band { along: 0.20, across: 0.09 },
            c1_axis: None,
            c2: Band { along: 0.20, across: 0.08 },
            transition: 0.08,
            sigma: 3.0,
            weight: Weighting::Quadrature,
            floor: 1e-3,
            power: 1.0,
            tile: 960,
            margin: 48,
            lmmse: None,
        }
    }
}

/// One demodulated copy on a tile: the chrominance estimate in `re`, the
/// leak alone in `im`.
#[derive(Clone, Debug)]
pub struct Copy {
    pub name: &'static str,
    /// 1 for `C1`, 2 for `C2`.
    pub kind: u8,
    /// Magnitude of the carrier's coefficient.
    pub amp: f64,
    pub re: Plane,
    pub im: Plane,
}

struct Spec {
    name: &'static str,
    kind: u8,
    k: usize,
    l: usize,
    /// Unit vector of the band's `along` direction.
    e: (f64, f64),
    band: Band,
}

fn specs(p: &XParams) -> Vec<Spec> {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let mut v = vec![
        Spec { name: "C1 (1/3, 1/3)", kind: 1, k: 2, l: 2, e: (s, s), band: p.c1_diag },
        Spec { name: "C1 (1/3,-1/3)", kind: 1, k: 2, l: 4, e: (s, -s), band: p.c1_diag },
        Spec { name: "C2 (1/2, 1/6)", kind: 2, k: 3, l: 1, e: (1.0, 0.0), band: p.c2 },
        Spec { name: "C2 (1/6, 1/2)", kind: 2, k: 1, l: 3, e: (0.0, 1.0), band: p.c2 },
    ];
    if let Some(b) = p.c1_axis {
        v.push(Spec { name: "C1 (1/3, 0)", kind: 1, k: 2, l: 0, e: (1.0, 0.0), band: b });
        v.push(Spec { name: "C1 (0, 1/3)", kind: 1, k: 0, l: 2, e: (0.0, 1.0), band: b });
    }
    v
}

/// Raised-cosine low-pass profile: 1 below `c − t/2`, 0 above `c + t/2`.
fn profile(f: f64, c: f64, t: f64) -> f64 {
    let a = f.abs();
    let (lo, hi) = (c - t / 2.0, c + t / 2.0);
    if a <= lo {
        1.0
    } else if a >= hi {
        0.0
    } else {
        0.5 * (1.0 + (PI * (a - lo) / t).cos())
    }
}

struct Fft2 {
    w: usize,
    h: usize,
    fw: Arc<dyn Fft<f64>>,
    fh: Arc<dyn Fft<f64>>,
    iw: Arc<dyn Fft<f64>>,
    ih: Arc<dyn Fft<f64>>,
}

impl Fft2 {
    fn new(w: usize, h: usize) -> Self {
        let mut pl = FftPlanner::<f64>::new();
        Self {
            w,
            h,
            fw: pl.plan_fft_forward(w),
            fh: pl.plan_fft_forward(h),
            iw: pl.plan_fft_inverse(w),
            ih: pl.plan_fft_inverse(h),
        }
    }

    /// In place; the inverse is scaled by `1/(w·h)`.
    ///
    /// The columns go through a small buffer, [`Fft2::COLUMNS`] at a
    /// time: to turn the whole picture and turn it back costs more than
    /// the transforms between, since a tile is larger than the cache and
    /// every tile of a batch is at it at once.
    fn run(&self, buf: &mut [C64], inverse: bool) {
        let (w, h) = (self.w, self.h);
        let (fx, fy) = if inverse { (&self.iw, &self.ih) } else { (&self.fw, &self.fh) };
        // One scratch and one column buffer per thread, kept for the next
        // tile. Asking for them every column group costs as much as a few
        // butterflies, and the values that come out do not depend on it.
        thread_local! {
            static ROOM: RefCell<(Vec<C64>, Vec<C64>)> = const { RefCell::new((Vec::new(), Vec::new())) };
        }
        ROOM.with(|room| {
            let mut room = room.borrow_mut();
            let need = fx.get_inplace_scratch_len().max(fy.get_inplace_scratch_len());
            if room.0.len() < need {
                room.0.resize(need, C64::new(0.0, 0.0));
            }
            let cols_need = Self::COLUMNS * h;
            if room.1.len() < cols_need {
                room.1.resize(cols_need, C64::new(0.0, 0.0));
            }
            let (scratch, cols) = &mut *room;
            fx.process_with_scratch(buf, scratch);
            let scale = if inverse { 1.0 / (w * h) as f64 } else { 1.0 };
            for x0 in (0..w).step_by(Self::COLUMNS) {
                let n = Self::COLUMNS.min(w - x0);
                for (y, row) in buf.chunks(w).enumerate() {
                    for (j, v) in row[x0..x0 + n].iter().enumerate() {
                        cols[j * h + y] = *v;
                    }
                }
                fy.process_with_scratch(&mut cols[..n * h], scratch);
                for (y, row) in buf.chunks_mut(w).enumerate() {
                    for (j, v) in row[x0..x0 + n].iter_mut().enumerate() {
                        *v = cols[j * h + y] * scale;
                    }
                }
            }
        });
    }

    const COLUMNS: usize = 16;

    /// One row of a spectrum back along x, not scaled: what the inverse
    /// of [`Fft2::run`] does to every row before it turns to the columns.
    fn row_back(&self, row: &mut [C64]) {
        SCRATCH.with(|scratch| {
            let mut scratch = scratch.borrow_mut();
            let need = self.iw.get_inplace_scratch_len();
            if scratch.len() < need {
                scratch.resize(need, C64::new(0.0, 0.0));
            }
            self.iw.process_with_scratch(row, &mut scratch);
        });
    }

    /// The columns `x0..x0 + n` of a buffer whose rows are back
    /// ([`Fft2::row_back`]), back along y and scaled, column after column
    /// in `cols`: what the inverse of [`Fft2::run`] leaves in them. The
    /// buffer stays as it is.
    fn cols_back(&self, buf: &[C64], x0: usize, n: usize, cols: &mut [C64]) {
        let (w, h) = (self.w, self.h);
        let cols = &mut cols[..n * h];
        for (y, row) in buf.chunks(w).enumerate() {
            for (j, v) in row[x0..x0 + n].iter().enumerate() {
                cols[j * h + y] = *v;
            }
        }
        SCRATCH.with(|scratch| {
            let mut scratch = scratch.borrow_mut();
            let need = self.ih.get_inplace_scratch_len();
            if scratch.len() < need {
                scratch.resize(need, C64::new(0.0, 0.0));
            }
            self.ih.process_with_scratch(cols, &mut scratch);
        });
        let scale = 1.0 / (w * h) as f64;
        for v in cols.iter_mut() {
            *v *= scale;
        }
    }
}

thread_local! {
    /// The room a transform along one axis works in, one per thread
    /// ([`Fft2::row_back`], [`Fft2::cols_back`]).
    static SCRATCH: RefCell<Vec<C64>> = const { RefCell::new(Vec::new()) };
}

/// The copies of the `tw × th` window of `m` at `(ox, oy)`; pixels outside
/// the frame are mirrored. `tw`, `th` are multiples of 6.
fn tile_copies(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    ox: isize,
    oy: isize,
    tw: usize,
    th: usize,
) -> Vec<Copy> {
    assert!(tw.is_multiple_of(6) && th.is_multiple_of(6));
    let pat = tile.shifted(ox, oy).pattern();
    let fft = Fft2::new(tw, th);
    let mut spec = vec![C64::new(0.0, 0.0); tw * th];
    for y in 0..th {
        let row = m.row(reflect(oy + y as isize, m.height));
        for x in 0..tw {
            spec[y * tw + x] = C64::new(row[reflect(ox + x as isize, m.width)], 0.0);
        }
    }
    fft.run(&mut spec, false);
    let freq =
        |i: usize, n: usize| if i < n.div_ceil(2) { i as f64 / n as f64 } else { i as f64 / n as f64 - 1.0 };
    specs(p)
        .into_iter()
        .map(|s| {
            let a = if s.kind == 1 { pat.a1[s.l][s.k] } else { pat.a2[s.l][s.k] };
            let (sx, sy) = (s.k * tw / 6, s.l * th / 6);
            let inv = a.inv();
            let mut z = vec![C64::new(0.0, 0.0); tw * th];
            for v in 0..th {
                let fv = freq(v, th);
                let src = ((v + sy) % th) * tw;
                for u in 0..tw {
                    let fu = freq(u, tw);
                    let along = fu * s.e.0 + fv * s.e.1;
                    let across = -fu * s.e.1 + fv * s.e.0;
                    let hgain = profile(along, s.band.along, p.transition)
                        * profile(across, s.band.across, p.transition);
                    if hgain > 0.0 {
                        z[v * tw + u] = spec[src + (u + sx) % tw] * inv * hgain;
                    }
                }
            }
            fft.run(&mut z, true);
            Copy {
                name: s.name,
                kind: s.kind,
                amp: a.norm(),
                re: Plane::from_vec(tw, th, z.iter().map(|c| c.re).collect()),
                im: Plane::from_vec(tw, th, z.iter().map(|c| c.im).collect()),
            }
        })
        .collect()
}

/// The copies of one chrominance put together per pixel.
pub fn combine(copies: &[Copy], kind: u8, p: &XParams) -> Plane {
    let set: Vec<&Copy> = copies.iter().filter(|c| c.kind == kind).collect();
    let (w, h) = (set[0].re.width, set[0].re.height);
    let g = gaussian_kernel(p.sigma);
    let weights: Vec<Plane> = set
        .iter()
        .map(|c| {
            let floor = (p.floor / c.amp).powi(2);
            match p.weight {
                Weighting::Fixed => Plane::from_vec(w, h, vec![c.amp * c.amp; w * h]),
                Weighting::Quadrature | Weighting::Energy => {
                    let src = if p.weight == Weighting::Quadrature { &c.im } else { &c.re };
                    let sq = Plane::from_vec(w, h, src.data.iter().map(|v| v * v).collect());
                    let mut e = lowpass(&sq, &g);
                    e.data.iter_mut().for_each(|v| *v = (v.max(0.0) + floor).powf(-p.power));
                    e
                }
            }
        })
        .collect();
    let mut out = Plane::zeros(w, h);
    out.data.par_iter_mut().enumerate().for_each(|(i, o)| {
        let (mut num, mut den) = (0.0, 0.0);
        for (c, wt) in set.iter().zip(&weights) {
            num += wt.data[i] * c.re.data[i];
            den += wt.data[i];
        }
        *o = num / den;
    });
    out
}

/// Solve `G·y = b` for a Hermitian positive definite `G` (36×36, row-major)
/// by Cholesky; `g` and `b` are overwritten, `b` with `y`.
#[cfg(test)]
fn solve_hermitian(g: &mut [C64], b: &mut [C64], n: usize) {
    cholesky(g, n);
    for i in 0..n {
        let mut v = b[i];
        for k in 0..i {
            v -= g[i * n + k] * b[k];
        }
        b[i] = v / g[i * n + i].re;
    }
    for i in (0..n).rev() {
        let mut v = b[i];
        for k in i + 1..n {
            v -= g[k * n + i].conj() * b[k];
        }
        b[i] = v / g[i * n + i].re;
    }
}

/// The Cholesky factor of a Hermitian positive definite `G` (`n × n`,
/// row-major) in its lower triangle, in place. What [`cholesky_blocks`]
/// is held to.
#[cfg(test)]
fn cholesky(g: &mut [C64], n: usize) {
    for j in 0..n {
        let mut d = g[j * n + j].re;
        for k in 0..j {
            d -= g[j * n + k].norm_sqr();
        }
        let d = d.max(1e-300).sqrt();
        g[j * n + j] = C64::new(d, 0.0);
        for i in j + 1..n {
            let mut v = g[i * n + j];
            for k in 0..j {
                v -= g[i * n + k] * g[j * n + k].conj();
            }
            g[i * n + j] = v / d;
        }
    }
}

/// The bins of a set that its system ties to one another.
///
/// A set's 36 bins are not all tied. Its covariance has an entry between
/// two bins where a chrominance reaches both, which is where they differ
/// by the difference of two carriers of one kind, and where the noise's
/// pattern reaches from one to the other, by one carrier ([`set_matrix`]).
/// On the X-Trans tile the carriers of `C1` are even steps of a sixth in
/// both directions and those of `C2` odd ones in both: the bins fall into
/// four blocks of nine by whether their place in the set is even or odd
/// along x and along y, and where red and blue photosites do not have the
/// same noise, into two of eighteen.
///
/// Between two blocks the covariance is zero and so is its factor, and a
/// block is factored and solved by itself: the same numbers in the same
/// order, less the sums over what is nothing. Two blocks of eighteen are
/// a quarter of the factoring and half of the solving.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Blocks {
    /// The bins of each block, in rising order.
    bins: Vec<Vec<usize>>,
    /// Per bin its block, and its place in it.
    at: [(usize, usize); 36],
}

impl Blocks {
    /// The blocks of a set under `prior`, whose carriers are `nz`. Bins
    /// are counted as tied wherever [`set_matrix`] may write, whatever it
    /// writes there.
    fn of(nz: &CarrierLists, prior: &Prior) -> Blocks {
        let mut head: [usize; 36] = std::array::from_fn(|i| i);
        fn top(head: &mut [usize; 36], mut i: usize) -> usize {
            while head[i] != i {
                head[i] = head[head[i]];
                i = head[i];
            }
            i
        }
        let mut tie = |i: usize, j: usize| {
            let (a, b) = (top(&mut head, i), top(&mut head, j));
            head[a.max(b)] = a.min(b);
        };
        let reached = |b: usize, a: usize, k: usize, l: usize| ((b + l) % 6) * 6 + (a + k) % 6;
        for list in nz {
            for b in 0..6 {
                for a in 0..6 {
                    if let Some(&(k0, l0, _)) = list.first() {
                        for &(k, l, _) in list {
                            tie(reached(b, a, k0, l0), reached(b, a, k, l));
                        }
                    }
                }
            }
        }
        let [wr, wb] = prior.noise_rb;
        if wr != 1.0 || wb != 1.0 {
            let (s, d) = ((wr + wb) / 2.0 - 1.0, (wr - wb) / 2.0);
            for (list, weight) in [(&nz[0], -s), (&nz[1], d)] {
                // A weight of nothing writes nothing but zeros.
                if weight == 0.0 {
                    continue;
                }
                for &(k, l, _) in list {
                    for b in 0..6 {
                        for a in 0..6 {
                            tie(b * 6 + a, reached(b, a, k, l));
                        }
                    }
                }
            }
        }
        let mut bins: Vec<Vec<usize>> = Vec::new();
        let mut at = [(0, 0); 36];
        let mut block_of_top = [usize::MAX; 36];
        for (i, place) in at.iter_mut().enumerate() {
            let t = top(&mut head, i);
            if block_of_top[t] == usize::MAX {
                block_of_top[t] = bins.len();
                bins.push(Vec::new());
            }
            let block = block_of_top[t];
            *place = (block, bins[block].len());
            bins[block].push(i);
        }
        Blocks { bins, at }
    }

    /// All 36 bins as one block.
    #[cfg(test)]
    fn whole() -> Blocks {
        Blocks { bins: vec![(0..36).collect()], at: std::array::from_fn(|i| (0, i)) }
    }

    /// Entries of the lower triangles of all blocks: what a set's factor
    /// holds.
    fn packed(&self) -> usize {
        self.bins.iter().map(|b| b.len() * (b.len() + 1) / 2).sum()
    }

    /// The bins of `i`'s block that come before it.
    fn before(&self, i: usize) -> &[usize] {
        let (block, place) = self.at[i];
        &self.bins[block][..place]
    }
}

/// [`cholesky`] of a 36×36 `G` that has entries within `blocks` only:
/// the factor block by block, in the places and with the values the
/// whole would have. What lies between two blocks is left as it is,
/// which is zero.
fn cholesky_blocks(g: &mut [C64], blocks: &Blocks) {
    const N: usize = 36;
    for block in &blocks.bins {
        for (place, &j) in block.iter().enumerate() {
            let mut d = g[j * N + j].re;
            for &k in &block[..place] {
                d -= g[j * N + k].norm_sqr();
            }
            let d = d.max(1e-300).sqrt();
            g[j * N + j] = C64::new(d, 0.0);
            for &i in &block[place + 1..] {
                let mut v = g[i * N + j];
                for &k in &block[..place] {
                    v -= g[i * N + k] * g[j * N + k].conj();
                }
                g[i * N + j] = v / d;
            }
        }
    }
}

/// The spectrum of the `tw × th` window of `m` at `(ox, oy)`, mirrored
/// outside the frame.
fn spectrum(m: &Plane, fft: &Fft2, ox: isize, oy: isize) -> Vec<C64> {
    let (tw, th) = (fft.w, fft.h);
    let mut spec = vec![C64::new(0.0, 0.0); tw * th];
    for y in 0..th {
        let row = m.row(reflect(oy + y as isize, m.height));
        for x in 0..tw {
            spec[y * tw + x] = C64::new(row[reflect(ox + x as isize, m.width)], 0.0);
        }
    }
    fft.run(&mut spec, false);
    spec
}

/// The carriers of `C1` and of `C2`: `(k, l, coefficient)`.
type CarrierLists = [Vec<(usize, usize, C64)>; 2];

fn carrier_lists(pat: &Pattern) -> CarrierLists {
    let nonzero = |a: &[[C64; 6]; 6]| -> Vec<(usize, usize, C64)> {
        let mut v = Vec::new();
        for (l, row) in a.iter().enumerate() {
            for (k, c) in row.iter().enumerate() {
                if c.norm() > 1e-12 {
                    v.push((k, l, *c));
                }
            }
        }
        v
    };
    [nonzero(&pat.a1), nonzero(&pat.a2)]
}

/// Signed frequency of bin `i` of `n`, c/px.
fn bin_freq(i: usize, n: usize) -> f64 {
    if 2 * i <= n {
        i as f64 / n as f64
    } else {
        i as f64 / n as f64 - 1.0
    }
}

/// The mosaic's spectrum at the 36 tied bins of the set at `(u0, v0)`.
fn set_spectrum(spec: &[C64], tw: usize, th: usize, u0: usize, v0: usize, y: &mut [C64; 36]) {
    let (qw, qh) = (tw / 6, th / 6);
    for b in 0..6 {
        let row = &spec[(v0 + b * qh) * tw..];
        for a in 0..6 {
            y[b * 6 + a] = row[u0 + a * qw];
        }
    }
}

/// Where the carriers put what in a set's covariance, laid out once for
/// a tile: [`set_matrix`] then goes down two lists.
///
/// A chrominance's power at a bin reaches every pair of bins that two of
/// its carriers lead to from there, with the product of the two
/// coefficients; and the pattern of the noise's variance reaches from
/// each bin to those its carriers lead to. Only the entries on and below
/// the diagonal are listed, `i·36 + j` with `j ≤ i`: the covariance is
/// Hermitian, and its factor reads nothing above ([`cholesky_blocks`]).
/// The entries are in the order the sums over bins and carriers come to
/// them, so each entry gets the same additions in the same order as if
/// every sum were run through for every set.
struct Entries {
    /// Per chrominance and bin of a set: the entries its power there is
    /// added to, each with the product of its two carriers.
    chroma: [Vec<Vec<(usize, C64)>>; 2],
    /// Per pattern of the noise (that of `C1`'s carriers, that of
    /// `C2`'s): the entries it is added to, each with its carrier.
    noise: [Vec<(usize, C64)>; 2],
    /// `1 − g`, the share of red and blue: the mean of `pd²`, which is
    /// the sum of its carriers' powers.
    red_blue: f64,
}

impl Entries {
    fn of(nz: &CarrierLists) -> Entries {
        let reached = |b: usize, a: usize, k: usize, l: usize| ((b + l) % 6) * 6 + (a + k) % 6;
        let chroma = [0, 1].map(|kind: usize| {
            let list = &nz[kind];
            let mut bins = Vec::with_capacity(36);
            for b in 0..6 {
                for a in 0..6 {
                    let mut to = Vec::new();
                    for &(k, l, ak) in list {
                        let i = reached(b, a, k, l);
                        for &(k2, l2, ak2) in list {
                            let j = reached(b, a, k2, l2);
                            if j <= i {
                                to.push((i * 36 + j, ak * ak2.conj()));
                            }
                        }
                    }
                    bins.push(to);
                }
            }
            bins
        });
        let noise = [0, 1].map(|kind: usize| {
            let mut to = Vec::new();
            for &(k, l, ak) in &nz[kind] {
                for b in 0..6 {
                    for a in 0..6 {
                        let (i, j) = (reached(b, a, k, l), b * 6 + a);
                        if j <= i {
                            to.push((i * 36 + j, ak));
                        }
                    }
                }
            }
            to
        });
        Entries { chroma, noise, red_blue: nz[1].iter().map(|c| c.2.norm_sqr()).sum::<f64>() }
    }
}

/// The covariance of the mosaic's spectrum at the 36 tied bins of the set
/// at `(u0, v0)` under `prior`, on and below its diagonal, in `g`, and
/// nothing above; the chrominance powers in the return. It depends on
/// the prior and the tile's size, not on the picture.
fn set_matrix(
    tw: usize,
    th: usize,
    entries: &Entries,
    prior: &Prior,
    u0: usize,
    v0: usize,
    g: &mut [C64],
) -> [[f64; 36]; 2] {
    let (qw, qh) = (tw / 6, th / 6);
    let mut sl = [0.0; 36];
    let mut sc = [[0.0; 36]; 2];
    for b in 0..6 {
        for a in 0..6 {
            let i = b * 6 + a;
            let (u, v) = (u0 + a * qw, v0 + b * qh);
            let (l, c) = prior.bin_power(u, v, tw, th);
            sl[i] = l;
            sc[0][i] = c * prior.chroma[0];
            sc[1][i] = c * prior.chroma[1];
        }
    }
    g.iter_mut().for_each(|v| *v = C64::new(0.0, 0.0));
    for i in 0..36 {
        g[i * 36 + i] = C64::new(sl[i] + prior.noise, 0.0);
    }
    // Noise that is not the same on every colour: its variance is a
    // pattern of the tile, 1 on green and `noise_rb` on red and blue, and
    // the transform of that pattern ties the 36 bins as a carrier does.
    // With R and B the indicators of red and blue, `pd = R − B` and
    // `pg = 1 − g − R − B`, so the pattern `1 + (wr − 1)·R + (wb − 1)·B`
    // is `1 + (1 − g)·s − s·pg + d·pd`, s and d half the sum and half
    // the difference of what red and blue have beyond green.
    let [wr, wb] = prior.noise_rb;
    if wr != 1.0 || wb != 1.0 {
        let (s, d) = ((wr + wb) / 2.0 - 1.0, (wr - wb) / 2.0);
        for i in 0..36 {
            g[i * 36 + i] += prior.noise * entries.red_blue * s;
        }
        for (list, weight) in [(&entries.noise[0], -s), (&entries.noise[1], d)] {
            for &(at, ak) in list {
                g[at] += ak * (prior.noise * weight);
            }
        }
    }
    for (powers, bins) in sc.iter().zip(&entries.chroma) {
        for (&s, to) in powers.iter().zip(bins) {
            for &(at, pair) in to {
                g[at] += pair * s;
            }
        }
    }
    sc
}

/// The noise the red and blue photosites have beyond the green ones'
/// ([`Prior::noise_rb`]), as `C2` takes it.
///
/// The luminance is what the mosaic is beside the colour, so a
/// photosite's noise is luminance unless the colour takes it, and the
/// luminance of a red photosite would have the red one's noise, of a
/// green one the green one's: a grain with the tile's pattern in it. A
/// colour that is `+n` on a red photosite and `−n` on a blue one is `C2`
/// there, and puts `n` into that photosite's own channel alone. Of a
/// photosite's noise of variance `w·noise`, `1 − 1/√w` goes that way:
/// what is left has the variance `noise` on every photosite. The system
/// gives back `1/w` of the noise per unit of its covariance with what is
/// asked for, so the covariance asked for is `(w − √w)·noise`, on red
/// and blue each with its own `w`. A photosite with less noise than the
/// green ones gives nothing: to even the grain there would be to add
/// noise.
///
/// With `e` that covariance, the picture `e_r` on red, `−e_b` on blue
/// and nothing on green is `d·(1 − g) − d·pg + s·pd` (`s` half the sum
/// and `d` half the difference of the two), and its transform ties the
/// bins as the carriers do: `C2` gets `s` beside its own power, and `d`
/// times what the bin itself holds less what `C1` is summed from. The
/// return is `s`, `d` and `d·(1 − g)`.
fn own_noise(prior: &Prior, nz: &CarrierLists) -> [f64; 3] {
    let [er, eb] = prior.noise_rb.map(|w| prior.noise * (w - w.sqrt()).max(0.0));
    let red_blue = nz[1].iter().map(|c| c.2.norm_sqr()).sum::<f64>();
    let (s, d) = ((er + eb) / 2.0, (er - eb) / 2.0);
    [s, d, d * red_blue]
}

/// Entries of the lower triangle of a 36×36 matrix: the most a set's
/// factor holds, when all its bins are one block.
const PACKED: usize = 36 * 37 / 2;

/// A prior made ready for every tile of one size and one place in the
/// colour tile: the covariance of each set does not depend on the
/// picture, so it is factored once and not once per tile.
///
/// Half the sets are held, the rows `0..=qh/2` of them. The mosaic and
/// what is estimated from it are real pictures, so a set's bins at the
/// frequencies `−f` hold the conjugates of what its bins at `f` hold, and
/// those are the bins of the set in row `qh − v0`.
struct Ready {
    tw: usize,
    th: usize,
    nz: CarrierLists,
    entries: Entries,
    /// The bins of a set that are tied to one another under the prior.
    blocks: Blocks,
    /// Per set held, the Cholesky factor of its covariance: block after
    /// block the lower triangle, row by row ([`Blocks::packed`] entries).
    factors: Vec<C64>,
    /// Per set held, the powers of `C1` and of `C2` at its 36 bins.
    powers: Vec<[[f64; 36]; 2]>,
    /// What `C2` gets of the red and blue photosites' own noise
    /// ([`own_noise`]).
    own: [f64; 3],
    /// `log det G` per pixel of the tile.
    logdet: f64,
    /// Per chrominance and bin of a set, what it is the sum of: the bins
    /// its carriers bring it from, each with its coefficient.
    from: [Vec<(usize, C64)>; 2],
    fft: Fft2,
}

impl Ready {
    /// `tile` is the colour tile at the window's origin.
    fn new(prior: &Prior, tile: &XTile, tw: usize, th: usize) -> Ready {
        let sets = (tw / 6) * (th / 6 / 2 + 1);
        let nz = carrier_lists(&tile.pattern());
        let from = [0, 1].map(|kind| {
            let mut v = Vec::new();
            for b in 0..6 {
                for a in 0..6 {
                    v.extend(nz[kind].iter().map(|&(k, l, ak)| (((b + l) % 6) * 6 + (a + k) % 6, ak)));
                }
            }
            v
        });
        let mut ready = Ready {
            tw,
            th,
            blocks: Blocks::of(&nz, prior),
            entries: Entries::of(&nz),
            nz,
            from,
            factors: vec![C64::new(0.0, 0.0); sets * PACKED],
            powers: vec![[[0.0; 36]; 2]; sets],
            own: [0.0; 3],
            logdet: 0.0,
            fft: Fft2::new(tw, th),
        };
        ready.set(prior);
        ready
    }

    /// The same for another prior, in the room the last one had.
    fn set(&mut self, prior: &Prior) {
        let blocks = Blocks::of(&self.nz, prior);
        self.set_in(prior, blocks);
    }

    /// [`Ready::set`] with the bins tied as `blocks` has them, which may
    /// tie more of them than the prior does.
    fn set_in(&mut self, prior: &Prior, blocks: Blocks) {
        let (tw, th) = (self.tw, self.th);
        let (qw, qh) = (tw / 6, th / 6);
        self.own = own_noise(prior, &self.nz);
        self.blocks = blocks;
        let (entries, blocks) = (&self.entries, &self.blocks);
        let per = blocks.packed();
        let sets = qw * (qh / 2 + 1);
        let logdet: f64 = self.factors[..sets * per]
            .par_chunks_mut(qw * per)
            .zip(self.powers.par_chunks_mut(qw))
            .enumerate()
            .map(|(v0, (frow, prow))| {
                let mut g = vec![C64::new(0.0, 0.0); 36 * 36];
                let mut logdet = 0.0;
                for u0 in 0..qw {
                    prow[u0] = set_matrix(tw, th, entries, prior, u0, v0, &mut g);
                    cholesky_blocks(&mut g, blocks);
                    let mut packed = frow[u0 * per..(u0 + 1) * per].iter_mut();
                    for block in &blocks.bins {
                        for (place, &i) in block.iter().enumerate() {
                            // The bins first: a zip that runs out of
                            // them must not have taken an entry.
                            for (&k, to) in block[..=place].iter().zip(packed.by_ref()) {
                                *to = g[i * 36 + k];
                            }
                        }
                    }
                    for i in 0..36 {
                        logdet += 2.0 * g[i * 36 + i].re.ln();
                    }
                }
                // The row stands for its mirror as well, unless it is
                // its own.
                if mirrored(v0, qh).is_some() {
                    2.0 * logdet
                } else {
                    logdet
                }
            })
            .sum();
        self.logdet = logdet / (tw * th) as f64;
    }
}

/// The row of sets that holds the conjugates of row `v0`, of `qh` rows:
/// none for the two rows that hold their own.
fn mirrored(v0: usize, qh: usize) -> Option<usize> {
    (v0 != 0 && 2 * v0 != qh).then(|| qh - v0)
}

/// Tiles that are worked on together: each set's factor is read once for
/// all of them, and they are transformed side by side.
const AT_ONCE: usize = 8;

/// Tiles that go through a set's system side by side, each in its own
/// lane. A sum of products cannot be reordered, so one tile alone waits
/// for every addition before the next; four tiles wait together.
const LANES: usize = 4;

/// What a [`Work`] holds of `G⁻¹m` beside the two chrominances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    Nothing,
    /// A buffer for each tile, `G⁻¹m` in its real part.
    Each,
    /// A buffer for two tiles: `G⁻¹m` of the first in the real part and
    /// of the second in the imaginary part. Both are real pictures, so
    /// one transform back gives both, as it gives the two chrominances.
    Paired,
}

/// The room [`AT_ONCE`] tiles are worked on in, kept from one batch and
/// one prior to the next: a tile takes some 36 MB of it, and to ask the
/// system for that every time costs as much as the arithmetic.
struct Work {
    beside: Beside,
    /// Tiles there is room for.
    tiles: usize,
    /// Per tile the estimate `Ĉ1 + i·Ĉ2` (both are real pictures, so one
    /// transform back gives both), and after those of all tiles what
    /// [`Beside`] says.
    bufs: Vec<Vec<C64>>,
}

impl Work {
    fn new(tiles: usize, energy: bool, tw: usize, th: usize) -> Work {
        Work::with(tiles, if energy { Beside::Each } else { Beside::Nothing }, tw, th)
    }

    fn with(tiles: usize, beside: Beside, tw: usize, th: usize) -> Work {
        let tiles = tiles.min(AT_ONCE);
        let mut work = Work { beside, tiles, bufs: Vec::new() };
        work.bufs = (0..tiles + work.more(tiles)).map(|_| vec![C64::new(0.0, 0.0); tw * th]).collect();
        work
    }

    /// The buffers `tiles` tiles have beside their chrominances.
    fn more(&self, tiles: usize) -> usize {
        match self.beside {
            Beside::Nothing => 0,
            Beside::Each => tiles,
            Beside::Paired => tiles.div_ceil(2),
        }
    }

    /// The buffers a batch of `tiles` tiles writes to.
    fn used(&mut self, tiles: usize) -> Vec<&mut Vec<C64>> {
        let (room, more) = (self.tiles, self.more(tiles));
        assert!(tiles <= room, "tiles_lmmse: {tiles} tiles");
        let (chroma, beside) = self.bufs.split_at_mut(room);
        chroma[..tiles].iter_mut().chain(beside[..more].iter_mut()).collect()
    }

    /// `Ĉ1` in the real and `Ĉ2` in the imaginary part, on tile `t` of
    /// the last batch.
    fn chroma(&self, t: usize) -> &[C64] {
        &self.bufs[t]
    }

    /// The buffer that holds `G⁻¹m` of tile `t` of the last batch, and
    /// whether in its imaginary part.
    fn beside(&self, t: usize) -> (&[C64], bool) {
        match self.beside {
            Beside::Nothing => panic!("no energy was asked for"),
            Beside::Each => (&self.bufs[self.tiles + t], false),
            Beside::Paired => (&self.bufs[self.tiles + t / 2], t % 2 == 1),
        }
    }

    /// `m·(G⁻¹m)` on tile `t` of the last batch, whose window of `m` is at
    /// `(ox, oy)`: how improbable the mosaic is at each pixel under the
    /// prior, before the prior's level is set. Into `out`, `tw` wide.
    fn energy(&self, t: usize, m: &Plane, (ox, oy): (isize, isize), tw: usize, out: &mut [f64]) {
        assert!(self.beside == Beside::Each, "no energy of its own was asked for");
        let (z, _) = self.beside(t);
        for (y, (orow, zrow)) in out.chunks_mut(tw).zip(z.chunks(tw)).enumerate() {
            let row = m.row(reflect(oy + y as isize, m.height));
            for (x, (o, v)) in orow.iter_mut().zip(zrow).enumerate() {
                *o = v.re * row[reflect(ox + x as isize, m.width)];
            }
        }
    }
}

/// Tiles transformed at once. Eight at a time kept the cache, and the
/// values do not depend on the count.
const FFT_AT_ONCE: usize = 8;

/// The spectra of the windows of `m` at `at`.
fn spectra(m: &Plane, fft: &Fft2, at: &[(isize, isize)]) -> Vec<Vec<C64>> {
    let mut out = vec![Vec::new(); at.len()];
    for (src, dst) in at.chunks(FFT_AT_ONCE).zip(out.chunks_mut(FFT_AT_ONCE)) {
        dst.par_iter_mut().zip(src).for_each(|(slot, &(ox, oy))| {
            *slot = spectrum(m, fft, ox, oy);
        });
    }
    out
}

/// The numbers a set has for the tiles of one group: 36 real parts and
/// 36 imaginary parts, each [`LANES`] wide.
const SET: usize = 2 * 36 * LANES;

/// The spectra of no more than [`AT_ONCE`] tiles, laid down as the sets
/// are solved: row of sets after row of sets (the half that is held, see
/// [`Ready`]), in each row group after group of [`LANES`] tiles, in each
/// group set after set, and of a set the 36 real parts and then the 36
/// imaginary parts, a tile to a lane.
///
/// A set's 36 bins lie in six rows of a tile's spectrum, a sixth of the
/// tile apart, and four tiles' are in four places: 144 places in memory
/// for one set, every one of them fetched for every prior. Here they
/// are one run, in half the room.
struct Sets {
    tiles: usize,
    bins: Vec<f64>,
}

impl Sets {
    fn of(specs: &[Vec<C64>], tw: usize, th: usize) -> Sets {
        let (qw, qh) = (tw / 6, th / 6);
        let groups = specs.len().div_ceil(LANES);
        let mut bins = vec![0.0; (qh / 2 + 1) * groups * qw * SET];
        if !bins.is_empty() {
            bins.par_chunks_mut(groups * qw * SET).enumerate().for_each(|(v0, row)| {
                for (specs, group) in specs.chunks(LANES).zip(row.chunks_mut(qw * SET)) {
                    for (t, spec) in specs.iter().enumerate() {
                        for b in 0..6 {
                            let from = &spec[(v0 + b * qh) * tw..][..tw];
                            for a in 0..6 {
                                let i = (b * 6 + a) * LANES + t;
                                for (set, v) in group.chunks_mut(SET).zip(&from[a * qw..][..qw]) {
                                    (set[i], set[36 * LANES + i]) = (v.re, v.im);
                                }
                            }
                        }
                    }
                }
            });
        }
        Sets { tiles: specs.len(), bins }
    }
}

/// The least-squares demultiplexer on no more than [`AT_ONCE`] windows
/// of the mosaic, whose spectra are `specs`. The estimates are left in
/// `work`.
fn tiles_lmmse(r: &Ready, specs: &[Vec<C64>], work: &mut Work) {
    sets_lmmse(r, &Sets::of(specs, r.tw, r.th), work);
}

/// [`tiles_lmmse`] on spectra that are laid out set by set already:
/// under the next prior they are the same.
fn sets_lmmse(r: &Ready, sets: &Sets, work: &mut Work) {
    solve_tiles(r, sets, work, false);
    for chunk in work.used(sets.tiles).chunks_mut(FFT_AT_ONCE) {
        chunk.par_iter_mut().for_each(|z| r.fft.run(z, true));
    }
}

/// Sets that are solved before what they give is laid into the tiles'
/// rows ([`solve_tiles`]).
const STAGED: usize = 16;

/// The numbers a set leaves per bin for the tiles of one group: `Ĉ1`,
/// `Ĉ2` and `G⁻¹m`, real and imaginary part of each [`LANES`] wide.
const LEFT: usize = 6 * LANES;

/// The systems of [`tiles_lmmse`] solved, and the spectra of the
/// estimates left in `work`: as they are, or with `rows_back` each row
/// already back along x ([`Fft2::row_back`]).
///
/// A set has a bin in six rows of a tile, and in six more the bins of
/// the set that holds its conjugates; with two buffers a tile and four
/// tiles side by side that is 576 places in memory, a sixth of a tile
/// apart, which is a distance the processor's cache keeps in the same
/// few of its lines. Written one number at a time each of them is
/// fetched and put away again for every set. So [`STAGED`] sets are
/// solved into a small room, and from there each of the 576 places gets
/// its sixteen numbers in one run.
///
/// A row of sets fills twelve rows of every buffer and no other row of
/// sets writes to them: with `rows_back` they are transformed as soon
/// as a group of tiles has them, and are not fetched for it in a pass
/// over the whole buffer.
fn solve_tiles(r: &Ready, sets: &Sets, work: &mut Work, rows_back: bool) {
    let (tw, th) = (r.tw, r.th);
    let (qw, qh) = (tw / 6, th / 6);
    let packed = r.blocks.packed();
    let beside = work.beside;
    let groups = sets.tiles.div_ceil(LANES);
    // A row of sets fills six rows of bins in every buffer: `sixes[v0]`
    // holds them, group after group of tiles, and of a group first the
    // buffers of the chrominances and then those beside them.
    let mut sixes: Vec<Vec<&mut [C64]>> = (0..qh).map(|_| Vec::new()).collect();
    let more = work.more(sets.tiles);
    let mut bufs: Vec<Option<&mut Vec<C64>>> = work.used(sets.tiles).into_iter().map(Some).collect();
    // The buffers beside a full group's chrominances.
    let full = more.min(if beside == Beside::Paired { LANES / 2 } else { LANES });
    for group in 0..groups {
        let tiles = group * LANES..sets.tiles.min((group + 1) * LANES);
        let besides = (group * full..more.min((group + 1) * full)).map(|i| sets.tiles + i);
        for i in tiles.chain(besides) {
            let buf = bufs[i].take().expect("each buffer once");
            for (y, row) in buf.chunks_mut(tw).enumerate() {
                sixes[y % qh].push(row);
            }
        }
    }
    // A row of sets fills its mirror's rows of bins as well.
    type Rows<'a> = Vec<&'a mut [C64]>;
    let mut sixes: Vec<Option<Rows>> = sixes.into_iter().map(Some).collect();
    let halves: Vec<(Rows, Option<Rows>)> = (0..qh / 2 + 1)
        .map(|v0| {
            let own = sixes[v0].take().expect("each row once");
            (own, mirrored(v0, qh).map(|v| sixes[v].take().expect("each row once")))
        })
        .collect();
    halves.into_par_iter().enumerate().for_each_init(
        || vec![0.0; 36 * STAGED * LEFT],
        |stage, (v0, (mut six, mut mirror))| {
            let row = &sets.bins[v0 * groups * qw * SET..][..groups * qw * SET];
            for (group, (bins, out)) in
                row.chunks(qw * SET).zip(six.chunks_mut(6 * (LANES + full))).enumerate()
            {
                let mut mirror = mirror.as_mut().map(|m| &mut m[group * 6 * (LANES + full)..][..out.len()]);
                // The group's tiles, whose chrominances have the first
                // rows; the rows after them are `beside`'s.
                let tiles = LANES.min(sets.tiles - group * LANES);
                let (out, out_beside) = out.split_at_mut(6 * tiles);
                for first in (0..qw).step_by(STAGED) {
                    let n = STAGED.min(qw - first);
                    for s in 0..n {
                        let u0 = first + s;
                        let set = v0 * qw + u0;
                        let l = &r.factors[set * packed..(set + 1) * packed];
                        let sc = &r.powers[set];
                        // The set's 36 bins, real and imaginary parts, a
                        // tile to a lane.
                        let (mut yr, mut yi) = ([[0.0; LANES]; 36], [[0.0; LANES]; 36]);
                        let (re, im) = bins[u0 * SET..(u0 + 1) * SET].split_at(36 * LANES);
                        for i in 0..36 {
                            yr[i].copy_from_slice(&re[i * LANES..(i + 1) * LANES]);
                            yi[i].copy_from_slice(&im[i * LANES..(i + 1) * LANES]);
                        }
                        // L·z = y, row by row, each block by itself.
                        let mut at = 0;
                        for block in &r.blocks.bins {
                            for (place, &i) in block.iter().enumerate() {
                                let row = &l[at..at + place + 1];
                                let (mut vr, mut vi) = (yr[i], yi[i]);
                                for (c, &k) in row[..place].iter().zip(block) {
                                    let (br, bi) = (&yr[k], &yi[k]);
                                    for t in 0..LANES {
                                        vr[t] -= c.re * br[t] - c.im * bi[t];
                                        vi[t] -= c.re * bi[t] + c.im * br[t];
                                    }
                                }
                                let d = row[place].re;
                                for t in 0..LANES {
                                    (yr[i][t], yi[i][t]) = (vr[t] / d, vi[t] / d);
                                }
                                at += place + 1;
                            }
                        }
                        // Lᴴ·x = z, from the last unknown of each block up.
                        for block in r.blocks.bins.iter().rev() {
                            for (place, &i) in block.iter().enumerate().rev() {
                                at -= place + 1;
                                let row = &l[at..at + place + 1];
                                let d = row[place].re;
                                let (mut xr, mut xi) = (yr[i], yi[i]);
                                for t in 0..LANES {
                                    (xr[t], xi[t]) = (xr[t] / d, xi[t] / d);
                                }
                                (yr[i], yi[i]) = (xr, xi);
                                for (c, &k) in row[..place].iter().zip(block) {
                                    let (br, bi) = (&mut yr[k], &mut yi[k]);
                                    for t in 0..LANES {
                                        br[t] -= c.re * xr[t] + c.im * xi[t];
                                        bi[t] -= c.re * xi[t] - c.im * xr[t];
                                    }
                                }
                            }
                        }
                        // The chrominances: each bin from the bins its
                        // carriers bring it from.
                        for bin in 0..36 {
                            let mut c = [[[0.0; LANES]; 2]; 2];
                            for (kind, from) in r.from.iter().enumerate() {
                                let n = from.len() / 36;
                                let [cr, ci] = &mut c[kind];
                                for &(i, ak) in &from[bin * n..(bin + 1) * n] {
                                    let (br, bi) = (&yr[i], &yi[i]);
                                    for t in 0..LANES {
                                        cr[t] += ak.re * br[t] + ak.im * bi[t];
                                        ci[t] += ak.re * bi[t] - ak.im * br[t];
                                    }
                                }
                            }
                            // Each sum times its power; `C2` with the red
                            // and blue photosites' own noise.
                            let (s1, s2) = (sc[0][bin], sc[1][bin] + r.own[0]);
                            for t in 0..LANES {
                                let (ar, ai) = (c[0][0][t], c[0][1][t]);
                                (c[0][0][t], c[0][1][t]) = (ar * s1, ai * s1);
                                c[1][0][t] = c[1][0][t] * s2 - r.own[1] * ar + r.own[2] * yr[bin][t];
                                c[1][1][t] = c[1][1][t] * s2 - r.own[1] * ai + r.own[2] * yi[bin][t];
                            }
                            let left = &mut stage[(bin * STAGED + s) * LEFT..][..LEFT];
                            for (to, from) in left
                                .chunks_mut(LANES)
                                .zip([c[0][0], c[0][1], c[1][0], c[1][1], yr[bin], yi[bin]])
                            {
                                to.copy_from_slice(&from);
                            }
                        }
                    }
                    // What the sets left, into the tiles' rows: a run
                    // of each bin's numbers per tile and buffer. At `−f`
                    // the conjugates: of `Ĉ1` and of `Ĉ2` each, not of
                    // the two packed, and so of two tiles' `G⁻¹m`.
                    for b in 0..6 {
                        for a in 0..6 {
                            let left = &stage[(b * 6 + a) * STAGED * LEFT..][..n * LEFT];
                            let x0 = first + a * qw;
                            let there = |s: usize| (tw - (x0 + s)) % tw;
                            for (t, out) in out.chunks_mut(6).enumerate() {
                                for (o, v) in out[b][x0..x0 + n].iter_mut().zip(left.chunks(LEFT)) {
                                    *o = C64::new(v[t] - v[3 * LANES + t], v[LANES + t] + v[2 * LANES + t]);
                                }
                            }
                            if let Some(mirror) = &mut mirror {
                                for (t, out) in mirror[..6 * tiles].chunks_mut(6).enumerate() {
                                    for (s, v) in left.chunks(LEFT).enumerate() {
                                        out[5 - b][there(s)] = C64::new(
                                            v[t] + v[3 * LANES + t],
                                            v[2 * LANES + t] - v[LANES + t],
                                        );
                                    }
                                }
                            }
                            let (zr, zi) = (4 * LANES, 5 * LANES);
                            match beside {
                                Beside::Nothing => {}
                                Beside::Each => {
                                    for (t, out) in out_beside.chunks_mut(6).enumerate() {
                                        for (o, v) in out[b][x0..x0 + n].iter_mut().zip(left.chunks(LEFT)) {
                                            *o = C64::new(v[zr + t], v[zi + t]);
                                        }
                                    }
                                    if let Some(mirror) = &mut mirror {
                                        for (t, out) in mirror[6 * tiles..].chunks_mut(6).enumerate() {
                                            for (s, v) in left.chunks(LEFT).enumerate() {
                                                out[5 - b][there(s)] = C64::new(v[zr + t], -v[zi + t]);
                                            }
                                        }
                                    }
                                }
                                // Two tiles to a buffer; a tile without
                                // a second has nothing but zeros there.
                                Beside::Paired => {
                                    for (pair, out) in out_beside.chunks_mut(6).enumerate() {
                                        let (t, u) = (2 * pair, 2 * pair + 1);
                                        for (o, v) in out[b][x0..x0 + n].iter_mut().zip(left.chunks(LEFT)) {
                                            *o = C64::new(v[zr + t] - v[zi + u], v[zi + t] + v[zr + u]);
                                        }
                                    }
                                    if let Some(mirror) = &mut mirror {
                                        for (pair, out) in mirror[6 * tiles..].chunks_mut(6).enumerate() {
                                            let (t, u) = (2 * pair, 2 * pair + 1);
                                            for (s, v) in left.chunks(LEFT).enumerate() {
                                                out[5 - b][there(s)] =
                                                    C64::new(v[zr + t] + v[zi + u], v[zr + u] - v[zi + t]);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if rows_back {
                    let own = out.iter_mut().chain(out_beside.iter_mut());
                    for row in own.chain(mirror.iter_mut().flat_map(|m| m.iter_mut())) {
                        r.fft.row_back(row);
                    }
                }
            }
        },
    );
}

/// The windows of the frame [`fit_prior`] looks at: of their spectra the
/// sets that are counted, every `stride`-th in each direction, and the
/// carriers, which are the same in all of them.
///
/// A set's 36 bins lie all over a window's spectrum, and the search
/// asks for the same sets some thousand times: they are taken out once
/// and kept side by side.
struct Samples {
    tw: usize,
    th: usize,
    stride: usize,
    /// The windows looked at.
    windows: usize,
    nz: CarrierLists,
    entries: Entries,
    /// The rows of sets that are counted, and how often each. A row of
    /// sets and its mirror hold conjugate spectra under conjugate
    /// covariances (see [`Ready`]), which count the same: where the
    /// stride takes both, one is counted twice.
    rows: Vec<(usize, f64)>,
    /// Per row of `rows`, the sets of the row that the stride takes,
    /// and of each set its bins in every window.
    bins: Vec<Vec<[C64; 36]>>,
}

impl Samples {
    fn of(specs: &[Vec<C64>], tw: usize, th: usize, nz: CarrierLists, stride: usize) -> Samples {
        let (qw, qh) = (tw / 6, th / 6);
        let both = qw.is_multiple_of(stride) && qh.is_multiple_of(stride);
        let rows: Vec<(usize, f64)> = (0..qh)
            .step_by(stride)
            .filter_map(|v0| match mirrored(v0, qh) {
                Some(v) if both => (v0 < v).then_some((v0, 2.0)),
                _ => Some((v0, 1.0)),
            })
            .collect();
        let bins = rows
            .iter()
            .map(|&(v0, _)| {
                let mut row = Vec::new();
                for u0 in (0..qw).step_by(stride) {
                    for spec in specs {
                        let mut y = [C64::new(0.0, 0.0); 36];
                        set_spectrum(spec, tw, th, u0, v0, &mut y);
                        row.push(y);
                    }
                }
                row
            })
            .collect();
        Samples { tw, th, stride, windows: specs.len(), entries: Entries::of(&nz), nz, rows, bins }
    }
}

/// How probable the samples are under `prior` (Whittle's likelihood of
/// the mosaic's spectrum, the overall level left free): larger is better.
///
/// A set's covariance is the same in every window, so it is built and
/// factored once for all of them.
fn evidence(samples: &Samples, prior: &Prior) -> f64 {
    let (tw, th, windows) = (samples.tw, samples.th, samples.windows);
    let qw = tw / 6;
    let blocks = Blocks::of(&samples.nz, prior);
    let (q, d, n) = samples
        .rows
        .par_iter()
        .zip(&samples.bins)
        .map(|(&(v0, times), bins)| {
            let mut g = vec![C64::new(0.0, 0.0); 36 * 36];
            let (mut q, mut d, mut n) = (0.0, 0.0, 0.0);
            for (u0, set) in (0..qw).step_by(samples.stride).zip(bins.chunks(windows.max(1))) {
                if u0 == 0 && v0 == 0 {
                    continue;
                }
                set_matrix(tw, th, &samples.entries, prior, u0, v0, &mut g);
                cholesky_blocks(&mut g, &blocks);
                let logdet: f64 = (0..36).map(|i| 2.0 * g[i * 36 + i].re.ln()).sum();
                // |L⁻¹y|² in each window.
                for window in set {
                    let mut y = *window;
                    for i in 0..36 {
                        let mut v = y[i];
                        for &k in blocks.before(i) {
                            v -= g[i * 36 + k] * y[k];
                        }
                        y[i] = v / g[i * 36 + i].re;
                        q += y[i].norm_sqr();
                    }
                }
                d += logdet * windows as f64;
                n += (36 * windows) as f64;
            }
            (times * q, times * d, times * n)
        })
        .reduce(|| (0.0, 0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
    -(n * (q / n).ln() + d) / n
}

/// The highest noise the search may find, as the log of [`Prior::noise`].
/// It was 0, the luminance's own power at 0.25 c/px: the frames measured
/// from ISO 4000 on have more (0.6 to 2.0), and the search stood at that
/// wall and called the rest colour. The noisiest frame measured (ISO
/// 12800, dark, nearly all of it out of focus) ends at 5.4. The noise is
/// counted against a power the luminance may hardly have: Kodak pictures
/// far out of focus under the noise of ISO 12800 end here, with the
/// luminance falling with f⁴, and with 12 allowed at 11.9 and 11.2 with
/// f⁵ and more, and the pictures are the same (35.33 and 35.33 dB, 34.31
/// and 34.30).
const NOISE_TOP: f64 = 8.0;

/// Usual logs of the two colour shares (a studio frame at ISO 200 has
/// −3.7 and −2.1; the medians over 55 frames, 37 cameras among them, were
/// −3.3 and −2.0 with the noise free to be found), and the weight of the
/// squared distance from there in what the search minimises. Where the noise is far above the colour's detail
/// the mosaic says next to nothing about the shares: ends a thousandth
/// apart in the evidence have shares of 0.2 and of 0.0001, and under
/// the second the colour's detail goes. At this weight a share ten times
/// off the usual costs 0.0016, and such a frame ends at the usual
/// shares. Of the 55 frames 45 kept both shares within a factor of 1.4
/// and 49 within a factor of 2.
const SHARES_USUAL: [f64; 2] = [-3.8, -2.2];
const SHARES_HOLD: f64 = 3e-4;

/// What the colour's exponent usually is beside the luminance's (the
/// median of the difference over the 55 frames was −0.7, all between
/// −1.5 and +0.9), and the weight of the squared distance from there in
/// what the search minimises. Both laws are 1 at 0.25 c/px and the
/// shares are taken there: a colour that falls with f¹ beside a
/// luminance that falls with f⁴ has at 0.005 c/px eight millionths of
/// the share it has at 0.25 c/px, which is no slow colour at all. Under
/// heavy noise the mosaic says little about the colour's exponent, and
/// a search that has run to the wall at 1 finds nothing there that
/// leads it back: on a dark frame at ISO 12800 (DSCF4535) two of the
/// four starts ended with the luminance near 4 and the colour at 1.00
/// and 1.16, the evidence 0.001 below the end taken, and the picture
/// under such an end has its colour washed out. With the hold the four
/// end with the colour at 3.4, 3.4, 2.4 and 1.0, the last 0.034 below
/// the end taken.
const EXPONENTS_USUAL: f64 = -0.7;
const EXPONENTS_HOLD: f64 = 3e-4;

/// Rounds of the search from one start, at most. Of the 48 starts of
/// twelve frames 23 had not settled after 220, 6 after 400 and none after
/// 700, and the end taken after 400 was that after 700 on all twelve.
const ROUNDS: usize = 400;

/// The prior under which the mosaic itself is most probable, searched
/// from `start` (Nelder–Mead over the two exponents, the two chrominance
/// shares, the noise and the lens) and from three more starts with more
/// noise, a wider lens and both. Up to nine windows of the frame are
/// looked at, every `stride`-th set of each.
///
/// `start.noise_rb` is what the balance has multiplied red and blue by,
/// and the power of it their noise has is searched with the rest, from 0
/// to 2. Photon noise has the power 1: a photosite that got half the
/// light and is doubled has twice the variance at the same level. Noise
/// that does not depend on the light has 2. And where what the prior
/// calls noise is the picture's own finest detail, in a frame at ISO 200,
/// the mosaic is most probable with 0: one noise for all, as before.
/// Twelve frames, searched with the power held at 0, ½, 1, 1½ and 2:
/// eight were most probable at 1 or 1½, the five at ISO 4000 and more
/// among them, and four at 0, a studio frame at ISO 200 among them.
/// Searched, those five end between 1.1 and 1.4. Of 49 frames 10 end
/// at 0 and 14 at 2, as high as it is searched: the 14 have a noise
/// below 0.09, where those five have 1.8 to 214.
///
/// The shares and the colour's exponent are held weakly to where they
/// usually are ([`SHARES_USUAL`], [`EXPONENTS_USUAL`]): what decides
/// where the mosaic does not.
pub fn fit_prior(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    start: Prior,
    stride: usize,
    free: [bool; 6],
) -> Prior {
    let (w, h) = (m.width, m.height);
    let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
    let (tw, th) = (up6(sx + 2 * p.margin), up6(sy + 2 * p.margin));
    let mg = p.margin as isize;
    let pick = |n: usize, s: usize| -> Vec<usize> {
        let all: Vec<usize> = (0..n).step_by(s).collect();
        match all.len() {
            0..=3 => all,
            k => vec![all[0], all[k / 2], all[k - 1]],
        }
    };
    assert!(sx % 6 == 0 && sy % 6 == 0, "the tiles' step must be a multiple of 6");
    let at: Vec<(isize, isize)> = pick(h, sy)
        .into_iter()
        .flat_map(|y0| pick(w, sx).into_iter().map(move |x0| (x0 as isize - mg, y0 as isize - mg)))
        .collect();
    let nz = carrier_lists(&tile.shifted(-mg, -mg).pattern());
    let samples = Samples::of(&spectra(m, &Fft2::new(tw, th), &at), tw, th, nz, stride);
    let x0 = [
        start.alpha,
        start.alpha_c,
        start.chroma[0].ln(),
        start.chroma[1].ln(),
        start.noise.ln(),
        start.lens,
        1.0,
    ];
    // The search runs over the free ones only; `z` holds them in order.
    // The power of the balance is one of them where there is a balance.
    let power = start.noise_rb != [1.0, 1.0];
    let dims: Vec<usize> = (0..6).filter(|i| free[*i]).chain(power.then_some(6)).collect();
    let nd = dims.len();
    if nd == 0 {
        return start;
    }
    let full = |z: &[f64]| {
        let mut x = x0;
        for (v, i) in z.iter().zip(&dims) {
            x[*i] = *v;
        }
        x
    };
    let to_prior = |z: &[f64]| {
        let x = full(z);
        Prior {
            alpha: x[0].clamp(1.0, 8.0),
            alpha_c: x[1].clamp(1.0, 8.0),
            chroma: [x[2].clamp(-14.0, 5.0).exp(), x[3].clamp(-14.0, 5.0).exp()],
            noise: x[4].clamp(-25.0, NOISE_TOP).exp(),
            lens: x[5].abs().min(4.0),
            noise_rb: start.noise_rb.map(|w| w.powf(x[6].clamp(0.0, 2.0))),
            ..start
        }
    };
    let cost = |z: &[f64]| {
        let x = full(z);
        let off = |i: usize| x[2 + i].clamp(-14.0, 5.0) - SHARES_USUAL[i];
        let between = x[1].clamp(1.0, 8.0) - x[0].clamp(1.0, 8.0) - EXPONENTS_USUAL;
        -evidence(&samples, &to_prior(z))
            + SHARES_HOLD * (off(0) * off(0) + off(1) * off(1))
            + EXPONENTS_HOLD * between * between
    };
    let steps = [0.6, 0.6, 1.0, 1.0, 2.0, 0.35, 0.5];
    let z_start: Vec<f64> = dims.iter().map(|i| x0[*i]).collect();
    // The search has more than one valley: little noise behind no lens
    // explains a noisy mosaic nearly as well as the noise does. It is
    // run from several starts, and the most probable end is taken. The
    // starts run side by side: one alone has fewer rows of sets to count
    // at a time than there are threads, and each goes its own way.
    let starts = [(0.0, 0.0), (6.0, 0.0), (0.0, 0.5), (6.0, 0.5)];
    let from = |(more_noise, more_lens): (f64, f64)| -> (Vec<f64>, f64) {
        let mut z0 = z_start.clone();
        for (v, i) in z0.iter_mut().zip(&dims) {
            match *i {
                4 => *v += more_noise,
                5 => *v += more_lens,
                _ => {}
            }
        }
        let mut simplex: Vec<(Vec<f64>, f64)> = vec![(z0.clone(), cost(&z0))];
        for (k, i) in dims.iter().enumerate() {
            let mut z = z0.clone();
            z[k] += steps[*i];
            let c = cost(&z);
            simplex.push((z, c));
        }
        for _ in 0..ROUNDS {
            simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
            if simplex[nd].1 - simplex[0].1 < 2e-6 {
                break;
            }
            let mut centre = vec![0.0; nd];
            for (z, _) in &simplex[..nd] {
                for (c, v) in centre.iter_mut().zip(z) {
                    *c += v / nd as f64;
                }
            }
            let worst = simplex[nd].clone();
            let along = |t: f64| -> (Vec<f64>, f64) {
                let z: Vec<f64> = centre.iter().zip(&worst.0).map(|(c, v)| c + t * (v - c)).collect();
                let c = cost(&z);
                (z, c)
            };
            let reflected = along(-1.0);
            if reflected.1 < simplex[0].1 {
                let expanded = along(-2.0);
                simplex[nd] = if expanded.1 < reflected.1 { expanded } else { reflected };
            } else if nd > 1 && reflected.1 < simplex[nd - 1].1 {
                simplex[nd] = reflected;
            } else {
                let contracted = along(if reflected.1 < worst.1 { -0.5 } else { 0.5 });
                if contracted.1 < worst.1.min(reflected.1) {
                    simplex[nd] = contracted;
                } else {
                    let best = simplex[0].0.clone();
                    for v in simplex.iter_mut().skip(1) {
                        for (x, b) in v.0.iter_mut().zip(&best) {
                            *x = b + 0.5 * (*x - b);
                        }
                        v.1 = cost(&v.0);
                    }
                }
            }
        }
        simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
        simplex.swap_remove(0)
    };
    let mut ends: Vec<(Vec<f64>, f64)> = starts.into_par_iter().map(from).collect();
    ends.sort_by(|a, b| a.1.total_cmp(&b.1));
    to_prior(&ends[0].0)
}

/// A tone curve to separate under: applied to every photosite of the
/// mosaic it gives the mosaic of the picture under that curve, and the
/// separation's channels are taken back one by one
/// ([`XSeparation::mapped`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    /// None: the mosaic as it is.
    Linear,
    /// The square root, odd about zero: photon noise the same at every
    /// level, but endlessly steep at black.
    Root,
    /// The sRGB curve, its straight foot continued below zero and its
    /// power above one.
    Srgb,
}

impl Curve {
    /// `linear`, `root` or `srgb`.
    pub fn from_name(name: &str) -> Option<Curve> {
        match name {
            "linear" => Some(Curve::Linear),
            "root" => Some(Curve::Root),
            "srgb" => Some(Curve::Srgb),
            _ => None,
        }
    }

    /// From light to the curve.
    pub fn to(self, v: f64) -> f64 {
        match self {
            Curve::Linear => v,
            Curve::Root => v.signum() * v.abs().sqrt(),
            Curve::Srgb if v <= 0.003_130_8 => 12.92 * v,
            Curve::Srgb => 1.055 * v.powf(1.0 / 2.4) - 0.055,
        }
    }

    /// From the curve back to light.
    pub fn back(self, v: f64) -> f64 {
        match self {
            Curve::Linear => v,
            Curve::Root => v.signum() * v * v,
            Curve::Srgb if v <= 0.04045 => v / 12.92,
            Curve::Srgb => ((v + 0.055) / 1.055).powf(2.4),
        }
    }

    /// The mosaic under the curve.
    pub fn mosaic(self, m: &Plane) -> Plane {
        Plane::from_vec(m.width, m.height, m.data.par_iter().map(|v| self.to(*v)).collect())
    }
}

/// Luminance and the two chrominances of an X-Trans mosaic.
#[derive(Clone, Debug)]
pub struct XSeparation {
    /// `g·G + (1 − g)·(R + B)/2`, full resolution.
    pub lum: Plane,
    /// `G − (R + B)/2`, band-limited.
    pub c1: Plane,
    /// `(R − B)/2`, band-limited.
    pub c2: Plane,
    /// Share of green photosites (5/9).
    pub g: f64,
}

impl XSeparation {
    /// The same picture with each of its three channels passed through
    /// `f`: back from a tone curve the mosaic was separated under.
    pub fn mapped(&self, f: impl Fn(f64) -> f64 + Sync) -> XSeparation {
        let rgb = self.rgb();
        let (w, h, g) = (self.lum.width, self.lum.height, self.g);
        let n = self.lum.data.len();
        let px: Vec<[f64; 3]> =
            (0..n).into_par_iter().map(|i| [f(rgb.r.data[i]), f(rgb.g.data[i]), f(rgb.b.data[i])]).collect();
        let plane =
            |of: &(dyn Fn(&[f64; 3]) -> f64 + Sync)| Plane::from_vec(w, h, px.par_iter().map(of).collect());
        XSeparation {
            lum: plane(&|c| g * c[1] + (1.0 - g) * (c[0] + c[2]) / 2.0),
            c1: plane(&|c| c[1] - (c[0] + c[2]) / 2.0),
            c2: plane(&|c| (c[0] - c[2]) / 2.0),
            g,
        }
    }

    /// The three channels: the luminance plus the band-limited colour.
    pub fn rgb(&self) -> Rgb {
        let n = self.lum.data.len();
        let (w, h) = (self.lum.width, self.lum.height);
        let ch = |k1: f64, k2: f64| {
            Plane::from_vec(
                w,
                h,
                (0..n)
                    .into_par_iter()
                    .map(|i| self.lum.data[i] + k1 * self.c1.data[i] + k2 * self.c2.data[i])
                    .collect(),
            )
        };
        Rgb { r: ch(-self.g, 1.0), g: ch(1.0 - self.g, 0.0), b: ch(-self.g, -1.0) }
    }

    /// `w_R·R + w_G·G + w_B·B` of those channels (weights summing to one).
    pub fn mix(&self, w: [f64; 3]) -> Plane {
        let k1 = -self.g * (w[0] + w[2]) + (1.0 - self.g) * w[1];
        let k2 = w[0] - w[2];
        let n = self.lum.data.len();
        Plane::from_vec(
            self.lum.width,
            self.lum.height,
            (0..n)
                .into_par_iter()
                .map(|i| self.lum.data[i] + k1 * self.c1.data[i] + k2 * self.c2.data[i])
                .collect(),
        )
    }
}

fn up6(n: usize) -> usize {
    n.div_ceil(6) * 6
}

/// The copies over the whole frame as one tile (for small pictures and
/// for looking at each copy).
pub fn copies_whole(m: &Plane, tile: &XTile, p: &XParams) -> Vec<Copy> {
    let mg = p.margin as isize;
    let (tw, th) = (up6(m.width + 2 * p.margin), up6(m.height + 2 * p.margin));
    let crop = |pl: &Plane| {
        let mut o = Plane::zeros(m.width, m.height);
        for y in 0..m.height {
            o.row_mut(y).copy_from_slice(&pl.row(y + p.margin)[p.margin..p.margin + m.width]);
        }
        o
    };
    tile_copies(m, tile, p, -mg, -mg, tw, th)
        .into_iter()
        .map(|c| Copy { re: crop(&c.re), im: crop(&c.im), ..c })
        .collect()
}

/// `L̂ = m − Ĉ1·pg − Ĉ2·pd`.
pub fn luminance(m: &Plane, tile: &XTile, c1: &Plane, c2: &Plane) -> Plane {
    let pat = tile.pattern();
    let w = m.width;
    let mut lum = Plane::zeros(w, m.height);
    lum.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let (mr, r1, r2) = (m.row(y), c1.row(y), c2.row(y));
        let (pg, pd) = (&pat.pg[y % 6], &pat.pd[y % 6]);
        for x in 0..w {
            row[x] = mr[x] - r1[x] * pg[x % 6] - r2[x] * pd[x % 6];
        }
    });
    lum
}

/// The separation. `tile` is the colour tile at the frame's origin. The
/// frame's edges are mirrored; where they are not symmetry lines of the
/// tile ([`XTile::mirrors`]) the outer `margin` pixels are not to be
/// trusted.
pub fn separate_xtrans(m: &Plane, tile: &XTile, p: &XParams) -> XSeparation {
    let (c1, c2) = chroma(m, tile, p);
    from_chroma(m, tile, c1, c2)
}

/// The separation that goes with a chrominance estimated elsewhere.
pub fn from_chroma(m: &Plane, tile: &XTile, c1: Plane, c2: Plane) -> XSeparation {
    let lum = luminance(m, tile, &c1, &c2);
    XSeparation { lum, c1, c2, g: tile.pattern().g }
}

/// Gaussian σ (px) under which what is slow in the picture is taken
/// ([`separate_held`]). Narrower, the means take more of the photosites'
/// noise and of the luminance a sharp picture has at the carriers;
/// wider, more of the colour is left to the prior. At 12, 24 and 48 px
/// a grey zone plate measured 38.8, 47.5 and 52.9 dB (89.8 with nothing
/// held: the search finds it has no colour) and a tinted one 32.4, 32.9
/// and 32.9 (21.2 with nothing held). A dark frame at ISO 12800
/// (DSCF4535) followed the colour of its 24 px blocks with a slope of
/// 0.86, 0.81 and 0.78, and had 3.8, 3.5 and 3.5 % of the luminance as
/// colour finer than the blocks; a studio card at ISO 51200 0.96, 0.94
/// and 0.92, and 8.9, 8.6 and 8.6 %. Nothing here turns on the width.
pub const SLOW: f64 = 24.0;

/// `values` on the photosites of colour `c` and nothing elsewhere (ones
/// there without `values`), under a Gaussian of [`SLOW`] px.
fn sum_on(values: Option<&Plane>, tile: &XTile, c: Color, w: usize, h: usize) -> Plane {
    let mut on = Plane::zeros(w, h);
    on.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let from = values.map(|v| v.row(y));
        for (x, o) in row.iter_mut().enumerate() {
            if tile.color_at(x as isize, y as isize) == c {
                *o = from.map_or(1.0, |v| v[x]);
            }
        }
    });
    lowpass(&on, &gaussian_kernel(SLOW))
}

/// [`sum_on`] without values: how many photosites of colour `c` the
/// Gaussian of [`SLOW`] px counts around each pixel, to the last bit.
///
/// Where a colour's photosites are does not depend on the picture and
/// comes again every six rows. Across a row the Gaussian gives six rows
/// that differ, and down the frame every row whose reach ends inside the
/// frame sums the same six in the same order as the row six above it:
/// those are worked out once for each place in the six and laid down
/// wherever they come again. The rows whose reach is mirrored at the
/// frame's top or bottom are worked out one by one.
fn count_on(tile: &XTile, c: Color, w: usize, h: usize) -> Plane {
    let k = gaussian_kernel(SLOW);
    let half = k.len() / 2;
    let mut six = Plane::zeros(w, 6);
    for (y, row) in six.data.chunks_mut(w).enumerate() {
        for (x, o) in row.iter_mut().enumerate() {
            if tile.color_at(x as isize, y as isize) == c {
                *o = 1.0;
            }
        }
    }
    let across = convolve_rows(&six, &k);
    // Row `y` of the count: tap after tap, as the low-pass sums them.
    let down = |y: usize, out: &mut [f64]| {
        out.fill(0.0);
        for (t, &kv) in k.iter().enumerate() {
            let from = across.row(reflect(y as isize + t as isize - half as isize, h) % 6);
            for (o, v) in out.iter_mut().zip(from) {
                *o += kv * v;
            }
        }
    };
    let inside = |y: usize| y >= half && y + half < h;
    // The first six rows inside stand for all the others.
    let stands: Vec<Vec<f64>> = (half..half + 6)
        .into_par_iter()
        .map(|y| {
            let mut row = vec![0.0; w];
            if inside(y) {
                down(y, &mut row);
            }
            row
        })
        .collect();
    let mut count = Plane::zeros(w, h);
    count.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        if inside(y) {
            row.copy_from_slice(&stands[(y - half) % 6]);
        } else {
            down(y, row);
        }
    });
    count
}

/// Each colour's photosites averaged under a Gaussian of [`SLOW`] px:
/// red, green and blue at every pixel.
fn colour_means(m: &Plane, tile: &XTile) -> [Plane; 3] {
    let (w, h) = (m.width, m.height);
    [Color::R, Color::G, Color::B].map(|c| {
        let (mut mean, count) = (sum_on(Some(m), tile, c, w, h), count_on(tile, c, w, h));
        mean.data.par_iter_mut().zip(count.data.par_iter()).for_each(|(a, b)| *a /= b);
        mean
    })
}

/// [`separate_bank_watched`] with what is slow in the picture held:
/// every photosite less the mean of its own colour's photosites around
/// it ([`SLOW`]) is what is separated, and the three means are put back
/// as colour.
///
/// The least-squares demultiplexer assumes luminance and colour of mean
/// zero, and gives back as much of a colour as its prior makes probable:
/// under a prior that says the frame has no colour to speak of, the slow
/// colour goes with the rest, and what is not taken for colour stays in
/// the luminance as the tile's dots. The photosites measure the slow
/// colour themselves. Held, it does not depend on the prior, and where
/// the prior is right nothing changes but what the demultiplexer held
/// back of it.
///
/// The level is no more of mean zero than the colour, and a prior with
/// much noise takes a share of it for noise. What red and blue
/// photosites have of that over the green ones goes to `C2`
/// ([`own_noise`]), and red and blue are darker for it: on a Kodak
/// picture out of focus under the noise of ISO 12800, with the colour
/// alone held, by 1.6 and 2.6 % of the luminance, of which 0.7 and 1.1
/// are the curve's ([`hold_means`]). So the means go out as they are,
/// luminance and colour, and the luminance comes back by itself, being
/// what the colour leaves of the mosaic.
pub fn separate_held(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    done: &dyn Fn(f64),
) -> XSeparation {
    separate_held_by(m, tile, |rest| {
        let XSeparation { c1, c2, .. } = separate_bank_watched(rest, tile, p, priors, sel, done);
        (c1, c2)
    })
}

/// [`separate_held`] with the two chrominances of what is left of the
/// mosaic, once the means are out, worked out by `chroma`: the processor
/// ([`separate_bank_watched`]) or the graphics card.
pub fn separate_held_by(
    m: &Plane,
    tile: &XTile,
    chroma: impl FnOnce(&Plane) -> (Plane, Plane),
) -> XSeparation {
    let [r, g, b] = colour_means(m, tile);
    let w = m.width;
    let mut rest = m.clone();
    rest.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let means = [r.row(y), g.row(y), b.row(y)];
        for (x, v) in row.iter_mut().enumerate() {
            *v -= means[tile.color_at(x as isize, y as isize) as usize][x];
        }
    });
    let (mut c1, mut c2) = chroma(&rest);
    drop(rest);
    c1.data.par_iter_mut().enumerate().for_each(|(i, v)| *v += g.data[i] - (r.data[i] + b.data[i]) / 2.0);
    c2.data.par_iter_mut().enumerate().for_each(|(i, v)| *v += (r.data[i] - b.data[i]) / 2.0);
    from_chroma(m, tile, c1, c2)
}

/// Side (px) of the blocks [`hold_means`] compares the means over:
/// eight tiles.
const BLOCK: usize = 48;

/// Of those blocks, the share with the least scatter among a colour's
/// photosites, at whose end the scatter is taken for the photosites'
/// own: a twentieth. In a block with something of the picture in it
/// the photosites differ by the picture as well, and where the least of
/// it is, there is the least beside the noise. A frame at ISO 12800
/// that is flat nearly all over (DSCF4535) has for red 11.0·10⁻⁴ there,
/// 11.3 at a tenth, 11.8 at a quarter and 12.5 at half of the blocks; a
/// frame with hardly any noise and detail over most of it (an X-E2) 0.7·10⁻⁴, 0.8,
/// 26 and 109.
const FLATTEST: f64 = 0.05;

/// A block with a photosite of the colour this near the brightest one
/// the frame has of it is left out of that: burnt photosites do not
/// scatter, and a block of them would say the frame has no noise.
const BURNT: f64 = 0.9;

/// In light: every colour, where it stands between its own photosites,
/// lifted to the mean its photosites have. `m` is the mosaic in light,
/// `tone` the curve the separation ran under. What the photosites
/// themselves measured stays. The return is what was found for red,
/// green and blue: the variance each lacks between its photosites, in
/// light and by the light.
///
/// A mean under a bent curve is not the curve's value at the mean:
/// taken back to light, a value comes out the darker the less it
/// scatters, by half the second derivative of the way back times the
/// variance. A photosite scatters with its own noise, and in light its
/// mean is the light's. A colour between its photosites scatters with
/// the grain the separation has left there, which is less than the
/// noise of a red or a blue photosite (the balance multiplies theirs):
/// it comes back darker than its photosites say, red and blue more than
/// green, and the picture is green, its shadows most. On a studio card
/// at ISO 51200 the photosites have green 5.96 % of the luminance below
/// the mean of red and blue; the picture had it 3.52 % below, and lifted
/// 5.82 %. Where the card has 0.9 % of white, red was 23 % short of its
/// photosites (26 % with one noise for all), and lifted 7 %. On a dark
/// frame at ISO 12800 (DSCF4535) the three means are 1.47, 0.55 and
/// 1.48 %. On the card at ISO 200 no colour is more than 0.3 % off its
/// photosites at any level.
///
/// The noise of a high ISO is the light's own, and its variance in
/// light goes with the light. What a colour lacks of it is one number
/// for the frame, and the frame says what it is: over blocks of
/// [`BLOCK`] px, the mean of the colour's photosites less the mean of
/// the colour over all pixels is that number times the mean of what a
/// value gains by such a variance, where the colour stands between its
/// photosites. The number taken is the one the blocks are off by the
/// least, each counted as it is and not by its square. Nothing has to
/// be known of the noise. Under the sRGB curve a colour is then short
/// by the same light at every level above the curve's straight foot,
/// and so the frames have it: on DSCF4535 red by 1.5 to 1.9·10⁻⁴ of
/// white from 0.5 to 2.9 % of white. A burnt area does not scatter and
/// is lifted with the rest, by 0.29 of the number: 0.3 % of white at
/// ISO 51200.
///
/// With the same variance under the curve at every level, which a
/// square root makes of such noise and the sRGB curve does not, the
/// card's red stayed 12 % short at 0.9 % of white. By least squares a
/// block with an edge in it counts by the square of what the edge puts
/// between the photosites of one colour and all pixels: in
/// `the_means_in_light_are_the_photosites` the number came out above
/// the noise itself, and the dark half 0.9 % of its luminance too red.
///
/// A sharp picture without noise lacks variance between its photosites
/// as well, the detail that is not found there, and the number does not
/// come out as nothing: on the Kodak pictures −1.2 to +0.9·10⁻³ for red,
/// −0.3 to +7.5 for green and −3.1 to +0.8 for blue, where the frames
/// at ISO 12800 have 0.7 to 3.5 for red and blue and the card at ISO
/// 51200 has 9.1 and 9.5. But detail is not all over the frame and does not go
/// with the light: lifted by it the Kodak pictures lose 0.02 dB. So
/// this is for frames whose noise the search found to differ between
/// the colours ([`Prior::noise_rb`]), and the caller sees to that.
///
/// The search finds such a difference in frames with hardly any noise
/// as well, and there too the number is the picture's detail: for red
/// 3.1·10⁻⁴ on a frame of an X-T30, 2.6 on one of an X-T3 and 10.4 on
/// one of an X-E2, with −8.3, −3.5 and +3.0 for green. But what a colour
/// lacks between its photosites is variance its photosites have: it
/// cannot be more than they have, and not less than nothing. What they
/// have the frame says as well: the variance of the colour's photosites
/// in a block, by their mean, where it is least ([`FLATTEST`],
/// [`BURNT`]). The red photosites of those three frames have 0.8, 0.8
/// and 0.7·10⁻⁴, and the number is held between nothing and that. Under
/// noise it is not reached: red has 7.2 of 11.0·10⁻⁴ on DSCF4535, 95 of
/// 107 on the card at ISO 51200 and 4.6 of 7.0 on a frame at ISO 4000.
/// Green, −3.4·10⁻⁴ on that card, is nothing, and stands 1.6 % above
/// its photosites at 0.9 % of white for 1.3. At the worst of their
/// levels with ten blocks or more the three frames were 0.5, 0.8 and
/// 1.9 % off their photosites; held, 0.1, 0.1 and 1.2 %, and as
/// published 0.2, 0.6 and 1.3. What the detail's number did for the
/// means of a whole frame goes with it: the X-E2's red, 0.6 % short at
/// 3.7 % of white where most of that frame lies, is 1.2 % short, and
/// was 1.3 as published. A frame without a flat twentieth and with
/// hardly any noise keeps the number its detail gives, up to what its
/// photosites differ by there.
///
/// Three other ways were tried. From the noise the search finds, each
/// colour's mean under the curve moved before it is put back
/// ([`separate_held`]): it left a quarter of the green on a strong
/// colour, where the three means cannot all be right at once under the
/// curve, and went past the mark where the search had taken fine colour
/// for noise. Each colour moved so that under a Gaussian its mean is its
/// photosites', all pixels of it or the photosites of each other colour
/// apart: the Kodak pictures lost 0.2 and 0.3 dB, a Gaussian following
/// the detail where one number for the frame does not.
pub fn hold_means(rgb: &mut Rgb, m: &Plane, tile: &XTile, tone: Curve) -> [f64; 3] {
    let w = m.width;
    let mut found = [0.0; 3];
    // What each pixel between a colour's photosites gains: the blocks
    // ask for it and then it is added, so it is worked out once.
    let mut gains = Plane::zeros(w, m.height);
    for (c, plane) in [(Color::R, &mut rgb.r), (Color::G, &mut rgb.g), (Color::B, &mut rgb.b)] {
        gains_of(plane, tile, tone, c, &mut gains);
        let Some((lacks, has)) = lacking(plane, &gains, m, tile, c) else {
            continue;
        };
        // Not more than the photosites have, and not less than nothing.
        let lacks = lacks.clamp(0.0, has);
        if lacks > 0.0 {
            plane.data.par_chunks_mut(w).zip(gains.data.par_chunks(w)).enumerate().for_each(
                |(y, (row, gains))| {
                    for (x, (v, g)) in row.iter_mut().zip(gains).enumerate() {
                        if tile.color_at(x as isize, y as isize) != c {
                            *v += lacks * g;
                        }
                    }
                },
            );
        }
        found[c as usize] = lacks;
    }
    found
}

/// What a value gains in light where the variance it scatters with in
/// light is the light itself: half the second derivative of the way
/// back there, times the square of the curve's slope (which takes a
/// variance in light under the curve), times the light.
fn gain(tone: Curve, light: f64) -> f64 {
    let (y, step) = (tone.to(light), 0.02);
    let (below, above) = (tone.back(y - step), tone.back(y + step));
    let (bend, slope) = (((below + above) / 2.0 - light) / (step * step), 2.0 * step / (above - below));
    bend * slope * slope * light.max(0.0)
}

/// The [`gain`] of the colour `c` at every pixel that is not its
/// photosite, into `gains`; on its photosites `gains` is left as it was.
fn gains_of(plane: &Plane, tile: &XTile, tone: Curve, c: Color, gains: &mut Plane) {
    let w = plane.width;
    gains.data.par_chunks_mut(w).zip(plane.data.par_chunks(w)).enumerate().for_each(|(y, (gains, row))| {
        for (x, (g, v)) in gains.iter_mut().zip(row).enumerate() {
            if tile.color_at(x as isize, y as isize) != c {
                *g = gain(tone, *v);
            }
        }
    });
}

/// For [`hold_means`], of one colour: the variance it lacks between its
/// photosites as the blocks say it, and the variance its photosites
/// themselves have, both in light and by the light. `plane` is the
/// colour in light at every pixel, `gained` what [`gains_of`] gives of
/// it, `m` the mosaic in light. Nothing where the frame has no block to
/// say it.
fn lacking(plane: &Plane, gained: &Plane, m: &Plane, tile: &XTile, c: Color) -> Option<(f64, f64)> {
    let (w, h) = (m.width, m.height);
    let (bw, bh) = (w / BLOCK, h / BLOCK);
    let area = (BLOCK * BLOCK) as f64;
    // The brightest photosite of the colour: near it they are burnt.
    let top = (0..h)
        .into_par_iter()
        .map(|y| {
            let sites = m.row(y).iter().enumerate();
            sites
                .filter(|(x, _)| tile.color_at(*x as isize, y as isize) == c)
                .fold(0.0f64, |a, (_, v)| a.max(*v))
        })
        .reduce(|| 0.0, f64::max);
    // Per block: what the colour is short of its photosites, its mean
    // gain, and the variance of its photosites by their mean.
    let mut blocks: Vec<(f64, f64, f64)> = (0..bh)
        .into_par_iter()
        .flat_map_iter(|by| {
            (0..bw).map(move |bx| {
                let (mut own, mut count, mut all, mut gains) = (0.0, 0.0, 0.0, 0.0);
                let (mut squares, mut peak) = (0.0, 0.0f64);
                for y in by * BLOCK..(by + 1) * BLOCK {
                    let (row, sites, gained) = (plane.row(y), m.row(y), gained.row(y));
                    for x in bx * BLOCK..(bx + 1) * BLOCK {
                        if tile.color_at(x as isize, y as isize) == c {
                            own += sites[x];
                            squares += sites[x] * sites[x];
                            peak = peak.max(sites[x]);
                            count += 1.0;
                        } else {
                            gains += gained[x];
                        }
                        all += row[x];
                    }
                }
                let mean = own / count;
                let scatter = if mean > 0.0 && peak < BURNT * top {
                    (squares / count - mean * mean).max(0.0) / mean
                } else {
                    f64::INFINITY
                };
                (mean - all / area, gains / area, scatter)
            })
        })
        .filter(|(_, gains, _)| *gains > 0.0)
        .collect();
    // What the photosites have: the scatter at the end of the flattest
    // blocks. Nothing, where every block is burnt or black.
    let mut scatters: Vec<f64> = blocks.iter().map(|b| b.2).filter(|v| v.is_finite()).collect();
    scatters.sort_by(f64::total_cmp);
    let has = scatters.get((scatters.len() as f64 * FLATTEST) as usize).copied().unwrap_or(0.0);
    // The number that leaves the least for the blocks to be off by,
    // each counted as it is and not by its square: the median of what
    // the blocks say, each weighed by its gain.
    blocks.sort_by(|a, b| (a.0 / a.1).total_cmp(&(b.0 / b.1)));
    let half = blocks.iter().map(|b| b.1).sum::<f64>() / 2.0;
    let mut run = 0.0;
    let lacks = blocks.iter().find(|b| {
        run += b.1;
        run >= half
    })?;
    Some((lacks.0 / lacks.1, has))
}

/// The two chrominances alone, tile by tile.
pub fn chroma(m: &Plane, tile: &XTile, p: &XParams) -> (Plane, Plane) {
    let (w, h) = (m.width, m.height);
    let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
    let (tw, th) = (up6(sx + 2 * p.margin), up6(sy + 2 * p.margin));
    let mg = p.margin;
    let origins: Vec<(usize, usize)> =
        (0..h).step_by(sy).flat_map(|y| (0..w).step_by(sx).map(move |x| (x, y))).collect();
    assert!(sx % 6 == 0 && sy % 6 == 0, "the tiles' step must be a multiple of 6");
    let mut c1 = Plane::zeros(w, h);
    let mut c2 = Plane::zeros(w, h);
    let window = |&(x0, y0): &(usize, usize)| (x0 as isize - mg as isize, y0 as isize - mg as isize);
    if let Some(prior) = &p.lmmse {
        let ready = Ready::new(prior, &tile.shifted(-(mg as isize), -(mg as isize)), tw, th);
        let mut work = Work::new(origins.len(), false, tw, th);
        for some in origins.chunks(AT_ONCE) {
            let at: Vec<(isize, isize)> = some.iter().map(window).collect();
            tiles_lmmse(&ready, &spectra(m, &ready.fft, &at), &mut work);
            for (t, &(x0, y0)) in some.iter().enumerate() {
                let (nx, ny) = (sx.min(w - x0), sy.min(h - y0));
                let z = work.chroma(t);
                for y in 0..ny {
                    let from = &z[(y + mg) * tw + mg..][..nx];
                    for ((o1, o2), v) in
                        c1.row_mut(y0 + y)[x0..].iter_mut().zip(&mut c2.row_mut(y0 + y)[x0..]).zip(from)
                    {
                        (*o1, *o2) = (v.re, v.im);
                    }
                }
            }
        }
    } else {
        let mut place = |x0: usize, y0: usize, t1: &Plane, t2: &Plane| {
            let (nx, ny) = (sx.min(w - x0), sy.min(h - y0));
            for y in 0..ny {
                c1.row_mut(y0 + y)[x0..x0 + nx].copy_from_slice(&t1.row(y + mg)[mg..mg + nx]);
                c2.row_mut(y0 + y)[x0..x0 + nx].copy_from_slice(&t2.row(y + mg)[mg..mg + nx]);
            }
        };
        let parts: Vec<(Plane, Plane)> = origins
            .par_iter()
            .map(|o| {
                let (ox, oy) = window(o);
                let copies = tile_copies(m, tile, p, ox, oy, tw, th);
                (combine(&copies, 1, p), combine(&copies, 2, p))
            })
            .collect();
        for (&(x0, y0), (t1, t2)) in origins.iter().zip(&parts) {
            place(x0, y0, t1, t2);
        }
    }
    (c1, c2)
}

/// What one prior makes of the whole frame, and how well it explains it.
#[derive(Clone, Debug)]
pub struct Hypothesis {
    pub c1: Plane,
    pub c2: Plane,
    /// `m·(G⁻¹m)` per pixel.
    pub energy: Plane,
    /// `log det G` per pixel.
    pub logdet: f64,
}

/// The least-squares estimate under `p.lmmse` with what [`select`] needs.
pub fn hypothesis(m: &Plane, tile: &XTile, p: &XParams) -> Hypothesis {
    let prior = p.lmmse.expect("hypothesis: no prior");
    let (w, h) = (m.width, m.height);
    let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
    let (tw, th) = (up6(sx + 2 * p.margin), up6(sy + 2 * p.margin));
    let mg = p.margin;
    let origins: Vec<(usize, usize)> =
        (0..h).step_by(sy).flat_map(|y| (0..w).step_by(sx).map(move |x| (x, y))).collect();
    assert!(sx % 6 == 0 && sy % 6 == 0, "the tiles' step must be a multiple of 6");
    let ready = Ready::new(&prior, &tile.shifted(-(mg as isize), -(mg as isize)), tw, th);
    let mut out = Hypothesis {
        c1: Plane::zeros(w, h),
        c2: Plane::zeros(w, h),
        energy: Plane::zeros(w, h),
        logdet: ready.logdet,
    };
    let mut work = Work::new(origins.len(), true, tw, th);
    let mut e = vec![0.0; tw * th];
    for some in origins.chunks(AT_ONCE) {
        let at: Vec<(isize, isize)> =
            some.iter().map(|&(x0, y0)| (x0 as isize - mg as isize, y0 as isize - mg as isize)).collect();
        tiles_lmmse(&ready, &spectra(m, &ready.fft, &at), &mut work);
        for (t, &(x0, y0)) in some.iter().enumerate() {
            let (nx, ny) = (sx.min(w - x0), sy.min(h - y0));
            let z = work.chroma(t);
            work.energy(t, m, at[t], tw, &mut e);
            for y in 0..ny {
                let from = (y + mg) * tw + mg;
                for x in 0..nx {
                    out.c1.row_mut(y0 + y)[x0 + x] = z[from + x].re;
                    out.c2.row_mut(y0 + y)[x0 + x] = z[from + x].im;
                    out.energy.row_mut(y0 + y)[x0 + x] = e[from + x];
                }
            }
        }
    }
    out
}

/// How [`select`] weights the hypotheses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    /// Gaussian σ (px) of the window the evidence is gathered in.
    pub sigma: f64,
    /// How many pixels' worth of evidence the weight is given.
    pub sharp: f64,
    /// Head start of the first hypothesis, in the units of the score.
    pub bias: f64,
}

impl Default for Selection {
    fn default() -> Self {
        Self { sigma: 6.0, sharp: 20.0, bias: 0.0 }
    }
}

/// `(c1, c2, energy, logdet)` of each hypothesis on one window, weighted
/// per pixel by how probable the mosaic around the pixel is under each:
/// the local mean of `m·G⁻¹m` is the level the prior would need there,
/// and `log level + log det G` is what that costs.
fn select_planes(parts: &[(&Plane, &Plane, &Plane, f64)], sel: &Selection) -> (Plane, Plane) {
    let (w, h) = (parts[0].0.width, parts[0].0.height);
    let g = gaussian_kernel(sel.sigma);
    let scores: Vec<Plane> = parts
        .iter()
        .enumerate()
        .map(|(i, part)| {
            let mut e = lowpass(part.2, &g);
            let head = if i == 0 { sel.bias } else { 0.0 };
            e.data.par_iter_mut().for_each(|v| *v = v.max(1e-30).ln() + part.3 - head);
            e
        })
        .collect();
    let mut c1 = Plane::zeros(w, h);
    let mut c2 = Plane::zeros(w, h);
    c1.data.par_iter_mut().zip(c2.data.par_iter_mut()).enumerate().for_each(|(i, (o1, o2))| {
        let best = scores.iter().map(|s| s.data[i]).fold(f64::INFINITY, f64::min);
        let (mut a, mut b, mut t) = (0.0, 0.0, 0.0);
        for (part, s) in parts.iter().zip(&scores) {
            let wt = (-0.5 * sel.sharp * (s.data[i] - best)).exp();
            a += wt * part.0.data[i];
            b += wt * part.1.data[i];
            t += wt;
        }
        *o1 = a / t;
        *o2 = b / t;
    });
    (c1, c2)
}

/// [`select_planes`] on whole-frame hypotheses.
pub fn select(hyps: &[Hypothesis], sel: &Selection) -> (Plane, Plane) {
    let parts: Vec<(&Plane, &Plane, &Plane, f64)> =
        hyps.iter().map(|h| (&h.c1, &h.c2, &h.energy, h.logdet)).collect();
    select_planes(&parts, sel)
}

/// The separation under several priors at once, chosen between per pixel
/// by the local evidence. One prior alone is [`separate_xtrans`] with it.
///
/// Prior by prior: each is factored once ([`Ready`]) and then applied to
/// every tile, and what the priors before it left is held per pixel as
/// running sums. In memory at a time: every tile's spectrum, the sums,
/// one prior's factors, and the estimates of [`AT_ONCE`] tiles.
pub fn separate_bank(m: &Plane, tile: &XTile, p: &XParams, priors: &[Prior], sel: &Selection) -> XSeparation {
    separate_bank_watched(m, tile, p, priors, sel, &|_| {})
}

/// [`separate_bank`], telling `done` the share of the priors that are
/// through after each of them, for a window that shows how far it is.
pub fn separate_bank_watched(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    done: &dyn Fn(f64),
) -> XSeparation {
    if let [only] = priors {
        let sep = separate_xtrans(m, tile, &XParams { lmmse: Some(*only), ..*p });
        done(1.0);
        return sep;
    }
    // The evidence around a pixel that is kept has to lie in the pixel's
    // own window for the columns to be weighed as they come.
    let weigher = Weigher::of(sel);
    if gaussian_kernel(sel.sigma).len() / 2 > p.margin {
        return bank_by_planes(m, tile, p, priors, sel, weigher, done);
    }
    let mut spent = Vec::new();
    let sep = bank_by_columns(m, tile, p, priors, sel, (weigher, true), done, Some(&mut spent));
    // What it took is what the processor takes: who asks next need not
    // measure it ([`bank_pace`]).
    if let Some(pace) = Pace::of(&spent, tiles_of(m, p), m.data.len()) {
        pace.keep(pace_of(m, p, sel));
    }
    sep
}

/// How the priors are weighed against each other at a pixel: by how
/// probable the mosaic around the pixel is under each. The local mean
/// of `m·G⁻¹m` is the level the prior would need there, and
/// `log level + log det G` is what that costs, the score; a prior's
/// weight is `exp(−½·sharp·(score − best))`. The sums of the priors so
/// far are held against the best score so far and scaled down when a
/// better one arrives, and below one part in 10¹⁸ of the best they do
/// not move.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Weigher {
    /// As it is written: a logarithm for every score and an exponential
    /// for every weight.
    Logs { sharp: f64 },
    /// Where `sharp/2` is a whole number `power`. The weight is then
    /// `(level·det G)` of the best over that of the prior, to that
    /// power: a division and a few products, and the score kept is
    /// `level·det G` itself, each prior's against the first's. `least`
    /// is the ratio below which the sums do not move.
    Powers { power: u32, least: f64 },
}

/// What a prior adds to its scores: `log det G` per pixel, its head
/// start, and the first prior's `log det G` less its head start.
#[derive(Clone, Copy, Debug)]
struct Level {
    logdet: f64,
    head: f64,
    first: f64,
}

/// `r` to the whole power `n`, by squares: the same products in the same
/// order wherever it runs.
#[inline(always)]
fn raised(mut r: f64, mut n: u32) -> f64 {
    let mut out = 1.0;
    while n > 0 {
        if n & 1 == 1 {
            out *= r;
        }
        r *= r;
        n >>= 1;
    }
    out
}

impl Weigher {
    fn of(sel: &Selection) -> Weigher {
        let half = sel.sharp / 2.0;
        if half.fract() == 0.0 && (1.0..=64.0).contains(&half) {
            Weigher::Powers { power: half as u32, least: (-42.0 / half).exp() }
        } else {
            Weigher::Logs { sharp: sel.sharp }
        }
    }

    /// The scores of some pixels whose local means of `m·G⁻¹m` are
    /// `means`.
    fn scores(&self, means: &[f64], level: Level, out: &mut [f64]) {
        match *self {
            Weigher::Logs { .. } => {
                for (s, v) in out.iter_mut().zip(means) {
                    *s = v.max(1e-30).ln() + level.logdet - level.head;
                }
            }
            Weigher::Powers { .. } => {
                // Two priors of one bank are never this far apart; held
                // here, the ratios of two scores stay numbers.
                let times = (level.logdet - level.head - level.first).exp().clamp(1e-200, 1e200);
                for (s, v) in out.iter_mut().zip(means) {
                    *s = v.max(1e-30) * times;
                }
            }
        }
    }

    /// One prior at some pixels: its scores there and its estimates `z`,
    /// into the sums of the priors before it.
    fn weigh(
        &self,
        a1: &mut [f64],
        a2: &mut [f64],
        total: &mut [f64],
        best: &mut [f64],
        scores: &[f64],
        z: &[C64],
    ) {
        let n = scores.len();
        let (a1, a2, total, best, z) = (&mut a1[..n], &mut a2[..n], &mut total[..n], &mut best[..n], &z[..n]);
        match *self {
            Weigher::Logs { sharp } => {
                for i in 0..n {
                    let s = scores[i];
                    if s < best[i] {
                        let down =
                            if best[i].is_finite() { (-0.5 * sharp * (best[i] - s)).exp() } else { 0.0 };
                        a1[i] *= down;
                        a2[i] *= down;
                        total[i] *= down;
                        best[i] = s;
                    }
                    let behind = 0.5 * sharp * (s - best[i]);
                    if behind > 42.0 {
                        continue;
                    }
                    let wt = (-behind).exp();
                    a1[i] += wt * z[i].re;
                    a2[i] += wt * z[i].im;
                    total[i] += wt;
                }
            }
            Weigher::Powers { power, least } => {
                for i in 0..n {
                    let s = scores[i];
                    if s < best[i] {
                        let down = if best[i].is_finite() { raised(s / best[i], power) } else { 0.0 };
                        a1[i] *= down;
                        a2[i] *= down;
                        total[i] *= down;
                        best[i] = s;
                    }
                    let ratio = best[i] / s;
                    if ratio < least {
                        continue;
                    }
                    let wt = raised(ratio, power);
                    a1[i] += wt * z[i].re;
                    a2[i] += wt * z[i].im;
                    total[i] += wt;
                }
            }
        }
    }
}

/// The sums [`Weigher::weigh`] keeps over the part of a tile that is kept,
/// `nx × ny` pixels, column after column.
struct Running {
    nx: usize,
    ny: usize,
    a1: Vec<f64>,
    a2: Vec<f64>,
    total: Vec<f64>,
    best: Vec<f64>,
}

/// The columns `from..to` of a tile's kept part, and their sums: what
/// one thread weighs.
struct Strip<'a> {
    /// The tile's place in its batch.
    tile: usize,
    from: usize,
    to: usize,
    a1: &'a mut [f64],
    a2: &'a mut [f64],
    total: &'a mut [f64],
    best: &'a mut [f64],
}

impl Running {
    fn new(nx: usize, ny: usize) -> Running {
        let zeros = || vec![0.0; nx * ny];
        Running { nx, ny, a1: zeros(), a2: zeros(), total: zeros(), best: vec![f64::INFINITY; nx * ny] }
    }

    /// The tile in strips of `wide` columns.
    fn strips(&mut self, tile: usize, wide: usize) -> impl Iterator<Item = Strip<'_>> {
        let (nx, n) = (self.nx, wide * self.ny);
        let sums = self.a1.chunks_mut(n).zip(self.a2.chunks_mut(n));
        let sums = sums.zip(self.total.chunks_mut(n).zip(self.best.chunks_mut(n)));
        sums.enumerate().map(move |(i, ((a1, a2), (total, best)))| Strip {
            tile,
            from: i * wide,
            to: ((i + 1) * wide).min(nx),
            a1,
            a2,
            total,
            best,
        })
    }
}

/// The fewest columns a [`Strip`] has, but for a tile's last: every
/// strip transforms the columns its evidence reaches into beyond its
/// own, 36 of them, and those are worked twice.
const STRIP_LEAST: usize = 96;

/// The strips a full tile is cut into at the least: with fewer, the
/// threads that have a tile at the frame's edge are done long before
/// the others.
const STRIPS_LEAST: usize = 4;

/// The room one thread weighs its strips in ([`weigh_strips`]), kept
/// from one to the next.
#[derive(Default)]
struct Weighing {
    /// Columns back from the transform, [`Fft2::COLUMNS`] at a time.
    cols: Vec<C64>,
    /// For each of the two tiles a buffer of `G⁻¹m` may hold.
    tiles: [Scoring; 2],
}

/// What [`Weighing`] holds for one tile's strip.
#[derive(Default)]
struct Scoring {
    /// The frame's rows beside the strip's.
    rows: Vec<usize>,
    /// `m·(G⁻¹m)` of the columns the Gaussian across reaches over.
    energy: Vec<f64>,
    /// Where in `energy` each tap of each column of a group is.
    places: Vec<usize>,
    /// The Gaussian across, of the columns of a group.
    across: Vec<f64>,
    /// The Gaussian down one of them.
    down: Vec<f64>,
    /// The scores of the strip, column after column.
    scores: Vec<f64>,
}

/// `v` with room for `n`, whatever it held.
fn room<T: Clone>(v: &mut Vec<T>, n: usize, zero: T) -> &mut [T] {
    if v.len() < n {
        v.resize(n, zero);
    }
    &mut v[..n]
}

/// What does not change from one strip of a prior to the next.
struct Weighed<'a> {
    fft: &'a Fft2,
    /// The mosaic with its columns as rows.
    turned: &'a Plane,
    /// The tiles' margin.
    mg: usize,
    /// The Gaussian the evidence is gathered under.
    g: &'a [f64],
    weigher: Weigher,
    level: Level,
}

/// The scores of one tile's strip as the columns of `G⁻¹m` come.
struct Scorer<'a> {
    room: &'a mut Scoring,
    /// The window's left edge in the mosaic.
    ox: isize,
    /// Whether the tile's `G⁻¹m` is the imaginary part of the columns.
    imaginary: bool,
    /// The frame's rows beside the strip's are one run.
    run: bool,
    ny: usize,
    /// Rows the evidence is gathered from; the same in whole blocks of
    /// sums; and from one column of `energy` to the next.
    len: usize,
    high: usize,
    pitch: usize,
    /// The columns of the window the evidence is gathered from.
    first: usize,
    last: usize,
    /// Columns scored so far.
    scored: usize,
}

impl<'a> Scorer<'a> {
    fn new(
        room_: &'a mut Scoring,
        w: &Weighed,
        strip: &Strip,
        ny: usize,
        (ox, oy): (isize, isize),
        imaginary: bool,
    ) -> Self {
        use crate::filter::LANES as SUMS;
        let (taps, reach) = (w.g.len(), w.g.len() / 2);
        // The rows the evidence of the kept rows is gathered from, and
        // the columns that of the strip's columns is.
        let len = ny + 2 * reach;
        let (first, last) = (w.mg + strip.from - reach, w.mg + strip.to + reach);
        // The frame's rows beside the window's: one run, but where the
        // window is mirrored at the frame's edge.
        let frame_h = w.turned.width;
        room_.rows.clear();
        room_.rows.extend((0..len).map(|i| reflect(oy + (w.mg - reach + i) as isize, frame_h)));
        let run = room_.rows.windows(2).all(|r| r[1] == r[0] + 1);
        // Every column in whole blocks of sums, and one block of slack
        // for the Gaussian down.
        let high = len.next_multiple_of(SUMS);
        // From one column of the energy to the next, an odd number of
        // the cache's lines.
        let pitch = high + 8;
        let held = 2 * reach + Fft2::COLUMNS;
        room(&mut room_.energy, held * pitch, 0.0).fill(0.0);
        room(&mut room_.places, Fft2::COLUMNS * taps, 0);
        room(&mut room_.across, Fft2::COLUMNS * (high + SUMS), 0.0).fill(0.0);
        room(&mut room_.down, ny, 0.0);
        room(&mut room_.scores, (strip.to - strip.from) * ny, 0.0);
        Scorer { room: room_, ox, imaginary, run, ny, len, high, pitch, first, last, scored: 0 }
    }

    /// The columns `c0..c0 + n` of the window, back from the transform
    /// in `cols`: their `m·(G⁻¹m)`, and the scores of the columns that
    /// have all their neighbours with them.
    fn take(&mut self, w: &Weighed, cols: &[C64], c0: usize, n: usize) {
        use crate::filter::{taps_over, LANES as SUMS};
        let n = n.min(self.last.saturating_sub(c0));
        if n == 0 {
            return;
        }
        let (th, mg, g) = (w.fft.h, w.mg, w.g);
        let (taps, reach) = (g.len(), g.len() / 2);
        let held = 2 * reach + Fft2::COLUMNS;
        let (len, high, pitch, first, ny) = (self.len, self.high, self.pitch, self.first, self.ny);
        let Scoring { rows, energy, places, across, down, scores } = &mut *self.room;
        // `m·(G⁻¹m)` of column `c` in the place `(c − first) % held`.
        for j in 0..n {
            let e = &mut energy[(c0 + j - first) % held * pitch..][..len];
            let zc = &cols[j * th + mg - reach..][..len];
            let mc = w.turned.row(reflect(self.ox + (c0 + j) as isize, w.turned.height));
            match (self.run, self.imaginary) {
                (true, false) => {
                    for ((e, v), m) in e.iter_mut().zip(zc).zip(&mc[rows[0]..][..len]) {
                        *e = v.re * m;
                    }
                }
                (true, true) => {
                    for ((e, v), m) in e.iter_mut().zip(zc).zip(&mc[rows[0]..][..len]) {
                        *e = v.im * m;
                    }
                }
                (false, false) => {
                    for ((e, v), &y) in e.iter_mut().zip(zc).zip(rows.iter()) {
                        *e = v.re * mc[y];
                    }
                }
                (false, true) => {
                    for ((e, v), &y) in e.iter_mut().zip(zc).zip(rows.iter()) {
                        *e = v.im * mc[y];
                    }
                }
            }
        }
        // With column `c` in, the column `reach` before it has all its
        // neighbours: those of this group that have.
        let (from, to) = (c0.max(first + 2 * reach) - reach, (c0 + n).saturating_sub(reach));
        if from >= to {
            return;
        }
        let places = &mut places[..(to - from) * taps];
        for (x, places) in (from..to).zip(places.chunks_mut(taps)) {
            for (t, place) in places.iter_mut().enumerate() {
                *place = (x - reach + t - first) % held * pitch;
            }
        }
        // The Gaussian across, a block of rows at a time: the columns it
        // reaches over are then at hand for every column of the group.
        for i0 in (0..high).step_by(SUMS) {
            for (places, out) in places.chunks(taps).zip(across.chunks_mut(high + SUMS)) {
                let mut acc = [0.0f64; SUMS];
                for (&kv, &place) in g.iter().zip(places) {
                    let col: &[f64; SUMS] = energy[place + i0..][..SUMS].try_into().expect("a whole block");
                    for (a, v) in acc.iter_mut().zip(col) {
                        *a += kv * v;
                    }
                }
                out[i0..i0 + SUMS].copy_from_slice(&acc);
            }
        }
        // The Gaussian down each, and what the score is of it.
        let down = &mut down[..ny];
        for out in across.chunks(high + SUMS).take(to - from) {
            taps_over(out, g, down);
            w.weigher.scores(down, w.level, &mut scores[self.scored * ny..][..ny]);
            self.scored += 1;
        }
    }
}

/// A strip and what it is weighed from.
struct Share<'a> {
    strip: Strip<'a>,
    /// The tile's window in the mosaic.
    at: (isize, isize),
    /// The tile's two chrominances, their rows back.
    chroma: &'a [C64],
    /// Whether the tile's `G⁻¹m` is the imaginary part of its buffer.
    imaginary: bool,
}

/// One prior's estimate on the same columns of one tile, or of the two
/// tiles that have their `G⁻¹m` in one buffer, weighed into the strips'
/// sums. `z` is that buffer, its rows back ([`solve_tiles`]).
///
/// The columns go back along y sixteen at a time and are used where
/// they stand, never laid back into the tile. First those of `G⁻¹m`:
/// `m·(G⁻¹m)` of a column is kept beside the 36 columns before it, the
/// Gaussian across them gives the column in their middle and the
/// Gaussian down that one its score. Then those of the two
/// chrominances, each weighed by its score.
/// The sums are those of the same taps in the same order as the
/// low-pass of the whole tile has them ([`bank_by_planes`]), on the
/// pixels that are kept and no others.
fn weigh_strips(room_: &mut Weighing, w: &Weighed, z: &[C64], shares: Vec<Share>) {
    const AT_ONCE: usize = Fft2::COLUMNS;
    let (th, mg) = (w.fft.h, w.mg);
    let Weighing { cols, tiles } = room_;
    let cols = room(cols, AT_ONCE * th, C64::new(0.0, 0.0));
    let rows = |strip: &Strip| strip.a1.len() / (strip.to - strip.from);
    let mut scorers: Vec<Scorer> = shares
        .iter()
        .zip(tiles.iter_mut())
        .map(|(share, room)| {
            Scorer::new(room, w, &share.strip, rows(&share.strip), share.at, share.imaginary)
        })
        .collect();
    let first = scorers.iter().map(|s| s.first).min().expect("a strip");
    let last = scorers.iter().map(|s| s.last).max().expect("a strip");
    assert!(scorers.iter().all(|s| s.first == first), "the strips of two tiles begin at the same column");
    for c0 in (first..last).step_by(AT_ONCE) {
        let n = AT_ONCE.min(last - c0);
        w.fft.cols_back(z, c0, n, cols);
        for scorer in scorers.iter_mut() {
            scorer.take(w, cols, c0, n);
        }
    }
    drop(scorers);
    for (Share { strip, chroma, .. }, scoring) in shares.into_iter().zip(tiles.iter()) {
        let ny = rows(&strip);
        let sums = strip.a1.chunks_mut(ny).zip(strip.a2.chunks_mut(ny));
        let sums = sums.zip(strip.total.chunks_mut(ny).zip(strip.best.chunks_mut(ny)));
        let mut sums = sums.zip(scoring.scores.chunks(ny));
        for c0 in (mg + strip.from..mg + strip.to).step_by(AT_ONCE) {
            let n = AT_ONCE.min(mg + strip.to - c0);
            w.fft.cols_back(chroma, c0, n, cols);
            for j in 0..n {
                let zc = &cols[j * th + mg..][..ny];
                let (((a1, a2), (total, best)), scores) =
                    sums.next().expect("a column of sums for each of the strip");
                w.weigher.weigh(a1, a2, total, best, scores, zc);
            }
        }
    }
}

/// [`separate_bank_watched`] in two passes over each batch of tiles.
///
/// A tile's two buffers are 36 MB, and the processor's cache holds a
/// fortieth of that: whatever is done to a whole buffer is done at the
/// speed memory is fetched and written at, not at the speed of the
/// arithmetic, and more threads do not make it faster. So each buffer is
/// written once and read once. The first pass solves the sets and takes
/// the rows it has just written back along x ([`solve_tiles`]); the
/// second takes the columns back along y a few at a time and weighs
/// them at once ([`weigh_strips`]). The numbers are those of
/// [`bank_by_planes`] to the last bit.
///
/// With `paired`, two tiles have their `G⁻¹m` in one buffer
/// ([`Beside::Paired`]): a quarter less to write, to transform and to
/// read. A transform of two pictures at once rounds each of them
/// otherwise than a transform of its own does, so the numbers are then
/// those of [`bank_by_planes`] to some 10⁻¹² of the mosaic: far below
/// one step of sixteen bits, and the frames tried came out the same.
///
/// Into `spent` go, for every prior, the seconds its systems took to
/// factor, its tiles to solve and their kept parts to weigh
/// ([`bank_pace`]).
#[allow(clippy::too_many_arguments)]
fn bank_by_columns(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    (weigher, paired): (Weigher, bool),
    done: &dyn Fn(f64),
    mut spent: Option<&mut Vec<[f64; 3]>>,
) -> XSeparation {
    let (w, h) = (m.width, m.height);
    let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
    let (tw, th) = (up6(sx + 2 * p.margin), up6(sy + 2 * p.margin));
    let mg = p.margin;
    assert!(sx % 6 == 0 && sy % 6 == 0, "the tiles' step must be a multiple of 6");
    let at_window = tile.shifted(-(mg as isize), -(mg as isize));
    let origins: Vec<(usize, usize)> =
        (0..h).step_by(sy).flat_map(|y| (0..w).step_by(sx).map(move |x| (x, y))).collect();
    let g = gaussian_kernel(sel.sigma);
    assert!(g.len() / 2 <= mg, "the evidence reaches beyond the tiles' margin");
    let mut running: Vec<Running> =
        origins.iter().map(|&(x0, y0)| Running::new(sx.min(w - x0), sy.min(h - y0))).collect();
    let at: Vec<(isize, isize)> =
        origins.iter().map(|&(x0, y0)| (x0 as isize - mg as isize, y0 as isize - mg as isize)).collect();
    let mut ready = Ready::new(&priors[0], &at_window, tw, th);
    let first = ready.logdet - sel.bias;
    // The spectra of a batch as the sets are solved, and no others kept.
    let sets: Vec<Sets> =
        at.chunks(AT_ONCE).map(|at| Sets::of(&spectra(m, &ready.fft, at), tw, th)).collect();
    let beside = if paired { Beside::Paired } else { Beside::Each };
    let mut work = Work::with(origins.len(), beside, tw, th);
    // The mosaic with its columns as rows: the second pass goes down
    // the columns.
    let mut turned = Plane::zeros(h, w);
    turned.data.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
        for (y, v) in col.iter_mut().enumerate() {
            *v = m.data[y * w + x];
        }
    });
    let threads = rayon::current_num_threads();
    for (k, q) in priors.iter().enumerate() {
        let clock = Instant::now();
        if k > 0 {
            ready.set(q);
        }
        let factored = clock.elapsed().as_secs_f64();
        let mut solved = 0.0;
        let head = if k == 0 { sel.bias } else { 0.0 };
        for (some, (at, sets)) in running.chunks_mut(AT_ONCE).zip(at.chunks(AT_ONCE).zip(&sets)) {
            let solving = Instant::now();
            solve_tiles(&ready, sets, &mut work, true);
            solved += solving.elapsed().as_secs_f64();
            // A strip for every thread, as far as the tiles can be cut;
            // the tiles that share a buffer are cut alike, and their
            // strips go together.
            let parts = threads.div_ceil(some.len()).max(STRIPS_LEAST);
            let mut strips: Vec<Vec<Strip>> = Vec::new();
            for (i, together) in some.chunks_mut(if paired { 2 } else { 1 }).enumerate() {
                let widest = together.iter().map(|run| run.nx).max().expect("a tile");
                let wide = widest.div_ceil(parts).max(STRIP_LEAST);
                let from = strips.len();
                for (j, run) in together.iter_mut().enumerate() {
                    let tile = if paired { 2 * i + j } else { i };
                    for (k, strip) in run.strips(tile, wide).enumerate() {
                        if strips.len() == from + k {
                            strips.push(Vec::new());
                        }
                        strips[from + k].push(strip);
                    }
                }
            }
            let weighed = Weighed {
                fft: &ready.fft,
                turned: &turned,
                mg,
                g: &g,
                weigher,
                level: Level { logdet: ready.logdet, head, first },
            };
            let work = &work;
            strips.into_par_iter().for_each_init(Weighing::default, |room, strips| {
                let (z, _) = work.beside(strips[0].tile);
                let shares = strips
                    .into_iter()
                    .map(|strip| {
                        let t = strip.tile;
                        Share { strip, at: at[t], chroma: work.chroma(t), imaginary: work.beside(t).1 }
                    })
                    .collect();
                weigh_strips(room, &weighed, z, shares);
            });
        }
        if let Some(spent) = spent.as_deref_mut() {
            spent.push([factored, solved, clock.elapsed().as_secs_f64() - factored - solved]);
        }
        done((k + 1) as f64 / priors.len() as f64);
    }
    // The sums are column after column and the picture row after row:
    // some rows at a time, so that a column's part is read in one piece
    // and the rows it is written to stay at hand.
    const ROWS: usize = 64;
    let mut c1 = Plane::zeros(w, h);
    let mut c2 = Plane::zeros(w, h);
    let across = w.div_ceil(sx);
    let bands = c1.data.par_chunks_mut(sy * w).zip(c2.data.par_chunks_mut(sy * w));
    bands.zip(running.par_chunks(across).zip(origins.par_chunks(across))).for_each(
        |((band1, band2), (runs, origins))| {
            let some = band1.par_chunks_mut(ROWS * w).zip(band2.par_chunks_mut(ROWS * w));
            some.enumerate().for_each(|(k, (rows1, rows2))| {
                let (from, rows) = (k * ROWS, rows1.len() / w);
                for (run, &(x0, _)) in runs.iter().zip(origins) {
                    for x in 0..run.nx {
                        let at = x * run.ny + from..x * run.ny + from + rows;
                        let (a1, a2, total) = (&run.a1[at.clone()], &run.a2[at.clone()], &run.total[at]);
                        for (y, ((a1, a2), total)) in a1.iter().zip(a2).zip(total).enumerate() {
                            rows1[y * w + x0 + x] = a1 / total;
                            rows2[y * w + x0 + x] = a2 / total;
                        }
                    }
                }
            });
        },
    );
    from_chroma(m, tile, c1, c2)
}

/// [`separate_bank_watched`] with every tile transformed back whole and
/// its evidence low-passed as a plane: the plain way, which
/// [`bank_by_columns`] is held to, and the way where the evidence
/// reaches beyond a tile's margin.
fn bank_by_planes(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    weigher: Weigher,
    done: &dyn Fn(f64),
) -> XSeparation {
    let (w, h) = (m.width, m.height);
    let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
    let origins: Vec<(usize, usize)> =
        (0..h).step_by(sy).flat_map(|y| (0..w).step_by(sx).map(move |x| (x, y))).collect();
    let running = sums_by_planes(m, tile, p, priors, sel, weigher, &origins, done);
    let mut c1 = Plane::zeros(w, h);
    let mut c2 = Plane::zeros(w, h);
    for (run, &(x0, y0)) in running.iter().zip(&origins) {
        for y in 0..run.ny {
            let at = y * run.nx..(y + 1) * run.nx;
            let total = &run.total[at.clone()];
            for (plane, sums) in [(&mut c1, &run.a1), (&mut c2, &run.a2)] {
                let out = &mut plane.row_mut(y0 + y)[x0..x0 + run.nx];
                for ((o, v), t) in out.iter_mut().zip(&sums[at.clone()]).zip(total) {
                    *o = v / t;
                }
            }
        }
    }
    from_chroma(m, tile, c1, c2)
}

/// Per tile, over the part of it that is kept and row by row: the sums
/// of the weights `exp(−½·sharp·(score − best))` as the priors come.
/// They are held against the best score so far and scaled down when a
/// better one arrives.
struct RowSums {
    nx: usize,
    ny: usize,
    a1: Vec<f64>,
    a2: Vec<f64>,
    total: Vec<f64>,
    best: Vec<f64>,
}

/// The sums of [`bank_by_planes`] on some tiles of a frame, as the
/// priors come: each prior is factored by whoever holds the [`Ready`]
/// and is then added here. So the tiles can be all of a frame, or one
/// that a picture which came another way is held against ([`gpu`]).
struct ByPlanes<'a> {
    m: &'a Plane,
    weigher: Weigher,
    g: Vec<f64>,
    /// The tiles' margin, and the width of their windows.
    mg: usize,
    tw: usize,
    /// The first prior's head start.
    bias: f64,
    /// The first prior's `log det G` less its head start, once a prior
    /// is in.
    first: Option<f64>,
    at: Vec<(isize, isize)>,
    /// The tiles' spectra, [`AT_ONCE`] tiles together.
    sets: Vec<Sets>,
    work: Work,
    /// Per tile of a batch: the energy, and the two passes of its low-pass.
    planes: Vec<[Plane; 3]>,
    running: Vec<RowSums>,
}

impl<'a> ByPlanes<'a> {
    /// For the tiles of `m` whose kept parts begin at `origins`, with
    /// the transforms of `ready`.
    fn new(
        m: &'a Plane,
        p: &XParams,
        sel: &Selection,
        weigher: Weigher,
        origins: &[(usize, usize)],
        ready: &Ready,
    ) -> ByPlanes<'a> {
        let (w, h) = (m.width, m.height);
        let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
        let (tw, th) = (ready.tw, ready.th);
        let mg = p.margin;
        assert!(sx % 6 == 0 && sy % 6 == 0, "the tiles' step must be a multiple of 6");
        let running = origins
            .iter()
            .map(|&(x0, y0)| {
                let (nx, ny) = (sx.min(w - x0), sy.min(h - y0));
                let zeros = || vec![0.0; nx * ny];
                RowSums {
                    nx,
                    ny,
                    a1: zeros(),
                    a2: zeros(),
                    total: zeros(),
                    best: vec![f64::INFINITY; nx * ny],
                }
            })
            .collect();
        let at: Vec<(isize, isize)> =
            origins.iter().map(|&(x0, y0)| (x0 as isize - mg as isize, y0 as isize - mg as isize)).collect();
        ByPlanes {
            m,
            weigher,
            g: gaussian_kernel(sel.sigma),
            mg,
            tw,
            bias: sel.bias,
            first: None,
            sets: at.chunks(AT_ONCE).map(|at| Sets::of(&spectra(m, &ready.fft, at), tw, th)).collect(),
            at,
            work: Work::new(origins.len(), true, tw, th),
            planes: (0..origins.len().min(AT_ONCE))
                .map(|_| std::array::from_fn(|_| Plane::zeros(tw, th)))
                .collect(),
            running,
        }
    }

    /// The prior `ready` is set to, as the next one.
    fn add(&mut self, ready: &Ready) {
        let ByPlanes { m, weigher, g, mg, tw, at, sets, work, planes, running, .. } = self;
        let (m, weigher, mg, tw) = (*m, *weigher, *mg, *tw);
        // The first prior has the head start, and the others are held
        // against its level.
        let head = if self.first.is_none() { self.bias } else { 0.0 };
        let first = *self.first.get_or_insert(ready.logdet - self.bias);
        let level = Level { logdet: ready.logdet, head, first };
        for (some, (at, sets)) in running.chunks_mut(AT_ONCE).zip(at.chunks(AT_ONCE).zip(sets.iter())) {
            sets_lmmse(ready, sets, work);
            let work = &*work;
            some.par_iter_mut().zip(planes.par_iter_mut()).enumerate().for_each(|(t, (run, planes))| {
                let [energy, rows, score] = planes;
                work.energy(t, m, at[t], tw, &mut energy.data);
                convolve_rows_mod_into(energy, g, |_, _| 1.0, rows);
                convolve_cols_signed_into(rows, g, |_| 1.0, score);
                let z = work.chroma(t);
                let mut scores = vec![0.0; run.nx];
                for y in 0..run.ny {
                    let (s_row, z_row) = (score.row(y + mg), &z[(y + mg) * tw..][..tw]);
                    let at = y * run.nx..(y + 1) * run.nx;
                    weigher.scores(&s_row[mg..mg + run.nx], level, &mut scores);
                    let (a1, a2) = (&mut run.a1[at.clone()], &mut run.a2[at.clone()]);
                    let (total, best) = (&mut run.total[at.clone()], &mut run.best[at]);
                    weigher.weigh(a1, a2, total, best, &scores, &z_row[mg..]);
                }
            });
        }
    }

    /// The two chrominances of the tile `t` under the priors so far, row
    /// by row over its kept part, and that part's width.
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    fn chroma(&self, t: usize) -> (Vec<f64>, Vec<f64>, usize) {
        let run = &self.running[t];
        let over = |sums: &[f64]| sums.iter().zip(&run.total).map(|(v, t)| v / t).collect();
        (over(&run.a1), over(&run.a2), run.nx)
    }
}

/// The sums of [`bank_by_planes`] on the tiles of `m` whose kept parts
/// begin at `origins`.
#[allow(clippy::too_many_arguments)]
fn sums_by_planes(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    weigher: Weigher,
    origins: &[(usize, usize)],
    done: &dyn Fn(f64),
) -> Vec<RowSums> {
    let (sx, sy) = (p.tile.min(up6(m.width)), p.tile.min(up6(m.height)));
    let (tw, th) = (up6(sx + 2 * p.margin), up6(sy + 2 * p.margin));
    let mg = p.margin as isize;
    let mut ready = Ready::new(&priors[0], &tile.shifted(-mg, -mg), tw, th);
    let mut sums = ByPlanes::new(m, p, sel, weigher, origins, &ready);
    for (k, q) in priors.iter().enumerate() {
        if k > 0 {
            ready.set(q);
        }
        sums.add(&ready);
        done((k + 1) as f64 / priors.len() as f64);
    }
    sums.running
}

/// What the processor takes for one of the first step's priors
/// ([`bank_pace`]), in seconds: to factor its systems, to solve a tile,
/// and to weigh a pixel. A tile is solved whole wherever it lies; of a
/// tile at the frame's edge only the part inside the frame is weighed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub factor: f64,
    pub tile: f64,
    pub pixel: f64,
}

/// The pace last measured: when, and of which tiles and evidence
/// ([`pace_of`]).
static PACE: Mutex<Option<(Instant, [usize; 3], Pace)>> = Mutex::new(None);

/// How long a pace that was measured is taken to hold: longer than a
/// file takes, so that of many files one after the other only the first
/// is measured, and not as long as a machine goes on doing one thing.
const PACE_HOLDS: Duration = Duration::from_secs(120);

/// The tiles `p` cuts the frame `m` into.
fn tiles_of(m: &Plane, p: &XParams) -> usize {
    let (sx, sy) = (p.tile.min(up6(m.width)), p.tile.min(up6(m.height)));
    m.width.div_ceil(sx) * m.height.div_ceil(sy)
}

/// What a pace is of: the window a tile is solved in, and the reach of
/// the evidence. Another tile or another evidence has another pace.
fn pace_of(m: &Plane, p: &XParams, sel: &Selection) -> [usize; 3] {
    let (sx, sy) = (p.tile.min(up6(m.width)), p.tile.min(up6(m.height)));
    [up6(sx + 2 * p.margin), up6(sy + 2 * p.margin), gaussian_kernel(sel.sigma).len()]
}

impl Pace {
    /// Seconds for one prior on the frame `m`, cut into tiles as `p`
    /// has it.
    pub fn prior(&self, m: &Plane, p: &XParams) -> f64 {
        self.factor + self.tile * tiles_of(m, p) as f64 + self.pixel * m.data.len() as f64
    }

    /// The pace of a run on `tiles` tiles and `pixels` pixels that
    /// `spent` this on each of its priors ([`bank_by_columns`]):
    /// the mean of the priors after the first, which has the memory to
    /// wait for. Nothing of a run with one prior.
    fn of(spent: &[[f64; 3]], tiles: usize, pixels: usize) -> Option<Pace> {
        let later = spent.get(1..).filter(|later| !later.is_empty())?;
        let mean = |i: usize| later.iter().map(|s| s[i]).sum::<f64>() / later.len() as f64;
        Some(Pace { factor: mean(0), tile: mean(1) / tiles as f64, pixel: mean(2) / pixels as f64 })
    }

    /// Keep it as the pace `of` these tiles, as of now.
    fn keep(self, of: [usize; 3]) {
        *PACE.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), of, self));
    }

    /// The pace kept `of` these tiles, while it holds.
    fn kept(of: [usize; 3]) -> Option<Pace> {
        let kept = *PACE.lock().unwrap_or_else(|p| p.into_inner());
        kept.filter(|(at, tiles, _)| *tiles == of && at.elapsed() < PACE_HOLDS).map(|(.., pace)| pace)
    }
}

/// How fast [`separate_bank_watched`] is on this machine just now: what
/// it took the last time, if that was in the last minutes
/// ([`PACE_HOLDS`]), and else two priors on four tiles from the middle
/// of `m`, of which the second is timed. Nothing for a frame without
/// four whole tiles, or where the evidence reaches beyond a tile's
/// margin.
pub fn bank_pace(m: &Plane, tile: &XTile, p: &XParams, priors: &[Prior], sel: &Selection) -> Option<Pace> {
    const ACROSS: usize = 2;
    let (w, h) = (m.width, m.height);
    let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
    if priors.len() < 2
        || w < ACROSS * sx
        || h < ACROSS * sy
        || gaussian_kernel(sel.sigma).len() / 2 > p.margin
    {
        return None;
    }
    let of = pace_of(m, p, sel);
    if let Some(pace) = Pace::kept(of) {
        return Some(pace);
    }
    // From a multiple of the tile, so the mosaic's colours stay where
    // the tile has them.
    let (x0, y0) = ((w - ACROSS * sx) / 12 * 6, (h - ACROSS * sy) / 12 * 6);
    let mut part = Plane::zeros(ACROSS * sx, ACROSS * sy);
    part.data.par_chunks_mut(ACROSS * sx).enumerate().for_each(|(y, row)| {
        row.copy_from_slice(&m.row(y0 + y)[x0..x0 + ACROSS * sx]);
    });
    let at = tile.shifted(x0 as isize, y0 as isize);
    let mut spent = Vec::new();
    let how = (Weigher::of(sel), true);
    bank_by_columns(&part, &at, p, &priors[..2], sel, how, &|_| {}, Some(&mut spent));
    let pace = Pace::of(&spent, ACROSS * ACROSS, part.data.len())?;
    pace.keep(of);
    Some(pace)
}

/// The second step: colour that follows one line.
///
/// The first step holds the colour to a narrow band, and where the colour
/// itself has a hard edge the rest of it stays in the luminance as the
/// tile's pattern. Around such an edge the picture has two colours, and
/// every pixel lies on the line between them: `X_k = μ_k + d_k·t`, one
/// scalar `t` for the three channels. The line (`μ`, `d`) is the same in
/// the picture and in any blur of it, so the first step's estimate,
/// blurred until the pattern is gone, gives it. On the line every
/// photosite measures the same `t`, each through its own `d_k`: the
/// mosaic there is a grey picture with three gains, and the colour has the
/// mosaic's own resolution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refine {
    /// Gaussian σ (px) of the blur that takes the pattern out of the first
    /// step's channels.
    pub pre: f64,
    /// Gaussian σ (px) of the window the line is fitted in.
    pub window: f64,
    /// Weight of the first step's own `t` (its channels laid on the line)
    /// beside the photosite's, whose weight is `d_k²` of a unit `d`: what
    /// decides where the photosite says nothing, its `d_k` being zero.
    /// (Taking `t` from the photosites around instead blurs it where they
    /// are few, red against black, and was worse.)
    pub hold: f64,
    /// Standard deviation along the line below which there is no line to
    /// speak of, in units of the mosaic.
    pub floor: f64,
    /// Exponent on how much of the variance lies on the line.
    pub power: f64,
    /// How often the step is repeated on its own result.
    pub rounds: usize,
    /// The test on the result: a luminance knows nothing of the tile, so
    /// the step is kept where it leaves the luminance smoother than it
    /// found it and dropped where it roughens it. The weight is
    /// `1/(1 + (after/before)^check)` of the local roughness; 0 = no test.
    pub check: f64,
    /// Gaussian σ (px) of the window the roughness is taken in.
    pub check_window: f64,
}

/// What the luminance has between neighbours, squared, in a window of
/// Gaussian σ `sigma`: the tile's pattern shows here before anything else.
fn roughness(lum: &Plane, sigma: f64) -> Plane {
    let (w, h) = (lum.width, lum.height);
    let mut e = Plane::zeros(w, h);
    e.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let (up, mid, down) =
            (lum.row(reflect(y as isize - 1, h)), lum.row(y), lum.row(reflect(y as isize + 1, h)));
        for x in 0..w {
            let (l, r) = (reflect(x as isize - 1, w), reflect(x as isize + 1, w));
            let v = mid[x] - (mid[l] + mid[r] + up[x] + down[x]) / 4.0;
            row[x] = v * v;
        }
    });
    lowpass(&e, &gaussian_kernel(sigma))
}

impl Default for Refine {
    fn default() -> Self {
        Self {
            pre: 1.0,
            window: 2.0,
            hold: 0.15,
            floor: 0.001,
            power: 0.5,
            rounds: 1,
            check: 4.0,
            check_window: 1.0,
        }
    }
}

/// Pixels whose line the second step looks for side by side
/// ([`refine_by`]).
const SIDE_BY_SIDE: usize = 8;

/// [`Refine`] on a separation of `m`.
pub fn refine(m: &Plane, tile: &XTile, sep: &XSeparation, r: &Refine) -> XSeparation {
    refine_by::<SIDE_BY_SIDE>(m, tile, sep, r)
}

/// [`refine`], `N` pixels of a row at a time: each pixel's numbers are
/// the same whatever `N` is.
fn refine_by<const N: usize>(m: &Plane, tile: &XTile, sep: &XSeparation, r: &Refine) -> XSeparation {
    let (w, h) = (m.width, m.height);
    let n = w * h;
    let g = sep.g;
    let mut out = sep.clone();
    for _ in 0..r.rounds {
        let rgb = out.rgb();
        let pre = |p: &Plane| lowpass(p, &gaussian_kernel(r.pre));
        let b = [pre(&rgb.r), pre(&rgb.g), pre(&rgb.b)];
        let win = gaussian_kernel(r.window);
        let mean: Vec<Plane> = b.iter().map(|p| lowpass(p, &win)).collect();
        // Second moments in the window: rr, gg, bb, rg, rb, gb.
        let pairs = [(0, 0), (1, 1), (2, 2), (0, 1), (0, 2), (1, 2)];
        let second: Vec<Plane> = pairs
            .par_iter()
            .map(|&(i, j)| {
                let prod =
                    Plane::from_vec(w, h, b[i].data.iter().zip(&b[j].data).map(|(x, y)| x * y).collect());
                lowpass(&prod, &win)
            })
            .collect();
        let (mut c1, mut c2) = (Plane::zeros(w, h), Plane::zeros(w, h));
        c1.data.par_chunks_mut(w).zip(c2.data.par_chunks_mut(w)).enumerate().for_each(|(y, (row1, row2))| {
            for x0 in (0..w).step_by(N) {
                let some = N.min(w - x0);
                // The covariance in the window (rr, gg, bb, rg, rb, gb), its
                // trace and where the search for the line starts; nothing
                // where there is no pixel, or no variance to speak of.
                let mut cov = [[0.0f64; N]; 6];
                let mut mus = [[0.0f64; 3]; N];
                let mut traces = [0.0f64; N];
                let mut ds = [[0.0f64; N]; 3];
                for j in 0..some {
                    let i = y * w + x0 + j;
                    let mu = [mean[0].data[i], mean[1].data[i], mean[2].data[i]];
                    let cov_of = |k: usize, a: usize, b: usize| second[k].data[i] - mu[a] * mu[b];
                    let s = [
                        [cov_of(0, 0, 0), cov_of(3, 0, 1), cov_of(4, 0, 2)],
                        [cov_of(3, 0, 1), cov_of(1, 1, 1), cov_of(5, 1, 2)],
                        [cov_of(4, 0, 2), cov_of(5, 1, 2), cov_of(2, 2, 2)],
                    ];
                    let trace = s[0][0] + s[1][1] + s[2][2];
                    mus[j] = mu;
                    traces[j] = trace;
                    if trace <= 1e-18 {
                        continue;
                    }
                    let start = (0..3).max_by(|&a, &b| s[a][a].total_cmp(&s[b][b])).expect("three");
                    for (k, (a, b)) in pairs.into_iter().enumerate() {
                        cov[k][j] = s[a][b];
                    }
                    for k in 0..3 {
                        ds[k][j] = s[start][k];
                    }
                }
                // The line's direction: the largest eigenvector, by power
                // iteration. Each round waits for a root and a division
                // of the one before, so the pixels go round together.
                let mut lambdas = [0.0f64; N];
                for _ in 0..12 {
                    for j in 0..N {
                        let d = [ds[0][j], ds[1][j], ds[2][j]];
                        let norm = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-300);
                        let d = [d[0] / norm, d[1] / norm, d[2] / norm];
                        let next = [
                            cov[0][j] * d[0] + cov[3][j] * d[1] + cov[4][j] * d[2],
                            cov[3][j] * d[0] + cov[1][j] * d[1] + cov[5][j] * d[2],
                            cov[4][j] * d[0] + cov[5][j] * d[1] + cov[2][j] * d[2],
                        ];
                        lambdas[j] = next[0] * d[0] + next[1] * d[1] + next[2] * d[2];
                        ds[0][j] = next[0];
                        ds[1][j] = next[1];
                        ds[2][j] = next[2];
                    }
                }
                for j in 0..some {
                    let (x, i) = (x0 + j, y * w + x0 + j);
                    let (mu, trace, lambda) = (mus[j], traces[j], lambdas[j]);
                    let (old1, old2) = (out.c1.data[i], out.c2.data[i]);
                    if trace <= 1e-18 {
                        row1[x] = old1;
                        row2[x] = old2;
                        continue;
                    }
                    let s = [
                        [cov[0][j], cov[3][j], cov[4][j]],
                        [cov[3][j], cov[1][j], cov[5][j]],
                        [cov[4][j], cov[5][j], cov[2][j]],
                    ];
                    let d = [ds[0][j], ds[1][j], ds[2][j]];
                    let norm = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-300);
                    let d = [d[0] / norm, d[1] / norm, d[2] / norm];
                    // How much of the picture lies on the line, how much of its
                    // colour does, and whether the colour on the line is more
                    // than noise.
                    let on_line = ((3.0 * lambda / trace - 1.0) / 2.0).clamp(0.0, 1.0);
                    let dc = [d[1] - (d[0] + d[2]) / 2.0, (d[0] - d[2]) / 2.0];
                    let line_colour = lambda * (dc[0] * dc[0] + dc[1] * dc[1]);
                    let colour = s[1][1] + (s[0][0] + s[2][2] + 2.0 * s[0][2]) / 4.0 - (s[0][1] + s[1][2])
                        + (s[0][0] + s[2][2] - 2.0 * s[0][2]) / 4.0;
                    let colour_on_line = (line_colour / colour.max(1e-30)).clamp(0.0, 1.0);
                    let trust = (on_line * colour_on_line).powf(r.power) * line_colour
                        / (line_colour + r.floor * r.floor);
                    // t at this pixel: its photosite, and the first step where
                    // the photosite does not see the line.
                    let first = [rgb.r.data[i], rgb.g.data[i], rgb.b.data[i]];
                    let t_first: f64 = (0..3).map(|k| d[k] * (first[k] - mu[k])).sum();
                    let c = tile.color_at(x as isize, y as isize) as usize;
                    let num = r.hold * t_first + d[c] * (m.data[i] - mu[c]);
                    let den = r.hold + d[c] * d[c] + 1e-9;
                    let t = num / den;
                    let x_new = [mu[0] + d[0] * t, mu[1] + d[1] * t, mu[2] + d[2] * t];
                    let new1 = x_new[1] - (x_new[0] + x_new[2]) / 2.0;
                    let new2 = (x_new[0] - x_new[2]) / 2.0;
                    row1[x] = old1 + trust * (new1 - old1);
                    row2[x] = old2 + trust * (new2 - old2);
                }
            }
        });
        debug_assert_eq!(c1.data.len(), n);
        let mut next = from_chroma(m, tile, c1, c2);
        if r.check > 0.0 {
            let (before, after) = (roughness(&out.lum, r.check_window), roughness(&next.lum, r.check_window));
            let keep: Vec<f64> = before
                .data
                .par_iter()
                .zip(after.data.par_iter())
                .map(|(b, a)| 1.0 / (1.0 + (a / b.max(1e-30)).powf(r.check)))
                .collect();
            let blend = |new: &Plane, old: &Plane| {
                Plane::from_vec(
                    w,
                    h,
                    (0..n)
                        .into_par_iter()
                        .map(|i| old.data[i] + keep[i] * (new.data[i] - old.data[i]))
                        .collect(),
                )
            };
            next = from_chroma(m, tile, blend(&next.c1, &out.c1), blend(&next.c2, &out.c2));
        }
        out = next;
        out.g = g;
    }
    out
}

/// Sample a picture through the tile: one channel per pixel.
pub fn mosaic_of(rgb: &Rgb, tile: &XTile) -> Plane {
    let (w, h) = (rgb.width(), rgb.height());
    let mut m = Plane::zeros(w, h);
    m.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, v) in row.iter_mut().enumerate() {
            *v = match tile.color_at(x as isize, y as isize) {
                Color::R => rgb.r.at(x, y),
                Color::G => rgb.g.at(x, y),
                Color::B => rgb.b.at(x, y),
            };
        }
    });
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fuji() -> XTile {
        XTile::from_name(FUJI).unwrap()
    }

    /// The covariance of a set as it is written, every entry of it: each
    /// sum over bins and carriers run through. What [`set_matrix`] is
    /// held to.
    fn whole_matrix(
        tw: usize,
        th: usize,
        nz: &CarrierLists,
        prior: &Prior,
        u0: usize,
        v0: usize,
        g: &mut [C64],
    ) -> [[f64; 36]; 2] {
        let (qw, qh) = (tw / 6, th / 6);
        let mut sl = [0.0; 36];
        let mut sc = [[0.0; 36]; 2];
        for b in 0..6 {
            for a in 0..6 {
                let i = b * 6 + a;
                let (u, v) = (u0 + a * qw, v0 + b * qh);
                let (l, c) = prior.bin_power(u, v, tw, th);
                sl[i] = l;
                sc[0][i] = c * prior.chroma[0];
                sc[1][i] = c * prior.chroma[1];
            }
        }
        g.iter_mut().for_each(|v| *v = C64::new(0.0, 0.0));
        for i in 0..36 {
            g[i * 36 + i] = C64::new(sl[i] + prior.noise, 0.0);
        }
        // Noise that is not the same on every colour: its variance is a
        // pattern of the tile, 1 on green and `noise_rb` on red and blue, and
        // the transform of that pattern ties the 36 bins as a carrier does.
        // With R and B the indicators of red and blue, `pd = R − B` and
        // `pg = 1 − g − R − B`, so the pattern `1 + (wr − 1)·R + (wb − 1)·B`
        // is `1 + (1 − g)·s − s·pg + d·pd`, s and d half the sum and half
        // the difference of what red and blue have beyond green.
        let [wr, wb] = prior.noise_rb;
        if wr != 1.0 || wb != 1.0 {
            // `1 − g`, the share of red and blue: the mean of `pd²`, which is
            // the sum of its carriers' powers.
            let red_blue = nz[1].iter().map(|c| c.2.norm_sqr()).sum::<f64>();
            let (s, d) = ((wr + wb) / 2.0 - 1.0, (wr - wb) / 2.0);
            for i in 0..36 {
                g[i * 36 + i] += prior.noise * red_blue * s;
            }
            for (list, weight) in [(&nz[0], -s), (&nz[1], d)] {
                for &(k, l, ak) in list {
                    for b in 0..6 {
                        for a in 0..6 {
                            let j = b * 6 + a;
                            let i = ((b + l) % 6) * 6 + (a + k) % 6;
                            g[i * 36 + j] += ak * (prior.noise * weight);
                        }
                    }
                }
            }
        }
        for (kind, list) in nz.iter().enumerate() {
            for b in 0..6 {
                for a in 0..6 {
                    let s = sc[kind][b * 6 + a];
                    for &(k, l, ak) in list {
                        let i = ((b + l) % 6) * 6 + (a + k) % 6;
                        for &(k2, l2, ak2) in list {
                            let j = ((b + l2) % 6) * 6 + (a + k2) % 6;
                            g[i * 36 + j] += ak * ak2.conj() * s;
                        }
                    }
                }
            }
        }
        sc
    }

    /// The covariance from the entries laid out before is, on and below
    /// the diagonal and to the last bit, the covariance with every sum
    /// run through, and nothing above: for a plain prior, an oriented
    /// one, more noise on red and blue, the same on both, and at tile
    /// origins that are not the tile's.
    #[test]
    fn a_sets_entries_give_its_covariance() {
        let plain = Prior { noise: 1e-2, lens: 0.5, ..Prior::default() };
        let zero = C64::new(0.0, 0.0);
        let (tw, th) = (96, 72);
        for (dx, dy) in [(0, 0), (1, 4), (5, 3)] {
            let nz = carrier_lists(&fuji().shifted(dx, dy).pattern());
            let entries = Entries::of(&nz);
            for prior in [
                plain,
                Prior { oriented: Some((0.7, 8.0)), ..plain },
                Prior { noise_rb: [3.7, 3.7], ..plain },
                Prior { noise_rb: [1.9, 2.6], oriented: Some((2.1, 8.0)), ..plain },
                Prior { noise_rb: [0.4, 1.0], chroma: [0.3, 0.001], ..plain },
            ] {
                for (u0, v0) in [(0, 0), (3, 5), (15, 6), (7, 11), (8, 0), (0, 6)] {
                    let (mut whole, mut lower) = (vec![zero; 36 * 36], vec![C64::new(7.0, 7.0); 36 * 36]);
                    let powers = whole_matrix(tw, th, &nz, &prior, u0, v0, &mut whole);
                    assert_eq!(powers, set_matrix(tw, th, &entries, &prior, u0, v0, &mut lower));
                    assert!(whole.iter().any(|v| v.im.abs() > 1e-6));
                    for i in 0..36 {
                        for j in 0..36 {
                            let (a, b) = (whole[i * 36 + j], lower[i * 36 + j]);
                            if j <= i {
                                assert!(
                                    a.re.to_bits() == b.re.to_bits() && a.im.to_bits() == b.im.to_bits(),
                                    "{i},{j}: {a} and {b}"
                                );
                            } else {
                                assert!(b.re.to_bits() == 0 && b.im.to_bits() == 0, "{i},{j}: {b}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// The bins a set's system ties: four blocks of nine on the X-Trans
    /// tile, two of eighteen where red and blue differ in their noise,
    /// and the factor block by block is the factor of the whole, to the
    /// last bit.
    #[test]
    fn a_sets_blocks_factor_as_the_whole() {
        let nz = carrier_lists(&fuji().pattern());
        let plain = Prior { noise: 1e-2, lens: 0.5, ..Prior::default() };
        let (tw, th) = (96, 72);
        for (prior, sizes) in [
            (plain, vec![9; 4]),
            (Prior { noise_rb: [3.7, 3.7], ..plain }, vec![9; 4]),
            (Prior { noise_rb: [1.9, 2.6], ..plain }, vec![18; 2]),
            (Prior { noise_rb: [1.9, 2.6], oriented: Some((0.7, 8.0)), ..plain }, vec![18; 2]),
        ] {
            let blocks = Blocks::of(&nz, &prior);
            assert_eq!(blocks.bins.iter().map(Vec::len).collect::<Vec<_>>(), sizes);
            for (i, &(block, place)) in blocks.at.iter().enumerate() {
                assert_eq!(blocks.bins[block][place], i);
                assert_eq!(blocks.before(i), &blocks.bins[block][..place]);
            }
            for (u0, v0) in [(0, 0), (3, 5), (15, 6), (7, 11)] {
                let mut whole = vec![C64::new(0.0, 0.0); 36 * 36];
                whole_matrix(tw, th, &nz, &prior, u0, v0, &mut whole);
                let mut by_block = whole.clone();
                // Nothing between two blocks.
                for i in 0..36 {
                    for j in 0..36 {
                        if blocks.at[i].0 != blocks.at[j].0 {
                            assert_eq!(whole[i * 36 + j], C64::new(0.0, 0.0), "{i} and {j} are tied");
                        }
                    }
                }
                cholesky(&mut whole, 36);
                cholesky_blocks(&mut by_block, &blocks);
                for i in 0..36 {
                    for j in 0..=i {
                        let (a, b) = (whole[i * 36 + j], by_block[i * 36 + j]);
                        assert!(
                            a.re.to_bits() == b.re.to_bits() && a.im.to_bits() == b.im.to_bits()
                                || a == b && a.norm() == 0.0,
                            "{i},{j}: {a} and {b}"
                        );
                    }
                }
            }
        }
    }

    /// The carriers the module's header names, with their amplitudes, and
    /// no others; the model `L + C1·pg + C2·pd` gives back every photosite.
    #[test]
    fn the_tile_has_the_carriers_the_header_names() {
        let t = fuji();
        let p = t.pattern();
        assert!((p.g - 5.0 / 9.0).abs() < 1e-15);
        for l in 0..6 {
            for k in 0..6 {
                let (a1, a2) = (p.a1[l][k].norm(), p.a2[l][k].norm());
                let third = |i: usize| i == 2 || i == 4;
                let want1 = match (third(k), third(l), k, l) {
                    (true, true, ..) => 2.0 / 9.0,
                    (true, false, _, 0) | (false, true, 0, _) => 1.0 / 9.0,
                    _ => 0.0,
                };
                let sixth = |i: usize| i == 1 || i == 5;
                let want2 = if (k == 3 && sixth(l)) || (l == 3 && sixth(k)) { 1.0 / 3.0 } else { 0.0 };
                assert!((a1 - want1).abs() < 1e-12, "a1 at ({k},{l}): {a1}");
                assert!((a2 - want2).abs() < 1e-12, "a2 at ({k},{l}): {a2}");
            }
        }
        let (r, g, b) = (0.7, 0.4, 0.2);
        let (l, c1, c2) = (p.g * g + (1.0 - p.g) * (r + b) / 2.0, g - (r + b) / 2.0, (r - b) / 2.0);
        for y in 0..6 {
            for x in 0..6 {
                let want = match t.0[y][x] {
                    Color::R => r,
                    Color::G => g,
                    Color::B => b,
                };
                assert!((l + c1 * p.pg[y][x] + c2 * p.pd[y][x] - want).abs() < 1e-15);
            }
        }
    }

    /// A flat colour separates exactly, whatever the weighting, and its
    /// quadrature is empty.
    #[test]
    fn a_flat_colour_is_exact() {
        let t = fuji().shifted(2, 2);
        let (w, h) = (154, 121);
        assert!(t.mirrors(w, h));
        let (r, g, b) = (0.6, 0.3, 0.1);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                rgb.set(x, y, r, g, b);
            }
        }
        let m = mosaic_of(&rgb, &t);
        for weight in [Weighting::Fixed, Weighting::Quadrature, Weighting::Energy] {
            let p =
                XParams { weight, c1_axis: Some(Band { along: 0.08, across: 0.12 }), ..Default::default() };
            let s = separate_xtrans(&m, &t, &p);
            let out = s.rgb();
            for y in 0..h {
                for x in 0..w {
                    assert!((out.r.at(x, y) - r).abs() < 1e-12, "{weight:?} {}", out.r.at(x, y));
                    assert!((out.g.at(x, y) - g).abs() < 1e-12, "{weight:?}");
                    assert!((out.b.at(x, y) - b).abs() < 1e-12, "{weight:?}");
                }
            }
            for c in copies_whole(&m, &t, &p) {
                assert!(c.im.data.iter().all(|v| v.abs() < 1e-12), "{}", c.name);
            }
        }
    }

    /// Tiles give what one tile over the whole frame gives, up to what the
    /// filters' tails carry across the margin.
    #[test]
    fn tiles_agree_with_the_whole_frame() {
        let t = fuji().shifted(2, 2);
        let (w, h) = (304, 211);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f64 * 0.05, y as f64 * 0.04);
                rgb.set(x, y, 0.5 + 0.3 * fx.sin(), 0.5 + 0.3 * (fx + fy).cos(), 0.4 + 0.2 * fy.sin());
            }
        }
        let m = mosaic_of(&rgb, &t);
        let whole = separate_xtrans(&m, &t, &XParams { tile: 6000, ..Default::default() });
        let tiled = separate_xtrans(&m, &t, &XParams { tile: 96, ..Default::default() });
        let worst =
            whole.lum.data.iter().zip(&tiled.lum.data).map(|(a, b)| (a - b).abs()).fold(0.0f64, f64::max);
        assert!(worst < 2e-3, "{worst}");
    }

    /// The least-squares demultiplexer returns a smooth, strongly coloured
    /// picture to a part in a thousand, on the X-Trans tile and on a Bayer
    /// one, and what it gives adds up to the mosaic exactly. The frame's
    /// edge is its weak place: the mirrored continuation has a kink there,
    /// and the outermost pixels are off by up to 1.2 % (measured; the
    /// bounds below are those figures with room, not a requirement).
    #[test]
    fn least_squares_returns_a_smooth_picture() {
        let (w, h) = (304, 211);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f64 * 0.02, y as f64 * 0.015);
                rgb.set(x, y, 0.5 + 0.3 * fx.sin(), 0.5 + 0.3 * (fx + fy).cos(), 0.4 + 0.2 * fy.sin());
            }
        }
        let bayer = XTile::from_name("RGRGRGGBGBGBRGRGRGGBGBGBRGRGRGGBGBGB").unwrap();
        for t in [fuji().shifted(2, 2), bayer] {
            assert!(t.mirrors(w, h));
            let m = mosaic_of(&rgb, &t);
            let p = XParams { lmmse: Some(Prior::default()), ..Default::default() };
            let out = separate_xtrans(&m, &t, &p).rgb();
            let (mut edge, mut inner) = (0.0f64, 0.0f64);
            for y in 0..h {
                for x in 0..w {
                    let e = (out.r.at(x, y) - rgb.r.at(x, y))
                        .abs()
                        .max((out.g.at(x, y) - rgb.g.at(x, y)).abs())
                        .max((out.b.at(x, y) - rgb.b.at(x, y)).abs());
                    if x >= 8 && y >= 8 && x < w - 8 && y < h - 8 {
                        inner = inner.max(e);
                    } else {
                        edge = edge.max(e);
                    }
                    // The photosite's own channel is the photosite.
                    let own = match t.color_at(x as isize, y as isize) {
                        Color::R => out.r.at(x, y),
                        Color::G => out.g.at(x, y),
                        Color::B => out.b.at(x, y),
                    };
                    assert!((own - m.at(x, y)).abs() < 1e-12);
                }
            }
            assert!(inner < 1e-3, "{inner}");
            assert!(edge < 2e-2, "{edge}");
        }
    }

    /// The search finds the lens the picture was taken through and the
    /// share of its colour, from the mosaic alone.
    #[test]
    fn the_prior_is_found_on_the_mosaic() {
        let (w, h) = (304, 211);
        let mut rng = crate::rng::Rng::new(7);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let l = 0.5 + 0.1 * rng.gaussian();
                rgb.set(x, y, l + 0.02 * rng.gaussian(), l, l + 0.02 * rng.gaussian());
            }
        }
        let lens = 1.0;
        let blur = |p: &Plane| lowpass(p, &gaussian_kernel(lens));
        let rgb = Rgb { r: blur(&rgb.r), g: blur(&rgb.g), b: blur(&rgb.b) };
        let t = fuji().shifted(2, 2);
        let m = mosaic_of(&rgb, &t);
        let found =
            fit_prior(&m, &t, &XParams::default(), Prior { lens: 0.3, ..Prior::default() }, 1, [true; 6]);
        assert!((found.lens - lens).abs() < 0.15, "{found:?}");
        assert!(found.chroma[0] < 0.2 && found.chroma[1] < 0.2, "{found:?}");
    }

    /// The same under heavy noise: lens and noise are both found.
    #[test]
    fn the_prior_is_found_under_noise() {
        let (w, h) = (304, 211);
        let mut rng = crate::rng::Rng::new(7);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let l = 0.5 + 0.1 * rng.gaussian();
                rgb.set(x, y, l + 0.02 * rng.gaussian(), l, l + 0.02 * rng.gaussian());
            }
        }
        let lens = 1.0;
        let blur = |p: &Plane| lowpass(p, &gaussian_kernel(lens));
        let rgb = Rgb { r: blur(&rgb.r), g: blur(&rgb.g), b: blur(&rgb.b) };
        let t = fuji().shifted(2, 2);
        let mut m = mosaic_of(&rgb, &t);
        m.data.iter_mut().for_each(|v| *v += 0.01 * rng.gaussian());
        let found =
            fit_prior(&m, &t, &XParams::default(), Prior { lens: 0.3, ..Prior::default() }, 1, [true; 6]);
        eprintln!("{found:?}");
        assert!((found.lens - lens).abs() < 0.2, "{found:?}");
        assert!(found.noise > 1e-3, "{found:?}");
    }

    /// What one prior gives on a tile.
    struct TileEstimate {
        c1: Plane,
        c2: Plane,
        /// `m·(G⁻¹m)` per pixel: how improbable the mosaic is there under
        /// the prior, before the prior's level is set.
        energy: Plane,
        /// `log det G` per pixel of the tile.
        logdet: f64,
    }

    /// The demultiplexer of one tile as it is written down: every set's
    /// system built and solved on the spot, the three spectra taken back
    /// one by one.
    fn tile_direct(
        m: &Plane,
        tile: &XTile,
        prior: &Prior,
        ox: isize,
        oy: isize,
        tw: usize,
        th: usize,
    ) -> TileEstimate {
        let fft = Fft2::new(tw, th);
        let spec = spectrum(m, &fft, ox, oy);
        let nz = carrier_lists(&tile.shifted(ox, oy).pattern());
        let own = own_noise(prior, &nz);
        let (qw, qh) = (tw / 6, th / 6);
        let zero = C64::new(0.0, 0.0);
        let mut z = vec![vec![zero; tw * th]; 3];
        let mut g = vec![zero; 36 * 36];
        let mut logdet = 0.0;
        for v0 in 0..qh {
            for u0 in 0..qw {
                let mut y = [zero; 36];
                set_spectrum(&spec, tw, th, u0, v0, &mut y);
                let sc = whole_matrix(tw, th, &nz, prior, u0, v0, &mut g);
                solve_hermitian(&mut g, &mut y, 36);
                logdet += (0..36).map(|i| 2.0 * g[i * 36 + i].re.ln()).sum::<f64>();
                for b in 0..6 {
                    for a in 0..6 {
                        let at = (v0 + b * qh) * tw + u0 + a * qw;
                        let mut sums = [zero; 2];
                        for (sum, list) in sums.iter_mut().zip(&nz) {
                            for &(k, l, ak) in list {
                                *sum += ak.conj() * y[((b + l) % 6) * 6 + (a + k) % 6];
                            }
                        }
                        let bin = b * 6 + a;
                        z[0][at] = sums[0] * sc[0][bin];
                        z[1][at] = sums[1] * (sc[1][bin] + own[0]) - sums[0] * own[1] + y[bin] * own[2];
                        z[2][at] = y[b * 6 + a];
                    }
                }
            }
        }
        let mut planes = z.into_iter().map(|mut z| {
            fft.run(&mut z, true);
            Plane::from_vec(tw, th, z.iter().map(|c| c.re).collect())
        });
        let (c1, c2, mut energy) = (planes.next().unwrap(), planes.next().unwrap(), planes.next().unwrap());
        for y in 0..th {
            for x in 0..tw {
                let v = m.row(reflect(oy + y as isize, m.height))[reflect(ox + x as isize, m.width)];
                energy.row_mut(y)[x] *= v;
            }
        }
        TileEstimate { c1, c2, energy, logdet: logdet / (tw * th) as f64 }
    }

    /// A mosaic of noise with some colour in it, and its tile.
    pub(super) fn noisy_mosaic(w: usize, h: usize, seed: u64) -> (Plane, XTile) {
        let mut rng = crate::rng::Rng::new(seed);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let l = 0.4 + 0.1 * rng.gaussian();
                rgb.set(x, y, l + 0.05 * rng.gaussian(), l, l + 0.05 * rng.gaussian());
            }
        }
        let t = fuji().shifted(1, 4);
        (mosaic_of(&rgb, &t), t)
    }

    /// A prior factored once and applied to six tiles gives on each what
    /// building and solving every set's system on the spot gives: for a
    /// plain prior, an oriented one and one with more noise on red and
    /// blue, each in the room of the one before, at
    /// origins that are not the tile's, on windows that are not square,
    /// with an even and an odd number of sets each way.
    #[test]
    fn a_ready_prior_gives_the_direct_estimate() {
        let (m, t) = noisy_mosaic(150, 110, 11);
        let plain = Prior { noise: 1e-2, lens: 0.5, ..Prior::default() };
        let far = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        let most = |a: &[f64]| a.iter().map(|v| v.abs()).fold(0.0, f64::max);
        let (re, im) = (
            |z: &[C64]| z.iter().map(|c| c.re).collect::<Vec<_>>(),
            |z: &[C64]| z.iter().map(|c| c.im).collect::<Vec<_>>(),
        );
        for (tw, th) in [(96, 72), (90, 66)] {
            let (ox, oy) = (18isize, -12isize);
            let at: Vec<(isize, isize)> = (0..6).map(|i| (ox + 30 * (i % 3), oy + 18 * i)).collect();
            let mut ready = Ready::new(&Prior::default(), &t.shifted(ox, oy), tw, th);
            let specs = spectra(&m, &ready.fft, &at);
            let mut work = Work::new(at.len(), true, tw, th);
            let mut bare = Work::new(at.len(), false, tw, th);
            let coloured = Prior { noise_rb: [1.9, 2.6], ..plain };
            for prior in [plain, Prior { oriented: Some((0.7, 8.0)), ..plain }, coloured] {
                ready.set(&prior);
                tiles_lmmse(&ready, &specs, &mut work);
                tiles_lmmse(&ready, &specs, &mut bare);
                for (i, &(ox, oy)) in at.iter().enumerate() {
                    let direct = tile_direct(&m, &t, &prior, ox, oy, tw, th);
                    assert!(most(&direct.c1.data) > 1e-3 && most(&direct.c2.data) > 1e-3);
                    let (c1, c2) = (re(work.chroma(i)), im(work.chroma(i)));
                    assert!(far(&direct.c1.data, &c1) < 1e-10, "c1 {}", far(&direct.c1.data, &c1));
                    assert!(far(&direct.c2.data, &c2) < 1e-10, "c2 {}", far(&direct.c2.data, &c2));
                    let mut e = vec![0.0; tw * th];
                    work.energy(i, &m, (ox, oy), tw, &mut e);
                    let scale = most(&direct.energy.data);
                    assert!(
                        far(&direct.energy.data, &e) < 1e-10 * scale,
                        "energy {}",
                        far(&direct.energy.data, &e)
                    );
                    assert!(
                        (direct.logdet - ready.logdet).abs() < 1e-10,
                        "{} {}",
                        direct.logdet,
                        ready.logdet
                    );
                    assert_eq!(bare.chroma(i), work.chroma(i));
                }
            }
        }
    }

    /// A prior's estimate with each block of a set solved by itself is,
    /// to the last bit, the estimate with the 36 bins solved as one.
    #[test]
    fn the_blocks_estimate_is_the_wholes() {
        let (m, t) = noisy_mosaic(150, 110, 11);
        let plain = Prior { noise: 1e-2, lens: 0.5, ..Prior::default() };
        let (tw, th) = (96, 72);
        let (ox, oy) = (18isize, -12isize);
        let at: Vec<(isize, isize)> = (0..6).map(|i| (ox + 30 * (i % 3), oy + 18 * i)).collect();
        let mut ready = Ready::new(&plain, &t.shifted(ox, oy), tw, th);
        let specs = spectra(&m, &ready.fft, &at);
        let mut by_block = Work::new(at.len(), true, tw, th);
        let mut whole = Work::new(at.len(), true, tw, th);
        let bits = |w: &Work| -> Vec<[u64; 2]> {
            w.bufs.iter().flatten().map(|c| [(c.re + 0.0).to_bits(), (c.im + 0.0).to_bits()]).collect()
        };
        for (prior, blocks) in [
            (plain, 4),
            (Prior { noise_rb: [3.0, 3.0], ..plain }, 4),
            (Prior { noise_rb: [1.9, 2.6], oriented: Some((0.7, 8.0)), ..plain }, 2),
        ] {
            ready.set(&prior);
            assert_eq!(ready.blocks.bins.len(), blocks);
            tiles_lmmse(&ready, &specs, &mut by_block);
            let logdet = ready.logdet;
            ready.set_in(&prior, Blocks::whole());
            tiles_lmmse(&ready, &specs, &mut whole);
            assert_eq!(logdet.to_bits(), ready.logdet.to_bits());
            assert!(whole.bufs.iter().flatten().all(|c| c.re.is_finite() && c.im.is_finite()));
            assert!(whole.bufs.iter().flatten().any(|c| c.norm() > 1e-3));
            assert!(bits(&by_block) == bits(&whole), "{} blocks", blocks);
        }
    }

    /// The count of a colour's photosites laid down from six rows is, to
    /// the last bit, the low-pass of the colour's places: on frames
    /// higher than the Gaussian's reach, as high, and lower, at origins
    /// that are not the tile's.
    #[test]
    fn the_count_of_a_colours_photosites_is_its_low_pass() {
        let bits = |p: &Plane| p.data.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        let reach = 2 * gaussian_kernel(SLOW).len() / 2;
        for (w, h) in [(40, reach + 37), (7, reach + 1), (13, reach), (31, reach - 5), (20, 9), (5, 1)] {
            for (dx, dy) in [(0, 0), (1, 4)] {
                let t = fuji().shifted(dx, dy);
                for c in [Color::R, Color::G, Color::B] {
                    let (fast, plain) = (count_on(&t, c, w, h), sum_on(None, &t, c, w, h));
                    assert_eq!(bits(&fast), bits(&plain), "{w}x{h} at ({dx}, {dy})");
                }
            }
        }
    }

    /// A mosaic with two colours, hard edges between them and noise on
    /// it, some priors that tell such places apart, and the tile.
    fn edged_mosaic(w: usize, h: usize, seed: u64) -> (Plane, XTile, Vec<Prior>) {
        let mut rng = crate::rng::Rng::new(seed);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f64 - 0.4 * w as f64, y as f64 - 0.5 * h as f64);
                let inside = dx * dx + dy * dy < 0.09 * (w * w) as f64 || (x + 2 * y) % 23 < 4;
                let [r, g, b] = if inside { [0.7, 0.3, 0.2] } else { [0.2, 0.45, 0.6] };
                let n = 0.02 * rng.gaussian();
                rgb.set(x, y, r + n + 0.02 * rng.gaussian(), g + n, b + n + 0.02 * rng.gaussian());
            }
        }
        let t = fuji().shifted(1, 4);
        let base = Prior { noise: 1e-2, lens: 0.5, noise_rb: [1.9, 2.6], ..Prior::default() };
        let colour = |f: f64| Prior { chroma: [base.chroma[0] * f, base.chroma[1] * f], ..base };
        let priors = vec![
            base,
            colour(0.25),
            colour(4.0),
            Prior { oriented: Some((0.7, 8.0)), ..colour(4.0) },
            Prior { oriented: Some((2.1, 8.0)), noise_rb: [1.0, 1.0], ..base },
        ];
        (mosaic_of(&rgb, &t), t, priors)
    }

    /// The frames, tiles and windows of evidence the two ways through a
    /// bank are held against each other on: tiles cut in several strips
    /// and a narrow one beside them; more tiles than a batch has, the
    /// last batch with one; seven tiles, which are two groups and an odd
    /// number in the second; one tile wider than the frame, its window
    /// mirrored at every edge; and evidence that reaches to the margin's
    /// last pixel.
    fn bank_cases() -> Vec<(usize, usize, XParams, Selection)> {
        let cut = |tile: usize, margin: usize| XParams { tile, margin, ..XParams::default() };
        let plain = Selection::default();
        vec![
            (300, 130, cut(240, 24), plain),
            (300, 130, cut(240, 24), Selection { bias: 0.3, ..plain }),
            (150, 110, cut(48, 24), plain),
            (110, 100, cut(48, 24), Selection { sigma: 8.0, ..plain }),
            (330, 40, cut(48, 24), plain),
            (40, 30, XParams::default(), plain),
        ]
    }

    /// One tile taken through the priors by itself has the chrominances
    /// the whole frame has on it, to the last bit: a tile inside the
    /// frame, and the one at its corner, which is cut on two sides.
    #[test]
    fn a_tile_by_itself_is_the_frames_tile() {
        let (m, t, priors) = edged_mosaic(150, 110, 7);
        let p = XParams { tile: 48, margin: 24, ..XParams::default() };
        let sel = Selection { bias: 0.3, ..Selection::default() };
        let weigher = Weigher::of(&sel);
        let frame = bank_by_planes(&m, &t, &p, &priors, &sel, weigher, &|_| {});
        for origin @ (x0, y0) in [(48, 48), (144, 96)] {
            let mut ready = Ready::new(&priors[0], &t.shifted(-24, -24), 96, 96);
            let mut tile = ByPlanes::new(&m, &p, &sel, weigher, &[origin], &ready);
            for (k, q) in priors.iter().enumerate() {
                if k > 0 {
                    ready.set(q);
                }
                tile.add(&ready);
            }
            let (c1, c2, nx) = tile.chroma(0);
            assert_eq!((nx, c1.len() / nx), (48.min(150 - x0), 48.min(110 - y0)));
            for (y, (row1, row2)) in c1.chunks(nx).zip(c2.chunks(nx)).enumerate() {
                assert!(
                    row1 == &frame.c1.row(y0 + y)[x0..x0 + nx] && row2 == &frame.c2.row(y0 + y)[x0..x0 + nx]
                );
            }
        }
    }

    /// The pace is the mean of the priors after the first, by tile and
    /// by pixel, and a frame is its tiles and its pixels.
    #[test]
    fn the_pace_is_of_the_priors_after_the_first() {
        let spent = [[9.0, 9.0, 9.0], [0.25, 2.0, 12.0], [0.75, 6.0, 20.0]];
        let pace = Pace::of(&spent, 4, 16_000_000).expect("three priors");
        assert_eq!(pace, Pace { factor: 0.5, tile: 1.0, pixel: 1e-6 });
        assert_eq!(Pace::of(&spent[..1], 4, 16_000_000), None);
        assert_eq!(Pace::of(&[], 4, 16_000_000), None);
        // Six tiles, two of them cut, on 250 x 150 pixels.
        let p = XParams { tile: 96, margin: 24, ..XParams::default() };
        assert_eq!(pace.prior(&Plane::zeros(250, 150), &p), 0.5 + 6.0 + 0.0375);
    }

    /// The processor's pace is measured on a frame of four whole tiles
    /// and more, and kept: the next that asks gets the same, and after
    /// the bank has gone over a frame, what that took. A frame too
    /// small, a single prior or evidence that reaches beyond the margin
    /// have none.
    #[test]
    fn the_processors_pace_is_measured_once() {
        // Tiles no other test cuts, so that the pace kept is this one's.
        let p = XParams { tile: 102, margin: 30, ..XParams::default() };
        let sel = Selection::default();
        let (m, t, priors) = edged_mosaic(260, 210, 7);
        assert_eq!(Pace::kept(pace_of(&m, &p, &sel)), None);
        let pace = bank_pace(&m, &t, &p, &priors, &sel).expect("four whole tiles");
        assert!(pace.factor > 0.0 && pace.tile > 0.0 && pace.pixel > 0.0, "{pace:?}");
        assert_eq!(bank_pace(&m, &t, &p, &priors, &sel), Some(pace));
        separate_bank_watched(&m, &t, &p, &priors, &sel, &|_| {});
        let after = bank_pace(&m, &t, &p, &priors, &sel).expect("kept");
        assert!(after != pace && after.factor > 0.0 && after.tile > 0.0 && after.pixel > 0.0, "{after:?}");

        let (small, t) = noisy_mosaic(203, 210, 3);
        assert_eq!(bank_pace(&small, &t, &p, &priors, &sel), None);
        assert_eq!(bank_pace(&m, &t, &p, &priors[..1], &sel), None);
        assert_eq!(bank_pace(&m, &t, &p, &priors, &Selection { sigma: 12.0, ..sel }), None);
    }

    fn chroma_bits(s: &XSeparation) -> Vec<u64> {
        s.c1.data.iter().chain(&s.c2.data).chain(&s.lum.data).map(|v| (v + 0.0).to_bits()).collect()
    }

    fn chroma_far(a: &XSeparation, b: &XSeparation) -> f64 {
        let far =
            |a: &Plane, b: &Plane| a.data.iter().zip(&b.data).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        far(&a.c1, &b.c1).max(far(&a.c2, &b.c2)).max(far(&a.lum, &b.lum))
    }

    /// A bank weighed as the columns come back gives, to the last bit,
    /// what it gives with every tile transformed whole and its evidence
    /// low-passed as a plane: with the weights as powers and as
    /// exponentials, on every case of [`bank_cases`].
    #[test]
    fn a_bank_by_columns_is_the_bank_by_planes() {
        for (w, h, p, sel) in bank_cases() {
            let (m, t, priors) = edged_mosaic(w, h, 7);
            assert!(gaussian_kernel(sel.sigma).len() / 2 <= p.margin);
            for weigher in
                [Weigher::of(&sel), Weigher::Logs { sharp: sel.sharp }, Weigher::Logs { sharp: 7.0 }]
            {
                let planes = bank_by_planes(&m, &t, &p, &priors, &sel, weigher, &|_| {});
                let columns = bank_by_columns(&m, &t, &p, &priors, &sel, (weigher, false), &|_| {}, None);
                assert!(planes.c1.data.iter().chain(&planes.c2.data).all(|v| v.is_finite()));
                assert!(planes.c1.data.iter().any(|v| v.abs() > 1e-2));
                assert!(chroma_bits(&planes) == chroma_bits(&columns), "{w}x{h} {p:?} {sel:?} {weigher:?}");
            }
        }
    }

    /// Two tiles' `G⁻¹m` taken back by one transform are each what its
    /// own transform gives, but for the rounding, which the weights
    /// raise to their power: the bank is the same to 10⁻¹⁰ of a mosaic
    /// of some 0.5 (measured: 6·10⁻¹³ at the most).
    #[test]
    fn two_tiles_evidence_in_one_buffer_is_each_ones_own() {
        for (w, h, p, sel) in bank_cases() {
            let (m, t, priors) = edged_mosaic(w, h, 7);
            for weigher in [Weigher::of(&sel), Weigher::Logs { sharp: 7.0 }] {
                let each = bank_by_columns(&m, &t, &p, &priors, &sel, (weigher, false), &|_| {}, None);
                let paired = bank_by_columns(&m, &t, &p, &priors, &sel, (weigher, true), &|_| {}, None);
                let far = chroma_far(&each, &paired);
                assert!(far < 1e-10, "{w}x{h} {p:?} {sel:?} {weigher:?}: {far}");
            }
        }
    }

    /// The weights as whole powers are the weights as exponentials of
    /// logarithms: the bank is the same to 10⁻¹² (measured: 3·10⁻¹⁶), and
    /// they are taken where `sharp/2` is a whole number and nowhere else.
    #[test]
    fn whole_powers_weigh_as_the_logarithms_do() {
        let of = |sharp: f64| Weigher::of(&Selection { sharp, ..Selection::default() });
        assert_eq!(of(20.0), Weigher::Powers { power: 10, least: (-4.2f64).exp() });
        assert!(matches!(of(2.0), Weigher::Powers { power: 1, .. }));
        for sharp in [0.0, 1.0, 7.0, 20.5, 130.0, f64::INFINITY] {
            assert_eq!(of(sharp), Weigher::Logs { sharp }, "{sharp}");
        }
        for (r, n) in [(0.83f64, 10u32), (1.7, 1), (0.5, 64), (3.0, 0), (0.999, 37)] {
            let plain = r.powi(n as i32);
            assert!((raised(r, n) - plain).abs() <= 1e-14 * plain, "{r}^{n}");
        }
        for (w, h, p, sel) in bank_cases() {
            let (m, t, priors) = edged_mosaic(w, h, 7);
            for sel in [sel, Selection { sharp: 6.0, ..sel }] {
                let powers = Weigher::of(&sel);
                assert!(matches!(powers, Weigher::Powers { .. }));
                let logs = Weigher::Logs { sharp: sel.sharp };
                let a = bank_by_planes(&m, &t, &p, &priors, &sel, powers, &|_| {});
                let b = bank_by_planes(&m, &t, &p, &priors, &sel, logs, &|_| {});
                let far = chroma_far(&a, &b);
                assert!(far < 1e-12, "{w}x{h} {p:?} {sel:?}: {far}");
            }
        }
    }

    /// Evidence that reaches beyond a tile's margin is gathered on the
    /// whole tile: the bank is then the bank by planes.
    #[test]
    fn evidence_beyond_the_margin_is_gathered_on_the_whole_tile() {
        let (m, t, priors) = edged_mosaic(150, 110, 7);
        let p = XParams { tile: 48, margin: 24, ..XParams::default() };
        let sel = Selection { sigma: 9.0, ..Selection::default() };
        assert!(gaussian_kernel(sel.sigma).len() / 2 > p.margin);
        let bank = separate_bank(&m, &t, &p, &priors, &sel);
        let planes = bank_by_planes(&m, &t, &p, &priors, &sel, Weigher::of(&sel), &|_| {});
        assert!(chroma_bits(&bank) == chroma_bits(&planes));
    }

    /// The evidence counts what counting every set of every window on its
    /// own gives: where the stride takes a row's mirror too, and where it
    /// does not.
    #[test]
    fn the_evidence_is_the_sum_over_every_set() {
        let (m, t) = noisy_mosaic(150, 110, 5);
        let (tw, th) = (96, 72);
        let at = [(18isize, -12isize), (48, 6), (-6, 30)];
        let specs = spectra(&m, &Fft2::new(tw, th), &at);
        let nz = carrier_lists(&t.shifted(18, -12).pattern());
        let plain = Prior { noise: 1e-2, lens: 0.5, ..Prior::default() };
        for prior in [plain, Prior { oriented: Some((0.7, 8.0)), ..plain }] {
            for stride in [1, 2, 4, 5] {
                let (mut q, mut d, mut n) = (0.0, 0.0, 0.0);
                let mut g = vec![C64::new(0.0, 0.0); 36 * 36];
                for spec in &specs {
                    for v0 in (0..th / 6).step_by(stride) {
                        for u0 in (0..tw / 6).step_by(stride) {
                            if u0 == 0 && v0 == 0 {
                                continue;
                            }
                            let mut y = [C64::new(0.0, 0.0); 36];
                            set_spectrum(spec, tw, th, u0, v0, &mut y);
                            let x = y;
                            whole_matrix(tw, th, &nz, &prior, u0, v0, &mut g);
                            solve_hermitian(&mut g, &mut y, 36);
                            // y·G⁻¹y, and log det G from the factor left in `g`.
                            q += x.iter().zip(&y).map(|(a, b)| (a.conj() * b).re).sum::<f64>();
                            d += (0..36).map(|i| 2.0 * g[i * 36 + i].re.ln()).sum::<f64>();
                            n += 36.0;
                        }
                    }
                }
                let direct = -(n * (q / n).ln() + d) / n;
                let found = evidence(&Samples::of(&specs, tw, th, nz.clone(), stride), &prior);
                assert!((direct - found).abs() < 1e-10, "stride {stride}: {direct} {found}");
            }
        }
    }

    /// Noise with one variance on green and others on red and blue: the
    /// system holds what the variances' own transform gives, bin against
    /// bin, at a tile's origin that is not the tile's.
    #[test]
    fn the_noise_of_each_colour_is_in_the_system() {
        let t = fuji().shifted(1, 4);
        let nz = carrier_lists(&t.pattern());
        let (wr, wb) = (1.9, 2.6);
        let plain = Prior { noise: 0.3, lens: 0.5, ..Prior::default() };
        let coloured = Prior { noise_rb: [wr, wb], ..plain };
        let zero = C64::new(0.0, 0.0);
        let (mut g0, mut g1) = (vec![zero; 36 * 36], vec![zero; 36 * 36]);
        whole_matrix(96, 72, &nz, &plain, 3, 5, &mut g0);
        whole_matrix(96, 72, &nz, &coloured, 3, 5, &mut g1);
        let variance = |x: usize, y: usize| match t.0[y][x] {
            Color::R => wr,
            Color::G => 1.0,
            Color::B => wb,
        };
        for i in 0..36 {
            for j in 0..36 {
                let (k, l) = ((6 + i % 6 - j % 6) % 6, (6 + i / 6 - j / 6) % 6);
                let mut want = zero;
                for y in 0..6 {
                    for x in 0..6 {
                        let ph = -2.0 * PI * ((k * x + l * y) % 6) as f64 / 6.0;
                        want += C64::from_polar((variance(x, y) - 1.0) / 36.0, ph);
                    }
                }
                let found = g1[i * 36 + j] - g0[i * 36 + j];
                assert!((found - want * plain.noise).norm() < 1e-12, "({i},{j}): {found} {want}");
            }
        }
    }

    /// A smooth picture under noise that is 1.9 times the green's in
    /// variance on red and 2.6 times on blue. Searched as if the noise
    /// were one, the excess is taken for colour, a `C2` at every
    /// frequency, which is red and blue photosites that scatter more than
    /// the green ones: its share comes out at 3.9. Searched with the two
    /// factors it is noise, the share is 0.05, and the mosaic is the more
    /// probable for it.
    #[test]
    fn noise_on_red_and_blue_is_not_taken_for_colour() {
        let (w, h) = (304, 211);
        let mut rng = crate::rng::Rng::new(3);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let l = 0.5 + 0.1 * rng.gaussian();
                rgb.set(x, y, l + 0.03 * rng.gaussian(), l, l + 0.03 * rng.gaussian());
            }
        }
        let blur = |p: &Plane| lowpass(p, &gaussian_kernel(2.0));
        let rgb = Rgb { r: blur(&rgb.r), g: blur(&rgb.g), b: blur(&rgb.b) };
        let t = fuji().shifted(2, 2);
        let mut m = mosaic_of(&rgb, &t);
        let (wr, wb) = (1.9f64, 2.6f64);
        for y in 0..h {
            for x in 0..w {
                let s = match t.color_at(x as isize, y as isize) {
                    Color::R => wr.sqrt(),
                    Color::G => 1.0,
                    Color::B => wb.sqrt(),
                };
                m.row_mut(y)[x] += 0.02 * s * rng.gaussian();
            }
        }
        let p = XParams::default();
        let one = fit_prior(&m, &t, &p, Prior { lens: 0.3, ..Prior::default() }, 1, [true; 6]);
        let two =
            fit_prior(&m, &t, &p, Prior { lens: 0.3, noise_rb: [wr, wb], ..Prior::default() }, 1, [true; 6]);
        eprintln!("{one:?}\n{two:?}");
        let fft = Fft2::new(96, 96);
        let specs = spectra(&m, &fft, &[(0, 0), (96, 0), (0, 96), (96, 96), (192, 96)]);
        let samples = Samples::of(&specs, 96, 96, carrier_lists(&t.pattern()), 1);
        let (e1, e2) = (evidence(&samples, &one), evidence(&samples, &two));
        eprintln!("{e1} {e2}");
        assert!(e2 > e1, "{e1} {e2}");
        assert!(one.chroma[1] > 1.0 && two.chroma[1] < 0.2, "{one:?} {two:?}");
        // The factors given are the noise's own: their power is 1.
        let power = [two.noise_rb[0].ln() / wr.ln(), two.noise_rb[1].ln() / wb.ln()];
        assert!(power.iter().all(|v| (v - 1.0).abs() < 0.15), "{power:?}");
    }

    /// The same picture under one noise for all, searched with the same
    /// factors given: their power comes out as none.
    #[test]
    fn a_balance_the_noise_does_not_have_is_not_taken() {
        let (w, h) = (304, 211);
        let mut rng = crate::rng::Rng::new(3);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let l = 0.5 + 0.1 * rng.gaussian();
                rgb.set(x, y, l + 0.03 * rng.gaussian(), l, l + 0.03 * rng.gaussian());
            }
        }
        let blur = |p: &Plane| lowpass(p, &gaussian_kernel(2.0));
        let rgb = Rgb { r: blur(&rgb.r), g: blur(&rgb.g), b: blur(&rgb.b) };
        let t = fuji().shifted(2, 2);
        let mut m = mosaic_of(&rgb, &t);
        m.data.iter_mut().for_each(|v| *v += 0.02 * rng.gaussian());
        let start = Prior { lens: 0.3, noise_rb: [1.9, 2.6], ..Prior::default() };
        let found = fit_prior(&m, &t, &XParams::default(), start, 1, [true; 6]);
        eprintln!("{found:?}");
        assert!(found.noise_rb.iter().all(|v| (v - 1.0).abs() < 0.05), "{found:?}");
    }

    /// With what is slow held the photosites are still the mosaic's, and
    /// a flat colour is exact, under a prior with much noise too.
    #[test]
    fn the_slow_picture_held_gives_back_the_mosaic() {
        let (m, t) = noisy_mosaic(150, 110, 9);
        let m = Curve::Srgb.mosaic(&m);
        let priors = [Prior { noise: 1e-2, lens: 0.5, ..Prior::default() }];
        let p = XParams::default();
        let s = separate_held(&m, &t, &p, &priors, &Selection::default(), &|_| {});
        let pat = t.pattern();
        for y in 0..m.height {
            for x in 0..m.width {
                let again = s.lum.at(x, y)
                    + s.c1.at(x, y) * pat.pg[y % 6][x % 6]
                    + s.c2.at(x, y) * pat.pd[y % 6][x % 6];
                assert!((again - m.at(x, y)).abs() < 1e-12, "({x},{y})");
            }
        }
        let (r, g, b) = (0.6, 0.3, 0.1);
        let mut rgb = Rgb::new(150, 110);
        for y in 0..110 {
            for x in 0..150 {
                rgb.set(x, y, r, g, b);
            }
        }
        let flat = mosaic_of(&rgb, &t);
        // More noise on red and blue: with the colour alone held, a share
        // of the level is taken for the noise of their photosites.
        let noisy = [Prior { noise: 30.0, noise_rb: [3.0, 3.0], ..Prior::default() }];
        let [mr, mg, mb] = colour_means(&flat, &t);
        let slow2 =
            Plane::from_vec(150, 110, (0..150 * 110).map(|i| (mr.data[i] - mb.data[i]) / 2.0).collect());
        let slow1 = Plane::from_vec(
            150,
            110,
            (0..150 * 110).map(|i| mg.data[i] - (mr.data[i] + mb.data[i]) / 2.0).collect(),
        );
        let level =
            separate_bank(&luminance(&flat, &t, &slow1, &slow2), &t, &p, &noisy, &Selection::default());
        let want = (r - b) / 2.0;
        let off = |c2: &Plane, add: Option<&Plane>| {
            let mut most = 0.0f64;
            for y in 12..110 - 12 {
                for x in 12..150 - 12 {
                    most = most.max((c2.at(x, y) + add.map_or(0.0, |a| a.at(x, y)) - want).abs());
                }
            }
            most
        };
        for prior in [&priors, &noisy] {
            let s = separate_held(&flat, &t, &p, prior, &Selection::default(), &|_| {});
            for (plane, want) in [(&s.c1, g - (r + b) / 2.0), (&s.c2, (r - b) / 2.0)] {
                let most = plane.data.iter().map(|v| (v - want).abs()).fold(0.0, f64::max);
                // Measured 6e-8 and 5e-16.
                assert!(most < 1e-6, "{most}");
            }
        }
        // Measured 6.8e-4.
        let colour_only = off(&level.c2, Some(&slow2));
        assert!(colour_only > 1e-4, "{colour_only}");
    }

    /// Two flat colours side by side, the second eight times the light of
    /// the first, under noise whose variance in light is the light's, and
    /// three times that on red and blue. Separated under the sRGB curve
    /// and taken back to light, red and blue are darker than their
    /// photosites and the picture is green, the dark half more than the
    /// bright one; lifted, each colour is its photosites' in both. The
    /// photosites' own values are not touched.
    #[test]
    fn the_means_in_light_are_the_photosites() {
        let (w, h, half) = (612, 240, 306);
        let t = fuji().shifted(2, 2);
        let mut rng = crate::rng::Rng::new(21);
        let dark = [0.020, 0.012, 0.016];
        let light = |x: usize, k: usize| if x < half { dark[k] } else { 8.0 * dark[k] };
        // The green's deviation is 0.012 under the curve in the dark half.
        let (grain, more) = (3.6e-4f64, [3.0f64, 1.0, 3.0]);
        let mut m = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                let k = t.color_at(x as isize, y as isize) as usize;
                m.row_mut(y)[x] = light(x, k) + (grain * more[k] * light(x, k)).sqrt() * rng.gaussian();
            }
        }
        let p = XParams::default();
        let priors = [Prior { noise: 30.0, noise_rb: [more[0], more[2]], ..Prior::default() }];
        let under = Curve::Srgb.mosaic(&m);
        let s = separate_held(&under, &t, &p, &priors, &Selection::default(), &|_| {});
        let before = s.mapped(|v| Curve::Srgb.back(v)).rgb();
        let mut after = Rgb { r: before.r.clone(), g: before.g.clone(), b: before.b.clone() };
        let lacks = hold_means(&mut after, &m, &t, Curve::Srgb);
        eprintln!("lacking {lacks:.6?} of {grain:.1e} times {more:?}");
        // The two halves, away from the frame's edges and from each other.
        for (name, from) in [("dark", 12), ("bright", half + 48)] {
            let inside =
                |x: usize, y: usize| (12..h - 12).contains(&y) && (from..from + half - 60).contains(&x);
            let mean = |of: &dyn Fn(usize, usize) -> Option<f64>| {
                let (mut sum, mut count) = (0.0, 0.0);
                for y in 0..h {
                    for x in 0..w {
                        if let Some(v) = of(x, y).filter(|_| inside(x, y)) {
                            sum += v;
                            count += 1.0;
                        }
                    }
                }
                sum / count
            };
            let lum = 5.0 / 9.0 * light(from, 1) + 4.0 / 9.0 * (light(from, 0) + light(from, 2)) / 2.0;
            // Each colour's mean in the picture less that of its own
            // photosites, by the luminance.
            let short = |rgb: &Rgb| {
                [0, 1, 2].map(|k| {
                    let plane = [&rgb.r, &rgb.g, &rgb.b][k];
                    let sites =
                        mean(&|x, y| (t.color_at(x as isize, y as isize) as usize == k).then(|| m.at(x, y)));
                    (mean(&|x, y| Some(plane.at(x, y))) - sites) / lum
                })
            };
            let (was, is) = (short(&before), short(&after));
            eprintln!("{name}: short of the photosites by {was:+.4?} of the luminance, lifted {is:+.4?}");
            // Measured −1.39, +0.02 and −1.37 % in the dark half and −0.19,
            // +0.00 and −0.15 % in the bright one; lifted −0.09, +0.08 and
            // +0.03 %, and −0.02, +0.01 and +0.03 %. Found 8.4, 0.7 and
            // 9.1·10⁻⁴, where the noise is 10.8, 3.6 and 10.8·10⁻⁴.
            assert!(was[0] < -0.001 && was[2] < -0.001, "{name} {was:?}");
            assert!(is.iter().all(|v| v.abs() < 1.5e-3), "{name} {is:?}");
        }
        for y in 0..h {
            for x in 0..w {
                let k = t.color_at(x as isize, y as isize) as usize;
                let (a, b) = (
                    [&after.r, &after.g, &after.b][k].at(x, y),
                    [&before.r, &before.g, &before.b][k].at(x, y),
                );
                assert!(a == b && (a - m.at(x, y)).abs() < 1e-12, "({x},{y}) {a} {b}");
                // And every other pixel has, to the last bit, what the
                // colour lacks times its own gain more.
                for other in (0..3).filter(|other| *other != k) {
                    let (a, b) = (
                        [&after.r, &after.g, &after.b][other].at(x, y),
                        [&before.r, &before.g, &before.b][other].at(x, y),
                    );
                    let want = b + lacks[other] * gain(Curve::Srgb, b);
                    assert!(a.to_bits() == want.to_bits(), "({x},{y}) {a} {want}");
                }
            }
        }
        assert!(lacks[0] > 0.0 && lacks[2] > 0.0, "{lacks:?}");
    }

    /// A frame without noise: four fifths of it detail too fine for the
    /// mosaic, and a fifth flat. Between its photosites a colour does
    /// not have the detail its photosites have, and the blocks say a
    /// number for it as they would under noise: 2.0·10⁻³ for red, 3.1
    /// for green and −0.5 for blue. The photosites of the flat fifth
    /// scatter with nothing (2·10⁻¹⁵ at the most, the rounding), so
    /// nothing is what the frame can lack, and the picture is left as
    /// it is.
    #[test]
    fn detail_is_not_lifted_as_noise() {
        let (w, h, flat) = (612, 240, 480);
        let t = fuji().shifted(2, 2);
        let mut rng = crate::rng::Rng::new(5);
        let level = [0.10, 0.08, 0.06];
        let mut m = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                let k = t.color_at(x as isize, y as isize) as usize;
                let detail = if x < flat { 1.0 + 0.3 * rng.gaussian().clamp(-2.5, 2.5) } else { 0.5 };
                m.row_mut(y)[x] = level[k] * detail;
            }
        }
        let p = XParams::default();
        let under = Curve::Srgb.mosaic(&m);
        let s = separate_held(&under, &t, &p, &[Prior::default()], &Selection::default(), &|_| {});
        let before = s.mapped(|v| Curve::Srgb.back(v)).rgb();
        let mut gains = Plane::zeros(w, h);
        for (c, plane) in [(Color::R, &before.r), (Color::G, &before.g), (Color::B, &before.b)] {
            gains_of(plane, &t, Curve::Srgb, c, &mut gains);
            let (lacks, has) = lacking(plane, &gains, &m, &t, c).unwrap();
            eprintln!("{c:?} lacking {lacks:.6} where the photosites have {has:.2e}");
            assert!(lacks.abs() > 1e-4 && has < 1e-12, "{c:?} {lacks} {has}");
        }
        let mut after = Rgb { r: before.r.clone(), g: before.g.clone(), b: before.b.clone() };
        let found = hold_means(&mut after, &m, &t, Curve::Srgb);
        assert!(found.iter().all(|v| (0.0..1e-12).contains(v)), "{found:?}");
        for (a, b) in [(&after.r, &before.r), (&after.g, &before.g), (&after.b, &before.b)] {
            let most = a.data.iter().zip(&b.data).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert!(most < 1e-12, "{most}");
        }
    }

    /// A flat grey under noise of 1.9 and 2.6 times the green's variance
    /// on red and blue, and a prior that knows it. The luminance has the
    /// green photosites' noise on the photosites of every colour, and
    /// `C2` what red and blue have beyond that; with one noise for all in
    /// the prior the luminance has each photosite's own.
    #[test]
    fn the_grain_is_the_same_on_every_photosite() {
        let (w, h) = (306, 216);
        let t = fuji().shifted(2, 2);
        let mut rng = crate::rng::Rng::new(13);
        let (wr, wb) = (1.9f64, 2.6f64);
        let mut m = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                let s = match t.color_at(x as isize, y as isize) {
                    Color::R => wr.sqrt(),
                    Color::G => 1.0,
                    Color::B => wb.sqrt(),
                };
                m.row_mut(y)[x] = 0.5 + 0.02 * s * rng.gaussian();
            }
        }
        let grain = |prior: Prior| {
            let s = separate_bank(&m, &t, &XParams::default(), &[prior], &Selection::default());
            let mut sums = [[0.0; 2]; 3];
            for y in 12..h - 12 {
                for x in 12..w - 12 {
                    let k = t.color_at(x as isize, y as isize) as usize;
                    sums[k][0] += (s.lum.at(x, y) - 0.5).powi(2);
                    sums[k][1] += 1.0;
                }
            }
            // By the green photosites' noise.
            sums.map(|v| v[0] / v[1] / 0.0004)
        };
        let one = grain(Prior { noise: 30.0, ..Prior::default() });
        let own = grain(Prior { noise: 30.0, noise_rb: [wr, wb], ..Prior::default() });
        eprintln!("one noise {one:.3?}, each its own {own:.3?}");
        // Measured 1.82, 1.00, 2.58 and 0.98, 1.00, 1.03.
        assert!((one[0] - wr).abs() < 0.1 && (one[2] - wb).abs() < 0.1, "{one:?}");
        assert!(own.iter().all(|v| (v - 1.0).abs() < 0.06), "{own:?}");
    }

    /// A curve and its way back are each other's inverse, below zero and
    /// above one as well, and a separation taken back through a curve is
    /// the picture taken back channel by channel.
    #[test]
    fn a_curve_comes_back() {
        for curve in [Curve::Linear, Curve::Root, Curve::Srgb] {
            for v in [-0.2, -0.001, 0.0, 0.001, 0.003, 0.004, 0.18, 1.0, 1.9] {
                let back = curve.back(curve.to(v));
                assert!((back - v).abs() < 1e-12, "{curve:?} {v} {back}");
            }
            assert!(curve.to(0.2) > curve.to(0.1) && curve.to(-0.1) < 0.0);
        }
        let (w, h) = (22, 19);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                rgb.set(x, y, 0.1 + 0.03 * x as f64, 0.2 + 0.02 * y as f64, 0.5 - 0.01 * x as f64);
            }
        }
        let g = 5.0 / 9.0;
        let plane = |of: &dyn Fn(usize) -> f64| Plane::from_vec(w, h, (0..w * h).map(of).collect());
        let s = XSeparation {
            lum: plane(&|i| g * rgb.g.data[i] + (1.0 - g) * (rgb.r.data[i] + rgb.b.data[i]) / 2.0),
            c1: plane(&|i| rgb.g.data[i] - (rgb.r.data[i] + rgb.b.data[i]) / 2.0),
            c2: plane(&|i| (rgb.r.data[i] - rgb.b.data[i]) / 2.0),
            g,
        };
        let out = s.mapped(|v| Curve::Srgb.back(v)).rgb();
        for i in 0..w * h {
            for (a, b) in [(&out.r, &rgb.r), (&out.g, &rgb.g), (&out.b, &rgb.b)] {
                assert!((a.data[i] - Curve::Srgb.back(b.data[i])).abs() < 1e-12);
            }
        }
    }

    /// Several priors weighed per pixel, differing only in the colour's
    /// share: a picture without colour comes out without colour, but for
    /// the frame's edge.
    #[test]
    fn a_grey_picture_stays_grey_under_a_bank() {
        let (w, h) = (154, 121);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = 0.5 + 0.2 * (x as f64 * 0.11).sin() * (y as f64 * 0.07).cos();
                rgb.set(x, y, v, v, v);
            }
        }
        let t = fuji().shifted(2, 2);
        let m = mosaic_of(&rgb, &t);
        let base = Prior::default();
        let priors: Vec<Prior> = [1.0, 0.25, 4.0]
            .iter()
            .map(|f| Prior { chroma: [base.chroma[0] * f, base.chroma[1] * f], ..base })
            .collect();
        let s = separate_bank(&m, &t, &XParams::default(), &priors, &Selection::default());
        let (mut edge, mut inner) = (0.0f64, 0.0f64);
        for y in 0..h {
            for x in 0..w {
                let e = s.c1.at(x, y).abs().max(s.c2.at(x, y).abs());
                if x >= 8 && y >= 8 && x < w - 8 && y < h - 8 {
                    inner = inner.max(e);
                } else {
                    edge = edge.max(e);
                }
            }
        }
        // Measured 2e-5 inside and 3e-3 in the frame's corner.
        assert!(inner < 1e-4, "{inner}");
        assert!(edge < 5e-3, "{edge}");
    }

    /// Two colours with hard edges between them (a disc and stripes, the
    /// edges one pixel wide): `(error before, error after)` of the second
    /// step, RMS over the three channels away from the frame's edge.
    fn two_colours(a: [f64; 3], b: [f64; 3]) -> (f64, f64) {
        let (w, h) = (154, 121);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f64, y as f64);
                let disc = 30.0 - (fx - 50.0).hypot(fy - 60.0);
                let stripes = 3.0 - ((0.8 * fx + 0.6 * fy).rem_euclid(14.0) - 7.0).abs();
                let inside = if fx < 95.0 { disc } else { stripes };
                let t = (inside + 0.5).clamp(0.0, 1.0);
                rgb.set(x, y, a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), a[2] + t * (b[2] - a[2]));
            }
        }
        let t = fuji().shifted(2, 2);
        let m = mosaic_of(&rgb, &t);
        let p = XParams { lmmse: Some(Prior { lens: 0.3, ..Prior::default() }), ..Default::default() };
        let first = separate_xtrans(&m, &t, &p);
        let second = refine(&m, &t, &first, &Refine::default());
        let rms = |s: &XSeparation| {
            let out = s.rgb();
            let (mut sum, mut n) = (0.0, 0.0);
            for y in 8..h - 8 {
                for x in 8..w - 8 {
                    for (o, i) in [(&out.r, &rgb.r), (&out.g, &rgb.g), (&out.b, &rgb.b)] {
                        sum += (o.at(x, y) - i.at(x, y)).powi(2);
                        n += 1.0;
                    }
                }
            }
            (sum / n).sqrt()
        };
        (rms(&first), rms(&second))
    }

    /// Where every photosite sees the line between the two colours (blue
    /// against yellow), the second step takes most of the first's error
    /// away; where only the red ones do (red against black) it has
    /// nothing to add and does no harm.
    #[test]
    fn the_second_step_follows_the_line_between_two_colours() {
        let (before, after) = two_colours([0.05, 0.1, 0.6], [0.85, 0.7, 0.1]);
        eprintln!("blue/yellow {before:.5} {after:.5}");
        assert!(after < 0.6 * before, "{before} {after}");
        let (before, after) = two_colours([0.02, 0.02, 0.02], [0.7, 0.03, 0.03]);
        eprintln!("black/red {before:.5} {after:.5}");
        assert!(after < 1.05 * before, "{before} {after}");
    }

    /// A dark flat field between brighter ones, under noise, keeps its
    /// level under a bank with oriented priors: the mean of each channel
    /// in its middle is the mean of that colour's photosites there.
    #[test]
    fn a_noisy_flat_field_keeps_its_level_under_oriented_priors() {
        let (w, h) = (216, 180);
        let field = [0.0318, 0.0329, 0.0337];
        let around = [[0.42, 0.30, 0.12], [0.10, 0.22, 0.40], [0.30, 0.34, 0.10], [0.36, 0.12, 0.20]];
        let inside = |x: usize, y: usize| (60..150).contains(&x) && (48..132).contains(&y);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let c = if inside(x, y) {
                    field
                } else {
                    around[usize::from(x >= 105) + 2 * usize::from(y >= 90)]
                };
                rgb.set(x, y, c[0], c[1], c[2]);
            }
        }
        let t = fuji().shifted(2, 2);
        let mut m = mosaic_of(&rgb, &t);
        let mut state = 0x2545_f491_4f6c_dd1du64;
        for v in m.data.iter_mut() {
            // Sum of four uniform numbers: near enough to a Gaussian.
            let mut n = 0.0;
            for _ in 0..4 {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                n += (state >> 11) as f64 / (1u64 << 53) as f64 - 0.5;
            }
            *v += 0.006 * n / (4.0f64 / 12.0).sqrt();
        }
        let base = Prior {
            alpha: 3.21,
            alpha_c: 1.94,
            chroma: [0.1037, 0.0737],
            noise: 5.3e-2,
            lens: 0.52,
            ..Prior::default()
        };
        let mut priors = vec![base];
        for i in 0..8 {
            priors.push(Prior {
                chroma: [base.chroma[0] * 4.0, base.chroma[1] * 4.0],
                oriented: Some((PI * i as f64 / 8.0, 8.0)),
                ..base
            });
        }
        let s = separate_bank(&m, &t, &XParams::default(), &priors, &Selection::default());
        let out = s.rgb();
        let (mut sites, mut count, mut got) = ([0.0f64; 3], [0.0f64; 3], [0.0f64; 3]);
        for y in 66..114 {
            for x in 78..132 {
                let c = t.color_at(x as isize, y as isize) as usize;
                sites[c] += m.data[y * w + x];
                count[c] += 1.0;
                for (k, plane) in [&out.r, &out.g, &out.b].into_iter().enumerate() {
                    got[k] += plane.at(x, y);
                }
            }
        }
        let total = count.iter().sum::<f64>();
        for k in 0..3 {
            let (want, have) = (sites[k] / count[k], got[k] / total);
            // Measured within 0.3 %. With the direction held down to the
            // slowest frequencies: red -59 %, green +18 %, blue +13 %.
            assert!((have / want - 1.0).abs() < 0.01, "channel {k}: {have} against {want}");
        }
    }

    /// The second step gives every pixel the same numbers, to the last
    /// bit, whether it looks for the lines one pixel at a time or several
    /// side by side: on a row that is not a whole number of them, where
    /// two colours meet, and where there is no variance at all.
    #[test]
    fn the_second_steps_pixels_do_not_depend_on_their_neighbours_in_line() {
        let (w, h) = (154, 121);
        let mut rgb = Rgb::new(w, h);
        let (a, b) = ([0.05, 0.1, 0.6], [0.85, 0.7, 0.1]);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f64, y as f64);
                let stripes = 3.0 - ((0.8 * fx + 0.6 * fy).rem_euclid(14.0) - 7.0).abs();
                let t = (stripes + 0.5).clamp(0.0, 1.0);
                rgb.set(x, y, a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), a[2] + t * (b[2] - a[2]));
            }
        }
        let t = fuji().shifted(2, 2);
        let mut m = mosaic_of(&rgb, &t);
        let p = XParams { lmmse: Some(Prior { lens: 0.3, ..Prior::default() }), ..Default::default() };
        let mut first = separate_xtrans(&m, &t, &p);
        // A patch of nothing: no variance in any window well inside it.
        for y in 40..80 {
            for plane in [&mut m, &mut first.lum, &mut first.c1, &mut first.c2] {
                plane.row_mut(y)[101..141].fill(0.0);
            }
        }
        let r = Refine::default();
        let one = refine_by::<1>(&m, &t, &first, &r);
        assert!(chroma_far(&one, &first) > 1e-2, "the step did nothing");
        for y in 55..65 {
            assert!(one.c1.row(y)[116..126].iter().chain(&one.c2.row(y)[116..126]).all(|v| *v == 0.0));
        }
        assert!(chroma_bits(&one) == chroma_bits(&refine_by::<3>(&m, &t, &first, &r)));
        assert!(chroma_bits(&one) == chroma_bits(&refine_by::<8>(&m, &t, &first, &r)));
        assert!(chroma_bits(&one) == chroma_bits(&refine_by::<16>(&m, &t, &first, &r)));
        assert!(chroma_bits(&one) == chroma_bits(&refine(&m, &t, &first, &r)));
    }

    /// The second step leaves a picture without colour alone.
    #[test]
    fn the_second_step_leaves_grey_alone() {
        let (w, h) = (154, 121);
        let mut rgb = Rgb::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = 0.5 + 0.2 * (x as f64 * 0.31).sin() * (y as f64 * 0.17).cos();
                rgb.set(x, y, v, v, v);
            }
        }
        let t = fuji().shifted(2, 2);
        let m = mosaic_of(&rgb, &t);
        let p = XParams { lmmse: Some(Prior::default()), ..Default::default() };
        let first = separate_xtrans(&m, &t, &p);
        let second = refine(&m, &t, &first, &Refine::default());
        let moved =
            first.lum.data.iter().zip(&second.lum.data).fold(0.0f64, |a, (x, y)| a.max((x - y).abs()));
        assert!(moved < 1e-3, "{moved}");
    }
}
