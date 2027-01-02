//! The contact sheet and the individual prints are made from the same
//! edits. Only one negative at a time, never the browser's thumbnails.

use super::{grey_export_memory, recipe_for_window, sheet_px, App};
use crate::browser::ExportFormat;
use crate::edit::Edit;
use crate::fuji::Reading;
use crate::session::{PlateView, Session};
use crate::worker::{self, BayerDemosaic, ExportFile, Panel, Room, Scratch};
use anyhow::{ensure, Context, Result};
use image::{Rgb, RgbImage};
use mimizan_core::calib::LookEncoding;
use mimizan_core::film::{self, FilmKind};
use mimizan_core::kodak::srgb_encode;
use mimizan_core::paper::SplitGrade;
use mimizan_core::plate::{PlateFilters, PlateParams, PlateSpace};
use mimizan_core::print::{self, FileOptions, PrintParams};
use mimizan_core::recipe::Recipe;
use mimizan_core::tone::Tone;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Jpeg,
    Tiff,
    Contact,
}

/// The linked comparison also draws screen textures, but needs the
/// selected full-resolution development for zooming.
#[derive(Clone, Copy)]
pub(super) enum Target {
    Sheet(u32),
    Compare,
    File(Kind, Option<u32>),
}

impl Kind {
    fn extension(self) -> &'static str {
        match self {
            Self::Tiff => ExportFormat::Tiff.extension(),
            Self::Jpeg | Self::Contact => ExportFormat::Jpeg.extension(),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Options {
    pub folder: String,
    pub prefix: String,
    pub kind: Kind,
    pub eight_bit: bool,
    pub long_edge: Option<u32>,
    pub columns: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: "Prints".into(),
            prefix: String::new(),
            kind: Kind::Jpeg,
            eight_bit: false,
            long_edge: None,
            columns: 6,
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Report {
    pub directory: PathBuf,
    pub written: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub errors: Vec<String>,
}

/// A single portable leaf: in particular no Windows drive, device, stream
/// or trailing dot, even when the folder is being prepared on Unix.
fn leaf(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        && !["COM", "LPT"].iter().any(|stem| {
            base.strip_prefix(stem).is_some_and(|n| n.chars().count() == 1 && "123456789¹²³".contains(n))
        })
}

impl Options {
    fn validate(&self, locked: bool) -> Result<()> {
        ensure!(leaf(&self.folder), "choose a single folder name, without a path");
        ensure!(leaf(&format!("{}print", self.prefix)), "choose a prefix without path characters");
        ensure!(self.long_edge != Some(0), "choose a positive long edge");
        if self.kind == Kind::Contact {
            ensure!((1..=12).contains(&self.columns), "choose between 1 and 12 columns");
        }
        let name = self.name("print")?;
        ensure!(!locked || !crate::unlock::is_paid(false, Path::new(&name)), "TIFF export is locked");
        Ok(())
    }

    fn name(&self, stem: &str) -> Result<String> {
        let name = format!("{}{stem}.{}", self.prefix, self.kind.extension());
        ensure!(leaf(&name), "not a valid print name: {name}");
        Ok(name)
    }
}

pub(super) struct Batch {
    directory: PathBuf,
    paths: Vec<PathBuf>,
    options: Options,
    renderer: Renderer,
    grey_as_rgb: bool,
}

#[derive(Clone)]
pub(super) struct Renderer {
    cameras: PathBuf,
    panel: Panel,
    bayer: BayerDemosaic,
    reading: Reading,
    plate: Option<PlateParams>,
    current: Option<(PathBuf, Recipe)>,
}

struct Prepared {
    session: Session,
    edit: Edit,
    plate: Option<PlateView>,
    strips: bool,
}

/// A bad RAW should cost one frame, not end a comparison or a whole roll.
fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|p| Err(anyhow::anyhow!("stopped: {}", worker::panic_message(&p))))
}

impl Batch {
    pub(super) fn new(app: &App, paths: Vec<PathBuf>, options: Options) -> Result<Self> {
        options.validate(app.unlock.locked())?;
        let folder = &app.folder.as_ref().context("open a folder first")?.path;
        ensure!(!paths.is_empty(), "select files to print");
        ensure!(paths.iter().all(|p| p.parent() == Some(folder)), "selection outside the open folder");
        let directory = folder.join(&options.folder);
        ensure!(app.may_write_beside(&directory), "open the folder with write access first");
        Ok(Self { directory, paths, renderer: Renderer::new(app), grey_as_rgb: app.grey_as_rgb, options })
    }

