//! The editable development of one negative and its history. An `Edit` is
//! the paper's "Entwicklungsdatensatz": the recipe the export renders plus
//! what the export takes beside it (the mix, the plate and its lamps).
//! The file next to the RAW carries the mix and the plate
//! inside the recipe (`recipe_for_file`); in memory they are fields of
//! their own and the recipe's slots stay empty. The white balance and
//! the mask are in that file too and not in the edit: they are the
//! session's, changed by developing the frame again and not by a step
//! of the history. The history is a list of
//! such states, never of pixels: undo and redo swap the whole state, and
//! every state is one export.

use mimizan_core::mix::Weights;
use mimizan_core::plate::{PlateFilters, PlateParams, PlateSpace};
use mimizan_core::recipe::{Develop, PlateRecipe, Recipe};
use mimizan_core::tone::Tone;

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub weights: Weights,
    /// The print, with the 90° turns (`quarter_turns`), the straighten,
    /// the window and the burns as the file beside the RAW has them: on
    /// the upright negative as the file gives it.
    pub recipe: Recipe,
    /// The three-colour plate: taking filters and projection primaries.
    /// `None` is the monochrome negative. Not in the recipe, like the
    /// weights: it is the negative's, not the print's.
    pub plate: Option<PlateParams>,
    /// The red and the blue lamp of the projector, stops added to those
    /// two positives. Only read while `plate` is on.
    pub lamps: [f64; 2],
}

impl Edit {
    /// The untouched development: the paper at its base exposure.
    pub fn new(weights: Weights) -> Self {
        Self { weights, recipe: Recipe::on_paper(), plate: None, lamps: [0.0; 2] }
    }

    /// The three lamps the print takes: red, green (fixed), blue.
    pub fn lamps_rgb(&self) -> [f64; 3] {
        [self.lamps[0], 0.0, self.lamps[1]]
    }

    /// The recipe as the file next to the RAW holds it: the print, plus
    /// what the negative under it was made with, the white balance and
    /// the mask it was developed with (`develop`), the mix and the plate.
    /// Those are a colour sensor's: a monochrome sensor has no
    /// development to choose, no mix and no plate, and `develop` is
    /// `None` for it.
    pub fn recipe_for_file(&self, develop: Option<Develop>) -> Recipe {
        let bayer = develop.is_some();
        let mut r = self.recipe.clone();
        r.mix = bayer.then_some(self.weights);
        r.plate = self.plate.filter(|_| bayer).map(|p| PlateRecipe {
            filters: p.filters,
            space: p.space,
            lamps: self.lamps,
        });
        r.develop = develop;
        // The file does not say whether the paper lies under a film: the
        // development does. Two recipes that differ in nothing a file
        // holds are one recipe.
        r.curve = r.curve.on_film(false);
        r
    }

    /// Take a loaded recipe apart: the print stays in `recipe`, the mix
    /// and the plate go to their fields. A recipe without a mix keeps
    /// the weights the edit had; one without a plate is the monochrome
    /// process. The development it names is not the edit's: the file was
    /// opened with it, and the session has it.
    pub fn take_recipe(&mut self, mut r: Recipe) {
        r.develop = None;
        if let Some(m) = r.mix.take() {
            self.weights = m;
        }
        match r.plate.take() {
            Some(p) => {
                self.plate = Some(p.params());
                self.lamps = p.lamps;
            }
            None => {
                self.plate = None;
                self.lamps = [0.0; 2];
            }
        }
        self.recipe = r;
    }

    /// The enlarger's look: the filter, the plate's two lamps, the grade
    /// and the exposure. The crop, the straighten and the dodging are the
    /// picture's, and are not part of it.
    pub fn copied_look(&self) -> CopiedLook {
        CopiedLook {
            weights: self.weights,
            filters: self.plate.map(|p| p.filters),
            lamps: self.lamps,
            curve: self.recipe.curve.clone(),
            place: self.recipe.place,
        }
    }

