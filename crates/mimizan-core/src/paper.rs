//! The paper: a variable-contrast printing paper exposed in two passes, the
//! split-grade print.
//!
//! There is no curve to draw. The print tone of a scene value is what a
//! sheet of multigrade paper gives after a *soft* exposure (filter 00) and
//! a *hard* exposure (filter 5) through a negative of that scene, and the
//! only two numbers a print has are those two exposures, in stops of time
//! (f-stop timing). Everything the darkroom can do to a tone scale — place
//! it, stretch it, compress it, give it a toe and a shoulder — falls out of
//! that; everything it cannot do (a kink, a local steepening, a zone
//! squeezed to nothing) is not expressible here either.
//!
//! The model, in the paper's own units (log₁₀ exposure on the paper):
//!
//! * The negative is a straight line of gamma [`NEGATIVE_GAMMA`] (normal
//!   development, N). A scene value `L` (grey card 0.18, clip 1) gives the
//!   paper the exposure `log₁₀ E = log₁₀2 · (t − γ_n · log₂ L)`, `t` the
//!   exposure time in stops. A stop of time is therefore worth `1/γ_n` scene
//!   stops: the negative has compressed the scene. The line does not end
//!   at the clip: a value above 1, which a balanced channel reaches before
//!   its photosite is full and a burnt-out one reads, is a denser negative
//!   and prints lighter than the clip, towards the paper's white. More
//!   time brings it back, as a sky is burnt in.
//! * Each pass exposes one emulsion component, and each component is a curve
//!   of the data sheet of Ilford Multigrade RC Deluxe: the soft pass (filter
//!   00) is the chart's grade 00, the hard pass (filter 5) its grade 5
//!   ([`multigrade`]). A curve is the silver fraction against log exposure:
//!   the chart's density, from its base to its plateau. Below the first
//!   tone the chart shows clear of its base line the foot goes on as a
//!   straight line in the logit. Each curve lies on the exposure axis so
//!   that its ISO range is the paper's, [`ISO_R_SOFT`] and [`ISO_R_HARD`]
//!   (0.04 above base to 90 % of Dmax); the charts' own ranges are within
//!   2 % of those. Both are speed-matched: each pass alone at `t = 0` puts
//!   the grey card at the ISO speed point, [`SPEED_DENSITY`] above base.
//! * The two passes share the silver: `D/Dmax = 1 − (1 − a)(1 − b)`. The
//!   soft pass, with its long toe, is what the highlights see first; the
//!   hard pass, steep, is what fills the shadows. That is the darkroom's
//!   rule of thumb, and here it is the arithmetic.
//! * Reflectance `10^−D` relative to the paper base, with the paper's Dmax
//!   taken to the output's black (black point compensation), encoded with
//!   the 1/2.2 of the rest of the pipeline. Unexposed paper is 1.
//!
//! `t = 0` for both passes is the paper's *base exposure*: the pair that
//! puts the grey card at [`GREY_DENSITY`] and the clip at [`CLIP_DENSITY`]
//! (a textured white, Zone VIII), solved once from the constants. The user
//! only ever moves the two times from there.
//!
//! A file may be the negative itself: a film negative photographed on a
//! light table ([`SplitGrade::film`]). Then there is no negative to think
//! up. The file's value `n` is the light the film lets through, 1 for
//! the clear film and 0 for none, and the paper gets
//! `log₁₀ E = log₁₀2 · (t + log₂ n) + c`. The paper, its two passes and
//! their times are the same. The constant `c` lays the film where a
//! negative of the model would lie: the film's speed point, a density of
//! [`FILM_SPEED_DENSITY`] above the clear film, passes the light the
//! model's negative passes for Zone I ([`film_scene`]). A film exposed
//! at its speed and developed to the model's gamma then prints at the
//! base exposure as the scene itself would.

mod multigrade;

use multigrade::Chart;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// Maximum reflection density of the paper above its base (glossy RC).
pub const DMAX: f64 = 2.0;
/// ISO range of the soft component (grade 00 of Ilford Multigrade RC Deluxe)
/// and of the hard one (grade 5), as `100 · Δlog₁₀E`: the ranges the data
/// sheet gives, to the ten it gives them in.
pub const ISO_R_SOFT: f64 = 160.0;
pub const ISO_R_HARD: f64 = 50.0;
/// Straight-line gamma of the negative at normal development.
pub const NEGATIVE_GAMMA: f64 = 0.6;
/// ISO speed point of the paper, density above base: the grey card lands
/// here when one pass alone is exposed for its matched time.
pub const SPEED_DENSITY: f64 = 0.6;
/// Density above base at which the 18 % grey card of the scene prints at
/// the base exposure. On the paper that is a reflectance of 21 % of the
/// base (`10^−0.67`); 18 % would be a density of 0.745.
pub const GREY_DENSITY: f64 = 0.67;
/// Density of the clip (linear 1) at the base exposure: Zone VIII, the
/// lightest textured white.
pub const CLIP_DENSITY: f64 = 0.10;
/// The ISO range is measured between these fractions of Dmax.
const R_LOW: f64 = 0.04 / DMAX;
const R_HIGH: f64 = 0.9;
/// The exposure stays within this many stops of the speed-matched time of
/// its grade. One filter's time may stand further out: the grade still
/// runs from 00 to 5, and the clock still has these stops either way, as
/// under the enlarger.
pub const STOP_LIMIT: f64 = 3.0;
/// Name of the one paper this version knows.
pub const PAPER_NAME: &str = "multigrade";
/// Density of a film negative above its clear film (base and fog) at its
/// speed point, where the scene's Zone I stands (ISO 6).
pub const FILM_SPEED_DENSITY: f64 = 0.10;

const LOG10_2: f64 = std::f64::consts::LOG10_2;
const GREY: f64 = crate::zone::GRAY_CARD;

/// One emulsion component: the silver fraction against log₁₀ exposure, a
/// curve of the data sheet ([`multigrade`]) laid on the paper's exposure
/// axis.
#[derive(Debug)]
struct Emulsion {
    /// log₁₀ exposure of the first entry.
    start: f64,
    /// log₁₀ exposure from one entry to the next.
    step: f64,
    /// The fraction at each entry: 1 at the last, the plateau.
    fraction: Vec<f64>,
    /// The slope of the fraction at each entry, per step.
    slope: Vec<f64>,
    /// The logit of the fraction at the first entry.
    foot_logit: f64,
    /// The slope of that logit below the first entry, per unit of log₁₀
    /// exposure.
    foot_slope: f64,
}

impl Emulsion {
    /// The curve on the chart's own axis. The fraction is the density
    /// between the base and the plateau. Between the entries it is a cubic
    /// that rises wherever they do (Fritsch and Carlson) and arrives level
    /// at the plateau. Below the first entry the chart has less than a
    /// stroke's width between the curve and its base line, and the logit
    /// goes on in a straight line with the slope it has at that entry.
    fn on_chart(chart: &Chart) -> Self {
        let density = chart.density;
        let top = density[density.len() - 1];
        let fraction: Vec<f64> = density.iter().map(|&d| (d - chart.base) / (top - chart.base)).collect();
        let rise = |i: usize| fraction[i + 1] - fraction[i];
        let mut slope = vec![0.0; fraction.len()];
        for (at, around) in slope[1..].iter_mut().zip(fraction.windows(3)) {
            let (a, b) = (around[1] - around[0], around[2] - around[1]);
            if a > 0.0 && b > 0.0 {
                *at = 2.0 * a * b / (a + b);
            }
        }
        let logit = |f: f64| (f / (1.0 - f)).ln();
        let z = [logit(fraction[0]), logit(fraction[1]), logit(fraction[2])];
        // The slope of the logit at the first entry, from the first three.
        let per_step = 0.5 * (4.0 * z[1] - 3.0 * z[0] - z[2]);
        // The cubic leaves the entry with the slope the foot arrives with.
        slope[0] = (per_step * fraction[0] * (1.0 - fraction[0])).min(3.0 * rise(0));
        Self {
            start: chart.start,
            step: chart.step,
            fraction,
            slope,
            foot_logit: z[0],
            foot_slope: per_step / chart.step,
        }
    }

    /// The chart's curve with its speed point, the fraction
    /// [`SPEED_DENSITY`]/[`DMAX`], at the log₁₀ exposure `speed`, and the
    /// exposure axis stretched about that point until the log exposure from
    /// fraction [`R_LOW`] to [`R_HIGH`] is `iso_r`/100.
    fn placed(chart: &Chart, speed: f64, iso_r: f64) -> Self {
        let mut curve = Self::on_chart(chart);
        let at_speed = curve.exposure_at(SPEED_DENSITY / DMAX);
        let stretch = iso_r / 100.0 / (curve.exposure_at(R_HIGH) - curve.exposure_at(R_LOW));
        curve.start = speed + (curve.start - at_speed) * stretch;
        curve.step *= stretch;
        curve.foot_slope /= stretch;
        curve
    }

