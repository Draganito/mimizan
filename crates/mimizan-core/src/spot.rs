//! Spotting: local repairs before the mix.
//!
//! New single clicks in the calibrated range use `lab28` on the original
//! image. For other sizes, paths and existing recipes:
//! a camera picture uses the colour-aware, multiscale repair in `digital`.
//! A photographed film negative uses `speck` for small clicks. Both film
//! types use the digital texture search in optical density for opaque
//! defects. It also handles paths and other diameters on colour film.
//! On silver film those strokes and legacy film groups use the original
//! donor and seam below.
//! Both use the same brush geometry and reversible patches. On a digital
//! picture each stroke sees the result of the preceding ones. It can
//! replace an earlier repair only where the brush paints over it.
//!
//! A film photographed on a light table carries what lay on it. A speck of
//! dust holds the light back and prints as a white spot; in the darkroom
//! it is spotted out on the print with a fine brush. Here it is taken off
//! the negative, before the mix, so the spot is gone under every filter,
//! on every paper and in every crop.
//!
//! * A [`Spot`] is the brush set down once, or drawn along a hair: its
//!   diameter and its path, on the upright negative in the normalised
//!   coordinates the dodges and burns are told in ([`crate::burn`]).
//! * A small film click fits a local change in density on the original
//!   scan. A new centre cannot write an earlier correction. Repeated
//!   clicks on one pixel edit one repair; they never compound the fit.
//! * For paths and other diameters on silver film, what was painted is replaced by
//!   film from nearby. The film is not
//!   chosen by the hand: the ring around the painted place is compared
//!   with the ring around every place within reach, and the one whose
//!   surroundings agree best is taken. An edge or a wire that runs under
//!   the dust is continued, because only a place on the same edge has a
//!   ring that agrees. The film comes with its grain; nothing is blurred
//!   into the hole.
//! * The film that is moved in is a little lighter or darker than where
//!   it goes. That difference is read on the ring, smoothed so it holds no
//!   grain, and carried across the hole as the surface that bends least
//!   (the harmonic one); the film is multiplied by it. This is the
//!   principle of the healing brush (Georgiev 2004; Pérez et al. 2003),
//!   with the source found by the ring and not given by the hand.
//! * The ring is not always film alone. A brush set down carelessly
//!   leaves part of the dust on it, and a leaf may end where the film
//!   moved in has none. A density on the ring that the film within reach
//!   does not hold is left out of the comparison, and the difference is
//!   read only where the two films are the same film: where it lies
//!   within three grains of the plane through the rest. What is moved in
//!   is held between the thinnest and the densest of the two films, so
//!   no spot makes the negative's range wider.
//! * The join is not the painted outline. The moved film may replace a
//!   little more than was painted, up to the width of the ring, and the
//!   join is the closed line around the hole along which the two films
//!   differ least. Dust that was not quite covered lies inside it, and
//!   no film is left standing inside the join.
//! * Everything is decided on the luminance, on its logarithm: a density,
//!   which is what the paper sees and in which the grain of a film is of
//!   one size in the thin and the dense parts. The same film is then moved
//!   in all three planes of the separation, so the spot does not depend on
//!   the mix, the plate or the lamps.
//! * In legacy film recipes, spots whose windows touch are one group,
//!   done in their order, each on the negative the earlier ones left.
//!   Spots that lie apart do not wait for each other: each group is done
//!   on the film as it was photographed. What any spot painted is dust,
//!   also while it waits for its turn: no film is taken from it, it is
//!   not of a ring, and so the dust of one spot is not moved into
//!   another. There is no chance in it: the same spots on the same
//!   negative give the same samples.
//! * So a spot can be added or taken away without doing the others
//!   again ([`change`], [`lay`]): a group is kept as a [`Patch`], the
//!   film as it was under it and as it left it, and only the groups the
//!   new spot touches, or whose film it lies on, are done again. The
//!   negative is then, sample for sample, the one spotted so from the
//!   start.
//! * A place with no film within reach to take (a frame smaller than the
//!   brush's reach, or painted all over) is closed from its rim alone,
//!   without grain.

use crate::error::{Error, Result};
use crate::plane::Plane;
use crate::resize::PixelRect;
use crate::separate::Separation;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

mod digital;
mod lab28;
mod speck;

/// The development, not the file extension or the current print, decides
/// what lies under the brush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    Film,
    ColourFilm,
    Digital,
}

impl Medium {
    pub fn for_negative(film: Option<&crate::film::FilmInfo>) -> Self {
        match film.map(|f| f.kind) {
            None => Self::Digital,
            Some(crate::film::FilmKind::BlackAndWhite) => Self::Film,
            Some(crate::film::FilmKind::Colour) => Self::ColourFilm,
        }
    }
}

/// Widest brush, in long sides of the negative: a fiftieth. A spot is
/// dust, a hair or a scratch; what is larger is part of the picture.
pub const DIAMETER_LIMIT: f64 = 0.02;
/// Most spots a recipe may carry.
pub const MAX_SPOTS: usize = 4096;
/// Most points on one spot's path.
pub const MAX_POINTS: usize = 2048;

/// The luminance a density is counted from: ten stops under 1. Below it
/// the logarithm would be the sensor's noise and nothing of the film.
const FLOOR: f64 = 1.0 / 1024.0;
/// The brush is never narrower than this many pixels.
const NARROWEST: f64 = 1.5;
/// The ring is as wide as the hole's radius, and at least this.
const RING_MIN: usize = 4;
/// How far film is looked for, in diameters of the hole, and at least
/// [`REACH_MIN`] pixels.
const REACH_DIAMETERS: f64 = 6.0;
const REACH_MIN: usize = 24;
/// A hole wider than twice this is first looked for on a reduced
/// negative on which it is this wide, then at full size around the best
/// places found there.
const COARSE_DIAMETER: f64 = 16.0;
/// Places of the reduced search that are looked at again at full size,
/// and how many of its cells they lie apart at least.
const KEEP: usize = 6;
const APART: i32 = 3;
/// Most pixels of the ring, and of the hole, a place is compared on at
/// full size after a reduced search.
const RING_SAMPLES: usize = 2048;
const INNER_SAMPLES: usize = 1024;
/// What a place costs. The difference of the two rings is taken apart
/// into its level and slope, which the tone match removes afterwards, and
/// the rest, which it cannot. The rest counts in full, the level and the
/// slope little. Beside it: the difference between the two rings' own
/// structure (film without structure is no match for film with it, though
/// it differs from it by less than other structure does); what the place
/// holds inside that lies outside the ring's range (dust of its own); and
/// its distance.
const W_MEAN: f64 = 0.05;
const W_TEXTURE: f64 = 1.5;
const W_INSIDE: f64 = 1.0;
const W_FAR: f64 = 0.25;
/// Along a path the brush is set down every radius. A hole of one step
/// then reaches this many radii, so the steps leave nothing between them.
const STEP_REACH: f64 = 1.1181;
/// A pixel of the ring tells the tone while the two films differ there
/// by no more than this many times the spread of their grain.
const TONE_GRAINS: f64 = 3.0;
/// The least that spread is taken for, as a density.
const TONE_FLOOR: f64 = 0.01;
/// How often the pixels that tell the tone are chosen again.
const TONE_ROUNDS: usize = 6;
/// A pixel of the ring is film that can be found again while at least
/// this part of the film within reach is as dense as it is, to within
/// [`ALIKE`]. The rest of a speck the brush did not cover is not.
const RARE: f64 = 0.002;
/// How near two densities are to count as the same film.
const ALIKE: f64 = 0.15;

/// What a pixel of the window around a hole is.
const OUT: u8 = 0;
/// Film within the window that is not compared: it touches dust.
const NEAR: u8 = 1;
/// Film of the ring.
const RING: u8 = 2;
/// Painted, and closed in this step.
const HOLE: u8 = 3;
/// Painted, and not yet closed: a later step of the same path.
const WAIT: u8 = 4;

const CLEAR: u8 = 0;
const PENDING: u8 = 1;
const HEALED: u8 = 2;

/// The brush set down once, or drawn along a hair or a scratch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// Diameter of the brush, in the normalised unit (the long side).
    pub d: f64,
    /// Where it was set down: one point, or the path it was drawn along.
    pub points: Vec<[f64; 2]>,
    /// New film strokes run in order, with the compact speck solver for
    /// single clicks. An absent flag preserves a previously spotted scan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ordered: bool,
    /// Use the 28C estimator where calibrated. Missing in older recipes:
    /// never silently reinterpret an existing repair.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adaptive: bool,
}

impl Spot {
    /// A new stroke. Keep the recipe format for paths unchanged.
    pub fn stroke(d: f64, points: Vec<[f64; 2]>, film: bool) -> Self {
        Self { d, adaptive: points.len() == 1, points, ordered: film }
    }

    pub fn validate(&self) -> Result<()> {
        if !self.d.is_finite() || self.d <= 0.0 || self.d > DIAMETER_LIMIT {
            return Err(Error::Invalid(format!("spot diameter {} not within 0..{DIAMETER_LIMIT}", self.d)));
        }
        if self.points.is_empty() || self.points.len() > MAX_POINTS {
            return Err(Error::Invalid(format!(
                "a spot has {} points; it needs 1..{MAX_POINTS}",
                self.points.len()
            )));
        }
        let reach = crate::burn::REACH;
        if self.points.iter().flatten().any(|v| !v.is_finite() || v.abs() > reach) {
            return Err(Error::Invalid(format!("a spot's points must lie within ±{reach} long sides")));
        }
        Ok(())
    }
}

/// Every spot within its limits, and no more than [`MAX_SPOTS`] of them.
pub fn validate(spots: &[Spot]) -> Result<()> {
    if spots.len() > MAX_SPOTS {
        return Err(Error::Invalid(format!("{} spots; at most {MAX_SPOTS}", spots.len())));
    }
    spots.iter().try_for_each(Spot::validate)
}

/// What a spotting did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spotted {
    /// Steps closed with film from nearby.
    pub moved: usize,
    /// Steps closed from their rim alone: no film was within reach.
    pub closed: usize,
    /// Samples of the luminance that were replaced.
    pub pixels: usize,
}

/// Spot the three planes of a separation, as stored (before the
/// orientation). See the module doc.
pub fn heal_separation(sep: &mut Separation, spots: &[Spot], orientation: u16) -> Spotted {
    Medium::Film.heal_separation(sep, spots, orientation)
}

/// Spot one plane, as stored (before the orientation): the negative of a
/// sensor without colour.
pub fn heal_plane(plane: &mut Plane, spots: &[Spot], orientation: u16) -> Spotted {
    Medium::Film.heal_plane(plane, spots, orientation)
}

impl Medium {
    pub fn heal_separation(self, sep: &mut Separation, spots: &[Spot], orientation: u16) -> Spotted {
        let change = self.change(&Film::of_separation(sep), &[], spots, orientation);
        let mut on = Vec::new();
        lay(&mut FilmMut::of_separation(sep), &mut on, change);
        done(&on)
    }

    pub fn heal_plane(self, plane: &mut Plane, spots: &[Spot], orientation: u16) -> Spotted {
        let change = self.change(&Film::of_plane(plane), &[], spots, orientation);
        let mut on = Vec::new();
        lay(&mut FilmMut::of_plane(plane), &mut on, change);
        done(&on)
    }
}

/// The planes a spotting reads, as stored: the luminance, and with it
/// the two colour planes of a separation.
pub struct Film<'a> {
    planes: Vec<&'a Plane>,
}

impl<'a> Film<'a> {
    /// The three planes of a separation. Colour planes of another size
    /// than the luminance are none, and the luminance is spotted alone.
    pub fn of_separation(sep: &'a Separation) -> Self {
        let same = |p: &Plane| (p.width, p.height) == (sep.lum.width, sep.lum.height);
        if same(&sep.c1) && same(&sep.c2) {
            Self { planes: vec![&sep.lum, &sep.c1, &sep.c2] }
        } else {
            Self { planes: vec![&sep.lum] }
        }
    }

    /// The one plane of a sensor without colour.
    pub fn of_plane(plane: &'a Plane) -> Self {
        Self { planes: vec![plane] }
    }

    fn size(&self) -> (usize, usize) {
        (self.planes[0].width, self.planes[0].height)
    }
}

/// The planes a spotting is laid on: those [`Film`] reads.
pub struct FilmMut<'a> {
    planes: Vec<&'a mut Plane>,
}

impl<'a> FilmMut<'a> {
    pub fn of_separation(sep: &'a mut Separation) -> Self {
        let same = |p: &Plane| (p.width, p.height) == (sep.lum.width, sep.lum.height);
        if same(&sep.c1) && same(&sep.c2) {
            Self { planes: vec![&mut sep.lum, &mut sep.c1, &mut sep.c2] }
        } else {
            Self { planes: vec![&mut sep.lum] }
        }
    }

    pub fn of_plane(plane: &'a mut Plane) -> Self {
        Self { planes: vec![plane] }
    }
}

