//! Contact-sheet edits work on recipes, not on developed frames. In
//! particular, never pass the destination through `recipe_for_window`:
//! the window can drop decisions (such as sharpening) that the file keeps.

use crate::edit::{CopiedLook, Edit};
use crate::worker::{develop_for_open, sidecar_of, Panel};
use anyhow::{ensure, Context, Result};
use mimizan_core::film::{Film, FilmBase};
use mimizan_core::outfile;
use mimizan_core::recipe::{PlateRecipe, Recipe};
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug)]
pub(super) struct Parts {
    pub tone: bool,
    pub exposure: bool,
    pub filter: bool,
    pub lamps: bool,
    pub base: bool,
    pub peak: bool,
}

impl Default for Parts {
    fn default() -> Self {
        Self { tone: true, exposure: true, filter: true, lamps: true, base: false, peak: false }
    }
}

impl Parts {
    pub fn any(self) -> bool {
        self.tone || self.exposure || self.filter || self.lamps || self.base || self.peak
    }
}

#[derive(Clone, Debug)]
pub(super) struct Source {
    look: CopiedLook,
    peak: mimizan_core::recipe::Peak,
    has_mix: bool,
    measured: Option<Film>,
}

impl Source {
    pub fn from_recipe(recipe: &Recipe) -> Self {
        let mut edit = Edit::new(Default::default());
        edit.take_recipe(recipe.clone());
        Self {
            look: edit.copied_look(),
            peak: recipe.peak,
            has_mix: recipe.mix.is_some(),
            measured: recipe.develop.and_then(|d| d.film).filter(|f| matches!(f.base, FilmBase::Measured(_))),
        }
    }

    pub fn has_base(&self) -> bool {
        self.measured.is_some()
    }

    pub fn copied_look(&self) -> CopiedLook {
        self.look.clone()
    }

    fn paste(&self, target: &mut Recipe, parts: Parts) -> Result<()> {
        if parts.base {
            let source = self.measured.context("no measured film base to copy")?;
            let film = target
                .develop
                .as_mut()
                .and_then(|d| d.film.as_mut())
                .context("no film development in the destination recipe")?;
            ensure!(film.kind == source.kind, "the two film kinds differ");
            film.base = source.base;
        }

        // Use V's choice of plate and primaries. Only take back the
        // selected controls, never a fabricated mix or development.
        let old = target.plate;
        let mut edit = Edit::new(Default::default());
        edit.take_copied_look(&self.look, false, old.map(|p| p.space).unwrap_or_default());
        if parts.tone {
            target.curve = edit.recipe.curve.on_film(false);
        }
        if parts.exposure {
            target.place = edit.recipe.place;
        }
        if parts.peak {
            target.peak = self.peak;
        }
        if parts.filter {
            if self.has_mix {
                target.mix = Some(edit.weights);
            }
            target.plate = edit.plate.map(|p| PlateRecipe {
                filters: p.filters,
                space: p.space,
                lamps: old.map(|p| p.lamps).unwrap_or_default(),
            });
        }
        if parts.lamps && edit.plate.is_some() {
            if let Some(plate) = &mut target.plate {
                plate.lamps = edit.lamps;
            }
        }
        target.validate_for_strips()?;
        Ok(())
    }
}

// The in-memory demosaics keep the RAW's name; the DNG opened for an
// X-Trans RAF has the same stem. Use the same names as worker::open.
fn path_for(raw: &Path) -> Result<PathBuf> {
    ensure!(crate::browser::is_raw(raw) && raw.is_file(), "missing or invalid RAW");
    ensure!(raw.file_stem().and_then(|s| s.to_str()).is_some(), "ambiguous RAW name");
    let path = sidecar_of(raw).context("no recipe name for this RAW")?;
    ensure!(!outfile::same_file(raw, &path), "the recipe is the RAW");
    Ok(path)
}

// A dangling link is not a free name. Nor is an unreadable file.
fn snapshot(path: &Path) -> Result<Option<Vec<u8>>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(meta) => {
            ensure!(meta.is_file(), "the recipe is not a regular file");
            Ok(Some(fs::read(path)?))
        }
    }
}

