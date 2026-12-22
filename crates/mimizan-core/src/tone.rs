//! The tone of a print: paper or look, and the one pass that turns the
//! placed linear picture into print values.
//!
//! A recipe prints either on paper (`paper.rs`: two exposures, nothing
//! else) or through a look (`curve.rs`: a point list, for the measurement
//! pipeline and older recipes). Both are a [`Tone`], compiled once into a
//! [`ToneMap`] and applied by [`render`], which also does the placing:
//! `L ← L · 2^place`, then the tone. With a dodge or a burn in the recipe
//! ([`render_with`]) the time of each pass is local (`burn.rs`): the tone
//! is evaluated with that pixel's times, [`ToneMap::eval_timed`].
//!
//! The paper may lie under a photographed film negative
//! ([`SplitGrade::film`]). The picture's values are then the light the
//! film lets through, and a stop of placing is still a stop of the scene:
//! the factor it is on those values is [`ToneMap::gain`].

use crate::burn::{Field, Times};
use crate::calib::{LookEncoding, LookFile};
use crate::curve::Curve;
use crate::paper::{PaperCurve, PaperTable, SplitGrade};
use crate::plane::Plane;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Placing within ±5 stops: more than that is not a print decision.
pub const PLACE_LIMIT: f64 = 5.0;

/// What the recipe prints with. Untagged in JSON: a split-grade object has
/// `paper`, a look has `points`; older recipes carry the look as before.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Tone {
    Paper(SplitGrade),
    Look(LookFile),
}

/// Read by the key that tells the two apart, so that what is wrong with
/// the object is said in its own words ("unknown field `sof`") and not as
/// "did not match any variant".
impl<'de> Deserialize<'de> for Tone {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(d)?;
        if value.get("paper").is_some() {
            SplitGrade::deserialize(value).map(Self::Paper).map_err(D::Error::custom)
        } else {
            LookFile::deserialize(value).map(Self::Look).map_err(D::Error::custom)
        }
    }
}

impl Default for Tone {
    fn default() -> Self {
        Self::Look(LookFile::neutral())
    }
}

impl Tone {
    /// The paper at its base exposure.
    pub fn paper() -> Self {
        Self::Paper(SplitGrade::default())
    }

    pub fn validate(&self) -> crate::Result<()> {
        match self {
            Self::Paper(s) => s.validate(),
            Self::Look(l) => l.validate(),
        }
    }

    /// Name for logs and the print's description.
    pub fn name(&self) -> String {
        match self {
            Self::Paper(s) => format!(
                "paper {} soft {:+.2} hard {:+.2}{}",
                s.paper,
                s.soft,
                s.hard,
                if s.film { " under film" } else { "" }
            ),
            Self::Look(l) => l.name.clone(),
        }
    }

    /// Encoding of the output (the TIFF's transfer curve).
    pub fn encoding(&self) -> LookEncoding {
        match self {
            Self::Paper(_) => LookEncoding::Gamma22,
            Self::Look(l) => l.encoding,
        }
    }

    pub fn as_paper(&self) -> Option<&SplitGrade> {
        match self {
            Self::Paper(s) => Some(s),
            Self::Look(_) => None,
        }
    }

    pub fn as_paper_mut(&mut self) -> Option<&mut SplitGrade> {
        match self {
            Self::Paper(s) => Some(s),
            Self::Look(_) => None,
        }
    }

    /// Is the paper exposed through a photographed film negative?
    pub fn is_film(&self) -> bool {
        self.as_paper().is_some_and(|s| s.film)
    }

    /// This tone for a file that is a photographed film negative, or is
    /// not. A look has no negative and stays as it is.
    pub fn on_film(self, film: bool) -> Self {
        match self {
            Self::Paper(s) => Self::Paper(s.on_film(film)),
            look => look,
        }
    }

    pub fn compile(&self) -> ToneMap {
        match self {
            Self::Paper(s) => ToneMap::Paper(s.print_curve()),
            Self::Look(l) => ToneMap::Curve(Curve::from_look(l)),
        }
    }
}