/// A window of the negative, whole pixels, `x1` and `y1` outside it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Rect {
    fn w(&self) -> usize {
        self.x1 - self.x0
    }

    fn h(&self) -> usize {
        self.y1 - self.y0
    }

    /// The pixels of a `w×h` negative a box of continuous coordinates
    /// touches, or none.
    fn of_box(x0: f64, y0: f64, x1: f64, y1: f64, w: usize, h: usize) -> Option<Rect> {
        let lo = |v: f64, n: usize| (v.floor().max(0.0) as usize).min(n);
        let hi = |v: f64, n: usize| (v.ceil().max(0.0) as usize).min(n);
        let r = Rect { x0: lo(x0, w), y0: lo(y0, h), x1: hi(x1, w), y1: hi(y1, h) };
        (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
    }

    fn grown(&self, by: usize, w: usize, h: usize) -> Rect {
        Rect {
            x0: self.x0.saturating_sub(by),
            y0: self.y0.saturating_sub(by),
            x1: (self.x1 + by).min(w),
            y1: (self.y1 + by).min(h),
        }
    }

    fn meet(&self, o: &Rect) -> Option<Rect> {
        let r = Rect {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        };
        (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
    }

    fn meets(&self, o: &Rect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }

    /// The smallest window that holds both.
    fn with(&self, o: &Rect) -> Rect {
        Rect { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }

    /// The window `(ox, oy)` pixels away and `slack` wider all round,
    /// what of it lies in a `w×h` negative.
    fn moved(&self, (ox, oy): (i32, i32), slack: usize, w: usize, h: usize) -> Option<Rect> {
        let at =
            |v: usize, o: i32, by: i64, n: usize| (v as i64 + i64::from(o) + by).clamp(0, n as i64) as usize;
        let s = slack as i64;
        let r = Rect {
            x0: at(self.x0, ox, -s, w),
            y0: at(self.y0, oy, -s, h),
            x1: at(self.x1, ox, s, w),
            y1: at(self.y1, oy, s, h),
        };
        (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
    }

    fn pixels(&self) -> PixelRect {
        PixelRect { x: self.x0, y: self.y0, w: self.w(), h: self.h() }
    }
}

/// Pixels of the negative that are no rectangle: the windows of a group
/// of spots, row by row.
#[derive(Clone, Debug)]
struct Region {
    bound: Rect,
    /// The spans of row `bound.y0 + i` are `spans[rows[i]..rows[i + 1]]`.
    rows: Vec<usize>,
    spans: Vec<Span>,
    /// How many pixels it holds.
    len: usize,
}

/// Pixels `x0..x1` of one row; the first is sample `at` of the region.
#[derive(Clone, Copy, Debug)]
struct Span {
    x0: usize,
    x1: usize,
    at: usize,
}

impl Region {
    /// All the pixels of `boxes`, each once.
    fn of(boxes: &[Rect]) -> Option<Region> {
        let bound = boxes.iter().copied().reduce(|a, b| a.with(&b))?;
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        order.sort_by_key(|&i| boxes[i].y0);
        let (mut next, mut len) = (0, 0);
        let mut active: Vec<Rect> = Vec::new();
        let mut across: Vec<(usize, usize)> = Vec::new();
        let mut rows = Vec::with_capacity(bound.h() + 1);
        let mut spans = Vec::new();
        for y in bound.y0..bound.y1 {
            let before = active.len();
            active.retain(|b| b.y1 > y);
            let mut changed = active.len() != before;
            while next < order.len() && boxes[order[next]].y0 <= y {
                active.push(boxes[order[next]]);
                next += 1;
                changed = true;
            }
            if changed {
                let mut parts: Vec<(usize, usize)> = active.iter().map(|b| (b.x0, b.x1)).collect();
                parts.sort_unstable();
                across.clear();
                for (x0, x1) in parts {
                    match across.last_mut() {
                        Some(last) if x0 <= last.1 => last.1 = last.1.max(x1),
                        _ => across.push((x0, x1)),
                    }
                }
            }
            rows.push(spans.len());
            for &(x0, x1) in &across {
                spans.push(Span { x0, x1, at: len });
                len += x1 - x0;
            }
        }
        rows.push(spans.len());
        Some(Region { bound, rows, spans, len })
    }

    /// Every run of its pixels inside `r`: the row, the run's first and
    /// last-but-one pixel, and the region's sample of the first.
    fn each(&self, r: &Rect, mut run: impl FnMut(usize, usize, usize, usize)) {
        let Some(m) = self.bound.meet(r) else { return };
        for y in m.y0..m.y1 {
            let i = y - self.bound.y0;
            for s in &self.spans[self.rows[i]..self.rows[i + 1]] {
                let (x0, x1) = (s.x0.max(m.x0), s.x1.min(m.x1));
                if x0 < x1 {
                    run(y, x0, x1, s.at + (x0 - s.x0));
                }
            }
        }
    }

    fn copy_into(&self, r: &Rect, samples: &[f64], out: &mut [f64]) {
        self.each(r, |y, x0, x1, at| {
            let to = (y - r.y0) * r.w() + (x0 - r.x0);
            out[to..to + (x1 - x0)].copy_from_slice(&samples[at..at + (x1 - x0)]);
        });
    }

    /// The region's sample of pixel `(x, y)`.
    fn index(&self, x: usize, y: usize) -> Option<usize> {
        if y < self.bound.y0 || y >= self.bound.y1 {
            return None;
        }
        let i = y - self.bound.y0;
        self.spans[self.rows[i]..self.rows[i + 1]]
            .iter()
            .find(|s| x >= s.x0 && x < s.x1)
            .map(|s| s.at + (x - s.x0))
    }
}

/// What one spot painted, pixel by pixel, and how far it is closed.
#[derive(Clone)]
struct Painted {
    rect: Rect,
    state: Vec<u8>,
}

impl Painted {
    /// A digital stroke or compact film click owns the painted runs, not the gaps in a
    /// curved path or any of the surrounding pixels used by the solver.
    fn region(&self) -> Region {
        let bound = self.rect;
        let mut rows = Vec::with_capacity(bound.h() + 1);
        let mut spans = Vec::new();
        let mut len = 0;
        for row in self.state.chunks_exact(bound.w()) {
            rows.push(spans.len());
            let mut x = 0;
            while x < row.len() {
                if row[x] == CLEAR {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < row.len() && row[x] != CLEAR {
                    x += 1;
                }
                spans.push(Span { x0: bound.x0 + start, x1: bound.x0 + x, at: len });
                len += x - start;
            }
        }
        rows.push(spans.len());
        Region { bound, rows, spans, len }
    }

    /// The pixels whose centre lies within `r` of the path.
    fn of(path: &[(f64, f64)], r: f64, w: usize, h: usize) -> Option<Painted> {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in path {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let rect = Rect::of_box(x0 - r, y0 - r, x1 + r, y1 + r, w, h)?;
        let mut state = vec![CLEAR; rect.w() * rect.h()];
        let mut paint = |a: (f64, f64), b: (f64, f64)| {
            let Some(seg) =
                Rect::of_box(a.0.min(b.0) - r, a.1.min(b.1) - r, a.0.max(b.0) + r, a.1.max(b.1) + r, w, h)
            else {
                return;
            };
            let (vx, vy) = (b.0 - a.0, b.1 - a.1);
            let len2 = vx * vx + vy * vy;
            for y in seg.y0..seg.y1 {
                for x in seg.x0..seg.x1 {
                    let (px, py) = (x as f64 + 0.5 - a.0, y as f64 + 0.5 - a.1);
                    let t = if len2 > 0.0 { ((px * vx + py * vy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                    let (dx, dy) = (px - t * vx, py - t * vy);
                    if dx * dx + dy * dy <= r * r {
                        state[(y - rect.y0) * rect.w() + (x - rect.x0)] = PENDING;
                    }
                }
            }
        };
        match path {
            [one] => paint(*one, *one),
            _ => path.windows(2).for_each(|s| paint(s[0], s[1])),
        }
        state.contains(&PENDING).then_some(Painted { rect, state })
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        let r = &self.rect;
        if x < r.x0 || x >= r.x1 || y < r.y0 || y >= r.y1 {
            return CLEAR;
        }
        self.state[(y - r.y0) * r.w() + (x - r.x0)]
    }

    fn set(&mut self, x: usize, y: usize, v: u8) {
        let r = &self.rect;
        let w = r.w();
        self.state[(y - r.y0) * w + (x - r.x0)] = v;
    }

    /// Mark what was painted, inside `window`, in `blocked`.
    fn block(&self, window: &Rect, blocked: &mut [u8]) {
        let Some(m) = self.rect.meet(window) else { return };
        for y in m.y0..m.y1 {
            let src = &self.state[(y - self.rect.y0) * self.rect.w()..];
            let dst = &mut blocked[(y - window.y0) * window.w()..];
            for x in m.x0..m.x1 {
                if src[x - self.rect.x0] != CLEAR {
                    dst[x - window.x0] = 1;
                }
            }
        }
    }

    /// Was anything painted inside `window`?
    fn meets(&self, window: &Rect) -> bool {
        let Some(m) = self.rect.meet(window) else { return false };
        (m.y0..m.y1).any(|y| {
            let row = &self.state[(y - self.rect.y0) * self.rect.w()..];
            row[m.x0 - self.rect.x0..m.x1 - self.rect.x0].iter().any(|&s| s != CLEAR)
        })
    }
}

/// Where the brush is set down along a path: at its start, then every
/// `step` of its length, and at its end.
fn stops(path: &[(f64, f64)], step: f64) -> Vec<(f64, f64)> {
    let mut out = vec![path[0]];
    let mut since = 0.0;
    for s in path.windows(2) {
        let (a, b) = (s[0], s[1]);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let mut at = step - since;
        while at <= len {
            let t = at / len;
            out.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
            at += step;
        }
        since = len - (at - step);
    }
    let (last, end) = (out[out.len() - 1], path[path.len() - 1]);
    if (end.0 - last.0).powi(2) + (end.1 - last.1).powi(2) > (0.25 * step).powi(2) {
        out.push(end);
    }
    out
}

/// The negative the spots are laid on: its size as stored, the way it
/// is held, and the map from the normalised upright negative to its
/// pixels.
#[derive(Clone, Copy)]
struct Frame {
    w: usize,
    h: usize,
    orientation: u16,
    to_px: crate::straighten::Affine,
    unit: f64,
}

impl Frame {
    fn of(w: usize, h: usize, orientation: u16) -> Option<Frame> {
        if w == 0 || h == 0 {
            return None;
        }
        let (uw, uh) = if matches!(orientation, 5..=8) { (h, w) } else { (w, h) };
        let upright = crate::straighten::orient_map(orientation, w, h);
        let to_px = crate::burn::normalize(uw, uh).after(&upright).inverse()?;
        Some(Frame { w, h, orientation, to_px, unit: crate::burn::unit(w, h) })
    }

    fn key(&self) -> (usize, usize, u16) {
        (self.w, self.h, self.orientation)
    }

    fn click(&self, spot: &Spot) -> Option<(i32, i32)> {
        let &[[x, y]] = spot.points.as_slice() else { return None };
        let (x, y) = self.to_px.apply(x, y);
        (x >= 0. && x < self.w as f64 && y >= 0. && y < self.h as f64).then_some((x as i32, y as i32))
    }

    fn brush(&self, spot: &Spot) -> (f64, Vec<(f64, f64)>) {
        let r = (0.5 * spot.d * self.unit).max(0.5 * NARROWEST);
        let path = spot.points.iter().map(|&[x, y]| self.to_px.apply(x, y)).collect();
        (r, path)
    }
}

/// The width of the ring around a hole of radius `rh`, and the window
/// that holds the hole and the ring, what of it lies in the frame.
fn window(cx: f64, cy: f64, rh: f64, w: usize, h: usize) -> (usize, Option<Rect>) {
    let ring_w = (rh.round() as usize).max(RING_MIN);
    let rn = rh + ring_w as f64;
    (ring_w, Rect::of_box(cx - rn, cy - rn, cx + rn, cy + rn, w, h))
}

/// How far film is looked for around a hole of radius `rh`, in pixels.
fn reach_of(rh: f64) -> usize {
    ((REACH_DIAMETERS * 2.0 * rh).ceil() as usize).max(REACH_MIN)
}

/// One spot on the pixels of the negative as stored.
struct Laid {
    path: Vec<(f64, f64)>,
    /// The brush's radius.
    r: f64,
    /// Where the brush is set down, and the radius of the hole there.
    stops: Vec<(f64, f64)>,
    rh: f64,
    /// The windows of the steps that lie in the frame, and the window
    /// around them all.
    near: Vec<Rect>,
    bound: Option<Rect>,
    reach: usize,
    /// The window around what was painted.
    paint: Option<Rect>,
}

impl Laid {
    fn of(spot: &Spot, f: &Frame) -> Laid {
        let (r, path) = f.brush(spot);
        let stops = if path.is_empty() { Vec::new() } else { stops(&path, r) };
        let rh = if stops.len() == 1 { r } else { r * STEP_REACH };
        let near: Vec<Rect> = stops.iter().filter_map(|&(x, y)| window(x, y, rh, f.w, f.h).1).collect();
        let bound = near.iter().copied().reduce(|a, b| a.with(&b));
        let (lo, hi) = path.iter().fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(lo, hi), p| {
            ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1)))
        });
        let paint = Rect::of_box(lo.0 - r, lo.1 - r, hi.0 + r, hi.1 + r, f.w, f.h);
        Laid { path, r, stops, rh, near, bound, reach: reach_of(rh), paint }
    }

    /// Do the windows of the two spots touch?
    fn touches(&self, o: &Laid) -> bool {
        match (&self.bound, &o.bound) {
            (Some(a), Some(b)) if a.meets(b) => {
                self.near.iter().any(|n| n.meets(b) && o.near.iter().any(|m| n.meets(m)))
            }
            _ => false,
        }
    }

    /// Does this spot look for film where `paint` lies?
    fn looks_at(&self, paint: &Rect, f: &Frame) -> bool {
        self.bound.is_some_and(|b| b.grown(self.reach, f.w, f.h).meets(paint))
            && self.near.iter().any(|n| n.grown(self.reach, f.w, f.h).meets(paint))
    }
}

/// The spots in groups: two spots whose windows touch are of one group,
/// and so are two that touch a third. Each group in the order of the
/// spots, the groups in the order of their first. A spot off the frame
/// is of none.
fn groups(laid: &[Laid]) -> Vec<Vec<usize>> {
    let mut parent: Vec<usize> = (0..laid.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..laid.len() {
        for j in i + 1..laid.len() {
            if laid[i].touches(&laid[j]) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                // The lower index is the root, so a group is found by its first spot.
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut at = vec![usize::MAX; laid.len()];
    let mut out: Vec<Vec<usize>> = Vec::new();
    for (i, spot) in laid.iter().enumerate() {
        if spot.bound.is_none() {
            continue;
        }
        let first = root(&mut parent, i);
        if at[first] == usize::MAX {
            at[first] = out.len();
            out.push(Vec::new());
        }
        out[at[first]].push(i);
    }
    out
}

/// What a group of spots did: the film as it was where their windows
/// lie, and as they left it. Laid on the planes with [`lay`], and taken
/// off them again by it.
#[derive(Clone, Debug)]
pub struct Patch {
    medium: Medium,
    /// Ordered patches may overlap; the earlier grouped film patches do not.
    ordered: bool,
    /// The negative it was made on: width, height, orientation.
    frame: (usize, usize, u16),
    /// The group, in its order.
    spots: Vec<Spot>,
    /// The spots that lay where the group looked for film, and were no
    /// film to it.
    beside: Vec<Spot>,
    /// Where film was looked at closely, and where it was taken.
    looked: Vec<Look>,
    region: Region,
    /// Plane by plane, the region's samples before and after.
    under: Vec<Vec<f64>>,
    over: Vec<Vec<f64>>,
    did: Spotted,
}

/// A place a step looked at: its own window, how far away, and how much
/// wider than the window. The place the film was moved in from is the
/// window itself; a place of the reduced search is looked at again all
/// round it, and is wider by a cell of that search.
#[derive(Clone, Copy, Debug)]
struct Look {
    near: Rect,
    offset: (i32, i32),
    slack: usize,
}

impl Patch {
    /// What the group did.
    pub fn did(&self) -> Spotted {
        self.did
    }

    /// The window around everything it changed.
    pub fn bound(&self) -> PixelRect {
        self.region.bound.pixels()
    }

    /// Samples it holds, for the memory it takes.
    pub fn samples(&self) -> usize {
        2 * self.region.len * self.under.len()
    }

    fn write(&self, film: &mut FilmMut, data: &[Vec<f64>]) {
        let (w, h) = (self.frame.0, self.frame.1);
        for (plane, samples) in film.planes.iter_mut().zip(data) {
            if (plane.width, plane.height) != (w, h) {
                continue;
            }
            self.region.each(&self.region.bound, |y, x0, x1, at| {
                plane.data[y * w + x0..y * w + x1].copy_from_slice(&samples[at..at + (x1 - x0)]);
            });
        }
    }

    /// Is this still what the group `members` of `spots` does, with
    /// `beside` the spots that lie where it looks? The group is the same
    /// spots in the same order; every spot that lay beside it still
    /// does; and one that has come to lie beside it lies on no place it
    /// looked at, so it finds the film it found.
    fn stays<'a>(
        &self,
        frame: &Frame,
        planes: usize,
        spots: &[Spot],
        members: &[usize],
        beside: &[usize],
        painted: &dyn Fn(usize) -> Option<&'a Painted>,
    ) -> bool {
        if self.frame != frame.key()
            || self.under.len() != planes
            || self.spots.len() != members.len()
            || !self.spots.iter().zip(members).all(|(a, &i)| *a == spots[i])
        {
            return false;
        }
        let mut still = vec![false; beside.len()];
        for old in &self.beside {
            match (0..beside.len()).find(|&k| !still[k] && spots[beside[k]] == *old) {
                Some(k) => still[k] = true,
                None => return false,
            }
        }
        beside.iter().zip(&still).filter(|(_, s)| !**s).all(|(&j, _)| {
            painted(j).is_none_or(|p| {
                !self
                    .looked
                    .iter()
                    .any(|l| l.near.moved(l.offset, l.slack, frame.w, frame.h).is_some_and(|r| p.meets(&r)))
            })
        })
    }
}

/// What turns the spotting that is on the film into another: the patches
/// to take off, by their place in the list, and the ones to lay on.
#[derive(Clone, Debug, Default)]
pub struct Change {
    off: Vec<usize>,
    on: Vec<Patch>,
}

impl Change {
    /// Nothing to take off and nothing to lay on.
    pub fn is_empty(&self) -> bool {
        self.off.is_empty() && self.on.is_empty()
    }
}

/// What the patches on a film did, together.
pub fn done(on: &[Patch]) -> Spotted {
    on.iter().fold(Spotted::default(), |a, p| Spotted {
        moved: a.moved + p.did.moved,
        closed: a.closed + p.did.closed,
        pixels: a.pixels + p.did.pixels,
    })
}

/// What has to change on `film`, which carries the patches `on`, so that
/// it is spotted with `spots`. Nothing is written: [`lay`] does that.
///
/// A patch stays when its group is still there and would be done the
/// same; the others come off, and the groups without one are done, on
/// the film as it was before any spot. The film after [`lay`] is then,
/// sample for sample, the film spotted with `spots` from the start.
pub fn change(film: &Film, on: &[Patch], spots: &[Spot], orientation: u16) -> Change {
    Medium::Film.change(film, on, spots, orientation)
}

impl Medium {
    /// One click per sensor pixel, independent of the zoom or display rotation.
    /// Used both as the hand sets the brush down and for saved recipes. A
    /// resize replaces the original click in place: its old footprint comes
    /// off before the new one is calculated. Keep exact subpixel placement
    /// on a repeat, so pointer jitter cannot change the mask at the rim.
    pub fn distinct_clicks(
        self,
        spots: &[Spot],
        (w, h): (usize, usize),
        orientation: u16,
    ) -> Cow<'_, [Spot]> {
        let Some(frame) = Frame::of(w, h, orientation) else { return Cow::Borrowed(spots) };
        self.distinct(spots, &frame)
    }

    fn distinct<'a>(self, spots: &'a [Spot], frame: &Frame) -> Cow<'a, [Spot]> {
        let mut centres = HashMap::new();
        let mut edited: Option<Vec<Spot>> = None;
        for (i, spot) in spots.iter().enumerate() {
            // Grouped film recipes predate click ownership. A drag can
            // deliberately paint across an earlier repair, so a subsequent
            // click must still be able to touch up the stroke.
            if let Some(pixel) =
                frame.click(spot).filter(|_| self == Self::Digital || spot.ordered || spot.adaptive)
            {
                let index = edited.as_ref().map_or(i, Vec::len);
                let first = *centres.entry(pixel).or_insert(index);
                if first != index {
                    let list = edited.get_or_insert_with(|| spots[..i].to_vec());
                    if list[first].d != spot.d {
                        list[first] = spot.clone();
                    }
                    continue;
                }
            } else if spot.points.len() > 1 {
                centres.clear();
            }
            if let Some(list) = &mut edited {
                list.push(spot.clone());
            }
        }
        edited.map_or(Cow::Borrowed(spots), Cow::Owned)
    }

    /// Plan a full development or an incremental brush edit using the same solver.
    pub fn change(self, film: &Film, on: &[Patch], spots: &[Spot], orientation: u16) -> Change {
        let all_off = || Change { off: (0..on.len()).collect(), on: Vec::new() };
        let (w, h) = film.size();
        let Some(frame) = Frame::of(w, h, orientation) else {
            return all_off();
        };
        if spots.is_empty() {
            return all_off();
        }
        let distinct = self.distinct(spots, &frame);
        let spots = distinct.as_ref();
        if self == Medium::Digital {
            return digital::change(film, on, spots, &frame);
        }
        // A new digital click can also be replayed after switching the
        // development to film. It is never part of a legacy group.
        let split = spots.iter().position(|s| s.ordered || s.adaptive).unwrap_or(spots.len());
        let mut change = Self::grouped(film, on, &spots[..split], frame);
        if split < spots.len() {
            speck::append(self, film, on, &spots[split..], &frame, &mut change);
        }
        change
    }

    fn grouped(film: &Film, on: &[Patch], spots: &[Spot], frame: Frame) -> Change {
        let (w, h) = film.size();
        let laid: Vec<Laid> = spots.iter().map(|s| Laid::of(s, &frame)).collect();
        let groups = groups(&laid);
        let mut group_of = vec![usize::MAX; spots.len()];
        for (g, members) in groups.iter().enumerate() {
            for &i in members {
                group_of[i] = g;
            }
        }
        let painted: Vec<OnceLock<Option<Painted>>> = (0..spots.len()).map(|_| OnceLock::new()).collect();
        let paint =
            |i: usize| painted[i].get_or_init(|| Painted::of(&laid[i].path, laid[i].r, w, h)).as_ref();
        // The spots of other groups that lie where a group looks for film.
        let beside: Vec<Vec<usize>> = groups
            .par_iter()
            .enumerate()
            .map(|(g, members)| {
                (0..spots.len())
                    .filter(|&j| group_of[j] != g)
                    .filter(|&j| {
                        laid[j].paint.is_some_and(|p| members.iter().any(|&m| laid[m].looks_at(&p, &frame)))
                    })
                    .collect()
            })
            .collect();

        let mut kept = vec![false; on.len()];
        let mut fresh: Vec<usize> = Vec::new();
        for (g, members) in groups.iter().enumerate() {
            let stays = (0..on.len()).find(|&p| {
                !kept[p]
                    && on[p].medium == Medium::Film
                    && !on[p].ordered
                    && on[p].stays(&frame, film.planes.len(), spots, members, &beside[g], &paint)
            });
            match stays {
                Some(p) => kept[p] = true,
                None => fresh.push(g),
            }
        }
        let new: Vec<Patch> = fresh
            .par_iter()
            .map(|&g| heal_group(film, on, &frame, spots, &laid, &groups[g], &beside[g], &paint))
            .collect();
        Change { off: (0..on.len()).filter(|&p| !kept[p]).collect(), on: new }
    }
}

/// Carry out a [`change`] on the planes it was worked out for: the
/// patches that go are taken off, and the film under them is as it was;
/// the new ones are laid on. `on` is the list the change was worked out
/// with, and is the film's list afterwards. Returns the windows whose
/// samples may have changed.
pub fn lay(film: &mut FilmMut, on: &mut Vec<Patch>, change: Change) -> Vec<PixelRect> {
    let mut touched = Vec::new();
    let mut off = change.off;
    off.sort_unstable();
    off.dedup();
    // From the end, so the places before it stay what they were.
    for &i in off.iter().rev() {
        if i < on.len() {
            let patch = on.swap_remove(i);
            patch.write(film, &patch.under);
            touched.push(patch.bound());
        }
    }
    for patch in change.on {
        patch.write(film, &patch.over);
        touched.push(patch.bound());
        on.push(patch);
    }
    touched
}

/// Read the planes as they will be just before this repair, without
/// changing the open picture while a worker is planning the edit.
struct Work<'a> {
    film: &'a Film<'a>,
    /// Patches to undo and, for ordered replay, earlier strokes to apply.
    under: Vec<&'a Patch>,
    over: Vec<&'a Patch>,
    w: usize,
    h: usize,
    region: Region,
    /// Plane by plane, the region's samples.
    data: Vec<Vec<f64>>,
}

impl<'a> Work<'a> {
    fn new(film: &'a Film<'a>, under: Vec<&'a Patch>, over: Vec<&'a Patch>, region: Region) -> Work<'a> {
        let (w, h) = film.size();
        let mut work = Work { film, under, over, w, h, region, data: Vec::new() };
        let mut data = Vec::with_capacity(film.planes.len());
        for plane in 0..film.planes.len() {
            let mut samples = vec![0.0; work.region.len];
            work.region.each(&work.region.bound, |y, x0, x1, at| {
                let row = work.read(plane, &Rect { x0, y0: y, x1, y1: y + 1 });
                samples[at..at + (x1 - x0)].copy_from_slice(&row);
            });
            data.push(samples);
        }
        work.data = data;
        work
    }

    fn planes(&self) -> usize {
        self.film.planes.len()
    }

    /// The samples of `plane` in the window `r`, row by row.
    fn read(&self, plane: usize, r: &Rect) -> Vec<f64> {
        let mut out = Self::original(self.film, &self.under, plane, r);
        for patch in &self.over {
            patch.region.copy_into(r, &patch.over[plane], &mut out);
        }
        if let Some(samples) = self.data.get(plane) {
            self.region.copy_into(r, samples, &mut out);
        }
        out
    }

    fn original(film: &Film, under: &[&Patch], plane: usize, r: &Rect) -> Vec<f64> {
        let rw = r.w();
        let mut out = Vec::with_capacity(rw * r.h());
        for y in r.y0..r.y1 {
            out.extend_from_slice(&film.planes[plane].row(y)[r.x0..r.x1]);
        }
        // As in lay(): overlapping strokes come off last to first.
        for patch in under.iter().rev() {
            if let Some(samples) = patch.under.get(plane) {
                patch.region.copy_into(r, samples, &mut out);
            }
        }
        out
    }

    /// Write one sample. A pixel outside the group's windows is not the
    /// group's to write, and stays.
    fn set(&mut self, plane: usize, x: usize, y: usize, v: f64) {
        if let Some(i) = self.region.index(x, y) {
            self.data[plane][i] = v;
        }
    }
}

/// Do one group on the film as it was: the spots `members` in their
/// order, each on what the ones before it left. What `beside` painted
/// is no film.
#[allow(clippy::too_many_arguments)]
fn heal_group<'a>(
    film: &Film,
    on: &[Patch],
    frame: &Frame,
    spots: &[Spot],
    laid: &[Laid],
    members: &[usize],
    beside: &[usize],
    painted: &dyn Fn(usize) -> Option<&'a Painted>,
) -> Patch {
    let (w, h) = (frame.w, frame.h);
    let windows: Vec<Rect> = members.iter().flat_map(|&i| laid[i].near.iter().copied()).collect();
    let region = Region::of(&windows).expect("a group has a window");
    let reach = members
        .iter()
        .filter_map(|&i| laid[i].bound.map(|b| b.grown(laid[i].reach, w, h)))
        .reduce(|a, b| a.with(&b))
        .unwrap_or(region.bound);
    let under: Vec<&Patch> = on
        .iter()
        .filter(|p| p.frame == frame.key() && p.under.len() == film.planes.len())
        .filter(|p| p.region.bound.meets(&reach))
        .collect();
    let mut work = Work::new(film, under, Vec::new(), region);
    let was = work.data.clone();
    let others: Vec<&Painted> = beside.iter().filter_map(|&j| painted(j)).collect();
    let mut did = Spotted::default();
    let mut looked = Vec::new();
    let mut own: Vec<Option<Painted>> = members.iter().map(|&i| painted(i).cloned()).collect();
    for (k, &i) in members.iter().enumerate() {
        let (earlier, rest) = own.split_at_mut(k);
        let Some((Some(mine), later)) = rest.split_first_mut() else {
            continue;
        };
        for &(cx, cy) in &laid[i].stops {
            match heal_step(&mut work, cx, cy, laid[i].rh, mine, earlier, later, &others, &mut looked) {
                Step::Nothing => {}
                Step::Moved(n) => {
                    did.moved += 1;
                    did.pixels += n;
                }
                Step::Closed(n) => {
                    did.closed += 1;
                    did.pixels += n;
                }
            }
        }
    }
    Patch {
        medium: Medium::Film,
        ordered: false,
        frame: frame.key(),
        spots: members.iter().map(|&i| spots[i].clone()).collect(),
        beside: beside.iter().map(|&j| spots[j].clone()).collect(),
        looked,
        region: work.region,
        under: was,
        over: work.data,
        did,
    }
}