// A few nested types accept extra fields. In those types the only
// known keys the writer can omit are defaults on a stroke and its tip.
fn check_fields(input: &Value, saved: &Value) -> Result<()> {
    match input {
        Value::Object(fields) => {
            for (name, value) in fields {
                if (saved.get("tool").is_some() && name == "light")
                    || (saved["tool"] == "card" && matches!(name.as_str(), "travel" | "feather"))
                    || (saved.get("rx").is_some() && matches!(name.as_str(), "angle" | "feather"))
                {
                    continue;
                }
                let kept = saved.get(name).with_context(|| format!("unsupported recipe field {name}"))?;
                check_fields(value, kept)?;
            }
        }
        Value::Array(items) => {
            for (i, value) in items.iter().enumerate() {
                check_fields(value, &saved[i])?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse(bytes: &[u8]) -> Result<Recipe> {
    // Recipe::load's reader and validation, on the very bytes undo
    // remembers. Reading a second time could give a different recipe.
    let recipe: Recipe = serde_json::from_slice(bytes)?;
    recipe.validate_for_strips()?;
    // The rest of the recipe already has deny_unknown_fields.
    let input: Value = serde_json::from_slice(bytes)?;
    let saved = serde_json::to_value(&recipe)?;
    for name in ["curve", "sharpen", "size", "mix", "burns"] {
        check_fields(&input[name], &saved[name])?;
    }
    Ok(recipe)
}

pub(super) fn load(raw: &Path) -> Result<Source> {
    let bytes = snapshot(&path_for(raw)?)?.context("no saved recipe")?;
    let (recipe, _) = super::recipe_for_window(parse(&bytes)?);
    Ok(Source::from_recipe(&recipe))
}

/// Keep the version selected in the listing, even if a later scan
/// replaces its tile with the conversion. Never redirect a write to
/// another file just because it now has the old file's name.
#[derive(Clone, Debug)]
pub(super) struct Target {
    pub raw: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
}

impl Target {
    fn recipe_path(&self) -> Result<PathBuf> {
        let meta = self.raw.metadata().context("missing RAW")?;
        ensure!(meta.len() == self.size && meta.modified()? == self.modified, "RAW changed");
        path_for(&self.raw)
    }
}

/// The exact bytes on each side of one write. Absence before a paste
/// means undo removes only the file that paste created.
#[derive(Debug)]
pub(super) struct Change {
    target: Target,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
}

impl Change {
    pub fn raw(&self) -> &Path {
        &self.target.raw
    }

    pub fn undo(&self) -> Result<()> {
        let path = self.target.recipe_path()?;
        if let Some(bytes) = &self.before {
            replace(&path, Some(&self.after), |temp| Ok(outfile::write_bytes(temp, bytes)?))?;
        } else {
            unchanged(&path, Some(&self.after))?;
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

fn unchanged(path: &Path, expected: Option<&[u8]>) -> Result<()> {
    ensure!(snapshot(path)?.as_deref() == expected, "recipe changed or disappeared");
    Ok(())
}

// Stage the complete write first, so even the output writer's in-place
// fallback can only touch a new file. Check for a competing edit just
// before replacing the name. A new sidecar must not replace anything.
fn replace(path: &Path, expected: Option<&[u8]>, write: impl FnOnce(&Path) -> Result<()>) -> Result<Vec<u8>> {
    let dir = crate::worker::Scratch::new(path.parent().context("missing recipe folder")?)?;
    let temp = dir.0.join("recipe.json");
    write(&temp)?;
    let bytes = fs::read(&temp)?;
    unchanged(path, expected)?;
    if expected.is_some() {
        fs::rename(&temp, path)?;
    } else {
        outfile::place_new(&temp, path)?;
    }
    Ok(bytes)
}

pub(super) fn apply(target: &Target, source: &Source, parts: Parts, panel: &Panel) -> Result<Option<Change>> {
    let path = target.recipe_path()?;
    let before = snapshot(&path)?;
    let mut recipe = before.as_deref().map(parse).transpose()?.unwrap_or_else(Recipe::on_paper);
    // A new file is the next frame of the roll. An old recipe without
    // a development keeps inheriting it unless we must store a base.
    if recipe.develop.is_none() && (before.is_none() || parts.base) {
        recipe.develop = Some(develop_for_open(panel, &target.raw, || None));
    }
    let mut pasted = recipe.clone();
    source.paste(&mut pasted, parts)?;
    // An unedited negative would be metered on open. Even the default
    // paper times are an explicit choice when pasted onto that frame.
    if pasted == recipe && (before.is_some() || !parts.tone) {
        return Ok(None);
    }
    let after = replace(&path, before.as_deref(), |temp| Ok(pasted.save(temp)?))?;
    Ok(Some(Change { target: target.clone(), before, after }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimizan_core::burn::{Light, Stroke};
    use mimizan_core::film::FilmKind;
    use mimizan_core::ingest::WhiteBalance;
    use mimizan_core::mix::Weights;
    use mimizan_core::paper::SplitGrade;
    use mimizan_core::plate::{PlateFilters, PlateSpace};
    use mimizan_core::recipe::{CropRect, Develop, Sharpen};
    use mimizan_core::spot::Spot;
    use mimizan_core::tone::Tone;

    fn apply(raw: &Path, source: &Source, parts: Parts, panel: &Panel) -> Result<Option<Change>> {
        let meta = raw.metadata()?;
        let target = Target { raw: raw.to_owned(), size: meta.len(), modified: meta.modified()? };
        super::apply(&target, source, parts, panel)
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("mimizan-look-{}-{name}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn raw(&self, name: &str) -> PathBuf {
            let raw = self.0.join(name);
            fs::write(&raw, b"negative").unwrap();
            raw
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn source() -> Recipe {
        Recipe {
            curve: Tone::Paper(SplitGrade::new(0.5, -0.25)),
            place: 1.25,
            mix: Some(Weights { r: 0.3, g: 0.6, b: 0.1 }),
            plate: Some(PlateRecipe {
                filters: PlateFilters::Wratten,
                space: PlateSpace::Srgb,
                lamps: [-0.5, 0.2],
            }),
            develop: Some(Develop {
                film: Some(Film { kind: FilmKind::Colour, base: FilmBase::Measured([0.6, 0.4, 0.2]) }),
                ..Default::default()
            }),
            ..Recipe::on_paper()
        }
    }

    #[test]
    fn paste_keeps_the_pictures_own_work_and_undo_restores_the_exact_file() {
        let dir = Folder::new("paste");
        let from = dir.raw("first.raf");
        let raw = dir.raw("second.mimizan.dng");
        let path = dir.0.join("second.mimizan.recipe.json");
        let original = Recipe {
            plate: Some(PlateRecipe {
                filters: PlateFilters::Vivid,
                space: PlateSpace::AdobeRgb,
                lamps: [0.1, 0.2],
            }),
            develop: Some(Develop {
                wb: WhiteBalance::GrayWorld,
                film: Some(Film { kind: FilmKind::Colour, base: FilmBase::Auto }),
                ..Default::default()
            }),
            spots: vec![Spot { adaptive: false, d: 0.005, points: vec![[0.2, 0.1]], ordered: true }],
            burns: vec![Stroke::Card {
                x: 0.1,
                y: 0.5,
                angle: 5.0,
                travel: 0.1,
                feather: 0.2,
                stops: -0.3,
                light: Light::Hard,
            }],
            crop: Some(CropRect { x: 1, y: 2, w: 30, h: 40 }),
            quarter_turns: 2,
            angle: 1.0,
            border_mm: 3.0,
            sharpen: Sharpen::Usm { amount: 0.5 },
            ..Recipe::on_paper()
        };
        let bytes = serde_json::to_vec(&original).unwrap();
        fs::write(&path, &bytes).unwrap();
        source().save(&dir.0.join("first.recipe.json")).unwrap();
        let look = load(&from).unwrap();
        assert!(look.has_base());
        assert_eq!(look.copied_look(), Source::from_recipe(&source()).copied_look());
        let change = apply(&raw, &look, Parts::default(), &Panel::default()).unwrap().unwrap();
        let mut expected = original;
        expected.curve = source().curve;
        expected.place = source().place;
        expected.mix = source().mix;
        expected.plate = Some(PlateRecipe { space: PlateSpace::AdobeRgb, ..source().plate.unwrap() });
        assert_eq!(Recipe::load(&path).unwrap(), expected);
        assert!(apply(&raw, &look, Parts::default(), &Panel::default()).unwrap().is_none());
        assert_eq!(change.raw(), raw);
        change.undo().unwrap();
        assert_eq!(fs::read(path).unwrap(), bytes);
        assert_eq!(fs::read(raw).unwrap(), b"negative");
    }

    #[test]
    fn selective_paste_and_measured_base_require_the_right_process() {
        let look = Source::from_recipe(&source());
        let mut target = source();
        let mut dev = target.develop.unwrap();
        dev.wb = WhiteBalance::GrayWorld;
        dev.film.as_mut().unwrap().base = FilmBase::Auto;
        target.develop = Some(dev);
        target.place = -0.3;
        target.plate.as_mut().unwrap().lamps = [0.4; 2];
        target.plate.as_mut().unwrap().filters = PlateFilters::Camera;
        let mut expected = target.clone();
        let base_only =
            Parts { tone: false, exposure: false, filter: false, lamps: false, base: true, peak: false };
        look.paste(&mut target, base_only).unwrap();
        expected.develop.as_mut().unwrap().film = source().develop.unwrap().film;
        assert_eq!(target, expected);
        let lamps_only = Parts { base: false, lamps: true, ..base_only };
        look.paste(&mut target, lamps_only).unwrap();
        expected.plate.as_mut().unwrap().lamps = source().plate.unwrap().lamps;
        assert_eq!(target, expected);
        let auto = Source::from_recipe(&Recipe { develop: Some(dev), ..Recipe::on_paper() });
        assert!(!auto.has_base());
        assert!(auto.paste(&mut target, base_only).is_err());
        target.develop.as_mut().unwrap().film = Some(Film::default());
        assert!(look.paste(&mut target, base_only).is_err());
        assert!(look.paste(&mut Recipe::on_paper(), base_only).is_err());
    }

    #[test]
    fn a_new_frame_inherits_the_panels_film_and_bands_not_the_sources_development() {
        let dir = Folder::new("roll");
        let raw = dir.raw("one.nef");
        let path = sidecar_of(&raw).unwrap();
        let look = Source::from_recipe(&source());
        let parts = Parts { base: true, ..Default::default() };
        assert!(apply(&raw, &look, parts, &Panel::default()).is_err());
        assert!(!path.exists());
        let panel = Panel {
            own: None,
            film: Some(FilmKind::Colour),
            bands: mimizan_core::dubois::Bands::Default,
            chroma_noise: false,
            distortion: false,
        };
        apply(&raw, &look, parts, &panel).unwrap().unwrap();
        let develop = Recipe::load(&path).unwrap().develop.unwrap();
        assert_eq!(develop.film, source().develop.unwrap().film);
        assert_eq!(develop.bands, panel.bands);
    }

    #[test]
    fn default_paper_times_on_new_film_are_saved_instead_of_re_metered() {
        let dir = Folder::new("default-paper");
        let raw = dir.raw("frame.nef");
        let panel = Panel { film: Some(FilmKind::BlackAndWhite), ..Default::default() };
        let look = Source::from_recipe(&Recipe::on_paper());
        let change = apply(&raw, &look, Parts::default(), &panel).unwrap().unwrap();
        assert!(apply(&raw, &look, Parts::default(), &panel).unwrap().is_none());
        change.undo().unwrap();
        assert!(!sidecar_of(&raw).unwrap().exists());
    }

    #[test]
    fn undo_never_overwrites_an_external_edit_or_recreates_a_missing_recipe() {
        let dir = Folder::new("conflict");
        let raw = dir.raw("one.nef");
        let path = sidecar_of(&raw).unwrap();
        let look = Source::from_recipe(&source());
        assert!(load(&raw).is_err());
        let change = apply(&raw, &look, Parts::default(), &Panel::default()).unwrap().unwrap();
        let mut other = fs::read(&path).unwrap();
        *other.last_mut().unwrap() = b' ';
        fs::write(&path, &other).unwrap();
        assert!(change.undo().is_err());
        assert_eq!(fs::read(&path).unwrap(), other);
        fs::write(&path, &change.after).unwrap();
        change.undo().unwrap();
        assert!(!path.exists());
        Recipe::on_paper().save(&path).unwrap();
        let change = apply(&raw, &look, Parts::default(), &Panel::default()).unwrap().unwrap();
        fs::remove_file(&path).unwrap();
        assert!(change.undo().is_err());
        assert!(!path.exists());
    }

    #[test]
    fn failed_writes_and_racing_edits_leave_the_destination_intact() {
        let dir = Folder::new("race");
        let path = dir.0.join("one.recipe.json");
        fs::write(&path, b"original").unwrap();
        let failed = replace(&path, Some(b"original"), |temp| {
            fs::write(temp, b"partial")?;
            anyhow::bail!("disk full")
        });
        assert!(failed.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        let conflict = replace(&path, Some(b"original"), |temp| {
            fs::write(temp, b"finished")?;
            fs::write(&path, b"external")?;
            Ok(())
        });
        assert!(conflict.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"external");
    }

    #[test]
    fn invalid_or_unsupported_recipes_are_never_replaced() {
        let dir = Folder::new("invalid");
        let raw = dir.raw("one.cr3");
        let path = sidecar_of(&raw).unwrap();
        let look = Source::from_recipe(&source());
        let mut future = serde_json::to_value(source()).unwrap();
        future["mix"]["unknown"] = Value::Bool(true);
        for bytes in [
            b"incomplete".to_vec(),
            serde_json::to_vec(&Recipe { schema: u32::MAX, ..source() }).unwrap(),
            serde_json::to_vec(&Recipe { place: 99.0, ..source() }).unwrap(),
            serde_json::to_vec(&future).unwrap(),
        ] {
            fs::write(&path, &bytes).unwrap();
            assert!(load(&raw).is_err());
            assert!(apply(&raw, &look, Parts::default(), &Panel::default()).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::remove_file(&path).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&raw, &path).unwrap();
            assert!(apply(&raw, &look, Parts::default(), &Panel::default()).is_err());
            assert_eq!(fs::read(&raw).unwrap(), b"negative");
            fs::remove_file(&path).unwrap();
        }
        fs::remove_file(&raw).unwrap();
        assert!(apply(&raw, &look, Parts::default(), &Panel::default()).is_err());
        assert!(!path.exists());
    }
}