    /// Write `look` over the enlarger. A monochrome sensor has no filter
    /// and no plate, so it takes the grade and the exposure only. A plate
    /// keeps `space`, the primaries of the print, which are not the look.
    /// The crop, the turns, the straighten and the dodging stay.
    pub fn take_copied_look(&mut self, look: &CopiedLook, mono_sensor: bool, space: PlateSpace) {
        self.recipe.curve = look.curve.clone();
        self.recipe.place = look.place;
        if mono_sensor {
            return;
        }
        self.weights = look.weights;
        match look.filters {
            Some(filters) => {
                let space = self.plate.map(|p| p.space).unwrap_or(space);
                self.plate = Some(PlateParams { filters, space });
                self.lamps = look.lamps;
            }
            None => self.plate = None,
        }
    }
}

/// The look [`Edit::copied_look`] took. It lives in memory until the
/// program closes. Nothing writes it out.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedLook {
    weights: Weights,
    /// `None` is the monochrome process. The plate's primaries are not
    /// copied: the print keeps its own.
    filters: Option<PlateFilters>,
    lamps: [f64; 2],
    curve: Tone,
    place: f64,
}

/// Linear history with a cursor. `commit` is cheap to call every frame: it
/// records only when the state differs from the current entry.
///
/// Whether the paper lies under a film is the development's, not the
/// edit's (`SplitGrade::film`): the entries are held without it, and two
/// edits that differ in nothing else are one state. The window lays the
/// paper under the film again when it takes an entry back.
pub struct History {
    entries: Vec<Edit>,
    cursor: usize,
}

/// Oldest states fall off once the list is this long.
const MAX: usize = 200;

/// Lay the paper of `e` under a film, or take it from under one.
fn set_film(e: &mut Edit, film: bool) {
    if let Some(split) = e.recipe.curve.as_paper_mut() {
        split.film = film;
    }
}

impl History {
    pub fn new(mut first: Edit) -> Self {
        set_film(&mut first, false);
        Self { entries: vec![first], cursor: 0 }
    }

    pub fn current(&self) -> &Edit {
        &self.entries[self.cursor]
    }