    /// The log₁₀ exposure that gives the fraction `f`, by bisection (only
    /// used for the constants).
    fn exposure_at(&self, f: f64) -> f64 {
        let (mut lo, mut hi) = (self.start - 8.0, self.start + self.step * (self.fraction.len() - 1) as f64);
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            if self.fraction(mid) < f {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    }

    #[inline]
    fn fraction(&self, log_e: f64) -> f64 {
        let t = (log_e - self.start) / self.step;
        if t <= 0.0 {
            let z = self.foot_logit + self.foot_slope * (log_e - self.start);
            return 1.0 / (1.0 + (-z).exp());
        }
        let last = self.fraction.len() - 1;
        if t >= last as f64 {
            return 1.0;
        }
        let i = t as usize;
        let t = t - i as f64;
        let u = 1.0 - t;
        // From the entry up, so that a level stretch is level to the bit.
        self.fraction[i]
            + (self.fraction[i + 1] - self.fraction[i]) * t * t * (3.0 - 2.0 * t)
            + self.slope[i] * t * u * u
            - self.slope[i + 1] * t * t * u
    }
}

/// The soft component, grade 00 of the chart, and the hard one, grade 5.
/// Speed matching: at `t = 0` the grey card alone reaches the speed point.
static SOFT: LazyLock<Emulsion> =
    LazyLock::new(|| Emulsion::placed(&multigrade::GRADE_00, log_exposure(GREY, 0.0), ISO_R_SOFT));
static HARD: LazyLock<Emulsion> =
    LazyLock::new(|| Emulsion::placed(&multigrade::GRADE_5, log_exposure(GREY, 0.0), ISO_R_HARD));

/// The paper's constants, solved once.
#[derive(Clone, Copy, Debug)]
pub struct Paper {
    soft: &'static Emulsion,
    hard: &'static Emulsion,
    /// Base exposure of each pass, in stops, on top of the speed-matched
    /// time: `t = 0` in a [`SplitGrade`] means this.
    base_soft: f64,
    base_hard: f64,
    /// `10^−Dmax`, the reflectance of the paper's black.
    black: f64,
    /// Stops of light the clear film of a photographed negative gives the
    /// paper over what a scene value of 1 gives it ([`film_stops`]).
    film: f64,
}

/// log₁₀ paper exposure of scene value `l` at `t` stops of time.
#[inline]
fn log_exposure(l: f64, t: f64) -> f64 {
    LOG10_2 * (t - NEGATIVE_GAMMA * l.log2())
}

/// Stops of light the clear film of a photographed negative gives the
/// paper over what the model's negative gives it for a scene value of 1.
/// The film's speed point, [`FILM_SPEED_DENSITY`] above the clear film,
/// passes what the model's negative passes for Zone I.
fn film_stops() -> f64 {
    FILM_SPEED_DENSITY / LOG10_2 - NEGATIVE_GAMMA * crate::zone::linear(1).log2()
}

/// The scene value the model's negative would need to pass the light a
/// film negative passes where its value is `n` (1 the clear film, 0 no
/// light): `n` to the power `−1/γₙ`, the speed point at Zone I. The
/// clear film is 0.0077, two and a half stops under Zone III. A place
/// with no light has no scene value and gives infinity.
pub fn film_scene(n: f64) -> f64 {
    if n > 0.0 {
        (-(n.log2() + film_stops()) / NEGATIVE_GAMMA).exp2()
    } else {
        f64::INFINITY
    }
}

impl Paper {
    fn solve() -> Self {
        let mut p = Self {
            soft: &SOFT,
            hard: &HARD,
            base_soft: 0.0,
            base_hard: 0.0,
            black: 10f64.powf(-DMAX),
            film: film_stops(),
        };
        // Base exposure: the hard time that puts the grey card at its density
        // for a given soft time, and the soft time that then puts the clip at
        // its density. Both are monotone in the time, so two nested bisections.
        let hard_for = |p: &Self, soft: f64| -> f64 {
            let (mut lo, mut hi) = (-20.0, 20.0);
            for _ in 0..200 {
                let mid = 0.5 * (lo + hi);
                if p.fraction_at(GREY, soft, mid) < GREY_DENSITY / DMAX {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            0.5 * (lo + hi)
        };
        let (mut lo, mut hi) = (-20.0, 20.0);
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            let h = hard_for(&p, mid);
            if p.fraction_at(1.0, mid, h) < CLIP_DENSITY / DMAX {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        p.base_soft = 0.5 * (lo + hi);
        p.base_hard = hard_for(&p, p.base_soft);
        p
    }

    /// `D/Dmax` for scene value `l` under absolute times (stops over the
    /// speed-matched time). `l ≤ 0` is a clear negative: all the light the
    /// lamp has, the paper's black. A value above the clip is the denser
    /// negative it is. A value that is no number prints as the clip.
    #[inline]
    fn fraction_at(&self, l: f64, soft: f64, hard: f64) -> f64 {
        if l <= 0.0 {
            return 1.0;
        }
        let l = if l.is_nan() { 1.0 } else { l };
        let a = self.soft.fraction(log_exposure(l, soft));
        let b = self.hard.fraction(log_exposure(l, hard));
        1.0 - (1.0 - a) * (1.0 - b)
    }

    /// [`Self::fraction_at`] with each pass's time multiplied by a factor:
    /// the dodge or burn at this point. A factor of 1 is `fraction_at` to
    /// the bit. A factor of 0 is a pass that never happened: no silver from
    /// it, even under a clear negative.
    #[inline]
    fn fraction_timed(&self, l: f64, soft: f64, hard: f64, soft_time: f64, hard_time: f64) -> f64 {
        if soft_time == 1.0 && hard_time == 1.0 {
            return self.fraction_at(l, soft, hard);
        }
        let pass = |c: &Emulsion, t: f64, time: f64| -> f64 {
            if time <= 0.0 {
                0.0
            } else if l <= 0.0 {
                1.0
            } else {
                let l = if l.is_nan() { 1.0 } else { l };
                c.fraction(log_exposure(l, t + time.log2()))
            }
        };
        let a = pass(self.soft, soft, soft_time);
        let b = pass(self.hard, hard, hard_time);
        1.0 - (1.0 - a) * (1.0 - b)
    }

    /// `D/Dmax` under a film negative where it lets the part `n` of the
    /// light through, 1 being the clear film. No light is no silver: the
    /// paper's white. More than the clear film passes (the bare light
    /// beside the film) is more light. A value that is no number prints
    /// as the clear film.
    #[inline]
    fn fraction_film(&self, n: f64, soft: f64, hard: f64) -> f64 {
        if n <= 0.0 {
            return 0.0;
        }
        let light = if n.is_nan() { self.film } else { n.log2() + self.film };
        let a = self.soft.fraction(LOG10_2 * (soft + light));
        let b = self.hard.fraction(LOG10_2 * (hard + light));
        1.0 - (1.0 - a) * (1.0 - b)
    }

    /// [`Self::fraction_film`] with each pass's time multiplied by a
    /// factor, as [`Self::fraction_timed`]. A factor of 1 is
    /// `fraction_film` to the bit.
    #[inline]
    fn fraction_film_timed(&self, n: f64, soft: f64, hard: f64, soft_time: f64, hard_time: f64) -> f64 {
        if soft_time == 1.0 && hard_time == 1.0 {
            return self.fraction_film(n, soft, hard);
        }
        if n <= 0.0 {
            return 0.0;
        }
        let light = if n.is_nan() { self.film } else { n.log2() + self.film };
        let pass = |c: &Emulsion, t: f64, time: f64| -> f64 {
            if time <= 0.0 {
                0.0
            } else {
                c.fraction(LOG10_2 * (t + time.log2() + light))
            }
        };
        let a = pass(self.soft, soft, soft_time);
        let b = pass(self.hard, hard, hard_time);
        1.0 - (1.0 - a) * (1.0 - b)
    }

    /// Encoded print value of a density fraction: reflectance relative to the
    /// base, the paper's black taken to 0, gamma 1/2.2.
    #[inline]
    fn encode(&self, fraction: f64) -> f64 {
        let r = 10f64.powf(-DMAX * fraction);
        ((r - self.black) / (1.0 - self.black)).clamp(0.0, 1.0).powf(1.0 / crate::zone::GAMMA)
    }
}

/// The one paper.
pub fn paper() -> &'static Paper {
    static PAPER: LazyLock<Paper> = LazyLock::new(Paper::solve);
    &PAPER
}

/// The two exposures of a split-grade print, in stops of time from the
/// paper's base exposure. The recipe's tone when it prints on paper.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitGrade {
    /// Which paper; only [`PAPER_NAME`] exists.
    pub paper: String,
    /// Soft pass (filter 00), stops of time.
    #[serde(default)]
    pub soft: f64,
    /// Hard pass (filter 5), stops of time.
    #[serde(default)]
    pub hard: f64,
    /// The file is a photographed film negative, and the paper is exposed
    /// through it: the file's values are the light the film lets through
    /// and not the scene (the module doc). A fact of the development
    /// (`Develop::film`, and the negative's description), not of the
    /// recipe's paper: it is not written here and not read, and whoever
    /// prints sets it from the negative ([`Self::on_film`]).
    #[serde(skip)]
    pub film: bool,
}

impl Default for SplitGrade {
    fn default() -> Self {
        Self { paper: PAPER_NAME.into(), soft: 0.0, hard: 0.0, film: false }
    }
}

impl SplitGrade {
    pub fn new(soft: f64, hard: f64) -> Self {
        Self { soft, hard, ..Self::default() }
    }

    pub fn validate(&self) -> crate::Result<()> {
        if self.paper != PAPER_NAME {
            return Err(crate::Error::Invalid(format!("paper '{}' unknown (only {PAPER_NAME})", self.paper)));
        }
        let reach = time_reach();
        for (v, what) in [(self.soft, "soft"), (self.hard, "hard")] {
            if !v.is_finite() || v.abs() > reach {
                return Err(crate::Error::Invalid(format!("{what} exposure {v} not within ±{reach} stops")));
            }
        }
        Ok(())
    }

    /// The same pair for a photographed film negative, or for the scene.
    pub fn on_film(self, film: bool) -> Self {
        Self { film, ..self }
    }

    /// The tone function of these two exposures over the scene, through
    /// the model's negative: the paper itself, whatever the file is. The
    /// strip draws this, and the grade is read from it.
    pub fn curve(&self) -> PaperCurve {
        let p = paper();
        PaperCurve { paper: *p, soft: p.base_soft + self.soft, hard: p.base_hard + self.hard, film: false }
    }

    /// The tone function of these two exposures over the file's values:
    /// [`Self::curve`], or the same paper under the film when the file is
    /// a photographed negative. What the print evaluates.
    pub fn print_curve(&self) -> PaperCurve {
        PaperCurve { film: self.film, ..self.curve() }
    }