    pub(super) fn run(
        self,
        cancel: &AtomicBool,
        mut progress: impl FnMut(usize, usize, String),
    ) -> Result<Report> {
        let mut report = Report { directory: self.directory.clone(), ..Default::default() };
        let stopped = || cancel.load(Ordering::Relaxed);
        if stopped() {
            report.cancelled = true;
            return Ok(report);
        }
        prepare_directory(&self.directory).with_context(|| self.directory.display().to_string())?;
        let total = self.paths.len();
        let options = &self.options;
        let mut sheet = if options.kind == Kind::Contact {
            let path = self.directory.join(options.name("Contact sheet")?);
            if occupied(&path)? {
                report.skipped = 1;
                progress(total, total, format!("already there: {}", path.display()));
                return Ok(report);
            }
            Some(Contact::new(path, total, options.columns)?)
        } else {
            None
        };
        for (i, source) in self.paths.iter().enumerate() {
            if stopped() {
                break;
            }
            let name = source.file_name().unwrap_or_default().to_string_lossy();
            progress(i, total, name.to_string());
            let result = if let Some(sheet) = &mut sheet {
                self.renderer.preview(source, Target::Sheet(sheet.edge()), cancel).map(|print| {
                    sheet.add(i, &print);
                    true
                })
            } else {
                guarded(|| self.write_one(source, cancel))
            };
            match result {
                Ok(true) if sheet.is_none() => report.written += 1,
                Ok(true) => {}
                _ if stopped() => break,
                Ok(false) => report.skipped += 1,
                Err(e) => {
                    report.failed += 1;
                    report.errors.push(format!("{name}: {e:#}"));
                }
            }
            progress(i + 1, total, name.to_string());
        }
        if let Some(mut sheet) = sheet.filter(|_| !stopped() && report.failed < total) {
            let scratch = Scratch::new(&self.directory)?;
            let print = scratch.0.join("sheet.jpg");
            sheet.write(&self.paths, &print)?;
            if !stopped() {
                if publish(&print, &sheet.path)? {
                    report.written = 1;
                } else {
                    report.skipped = 1;
                }
            }
        }
        report.cancelled = stopped();
        Ok(report)
    }

    fn write_one(&self, source: &Path, cancel: &AtomicBool) -> Result<bool> {
        let stem = source.file_stem().and_then(|s| s.to_str()).context("invalid file name")?;
        let target = self.directory.join(self.options.name(stem)?);
        if occupied(&target)? {
            return Ok(false);
        }
        let kind = self.options.kind;
        let prepared = self.renderer.prepare(source, Target::File(kind, self.options.long_edge), cancel)?;
        let Prepared { session, edit, plate, strips } = prepared;
        let scratch = Scratch::new(&self.directory)?;
        let print = scratch.0.join(format!("print.{}", kind.extension()));
        let file = FileOptions { eight_bit: self.options.eight_bit, rgb: self.grey_as_rgb };
        let out = ExportFile { file, strips, path: &print };
        let status = |line: String| tracing::debug!("{line}");
        match plate {
            Some(p) => worker::export_plate(&session, edit.weights, &p, edit.recipe, out, &status)?,
            None => worker::export(&session, edit.weights, edit.recipe, out, &status)?,
        };
        drop(session);
        Ok(!cancel.load(Ordering::Relaxed) && publish(&print, &target)?)
    }
}

impl Renderer {
    /// A change of defaults can affect the whole roll. A change of the
    /// unsaved edit affects only the former and current open pictures.
    pub(super) fn same_defaults(&self, other: &Self) -> bool {
        self.cameras == other.cameras
            && self.panel.bands == other.panel.bands
            && self.panel.film == other.panel.film
            && self.bayer == other.bayer
            && self.reading == other.reading
            && self.plate == other.plate
    }

    pub(super) fn current_edit(&self) -> Option<&(PathBuf, Recipe)> {
        self.current.as_ref()
    }

    /// Snapshot the current edit, but don't pin the session's planes.
    pub(super) fn new(app: &App) -> Self {
        Self {
            cameras: app.cameras_dir.clone(),
            panel: Panel {
                own: None,
                bands: app.bands_kept,
                film: app.film_kept,
                chroma_noise: app.chroma_noise_kept,
                distortion: app.distortion_kept,
            },
            bayer: BayerDemosaic {
                amaze: app.bayer_amaze,
                rcd: app.bayer_rcd,
                lmmse: app.bayer_lmmse,
                dcb: app.bayer_dcb,
                dht: app.bayer_dht,
            },
            reading: Reading::choose(app.xtrans_markesteijn, app.xtrans_passes, app.xtrans_suppression),
            plate: app.plate_default.then_some(app.plate_last),
            current: app.developed_path().map(|p| (p.to_owned(), app.recipe_for_file())),
        }
    }

    pub(super) fn preview(&self, path: &Path, target: Target, cancel: &AtomicBool) -> Result<RgbImage> {
        let out = guarded(|| {
            let Prepared { session, edit, plate, .. } = self.prepare(path, target, cancel)?;
            ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
            worker::proof(&session, edit.weights, plate.as_ref(), edit.recipe)
        })?;
        ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
        // A sheet (and the texture) has one colour space. Keep each
        // plate's own projection through the print, then convert to sRGB.
        let linear = |v: f64| match out.info.recipe.curve.encoding() {
            LookEncoding::Gamma22 => v.clamp(0.0, 1.0).powf(mimizan_core::zone::GAMMA),
            LookEncoding::None => v,
        };
        let byte = |v| (srgb_encode(v) * 255.0).round() as u8;
        let mut rgb = RgbImage::new(out.plane.width as u32, out.plane.height as u32);
        for (y, row) in rgb.rows_mut().enumerate() {
            ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
            for (x, px) in row.enumerate() {
                let i = y * out.plane.width + x;
                let r = linear(out.plane.data[i]);
                *px = match &out.plate {
                    None => Rgb([byte(r); 3]),
                    Some(p) => {
                        let (g, b) = (linear(p.green.data[i]), linear(p.blue.data[i]));
                        // inv(sRGB → XYZ) × (Adobe RGB → XYZ), D65.
                        let rgb = match p.space {
                            PlateSpace::Srgb => [r, g, b],
                            PlateSpace::AdobeRgb => [r + 0.398356 * (r - g), g, b + 0.042928 * (b - g)],
                        };
                        Rgb(rgb.map(byte))
                    }
                };
            }
        }
        Ok(rgb)
    }