    /// Record `e` as the newest state when it differs from the current one.
    /// Anything after the cursor (undone states) is dropped. Returns whether
    /// a new entry was made.
    pub fn commit(&mut self, e: &Edit) -> bool {
        // Compared as `e` is, under its film or not, without a copy.
        let film = e.recipe.curve.is_film();
        let current = &mut self.entries[self.cursor];
        set_film(current, film);
        let same = current == e;
        set_film(current, false);
        if same {
            return false;
        }
        self.entries.truncate(self.cursor + 1);
        let mut held = e.clone();
        set_film(&mut held, false);
        self.entries.push(held);
        if self.entries.len() > MAX {
            let extra = self.entries.len() - MAX;
            self.entries.drain(0..extra);
        }
        self.cursor = self.entries.len() - 1;
        true
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    pub fn undo(&mut self) -> Option<&Edit> {
        if !self.can_undo() {
            return None;
        }
        self.cursor -= 1;
        Some(self.current())
    }

    pub fn redo(&mut self) -> Option<&Edit> {
        if !self.can_redo() {
            return None;
        }
        self.cursor += 1;
        Some(self.current())
    }

    /// (position, length) for the status line: "step 3 of 7".
    pub fn position(&self) -> (usize, usize) {
        (self.cursor + 1, self.entries.len())
    }

    /// Write a measured radius and amount into every step. The checkbox is
    /// left as each step had it, and this is not a new step of its own.
    pub fn fill_peak(&mut self, radius: f64, amount: f64) {
        for e in &mut self.entries {
            e.recipe.peak.radius = radius;
            e.recipe.peak.amount = amount;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_place(p: f64) -> Edit {
        let mut e = Edit::new(Weights::default());
        e.recipe.place = p;
        e
    }

    #[test]
    fn the_file_carries_mix_and_plate_and_comes_back_whole() {
        use mimizan_core::plate::{PlateFilters, PlateSpace};
        let mut e = Edit::new(Weights { r: 0.3, g: 0.5, b: 0.2 });
        e.plate = Some(PlateParams { filters: PlateFilters::Wratten, space: PlateSpace::Srgb });
        e.lamps = [0.2, -0.1];
        e.recipe.place = -0.5;
        let gray = Develop { wb: mimizan_core::ingest::WhiteBalance::GrayWorld, ..Develop::default() };
        let r = e.recipe_for_file(Some(gray));
        assert_eq!(r.develop, Some(gray), "the development the negative was made with");
        assert_eq!(r.mix, Some(e.weights));
        assert_eq!(
            r.plate.map(|p| (p.filters, p.space, p.lamps)),
            Some((PlateFilters::Wratten, PlateSpace::Srgb, [0.2, -0.1]))
        );
        assert_eq!(r.place, -0.5);
        // In memory the slots stay empty.
        assert!(e.recipe.mix.is_none() && e.recipe.plate.is_none() && e.recipe.develop.is_none());
        // Back into a fresh edit: everything returns, the slots stay empty.
        let mut back = Edit::new(Weights::default());
        back.take_recipe(r);
        assert_eq!(back, e);
        // A monochrome sensor writes none of them.
        let m = e.recipe_for_file(None);
        assert!(m.mix.is_none() && m.plate.is_none() && m.develop.is_none());
        // A recipe without a plate is the monochrome process, lamps off.
        let mut mono = e.clone();
        mono.take_recipe(mimizan_core::recipe::Recipe::on_paper());
        assert_eq!(mono.plate, None);
        assert_eq!(mono.lamps, [0.0; 2]);
        assert_eq!(mono.weights, e.weights, "no mix in the file keeps the weights");
    }

    /// The 90° turn is part of the picture the export writes, so the file
    /// beside the RAW has to say it: without it the picture comes back
    /// unturned, and a turn alone never asks to be saved.
    #[test]
    fn the_quarter_turn_is_in_the_file() {
        let mut e = Edit::new(Weights::default());
        let upright = e.recipe_for_file(Some(Develop::default()));
        e.recipe.quarter_turns = 1;
        let turned = e.recipe_for_file(Some(Develop::default()));
        assert_ne!(turned, upright, "the turn is not in the recipe");
        let mut back = Edit::new(Weights::default());
        back.take_recipe(turned);
        assert_eq!(back, e);
    }

    #[test]
    fn commit_records_only_changes_and_drops_the_redo_tail() {
        let mut h = History::new(with_place(0.0));
        assert!(!h.commit(&with_place(0.0)));
        assert!(h.commit(&with_place(0.5)));
        assert!(h.commit(&with_place(1.0)));
        assert_eq!(h.position(), (3, 3));
        assert_eq!(h.undo().unwrap().recipe.place, 0.5);
        assert_eq!(h.undo().unwrap().recipe.place, 0.0);
        assert!(h.undo().is_none());
        assert_eq!(h.redo().unwrap().recipe.place, 0.5);
        // A new state after an undo forgets the undone one.
        assert!(h.commit(&with_place(-1.0)));
        assert!(!h.can_redo());
        assert_eq!(h.position(), (3, 3));
        assert_eq!(h.undo().unwrap().recipe.place, 0.5);
        assert_eq!(h.undo().unwrap().recipe.place, 0.0);
    }

    /// The film under the paper is not a step: the development lays it
    /// there, and an undo does not take it away. A step made under a film
    /// is held without it, and so is the first one.
    #[test]
    fn the_film_under_the_paper_is_not_a_step() {
        let under = |place: f64| {
            let mut e = with_place(place);
            e.recipe.curve = Tone::paper().on_film(true);
            e
        };
        let off = |place: f64| {
            let mut e = with_place(place);
            e.recipe.curve = Tone::paper();
            e
        };
        let mut h = History::new(under(0.0));
        assert!(!h.current().recipe.curve.is_film());
        assert!(!h.commit(&under(0.0)) && !h.commit(&off(0.0)));
        assert!(h.commit(&under(0.5)));
        assert!(!h.commit(&off(0.5)) && !h.commit(&under(0.5)));
        assert_eq!(h.position(), (2, 2));
        assert_eq!(h.current(), &off(0.5));
        assert_eq!(h.undo(), Some(&off(0.0)));
        // A look has no paper: nothing to lay, nothing to compare.
        assert!(h.commit(&with_place(0.0)) == (with_place(0.0) != off(0.0)));
        // The file beside the RAW does not say it either.
        let (a, b) = (under(0.5), off(0.5));
        assert_ne!(a, b);
        assert_eq!(a.recipe_for_file(Some(Develop::default())), b.recipe_for_file(Some(Develop::default())));
    }

    #[test]
    fn history_is_bounded() {
        let mut h = History::new(with_place(0.0));
        for i in 1..(MAX + 50) {
            h.commit(&with_place(i as f64 * 1e-3));
        }
        assert_eq!(h.position().1, MAX);
        assert_eq!(h.current().recipe.place, (MAX + 49) as f64 * 1e-3);
    }

    /// C takes the enlarger. V writes it back. The picture's own work
    /// stays, and so do the primaries of the print.
    #[test]
    fn a_copied_look_is_the_enlarger_and_not_the_picture() {
        use mimizan_core::paper::SplitGrade;
        use mimizan_core::recipe::CropRect;
        let mut source = Edit::new(Weights { r: 0.2, g: 0.5, b: 0.3 });
        source.plate = Some(PlateParams { filters: PlateFilters::Wratten, space: PlateSpace::Srgb });
        source.lamps = [0.4, -0.2];
        source.recipe.curve = Tone::Paper(SplitGrade::new(0.5, -0.25));
        source.recipe.place = 0.3;
        let look = source.copied_look();

        let mut target = Edit::new(Weights { r: 0.7, g: 0.2, b: 0.1 });
        target.plate = Some(PlateParams { filters: PlateFilters::Camera, space: PlateSpace::AdobeRgb });
        target.lamps = [0.0, 0.0];
        target.recipe.place = -1.0;
        target.recipe.quarter_turns = 2;
        target.recipe.angle = 1.5;
        target.recipe.crop = Some(CropRect { x: 4, y: 6, w: 80, h: 60 });
        target.take_copied_look(&look, false, PlateSpace::Srgb);

        assert_eq!(target.weights, source.weights);
        assert_eq!(target.plate.map(|p| p.filters), Some(PlateFilters::Wratten));
        assert_eq!(
            target.plate.map(|p| p.space),
            Some(PlateSpace::AdobeRgb),
            "the print keeps its primaries"
        );
        assert_eq!(target.lamps, [0.4, -0.2]);
        assert_eq!(target.recipe.curve, source.recipe.curve);
        assert_eq!(target.recipe.place, 0.3);
        assert_eq!(target.recipe.quarter_turns, 2);
        assert_eq!(target.recipe.angle, 1.5);
        assert_eq!(target.recipe.crop, Some(CropRect { x: 4, y: 6, w: 80, h: 60 }));
        assert!(target.recipe.burns.is_empty());

        // A monochrome look clears the plate and leaves the lamps, which
        // belong to a plate that is no longer showing.
        let mut mono = Edit::new(Weights { r: 0.1, g: 0.8, b: 0.1 });
        mono.recipe.curve = Tone::Paper(SplitGrade::new(-0.5, 0.5));
        let mono_look = mono.copied_look();
        target.take_copied_look(&mono_look, false, PlateSpace::Srgb);
        assert_eq!(target.plate, None);
        assert_eq!(target.lamps, [0.4, -0.2]);
        assert_eq!(target.weights, mono.weights);
        assert_eq!(target.recipe.curve, mono.recipe.curve);

        // A monochrome sensor takes the paper and nothing of the filter.
        let kept = target.weights;
        let kept_plate = target.plate;
        target.take_copied_look(&look, true, PlateSpace::Srgb);
        assert_eq!(target.weights, kept);
        assert_eq!(target.plate, kept_plate);
        assert_eq!(target.recipe.curve, look.curve);
        assert_eq!(target.recipe.place, look.place);
    }
}