    /// The pair `notches` twelfths of a stop harder, or softer below zero,
    /// with the print's mid-grey left where it is: a change of grade and
    /// nothing else, as changing one speed-matched filter for another.
    ///
    /// A pair is read as the two things a printer sets. The grade is the
    /// hard exposure over the soft. The exposure is what both have beyond
    /// the pair of that same grade which prints the grey card at
    /// [`GREY_DENSITY`] ([`matched_sum`]). Only the grade changes here,
    /// so the tone that prints as that mid-grey keeps its place; at the
    /// base exposure it is the grey card. Adding the same stops to both
    /// exposures is the other half and changes only the exposure.
    ///
    /// The grade stops at [`grade_ends`]. It does not stop because the
    /// print is light or dark: the exposure is held, and one filter's time
    /// may pass ±[`STOP_LIMIT`] by as much as the grade and the speed match
    /// need. A pair past an end stays there on a step outwards and comes
    /// back on one inwards.
    ///
    /// The grade is on twelfths. The two times are not: the speed match
    /// of a grade falls between them, so each time is written in
    /// [`FINE`] parts of a twelfth. Before, both times were held on
    /// twelfths, and a notch moved one of them alone: the hard one, and
    /// the whole print went darker, or the soft one, and it went lighter.
    /// The grey card ran from density 0.63 to 0.73 on the way from grade
    /// 00 to grade 5, and near grade 5 every fifth notch took the
    /// mid-grey back by 14 of 255. The same steps back give the same
    /// pair again.
    pub fn graded(&self, notches: i32) -> Self {
        let (soft, hard) = (fine(self.soft), fine(self.hard));
        let grade = grade_of(soft, hard);
        let exposure = soft + hard - matched_sum(grade);
        let (soft_end, hard_end) = grade_ends();
        let to = grade.saturating_add(notches).clamp(soft_end.min(grade), hard_end.max(grade));
        // The gap is whole twelfths and the soft time takes what is left
        // of the sum, so the gap is the grade to the last part.
        let gap = to * FINE;
        let soft = (exposure + matched_sum(to) - gap).div_euclid(2);
        Self { soft: stops(soft), hard: stops(soft + gap), paper: self.paper.clone(), film: self.film }
    }