/// A tone ready to evaluate.
#[derive(Clone, Debug)]
pub enum ToneMap {
    Paper(PaperCurve),
    Curve(Curve),
}

impl ToneMap {
    /// Print value of a placed linear value.
    #[inline]
    pub fn eval(&self, l: f64) -> f64 {
        match self {
            Self::Paper(p) => p.eval(l),
            Self::Curve(c) => c.eval(l),
        }
    }

    /// Print value of a placed linear value where the exposure lasted
    /// `times` its time: the dodge or the burn at this pixel. Unit times
    /// are [`Self::eval`] to the bit. The paper gives each pass its own
    /// time; a look has one light, so it takes `times.all`, a stop of
    /// time as a stop of the scene the other way (there is no negative
    /// in a look to compress it), white when no time is left.
    #[inline]
    pub fn eval_timed(&self, l: f64, times: Times) -> f64 {
        match self {
            Self::Paper(p) => p.eval_timed(l, times.soft, times.hard),
            Self::Curve(c) => {
                if times.all == 1.0 {
                    c.eval(l)
                } else if times.all <= 0.0 {
                    c.eval(1.0)
                } else {
                    c.eval(l / times.all)
                }
            }
        }
    }

    /// [`Self::eval_timed`] made quick for the screen: the paper tabulated
    /// ([`PaperTable`]). A look is quick already and gives `None`.
    pub fn table(&self) -> Option<PaperTable> {
        match self {
            Self::Paper(p) => Some(PaperTable::new(p)),
            Self::Curve(_) => None,
        }
    }

    /// The scene factor a time factor `t` equals for this tone, when one
    /// exists: `eval_timed(l, t) == eval(l · k)` for every `l`, above 1
    /// as below it. Both passes must see the same time. A
    /// stop of time is `1/γ_n` scene stops on paper and one on a look.
    /// Under a film negative the values are the light itself, and the
    /// factor is the time. The
    /// GUI uses it to keep its table; the print evaluates the time.
    pub fn scene_factor(&self, times: Times) -> Option<f64> {
        match self {
            Self::Paper(p) if p.is_film() && times.is_even() && times.soft > 0.0 => Some(times.soft),
            Self::Paper(_) if times.is_even() && times.soft > 0.0 => {
                Some(times.soft.powf(-1.0 / crate::paper::NEGATIVE_GAMMA))
            }
            Self::Curve(_) if times.all > 0.0 => Some(1.0 / times.all),
            _ => None,
        }
    }

    /// What the border is filled with: unexposed paper, or the look's value
    /// for linear white.
    pub fn white(&self) -> f64 {
        match self {
            Self::Paper(p) => p.white(),
            Self::Curve(c) => c.white(),
        }
    }

    /// The print under clear film: what the black edge is filled with.
    /// The paper's black, the look's value for 0, and under a
    /// photographed negative what its own clear film prints as
    /// ([`PaperCurve::clear_film`]).
    pub fn clear_film(&self) -> f64 {
        match self {
            Self::Paper(p) => p.clear_film(),
            Self::Curve(c) => c.eval(0.0),
        }
    }

    /// Is the picture a photographed film negative, its values the light
    /// the film lets through?
    pub fn is_film(&self) -> bool {
        match self {
            Self::Paper(p) => p.is_film(),
            Self::Curve(_) => false,
        }
    }

    /// The factor on the picture's values that placing by `stops` is:
    /// `2^stops`, and under a film negative `2^(−γₙ·stops)`
    /// ([`PaperCurve::gain`]).
    #[inline]
    pub fn gain(&self, stops: f64) -> f64 {
        match self {
            Self::Paper(p) => p.gain(stops),
            Self::Curve(_) => 2f64.powf(stops),
        }
    }

    /// Is this the plain encoding (a look on the diagonal)? Paper never is.
    pub fn is_identity(&self) -> bool {
        match self {
            Self::Paper(_) => false,
            Self::Curve(c) => c.is_identity(),
        }
    }