    fn prepare(&self, path: &Path, target: Target, cancel: &AtomicBool) -> Result<Prepared> {
        ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
        let edge = match target {
            Target::Sheet(n) => Some(n),
            Target::Compare => Some(2400),
            Target::File(_, n) => n,
        };
        ensure!(edge != Some(0), "choose a positive long edge");
        let tiff = matches!(target, Target::File(Kind::Tiff, _));
        let sidecar = worker::sidecar_of(path).context("missing file name")?;
        let current = self.current.as_ref().filter(|(p, _)| p == path || crate::fuji::stands_in(p, path));
        let saved = if let Some((_, recipe)) = current {
            Some(recipe.clone())
        } else if occupied(&sidecar)? {
            Some(Recipe::load(&sidecar).with_context(|| sidecar.display().to_string())?)
        } else {
            None
        };
        let develop = match current {
            Some((_, recipe)) => recipe.develop.unwrap_or_default(),
            None => saved
                .as_ref()
                .and_then(|r| r.develop)
                .unwrap_or_else(|| worker::develop_for_open(&self.panel, path, || None)),
        };
        let status = |line: String| tracing::debug!("{line}");
        let reduced = match target {
            Target::Sheet(n) => worker::sheet::open(path, &self.cameras, develop, saved.as_ref(), n, cancel)?,
            _ => None,
        };
        let (mut s, original) = match reduced {
            Some(small) => (small.session, small.original),
            None => {
                ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
                let s = worker::open_saved(path, develop, &self.cameras, self.bayer, self.reading, &status)?;
                let original = s.upright_size();
                (s, original)
            }
        };
        ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
        let mut edit = Edit::new(s.default_weights());
        if let Some(recipe) = saved {
            edit.take_recipe(recipe_for_window(recipe).0);
        } else {
            edit.plate = self.plate;
            meter(&s, &mut edit);
        }
        if s.is_mono() {
            edit.plate = None;
            edit.weights = s.default_weights();
        }
        let film = s.negative.info.film.is_some();
        edit.recipe.curve = edit.recipe.curve.on_film(film);
        if !edit.recipe.spots.is_empty() {
            ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
            let change = s.spot_change(&edit.recipe.spots)?;
            s.lay_spots(edit.recipe.spots.clone(), change)?;
        }
        let plate = if let Some(mut params) = edit.plate {
            if film || (params.filters.needs_matrix() && !s.has_colour_matrix()) {
                params.filters = PlateFilters::Channels;
            }
            Some(PlateView {
                weights: s.plate_weights(&params, s.default_weights())?,
                space: params.space,
                lamps: edit.lamps_rgb(),
            })
        } else {
            None
        };
        // Set the paper and borders from the real print, not the proxy.
        let (ow, oh) = original;
        let (turn, recipe) = edit.recipe.with_turns_applied(1, ow, oh);
        let (ow, oh) = if turn >= 5 { (oh, ow) } else { (ow, oh) };
        let mut params = PrintParams { recipe, ..Default::default() };
        fit_sheet(&mut params, ow, oh, edge);
        edit.recipe.size = params.recipe.size;
        edit.recipe.border_mm = params.recipe.border_mm;
        edit.recipe.black_mm = params.recipe.black_mm;
        let (w, h) = s.upright_size();
        if original != (w, h) {
            scale_proof(&mut edit.recipe, original, (w, h));
            params.recipe = edit.recipe.with_turns_applied(1, w, h).1;
        }
        let (w, h) = if turn >= 5 { (h, w) } else { (w, h) };
        let need = if plate.is_some() {
            print::plate_memory_estimate(w, h, 1, &params)
        } else {
            grey_export_memory(w, h, &params, !s.is_mono())
        };
        let room = Room::read();
        let strips = tiff && (edit.recipe.sheet_needs_strips() || !worker::memory_fits(need, room.free));
        if strips {
            // Even a strip writer holds the mixed planes of the negative.
            let plane = (w as u64).saturating_mul(h as u64).saturating_mul(8);
            let mixes = if plate.is_some() { 3 } else { u64::from(!s.is_mono()) };
            ensure!(room.holds(plane.saturating_mul(mixes)), "not enough memory to mix the negative");
        } else if !tiff {
            let lay = print::layout(w, h, 1, &params);
            ensure!(print::jpeg_holds(lay.out_w, lay.out_h), "print too large for JPEG");
            edit.recipe.validate()?;
            ensure!(
                worker::memory_fits(need, room.free),
                "not enough memory for a {} print",
                print::memory_text(need)
            );
        }
        ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
        Ok(Prepared { session: s, edit, plate, strips })
    }
}

/// Crop coordinates are in the straightened, upright frame *before*
/// quarter turns. Burns already use fractions of the long side.
fn scale_proof(r: &mut Recipe, full: (usize, usize), small: (usize, usize)) {
    use mimizan_core::recipe::{CropRect, PEAK_RADIUS_MIN};
    use mimizan_core::straighten::frame_size;

    if let Some(c) = r.crop {
        let (fw, fh) = frame_size(full.0, full.1, r.angle);
        let (w, h) = frame_size(small.0, small.1, r.angle);
        let c = c.sanitized(fw as u32, fh as u32);
        let x = |n: u32| (n as f64 * w as f64 / fw as f64).round() as u32;
        let y = |n: u32| (n as f64 * h as f64 / fh as f64).round() as u32;
        let mut scaled = CropRect { x: x(c.x), y: y(c.y), w: x(c.w), h: y(c.h) };
        // A single pixel of rounding can turn a square into a portrait
        // and rotate a rectangular sheet. Preserve the crop's direction.
        if scaled.w.cmp(&scaled.h) != c.w.cmp(&c.h) {
            let side = scaled.w.min(scaled.h);
            scaled.w = side.saturating_sub(u32::from(c.w < c.h));
            scaled.h = side.saturating_sub(u32::from(c.h < c.w));
        }
        r.crop = Some(scaled.sanitized(w as u32, h as u32));
    }
    if r.peak.applies() {
        let ratio = small.0.max(small.1) as f64 / full.0.max(full.1) as f64;
        r.peak.radius *= ratio;
        if r.peak.radius < PEAK_RADIUS_MIN {
            r.peak = Default::default();
        }
    }
}

/// The GUI meters an unedited frame of a roll over its middle. A saved
/// print always keeps its own exposures, even ones at the defaults.
fn meter(s: &Session, edit: &mut Edit) {
    let Some(info) = &s.negative.info.film else { return };
    if info.kind == FilmKind::Colour && edit.plate.is_some() {
        if let Some(rgb) = s.separation().and_then(|sep| film::meter_channels(sep, None)) {
            let lamps = film::lamps(&rgb);
            edit.lamps = [lamps[0], lamps[2]];
            edit.recipe.curve = Tone::Paper(SplitGrade::metered(rgb[1].thin, rgb[1].dense));
            return;
        }
    }
    let measured = match s.separation() {
        Some(sep) => film::meter_mix(sep, &edit.weights, None),
        None => film::meter(&s.negative.plane, None),
    };
    if let Some(m) = measured {
        edit.recipe.curve = Tone::Paper(SplitGrade::metered(m.thin, m.dense));
    }
}

/// Limit the *whole* print including paper and black edge. Never enlarge
/// a smaller saved sheet, nor rotate the crop a second time.
fn fit_sheet(p: &mut PrintParams, w: usize, h: usize, edge: Option<u32>) {
    let lay = print::layout(w, h, 1, p);
    let longest = lay.out_w.max(lay.out_h);
    let r = &mut p.recipe;
    if let Some(limit) = edge.filter(|&n| (n as usize) < longest) {
        let scale = f64::from(limit) / longest as f64;
        r.size = Some(sheet_px(lay.out_w as f64 * scale, lay.out_h as f64 * scale, r.dpi));
        r.border_mm *= scale;
        r.black_mm *= scale;
    } else if r.size.is_none() {
        r.size = Some(sheet_px(lay.out_w as f64, lay.out_h as f64, r.dpi));
    }
}

fn occupied(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn prepare_directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            ensure!(path.symlink_metadata()?.is_dir(), "the output must be a folder, not a file or link");
            ensure!(
                path.canonicalize()?.parent() == Some(&path.parent().unwrap().canonicalize()?),
                "the output folder must be inside the open folder"
            );
        }
        result => result?,
    }
    Ok(())
}