enum Step {
    Nothing,
    /// Closed with film from nearby: the pixels replaced.
    Moved(usize),
    /// Closed from the rim alone: the pixels replaced.
    Closed(usize),
}

/// The density the spotting decides on. A sample that is no number
/// counts as no exposure.
#[inline]
fn density(v: f64) -> f32 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1e9) };
    (v + FLOOR).ln() as f32
}

/// The negative around a hole at one size: the density, where film may
/// not be taken from, and the pixels a place is compared on.
struct Level {
    /// Pixels of the negative to one cell.
    k: usize,
    gw: usize,
    gh: usize,
    guide: Vec<f32>,
    /// Summed area of the blocked cells, `(gw + 1) × (gh + 1)`.
    blocked: Vec<u32>,
    ring: Vec<Sample>,
    /// The hole: index into `guide`.
    inner: Vec<u32>,
    /// The cells the window around the hole covers.
    bx0: i32,
    by0: i32,
    bx1: i32,
    by1: i32,
    /// The ring's own sums, for [`Level::cost`].
    sums: Sums,
    /// The inverse of the ring's second moments about its centre.
    inv: [f64; 3],
    /// The ring's structure: the variance of its density about its level
    /// and slope.
    ring_var: f64,
    /// The range a place's inside may lie in.
    lo: f64,
    hi: f64,
}

/// A pixel of the ring: its index into the level's density, the density
/// there, and where it lies from the ring's centre.
#[derive(Clone, Copy)]
struct Sample {
    i: u32,
    t: f32,
    x: f32,
    y: f32,
}

/// Sums of a quantity over the ring: itself, its square, and itself
/// times each coordinate.
#[derive(Clone, Copy, Default)]
struct Sums {
    q: f64,
    qq: f64,
    qx: f64,
    qy: f64,
}

impl Level {
    fn summed(blocked: &[u8], gw: usize, gh: usize) -> Vec<u32> {
        let mut sat = vec![0u32; (gw + 1) * (gh + 1)];
        for y in 0..gh {
            let mut row = 0u32;
            for x in 0..gw {
                row += u32::from(blocked[y * gw + x]);
                sat[(y + 1) * (gw + 1) + x + 1] = sat[y * (gw + 1) + x + 1] + row;
            }
        }
        sat
    }

    /// The ring of a level: the cells `cells` of its density, `gw` to a row.
    fn ring_of(cells: &[u32], guide: &[f32], gw: usize) -> Vec<Sample> {
        let n = cells.len().max(1) as f64;
        let (mx, my) = cells.iter().fold((0.0, 0.0), |(x, y), &i| {
            (x + (i as usize % gw) as f64 / n, y + (i as usize / gw) as f64 / n)
        });
        cells
            .iter()
            .map(|&i| Sample {
                i,
                t: guide[i as usize],
                x: ((i as usize % gw) as f64 - mx) as f32,
                y: ((i as usize / gw) as f64 - my) as f32,
            })
            .collect()
    }

    fn measure(&mut self) {
        let mut sums = Sums::default();
        let (mut xx, mut xy, mut yy) = (0.0f64, 0.0f64, 0.0f64);
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for s in &self.ring {
            let (t, x, y) = (f64::from(s.t), f64::from(s.x), f64::from(s.y));
            sums.q += t;
            sums.qq += t * t;
            sums.qx += t * x;
            sums.qy += t * y;
            xx += x * x;
            xy += x * y;
            yy += y * y;
            lo = lo.min(t);
            hi = hi.max(t);
        }
        let det = xx * yy - xy * xy;
        // A ring that lies on one line has no slope across it.
        self.inv = if det > 1e-9 * (xx * yy).max(1e-30) { [yy / det, -xy / det, xx / det] } else { [0.0; 3] };
        self.sums = sums;
        self.ring_var = self.apart(&sums).2;
        let margin = 0.5 * (hi - lo) + 0.1;
        self.lo = lo - margin;
        self.hi = hi + margin;
    }

    /// A quantity on the ring taken apart: its mean, the variance its
    /// slope accounts for, and the variance of the rest.
    fn apart(&self, s: &Sums) -> (f64, f64, f64) {
        let n = self.ring.len().max(1) as f64;
        let mean = s.q / n;
        let total = (s.qq / n - mean * mean).max(0.0);
        let [a, b, c] = self.inv;
        let slope = ((a * s.qx * s.qx + 2.0 * b * s.qx * s.qy + c * s.qy * s.qy) / n).clamp(0.0, total);
        (mean, slope, total - slope)
    }

    /// May film be taken `(ox, oy)` cells away? The window there lies in
    /// the level and holds nothing painted.
    fn free(&self, ox: i32, oy: i32) -> bool {
        let (x0, y0, x1, y1) = (self.bx0 + ox, self.by0 + oy, self.bx1 + ox, self.by1 + oy);
        if x0 < 0 || y0 < 0 || x1 > self.gw as i32 || y1 > self.gh as i32 {
            return false;
        }
        let at = |x: i32, y: i32| self.blocked[y as usize * (self.gw + 1) + x as usize];
        at(x1, y1) + at(x0, y0) == at(x1, y0) + at(x0, y1)
    }

    /// What the place `(ox, oy)` cells away costs; `far` is its distance
    /// as a part of the reach.
    fn cost(&self, ox: i32, oy: i32, far: f64) -> f64 {
        let shift = oy as isize * self.gw as isize + ox as isize;
        let mut there = Sums::default();
        let mut both = 0.0f64;
        for p in &self.ring {
            let s = f64::from(self.guide[(p.i as isize + shift) as usize]);
            there.q += s;
            there.qq += s * s;
            there.qx += s * f64::from(p.x);
            there.qy += s * f64::from(p.y);
            both += s * f64::from(p.t);
        }
        let here = &self.sums;
        let diff = Sums {
            q: here.q - there.q,
            qq: here.qq - 2.0 * both + there.qq,
            qx: here.qx - there.qx,
            qy: here.qy - there.qy,
        };
        let (mean, slope, rest) = self.apart(&diff);
        let own = self.apart(&there).2;
        let mut outside = 0.0f64;
        for &i in &self.inner {
            let s = f64::from(self.guide[(i as isize + shift) as usize]);
            let e = (self.lo - s).max(s - self.hi).max(0.0);
            outside += e * e;
        }
        let outside = outside / self.inner.len().max(1) as f64;
        let base = rest
            + W_MEAN * (mean * mean + slope)
            + W_TEXTURE * (own - self.ring_var).abs()
            + W_INSIDE * outside;
        base * (1.0 + W_FAR * far * far) + 1e-12 * far * far
    }

    /// The best places among the offsets `xs × ys`, best first, no two
    /// nearer than `apart` cells. `reach` is the reach in cells.
    fn best(
        &self,
        xs: std::ops::RangeInclusive<i32>,
        ys: std::ops::RangeInclusive<i32>,
        reach: f64,
        keep: usize,
        apart: i32,
    ) -> Vec<Place> {
        let rows: Vec<i32> = ys.collect();
        let per_row: Vec<Vec<Place>> = rows
            .par_iter()
            .map(|&oy| {
                let mut row: Vec<Place> = Vec::new();
                for ox in xs.clone() {
                    if !self.free(ox, oy) {
                        continue;
                    }
                    let far = f64::from(ox * ox + oy * oy).sqrt() / reach.max(1.0);
                    row.push(Place { cost: self.cost(ox, oy, far), ox, oy });
                }
                row.sort_by(Place::order);
                // A row's places beyond these cannot be among the kept
                // ones: each kept place shuts out `2·apart − 1` of a row.
                row.truncate(keep * (2 * apart.max(1) as usize - 1));
                row
            })
            .collect();
        let mut all: Vec<Place> = per_row.into_iter().flatten().collect();
        all.sort_by(Place::order);
        let mut kept: Vec<Place> = Vec::new();
        for p in all {
            if kept.len() == keep {
                break;
            }
            if kept.iter().all(|q| (p.ox - q.ox).abs().max((p.oy - q.oy).abs()) >= apart) {
                kept.push(p);
            }
        }
        kept
    }
}

#[derive(Clone, Copy, Debug)]
struct Place {
    cost: f64,
    ox: i32,
    oy: i32,
}

impl Place {
    /// The cheaper first; of two that cost the same the nearer, then the
    /// upper, then the left one, so the order never depends on the
    /// threads.
    fn order(a: &Place, b: &Place) -> std::cmp::Ordering {
        let d = |p: &Place| i64::from(p.ox) * i64::from(p.ox) + i64::from(p.oy) * i64::from(p.oy);
        a.cost.total_cmp(&b.cost).then(d(a).cmp(&d(b))).then(a.oy.cmp(&b.oy)).then(a.ox.cmp(&b.ox))
    }
}

/// Every `n`-th of a list, so at most `most` remain.
fn thinned<T: Copy>(v: Vec<T>, most: usize) -> Vec<T> {
    if v.len() <= most {
        return v;
    }
    let stride = v.len().div_ceil(most);
    v.into_iter().step_by(stride).collect()
}

/// Close what is still open of `own` within `rh` of `(cx, cy)`. `earlier`
/// are the spots of its group before it, closed, `later` those still to
/// come, and `beside` the spots of other groups that lie within reach.
/// The places looked at closely are written to `looked`.
#[allow(clippy::too_many_arguments)]
fn heal_step(
    film: &mut Work,
    cx: f64,
    cy: f64,
    rh: f64,
    own: &mut Painted,
    earlier: &[Option<Painted>],
    later: &[Option<Painted>],
    beside: &[&Painted],
    looked: &mut Vec<Look>,
) -> Step {
    let (ring_w, near) = window(cx, cy, rh, film.w, film.h);
    let Some(near) = near else {
        return Step::Nothing;
    };
    let rn = rh + ring_w as f64;
    let (nw, nh) = (near.w(), near.h());

    // What each pixel around the hole is. The dust of a spot still to
    // come is dust here too.
    let waiting: Vec<&Painted> = later.iter().flatten().filter(|p| p.rect.meet(&near).is_some()).collect();
    let mut role = vec![OUT; nw * nh];
    let mut hole: Vec<usize> = Vec::new();
    for y in near.y0..near.y1 {
        for x in near.x0..near.x1 {
            let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
            let d2 = dx * dx + dy * dy;
            let i = (y - near.y0) * nw + (x - near.x0);
            role[i] = match own.at(x, y) {
                PENDING if d2 <= rh * rh => HOLE,
                PENDING => WAIT,
                _ if waiting.iter().any(|p| p.at(x, y) == PENDING) => WAIT,
                _ if d2 <= rn * rn => NEAR,
                _ => OUT,
            };
            if role[i] == HOLE {
                hole.push(i);
            }
        }
    }
    if hole.is_empty() {
        return Step::Nothing;
    }
    // The ring: film that does not touch anything painted and still open.
    let dusty = |i: usize| role[i] == HOLE || role[i] == WAIT;
    let ring: Vec<usize> = (0..nw * nh)
        .filter(|&i| {
            let (x, y) = (i % nw, i / nw);
            role[i] == NEAR
                && !(x > 0 && dusty(i - 1))
                && !(x + 1 < nw && dusty(i + 1))
                && !(y > 0 && dusty(i - nw))
                && !(y + 1 < nh && dusty(i + nw))
        })
        .collect();
    for &i in &ring {
        role[i] = RING;
    }

    let others = || earlier.iter().chain(later).flatten().chain(beside.iter().copied());
    let place = if ring.len() >= 8 {
        let found = find(film, &near, &role, &ring, &hole, rh, own, others());
        looked.extend(found.kept.iter().map(|&(offset, slack)| Look { near, offset, slack }));
        found.place
    } else {
        None
    };
    let n = match place {
        Some(offset) => {
            looked.push(Look { near, offset, slack: 0 });
            let fresh = |i: usize| own.at(near.x0 + i % nw, near.y0 + i / nw) == CLEAR;
            let n = move_in(film, &near, &role, &ring, &hole, (cx, cy), rh, ring_w, offset, &fresh);
            for &i in &hole {
                own.set(near.x0 + i % nw, near.y0 + i / nw, HEALED);
            }
            return Step::Moved(n);
        }
        None => close(film, &near, &role, &hole),
    };
    if n == 0 {
        // No rim yet: the hole stays open, and is no rim for a later step.
        return Step::Nothing;
    }
    for &i in &hole {
        own.set(near.x0 + i % nw, near.y0 + i / nw, HEALED);
    }
    Step::Closed(n)
}

/// What a search found.
struct Found {
    /// The place whose ring agrees best with the hole's, as an offset in
    /// pixels, or none when no film within reach may be taken.
    place: Option<(i32, i32)>,
    /// The places of a reduced search that were looked at again at full
    /// size: each an offset in pixels, and how far around it.
    kept: Vec<((i32, i32), usize)>,
}