    /// Apply to a plane that is already placed.
    #[cfg(test)]
    pub fn apply(&self, p: &Plane) -> Plane {
        let mut out = Plane::zeros(p.width, p.height);
        out.data.par_iter_mut().zip(&p.data).for_each(|(o, &v)| *o = self.eval(v));
        out
    }
}

/// `L ← L · 2^place` in place. `place == 0` returns without touching a
/// value, so the untouched recipe is bit-identical to the run that never
/// had this step.
pub fn place(plane: &mut Plane, place: f64) {
    if place == 0.0 {
        return;
    }
    let global = 2f64.powf(place);
    plane.data.par_iter_mut().for_each(|v| *v *= global);
}

/// Placing and tone in one pass, in place: `plane` holds linear values on
/// entry and print values on return. Zero placing evaluates the tone on
/// the untouched value, so the result is bit-identical to [`place`]
/// followed by the tone. The placing is in stops of the scene
/// ([`ToneMap::gain`]).
pub fn render(plane: &mut Plane, place_stops: f64, tone: &ToneMap) {
    if place_stops == 0.0 {
        plane.data.par_iter_mut().for_each(|v| *v = tone.eval(*v));
    } else {
        let global = tone.gain(place_stops);
        plane.data.par_iter_mut().for_each(|v| *v = tone.eval(*v * global));
    }
}