/// Link the finished print atomically. On volumes without hard links
/// (notably exFAT), reserve a *new* file; a check followed by rename can
/// replace a print that arrived while the negative was developing.
fn publish(from: &Path, to: &Path) -> io::Result<bool> {
    match fs::hard_link(from, to) {
        Ok(()) => return Ok(true),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(_) => {}
    }
    let mut src = File::open(from)?;
    let mut out = match File::create_new(to) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(e) => return Err(e),
    };
    if let Err(e) = io::copy(&mut src, &mut out).and_then(|_| out.sync_all()) {
        drop(out);
        let _ = fs::remove_file(to);
        return Err(e);
    }
    Ok(true)
}

/// A4 width at 300 dpi. Each row is one strip. Keep its height in
/// proportion to the requested number of columns; long rolls may make
/// a long sheet, but must not allocate an unbounded canvas.
const PAPER: u32 = 2480;
const MARGIN: u32 = 64;
const BAND: u32 = 36;
const CAPTION: u32 = 42;
const GAP: u32 = 18;

struct Contact {
    path: PathBuf,
    image: RgbImage,
    columns: u32,
    pitch: u32,
}

impl Contact {
    fn new(path: PathBuf, total: usize, columns: usize) -> Result<Self> {
        let pitch = (PAPER - 2 * MARGIN) / columns as u32;
        let row = pitch + BAND * 2 + CAPTION;
        let rows = total.div_ceil(columns);
        let height = rows.saturating_mul(row as usize).saturating_add((2 * MARGIN - GAP) as usize);
        let bytes = (height as u64).saturating_mul(u64::from(PAPER) * 3);
        ensure!(
            bytes <= 192 * 1024 * 1024 && Room::read().holds(bytes),
            "contact sheet too large: select fewer frames or use more columns"
        );
        let mut image = RgbImage::from_pixel(PAPER, height as u32, Rgb([255; 3]));
        let right = MARGIN + columns as u32 * pitch;
        for i in 0..rows as u32 {
            let top = MARGIN + i * row;
            let bottom = top + row - GAP;
            for y in top..bottom {
                for x in MARGIN..right {
                    let perforated =
                        (top + 9..top + 27).contains(&y) || (bottom - 27..bottom - 9).contains(&y);
                    if !perforated || !(10..32).contains(&((x - MARGIN) % 42)) {
                        image.put_pixel(x, y, Rgb([12; 3]));
                    }
                }
            }
        }
        Ok(Self { path, image, columns: columns as u32, pitch })
    }