/// Look for the film to move into a hole: see [`Found`].
#[allow(clippy::too_many_arguments)]
fn find<'a>(
    film: &Work,
    near: &Rect,
    role: &[u8],
    ring: &[usize],
    hole: &[usize],
    rh: f64,
    own: &Painted,
    others: impl Iterator<Item = &'a Painted>,
) -> Found {
    let (w, h) = (film.w, film.h);
    let nw = near.w();
    let reach = reach_of(rh);
    let search = near.grown(reach, w, h);
    let (sw, sh) = (search.w(), search.h());

    let guide: Vec<f32> = film.read(0, &search).par_iter().map(|&v| density(v)).collect();
    let mut blocked = vec![0u8; sw * sh];
    own.block(&search, &mut blocked);
    // The window's pixel `i` in the search window.
    let (ox0, oy0) = (near.x0 - search.x0, near.y0 - search.y0);
    let at = |i: usize| ((oy0 + i / nw) * sw + ox0 + i % nw) as u32;

    // The ring is compared on the film that can be found again. What
    // other spots painted is counted as it lies there, so a spot beside
    // this one does not change what this one does.
    let outside = |x: usize, y: usize| x < ox0 || y < oy0 || x >= ox0 + nw || y >= oy0 + near.h();
    let within = Within::of(&guide, &blocked, sw, &outside);
    for p in others {
        p.block(&search, &mut blocked);
    }
    let found_again: Vec<bool> = ring.iter().map(|&i| within.found_again(guide[at(i) as usize])).collect();
    let kept: Vec<usize> = ring.iter().zip(&found_again).filter(|(_, f)| **f).map(|(&i, _)| i).collect();
    let thinned_role: Vec<u8>;
    let (ring, role) = if kept.len() >= 8 && kept.len() < ring.len() {
        let mut r = role.to_vec();
        for (&i, _) in ring.iter().zip(&found_again).filter(|(_, f)| !**f) {
            r[i] = NEAR;
        }
        thinned_role = r;
        (&kept[..], &thinned_role[..])
    } else {
        (ring, role)
    };
    let k = ((2.0 * rh / COARSE_DIAMETER).floor() as usize).max(1);

    let mut fine = Level {
        k: 1,
        gw: sw,
        gh: sh,
        blocked: Level::summed(&blocked, sw, sh),
        ring: Vec::new(),
        inner: hole.iter().map(|&i| at(i)).collect(),
        bx0: ox0 as i32,
        by0: oy0 as i32,
        bx1: (ox0 + nw) as i32,
        by1: (oy0 + near.h()) as i32,
        sums: Sums::default(),
        inv: [0.0; 3],
        ring_var: 0.0,
        lo: 0.0,
        hi: 0.0,
        guide,
    };
    let ring_cells: Vec<u32> = ring.iter().map(|&i| at(i)).collect();
    if k == 1 {
        fine.ring = Level::ring_of(&ring_cells, &fine.guide, sw);
        fine.measure();
        let r = reach as i32;
        let place = fine.best(-r..=r, -r..=r, reach as f64, 1, 1).first().map(|p| (p.ox, p.oy));
        return Found { place, kept: Vec::new() };
    }

    // The reduced negative: whole cells of `k×k` pixels.
    let (gw, gh) = (sw / k, sh / k);
    let mut coarse = Level {
        k,
        gw,
        gh,
        guide: vec![0f32; gw * gh],
        blocked: Vec::new(),
        ring: Vec::new(),
        inner: Vec::new(),
        bx0: (ox0 / k) as i32,
        by0: (oy0 / k) as i32,
        bx1: (ox0 + nw).div_ceil(k) as i32,
        by1: (oy0 + near.h()).div_ceil(k) as i32,
        sums: Sums::default(),
        inv: [0.0; 3],
        ring_var: 0.0,
        lo: 0.0,
        hi: 0.0,
    };
    let mut cell_blocked = vec![0u8; gw * gh];
    let area = (k * k) as f64;
    for cy in 0..gh {
        for cx in 0..gw {
            let (mut sum, mut any) = (0.0f64, 0u8);
            for y in cy * k..(cy + 1) * k {
                for x in cx * k..(cx + 1) * k {
                    sum += f64::from(fine.guide[y * sw + x]);
                    any |= blocked[y * sw + x];
                }
            }
            coarse.guide[cy * gw + cx] = (sum / area) as f32;
            cell_blocked[cy * gw + cx] = any;
        }
    }
    coarse.blocked = Level::summed(&cell_blocked, gw, gh);
    // A cell is of the ring when all of it is, of the hole when any of it is.
    let role_at = |x: usize, y: usize| -> u8 {
        if x < ox0 || y < oy0 || x >= ox0 + nw || y >= oy0 + near.h() {
            OUT
        } else {
            role[(y - oy0) * nw + (x - ox0)]
        }
    };
    let mut coarse_ring: Vec<u32> = Vec::new();
    for cy in (coarse.by0 as usize)..(coarse.by1 as usize).min(gh) {
        for cx in (coarse.bx0 as usize)..(coarse.bx1 as usize).min(gw) {
            let (mut all_ring, mut any_hole) = (true, false);
            for y in cy * k..(cy + 1) * k {
                for x in cx * k..(cx + 1) * k {
                    let r = role_at(x, y);
                    all_ring &= r == RING;
                    any_hole |= r == HOLE;
                }
            }
            let i = (cy * gw + cx) as u32;
            if all_ring {
                coarse_ring.push(i);
            } else if any_hole {
                coarse.inner.push(i);
            }
        }
    }
    coarse.ring = Level::ring_of(&coarse_ring, &coarse.guide, gw);
    fine.ring = Level::ring_of(&thinned(ring_cells, RING_SAMPLES), &fine.guide, sw);
    fine.inner = thinned(std::mem::take(&mut fine.inner), INNER_SAMPLES);
    fine.measure();
    let r = reach as i32;
    if coarse.ring.len() < 8 {
        // Too little of the ring is whole cells: look at full size.
        let place = fine.best(-r..=r, -r..=r, reach as f64, 1, 1).first().map(|p| (p.ox, p.oy));
        return Found { place, kept: Vec::new() };
    }
    coarse.measure();
    let rc = (reach / k) as i32;
    let kept = coarse.best(-rc..=rc, -rc..=rc, rc as f64, KEEP, APART);
    let ki = k as i32;
    let mut best: Option<Place> = None;
    let mut again = Vec::with_capacity(kept.len());
    for c in kept {
        let (fx, fy) = (c.ox * coarse.k as i32, c.oy * coarse.k as i32);
        again.push(((fx, fy), k));
        if let Some(p) = fine.best(fx - ki..=fx + ki, fy - ki..=fy + ki, reach as f64, 1, 1).first() {
            if best.is_none_or(|b| Place::order(p, &b).is_lt()) {
                best = Some(*p);
            }
        }
    }
    Found { place: best.map(|p| (p.ox, p.oy)), kept: again }
}

/// How much film within reach has each density: the film `guide`, `w`
/// to a row, holds `outside` the window of the hole and not `blocked`.
struct Within {
    count: Vec<u32>,
    all: u32,
}

impl Within {
    // Densities run from the floor's, −6.9, to a film's clear base.
    const LOW: f64 = -8.0;
    const BINS: usize = 512;

    fn bin(t: f32) -> usize {
        (((f64::from(t) - Self::LOW) / (ALIKE / 2.0)).floor().max(0.0) as usize).min(Self::BINS - 1)
    }

    fn of(guide: &[f32], blocked: &[u8], w: usize, outside: &dyn Fn(usize, usize) -> bool) -> Within {
        let mut count = vec![0u32; Self::BINS];
        let mut all = 0u32;
        for (i, &t) in guide.iter().enumerate() {
            if blocked[i] == 0 && outside(i % w, i / w) {
                count[Self::bin(t)] += 1;
                all += 1;
            }
        }
        Within { count, all }
    }

    /// Is a density film that can be found again? At least [`RARE`] of
    /// the film within reach has it, to within [`ALIKE`]. With no film
    /// within reach every density is.
    fn found_again(&self, t: f32) -> bool {
        let b = Self::bin(t);
        let alike: u32 = self.count[b.saturating_sub(2)..=(b + 2).min(Self::BINS - 1)].iter().sum();
        self.all == 0 || f64::from(alike) >= RARE * f64::from(self.all)
    }
}

/// Gaussian blur of a `w×h` window, nothing beyond its edges.
fn blur(v: &[f64], w: usize, h: usize, sigma: f64) -> Vec<f64> {
    let k = crate::filter::gaussian_kernel(sigma);
    let r = k.len() / 2;
    let mut mid = vec![0.0; w * h];
    mid.par_chunks_mut(w).zip(v.par_chunks(w)).for_each(|(out, row)| {
        for (x, o) in out.iter_mut().enumerate() {
            let (lo, hi) = (x.saturating_sub(r), (x + r + 1).min(w));
            *o = (lo..hi).map(|i| row[i] * k[i + r - x]).sum();
        }
    });
    let mut out = vec![0.0; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let (lo, hi) = (y.saturating_sub(r), (y + r + 1).min(h));
        for j in lo..hi {
            let kj = k[j + r - y];
            for (o, m) in row.iter_mut().zip(&mid[j * w..(j + 1) * w]) {
                *o += kj * m;
            }
        }
    });
    out
}

/// The values given on the ring, smoothed, at every pixel of the window:
/// each pixel is the Gaussian mean of the ring around it.
fn smoothed_ring(values: &[f64], ring: &[usize], w: usize, h: usize, sigma: f64) -> Vec<f64> {
    let mut num = vec![0.0; w * h];
    let mut den = vec![0.0; w * h];
    let mut mean = 0.0;
    for &i in ring {
        num[i] = values[i];
        den[i] = 1.0;
        mean += values[i];
    }
    mean /= ring.len().max(1) as f64;
    let (num, den) = (blur(&num, w, h, sigma), blur(&den, w, h, sigma));
    num.iter().zip(&den).map(|(n, d)| if *d > 1e-9 { n / d } else { mean }).collect()
}

/// The middle one of `v`, the upper of two.
fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f64::total_cmp).1
}

/// The pixels of the ring on which the two films are the same film:
/// where `diff`, what the one is denser than the other, is a level and a
/// slope across the window and grain. Where the ring holds something the
/// moved film does not, the rest of a speck, the end of a hair, a twig,
/// the difference is neither, and that pixel says nothing about the
/// tone. The level and the slope are fitted to the pixels kept, and a
/// pixel is kept while it lies within [`TONE_GRAINS`] of the spread the
/// middle half of the ring has about them.
fn same_film(diff: &[f64], ring: &[usize], w: usize) -> Vec<usize> {
    let n = ring.len().max(1) as f64;
    let (mx, my) =
        ring.iter().fold((0.0, 0.0), |(x, y), &i| (x + (i % w) as f64 / n, y + (i / w) as f64 / n));
    let at = |i: usize| ((i % w) as f64 - mx, (i / w) as f64 - my);
    // Begin level: the middle of the ring's differences.
    let mut plane = [median(ring.iter().map(|&i| diff[i]).collect()), 0.0, 0.0];
    let mut kept: Vec<usize> = Vec::new();
    for _ in 0..TONE_ROUNDS {
        let off = |i: usize| {
            let (x, y) = at(i);
            (diff[i] - plane[0] - plane[1] * x - plane[2] * y).abs()
        };
        // The spread of a normal grain from its middle deviation.
        let spread = 1.4826 * median(ring.iter().map(|&i| off(i)).collect());
        let limit = TONE_GRAINS * spread.max(TONE_FLOOR);
        let now: Vec<usize> = ring.iter().copied().filter(|&i| off(i) <= limit).collect();
        if now == kept {
            break;
        }
        kept = now;
        if kept.len() < 8 {
            break;
        }
        // Least squares of level and slope over what is kept.
        let m = kept.len() as f64;
        let (mut sx, mut sy, mut sd) = (0.0, 0.0, 0.0);
        for &i in &kept {
            let (x, y) = at(i);
            (sx, sy, sd) = (sx + x, sy + y, sd + diff[i]);
        }
        let (cx, cy, cd) = (sx / m, sy / m, sd / m);
        let (mut xx, mut xy, mut yy, mut xd, mut yd) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for &i in &kept {
            let (x, y) = at(i);
            let (x, y, d) = (x - cx, y - cy, diff[i] - cd);
            (xx, xy, yy, xd, yd) = (xx + x * x, xy + x * y, yy + y * y, xd + x * d, yd + y * d);
        }
        let det = xx * yy - xy * xy;
        let (a, b) = if det > 1e-9 * (xx * yy).max(1e-30) {
            ((yy * xd - xy * yd) / det, (xx * yd - xy * xd) / det)
        } else {
            (0.0, 0.0)
        };
        plane = [cd - a * cx - b * cy, a, b];
    }
    // A ring with next to nothing in common with the moved film says
    // what it can.
    if kept.len() < 8 {
        ring.to_vec()
    } else {
        kept
    }
}

/// The surface that bends least across the hole: every pixel of `hole`
/// becomes the mean of its neighbours, the others stay. A neighbour
/// outside the window, or one `skip` names, is no neighbour. Successive
/// over-relaxation in the hole's own order, a fixed number of sweeps.
fn relax(v: &mut [f64], w: usize, h: usize, hole: &[usize], skip: &dyn Fn(usize) -> bool) {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for &i in hole {
        (x0, y0, x1, y1) = (x0.min(i % w), y0.min(i / w), x1.max(i % w), y1.max(i / w));
    }
    let n = (x1 - x0).max(y1 - y0) + 2;
    let omega = 2.0 / (1.0 + (std::f64::consts::PI / (n as f64 + 1.0)).sin());
    for _ in 0..3 * n + 8 {
        for &i in hole {
            let (x, y) = (i % w, i / w);
            let (mut sum, mut count) = (0.0, 0.0);
            let mut take = |j: usize| {
                if !skip(j) {
                    sum += v[j];
                    count += 1.0;
                }
            };
            if x > 0 {
                take(i - 1);
            }
            if x + 1 < w {
                take(i + 1);
            }
            if y > 0 {
                take(i - w);
            }
            if y + 1 < h {
                take(i + w);
            }
            if count > 0.0 {
                v[i] += omega * (sum / count - v[i]);
            }
        }
    }
}

/// The join: for each of the angles around `(lx, ly)`, how many pixels
/// beyond the hole's radius the moved film reaches. The closed line on
/// which `err`, the squared difference of the two films, sums to least;
/// from one angle to the next it steps by one pixel at most.
#[allow(clippy::too_many_arguments)]
fn seam(
    err: &[f64],
    role: &[u8],
    nw: usize,
    nh: usize,
    lx: f64,
    ly: f64,
    rh: f64,
    most: usize,
) -> Vec<usize> {
    let na = ((2.0 * std::f64::consts::PI * (rh + most as f64)).ceil() as usize).max(8);
    let nj = most + 1;
    // What the join costs at each angle and reach. Where it would leave
    // the frame or run into what is still open, it ends.
    let mut e = vec![f64::INFINITY; na * nj];
    for a in 0..na {
        let (sin, cos) = (a as f64 * 2.0 * std::f64::consts::PI / na as f64).sin_cos();
        for j in 0..nj {
            let radius = rh + j as f64 + 0.5;
            let (x, y) = ((lx + radius * cos).floor(), (ly + radius * sin).floor());
            let inside = x >= 0.0 && y >= 0.0 && (x as usize) < nw && (y as usize) < nh;
            let r = if inside { role[y as usize * nw + x as usize] } else { OUT };
            if r == NEAR || r == RING {
                e[a * nj + j] = err[y as usize * nw + x as usize];
            } else {
                e[a * nj + j] = 0.0;
                break;
            }
        }
    }
    let finite: Vec<f64> = e.iter().copied().filter(|v| v.is_finite()).collect();
    let smooth = 0.1 * finite.iter().sum::<f64>() / finite.len().max(1) as f64;

    let mut best: Option<(f64, Vec<usize>)> = None;
    let mut back = vec![0i8; na * nj];
    let mut acc = vec![f64::INFINITY; nj];
    let mut next = vec![f64::INFINITY; nj];
    for start in 0..nj {
        if !e[start].is_finite() {
            continue;
        }
        acc.fill(f64::INFINITY);
        acc[start] = e[start];
        for a in 1..na {
            for j in 0..nj {
                let mut from = (acc[j], 0i8);
                if j > 0 && acc[j - 1] + smooth < from.0 {
                    from = (acc[j - 1] + smooth, -1);
                }
                if j + 1 < nj && acc[j + 1] + smooth < from.0 {
                    from = (acc[j + 1] + smooth, 1);
                }
                next[j] = from.0 + e[a * nj + j];
                back[a * nj + j] = from.1;
            }
            std::mem::swap(&mut acc, &mut next);
        }
        // The line closes: its last reach is the first, or one from it.
        let mut end = (acc[start], start);
        if start > 0 && acc[start - 1] + smooth < end.0 {
            end = (acc[start - 1] + smooth, start - 1);
        }
        if start + 1 < nj && acc[start + 1] + smooth < end.0 {
            end = (acc[start + 1] + smooth, start + 1);
        }
        if end.0.is_finite() && best.as_ref().is_none_or(|b| end.0 < b.0) {
            let mut line = vec![0usize; na];
            let mut j = end.1;
            for a in (1..na).rev() {
                line[a] = j;
                j = (j as isize + isize::from(back[a * nj + j])) as usize;
            }
            line[0] = j;
            best = Some((end.0, line));
        }
    }
    best.map(|b| b.1).unwrap_or_else(|| vec![0; na])
}

/// Move the film `(ox, oy)` pixels away into the hole: matched in tone,
/// joined where the two differ least. Returns the pixels replaced.
#[allow(clippy::too_many_arguments)]
fn move_in(
    film: &mut Work,
    near: &Rect,
    role: &[u8],
    ring: &[usize],
    hole: &[usize],
    centre: (f64, f64),
    rh: f64,
    ring_w: usize,
    offset: (i32, i32),
    fresh: &dyn Fn(usize) -> bool,
) -> usize {
    let (nw, nh) = (near.w(), near.h());
    // The window the film is taken from: the search found it in the frame.
    let Some(from) = near.moved(offset, 0, film.w, film.h).filter(|f| (f.w(), f.h()) == (nw, nh)) else {
        return 0;
    };
    let at = |i: usize| (near.x0 + i % nw, near.y0 + i / nw);

    // The two films around the hole, as densities, and the film to move.
    let own: Vec<f64> = film.read(0, near).iter().map(|&v| f64::from(density(v))).collect();
    let src_lum = film.read(0, &from);
    let src: Vec<f64> = src_lum.iter().map(|&v| f64::from(density(v))).collect();

    // The tone: the ring's difference where the two are the same film,
    // smoothed, carried across the hole.
    let sigma = (2.0 * rh / 3.0).max(3.0);
    let diff: Vec<f64> = own.iter().zip(&src).map(|(a, b)| a - b).collect();
    let ring = &same_film(&diff, ring, nw)[..];
    let mut tone = smoothed_ring(&diff, ring, nw, nh, sigma);
    relax(&mut tone, nw, nh, hole, &|_| false);

    // The join.
    let err: Vec<f64> = (0..nw * nh)
        .map(|i| if role[i] == NEAR || role[i] == RING { (own[i] - src[i] - tone[i]).powi(2) } else { 0.0 })
        .collect();
    let err = blur(&err, nw, nh, 0.7);
    let (lx, ly) = (centre.0 - near.x0 as f64, centre.1 - near.y0 as f64);
    let line = seam(&err, role, nw, nh, lx, ly, rh, ring_w - 1);
    let na = line.len();
    let taken: Vec<usize> = (0..nw * nh)
        .filter(|&i| match role[i] {
            HOLE => true,
            NEAR | RING => {
                let (dx, dy) = ((i % nw) as f64 + 0.5 - lx, (i / nw) as f64 + 0.5 - ly);
                let turn = dy.atan2(dx).rem_euclid(2.0 * std::f64::consts::PI);
                let a = (turn / (2.0 * std::f64::consts::PI) * na as f64).round() as usize % na;
                let d = (dx * dx + dy * dy).sqrt();
                // Within the join. Nearer than the hole's radius lies
                // film the brush did not paint, and film closed before.
                d <= rh + line[a] as f64 && (d > rh || fresh(i))
            }
            _ => false,
        })
        .collect();

    // What is moved in is no lighter and no darker than the two films
    // are: a tone read where they have nothing in common moves nothing
    // out of the negative's range.
    let film_at = |i: usize| role[i] == NEAR || role[i] == RING;
    let range = |here: &[f64], there: &[f64]| {
        let lo = |v: &[f64]| (0..v.len()).filter(|&i| film_at(i)).map(|i| v[i]).fold(f64::MAX, f64::min);
        let hi = |v: &[f64]| (0..v.len()).filter(|&i| film_at(i)).map(|i| v[i]).fold(f64::MIN, f64::max);
        let all = |v: &[f64]| v.iter().fold((f64::MAX, f64::MIN), |(l, h), &x| (l.min(x), h.max(x)));
        let (l, h) = all(there);
        (lo(here).min(l), hi(here).max(h))
    };
    let own_lum = film.read(0, near);
    let (lo, hi) = range(&own_lum, &src_lum);
    let gain: Vec<f64> = tone.iter().map(|t| t.exp()).collect();
    for &i in &taken {
        let (x, y) = at(i);
        film.set(0, x, y, ((src_lum[i] + FLOOR) * gain[i] - FLOOR).clamp(lo, hi));
    }
    // The colour goes with the film: the same gain, and what then still
    // differs on the ring carried across as the luminance's tone was.
    for plane in 1..film.planes() {
        let (here, there) = (film.read(plane, near), film.read(plane, &from));
        let moved: Vec<f64> = there.iter().zip(&gain).map(|(c, g)| c * g).collect();
        let rest: Vec<f64> = here.iter().zip(&moved).map(|(c, m)| c - m).collect();
        let mut rest = smoothed_ring(&rest, ring, nw, nh, sigma);
        relax(&mut rest, nw, nh, hole, &|_| false);
        let (lo, hi) = range(&here, &there);
        for &i in &taken {
            let (x, y) = at(i);
            film.set(plane, x, y, (moved[i] + rest[i]).clamp(lo, hi));
        }
    }
    taken.len()
}