    /// The pair for a film negative an analyser has read
    /// (`film::meter`): `thin` and `dense` are the light its thinnest and
    /// its densest place let through, the clear film being 1. The grade
    /// is the one whose range is the negative's, and the time the one at
    /// which the dense place prints as the paper's first tone and the
    /// thin one as its near-black, the two ends of the ISO range. A
    /// negative flatter than grade 5 or harder than grade 00 gets that
    /// grade and misses both ends by the same exposure. Grade and time
    /// are on twelfths, the time inside ±[`STOP_LIMIT`], as every pair.
    pub fn metered(thin: f64, dense: f64) -> Self {
        let on_film = Self::default().on_film(true);
        if !(thin.is_finite() && dense.is_finite() && thin > 0.0 && dense > 0.0) {
            return on_film;
        }
        let dense = dense.min(thin);
        let p = paper();
        // The time, added to both passes of `pair`, at which the light
        // `n` makes the fraction `f` of the paper's silver.
        let time_for = |pair: &Self, n: f64, f: f64| -> f64 {
            let (mut lo, mut hi) = (-16.0f64, 16.0f64);
            for _ in 0..60 {
                let mid = 0.5 * (lo + hi);
                if p.fraction_film(n, p.base_soft + pair.soft + mid, p.base_hard + pair.hard + mid) < f {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            0.5 * (lo + hi)
        };
        let (soft_end, hard_end) = grade_ends();
        let mut best = (f64::INFINITY, on_film.clone(), 0.0);
        for grade in soft_end..=hard_end {
            let pair = on_film.graded(grade);
            let light = time_for(&pair, dense, R_LOW);
            let dark = time_for(&pair, thin, R_HIGH);
            if (dark - light).abs() < best.0 {
                best = ((dark - light).abs(), pair, 0.5 * (dark + light));
            }
        }
        best.1.shifted(best.2)
    }

    /// `delta` stops more time on both filters, snapped to a twelfth. The
    /// exposure, what both have beyond the speed-matched pair of this
    /// grade, stops at the last twelfth inside ±[`STOP_LIMIT`]. The gap
    /// stays, so at grade 5 the soft time may stand beyond
    /// −[`STOP_LIMIT`]: three stops less light is still there, as the
    /// clock is still there after the filter is in.
    pub fn shifted(&self, delta: f64) -> Self {
        let (soft, hard) = (fine(self.soft), fine(self.hard));
        // The same exposure `graded` holds: the sum of the two times
        // beyond the matched pair's. A twelfth on both filters is two
        // twelfths of it.
        let exposure = soft + hard - matched_sum(grade_of(soft, hard));
        let limit = (STOP_LIMIT * 24.0).round() as i32 * FINE;
        let twelfth = 2 * FINE;
        let requested = if delta.is_finite() { (delta * 12.0).round() as i32 } else { 0 };
        let lo = -(limit + exposure).div_euclid(twelfth);
        let hi = (limit - exposure).div_euclid(twelfth);
        let steps = if lo > hi { 0 } else { requested.clamp(lo, hi) };
        let d = f64::from(steps) / 12.0;
        Self {
            soft: finite_or_zero(self.soft) + d,
            hard: finite_or_zero(self.hard) + d,
            paper: self.paper.clone(),
            film: self.film,
        }
    }
}

/// Parts of a twelfth of a stop one filter's time is written in by
/// [`SplitGrade::graded`]. A part is a 12000th of a stop. At grade 5 the
/// paper gives 1.4 of density to the stop, so the grey card stands
/// within 0.0001 of its density at every grade. Even, so that two
/// times a whole number of twelfths apart have a whole mean.
const FINE: i32 = 1000;

/// A time in [`FINE`] parts of a twelfth of a stop, or zero when `v` is
/// not a number. Far outside any print the value is held, so a broken
/// file cannot overflow the arithmetic.
fn fine(v: f64) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    let reach = 1000.0 * f64::from(FINE);
    (v * 12.0 * f64::from(FINE)).round().clamp(-reach, reach) as i32
}

/// Stops of a time given in [`FINE`] parts of a twelfth.
fn stops(parts: i32) -> f64 {
    f64::from(parts) / (12.0 * f64::from(FINE))
}

/// The grade of a pair given in [`FINE`] parts: hard over soft, to the
/// nearest twelfth of a stop, inside what the two times may be apart.
fn grade_of(soft: i32, hard: i32) -> i32 {
    let span = (2.0 * STOP_LIMIT * 12.0).round() as i32;
    ((f64::from(hard - soft) / f64::from(FINE)).round() as i32).clamp(-span, span)
}

fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// The furthest one filter's time stands from the base exposure, in stops,
/// when the grade runs its whole way and the exposure its whole ±[`STOP_LIMIT`].
pub fn time_reach() -> f64 {
    static REACH: LazyLock<f64> = LazyLock::new(|| {
        let mut worst = STOP_LIMIT;
        for exposure in [-STOP_LIMIT, 0.0, STOP_LIMIT] {
            let start = SplitGrade::new(exposure, exposure);
            for notches in [-100, 100] {
                let g = start.graded(notches);
                worst = worst.max(g.soft.abs()).max(g.hard.abs());
            }
        }
        (worst * 12.0).ceil() / 12.0
    });
    *REACH
}

/// The sum of the two exposures, in [`FINE`] parts of a twelfth of a stop
/// from the base exposure, of the pair with `grade` twelfths of hard over
/// soft that prints the grey card at [`GREY_DENSITY`]: the speed matching
/// of the grades. Zero at the base print. It is twice the mean to the
/// nearest part, so the pair it makes lies on whole parts.
fn matched_sum(grade: i32) -> i32 {
    static SUMS: LazyLock<Vec<i32>> = LazyLock::new(|| {
        let p = paper();
        let reach = (2.0 * STOP_LIMIT * 12.0).round() as i32;
        (-reach..=reach)
            .map(|grade| {
                let half = f64::from(grade) / 24.0;
                // The density of the grey card rises with the time of both.
                let (mut lo, mut hi) = (-16.0f64, 16.0f64);
                for _ in 0..80 {
                    let mid = 0.5 * (lo + hi);
                    if p.fraction_at(GREY, p.base_soft - half + mid, p.base_hard + half + mid)
                        < GREY_DENSITY / DMAX
                    {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let mean = 0.5 * (lo + hi) * 12.0 * f64::from(FINE);
                2 * mean.round() as i32
            })
            .collect()
    });
    let reach = (SUMS.len() / 2) as i32;
    SUMS[(grade.clamp(-reach, reach) + reach) as usize]
}

/// A split-grade print ready to evaluate: both times absolute.
#[derive(Clone, Copy, Debug)]
pub struct PaperCurve {
    paper: Paper,
    soft: f64,
    hard: f64,
    /// The values are those of a photographed film negative, the light it
    /// lets through, and not the scene ([`SplitGrade::film`]).
    film: bool,
}

impl PaperCurve {
    /// The values this curve takes are those of a photographed film
    /// negative.
    pub fn is_film(&self) -> bool {
        self.film
    }

    /// Print value of scene value `l` when both passes see the same `l`.
    /// Under a film negative `l` is the light the film lets through, and
    /// more of it is a darker print.
    #[inline]
    pub fn eval(&self, l: f64) -> f64 {
        if self.film {
            return self.paper.encode(self.paper.fraction_film(l, self.soft, self.hard));
        }
        self.paper.encode(self.paper.fraction_at(l, self.soft, self.hard))
    }

    /// Print value of scene value `l` where the soft pass lasted
    /// `soft_time` times its time and the hard pass `hard_time` times its
    /// own: the dodge or the burn at one point (`burn.rs`). Both 1 is
    /// [`Self::eval`] to the bit. A highlight above the clip burnt in
    /// comes down the scale with its gradation: the factor `l^γₙ` on both
    /// passes prints the scene value `l` where the clip printed.
    #[inline]
    pub fn eval_timed(&self, l: f64, soft_time: f64, hard_time: f64) -> f64 {
        if self.film {
            return self
                .paper
                .encode(self.paper.fraction_film_timed(l, self.soft, self.hard, soft_time, hard_time));
        }
        self.paper.encode(self.paper.fraction_timed(l, self.soft, self.hard, soft_time, hard_time))
    }

    /// Unexposed paper: what the border is made of. (A scene value of 0 is
    /// the other end: a clear negative, the paper's black.)
    pub fn white(&self) -> f64 {
        self.paper.encode(0.0)
    }

    /// The print under clear film: what the black edge is made of. The
    /// model's negative is clear where the scene is 0, and that is the
    /// paper's black. A photographed negative is clear at 1, its base and
    /// fog, and prints as dark as this exposure prints its rebate.
    pub fn clear_film(&self) -> f64 {
        self.eval(if self.film { 1.0 } else { 0.0 })
    }

    /// The factor on the file's values that `stops` of the scene are:
    /// `2^stops`, and under a film negative `2^(−γₙ·stops)`, a lighter
    /// scene being a denser film.
    pub fn gain(&self, stops: f64) -> f64 {
        if self.film {
            2f64.powf(-NEGATIVE_GAMMA * stops)
        } else {
            2f64.powf(stops)
        }
    }

    /// Density above base of scene value `l`; under a film negative, of
    /// the place that lets the part `l` of the light through.
    pub fn density(&self, l: f64) -> f64 {
        if self.film {
            return DMAX * self.paper.fraction_film(l, self.soft, self.hard);
        }
        DMAX * self.paper.fraction_at(l, self.soft, self.hard)
    }

    /// The scene value that prints as `v` (bisection; `v` outside the
    /// reachable range gives the nearer end).
    pub fn linear_for(&self, v: f64) -> f64 {
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..80 {
            let mid = 0.5 * (lo + hi);
            if self.eval(mid) < v {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    }

    /// Stops of time, added to both passes, that bring the scene value `l`
    /// to the print value `v`: the whole bar dragged. Clamped to ±8.
    pub fn shift_for(&self, l: f64, v: f64) -> f64 {
        let (mut lo, mut hi) = (-8.0f64, 8.0f64);
        for _ in 0..80 {
            let mid = 0.5 * (lo + hi);
            let c = Self { soft: self.soft + mid, hard: self.hard + mid, ..*self };
            if c.eval(l) > v {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    }

    /// Log exposure range of the combined curve between the ISO points,
    /// `100 · Δlog₁₀E`, i.e. the ISO R this split equals.
    pub fn iso_range(&self) -> f64 {
        // Both passes move together with the exposure, so the range is a
        // function of the time shift alone: find the shifts that put the
        // grey card at the two ISO fractions.
        let shift_to = |f: f64| -> f64 {
            let (mut lo, mut hi) = (-30.0f64, 30.0f64);
            for _ in 0..100 {
                let mid = 0.5 * (lo + hi);
                if self.paper.fraction_at(GREY, self.soft + mid, self.hard + mid) < f {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            0.5 * (lo + hi)
        };
        (shift_to(R_HIGH) - shift_to(R_LOW)) * LOG10_2 * 100.0
    }

    /// Scene stops between the first tone and the near-black of the paper.
    pub fn scene_range_stops(&self) -> f64 {
        self.iso_range() / 100.0 / LOG10_2 / NEGATIVE_GAMMA
    }

    /// The single filter grade this split equals, 00 (−1) … 5, read from the
    /// ISO range against the published ranges of Ilford Multigrade RC Deluxe:
    /// 160, 130, 110, 90, 70, 60, 50.
    pub fn grade(&self) -> f64 {
        const R: [f64; 7] = [160.0, 130.0, 110.0, 90.0, 70.0, 60.0, 50.0];
        let r = self.iso_range();
        if r >= R[0] {
            return -1.0;
        }
        if r <= R[6] {
            return 5.0;
        }
        for i in 0..6 {
            let (hi, lo) = (R[i], R[i + 1]);
            if r <= hi && r >= lo {
                let t = (hi - r) / (hi - lo);
                return (i as f64 - 1.0) + t;
            }
        }
        5.0
    }
}

/// Entries of each pass's table in [`PaperTable`].
const PASS_TABLE: usize = 8192;
/// Stops either side of the pass's time the table covers.
const PASS_SPAN: f64 = 40.0;
/// Entries of the density-to-print table.
const ENCODE_TABLE: usize = 16384;

/// A [`PaperCurve`] tabulated for the screen: each pass's fraction is a
/// function of one number, the stops of exposure it saw
/// (`time + log₂ T − γₙ log₂ l`), so two tables of that and one of the
/// encoding stand for the whole of [`PaperCurve::eval_timed`], read with
/// linear interpolation, within a part in a thousand. The print keeps the
/// exact evaluation.
#[derive(Clone, Debug)]
pub struct PaperTable {
    soft: Vec<f32>,
    hard: Vec<f32>,
    encode: Vec<f32>,
    /// `γₙ log₂ l` over the square root of `l` in 65536 steps, up to the
    /// clip: the shadows a 16-bit code would lump together are told
    /// apart. Above the clip the logarithm is taken.
    scene: Vec<f32>,
    /// Entries per stop of exposure.
    per_stop: f64,
    white: f64,
    /// Under a film negative: the stops of light its clear film gives
    /// the paper ([`film_stops`]). `None` prints the scene.
    film: Option<f64>,
}

/// Entries of the scene table: 16-bit steps of `√l`.
const SCENE_TABLE: usize = 65536;

impl PaperTable {
    /// Read-only samples for preview shaders. The two passes are centred
    /// on their current exposure; the third table maps density to print.
    /// Share the calibrated curves, not a second fit on the graphics card.
    pub fn preview_passes(&self) -> (&[f32], &[f32], &[f32]) {
        (&self.soft, &self.hard, &self.encode)
    }

    /// Stops to the right of centre, and clear-film light in stops.
    pub fn preview_scale(&self) -> (f64, Option<f64>) {
        (PASS_SPAN, self.film)
    }

    pub fn new(curve: &PaperCurve) -> Self {
        let per_stop = (PASS_TABLE - 1) as f64 / (2.0 * PASS_SPAN);
        // Entry `i` is the pass at `time + i / per_stop − PASS_SPAN` stops.
        let pass = |c: &Emulsion, t: f64| -> Vec<f32> {
            (0..PASS_TABLE)
                .map(|i| c.fraction(LOG10_2 * (t - PASS_SPAN + i as f64 / per_stop)) as f32)
                .collect()
        };
        let soft = pass(curve.paper.soft, curve.soft);
        let hard = pass(curve.paper.hard, curve.hard);
        let encode = (0..ENCODE_TABLE)
            .map(|i| curve.paper.encode(i as f64 / (ENCODE_TABLE - 1) as f64) as f32)
            .collect();
        let scene = (0..SCENE_TABLE)
            .map(|i| (2.0 * NEGATIVE_GAMMA * (i.max(1) as f64 / (SCENE_TABLE - 1) as f64).log2()) as f32)
            .collect();
        let film = curve.film.then_some(curve.paper.film);
        Self { soft, hard, encode, scene, per_stop, white: curve.white(), film }
    }

    #[inline]
    fn read(table: &[f32], f: f64) -> f64 {
        if f <= 0.0 {
            return f64::from(table[0]);
        }
        let last = table.len() - 1;
        if f >= last as f64 {
            return f64::from(table[last]);
        }
        let i = f as usize;
        let t = f - i as f64;
        f64::from(table[i]) * (1.0 - t) + f64::from(table[i + 1]) * t
    }

    /// [`PaperCurve::eval_timed`] from the tables.
    #[inline]
    pub fn eval_timed(&self, l: f64, soft_time: f64, hard_time: f64) -> f64 {
        self.eval_logged(l, log2_time(soft_time), log2_time(hard_time))
    }

    /// `eval_timed` with the times given as their logarithms to base 2,
    /// `−∞` for a pass that did not run: a field's times repeat from
    /// pixel to pixel, their logarithms are taken once.
    #[inline]
    pub fn eval_logged(&self, l: f64, soft_log2: f64, hard_log2: f64) -> f64 {
        if let Some(film) = self.film {
            return self.eval_film(l, film, soft_log2, hard_log2);
        }
        if l <= 0.0 {
            // A clear negative: the paper's black from any pass that ran.
            return if soft_log2 == f64::NEG_INFINITY && hard_log2 == f64::NEG_INFINITY {
                self.white
            } else {
                self.encode_fraction(1.0)
            };
        }
        // The scene table is over √l up to the clip; below its first step
        // is below any paper's toe. Above the clip, the denser negative.
        let scene = if l > 1.0 {
            NEGATIVE_GAMMA * l.log2()
        } else {
            let code = (l.min(1.0).sqrt() * (SCENE_TABLE - 1) as f64 + 0.5) as usize;
            f64::from(self.scene[code.clamp(1, SCENE_TABLE - 1)])
        };
        let pass = |table: &[f32], log_time: f64| -> f64 {
            if log_time == f64::NEG_INFINITY {
                0.0
            } else {
                Self::read(table, (log_time - scene + PASS_SPAN) * self.per_stop)
            }
        };
        let a = pass(&self.soft, soft_log2);
        let b = pass(&self.hard, hard_log2);
        self.encode_fraction(1.0 - (1.0 - a) * (1.0 - b))
    }

    /// [`Self::eval_logged`] under a film negative: `l` is the light it
    /// lets through. The scene table holds `γₙ log₂` of a value up to 1,
    /// so the logarithm is read from it.
    #[inline]
    fn eval_film(&self, l: f64, film: f64, soft_log2: f64, hard_log2: f64) -> f64 {
        if l <= 0.0 {
            return self.white;
        }
        let log2 = if l > 1.0 {
            l.log2()
        } else {
            let code = (l.min(1.0).sqrt() * (SCENE_TABLE - 1) as f64 + 0.5) as usize;
            f64::from(self.scene[code.clamp(1, SCENE_TABLE - 1)]) / NEGATIVE_GAMMA
        };
        let light = log2 + film;
        let pass = |table: &[f32], log_time: f64| -> f64 {
            if log_time == f64::NEG_INFINITY {
                0.0
            } else {
                Self::read(table, (log_time + light + PASS_SPAN) * self.per_stop)
            }
        };
        let a = pass(&self.soft, soft_log2);
        let b = pass(&self.hard, hard_log2);
        self.encode_fraction(1.0 - (1.0 - a) * (1.0 - b))
    }

    #[inline]
    fn encode_fraction(&self, f: f64) -> f64 {
        Self::read(&self.encode, f.clamp(0.0, 1.0) * (ENCODE_TABLE - 1) as f64)
    }
}

/// A function of a time factor tabulated for the screen: fine from 0 to 2
/// (a 32768th apart), coarser from 2 to 64 (a 1024th), the function
/// itself below a 128th and from 64. A field's times, 1 plus the weights
/// times the gains, fall in the fine range unless a burn passes six stops.
struct TimeTable {
    fine: Vec<f32>,
    coarse: Vec<f32>,
    f: fn(f64) -> f64,
}

const TIME_FINE_PER: f64 = 32768.0;
const TIME_FINE_TO: f64 = 2.0;
const TIME_COARSE_PER: f64 = 1024.0;
const TIME_COARSE_TO: f64 = 64.0;
const TIME_FROM: f64 = 1.0 / 128.0;

impl TimeTable {
    fn new(f: fn(f64) -> f64) -> Self {
        let fine = (0..=(TIME_FINE_TO * TIME_FINE_PER) as usize)
            .map(|i| {
                let t = i as f64 / TIME_FINE_PER;
                if t < TIME_FROM {
                    0.0
                } else {
                    f(t) as f32
                }
            })
            .collect();
        let coarse = (0..=((TIME_COARSE_TO - TIME_FINE_TO) * TIME_COARSE_PER) as usize)
            .map(|i| f(TIME_FINE_TO + i as f64 / TIME_COARSE_PER) as f32)
            .collect();
        Self { fine, coarse, f }
    }

    #[inline]
    fn at(&self, t: f64) -> f64 {
        if t < TIME_FROM || t >= TIME_COARSE_TO || t.is_nan() {
            return (self.f)(t);
        }
        if t < TIME_FINE_TO {
            PaperTable::read(&self.fine, t * TIME_FINE_PER)
        } else {
            PaperTable::read(&self.coarse, (t - TIME_FINE_TO) * TIME_COARSE_PER)
        }
    }
}

static SCENE_FACTOR: LazyLock<TimeTable> =
    LazyLock::new(|| TimeTable::new(|t| t.powf(-1.0 / NEGATIVE_GAMMA)));
static LOG2_TIME: LazyLock<TimeTable> = LazyLock::new(|| TimeTable::new(f64::log2));

/// [`ToneMap::scene_factor`](crate::tone::ToneMap::scene_factor) of paper
/// under `time > 0` on both passes, `time^(−1/γₙ)`, from a table: within
/// a part in 10⁵ of the power, in a tenth of its time.
#[inline]
pub fn scene_factor(time: f64) -> f64 {
    SCENE_FACTOR.at(time)
}

/// `log₂ time` from a table, `−∞` for a pass that did not run: what
/// [`PaperTable::eval_logged`] takes. Within 10⁻⁵ of the logarithm.
#[inline]
pub fn log2_time(time: f64) -> f64 {
    if time <= 0.0 {
        f64::NEG_INFINITY
    } else {
        LOG2_TIME.at(time)
    }
}

/// Where the grades end, as the contrast of the pair: hard light over
/// soft, in twelfths of a stop, at the softest grade and at the hardest.
/// The grade is a matter of that difference alone, whatever the exposure.
/// Past the soft end the hard light no longer shows and the print is
/// grade 00, the soft emulsion on its own; past the hard end it is grade
/// 5. More of the same light there is not a grade but exposure, so a
/// control that sets the grade stops here. The ends are the first
/// twelfths, counted from the base print, at which the pair's ISO range
/// reads as the paper's own, [`ISO_R_SOFT`] and [`ISO_R_HARD`], to the
/// whole number the datasheet gives them in.
pub fn grade_ends() -> (i32, i32) {
    static ENDS: LazyLock<(i32, i32)> = LazyLock::new(|| {
        let reach = (2.0 * STOP_LIMIT * 12.0).round() as i32;
        let range = |c12: i32| {
            let half = f64::from(c12) / 24.0;
            SplitGrade::new(-half, half).curve().iso_range().round()
        };
        let soft = (-reach..=0).rev().find(|&c| range(c) >= ISO_R_SOFT).unwrap_or(-reach);
        let hard = (0..=reach).find(|&c| range(c) <= ISO_R_HARD).unwrap_or(reach);
        (soft, hard)
    });
    *ENDS
}

/// A grade as the darkroom writes it: 00, 0, ½, 1 … 5.
pub fn grade_label(g: f64) -> String {
    if g < -0.75 {
        return "00".into();
    }
    let halves = (g.max(0.0) * 2.0).round() as i32;
    match (halves / 2, halves % 2) {
        (n, 0) => n.to_string(),
        (0, _) => "½".into(),
        (n, _) => format!("{n}½"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(soft: f64, hard: f64, l: f64) -> f64 {
        SplitGrade::new(soft, hard).curve().eval(l)
    }

    /// The tables read the exact paper to under a thousandth of the print
    /// range at every time a stroke can give, and the ends exactly.
    #[test]
    fn the_table_reads_the_paper() {
        for (soft, hard) in [(0.0, 0.0), (1.5, -2.0), (-3.0, 3.5), (4.0, 4.0)] {
            let curve = SplitGrade::new(soft, hard).curve();
            let table = PaperTable::new(&curve);
            let mut worst = 0.0f64;
            // From sixteen stops under the clip to two stops over it.
            for i in 0..=450 {
                let l = if i == 0 { 0.0 } else { 2f64.powf(-16.0 + 16.0 * i as f64 / 400.0) };
                for (ts, th) in [
                    (1.0, 1.0),
                    (0.0, 1.0),
                    (1.0, 0.0),
                    (0.0, 0.0),
                    (0.37, 2.9),
                    (16.0, 1.0),
                    (1.0, 0.01),
                    (3841.0, 3841.0),
                ] {
                    let exact = curve.eval_timed(l, ts, th);
                    let fast = table.eval_timed(l, ts, th);
                    worst = worst.max((exact - fast).abs());
                    assert!((exact - fast).abs() < 2e-3, "l {l} times {ts} {th}: {exact} vs {fast}");
                }
            }
            assert!(worst < 1.5e-3, "{worst}");
            // No pass at all: unexposed paper. A clear negative under a pass: black.
            assert_eq!(table.eval_timed(0.5, 0.0, 0.0), curve.white());
            assert_eq!(table.eval_timed(0.0, 1.0, 1.0), curve.eval(0.0));
        }
    }

    /// The grades end where the pair's ISO range reads as the paper's own:
    /// a step short of each end it does not yet, and from each end on the
    /// grade's name no longer changes, however far the pair is pushed.
    #[test]
    fn the_grades_end_where_the_range_is_the_papers() {
        let (soft, hard) = grade_ends();
        let range = |c12: i32| {
            let half = f64::from(c12) / 24.0;
            SplitGrade::new(-half, half).curve().iso_range()
        };
        let name = |c12: i32| {
            let half = f64::from(c12) / 24.0;
            grade_label(SplitGrade::new(-half, half).curve().grade())
        };
        assert!(soft < 0 && hard > 0, "{soft} {hard}");
        assert_eq!(range(soft).round(), ISO_R_SOFT);
        assert_eq!(range(hard).round(), ISO_R_HARD);
        assert!(range(soft + 1).round() < ISO_R_SOFT && range(hard - 1).round() > ISO_R_HARD);
        let reach = (2.0 * STOP_LIMIT * 12.0).round() as i32;
        assert!((-reach..=soft).all(|c| name(c) == "00"));
        assert!((hard..=reach).all(|c| name(c) == "5"));
        // Between the ends the range falls with every twelfth: each notch is a grade.
        assert!((soft..hard).all(|c| range(c + 1) < range(c)));
        // The whole way is inside what the two exposures may be.
        assert!(soft > -reach && hard < reach);
    }

    /// A pair in [`FINE`] parts of a twelfth of a stop.
    fn pair(g: &SplitGrade) -> (i32, i32) {
        (fine(g.soft), fine(g.hard))
    }

    /// The grade changes and the print's mid-grey stays: at the base
    /// exposure the grey card, a stop lighter or darker the tone that
    /// prints where the card did.
    #[test]
    fn a_change_of_grade_leaves_the_mid_grey_where_it_is() {
        let (soft_end, hard_end) = grade_ends();
        for exposure in [-1.0, 0.0, 1.0] {
            // The scene value that prints as mid-grey at this exposure.
            let l = GREY * 2f64.powf(exposure / NEGATIVE_GAMMA);
            let start = SplitGrade::new(exposure, exposure);
            assert!((start.curve().density(l) - GREY_DENSITY).abs() < 1e-9);
            let mut worst = 0.0f64;
            for notches in soft_end..=hard_end {
                let density = start.graded(notches).curve().density(l);
                worst = worst.max((density - GREY_DENSITY).abs());
            }
            // The mean of a grade is off by half a part at most, a
            // 24000th of a stop; at grade 5 the paper gives 1.4 of
            // density to the stop. On twelfths it was 0.058.
            assert!(worst < 1e-4, "exposure {exposure}: {worst}");
        }
    }

    /// A notch harder turns the ramp round the mid-grey and does nothing
    /// else: every tone under the grey card prints darker or stays, every
    /// tone over it lighter or stays, on each notch from grade 00 to
    /// grade 5, and the other way on the way back. Before, the two times
    /// stood on twelfths and a notch moved one of them alone. Three or
    /// four notches each made the whole print a little lighter, and the
    /// next took it back at once: the grey card fell by up to 14 of 255
    /// on one notch, and on 25 of the 68 notches a tone one stop off the
    /// card went against the grade.
    #[test]
    fn every_notch_of_grade_goes_one_way() {
        let (soft_end, hard_end) = grade_ends();
        // What a step may go the other way: a fortieth of a level of 255.
        let slack = 1e-4;
        for exposure in [-1.0, 0.0, 1.0] {
            let card = GREY * 2f64.powf(exposure / NEGATIVE_GAMMA);
            let softest = SplitGrade::new(exposure, exposure).graded(-1000);
            let print = |g: &SplitGrade, stops: f64| g.curve().eval(card * stops.exp2());
            let mut at = softest.clone();
            let (mut worst_card, mut notches) = (0.0f64, 0);
            loop {
                let next = at.graded(1);
                if next == at {
                    break;
                }
                for under in [-4.0, -3.0, -2.0, -1.0, -0.5] {
                    let step = print(&next, under) - print(&at, under);
                    assert!(step < slack, "exposure {exposure}, notch {notches}, {under} stops: {step}");
                }
                for over in [0.5, 1.0, 2.0] {
                    let step = print(&next, over) - print(&at, over);
                    assert!(step > -slack, "exposure {exposure}, notch {notches}, {over} stops: {step}");
                }
                worst_card = worst_card.max((print(&next, 0.0) - print(&at, 0.0)).abs());
                // The way back is the same pairs.
                assert_eq!(next.graded(-1), at, "exposure {exposure}, notch {notches}");
                at = next;
                notches += 1;
            }
            assert_eq!(notches, hard_end - soft_end);
            assert_eq!(at, softest.graded(1000));
            assert!(worst_card < slack, "exposure {exposure}: the card moved by {worst_card}");
        }
    }

    /// From any exposure the wheel has the whole paper: grade 00 at one
    /// end and grade 5 at the other. The filter and the clock are separate,
    /// so a print three stops light still reaches grade 5, and the soft
    /// time stands beyond −[`STOP_LIMIT`] to keep the mid-grey there.
    #[test]
    fn the_grades_within_reach() {
        let name = |g: &SplitGrade| grade_label(g.curve().grade());
        let base = SplitGrade::default();
        assert_eq!((name(&base.graded(-100)).as_str(), name(&base.graded(100)).as_str()), ("00", "5"));
        for exposure in [-STOP_LIMIT, -2.0, -1.0, 0.0, 1.0, 2.0, STOP_LIMIT] {
            let start = SplitGrade::new(exposure, exposure);
            let (soft, hard) = (start.graded(-100), start.graded(100));
            assert!(soft.validate().is_ok() && hard.validate().is_ok(), "{exposure}");
            assert_eq!((name(&soft).as_str(), name(&hard).as_str()), ("00", "5"), "{exposure}");
        }
        // Three stops light, grade 5: the soft filter is shorter than the
        // exposure's own limit, and the clock will not go shorter still.
        let light = SplitGrade::new(-STOP_LIMIT, -STOP_LIMIT);
        let at_five = light.graded(100);
        assert!(at_five.soft < -STOP_LIMIT, "soft {}", at_five.soft);
        assert_eq!(at_five.shifted(-1.0), at_five);
        // Grade and exposure commute: filter 5, then three stops less, is
        // the same pair as three stops less and then filter 5.
        assert_eq!(pair(&base.graded(100).shifted(-STOP_LIMIT)), pair(&at_five));
        assert_eq!(pair(&base.shifted(-STOP_LIMIT).graded(100)), pair(&at_five));
        // Past an end the steps change nothing more.
        assert_eq!(pair(&base.graded(100)), pair(&base.graded(24)));
        assert_eq!(pair(&base.graded(-100)), pair(&base.graded(-60)));
        // A pair from a file that stands past an end stays there on a step
        // outwards and comes back on one inwards.
        let past = SplitGrade::new(-1.5, 1.5);
        assert_eq!(pair(&past.graded(1)), (-18 * FINE, 18 * FINE));
        let back = past.graded(-1);
        assert!((back.hard - back.soft - (3.0 - 1.0 / 12.0)).abs() < 1e-12);
    }

    /// Every pair on the twelfth grid, as the files before held them: the
    /// grade of the result is on twelfths and the times inside the limit,
    /// no step is the pair itself, and inside the grades as many steps
    /// back as the pair was moved give the pair again.
    #[test]
    fn a_grade_step_is_undone_by_the_step_back() {
        let limit = (STOP_LIMIT * 12.0).round() as i32;
        let (soft_end, hard_end) = grade_ends();
        let reach = (time_reach() * 12.0).round() as i32 * FINE;
        for s in -limit..=limit {
            for h in -limit..=limit {
                let start = SplitGrade::new(f64::from(s) / 12.0, f64::from(h) / 12.0);
                let unmoved = start.graded(0);
                assert_eq!(pair(&unmoved), (FINE * s, FINE * h));
                assert_eq!(
                    (unmoved.soft, unmoved.hard),
                    (start.soft, start.hard),
                    "{s} {h}: the same numbers"
                );
                for notches in [-30, -7, -1, 1, 5, 30] {
                    let there = start.graded(notches);
                    let (ts, th) = pair(&there);
                    assert!((th - ts) % FINE == 0, "{s} {h} {notches}: the grade is off the twelfths");
                    assert!(ts.abs() <= reach && th.abs() <= reach, "{s} {h} {notches}");
                    let moved = (th - ts) / FINE - (h - s);
                    // Never past the way asked for, never the other way.
                    assert!(moved * notches.signum() >= 0 && moved.abs() <= notches.abs());
                    // Never past an end the pair was inside of.
                    if (soft_end..=hard_end).contains(&(h - s)) {
                        assert!((soft_end..=hard_end).contains(&((th - ts) / FINE)), "{s} {h} {notches}");
                    }
                    // Inside the grades the way back ends on the same pair.
                    if (soft_end..=hard_end).contains(&(h - s)) {
                        assert_eq!(pair(&there.graded(-moved)), (FINE * s, FINE * h), "{s} {h} {notches}");
                    }
                }
            }
        }
    }

    /// The other half: the same stops on both exposures change the
    /// exposure and not the grade, so the two commute where neither is
    /// stopped.
    #[test]
    fn exposure_and_grade_are_set_apart() {
        let start = SplitGrade::new(-0.25, 0.5);
        let lighter = |g: &SplitGrade| SplitGrade::new(g.soft - 0.75, g.hard - 0.75);
        assert_eq!(pair(&lighter(&start.graded(9))), pair(&lighter(&start).graded(9)));
        assert_eq!(pair(&lighter(&start.graded(-20))), pair(&lighter(&start).graded(-20)));
        // The grade's name is the same at every exposure.
        let name = |g: &SplitGrade| grade_label(g.curve().grade());
        assert_eq!(name(&start.graded(9)), name(&lighter(&start).graded(9)));
        // A time that is no number is zero. A grade off the twelfths is
        // taken to the nearest one, and the mean of the two times stays.
        let off = SplitGrade::new(0.03, f64::NAN);
        assert_eq!(pair(&off.graded(0)), (fine(0.015), fine(0.015)));
        assert_eq!(pair(&off.graded(2)), pair(&SplitGrade::new(0.015, 0.015).graded(2)));
        // The base print is matched to itself.
        assert_eq!(matched_sum(0), 0);
        // The clock moves in twelfths from wherever the grade left the
        // pair, and stops at the last twelfth inside its three stops.
        let hard = SplitGrade::default().graded(100);
        let longer = hard.shifted(0.25);
        assert!(
            (longer.soft - hard.soft - 0.25).abs() < 1e-12 && (longer.hard - hard.hard - 0.25).abs() < 1e-12
        );
        assert_eq!(pair(&longer.shifted(-0.25)), pair(&hard));
        let longest = hard.shifted(100.0);
        assert!((longest.soft - hard.soft - STOP_LIMIT).abs() < 1e-12, "{}", longest.soft - hard.soft);
        assert_eq!(longest.shifted(1.0 / 12.0), longest);
        // A pair from a file on twelfths, whose exposure is between them.
        let old = SplitGrade::new(-10.0 / 12.0, 6.0 / 12.0);
        let far = old.shifted(100.0);
        let way = far.soft - old.soft;
        assert!((way * 12.0 - (way * 12.0).round()).abs() < 1e-9 && way > STOP_LIMIT - 1.0 / 6.0, "{way}");
        assert_eq!(far.shifted(1.0 / 12.0), far);
    }

    /// The time tables are as close as they claim, over the times a field
    /// produces and past the tables' ends.
    #[test]
    fn the_time_tables_keep_their_word() {
        for i in 0..40_000 {
            let t = 2f64.powf(-9.0 + 18.0 * i as f64 / 40_000.0);
            let exact = t.powf(-1.0 / NEGATIVE_GAMMA);
            assert!((scene_factor(t) / exact - 1.0).abs() < 1e-5, "factor at {t}");
            assert!((log2_time(t) - t.log2()).abs() < 1e-5, "log at {t}");
        }
        assert_eq!(log2_time(0.0), f64::NEG_INFINITY);
    }

    /// The constants come out as designed: each component alone has its ISO
    /// range, the base exposure puts the grey card and the clip where the
    /// anchors say, unexposed paper is white.
    #[test]
    fn anchors_and_ranges() {
        let p = paper();
        let c = SplitGrade::default().curve();
        assert!((c.density(GREY) - GREY_DENSITY).abs() < 1e-9);
        assert!((c.density(1.0) - CLIP_DENSITY).abs() < 1e-9);
        assert_eq!(c.white(), 1.0);
        assert_eq!(c.eval(0.0), 0.0);
        assert!(c.eval(1.0) < 1.0 && c.eval(1.0) > 0.85);
        // One pass alone at its speed-matched time: speed point and ISO R.
        let soft_only = PaperCurve { paper: *p, soft: 0.0, hard: -60.0, film: false };
        let hard_only = PaperCurve { paper: *p, soft: -60.0, hard: 0.0, film: false };
        assert!((soft_only.density(GREY) - SPEED_DENSITY).abs() < 1e-9);
        assert!((hard_only.density(GREY) - SPEED_DENSITY).abs() < 1e-9);
        assert!((soft_only.iso_range() - ISO_R_SOFT).abs() < 0.01);
        assert!((hard_only.iso_range() - ISO_R_HARD).abs() < 0.01);
        assert_eq!(grade_label(soft_only.grade()), "00");
        assert_eq!(grade_label(hard_only.grade()), "5");
        // Each pass, silver fraction against log exposure from its speed
        // point. These are the chart's curves on the paper's exposure axis,
        // worked out a second time outside this crate.
        let speed = log_exposure(GREY, 0.0);
        let soft = [
            (-0.6, 0.007169),
            (-0.4, 0.071492),
            (-0.2, 0.187450),
            (0.0, 0.300000),
            (0.2, 0.409647),
            (0.4, 0.521144),
            (0.8, 0.763604),
            (1.2, 0.945423),
            (1.5, 0.999198),
        ];
        let hard = [
            (-0.3, 0.004558),
            (-0.2, 0.026765),
            (-0.1, 0.118285),
            (0.0, 0.300000),
            (0.1, 0.540197),
            (0.2, 0.779208),
            (0.4, 0.968518),
            (0.6, 0.992500),
            (0.9, 0.999310),
        ];
        for (pass, values) in [(p.soft, soft), (p.hard, hard)] {
            for (x, want) in values {
                let f = pass.fraction(speed + x);
                assert!((f - want).abs() < 1e-6, "x {x}: {f} != {want}");
            }
        }
        // The base split lands at grade 2, five scene stops.
        let g = c.grade();
        assert!((1.9..=2.1).contains(&g), "grade {g}");
        assert!((4.9..=5.1).contains(&c.scene_range_stops()), "{}", c.scene_range_stops());
    }

    /// Monotone and bounded for any pair of times in range; a stop of time
    /// on both passes is a stop of scene the other way, scaled by the
    /// negative's gamma.
    #[test]
    fn monotone_and_time_is_scene() {
        for &(s, h) in &[(0.0, 0.0), (-3.0, 3.0), (3.0, -3.0), (1.5, -0.5), (-3.0, -3.0), (3.0, 3.0)] {
            let c = SplitGrade::new(s, h).curve();
            let mut last = -1.0;
            for i in 0..=4000 {
                let v = c.eval(i as f64 / 4000.0);
                assert!((0.0..=1.0).contains(&v));
                assert!(v >= last - 1e-12, "not monotone at {i} for {s},{h}");
                last = v;
            }
        }
        let c = SplitGrade::new(0.3, -0.2).curve();
        let shifted = SplitGrade::new(0.3 + 0.6, -0.2 + 0.6).curve();
        for &l in &[0.01, 0.05, 0.18, 0.4, 0.9] {
            // +0.6 stops of time on both = the scene darker by 0.6/γ_n stops.
            let equiv = c.eval(l * 2f64.powf(-0.6 / NEGATIVE_GAMMA));
            assert!((shifted.eval(l) - equiv).abs() < 1e-9, "{l}");
        }
    }

    /// A stop more of soft light greys the highlights and hardly touches
    /// the shadows; a stop less of hard light opens the shadows and leaves
    /// the highlights where they were. (More hard light darkens shadows
    /// that are already near the paper's black, so the shadow side is
    /// tested in the direction that has room.)
    #[test]
    fn soft_is_highlights_hard_is_shadows() {
        let (zone_iii, zone_vii) = (GREY / 4.0, GREY * 4.0);
        let base = SplitGrade::default().curve();
        let soft = SplitGrade::new(1.0, 0.0).curve();
        let hard = SplitGrade::new(0.0, -1.0).curve();
        let d_soft = (base.eval(zone_vii) - soft.eval(zone_vii), base.eval(zone_iii) - soft.eval(zone_iii));
        let d_hard = (hard.eval(zone_vii) - base.eval(zone_vii), hard.eval(zone_iii) - base.eval(zone_iii));
        assert!(d_soft.0 > 4.0 * d_soft.1, "soft: highlights {} shadows {}", d_soft.0, d_soft.1);
        assert!(d_hard.1 > 10.0 * d_hard.0, "hard: highlights {} shadows {}", d_hard.0, d_hard.1);
        // More hard light is a harder grade, more soft light a softer one.
        assert!(SplitGrade::new(0.0, 1.0).curve().grade() > base.grade() && soft.grade() < base.grade());
        assert!(hard.grade() < base.grade());
    }

    #[test]
    fn inverse_and_shift() {
        let c = SplitGrade::new(-0.4, 0.7).curve();
        for &l in &[0.02, 0.18, 0.6] {
            assert!((c.linear_for(c.eval(l)) - l).abs() < 1e-9);
        }
        let s = c.shift_for(0.18, 0.3);
        let moved = SplitGrade::new(-0.4 + s, 0.7 + s).curve();
        assert!((moved.eval(0.18) - 0.3).abs() < 1e-9);
        assert_eq!(grade_label(2.0), "2");
        assert_eq!(grade_label(2.4), "2½");
        assert_eq!(grade_label(0.3), "½");
        assert_eq!(grade_label(-0.2), "0");
        assert_eq!(grade_label(4.8), "5");
    }

    /// A dodge or a burn is time. Unit times are the plain curve to the
    /// bit; the same factor on both passes is a shift of both times; one
    /// pass alone moves its own end of the scale; no time at all is white,
    /// even under a clear negative; and a highlight above the clip is a
    /// denser negative, which more time prints where the clip printed.
    #[test]
    fn time_is_local_exposure() {
        let c = SplitGrade::new(0.3, -0.2).curve();
        for &l in &[0.0, 0.004, 0.05, 0.18, 0.6, 1.0, 1.4] {
            assert_eq!(c.eval_timed(l, 1.0, 1.0).to_bits(), c.eval(l).to_bits(), "{l}");
        }
        // Twice the time on both passes is +1 stop on both.
        let up = SplitGrade::new(1.3, 0.8).curve();
        for &l in &[0.01, 0.18, 0.6, 0.95] {
            assert!((c.eval_timed(l, 2.0, 2.0) - up.eval(l)).abs() < 1e-12, "{l}");
        }
        // More soft light darkens the highlights and hardly the shadows;
        // more hard light does the opposite.
        let (zone_iii, zone_vii) = (GREY / 4.0, GREY * 4.0);
        let d_soft = (
            c.eval(zone_vii) - c.eval_timed(zone_vii, 2.0, 1.0),
            c.eval(zone_iii) - c.eval_timed(zone_iii, 2.0, 1.0),
        );
        assert!(d_soft.0 > 4.0 * d_soft.1, "soft: {d_soft:?}");
        let d_hard = (
            c.eval(zone_vii) - c.eval_timed(zone_vii, 1.0, 2.0),
            c.eval(zone_iii) - c.eval_timed(zone_iii, 1.0, 2.0),
        );
        assert!(d_hard.1 > d_hard.0, "hard: {d_hard:?}");
        // No time: unexposed paper, whatever the negative.
        assert_eq!(c.eval_timed(0.18, 0.0, 0.0), 1.0);
        assert_eq!(c.eval_timed(0.0, 0.0, 0.0), 1.0);
        // Half the time on both: lighter everywhere, still a print.
        assert!(c.eval_timed(0.18, 0.5, 0.5) > c.eval(0.18));
        assert!(
            c.eval_timed(0.0, 0.5, 0.5) < 0.1,
            "a clear negative under half the time is still near black"
        );
        // The clip (scene 1, Zone VIII at the base) dodged by a stop prints
        // whiter than the clip. So does the scene above the clip: a denser
        // negative, lighter all the way and never past the paper's white.
        let base = SplitGrade::default().curve();
        assert!(base.eval_timed(1.0, 0.5, 0.5) > base.eval(1.0) + 0.01);
        let mut last = base.eval(1.0);
        for i in 1..=60 {
            let v = base.eval(1.0 + 0.05 * f64::from(i));
            assert!(v > last && v < 1.0, "scene {}: {v} after {last}", 1.0 + 0.05 * f64::from(i));
            last = v;
        }
        assert!(base.eval(1.34) > base.eval(1.0) + 0.03, "{} {}", base.eval(1.34), base.eval(1.0));
        // Burnt in by the negative's own factor it prints where the clip
        // printed, and a stop of scene is γₙ stops of time, as below it.
        for &l in &[1.1f64, 1.34, 2.0, 3.5] {
            let t = l.powf(NEGATIVE_GAMMA);
            assert!((base.eval_timed(l, t, t) - base.eval(1.0)).abs() < 1e-12, "{l}");
            assert!((c.eval_timed(l, t, 1.0) - c.eval_timed(1.0, 1.0, t.recip())).abs() < 1e-12, "{l}");
        }
        // What is no number prints as the clip.
        assert_eq!(base.eval(f64::NAN), base.eval(1.0));
        assert_eq!(base.eval_timed(f64::NAN, 2.0, 0.5), base.eval_timed(1.0, 2.0, 0.5));
        // Monotone in the time factor, down to the faintest time.
        let mut last = 0.0;
        for i in 0..=400 {
            let t = 2f64.powf(-40.0 + i as f64 * 0.1);
            let v = c.eval_timed(0.3, t, t);
            assert!(v <= last + 1e-12 || i == 0, "time {t}: {v} after {last}");
            last = v;
        }
        assert!((last - c.eval(0.3)).abs() < 1e-9);
        // The foot of each pass keeps falling to no light at all: less
        // silver with every twelfth of a stop for eight stops under the
        // first entry of the chart, and never more down to forty.
        for pass in [paper().soft, paper().hard] {
            let under = |twelfths: i32| pass.fraction(pass.start - LOG10_2 * f64::from(twelfths) / 12.0);
            assert!((1..=96).all(|i| under(i) < under(i - 1) && under(i) > 0.0));
            assert!((96..=480).all(|i| under(i) <= under(i - 1)));
        }
    }

    /// Each pass is its chart. The curve runs through every entry of the
    /// table and never falls. The foot below the first entry meets it
    /// without a step or a corner. The chart's own ISO range is within 2 %
    /// of the paper's, and that is all the exposure axis is stretched by.
    #[test]
    fn each_pass_is_its_chart() {
        let speed = log_exposure(GREY, 0.0);
        for (chart, pass, iso_r, own_range, own_speed) in [
            (&multigrade::GRADE_00, paper().soft, ISO_R_SOFT, 156.92, 2.1676),
            (&multigrade::GRADE_5, paper().hard, ISO_R_HARD, 50.29, 2.3700),
        ] {
            let drawn = Emulsion::on_chart(chart);
            let top = chart.density[chart.density.len() - 1];
            let end = chart.start + chart.step * (chart.density.len() - 1) as f64;
            for (i, &d) in chart.density.iter().enumerate() {
                let want = (d - chart.base) / (top - chart.base);
                let f = drawn.fraction(chart.start + chart.step * i as f64);
                assert!((f - want).abs() < 1e-9, "entry {i}: {f} != {want}");
            }
            // The first entry stands clear of the base line, under the
            // lower point of the ISO range. From the last one on is black.
            let first = (chart.density[0] - chart.base) / (top - chart.base);
            assert!((0.01..R_LOW).contains(&first), "{first}");
            assert_eq!((drawn.fraction(end), drawn.fraction(end + 0.01)), (1.0, 1.0));
            // From a unit of log exposure under the first entry to past the
            // last, in steps of a thousandth.
            let at = |i: i32| drawn.fraction(chart.start - 1.0 + 0.001 * f64::from(i));
            let steps = ((end - chart.start + 1.1) * 1000.0) as i32;
            assert!((1..=steps).all(|i| at(i) >= at(i - 1)), "falls");
            assert!((1..=1100).all(|i| at(i) > at(i - 1)), "the foot is level");
            // The foot meets the first entry with the slope the cubic
            // leaves it by.
            let h = 1e-6;
            let below = (drawn.fraction(chart.start) - drawn.fraction(chart.start - h)) / h;
            let above = (drawn.fraction(chart.start + h) - drawn.fraction(chart.start)) / h;
            assert!((below / above - 1.0).abs() < 1e-3, "{below} {above}");
            // The chart's own speed point and range.
            let range = 100.0 * (drawn.exposure_at(R_HIGH) - drawn.exposure_at(R_LOW));
            assert!((range - own_range).abs() < 0.01, "{range}");
            assert!((drawn.exposure_at(SPEED_DENSITY / DMAX) - own_speed).abs() < 1e-4);
            assert!((range / iso_r - 1.0).abs() < 0.02, "{range} against {iso_r}");
            // On the paper: the same curve about its speed point, the axis
            // stretched to the paper's range.
            let stretch = iso_r / range;
            for x in [-0.5, -0.2, 0.0, 0.3, 0.9, 1.5] {
                let f = pass.fraction(speed + x * stretch);
                let want = drawn.fraction(own_speed + x);
                assert!((f - want).abs() < 1e-4, "{x}: {f} != {want}");
            }
        }
    }

    #[test]
    fn split_grade_json_and_validation() {
        let s = SplitGrade::new(0.5, -0.25);
        s.validate().unwrap();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"paper":"multigrade","soft":0.5,"hard":-0.25}"#);
        let back: SplitGrade = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        let minimal: SplitGrade = serde_json::from_str(r#"{"paper":"multigrade"}"#).unwrap();
        assert_eq!(minimal, SplitGrade::default());
        assert!(SplitGrade::new(time_reach() + 1.0 / 12.0, 0.0).validate().is_err());
        assert!(SplitGrade { paper: "fb".into(), ..SplitGrade::default() }.validate().is_err());
        assert!(tone(0.0, 0.0, 0.18) > tone(0.0, 0.0, 0.17));
    }

    /// The light the model's negative passes for the scene value `l`, as
    /// a film negative's value: the clear film is 1.
    fn film_of(l: f64) -> f64 {
        (-NEGATIVE_GAMMA * l.log2() - film_stops()).exp2()
    }

    /// A film negative that is the model's negative prints as the scene
    /// does: the same paper, the same times, the same print, with and
    /// without a stroke. Its speed point, 0.10 of density above the clear
    /// film, is Zone I. Stops on the scene are the gain on the file.
    #[test]
    fn a_film_like_the_models_negative_prints_as_the_scene() {
        assert!((film_scene(10f64.powf(-FILM_SPEED_DENSITY)) / crate::zone::linear(1) - 1.0).abs() < 1e-12);
        assert_eq!(film_scene(0.0), f64::INFINITY);
        for (soft, hard) in [(0.0, 0.0), (1.5, -2.0), (-3.0, 3.5)] {
            let pair = SplitGrade::new(soft, hard);
            let (scene, film) = (pair.curve(), pair.clone().on_film(true).print_curve());
            assert!(film.is_film() && !scene.is_film());
            for i in 0..=80 {
                let l = 2f64.powf(-12.0 + 0.2 * f64::from(i));
                let n = film_of(l);
                assert!((film_scene(n) / l - 1.0).abs() < 1e-12);
                assert!((film.eval(n) - scene.eval(l)).abs() < 1e-12, "{soft} {hard} l {l}");
                assert!((film.density(n) - scene.density(l)).abs() < 1e-12);
                for (ts, th) in [(0.0, 1.0), (1.0, 0.0), (0.37, 2.9), (0.0, 0.0)] {
                    let (a, b) = (film.eval_timed(n, ts, th), scene.eval_timed(l, ts, th));
                    assert!((a - b).abs() < 1e-12, "{soft} {hard} l {l} times {ts} {th}: {a} vs {b}");
                }
                for stops in [-2.0, -0.25, 1.0] {
                    let (a, b) = (film.eval(n * film.gain(stops)), scene.eval(l * scene.gain(stops)));
                    assert!((a - b).abs() < 1e-12, "{stops} stops at l {l}: {a} vs {b}");
                }
            }
            // The whole exposure is the whole print, to the bit.
            assert_eq!(film.eval_timed(0.3, 1.0, 1.0).to_bits(), film.eval(0.3).to_bits());
        }
    }

    /// Under a film the paper is exposed by what comes through: no light
    /// is the paper's white, more light is more silver, the bare light
    /// beside the film more than the clear film. The black edge is what
    /// the clear film prints, not the paper's black. A value that is no
    /// number prints as the clear film.
    #[test]
    fn under_a_film_more_light_is_more_silver() {
        let pair = SplitGrade::default().on_film(true);
        let film = pair.print_curve();
        assert_eq!(film.eval(0.0), film.white());
        assert_eq!(film.eval(-1.0), film.white());
        assert_eq!(film.eval_timed(0.0, 2.0, 0.5), film.white());
        assert_eq!(film.eval_timed(0.5, 0.0, 0.0), film.white());
        assert_eq!(film.clear_film(), film.eval(1.0));
        assert_eq!(film.eval(f64::NAN), film.clear_film());
        assert_eq!(film.eval_timed(f64::NAN, 0.5, 2.0), film.eval_timed(1.0, 0.5, 2.0));
        let mut last = film.white();
        for i in 0..=120 {
            let v = film.eval(2f64.powf(-8.0 + 0.1 * f64::from(i)));
            assert!(v <= last, "a print value falls as the silver grows: {v} after {last}");
            last = v;
        }
        assert!(film.eval(4.0) < film.eval(1.0) || film.eval(1.0) == film.eval(f64::INFINITY));
        assert!(film.eval(1.0) < film.eval(0.05));
        // The scene's curve is the pair's own whatever the file is: the
        // grade, the range and the strip are the paper's.
        let scene = pair.curve();
        assert!(!scene.is_film());
        assert_eq!(scene.clear_film(), scene.eval(0.0));
        assert_eq!(scene.eval(0.18).to_bits(), SplitGrade::default().curve().eval(0.18).to_bits());
        assert_eq!(pair.print_curve().grade(), scene.grade());
        assert_eq!(scene.gain(1.5), 2f64.powf(1.5));
        assert_eq!(film.gain(1.5), 2f64.powf(-NEGATIVE_GAMMA * 1.5));
        // A step of grade or of time keeps the film under the paper.
        assert!(pair.graded(3).film && pair.shifted(0.5).film);
        assert!(!SplitGrade::default().graded(3).film && !SplitGrade::default().shifted(0.5).film);
    }

    /// The tables read the paper under a film as they read it under the
    /// model's negative, from a density of 3.6 to the bare light.
    #[test]
    fn the_table_reads_the_paper_under_a_film() {
        for (soft, hard) in [(0.0, 0.0), (-2.35, -1.43), (1.5, -2.0), (-3.0, 3.5)] {
            let curve = SplitGrade::new(soft, hard).on_film(true).print_curve();
            let table = PaperTable::new(&curve);
            let mut worst = 0.0f64;
            for i in 0..=320 {
                let n = 2f64.powf(-12.0 + 0.05 * f64::from(i));
                for (ts, th) in [(1.0, 1.0), (0.0, 1.0), (1.0, 0.0), (0.37, 2.9), (16.0, 1.0), (1.0, 0.01)] {
                    let (exact, fast) = (curve.eval_timed(n, ts, th), table.eval_timed(n, ts, th));
                    worst = worst.max((exact - fast).abs());
                    assert!((exact - fast).abs() < 2e-3, "n {n} times {ts} {th}: {exact} vs {fast}");
                }
            }
            assert!(worst < 1.5e-3, "{worst}");
            assert_eq!(table.eval_timed(0.0, 1.0, 1.0), curve.white());
            assert_eq!(table.eval_timed(0.5, 0.0, 0.0), curve.white());
        }
    }

    /// The analyser's pair: the dense place of the negative prints as the
    /// paper's first tone and the thin one as its near-black, as near as
    /// a twelfth of a grade and of a stop come. A negative of a longer
    /// range gets a softer grade, a denser one more time and the same
    /// grade. Past the paper's grades the nearest one is taken.
    #[test]
    fn a_metered_negative_fills_the_paper() {
        let (soft_end, hard_end) = grade_ends();
        let mut last_grade = f64::INFINITY;
        for range in [0.6, 0.8, 1.0, 1.2, 1.4] {
            let (thin, dense) = (0.8, 0.8 * 10f64.powf(-range));
            let pair = SplitGrade::metered(thin, dense);
            assert!(pair.film);
            pair.validate().unwrap();
            let curve = pair.print_curve();
            let (light, dark) = (curve.density(dense), curve.density(thin));
            assert!((light - 0.04).abs() < 0.02, "range {range}: first tone at {light}");
            assert!((dark / DMAX - R_HIGH).abs() < 0.03, "range {range}: near-black at {}", dark / DMAX);
            let grade = curve.grade();
            assert!(grade < last_grade, "range {range}: grade {grade} after {last_grade}");
            last_grade = grade;
            // The range of the pair is the negative's.
            assert!((curve.iso_range() - 100.0 * range).abs() < 6.0, "range {range}: {}", curve.iso_range());
            // A stop more density all over is a stop more time.
            let denser = SplitGrade::metered(thin / 2.0, dense / 2.0);
            assert!(
                (denser.soft - pair.soft - 1.0).abs() < 1e-9 && (denser.hard - pair.hard - 1.0).abs() < 1e-9
            );
        }
        // Flatter than the hardest grade, and longer than the softest.
        let flat = SplitGrade::metered(0.8, 0.6);
        assert_eq!(grade_of(fine(flat.soft), fine(flat.hard)), hard_end);
        let c = flat.print_curve();
        assert!(c.density(0.6) > 0.04 && c.density(0.8) < R_HIGH * DMAX, "both ends are missed alike");
        let long = SplitGrade::metered(1.0, 1e-3);
        assert_eq!(grade_of(fine(long.soft), fine(long.hard)), soft_end);
        // Nothing to read is the base exposure, under the film.
        for (thin, dense) in [(0.0, 0.0), (f64::NAN, 0.1), (0.5, -1.0), (f64::INFINITY, 0.1)] {
            assert_eq!(SplitGrade::metered(thin, dense), SplitGrade::default().on_film(true));
        }
        // The ends the wrong way round are one place.
        assert_eq!(SplitGrade::metered(0.2, 0.5), SplitGrade::metered(0.2, 0.2));
    }
}