    fn edge(&self) -> u32 {
        self.pitch - GAP
    }

    fn origin(&self, i: usize) -> (u32, u32) {
        let x = MARGIN + i as u32 % self.columns * self.pitch;
        let y = MARGIN + i as u32 / self.columns * (self.pitch + BAND * 2 + CAPTION);
        (x + GAP / 2, y + BAND)
    }

    fn add(&mut self, i: usize, print: &RgbImage) {
        let (x, y) = self.origin(i);
        let x = x + (self.edge() - print.width()) / 2;
        let y = y + (self.edge() - print.height()) / 2;
        image::imageops::replace(&mut self.image, print, x.into(), y.into());
    }

    /// Typeset all names together with the GUI's bundled fonts. The
    /// context belongs to this thread: no UI state or GPU is involved.
    fn captions(&mut self, paths: &[PathBuf]) {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let lines = paths
                .iter()
                .map(|p| {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().replace(['\r', '\n'], " ");
                    ui.painter().layout_no_wrap(name, egui::FontId::monospace(26.0), egui::Color32::WHITE)
                })
                .collect::<Vec<_>>();
            let atlas = ui.fonts(|f| f.image());
            for (i, line) in lines.iter().enumerate() {
                let (x, y) = self.origin(i);
                let mut label = RgbImage::from_pixel(line.size().x.ceil() as u32 + 2, CAPTION, Rgb([12; 3]));
                for row in &line.rows {
                    for glyph in &row.glyphs {
                        let uv = glyph.uv_rect;
                        let pos = glyph.pos + uv.offset;
                        for v in uv.min[1]..uv.max[1] {
                            for u in uv.min[0]..uv.max[0] {
                                let px = pos.x.round() as i32 + i32::from(u - uv.min[0]);
                                let py = pos.y.round() as i32 + i32::from(v - uv.min[1]) + 4;
                                if let Some(pixel) = label.get_pixel_mut_checked(px as u32, py as u32) {
                                    let alpha = atlas[(u as usize, v as usize)].a();
                                    *pixel = Rgb([12 + ((alpha as u16 * 226) / 255) as u8; 3]);
                                }
                            }
                        }
                    }
                }
                let label = if label.width() > self.edge() {
                    image::imageops::thumbnail(&label, self.edge(), CAPTION)
                } else {
                    label
                };
                let x = x + (self.edge() - label.width()) / 2;
                let y = y + self.edge();
                image::imageops::replace(&mut self.image, &label, x.into(), y.into());
            }
        });
        output.textures_delta.clear();
    }

    fn write(&mut self, paths: &[PathBuf], path: &Path) -> Result<()> {
        use image::codecs::jpeg::{JpegEncoder, PixelDensity};
        use image::ImageEncoder;
        use mimizan_core::icc::{rgb_profile, GrayTrc};
        self.captions(paths);
        mimizan_core::outfile::write_whole(path, |sink| {
            let mut encoder = JpegEncoder::new_with_quality(sink, 98);
            encoder.set_pixel_density(PixelDensity::dpi(300));
            encoder
                .set_icc_profile(rgb_profile(PlateSpace::Srgb, GrayTrc::Srgb))
                .map_err(|e| anyhow::anyhow!("JPEG profile: {e}"))?;
            encoder.encode_image(&self.image)?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimizan_core::recipe::{CropRect, Develop};

    fn batch(folder: &Path, kind: Kind) -> Batch {
        let options = Options { kind, prefix: "roll-".into(), long_edge: Some(120), ..Options::default() };
        Batch {
            directory: folder.join(&options.folder),
            paths: vec![folder.join("frame.001.dng")],
            options,
            renderer: Renderer {
                cameras: folder.join("cameras"),
                panel: Panel::default(),
                bayer: BayerDemosaic::OFF,
                reading: Reading::Own,
                plate: None,
                current: None,
            },
            grey_as_rgb: false,
        }
    }

    #[test]
    fn destinations_stay_in_one_folder_and_obey_the_purchase() {
        for bad in ["", "..", " ../", "x/y", r"x\y", "a:b", "a\0", "NUL", "Lpt1.txt", "x.", "x "] {
            assert!(!leaf(bad), "{bad:?}");
        }
        let mut options = Options { folder: "Tirages été".into(), ..Default::default() };
        options.validate(true).unwrap();
        options.kind = Kind::Tiff;
        assert!(options.validate(true).is_err());
        options.validate(false).unwrap();
        options.kind = Kind::Contact;
        options.validate(true).unwrap();
        options.prefix = "../".into();
        assert!(options.validate(false).is_err());
        assert!(Contact::new(PathBuf::new(), usize::MAX, 6).is_err());
    }

    #[test]
    fn an_existing_or_late_print_is_never_replaced() -> Result<()> {
        let dir = Scratch::new(&std::env::temp_dir())?;
        let mut job = batch(&dir.0, Kind::Jpeg);
        prepare_directory(&job.directory)?;
        let target = job.directory.join("roll-frame.001.jpg");
        fs::write(&target, b"first")?;
        job.paths.push(dir.0.join("absent.dng"));
        let cancel = AtomicBool::new(false);
        let report = job.run(&cancel, |done, total, _| {
            assert_eq!(total, 2);
            if done == 1 {
                cancel.store(true, Ordering::Relaxed);
            }
        })?;
        assert_eq!((report.skipped, report.failed, report.cancelled), (1, 0, true));
        let staged = dir.0.join("staged.jpg");
        fs::write(&staged, b"second")?;
        assert!(!publish(&staged, &target)?);
        assert_eq!(fs::read(&target)?, b"first");
        #[cfg(unix)]
        {
            let link = dir.0.join("link");
            std::os::unix::fs::symlink(&report.directory, &link)?;
            assert!(prepare_directory(&link).is_err());
        }
        Ok(())
    }

    #[test]
    fn sheet_prints_filenames_and_perforated_bands() -> Result<()> {
        let dir = Scratch::new(&std::env::temp_dir())?;
        let output = dir.0.join("proof.jpg");
        let mut sheet = Contact::new(output.clone(), 2, 6)?;
        let (x, y) = sheet.origin(0);
        let (x2, y2) = sheet.origin(1);
        assert_eq!((x2 - x, y2), (sheet.pitch, y));
        assert_eq!(sheet.image[(MARGIN + 16, MARGIN + 15)], Rgb([255; 3]));
        assert_eq!(sheet.image[(MARGIN + 36, MARGIN + 15)], Rgb([12; 3]));
        sheet.add(0, &RgbImage::from_pixel(64, 32, Rgb([200, 100, 50])));
        sheet.write(&["Été.001.dng".into(), "B.raf".into()], &output)?;
        let jpeg = image::open(output)?.into_rgb8();
        let centre = (x + sheet.edge() / 2, y + sheet.edge() / 2);
        assert!(jpeg[centre][0] > 180);
        let below = y + sheet.edge();
        assert!((below..below + CAPTION).any(|y| (x..x + sheet.edge()).any(|x| jpeg[(x, y)][0] > 170)));
        Ok(())
    }

    #[test]
    fn raw_sidecar_and_unsaved_edit_feed_real_prints() -> Result<()> {
        let dir = Scratch::new(&std::env::temp_dir())?;
        let mut job = batch(&dir.0, Kind::Jpeg);
        job.grey_as_rgb = true;
        let dng = job.paths[0].clone();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/bayer/pixel/raw/kodim01.dng");
        fs::copy(sample, &dng)?;
        let sidecar = worker::sidecar_of(&dng).unwrap();
        let mut recipe = Recipe::on_paper();
        recipe.crop = Some(CropRect { x: 12, y: 12, w: 300, h: 200 });
        recipe.quarter_turns = 1;
        recipe.develop = Some(Develop { film: Some(film::Film::default()), ..Default::default() });
        recipe.save(&sidecar)?;
        let cancel = AtomicBool::new(false);
        let proof = job.renderer.preview(&dng, Target::Sheet(120), &cancel)?;
        assert!(!job.directory.exists());
        let report = job.run(&cancel, |_, _, _| {})?;
        assert_eq!(report.written, 1, "{:?}", report.errors);
        let jpeg = image::open(report.directory.join("roll-frame.001.jpg"))?.into_rgb8();
        assert_eq!(jpeg.dimensions(), (80, 120));
        assert_eq!(proof.dimensions(), jpeg.dimensions());
        assert!(proof.iter().zip(jpeg.iter()).all(|(x, y)| x.abs_diff(*y) < 5));

        let mut job = batch(&dir.0, Kind::Tiff);
        recipe.quarter_turns = 0;
        job.renderer.current = Some((dng, recipe));
        job.options.eight_bit = true;
        let report = job.run(&cancel, |_, _, _| {})?;
        assert_eq!(report.written, 1, "{:?}", report.errors);
        let tiff = mimizan_core::tiffin::read_gray(&report.directory.join("roll-frame.001.tif"))?;
        assert_eq!((tiff.plane.width, tiff.plane.height, tiff.bits), (120, 80, 8));
        let description: serde_json::Value = serde_json::from_str(&tiff.description.unwrap())?;
        assert!(description["source_description"]["film"].is_object());
        assert_eq!(Recipe::load(&sidecar)?.quarter_turns, 1);
        Ok(())
    }

    fn mean_difference(a: &RgbImage, b: &RgbImage) -> f64 {
        assert_eq!(a.dimensions(), b.dimensions());
        a.iter().zip(b.iter()).map(|(x, y)| f64::from(x.abs_diff(*y))).sum::<f64>() / a.len() as f64
    }

    #[test]
    fn small_prints_use_cells_but_comparison_and_individual_files_do_not() -> Result<()> {
        let dir = Scratch::new(&std::env::temp_dir())?;
        let mut job = batch(&dir.0, Kind::Contact);
        let path = job.paths[0].clone();
        let cancel = AtomicBool::new(false);
        for sensor in ["bayer", "xtrans"] {
            let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../docs/{sensor}/pixel/raw/kodim01.dng"));
            fs::copy(sample, &path)?;
            let renderer = &mut job.renderer;
            let target = Target::Sheet(96);
            let small = renderer.prepare(&path, target, &cancel)?;
            assert!(small.session.is_channels());
            let full = renderer.prepare(&path, Target::Compare, &cancel)?;
            assert!(full.session.width >= 3 * small.session.width);
            let file = Target::File(Kind::Jpeg, Some(96));
            assert_eq!(renderer.prepare(&path, file, &cancel)?.session.size(), full.session.size());
            let proof = renderer.preview(&path, target, &cancel)?;
            let reference = renderer.preview(&path, file, &cancel)?;
            let delta = mean_difference(&proof, &reference);
            assert!(delta < 10., "{sensor} mean error {delta}");
        }
        assert!(job.renderer.preview(&path, Target::Sheet(0), &cancel).is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(job.renderer.preview(&path, Target::Sheet(96), &cancel).is_err());
        assert!(!job.directory.exists());
        assert!(!worker::sidecar_of(&path).unwrap().exists());
        Ok(())
    }

    #[test]
    fn contact_jpeg_places_the_reduced_print_in_its_cell() -> Result<()> {
        let dir = Scratch::new(&std::env::temp_dir())?;
        let mut job = batch(&dir.0, Kind::Contact);
        job.options.columns = 12; // Small enough to bin the 768 px test frame.
        let path = &job.paths[0];
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/bayer/pixel/raw/kodim01.dng"), path)?;
        let sheet = Contact::new(PathBuf::new(), 1, job.options.columns)?;
        let cancel = AtomicBool::new(false);
        let target = Target::Sheet(sheet.edge());
        let proof = job.renderer.preview(path, target, &cancel)?;
        assert_eq!(proof.width(), sheet.edge());
        let name = job.options.name("Contact sheet")?;
        let report = job.run(&cancel, |_, _, _| {})?;
        assert_eq!((report.written, report.failed), (1, 0), "{:?}", report.errors);
        let jpeg = image::open(report.directory.join(name))?.into_rgb8();
        assert_eq!(jpeg.dimensions(), sheet.image.dimensions());
        let (x, y) = sheet.origin(0);
        let y = y + (sheet.edge() - proof.height()) / 2;
        let actual = image::imageops::crop_imm(&jpeg, x, y, proof.width(), proof.height()).to_image();
        assert!(mean_difference(&proof, &actual) < 2.);
        Ok(())
    }

    #[test]
    fn rounding_a_square_or_nearly_square_crop_never_turns_the_paper() {
        let mut r = Recipe::on_paper();
        r.size = Some(sheet_px(374., 250., r.dpi));
        for turns in 0..4 {
            for width in 3002..=3004 {
                r.quarter_turns = turns;
                r.crop = Some(CropRect { x: 200, y: 500, w: width, h: 3003 });
                let mut small = r.clone();
                scale_proof(&mut small, (6000, 4001), (1000, 666));
                let paper = |r: &Recipe, w, h| {
                    let (orientation, recipe) = r.with_turns_applied(1, w, h);
                    let p = PrintParams { recipe, ..Default::default() };
                    let lay = print::layout(w, h, orientation, &p);
                    (lay.out_w, lay.out_h)
                };
                assert_eq!(paper(&r, 6000, 4001), paper(&small, 1000, 666));
            }
        }
    }

    #[test]
    fn reduced_colour_film_keeps_the_full_base_geometry_and_local_edits() -> Result<()> {
        use mimizan_core::burn::{Light, Stroke};
        use mimizan_core::recipe::PlateRecipe;
        let dir = Scratch::new(&std::env::temp_dir())?;
        let mut job = batch(&dir.0, Kind::Contact);
        let path = job.paths[0].clone();
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/bayer/pixel/raw/kodim01.dng"),
            &path,
        )?;
        let sidecar = worker::sidecar_of(&path).unwrap();
        let cancel = AtomicBool::new(false);
        let mut recipe = Recipe::on_paper();
        recipe.develop = Some(Develop {
            film: Some(film::Film { kind: FilmKind::Colour, ..Default::default() }),
            ..Default::default()
        });
        recipe.plate = Some(PlateRecipe {
            space: PlateSpace::Srgb,
            filters: PlateFilters::Channels,
            lamps: [0.3, -0.25],
        });
        recipe.angle = 3.;
        recipe.quarter_turns = 1;
        recipe.border_mm = 2.;
        recipe.black_mm = 0.5;
        recipe.crop = Some(CropRect { x: 61, y: 81, w: 512, h: 256 });
        recipe.burns.push(Stroke::Card {
            x: 0.,
            y: 0.,
            angle: 0.,
            travel: 0.1,
            feather: 0.1,
            stops: 1.,
            light: Light::Both,
        });
        recipe.save(&sidecar)?;
        let renderer = &mut job.renderer;
        let target = Target::Sheet(100);
        let file = Target::File(Kind::Jpeg, Some(100));
        let small = renderer.prepare(&path, target, &cancel)?;
        let full = renderer.prepare(&path, file, &cancel)?;
        assert_eq!(small.session.width * 2, full.session.width);
        assert_eq!(
            small.session.negative.info.film.unwrap().base,
            full.session.negative.info.film.unwrap().base
        );
        assert_eq!(small.edit.recipe.crop.unwrap().w, 256);
        assert_eq!(small.edit.recipe.burns, recipe.burns);
        assert_eq!(small.edit.lamps, [0.3, -0.25]);
        let a = renderer.preview(&path, target, &cancel)?;
        let b = renderer.preview(&path, file, &cancel)?;
        assert_eq!(a.height(), 100);
        let delta = mean_difference(&a, &b);
        assert!(delta < 10., "mean error {delta}");

        let mut edited = recipe.clone();
        edited.place += 1.;
        renderer.current = Some((path.clone(), edited.clone()));
        assert_ne!(a, renderer.preview(&path, target, &cancel)?);
        edited.spots.push(mimizan_core::spot::Spot::stroke(0.018, vec![[0., 0.]], true));
        renderer.current = Some((path.clone(), edited));
        assert_eq!(renderer.preview(&path, target, &cancel)?, renderer.preview(&path, file, &cancel)?);
        assert_eq!(Recipe::load(&sidecar)?, recipe);
        Ok(())
    }

    /// Run with MIMIZAN_PROOF_SAMPLES set to a platform search-path list
    /// of real RAWs. The reference is the old, full development at the
    /// exact same output size, without an intermediate JPEG.
    #[test]
    #[ignore = "requires local photographic samples"]
    fn compare_sheet_paths() -> Result<()> {
        let samples = std::env::var_os("MIMIZAN_PROOF_SAMPLES").context("set MIMIZAN_PROOF_SAMPLES")?;
        let cancel = AtomicBool::new(false);
        let renderer = batch(Path::new("."), Kind::Contact).renderer;
        for path in std::env::split_paths(&samples) {
            for edge in [480, 374] {
                let timed = |target| -> Result<_> {
                    let now = std::time::Instant::now();
                    let rgb = renderer.preview(&path, target, &cancel)?;
                    Ok((rgb, now.elapsed().as_secs_f64()))
                };
                let (small, fast) = timed(Target::Sheet(edge))?;
                let (full, slow) = timed(Target::File(Kind::Jpeg, Some(edge)))?;
                let error = mean_difference(&small, &full);
                eprintln!(
                    "{} {edge}px: {slow:.3}s -> {fast:.3}s, {:.1}x, MAE {error:.2}",
                    path.display(),
                    slow / fast
                );
            }
        }
        Ok(())
    }

    #[test]
    fn a_bad_recipe_does_not_stop_the_roll_or_print_the_wrong_picture() -> Result<()> {
        let dir = Scratch::new(&std::env::temp_dir())?;
        let mut job = batch(&dir.0, Kind::Tiff);
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/bayer/pixel/raw/kodim01.dng");
        fs::copy(&sample, &job.paths[0])?;
        let bad = dir.0.join("bad.dng");
        fs::copy(sample, &bad)?;
        fs::write(worker::sidecar_of(&bad).unwrap(), b"not a recipe")?;
        job.paths.insert(0, bad);
        let report = job.run(&AtomicBool::new(false), |_, _, _| {})?;
        assert_eq!((report.written, report.failed), (1, 1), "{:?}", report.errors);
        assert!(report.errors[0].contains("bad.recipe.json"));
        assert!(!report.directory.join("roll-bad.tif").exists());
        let tiff = mimizan_core::tiffin::read_gray(&report.directory.join("roll-frame.001.tif"))?;
        assert_eq!(tiff.bits, 16);
        Ok(())
    }
}