/// Close the hole from its rim alone: in each plane the surface that
/// bends least between the film around it. What is still open beside it
/// is no rim. Returns the pixels replaced, none when there is no rim.
fn close(film: &mut Work, near: &Rect, role: &[u8], hole: &[usize]) -> usize {
    let (nw, nh) = (near.w(), near.h());
    let rim: Vec<usize> = (0..nw * nh)
        .filter(|&i| {
            let (x, y) = (i % nw, i / nw);
            let holed = |j: usize| role[j] == HOLE;
            role[i] != HOLE
                && role[i] != WAIT
                && ((x > 0 && holed(i - 1))
                    || (x + 1 < nw && holed(i + 1))
                    || (y > 0 && holed(i - nw))
                    || (y + 1 < nh && holed(i + nw)))
        })
        .collect();
    if rim.is_empty() {
        return 0;
    }
    for plane in 0..film.planes() {
        let mut v = film.read(plane, near);
        let mean = rim.iter().map(|&i| v[i]).sum::<f64>() / rim.len() as f64;
        for &i in hole {
            v[i] = mean;
        }
        relax(&mut v, nw, nh, hole, &|j| role[j] == WAIT);
        for &i in hole {
            film.set(plane, near.x0 + i % nw, near.y0 + i / nw, v[i]);
        }
    }
    hole.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::Rng;

    /// Standard deviation of the test film's grain, as a density.
    const GRAIN: f64 = 0.06;
    /// What dust lets through.
    const DUST: f64 = 0.07;

    fn smooth(v: Vec<f64>, w: usize, h: usize, sigma: f64) -> Vec<f64> {
        crate::usm::gaussian_blur(&Plane::from_vec(w, h, v), sigma).data
    }

    /// Film grain: noise a little wider than a pixel, as a density.
    fn grain(rng: &mut Rng, w: usize, h: usize) -> Vec<f64> {
        let n = smooth((0..w * h).map(|_| rng.gaussian()).collect(), w, h, 0.8);
        let sd = (n.iter().map(|v| v * v).sum::<f64>() / n.len() as f64).sqrt();
        n.iter().map(|v| v / sd * GRAIN).collect()
    }

    /// A film of the density `tone(x, y)` with grain: its transmission.
    fn film(w: usize, h: usize, seed: u64, tone: impl Fn(f64, f64) -> f64) -> Plane {
        let mut rng = Rng::new(seed);
        let g = grain(&mut rng, w, h);
        Plane::from_vec(
            w,
            h,
            (0..w * h).map(|i| (tone((i % w) as f64, (i / w) as f64) + g[i]).exp()).collect(),
        )
    }

    /// A step from 0 to 1 across the line `a·x + b·y = c`, a pixel soft.
    fn step(w: usize, h: usize, a: f64, b: f64, c: f64) -> Vec<f64> {
        let hard =
            (0..w * h).map(|i| if a * (i % w) as f64 + b * (i / w) as f64 > c { 1.0 } else { 0.0 }).collect();
        smooth(hard, w, h, 1.1)
    }

    /// Dust of radius `r` at `(x, y)`: a soft-edged disc that lets
    /// [`DUST`] of the light through.
    fn dust(p: &mut Plane, x: f64, y: f64, r: f64) {
        for i in 0..p.data.len() {
            let d = (((i % p.width) as f64 - x).powi(2) + ((i / p.width) as f64 - y).powi(2)).sqrt();
            p.data[i] *= 1.0 - (1.0 - DUST) * (r - d + 0.5).clamp(0.0, 1.0);
        }
    }

    /// The brush of `d` pixels set down on the pixels `at` of an upright
    /// `w×h` negative.
    fn brush(w: usize, h: usize, d: f64, at: &[(f64, f64)]) -> Spot {
        let unit = crate::burn::unit(w, h);
        let points =
            at.iter().map(|&(x, y)| [(x + 0.5 - w as f64 / 2.0) / unit, (y + 0.5 - h as f64 / 2.0) / unit]);
        Spot { adaptive: false, ordered: false, d: d / unit, points: points.collect() }
    }

    #[test]
    fn film_clicks_keep_the_previous_pixels_and_replay_from_the_scan() {
        let (w, h) = (1200, 168);
        let scan = film(w, h, 808, |x, y| {
            let dust = |cx: f64| -0.56 * (-((x - cx).powi(2) + (y - 84.).powi(2)) / 5.).exp();
            -0.85 + x * 0.0001 + dust(560.) + dust(568.) + dust(576.)
        });
        let click = |x| Spot { ordered: true, ..brush(w, h, 19.5, &[(x, 84.)]) };
        let a = click(560.);
        let b = click(568.);
        let c = click(576.);
        let mut plane = scan.clone();
        let mut on = vec![];
        let mut edit = |spots: &[Spot], off: usize, add: usize| {
            let plan = change(&Film::of_plane(&plane), &on, spots, 1);
            assert_eq!((plan.off.len(), plan.on.len()), (off, add));
            lay(&mut FilmMut::of_plane(&mut plane), &mut on, plan);
            let mut fresh = scan.clone();
            heal_plane(&mut fresh, spots, 1);
            assert!(fresh == plane);
            plane.clone()
        };
        let one = edit(std::slice::from_ref(&a), 0, 1);
        assert!(one.at(560, 84) > scan.at(560, 84));
        let all = [a.clone(), b.clone(), c.clone()];
        let three = edit(&all, 0, 2);
        assert!(three.at(568, 84) > one.at(568, 84));
        for ((old, first), last) in scan.data.iter().zip(&one.data).zip(&three.data) {
            if old.to_bits() != first.to_bits() {
                assert_eq!(first.to_bits(), last.to_bits());
            }
        }
        assert!(edit(&all, 0, 0) == three);
        assert!(edit(&all[..1], 2, 0) == one);
        assert!(edit(&all, 0, 2) == three);
        edit(&[a.clone(), c], 2, 1);
        let legacy = brush(w, h, 8., &[(560., 84.)]);
        let saved = edit(std::slice::from_ref(&legacy), 2, 1);
        let mixed = edit(&[legacy.clone(), b], 0, 1);
        assert_eq!(mixed.at(560, 84), saved.at(560, 84));
        assert!(edit(&[legacy], 1, 0) == saved);
        assert!(edit(&[], 1, 0) == scan);
    }

    #[test]
    fn a_hundred_clicks_are_one_repair_and_resizing_restarts_from_the_scan() {
        let (w, h) = (1500, 109);
        let mut scan = film(w, h, 301, |x, _| -1. + x * 0.0001);
        dust(&mut scan, 750., 54., 3.);
        for (medium, rgb) in [
            (Medium::Film, false),
            (Medium::Film, true),
            (Medium::ColourFilm, true),
            (Medium::Digital, true),
            (Medium::Digital, false),
        ] {
            let chroma = || if rgb { Plane::zeros(w, h) } else { Plane::zeros(1, 1) };
            let original = Separation {
                lum: scan.clone(),
                c1: chroma(),
                c2: chroma(),
                mask_max: Plane::zeros(1, 1),
                rounds: 0,
                phase: crate::cfa::BayerPhase::RGGB,
            };
            let mut live = original.clone();
            let mut on = Vec::new();
            let click = |d, offset| Spot {
                ordered: medium != Medium::Digital,
                ..brush(w, h, d, &[(750. + offset, 54.)])
            };
            let mut spots = vec![click(19., 0.)];
            let mut edit = |list: &[Spot], differs: bool| {
                let plan = medium.change(&Film::of_separation(&live), &on, list, 1);
                assert_eq!(!plan.is_empty(), differs, "{medium:?}, {} clicks", list.len());
                lay(&mut FilmMut::of_separation(&mut live), &mut on, plan);
                assert_eq!(on.len(), usize::from(!list.is_empty()));
                live.lum.clone()
            };
            let first = edit(&spots, true);
            assert!(first != scan);
            for i in 1..100 {
                spots.push(click(19., if i % 2 == 0 { -0.3 } else { 0.2 }));
                assert!(edit(&spots, false) == first);
            }
            let mut replay = original.clone();
            medium.heal_separation(&mut replay, &spots, 1);
            assert!(replay.lum == first);
            for diameter in [29., 12.] {
                let resize = click(diameter, 0.);
                let mut fresh = original.clone();
                medium.heal_separation(&mut fresh, std::slice::from_ref(&resize), 1);
                spots.push(resize);
                assert!(edit(&spots, true) == fresh.lum);
            }
            assert!(edit(&spots[..1], true) == first);
            assert!(edit(&[], true) == scan);
        }
    }

    #[test]
    fn repeated_centres_survive_orientation_neighbours_and_legacy_film() {
        for orientation in 1..=8 {
            let (w, h) = if orientation < 5 { (1200, 123) } else { (123, 1200) };
            let at = |x| Spot { ordered: true, ..brush(w, h, 14., &[(x, 47.)]) };
            let a = at(60.);
            let b = at(61.);
            let legacy = Spot { ordered: false, ..a.clone() };
            let list = [legacy.clone(), legacy, a.clone(), b, at(59.7), a];
            let distinct = Medium::Film.distinct_clicks(&list, (1200, 123), orientation);
            assert_eq!(distinct.as_ref(), &list[..4]);
            let digital = Medium::Digital.distinct_clicks(&list[2..], (1200, 123), orientation);
            assert_eq!(digital.as_ref(), &list[2..4]);
        }
    }

    #[test]
    fn single_bad_scan_sample_does_not_cost_the_grain_around_it() {
        let (w, h) = (1200, 97);
        let clean = film(w, h, 304, |_, _| -1.);
        let spot = Spot { ordered: true, ..brush(w, h, 15., &[(600., 48.)]) };
        for medium in [Medium::Film, Medium::ColourFilm] {
            for bad in [0., 1.] {
                let mut s = Separation {
                    lum: clean.clone(),
                    c1: Plane::zeros(w, h),
                    c2: Plane::zeros(w, h),
                    mask_max: Plane::zeros(1, 1),
                    rounds: 0,
                    phase: crate::cfa::BayerPhase::RGGB,
                };
                s.lum.set(600, 48, bad);
                let did = medium.heal_separation(&mut s, std::slice::from_ref(&spot), 1);
                assert_eq!(did.pixels, 1);
                assert!((s.lum.at(600, 48) - clean.at(600, 48)).abs() < 0.05);
                s.lum.set(600, 48, clean.at(600, 48));
                assert!(s.lum == clean);
            }
        }
    }

    #[test]
    fn dense_obstructions_preserve_monochrome_texture_without_a_visible_disk() {
        let (w, h) = (1200, 144);
        let clean = film(w, h, 730, |x, _| -1. + x * 0.0001);
        let spot = Spot { ordered: true, ..brush(w, h, 22., &[(600., 72.)]) };
        let core = within(w, h, 600., 72., 8.);
        for medium in [Medium::Digital, Medium::Film] {
            let mut masked = clean.clone();
            for &i in &core {
                masked.data[i] *= 0.04;
            }
            medium.heal_plane(&mut masked, std::slice::from_ref(&spot), 1);
            let ratio = graininess(&masked, &clean, &core);
            assert!((0.8..1.25).contains(&ratio), "{medium:?}: grain {ratio}");
            assert!(error(&masked, &clean, &core) < 1.5);
        }
    }

    #[test]
    fn a_rounded_dust_shadow_does_not_leave_a_white_core_in_fine_grain() {
        let (w, h) = (1200, 111);
        let spot = Spot { ordered: true, ..brush(w, h, 24., &[(600., 55.)]) };
        let mut scan = film(w, h, 117, |_, _| -1.);
        let mut clean = scan.clone();
        for (i, value) in scan.data.iter_mut().enumerate() {
            let distance = (i % w) as f64 - 600.;
            let r = distance.hypot((i / w) as f64 - 55.);
            clean.data[i] = (-1. + (value.ln() + 1.) / 3.).exp();
            *value = clean.data[i] * (-1.1 * (-(r / 7.2).powf(2.6)).exp()).exp();
        }
        let original = scan.clone();
        Medium::Film.heal_plane(&mut scan, &[spot], 1);
        let core = within(w, h, 600., 55., 5.);
        let bias = core.iter().map(|&i| (scan.data[i] / clean.data[i]).ln()).sum::<f64>() / core.len() as f64;
        assert!(bias.abs() < 0.025, "density bias {bias}");
        let ratio = graininess(&scan, &clean, &core);
        assert!((0.65..1.45).contains(&ratio), "grain {ratio}");
        for (i, value) in scan.data.iter().enumerate() {
            if ((i % w) as f64 - 600.).hypot((i / w) as f64 - 55.) > 12. {
                assert_eq!(*value, original.data[i]);
            }
        }
    }

    #[test]
    fn default_film_click_uses_the_widest_fit_but_drags_keep_the_donor() {
        let (w, h) = (1200, 134);
        let mut scan = film(w, h, 66, |_, _| -1.);
        dust(&mut scan, 600., 67., 3.);
        let repair = |d, path: &[(f64, f64)], ordered| {
            let mut plane = scan.clone();
            let spot = Spot { ordered, ..brush(w, h, d, path) };
            spot.validate().unwrap();
            heal_plane(&mut plane, &[spot], 1);
            plane
        };
        let path = [(600., 67.), (613., 65.)];
        let single = &path[..1];
        let default = repair(24., single, true);
        assert!(default != scan);
        assert!(default == repair(23.5, single, true));
        assert!(repair(14., &path, true) == repair(14., &path, false));
        assert!(repair(3., single, true) == repair(3., single, false));
    }

    #[test]
    fn film_specks_are_bounded_even_at_the_frame_edge() {
        let (w, h) = (1200, 98);
        let scan = film(w, h, 232, |x, y| -1. - 0.7 * (-((x - 2.).powi(2) + (y - 1.).powi(2)) / 4.).exp());
        for d in [4.5, 12., 23.5] {
            let mut plane = scan.clone();
            let spot = Spot { ordered: true, ..brush(w, h, d, &[(2.3, 1.1)]) };
            let painted = Painted::of(&[(2.8, 1.6)], d / 2., w, h).unwrap();
            heal_plane(&mut plane, &[spot], 1);
            for (i, v) in plane.data.iter().enumerate() {
                assert!(v.is_finite());
                if painted.at(i % w, i / w) == CLEAR {
                    assert_eq!(v.to_bits(), scan.data[i].to_bits());
                }
            }
        }
        let mut flat = Plane::from_vec(w, 1, vec![0.5; w]);
        let spot = Spot { ordered: true, ..brush(w, 1, 15., &[(1199., 0.)]) };
        assert_eq!(heal_plane(&mut flat, &[spot], 1).pixels, 0);
        assert!(flat.data.iter().all(|&v| v == 0.5));
    }

    #[test]
    fn colour_repairs_preserve_channel_texture_inside_the_brush() {
        // Test the interior separately: a high-contrast rim can otherwise
        // compensate for a smooth centre in an aggregate sharpness score.
        let (w, h) = (193, 181);
        let mut rng = Rng::new(740);
        let mut plane = |bias, scale| {
            let data = grain(&mut rng, w, h).iter().map(|v| bias + v * scale).collect();
            Plane::from_vec(w, h, data)
        };
        let original = Separation {
            lum: plane(0.38, 0.18),
            c1: plane(-0.04, 0.07),
            c2: plane(0.015, 0.05),
            mask_max: Plane::zeros(1, 1),
            rounds: 0,
            phase: crate::cfa::BayerPhase::RGGB,
        };
        for medium in [Medium::Digital, Medium::ColourFilm] {
            for (d, length) in [(18., 0.), (36., 0.), (12., 22.)] {
                let path = [(96. - length, 90.), (96. + length, 90.)];
                let mut spot = brush(w, h, d, &path[..if length == 0. { 1 } else { 2 }]);
                spot.ordered = medium == Medium::ColourFilm;
                let dist = |i: usize| {
                    let dx = ((i % w) as f64 - 96.).abs();
                    (dx - length).max(0.).hypot((i / w) as f64 - 90.)
                };
                let mut s = original.clone();
                for i in 0..w * h {
                    if dist(i) < 0.5 * d - 1. {
                        s.lum.data[i] *= 0.09;
                        s.c1.data[i] *= 0.09;
                        s.c2.data[i] *= 0.09;
                    }
                }
                medium.heal_separation(&mut s, &[spot], 1);
                let inside: Vec<_> = (0..w * h).filter(|&i| dist(i) < d * 0.5 - 2.).collect();
                let roughness = |p: &Plane| {
                    let sum: f64 = inside
                        .iter()
                        .map(|&i| (p.data[i] - p.data[i + 1]).powi(2) + (p.data[i] - p.data[i + w]).powi(2))
                        .sum();
                    sum.sqrt()
                };
                for (name, got, clean) in
                    [("L", &s.lum, &original.lum), ("C1", &s.c1, &original.c1), ("C2", &s.c2, &original.c2)]
                {
                    let ratio = roughness(got) / roughness(clean);
                    assert!((0.75..1.30).contains(&ratio), "{medium:?} {d} {name}: {ratio}");
                    for i in 0..w * h {
                        if dist(i) > d * 0.5 {
                            assert_eq!(got.data[i], clean.data[i]);
                        }
                    }
                }
                assert!(inside.iter().all(|&i| (s.lum.data[i] - 0.38).abs() < 0.07));
            }
        }
    }

    #[test]
    fn colour_film_clicks_follow_the_dust_not_the_circle() {
        let (w, h) = (1000, 120);
        let mut scan = film(w, h, 501, |_, _| -1.);
        dust(&mut scan, 492., 60., 3.);
        dust(&mut scan, 501., 60., 3.);
        let mut s = Separation {
            lum: scan.clone(),
            c1: Plane::zeros(w, h),
            c2: Plane::zeros(w, h),
            mask_max: Plane::zeros(1, 1),
            rounds: 0,
            phase: crate::cfa::BayerPhase::RGGB,
        };
        let click = |x| Spot { ordered: true, ..brush(w, h, 20., &[(x, 60.)]) };
        let spots = [click(492.), click(501.)];
        let mut patches = Vec::new();
        let mut edit = |n| {
            let plan = Medium::ColourFilm.change(&Film::of_separation(&s), &patches, &spots[..n], 1);
            lay(&mut FilmMut::of_separation(&mut s), &mut patches, plan);
            s.lum.clone()
        };
        let first = edit(1);
        assert!(first.at(492, 60) > 0.25);
        assert_eq!(first.at(501, 60), scan.at(501, 60));
        let both = edit(2);
        assert!(both.at(501, 60) > 0.25);
        for (i, &v) in first.data.iter().enumerate() {
            if scan.data[i] != v {
                assert_eq!(v, both.data[i]);
            }
        }
        assert!(edit(1) == first);
        assert!(edit(0) == scan);
        assert!(edit(2) == both);
    }

    #[test]
    fn brush_follows_an_edge_in_colour_alone() {
        let (w, h) = (181, 160);
        let at = within(w, h, 90., 80., 10.);
        for slope in [0., 0.4, -0.75] {
            let edge = step(w, h, slope, 1., 80. + 90. * slope);
            let clean = Separation {
                lum: Plane::from_vec(w, h, vec![0.4; w * h]),
                c1: Plane::zeros(w, h),
                c2: Plane::from_vec(w, h, edge.iter().map(|v| 0.22 * (v - 0.5)).collect()),
                mask_max: Plane::zeros(1, 1),
                rounds: 0,
                phase: crate::cfa::BayerPhase::RGGB,
            };
            for medium in [Medium::Digital, Medium::ColourFilm] {
                let mut s = clean.clone();
                for &i in &at {
                    s.lum.data[i] = 1.;
                    s.c2.data[i] = 0.;
                }
                let mut spot = brush(w, h, 20., &[(90., 80.)]);
                spot.ordered = medium == Medium::ColourFilm;
                let did = medium.heal_separation(&mut s, &[spot], 1);
                assert_eq!(did.pixels, at.len());
                assert_eq!(s.lum, clean.lum);
                let error = s.c2.data.iter().zip(&clean.c2.data).map(|(a, b)| (a - b).abs()).sum::<f64>()
                    / at.len() as f64;
                assert!(error < 0.018, "{medium:?} slope {slope}: colour MAE {error}");
            }
        }
    }

    #[test]
    fn digital_carries_fine_lines_and_repeating_patterns_through_a_spot() {
        let (w, h) = (193, 163);
        let at = within(w, h, 96., 81., 12.);
        for pattern in 0..4 {
            let samples = (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f64 - 96., (i / w) as f64 - 81.);
                    match pattern {
                        0 => 0.55 - 0.4 * (-(y - 0.25 * x).powi(2) / 2.).exp(),
                        1 => 0.35 + 0.15 * (x * 0.82 + y * 0.39).cos(),
                        2 => {
                            if (x + 0.4 * y).abs() < 1.5 {
                                0.07
                            } else {
                                0.45
                            }
                        }
                        _ => {
                            if (i % w / 6 + i / w / 7) % 2 == 0 {
                                0.45
                            } else {
                                0.15
                            }
                        }
                    }
                })
                .collect();
            let clean = Plane::from_vec(w, h, samples);
            let mut result = clean.clone();
            for &i in &at {
                result.data[i] = 0.;
            }
            Medium::Digital.heal_plane(&mut result, &[brush(w, h, 24., &[(96., 81.)])], 1);
            let error =
                at.iter().map(|&i| (result.data[i] - clean.data[i]).abs()).sum::<f64>() / at.len() as f64;
            let centre = result.at(96, 81);
            assert!(
                error < 0.005 && (centre - clean.at(96, 81)).abs() < 0.02,
                "pattern {pattern}: {error} at centre {centre}"
            );
        }
    }

    #[test]
    fn digital_crosses_a_curved_wire_in_one_stroke() {
        // No second piece of the same arc fits both ends by translation.
        // Check continuity, allowing the path to miss the original by a pixel.
        let (w, h) = (160, 160);
        for radius in [20., 35., 55.] {
            let wire = |x: f64, y: f64| {
                let d = (x - 80. + radius).hypot(y - 80.) - radius;
                0.6 - 0.52 * (-d * d / 1.5).exp()
            };
            let mut p =
                Plane::from_vec(w, h, (0..w * h).map(|i| wire((i % w) as f64, (i / w) as f64)).collect());
            let spot = brush(w, h, 8., &[(58., 67.), (102., 93.)]);
            Medium::Digital.heal_plane(&mut p, &[spot], 1);
            let weakest =
                (76..=84).map(|y| (78..=81).map(|x| p.at(x, y)).fold(1., f64::min)).fold(0., f64::max);
            assert!(weakest < 0.37, "wire of radius {radius}: weakest pixel {weakest}");
        }
    }

    #[test]
    fn digital_preserves_the_texture_and_does_not_repaint_the_rim() {
        let (w, h) = (196, 175);
        let at = within(w, h, 100., 88., 12.);
        let mut rng = Rng::new(75);
        let clean = Plane::from_vec(
            w,
            h,
            (0..w * h)
                .map(|i| 0.1 + 0.001 * (i % w) as f64 + 0.0005 * (i / w) as f64 + 0.005 * rng.gaussian())
                .collect(),
        );
        let mut damaged = clean.clone();
        for &i in &at {
            damaged.data[i] = 0.;
        }
        let mut result = damaged.clone();
        let spot = brush(w, h, 24., &[(100., 88.)]);
        let did = Medium::Digital.heal_plane(&mut result, &[spot], 1);
        assert_eq!(did.pixels, at.len());
        for i in 0..w * h {
            if damaged.data[i] != 0. {
                assert_eq!(result.data[i], clean.data[i]);
            }
        }
        let rms = (at.iter().map(|&i| (result.data[i] - clean.data[i]).powi(2)).sum::<f64>()
            / at.len() as f64)
            .sqrt();
        let g = graininess(&result, &clean, &at);
        assert!(rms < 0.009 && (0.65..1.3).contains(&g), "rms {rms}, texture {g}");
    }

    #[test]
    fn digital_handles_a_long_scratch_a_corner_and_a_missing_source() {
        // The scratch crosses a tile boundary. The damaged samples are not
        // a source for either tile, even after the first has been written.
        let (w, h) = (525, 49);
        let clean = Plane::from_vec(w, h, (0..w * h).map(|i| 0.12 + 0.0004 * (i % w) as f64).collect());
        let mut p = clean.clone();
        for y in 22..=26 {
            p.row_mut(y).fill(1.);
        }
        p.set(0, 0, 0.);
        let spots = [brush(w, h, 7., &[(0., 24.), (524., 24.)]), brush(w, h, 5., &[(0., 0.)])];
        validate(&spots).unwrap();
        let did = Medium::Digital.heal_plane(&mut p, &spots, 1);
        assert!(did.moved >= 2);
        let max = p.data.iter().zip(&clean.data).map(|(a, b)| (a - b).abs()).fold(0., f64::max);
        assert!(max < 0.003, "maximum error along the stroke: {max}");

        // No 7 by 7 source fits. With a rim, use the rim. Without one
        // there is nothing to infer and the image must be left alone.
        let mut tiny = Plane::from_vec(5, 4, vec![0.25; 20]);
        tiny.set(2, 2, 1.);
        let did = Medium::Digital.heal_plane(&mut tiny, &[brush(5, 4, 2., &[(2., 2.)])], 1);
        assert_eq!(did.closed, 1);
        assert_eq!(tiny.data, vec![0.25; 20]);
        let mut one = Plane::from_vec(1, 1, vec![1.]);
        assert_eq!(
            Medium::Digital.heal_plane(&mut one, &[brush(1, 1, 1., &[(0., 0.)])], 1),
            Spotted::default()
        );
        assert_eq!(one.at(0, 0), 1.);
    }

    #[test]
    fn digital_never_samples_the_damage_under_the_current_stroke() {
        let (w, h) = (220, 160);
        let pristine = film(w, h, 421, |x, y| -1. + 0.2 * (x / 20.).cos() + 0.1 * (y / 8.).sin());
        let spots = [
            brush(w, h, 9., &[(25., 40.), (70., 85.), (112., 65.)]),
            brush(w, h, 16., &[(72., 85.)]),
            brush(w, h, 8., &[(96., 98.)]),
            brush(w, h, 10., &[(219., 159.)]),
        ];
        let frame = Frame::of(w, h, 1).unwrap();
        let mut before = pristine;
        for s in &spots {
            let mut mask = vec![0; w * h];
            let laid = Laid::of(s, &frame);
            Painted::of(&laid.path, laid.r, w, h)
                .unwrap()
                .block(&Rect { x0: 0, y0: 0, x1: w, y1: h }, &mut mask);
            let run = |value| {
                let mut p = before.clone();
                for (i, &m) in mask.iter().enumerate() {
                    if m != 0 {
                        p.data[i] = value;
                    }
                }
                Medium::Digital.heal_plane(&mut p, std::slice::from_ref(s), 1);
                p
            };
            let p = run(0.);
            let one = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap().install(|| run(1.));
            assert!(p == one);
            for (i, &m) in mask.iter().enumerate() {
                if m == 0 {
                    assert_eq!(p.data[i], before.data[i]);
                } else {
                    assert!(p.data[i].is_finite() && p.data[i] > 0.);
                }
            }
            before = p;
        }
    }

    #[test]
    fn digital_adds_only_the_new_stroke_even_when_it_crosses_an_old_one() {
        let (w, h) = (520, 144);
        let pristine = film(w, h, 421, |x, y| -1. + 0.2 * (x / 20.).cos() + 0.1 * (y / 8.).sin());
        let spots = [
            brush(w, h, 9., &[(70., 85.)]),
            brush(w, h, 9., &[(80., 85.)]),  // separate discs, touching windows
            brush(w, h, 7., &[(70., 108.)]), // donor area only
            brush(w, h, 5., &[(68., 70.), (73., 94.), (90., 93.)]),
            brush(w, h, 9., &[(70., 85.)]),             // repeat
            brush(w, h, 9., &[(0., 85.), (500., 85.)]), // crosses a tile boundary
        ];
        validate(&spots).unwrap();
        let mut live = pristine.clone();
        let mut on = Vec::new();
        for (i, spot) in spots.iter().enumerate() {
            let mut expected = live.clone();
            let did = Medium::Digital.heal_plane(&mut expected, std::slice::from_ref(spot), 1);
            let delta = Medium::Digital.change(&Film::of_plane(&live), &on, &spots[..=i], 1);
            assert_eq!((delta.off.len(), delta.on.len()), (0, 1), "stroke {i}");
            assert_eq!(delta.on[0].samples(), 2 * did.pixels);
            lay(&mut FilmMut::of_plane(&mut live), &mut on, delta);
            assert!(live == expected, "stroke {i} must see the accepted image");
            assert!(Medium::Digital.change(&Film::of_plane(&live), &on, &spots[..=i], 1).is_empty());
        }
        for n in [5, 4, 2, 1, 6, 0] {
            let delta = Medium::Digital.change(&Film::of_plane(&live), &on, &spots[..n], 1);
            lay(&mut FilmMut::of_plane(&mut live), &mut on, delta);
            let mut scratch = pristine.clone();
            Medium::Digital.heal_plane(&mut scratch, &spots[..n], 1);
            assert!(live == scratch, "incremental edit {n}");
        }
        assert!(live == pristine);
    }

    /// The window around a hole, and how far away its film was taken from.
    type Took = (Rect, (i32, i32));

    /// Spot one plane, and tell where each step took its film from,
    /// group by group.
    fn spotted(plane: &mut Plane, spots: &[Spot], orientation: u16) -> (Spotted, Vec<Took>) {
        let change = change(&Film::of_plane(plane), &[], spots, orientation);
        let mut on = Vec::new();
        lay(&mut FilmMut::of_plane(plane), &mut on, change);
        let took = on.iter().flat_map(|p| &p.looked).filter(|l| l.slack == 0).map(|l| (l.near, l.offset));
        (done(&on), took.collect())
    }

    fn within(w: usize, h: usize, x: f64, y: f64, r: f64) -> Vec<usize> {
        (0..w * h).filter(|&i| ((i % w) as f64 - x).powi(2) + ((i / w) as f64 - y).powi(2) <= r * r).collect()
    }

    /// The error of `got` against `want` over `at`, as densities, in
    /// units of what other grain of the same film would differ by.
    fn error(got: &Plane, want: &Plane, at: &[usize]) -> f64 {
        let ms =
            at.iter().map(|&i| (got.data[i].ln() - want.data[i].ln()).powi(2)).sum::<f64>() / at.len() as f64;
        ms.sqrt() / (GRAIN * 2f64.sqrt())
    }

    /// The grain of `got` over `at`, against that of `want`: the spread
    /// of the density about its neighbourhood.
    fn graininess(got: &Plane, want: &Plane, at: &[usize]) -> f64 {
        let fine = |p: &Plane| {
            let d: Vec<f64> = p.data.iter().map(|v| v.ln()).collect();
            let low = smooth(d.clone(), p.width, p.height, 1.5);
            let mean = at.iter().map(|&i| d[i] - low[i]).sum::<f64>() / at.len() as f64;
            (at.iter().map(|&i| (d[i] - low[i] - mean).powi(2)).sum::<f64>() / at.len() as f64).sqrt()
        };
        fine(got) / fine(want)
    }

    /// Dust on an even tone with a slow gradient: what comes back is
    /// film. It differs from the film that was there as other grain of
    /// that film would, and it is as grainy. Closed from the rim alone
    /// the tone is right and the grain is gone, which is what a spot
    /// shows as on a print.
    #[test]
    fn dust_on_an_even_tone_becomes_film_again() {
        let (w, h) = (200, 150);
        let clean = film(w, h, 3, |x, y| -1.0 + 0.4 * x / 200.0 + 0.2 * y / 150.0);
        let mut dusty = clean.clone();
        dust(&mut dusty, 100.0, 70.0, 5.0);
        let spot = brush(w, h, 16.0, &[(100.0, 70.0)]);
        let at = within(w, h, 100.0, 70.0, 8.0);
        assert!(error(&dusty, &clean, &at) > 10.0);

        let mut healed = dusty.clone();
        let did = heal_plane(&mut healed, &[spot], 1);
        assert_eq!((did.moved, did.closed), (1, 0));
        assert!(did.pixels >= at.len(), "{did:?}");
        let (e, g) = (error(&healed, &clean, &at), graininess(&healed, &clean, &at));
        assert!(e < 1.3, "error {e}");
        assert!((0.8..1.25).contains(&g), "grain {g}");

        // The same hole closed without film.
        let mut flat = dusty.clone();
        let near = Rect::of_box(100.5 - 16.0, 70.5 - 16.0, 100.5 + 16.0, 70.5 + 16.0, w, h).unwrap();
        let role: Vec<u8> = (0..near.w() * near.h())
            .map(|i| {
                let (x, y) = ((near.x0 + i % near.w()) as f64 + 0.5, (near.y0 + i / near.w()) as f64 + 0.5);
                if (x - 100.5).powi(2) + (y - 70.5).powi(2) <= 64.0 {
                    HOLE
                } else {
                    NEAR
                }
            })
            .collect();
        let hole: Vec<usize> = (0..role.len()).filter(|&i| role[i] == HOLE).collect();
        let whole = Rect { x0: 0, y0: 0, x1: w, y1: h };
        flat.data = {
            let film = Film::of_plane(&flat);
            let mut work = Work::new(&film, Vec::new(), Vec::new(), Region::of(&[near]).unwrap());
            close(&mut work, &near, &role, &hole);
            work.read(0, &whole)
        };
        assert!(error(&flat, &clean, &at) < 1.5);
        let g = graininess(&flat, &clean, &at);
        assert!(g < 0.4, "grain of a hole closed from its rim {g}");
    }

    /// Dust on an edge and on a wire: both run on under it. Only a
    /// place on the same edge has a ring that agrees, so that is where
    /// the film is taken.
    #[test]
    fn an_edge_and_a_wire_run_on_under_the_dust() {
        let (w, h) = (220, 160);
        let edge = step(w, h, 0.35, 1.0, 130.0);
        let wire = smooth(
            (0..w * h)
                .map(|i| if ((i / w) as f64 - 40.0 - 0.12 * (i % w) as f64).abs() < 1.5 { 1.0 } else { 0.0 })
                .collect(),
            w,
            h,
            0.8,
        );
        let clean = film(w, h, 5, |x, y| {
            let i = y as usize * w + x as usize;
            -1.1 + 0.55 * edge[i] - 0.45 * wire[i]
        });
        // On the edge at x = 100: y = 130 − 35 = 95. On the wire at
        // x = 150: y = 40 + 18 = 58.
        let places = [(100.0, 95.0), (150.0, 58.0)];
        let mut dusty = clean.clone();
        for (x, y) in places {
            dust(&mut dusty, x, y, 6.0);
        }
        let spots: Vec<Spot> = places.iter().map(|&p| brush(w, h, 20.0, &[p])).collect();
        let mut healed = dusty.clone();
        let (_, took) = spotted(&mut healed, &spots, 1);
        let from: Vec<(i32, i32)> = took.iter().map(|t| t.1).collect();
        for (x, y) in places {
            let at = within(w, h, x, y, 10.0);
            let (e, g) = (error(&healed, &clean, &at), graininess(&healed, &clean, &at));
            assert!(e < 1.3, "error {e} at {x},{y}");
            assert!((0.8..1.25).contains(&g), "grain {g} at {x},{y}");
        }
        // The film was taken along the edge, which falls 0.35 a pixel,
        // and along the wire, which falls 0.12.
        let along = |(ox, oy): (i32, i32), slope: f64| (f64::from(oy) - slope * f64::from(ox)).abs();
        assert!(along(from[0], -0.35) <= 1.5, "{:?}", from[0]);
        assert!(along(from[1], 0.12) <= 1.5, "{:?}", from[1]);
    }

    /// A hair drawn over in one stroke, across an edge: the brush is set
    /// down along it, each step takes its own film, and what is left is
    /// film with the edge in it.
    #[test]
    fn a_hair_is_taken_off_in_one_stroke() {
        let (w, h) = (240, 160);
        let edge = step(w, h, 0.35, 1.0, 120.0);
        let clean = film(w, h, 9, |x, y| -1.2 + 0.6 * x / 240.0 + 0.55 * edge[y as usize * w + x as usize]);
        let path: Vec<(f64, f64)> = (0..=60)
            .map(|i| {
                let t = f64::from(i) / 60.0;
                (30.0 + 170.0 * t, 130.0 - 100.0 * t + 12.0 * (5.0 * t).sin())
            })
            .collect();
        let mut dusty = clean.clone();
        let on_hair: Vec<f64> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f64, (i / w) as f64);
                path.windows(2)
                    .map(|s| {
                        let (vx, vy) = (s[1].0 - s[0].0, s[1].1 - s[0].1);
                        let t =
                            (((x - s[0].0) * vx + (y - s[0].1) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
                        ((x - s[0].0 - t * vx).powi(2) + (y - s[0].1 - t * vy).powi(2)).sqrt()
                    })
                    .fold(f64::MAX, f64::min)
            })
            .collect();
        for (v, d) in dusty.data.iter_mut().zip(&on_hair) {
            *v *= 1.0 - (1.0 - DUST) * (1.6 - d + 0.5).clamp(0.0, 1.0);
        }
        let at: Vec<usize> = (0..w * h).filter(|&i| on_hair[i] <= 4.0).collect();
        assert!(error(&dusty, &clean, &at) > 10.0);
        let mut healed = dusty.clone();
        let did = heal_plane(&mut healed, &[brush(w, h, 9.0, &path)], 1);
        assert!(did.moved > 30 && did.closed == 0, "{did:?}");
        let (e, g) = (error(&healed, &clean, &at), graininess(&healed, &clean, &at));
        assert!(e < 1.3, "error {e}");
        assert!((0.8..1.25).contains(&g), "grain {g}");
    }

    /// What a stroke replaces is of one piece: the film between what was
    /// painted and the join goes with it, and none is left standing as
    /// a line inside.
    #[test]
    fn a_stroke_leaves_no_film_standing_inside_its_join() {
        let (w, h) = (200, 160);
        let edge = step(w, h, 1.0, 0.2, 110.0);
        for (seed, d) in [(21, 9.0), (22, 18.0), (23, 31.0)] {
            let clean =
                film(w, h, seed, |x, y| -1.0 + 0.3 * y / 160.0 + 0.6 * edge[y as usize * w + x as usize]);
            let path = [(70.0, 50.0), (84.0, 72.0), (108.0, 86.0), (126.0, 110.0)];
            let mut healed = clean.clone();
            heal_plane(&mut healed, &[brush(w, h, d, &path)], 1);
            // The film that stayed, reached from the frame's border.
            let stayed: Vec<bool> = healed.data.iter().zip(&clean.data).map(|(a, b)| a == b).collect();
            let mut reached = vec![false; w * h];
            let mut todo: Vec<usize> = (0..w * h)
                .filter(|&i| i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1)
                .collect();
            while let Some(i) = todo.pop() {
                if reached[i] || !stayed[i] {
                    continue;
                }
                reached[i] = true;
                let (x, y) = (i % w, i / w);
                let next = [
                    (x > 0, i.wrapping_sub(1)),
                    (x + 1 < w, i + 1),
                    (y > 0, i.wrapping_sub(w)),
                    (y + 1 < h, i + w),
                ];
                todo.extend(next.iter().filter(|n| n.0).map(|n| n.1));
            }
            let inside = (0..w * h).filter(|&i| stayed[i] && !reached[i]).count();
            // A sample may come back as it was by chance: grain is coarse.
            assert!(inside <= 2, "{inside} samples left standing inside a stroke of {d} pixels");
        }
    }

    /// The ring around a hole may hold what the film nearby does not:
    /// the rest of a speck the brush did not quite cover, the end of a
    /// twig. That is not tone, and it is not film to look for. The hole
    /// is closed with film of the tone around it, and nothing of the
    /// speck is drawn out into it.
    #[test]
    fn what_the_film_nearby_does_not_hold_does_not_shade_the_hole() {
        let (w, h) = (220, 160);
        let clean = film(w, h, 31, |x, y| -1.0 + 0.3 * x / 220.0 + 0.2 * y / 160.0);
        // A speck half under the brush, and one next to a stub no other
        // place has.
        let mut half = clean.clone();
        dust(&mut half, 70.0, 80.0, 5.0);
        let mut stub = clean.clone();
        dust(&mut stub, 150.0, 80.0, 4.0);
        for (i, v) in stub.data.iter_mut().enumerate() {
            let (x, y) = ((i % w) as f64, (i / w) as f64);
            if (x - 161.0).abs() <= 2.0 && (y - 82.0).abs() <= 6.0 {
                *v *= 3.0;
            }
        }
        for (dusty, spot, (bx, by), speck) in [
            (&half, brush(w, h, 14.0, &[(75.0, 80.0)]), (75.0, 80.0), (70.0, 80.0, 6.5)),
            (&stub, brush(w, h, 14.0, &[(150.0, 80.0)]), (150.0, 80.0), (161.0, 82.0, 8.0)),
        ] {
            let mut healed = dusty.clone();
            let did = heal_plane(&mut healed, &[spot], 1);
            assert_eq!((did.moved, did.closed), (1, 0));
            // Under the brush, and around it where neither the speck nor
            // the stub lay.
            let beside = |i: usize| {
                ((i % w) as f64 - speck.0).powi(2) + ((i / w) as f64 - speck.1).powi(2) <= speck.2 * speck.2
            };
            let under: Vec<usize> = within(w, h, bx, by, 7.0).into_iter().filter(|&i| !beside(i)).collect();
            let around: Vec<usize> = within(w, h, bx, by, 15.0).into_iter().filter(|&i| !beside(i)).collect();
            let (e, g) = (error(&healed, &clean, &under), graininess(&healed, &clean, &under));
            assert!(e < 1.3, "error {e} under the brush at {bx},{by}");
            assert!((0.8..1.25).contains(&g), "grain {g} at {bx},{by}");
            let e = error(&healed, &clean, &around);
            assert!(e < 1.0, "error {e} around the brush at {bx},{by}");
            // The tone of the hole is the tone of the film around it.
            let mean = |p: &Plane| under.iter().map(|&i| p.data[i].ln()).sum::<f64>() / under.len() as f64;
            let off = (mean(&healed) - mean(&clean)).abs();
            assert!(off < 0.5 * GRAIN, "the hole is {off} off the tone at {bx},{by}");
        }
    }

    /// A wide spot is looked for on a reduced negative first. Next to a
    /// wire it still takes film that has no wire in it.
    #[test]
    fn a_wide_spot_is_found_on_the_reduced_negative() {
        let (w, h) = (360, 300);
        let wire = smooth(
            (0..w * h).map(|i| if ((i / w) as f64 - 60.0).abs() < 1.5 { 1.0 } else { 0.0 }).collect(),
            w,
            h,
            0.8,
        );
        let clean = film(w, h, 13, |x, y| {
            let bump = (-(((x - 200.0) / 90.0).powi(2) + ((y - 130.0) / 70.0).powi(2))).exp();
            -1.2 + 0.5 * x / 360.0 + 0.35 * bump - 0.45 * wire[y as usize * w + x as usize]
        });
        let mut dusty = clean.clone();
        dust(&mut dusty, 170.0, 150.0, 16.0);
        let d = 48.0;
        assert!(2.0 * (d / 2.0) / COARSE_DIAMETER >= 2.0, "the spot is wide enough to be reduced");
        let mut healed = dusty.clone();
        let did = heal_plane(&mut healed, &[brush(w, h, d, &[(170.0, 150.0)])], 1);
        assert_eq!((did.moved, did.closed), (1, 0));
        let at = within(w, h, 170.0, 150.0, 24.0);
        let (e, g) = (error(&healed, &clean, &at), graininess(&healed, &clean, &at));
        assert!(e < 1.3, "error {e}");
        assert!((0.8..1.25).contains(&g), "grain {g}");
    }

    /// The colour goes with the film. Dust takes the light from all
    /// three channels; after the spotting each of them is film again, so
    /// every mix and every frame of a plate is.
    #[test]
    fn the_colour_goes_with_the_film() {
        let (w, h) = (200, 150);
        let channel = |seed: u64, base: f64, slope: f64| film(w, h, seed, |x, _| base + slope * x / 200.0);
        let (r, g, b) = (channel(21, -0.6, 0.5), channel(22, -1.0, 0.2), channel(23, -1.4, -0.3));
        let separation = |r: &Plane, g: &Plane, b: &Plane| {
            let at = |f: &dyn Fn(f64, f64, f64) -> f64| {
                Plane::from_vec(w, h, (0..w * h).map(|i| f(r.data[i], g.data[i], b.data[i])).collect())
            };
            Separation {
                lum: at(&|r, g, b| 0.25 * (r + 2.0 * g + b)),
                c1: at(&|r, g, b| 0.25 * (2.0 * g - r - b)),
                c2: at(&|r, _, b| 0.25 * (r - b)),
                mask_max: Plane::zeros(1, 1),
                rounds: 0,
                phase: crate::cfa::BayerPhase::RGGB,
            }
        };
        let clean = separation(&r, &g, &b);
        let (mut rd, mut gd, mut bd) = (r.clone(), g.clone(), b.clone());
        for p in [&mut rd, &mut gd, &mut bd] {
            dust(p, 90.0, 80.0, 5.0);
        }
        let mut sep = separation(&rd, &gd, &bd);
        let did = heal_separation(&mut sep, &[brush(w, h, 16.0, &[(90.0, 80.0)])], 1);
        assert_eq!((did.moved, did.closed), (1, 0));
        let at = within(w, h, 90.0, 80.0, 8.0);
        // Each channel of the spotted separation against the film's.
        let channels = |s: &Separation| {
            let at = |f: &dyn Fn(f64, f64, f64) -> f64| {
                Plane::from_vec(
                    w,
                    h,
                    (0..w * h).map(|i| f(s.lum.data[i], s.c1.data[i], s.c2.data[i])).collect(),
                )
            };
            [at(&|l, c1, c2| l - c1 + 2.0 * c2), at(&|l, c1, _| l + c1), at(&|l, c1, c2| l - c1 - 2.0 * c2)]
        };
        for (got, want) in channels(&sep).iter().zip(&channels(&clean)) {
            let e = error(got, want, &at);
            assert!(e < 1.3, "error {e}");
        }
        // One plane is spotted as the luminance of three is.
        let mut lum = separation(&rd, &gd, &bd).lum;
        heal_plane(&mut lum, &[brush(w, h, 16.0, &[(90.0, 80.0)])], 1);
        assert_eq!(lum.data, sep.lum.data);
    }

    /// The same spots on the same negative give the same samples, on one
    /// thread and on many.
    #[test]
    fn the_same_spots_give_the_same_samples() {
        let (w, h) = (260, 200);
        let mut dusty = film(w, h, 31, |x, y| -1.0 + 0.3 * (x / 40.0).sin() * (y / 30.0).cos());
        dust(&mut dusty, 60.0, 50.0, 4.0);
        dust(&mut dusty, 150.0, 120.0, 14.0);
        let spots = [
            brush(w, h, 14.0, &[(60.0, 50.0)]),
            brush(w, h, 44.0, &[(150.0, 120.0)]),
            brush(w, h, 7.0, &[(20.0, 150.0), (60.0, 170.0), (110.0, 160.0)]),
        ];
        let run = || {
            let mut p = dusty.clone();
            heal_plane(&mut p, &spots, 1);
            p.data.iter().map(|v| v.to_bits()).collect::<Vec<u64>>()
        };
        let many = run();
        assert_eq!(run(), many);
        let one = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap().install(run);
        assert_eq!(one, many);
        let three = rayon::ThreadPoolBuilder::new().num_threads(3).build().unwrap().install(run);
        assert_eq!(three, many);
    }

    /// Whatever is painted, and wherever: over the border, off the frame,
    /// one spot over another, a stroke back over itself, on a colour
    /// negative stored in any orientation. What comes back is a negative,
    /// every sample a number within what the film held, the same one a
    /// second time.
    #[test]
    fn whatever_is_painted_a_negative_comes_back() {
        let mut rng = Rng::new(97);
        for trial in 0..24u16 {
            let (w, h) = (90 + 110 * usize::from(trial % 5), 60 + 70 * usize::from(trial % 7));
            // Every third film has the edge of a holder in it: next to
            // clear film, nearly none.
            let holder =
                |x: f64, y: f64| if trial % 3 == 0 && x + 0.5 * y > 0.6 * w as f64 { -5.0 } else { 0.0 };
            let lum = film(w, h, 200 + u64::from(trial), |x, y| {
                -1.2 + 0.5 * (x / 17.0).sin() + 0.004 * y + holder(x, y)
            });
            let sep = Separation {
                c1: film(w, h, 300 + u64::from(trial), |x, _| -2.0 + 0.01 * x),
                c2: film(w, h, 400 + u64::from(trial), |_, y| -2.0 + 0.01 * y),
                lum,
                mask_max: Plane::zeros(w, h),
                rounds: 0,
                phase: crate::cfa::BayerPhase::RGGB,
            };
            let spots: Vec<Spot> = (0..1 + rng.next_u64() % 12)
                .map(|_| {
                    let n = 1 + (rng.next_u64() % 6) as usize;
                    let mut at = [1.4 * rng.uniform() - 0.7, 1.4 * rng.uniform() - 0.7];
                    let points = (0..n)
                        .map(|_| {
                            at = [at[0] + 0.1 * rng.gaussian(), at[1] + 0.1 * rng.gaussian()]
                                .map(|v| v.clamp(-2.0, 2.0));
                            at
                        })
                        .collect();
                    Spot {
                        adaptive: false,
                        ordered: false,
                        d: DIAMETER_LIMIT * (1.0 - rng.uniform()).max(1e-6),
                        points,
                    }
                })
                .collect();
            validate(&spots).unwrap();
            let orientation = 1 + trial % 8;
            let mut healed = sep.clone();
            let did = heal_separation(&mut healed, &spots, orientation);
            for (got, was) in [(&healed.lum, &sep.lum), (&healed.c1, &sep.c1), (&healed.c2, &sep.c2)] {
                let (lo, hi) =
                    was.data.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
                assert_eq!((got.width, got.height), (w, h));
                for &v in &got.data {
                    assert!(v.is_finite() && v >= lo && v <= hi, "trial {trial}: {v} of {lo}..{hi}");
                }
            }
            let changed = healed.lum.data.iter().zip(&sep.lum.data).filter(|(a, b)| a != b).count();
            // A pixel painted twice is replaced twice.
            assert!(changed <= did.pixels, "trial {trial}");
            let mut again = sep.clone();
            assert_eq!(heal_separation(&mut again, &spots, orientation), did);
            assert_eq!(again.lum, healed.lum);
            assert_eq!(again.c1, healed.c1);
            assert_eq!(again.c2, healed.c2);
        }
    }

    /// Nothing changes beyond the ring of a spot, all that was painted
    /// changes, and no spots change nothing.
    #[test]
    fn a_spot_stays_within_its_ring() {
        let (w, h) = (180, 140);
        let mut dusty = film(w, h, 41, |x, _| -0.9 + 0.2 * x / 180.0);
        dust(&mut dusty, 70.0, 60.0, 4.0);
        let mut same = dusty.clone();
        assert_eq!(heal_plane(&mut same, &[], 1), Spotted::default());
        assert_eq!(same, dusty);

        let mut healed = dusty.clone();
        heal_plane(&mut healed, &[brush(w, h, 12.0, &[(70.0, 60.0)])], 1);
        // The hole's radius is 6 and the ring is as wide.
        for i in 0..w * h {
            let d = (((i % w) as f64 - 70.0).powi(2) + ((i / w) as f64 - 60.0).powi(2)).sqrt();
            let changed = healed.data[i] != dusty.data[i];
            assert!(!changed || d <= 12.0, "pixel {},{} at {d} changed", i % w, i / w);
            assert!(changed || d > 5.5, "pixel {},{} at {d} was painted and stayed", i % w, i / w);
        }
    }

    /// A spot is told on the upright negative. Whatever way the sensor
    /// was held, it is taken off the place it was painted on.
    #[test]
    fn a_spot_is_told_on_the_upright_negative() {
        let (w, h) = (120, 80);
        let stored = film(w, h, 51, |_, _| -0.8);
        for orientation in 1..=8u16 {
            let (uw, uh) = if orientation >= 5 { (h, w) } else { (w, h) };
            // Painted on the upright picture, off its centre both ways.
            let (ux, uy) = (0.7 * uw as f64, 0.3 * uh as f64);
            let spot = brush(uw, uh, 10.0, &[(ux - 0.5, uy - 0.5)]);
            let mut healed = stored.clone();
            let did = heal_plane(&mut healed, &[spot], orientation);
            assert_eq!(did.moved, 1, "orientation {orientation}");
            let changed = Plane::from_vec(
                w,
                h,
                healed.data.iter().zip(&stored.data).map(|(a, b)| f64::from(a != b)).collect(),
            );
            let up = crate::print::orient(&changed, orientation);
            assert_eq!((up.width, up.height), (uw, uh));
            for (i, &v) in up.data.iter().enumerate() {
                let d = (((i % uw) as f64 + 0.5 - ux).powi(2) + ((i / uw) as f64 + 0.5 - uy).powi(2)).sqrt();
                let changed = v != 0.0;
                assert!(!changed || d <= 10.0, "orientation {orientation}: changed at {d}");
                assert!(changed || d > 4.5, "orientation {orientation}: painted at {d} and stayed");
            }
        }
    }

    /// Dust lies beside dust. The speck of a spot still to come is in the
    /// ring of the one before it; it is not read as film there, and both
    /// become film again, in either order.
    #[test]
    fn dust_beside_dust_is_not_film() {
        let (w, h) = (200, 150);
        let clean = film(w, h, 83, |x, y| -1.0 + 0.3 * x / 200.0 - 0.2 * y / 150.0);
        let mut dusty = clean.clone();
        let specks = [(90.0, 70.0), (101.0, 72.0), (96.0, 82.0)];
        for (x, y) in specks {
            dust(&mut dusty, x, y, 3.0);
        }
        let spots: Vec<Spot> = specks.iter().map(|&c| brush(w, h, 11.0, &[c])).collect();
        let backwards: Vec<Spot> = spots.iter().rev().cloned().collect();
        for order in [&spots, &backwards] {
            let mut healed = dusty.clone();
            let did = heal_plane(&mut healed, order, 1);
            assert_eq!((did.moved, did.closed), (3, 0));
            // Each as other grain would differ, and the three together closer to it.
            let each = specks.map(|(x, y)| error(&healed, &clean, &within(w, h, x, y, 5.5)));
            assert!(each.iter().all(|&e| e < 1.6), "{each:?}");
            assert!(each.iter().sum::<f64>() / 3.0 < 1.2, "{each:?}");
        }
    }

    /// No film is taken from a place that was painted, by the spot
    /// itself, by one before it or by one still to come, and none from
    /// beyond the frame.
    #[test]
    fn no_film_is_taken_from_what_was_painted() {
        let (w, h) = (220, 170);
        let mut dusty = film(w, h, 61, |x, y| -1.0 + 0.1 * (x / 25.0).sin() + 0.1 * (y / 20.0).cos());
        let clicks = [(60.0, 50.0), (78.0, 56.0), (70.0, 70.0), (95.0, 48.0), (5.0, 5.0), (214.0, 165.0)];
        for (x, y) in clicks {
            dust(&mut dusty, x, y, 4.0);
        }
        let mut spots: Vec<Spot> = clicks.iter().map(|&c| brush(w, h, 13.0, &[c])).collect();
        let drag = [(40.0, 100.0), (90.0, 120.0), (150.0, 95.0), (200.0, 110.0)];
        spots.push(brush(w, h, 9.0, &drag));
        spots.push(brush(w, h, 30.0, &[(120.0, 60.0)]));
        let (did, took) = spotted(&mut dusty.clone(), &spots, 1);
        assert_eq!(did.closed, 0, "{did:?}");
        assert!(took.len() > spots.len(), "{}", took.len());
        // Which spots painted a pixel, by their own geometry.
        let painted_by = |x: usize, y: usize, spot: &Spot| {
            let unit = crate::burn::unit(w, h);
            let pts: Vec<(f64, f64)> = spot
                .points
                .iter()
                .map(|p| (p[0] * unit + w as f64 / 2.0, p[1] * unit + h as f64 / 2.0))
                .collect();
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let near = |a: (f64, f64), b: (f64, f64)| {
                let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                let len2 = vx * vx + vy * vy;
                let t = if len2 > 0.0 {
                    (((px - a.0) * vx + (py - a.1) * vy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ((px - a.0 - t * vx).powi(2) + (py - a.1 - t * vy).powi(2)).sqrt()
            };
            let d = match pts.as_slice() {
                [one] => near(*one, *one),
                _ => pts.windows(2).map(|s| near(s[0], s[1])).fold(f64::MAX, f64::min),
            };
            d <= 0.5 * spot.d * unit
        };
        for (near, (ox, oy)) in took {
            let (x0, y0) = (near.x0 as i64 + i64::from(ox), near.y0 as i64 + i64::from(oy));
            let (x1, y1) = (near.x1 as i64 + i64::from(ox), near.y1 as i64 + i64::from(oy));
            assert!(x0 >= 0 && y0 >= 0 && x1 <= w as i64 && y1 <= h as i64, "{near:?} took from beyond");
            for y in y0..y1 {
                for x in x0..x1 {
                    for s in &spots {
                        assert!(!painted_by(x as usize, y as usize, s), "{near:?} took painted film");
                    }
                }
            }
        }
    }

    /// Where no film is within reach, the hole is closed from its rim:
    /// every sample lies between the rim's lowest and highest. A frame
    /// painted all over has no rim and stays. A spot off the frame
    /// touches nothing.
    #[test]
    fn a_hole_without_film_within_reach_is_closed_from_its_rim() {
        // The window around the narrowest brush is eleven pixels wide; a
        // frame of fourteen has no second place for it.
        let (w, h) = (14, 12);
        let film = film(w, h, 71, |x, _| -0.5 - 0.02 * x);
        let mut dusty = film.clone();
        dusty.set(7, 6, DUST * film.at(7, 6));
        let mut healed = dusty.clone();
        let did = heal_plane(&mut healed, &[brush(w, h, NARROWEST, &[(7.0, 6.0)])], 1);
        assert_eq!(did, Spotted { moved: 0, closed: 1, pixels: 1 });
        let rim = [film.at(6, 6), film.at(8, 6), film.at(7, 5), film.at(7, 7)];
        let (lo, hi) = rim.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(healed.at(7, 6) >= lo && healed.at(7, 6) <= hi, "{} not within {lo}..{hi}", healed.at(7, 6));
        for i in (0..w * h).filter(|&i| i != 6 * w + 7) {
            assert_eq!(healed.data[i], dusty.data[i]);
        }

        // Painted all over: nothing to close it from, and nothing done.
        let kept = Plane::from_vec(4, 3, (0..12).map(|i| 0.1 + 0.05 * f64::from(i)).collect());
        let mut all = kept.clone();
        let rows = [[-0.6, -0.25], [0.6, -0.25], [0.6, 0.0], [-0.6, 0.0], [-0.6, 0.25], [0.6, 0.25]];
        let over = Spot { adaptive: false, ordered: false, d: DIAMETER_LIMIT, points: rows.to_vec() };
        over.validate().unwrap();
        assert_eq!(heal_plane(&mut all, &[over], 1).pixels, 0);
        assert_eq!(all, kept);

        // Off the frame.
        let mut off = film.clone();
        let far = Spot { adaptive: false, ordered: false, d: 0.01, points: vec![[1.5, 1.5]] };
        far.validate().unwrap();
        assert_eq!(heal_plane(&mut off, &[far], 1), Spotted::default());
        assert_eq!(off, film);
        // No frame at all.
        let mut none = Plane::zeros(0, 0);
        let spot = Spot { adaptive: false, ordered: false, d: DIAMETER_LIMIT, points: vec![[0.0, 0.0]] };
        assert_eq!(heal_plane(&mut none, &[spot], 1), Spotted::default());
    }

    /// Samples that are no number, or below nothing, do not stop a
    /// spotting and are not spread by it.
    #[test]
    fn odd_samples_do_not_spread() {
        let (w, h) = (160, 120);
        let mut p = film(w, h, 81, |_, _| -1.0);
        dust(&mut p, 80.0, 60.0, 4.0);
        p.data[10 * w + 10] = f64::NAN;
        p.data[100 * w + 140] = f64::INFINITY;
        p.data[30 * w + 120] = -0.5;
        let did = heal_plane(&mut p, &[brush(w, h, 14.0, &[(80.0, 60.0)])], 1);
        assert_eq!(did.moved, 1);
        let odd = p.data.iter().filter(|v| !v.is_finite()).count();
        assert_eq!(odd, 2);
        for i in within(w, h, 80.0, 60.0, 7.0) {
            assert!(p.data[i].is_finite() && p.data[i] > 0.1, "{}", p.data[i]);
        }
    }

    /// A spot more, or one less, and only what it touches is done again.
    /// What is on the planes afterwards is the negative spotted so from
    /// the start, sample for sample; with every spot gone it is the film
    /// that was photographed.
    #[test]
    fn a_spot_more_or_less_is_the_negative_spotted_so_from_the_start() {
        let mut rng = Rng::new(5);
        let mut stayed = 0;
        for trial in 0..3u16 {
            let (w, h) = (330 + 40 * usize::from(trial), 250 + 30 * usize::from(trial));
            let lum = film(w, h, 500 + u64::from(trial), |x, y| -1.1 + 0.4 * (x / 23.0).sin() + 0.003 * y);
            let pristine = Separation {
                c1: film(w, h, 600 + u64::from(trial), |x, _| -2.0 + 0.004 * x),
                c2: film(w, h, 700 + u64::from(trial), |_, y| -2.0 + 0.004 * y),
                lum,
                mask_max: Plane::zeros(1, 1),
                rounds: 0,
                phase: crate::cfa::BayerPhase::RGGB,
            };
            let orientation = 1 + (3 * trial) % 8;
            let (uw, uh) = if orientation >= 5 { (h, w) } else { (w, h) };
            let mut spotted = pristine.clone();
            let mut on: Vec<Patch> = Vec::new();
            let mut list: Vec<Spot> = Vec::new();
            for step in 0..24 {
                if list.is_empty() || !rng.next_u64().is_multiple_of(3) {
                    // Specks and hairs, near enough to touch now and then,
                    // and some wide enough for the reduced search.
                    let mut at = (uw as f64 * rng.uniform(), uh as f64 * rng.uniform());
                    let path: Vec<(f64, f64)> = (0..1 + rng.next_u64() % 4)
                        .map(|_| {
                            at = (at.0 + 14.0 * rng.gaussian(), at.1 + 14.0 * rng.gaussian());
                            at
                        })
                        .collect();
                    let d = if rng.next_u64().is_multiple_of(6) { 36.0 } else { 4.0 + 12.0 * rng.uniform() };
                    list.push(brush(uw, uh, d, &path));
                } else {
                    list.remove((rng.next_u64() % list.len() as u64) as usize);
                }
                let before = on.len();
                let change = change(&Film::of_separation(&spotted), &on, &list, orientation);
                stayed += before - change.off.len();
                lay(&mut FilmMut::of_separation(&mut spotted), &mut on, change);

                let mut scratch = pristine.clone();
                let did = heal_separation(&mut scratch, &list, orientation);
                assert_eq!(done(&on), did, "trial {trial}, step {step}");
                assert!(spotted.lum == scratch.lum, "trial {trial}, step {step}: luminance");
                assert!(spotted.c1 == scratch.c1 && spotted.c2 == scratch.c2, "trial {trial}, step {step}");
                // Asked again, there is nothing to do.
                assert!(super::change(&Film::of_separation(&spotted), &on, &list, orientation).is_empty());
            }
            let change = change(&Film::of_separation(&spotted), &on, &[], orientation);
            lay(&mut FilmMut::of_separation(&mut spotted), &mut on, change);
            assert!(on.is_empty());
            assert!(spotted.lum == pristine.lum && spotted.c1 == pristine.c1 && spotted.c2 == pristine.c2);
        }
        assert!(stayed > 30, "only {stayed} patches ever stayed");
    }

    /// What is done again and what stays. A spot far off leaves a patch
    /// alone. One whose window touches it makes one group of the two.
    /// One painted where the patch took its film makes it look again,
    /// and one painted elsewhere within its reach does not.
    #[test]
    fn only_what_a_spot_touches_is_done_again() {
        let (w, h) = (400, 300);
        let mut plane = film(w, h, 77, |x, y| -1.0 + 0.3 * (x / 31.0).sin() + 0.2 * (y / 27.0).cos());
        let pristine = plane.clone();
        let first = brush(w, h, 12.0, &[(100.0, 100.0)]);
        let mut on: Vec<Patch> = Vec::new();
        let set = |plane: &mut Plane, on: &mut Vec<Patch>, spots: &[Spot]| {
            let change = change(&Film::of_plane(plane), on, spots, 1);
            let (off, new) = (change.off.len(), change.on.len());
            lay(&mut FilmMut::of_plane(plane), on, change);
            let mut scratch = pristine.clone();
            heal_plane(&mut scratch, spots, 1);
            assert!(*plane == scratch);
            (off, new)
        };
        assert_eq!(set(&mut plane, &mut on, std::slice::from_ref(&first)), (0, 1));
        let took = on[0].looked.iter().find(|l| l.slack == 0).expect("film was moved in").offset;
        let from = (100.0 + f64::from(took.0), 100.0 + f64::from(took.1));

        // Far off: one patch more.
        let far = brush(w, h, 12.0, &[(320.0, 230.0)]);
        assert_eq!(set(&mut plane, &mut on, &[first.clone(), far.clone()]), (0, 1));
        // Taken away again: one patch less.
        assert_eq!(set(&mut plane, &mut on, std::slice::from_ref(&first)), (1, 0));
        // Within reach, but not where the film was taken.
        let beside = brush(w, h, 6.0, &[(100.0 - f64::from(took.0), 100.0 - f64::from(took.1))]);
        assert_eq!(set(&mut plane, &mut on, &[first.clone(), beside.clone()]), (0, 1));
        // And gone again: the first never looked there.
        assert_eq!(set(&mut plane, &mut on, std::slice::from_ref(&first)), (1, 0));
        // Painted where the film was taken: the first looks again.
        let on_it = brush(w, h, 6.0, &[from]);
        assert_eq!(set(&mut plane, &mut on, &[first.clone(), on_it.clone()]), (1, 2));
        let again = on.iter().find(|p| p.spots == [first.clone()]).unwrap();
        assert_ne!(again.looked.iter().find(|l| l.slack == 0).unwrap().offset, took);
        // That one gone, the first is done as it was at the start.
        assert_eq!(set(&mut plane, &mut on, std::slice::from_ref(&first)), (2, 1));
        assert_eq!(on[0].looked.iter().find(|l| l.slack == 0).unwrap().offset, took);
        // A spot whose window touches: the two are one group.
        let touching = brush(w, h, 12.0, &[(112.0, 104.0)]);
        assert_eq!(set(&mut plane, &mut on, &[first.clone(), touching]), (1, 1));
        assert_eq!(on[0].spots.len(), 2);
        // Spots that lie apart do not wait for each other: in any order
        // of the list the negative is the same.
        let mut forward = pristine.clone();
        let mut backward = pristine.clone();
        heal_plane(&mut forward, &[first.clone(), far.clone(), beside.clone()], 1);
        heal_plane(&mut backward, &[beside, far, first], 1);
        assert!(forward == backward);
    }

    /// The windows of a group, each pixel once.
    #[test]
    fn a_region_holds_each_pixel_of_its_windows_once() {
        let boxes = [
            Rect { x0: 2, y0: 1, x1: 6, y1: 4 },
            Rect { x0: 4, y0: 3, x1: 9, y1: 7 },
            Rect { x0: 12, y0: 3, x1: 14, y1: 5 },
            Rect { x0: 9, y0: 6, x1: 12, y1: 8 },
        ];
        let region = Region::of(&boxes).unwrap();
        assert_eq!(region.bound, Rect { x0: 2, y0: 1, x1: 14, y1: 8 });
        let inside =
            |x: usize, y: usize| boxes.iter().any(|b| x >= b.x0 && x < b.x1 && y >= b.y0 && y < b.y1);
        let mut seen = vec![false; region.len];
        for y in 0..10 {
            for x in 0..16 {
                match region.index(x, y) {
                    Some(i) => {
                        assert!(inside(x, y), "{x},{y} is in no window");
                        assert!(!std::mem::replace(&mut seen[i], true), "sample {i} twice");
                    }
                    None => assert!(!inside(x, y), "{x},{y} is missing"),
                }
            }
        }
        assert!(seen.iter().all(|&s| s));
        // Read through a window, the runs are the same samples.
        let window = Rect { x0: 5, y0: 2, x1: 13, y1: 7 };
        let mut count = 0;
        region.each(&window, |y, x0, x1, at| {
            for x in x0..x1 {
                assert_eq!(region.index(x, y), Some(at + x - x0));
                assert!(x >= window.x0 && x < window.x1 && y >= window.y0 && y < window.y1);
                count += 1;
            }
        });
        let want = (window.y0..window.y1)
            .flat_map(|y| (window.x0..window.x1).map(move |x| (x, y)))
            .filter(|&(x, y)| inside(x, y))
            .count();
        assert_eq!(count, want);
        assert!(Region::of(&[]).is_none());
    }

    #[test]
    fn spots_within_their_limits() {
        let ok = Spot { adaptive: false, ordered: false, d: 0.004, points: vec![[0.1, -0.2]] };
        ok.validate().unwrap();
        // It reads from the file as it was written, and a key the reader
        // does not know is refused.
        let json = serde_json::to_string(&ok).unwrap();
        assert_eq!(json, r#"{"d":0.004,"points":[[0.1,-0.2]]}"#);
        assert_eq!(serde_json::from_str::<Spot>(&json).unwrap(), ok);
        assert!(serde_json::from_str::<Spot>(r#"{"d":0.004,"points":[[0,0]],"source":[1,2]}"#).is_err());
        assert!(serde_json::from_str::<Spot>(r#"{"d":0.004}"#).is_err());
        for d in [0.0, -0.01, DIAMETER_LIMIT * 1.01, f64::NAN, f64::INFINITY] {
            assert!(Spot { ordered: false, d, ..ok.clone() }.validate().is_err(), "diameter {d}");
        }
        Spot { ordered: false, d: DIAMETER_LIMIT, ..ok.clone() }.validate().unwrap();
        assert!(Spot { points: Vec::new(), ..ok.clone() }.validate().is_err());
        assert!(Spot { points: vec![[0.0, 0.0]; MAX_POINTS + 1], ..ok.clone() }.validate().is_err());
        Spot { points: vec![[0.0, 0.0]; MAX_POINTS], ..ok.clone() }.validate().unwrap();
        for bad in [[f64::NAN, 0.0], [0.0, 2.5], [-3.0, 0.0]] {
            assert!(Spot { points: vec![bad], ..ok.clone() }.validate().is_err(), "{bad:?}");
        }
        validate(&vec![ok.clone(); MAX_SPOTS]).unwrap();
        assert!(validate(&vec![ok.clone(); MAX_SPOTS + 1]).is_err());
        assert!(validate(&[ok.clone(), Spot { ordered: false, d: 1.0, ..ok }]).is_err());
    }

    /// The brush is set down at the start of a path, every step along
    /// it, and at its end.
    #[test]
    fn the_brush_is_set_down_along_the_path() {
        assert_eq!(stops(&[(3.0, 4.0)], 2.0), [(3.0, 4.0)]);
        let line = stops(&[(0.0, 0.0), (10.0, 0.0)], 4.0);
        assert_eq!(line, [(0.0, 0.0), (4.0, 0.0), (8.0, 0.0), (10.0, 0.0)]);
        // Round a corner the steps go on at the same pace.
        let corner = stops(&[(0.0, 0.0), (3.0, 0.0), (3.0, 6.0)], 2.0);
        assert_eq!(corner, [(0.0, 0.0), (2.0, 0.0), (3.0, 1.0), (3.0, 3.0), (3.0, 5.0), (3.0, 6.0)]);
        // An end that is nearly a step is not set down twice.
        assert_eq!(stops(&[(0.0, 0.0), (4.2, 0.0)], 4.0), [(0.0, 0.0), (4.0, 0.0)]);
        // The same point twice is one place.
        assert_eq!(stops(&[(1.0, 1.0), (1.0, 1.0)], 4.0), [(1.0, 1.0)]);
        // No pixel of a stroke lies further from a step than a step's reach.
        let path = [(5.0, 5.0), (40.0, 12.0), (44.0, 40.0)];
        let r = 3.0;
        let painted = Painted::of(&path, r, 60, 60).unwrap();
        let set_down = stops(&path, r);
        for y in 0..60 {
            for x in 0..60 {
                if painted.at(x, y) == PENDING {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let nearest = set_down
                        .iter()
                        .map(|c| ((px - c.0).powi(2) + (py - c.1).powi(2)).sqrt())
                        .fold(f64::MAX, f64::min);
                    assert!(nearest <= r * STEP_REACH, "{x},{y} is {nearest} from a step");
                }
            }
        }
    }
}