/// [`render`] with the recipe's dodges and burns: every pixel is placed,
/// then evaluated with the times `field` gives at that pixel. `origin` is
/// where the plane's pixel (0, 0) lies in the field's coordinates (a tile
/// of a larger picture). No field is [`render`], bit for bit; so is every
/// pixel no burn reaches.
pub fn render_with(
    plane: &mut Plane,
    place_stops: f64,
    tone: &ToneMap,
    field: Option<&Field>,
    origin: (usize, usize),
) {
    let Some(field) = field else {
        return render(plane, place_stops, tone);
    };
    let global = if place_stops == 0.0 { 1.0 } else { tone.gain(place_stops) };
    let width = plane.width.max(1);
    let place = |v: f64| if place_stops == 0.0 { v } else { v * global };
    plane.data.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        let line = field.row(origin.1 + y);
        let span = line.span(origin.0, origin.0 + row.len());
        for (x, v) in row.iter_mut().enumerate() {
            let l = place(*v);
            *v = if span.contains(&(origin.0 + x)) {
                let t = line.at(origin.0 + x);
                if t.is_unit() {
                    tone.eval(l)
                } else {
                    tone.eval_timed(l, t)
                }
            } else {
                tone.eval(l)
            };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::burn::{Light, Stroke};
    use crate::straighten::Affine;

    fn ramp(w: usize, h: usize) -> Plane {
        Plane::from_vec(w, h, (0..w * h).map(|i| 0.01 + 0.95 * (i % w) as f64 / w as f64).collect())
    }

    /// Under a photographed film negative the picture's values are the
    /// light the film lets through. A stop of placing is still a stop of
    /// the scene, an even time is a factor on the light, and the black
    /// edge is what the clear film prints. A look has no paper to expose
    /// and stays what it is.
    #[test]
    fn under_a_film_a_stop_is_a_stop_of_the_scene() {
        let pair = SplitGrade::new(-0.5, 0.25);
        let (scene, film) = (Tone::Paper(pair.clone()), Tone::Paper(pair).on_film(true));
        assert!(film.is_film() && !scene.is_film());
        assert_eq!(film.name(), format!("{} under film", scene.name()));
        assert_eq!(serde_json::to_string(&film).unwrap(), serde_json::to_string(&scene).unwrap());
        assert_eq!(film.clone().on_film(false), scene);
        let look = Tone::Look(LookFile::neutral());
        assert_eq!(look.clone().on_film(true), look);
        assert!(!look.is_film() && !look.compile().is_film());
        assert_eq!(look.compile().clear_film(), look.compile().eval(0.0));
        assert_eq!(look.compile().gain(1.5), 2f64.powf(1.5));

        let (on_scene, on_film) = (scene.compile(), film.compile());
        assert!(on_film.is_film() && !on_scene.is_film());
        assert_eq!(on_film.white(), on_scene.white());
        assert_eq!(on_scene.clear_film(), on_scene.eval(0.0));
        assert_eq!(on_film.clear_film(), on_film.eval(1.0));
        assert!(on_film.clear_film() > on_scene.clear_film(), "a clear film is not the paper's black");
        // The film that is the model's negative of a scene prints as the
        // scene does, placed by the same stops.
        let light = ramp(64, 4);
        let as_scene =
            Plane::from_vec(64, 4, light.data.iter().map(|&n| crate::paper::film_scene(n)).collect());
        for stops in [0.0, 0.7, -1.25] {
            let (mut a, mut b) = (light.clone(), as_scene.clone());
            render(&mut a, stops, &on_film);
            render(&mut b, stops, &on_scene);
            for (a, b) in a.data.iter().zip(&b.data) {
                assert!((a - b).abs() < 1e-12, "{stops} stops: {a} vs {b}");
            }
        }
        // An even time is that much more light, a burn or a dodge.
        for time in [2.0, 0.5] {
            let t = Times { soft: time, hard: time, all: time };
            assert_eq!(on_film.scene_factor(t), Some(time));
            for &n in &[0.01, 0.18, 0.4, 1.0, 2.6] {
                assert!((on_film.eval_timed(n, t) - on_film.eval(n * time)).abs() < 1e-9, "{n} at {time}");
            }
        }
        assert!(on_film.scene_factor(Times { soft: 2.0, hard: 1.0, all: 2.0 }).is_none());
        assert_eq!(on_film.eval_timed(0.18, Times::UNIT).to_bits(), on_film.eval(0.18).to_bits());
        assert_eq!(on_film.eval_timed(0.18, Times { soft: 0.0, hard: 0.0, all: 0.0 }), on_film.white());
    }

    #[test]
    fn tone_json_is_untagged_and_backwards_compatible() {
        let paper = Tone::Paper(SplitGrade::new(0.5, -0.25));
        let json = serde_json::to_string(&paper).unwrap();
        assert_eq!(json, r#"{"paper":"multigrade","soft":0.5,"hard":-0.25}"#);
        assert_eq!(serde_json::from_str::<Tone>(&json).unwrap(), paper);
        let look = Tone::Look(LookFile::neutral());
        let json = serde_json::to_string(&look).unwrap();
        assert!(json.contains(r#""points""#));
        assert_eq!(serde_json::from_str::<Tone>(&json).unwrap(), look);
        // An older recipe's curve object.
        let old = r#"{"schema":1,"name":"neutral","points":[[0,0],[1,1]],"encoding":"gamma22","fitted_against":null}"#;
        assert_eq!(serde_json::from_str::<Tone>(old).unwrap(), look);
        assert!(Tone::paper().as_paper().is_some() && look.as_paper().is_none());
        // A slip in a key is named, not taken for the other kind of tone.
        let slip = serde_json::from_str::<Tone>(r#"{"paper":"multigrade","sof":0.5}"#).unwrap_err();
        assert!(slip.to_string().contains("unknown field `sof`"), "{slip}");
        let neither = serde_json::from_str::<Tone>(r#"{"soft":0.5}"#).unwrap_err();
        assert!(neither.to_string().contains("missing field"), "{neither}");
        assert!(!Tone::paper().compile().is_identity() && look.compile().is_identity());
        assert_eq!(Tone::paper().compile().white(), 1.0);
    }

    /// The one pass is placing followed by the tone; zero placing leaves
    /// the linear values untouched.
    #[test]
    fn render_equals_place_then_tone() {
        let src = ramp(64, 40);
        for tone in [Tone::paper(), Tone::Paper(SplitGrade::new(-1.0, 0.5)), Tone::Look(LookFile::neutral())]
        {
            let map = tone.compile();
            let mut a = src.clone();
            render(&mut a, 0.3, &map);
            let mut b = src.clone();
            place(&mut b, 0.3);
            let b = map.apply(&b);
            assert_eq!(a.data, b.data, "{}", tone.name());
        }
        let mut untouched = src.clone();
        place(&mut untouched, 0.0);
        assert_eq!(untouched.data, src.data);
        let mut up = src.clone();
        place(&mut up, 1.0);
        assert!(up.data.iter().zip(&src.data).all(|(a, b)| *a == 2.0 * *b));
    }

    /// A burn on the left half of a 64×40 plane: those pixels are the
    /// timed evaluation, the rest is `render` to the bit, and a tile of
    /// the plane rendered with its origin agrees with the whole.
    #[test]
    fn a_burn_renders_its_pixels_and_leaves_the_rest() {
        let src = ramp(64, 40);
        // Normalised by the plane itself: the unit is 64, the centre (32, 20).
        let norm = crate::burn::normalize(64, 40);
        let burns = [Stroke::Card {
            x: 0.0,
            y: 0.0,
            angle: 180.0,
            travel: 0.0,
            feather: 0.0,
            stops: 1.0,
            light: Light::Both,
        }];
        let field = Field::new(&burns, norm).unwrap();
        for tone in [Tone::paper(), Tone::Paper(SplitGrade::new(-1.0, 0.5)), Tone::Look(LookFile::neutral())]
        {
            let map = tone.compile();
            let mut burned = src.clone();
            render_with(&mut burned, 0.3, &map, Some(&field), (0, 0));
            let mut plain = src.clone();
            render(&mut plain, 0.3, &map);
            let g = 2f64.powf(0.3);
            for y in 0..40 {
                for x in 0..64 {
                    let (b, p, s) = (burned.at(x, y), plain.at(x, y), src.at(x, y));
                    if x < 32 {
                        let t = Times { soft: 2.0, hard: 2.0, all: 2.0 };
                        assert_eq!(
                            b.to_bits(),
                            map.eval_timed(s * g, t).to_bits(),
                            "{} {x},{y}",
                            tone.name()
                        );
                        assert!(b < p, "more time is a darker print at {x},{y}");
                    } else {
                        assert_eq!(b.to_bits(), p.to_bits(), "{} {x},{y}", tone.name());
                    }
                }
            }
            // A tile from (20, 10) of the same plane, rendered with its origin.
            let mut tile = Plane::zeros(24, 12);
            for y in 0..12 {
                tile.row_mut(y).copy_from_slice(&src.row(10 + y)[20..44]);
            }
            render_with(&mut tile, 0.3, &map, Some(&field), (20, 10));
            for y in 0..12 {
                for x in 0..24 {
                    assert_eq!(tile.at(x, y).to_bits(), burned.at(20 + x, 10 + y).to_bits());
                }
            }
            // No field is `render`.
            let mut none = src.clone();
            render_with(&mut none, 0.3, &map, None, (0, 0));
            assert_eq!(none.data, plain.data);
            // The scene factor stands in for an even time, a burn or a
            // dodge, below 1 and above it.
            for time in [2.0, 0.5] {
                let t = Times { soft: time, hard: time, all: time };
                let k = map.scene_factor(t).unwrap();
                for &l in &[0.01, 0.18, 0.4, 1.0, 1.3, 2.6] {
                    assert!(
                        (map.eval_timed(l, t) - map.eval(l * k)).abs() < 1e-9,
                        "{} {l} at {time}",
                        tone.name()
                    );
                }
            }
            assert!(
                map.scene_factor(Times { soft: 2.0, hard: 1.0, all: 2.0 }).is_none()
                    || tone.as_paper().is_none()
            );
            assert_eq!(map.eval_timed(0.18, Times::UNIT).to_bits(), map.eval(0.18).to_bits());
            assert_eq!(map.eval_timed(0.18, Times { soft: 0.0, hard: 0.0, all: 0.0 }), map.white());
        }
        // A field read through a window: pixel (0, 0) of a tile that starts
        // at (20, 10) is the same point.
        let shifted = field.through(&Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 20.0, ty: 10.0 });
        assert_eq!(shifted.times_at(0, 0), field.times_at(20, 10));
    }
}
