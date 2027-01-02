//! Window layout: the contact sheet or the darkroom with its toolbar and
//! stage with three docked windows on it (Negative left, Print right,
//! Enlarger below). Nothing here changes pixels; it only chooses
//! parameters and hands them to the workers.

mod contact;
mod sheet_export;
mod sheet_index;
mod sheet_look;
#[cfg(test)]
mod stability_tests;

use crate::browser::{self, ExportFormat, Folder, Persisted, Ruler, Sort, ThumbJob, ThumbState, Thumbs};
use crate::brush::{self, Brush, Hit, Tool};
use crate::cpu::{CpuMeter, CpuView};
use crate::edit::{Edit, History};
use crate::filter_strip::{self, filter_ink, filter_short, filter_strip, Field};
use crate::histogram::{histogram_widget, raw_histogram_widget};
use crate::lamp_bar::{lamp_bar, Lamp};
use crate::paper_strip::{grade_hint_advance, grade_hint_shows, paper_strip};
use crate::session::{
    detail_step, DetailAsk, Histogram, PlateView, Screen, Session, ViewParams, DETAIL_MARGIN,
};
use crate::toolbar::{self, Chip, Icon};
use crate::unlock::{self, Unlock};
use crate::worker::{
    available_memory, develop_memory, develop_memory_of_size, memory_fits, sidecar_of, Event, Heavy, Job,
    Loupe, LoupeRequest, LoupeResult, Panel, PeakMeasure, PeakPoll, Preview, PreviewRequest, PreviewResult,
    Redevelop, SpotPlan, SpotPoll, SpotRequest, Spotter,
};
use egui::{
    Color32, ColorImage, CursorIcon, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Vec2,
};
use egui_file_dialog::{DialogState, FileDialog, OpeningMode};
use mimizan_core::burn::{self, Light, Stroke};
use mimizan_core::dubois::Bands;
use mimizan_core::film::{self, FilmBase, FilmKind};
use mimizan_core::ingest::WhiteBalance;
use mimizan_core::mix::{ColorFilter, Weights};
use mimizan_core::paper::{self, SplitGrade};
use mimizan_core::plate::{PlateFilters, PlateParams, PlateSpace, PlateWeights};
use mimizan_core::print::{
    memory_estimate, memory_text, peak_print_radius, FileOptions, PrintSize, LAMP_LIMIT,
};
use mimizan_core::recipe::{CropCorner, CropRect, Develop, Recipe, Sharpen, STRIP_SHEET_MAX_PX};
use mimizan_core::resize::ResampleKernel;
use mimizan_core::separate::MaskMode;
use mimizan_core::spot::{self, Spot};
use mimizan_core::straighten;
use mimizan_core::tone::Tone;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

/// Which side of the sheet the user typed. The other follows the picture,
/// unless the sheet is free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SheetSide {
    Width,
    Height,
}

/// Crop constraints. Fixed formats follow the picture's long side until turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaperFormat {
    Free,
    Film645,
    R4x5,
    R5x7,
    R8x10,
    R11x14,
    R16x20,
    R20x24,
    Square,
    /// The open picture's own ratio, read from its pixels.
    Image,
}

impl PaperFormat {
    const FIXED: [Self; 8] = [
        Self::Film645,
        Self::R4x5,
        Self::R5x7,
        Self::R8x10,
        Self::R11x14,
        Self::R16x20,
        Self::R20x24,
        Self::Square,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Film645 => "6×4.5",
            Self::R4x5 => "4×5",
            Self::R5x7 => "5×7",
            Self::R8x10 => "8×10",
            Self::R11x14 => "11×14",
            Self::R16x20 => "16×20",
            Self::R20x24 => "20×24",
            Self::Square => "1:1",
            // The picture's writing is computed from its pixels.
            Self::Image => "1:1",
        }
    }

    /// The same ratio written the other way. A square stays `1:1`.
    fn swapped(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Film645 => "4.5×6",
            Self::R4x5 => "5×4",
            Self::R5x7 => "7×5",
            Self::R8x10 => "10×8",
            Self::R11x14 => "14×11",
            Self::R16x20 => "20×16",
            Self::R20x24 => "24×20",
            Self::Square => "1:1",
            Self::Image => "1:1",
        }
    }

    /// The side the frame is on. A square is always `1:1`.
    fn framed(self, turned: bool) -> &'static str {
        if turned {
            self.swapped()
        } else {
            self.label()
        }
    }

    fn parts(self) -> (u32, u32) {
        match self {
            Self::Film645 => (4, 3),
            Self::R4x5 => (4, 5),
            Self::R5x7 => (5, 7),
            Self::R8x10 => (8, 10),
            Self::R11x14 => (11, 14),
            Self::R16x20 => (16, 20),
            Self::R20x24 => (20, 24),
            Self::Square => (1, 1),
            Self::Image | Self::Free => (1, 1),
        }
    }

    /// Long side of the format along the long side of the image.
    fn oriented(self, img_w: u32, img_h: u32) -> (u32, u32) {
        let (a, b) = self.parts();
        if img_w >= img_h {
            if a >= b {
                (a, b)
            } else {
                (b, a)
            }
        } else if a >= b {
            (b, a)
        } else {
            (a, b)
        }
    }

    /// `turned` swaps the two sides, so a landscape frame can stand portrait.
    /// A fresh free crop starts with the whole picture, like Image.
    fn frame(self, img_w: u32, img_h: u32, turned: bool) -> (u32, u32) {
        let (a, b) = if matches!(self, Self::Image | Self::Free) {
            (img_w.max(1), img_h.max(1))
        } else {
            self.oriented(img_w, img_h)
        };
        if turned && a != b {
            (b, a)
        } else {
            (a, b)
        }
    }

    /// The format closest to a window, and whether that window is turned
    /// against the picture's long side. Formats of one shape (4×5, 8×10
    /// and 16×20) are equally close: the whole picture is then its own
    /// format, `current` stays what it is, and otherwise the first named
    /// format is it.
    fn match_window(img_w: u32, img_h: u32, cw: u32, ch: u32, current: Self) -> (Self, bool) {
        let fit = |f: Self| {
            let (a, b) = f.frame(img_w, img_h, false);
            let (turned, gap) = ratio_turn(a, b, cw, ch);
            (f, turned, gap)
        };
        let fits = Self::FIXED.map(fit);
        let image = fit(Self::Image);
        let least = fits.iter().fold(image.2, |least, f| least.min(f.2));
        let whole = cw == img_w && ch == img_h;
        let closest = || fits.iter().chain([&image]).filter(|f| f.2 == least);
        let (format, turned, _) = if whole && image.2 == least {
            image
        } else if let Some(chosen) = closest().find(|f| f.0 == current) {
            *chosen
        } else {
            closest().next().copied().unwrap_or(image)
        };
        // Recipes store pixels, not the menu choice. Allow one pixel of
        // rounding (or 0.05% on a large scan), but don't snap an arbitrary
        // crop to the nearest paper on the next drag.
        let (a, b) = format.frame(img_w, img_h, turned);
        if current == Self::Free || (least.num > u128::from(a.max(b)) && least.num * 4000 > least.den) {
            (Self::Free, false)
        } else {
            (format, turned)
        }
    }
}

/// How far a window is from a shape: `|cw·b − ch·a| / (cw·b + ch·a)` for
/// the window `cw`×`ch` and the shape `a`:`b`. Zero is the same shape, and
/// the number does not change with the size of either or with which side
/// is called the width, so the gaps to two shapes can be compared.
#[derive(Clone, Copy, Debug)]
struct Gap {
    num: u128,
    den: u128,
}

impl Gap {
    fn new(a: u32, b: u32, cw: u32, ch: u32) -> Self {
        let (x, y) = (u128::from(cw) * u128::from(b), u128::from(ch) * u128::from(a));
        Self { num: x.abs_diff(y), den: (x + y).max(1) }
    }
}

// Fractions are compared cross-multiplied, in whole numbers. The sides are
// pixel counts of a picture in memory, far below the 2³¹ where the product
// would no longer fit.
impl PartialEq for Gap {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Gap {}
impl PartialOrd for Gap {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Gap {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.num * other.den).cmp(&(other.num * self.den))
    }
}

/// Whether `cw`:`ch` sits across `a`:`b`, and how far it is from the
/// closer of the two.
fn ratio_turn(a: u32, b: u32, cw: u32, ch: u32) -> (bool, Gap) {
    let along = Gap::new(a, b, cw, ch);
    let across = Gap::new(b, a, cw, ch);
    if a != b && across < along {
        (true, across)
    } else {
        (false, along)
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

/// A short writing of a picture's ratio, width then height.
/// Exact when the reduced numbers are small, otherwise the nearest pair up to 24.
fn picture_terms(w: u32, h: u32) -> (u32, u32) {
    let w = w.max(1);
    let h = h.max(1);
    let g = gcd(w, h);
    let (rw, rh) = (w / g, h / g);
    if rw <= 24 && rh <= 24 {
        return (rw, rh);
    }
    let mut best_n = 1u32;
    let mut best_d = 1u32;
    let mut best_err = u64::MAX;
    for d in 1..=24 {
        let n = ((u64::from(w) * u64::from(d) + u64::from(h) / 2) / u64::from(h)).clamp(1, 24) as u32;
        let err = (u64::from(w) * u64::from(d)).abs_diff(u64::from(h) * u64::from(n));
        let closer = u128::from(err) * u128::from(best_d) < u128::from(best_err) * u128::from(d);
        if closer {
            best_n = n;
            best_d = d;
            best_err = err;
        }
    }
    let g = gcd(best_n, best_d);
    (best_n / g, best_d / g)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CropHit {
    Move,
    Corner(CropCorner),
    Left,
    Right,
    Top,
    Bottom,
}

/// Which file the save dialog is about to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportKind {
    /// The print: paper, size, border.
    Print,
    /// The linear negative or DNG for another program.
    Linear,
}

/// Why the recipe question is on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Leave {
    Open(PathBuf),
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveChoice {
    Save,
    Discard,
    Cancel,
}

/// A negative is open and its recipe is no longer the one it was opened with.
/// Reset leaves this baseline alone, so the defaults still ask to be saved.
fn recipe_needs_saving(has_negative: bool, current: &Recipe, saved: &Recipe) -> bool {
    has_negative && current != saved
}

/// A recipe read from a file as the window prints it, and what that
/// changed, in words for the log. The sharpening mode is left off: the
/// desktop has no control for it and sharpens with the high-pass, which
/// is kept. A look on the diagonal (the command line's default, and an
/// older recipe's) is put on paper; any other look stays a look, and the
/// Enlarger offers the paper instead of the bar.
fn recipe_for_window(mut r: Recipe) -> (Recipe, Vec<String>) {
    let mut changed = Vec::new();
    match r.sharpen {
        Sharpen::Off => {}
        Sharpen::Usm { amount } => changed.push(format!("its unsharp mask ({amount}) is left off")),
        Sharpen::Deconv { passes, usm_amount } if usm_amount > 0.0 => changed.push(format!(
            "its Richardson–Lucy ({passes} passes) and unsharp mask ({usm_amount}) are left off"
        )),
        Sharpen::Deconv { passes, .. } => {
            changed.push(format!("its Richardson–Lucy ({passes} passes) is left off"))
        }
    }
    r.sharpen = Sharpen::Off;
    if let Tone::Look(l) = &r.curve {
        if mimizan_core::curve::Curve::from_look(l).is_identity() {
            changed.push(format!("its look \"{}\" is put on paper", l.name));
            r.curve = Tone::paper();
        }
    }
    (r, changed)
}

/// The recipe the question on leaving compares with, for a file just
/// opened: what the edit would write beside it (`for_file`), with the
/// sharpening and the tone as the recipe read beside the file has them
/// (`read`). Where the window changed those on reading
/// (`recipe_for_window`) the edit is not the file's recipe: the export
/// is not the print the command line makes of it, and leaving asks
/// whether to save the recipe as the window prints it.
fn baseline_after_open(for_file: Recipe, read: Option<&Recipe>) -> Recipe {
    let mut baseline = for_file;
    if let Some(read) = read {
        baseline.sharpen = read.sharpen;
        baseline.curve = read.curve.clone();
    }
    baseline
}

#[derive(Clone, Copy)]
struct CropDrag {
    hit: CropHit,
    origin: CropRect,
    /// Press position, in the upright picture's pixels.
    start_x: f32,
    start_y: f32,
}

/// What the pointer holds while the burn tool is up.
#[derive(Clone, Debug)]
enum BrushDrag {
    /// The brush is being set: a handle of the tip shown on the stage.
    Handle {
        hit: Hit,
        /// The brush at the press.
        origin: Brush,
        /// Where the tip is shown, normalised.
        centre: (f64, f64),
        /// The press, normalised.
        start: (f64, f64),
    },
    /// The hand painting: the stroke's index in the recipe and the last
    /// point kept of its path, shown-normalised.
    Paint { index: usize, last: (f64, f64) },
    /// The card pushed from the press: the stroke's index and the press.
    Push { index: usize, from: (f64, f64) },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WbChoice {
    AsShot,
    GrayWorld,
    None,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistSource {
    /// The 8-bit view as shown (after placing and the paper).
    View,
    /// The linear mix before the curve, on a gamma-2.2 axis.
    Negative,
    /// The four sensor channels as shot (per 2x2 tile position).
    Raw,
}

/// What the main picture and the print box both render: the exposure,
/// the weights, the turn and the crop. The box's place in the picture
/// is not part of it, so a drag of the crosshair updates the box alone.
#[derive(Clone, PartialEq)]
struct SharedPicture {
    /// `Session::id`.
    session: u64,
    weights: Weights,
    tone: Tone,
    place: f64,
    rotation: u8,
    angle: f64,
    crop: Option<CropRect>,
    plate: Option<PlateView>,
}

/// The sheet painted around the picture on the stage, in texture pixels,
/// with its flat values: the print's black film edge against the picture,
/// and the paper out to the sheet's edge, which is as wide on the left as
/// on the right and as wide above as below, but not the same both ways
/// when the sheet's ratio is not the picture's. Measured against the
/// picture, so the proportion holds at any size and dpi. Zero widths are
/// no sheet.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Rings {
    black_tex: f32,
    /// Picture edge to sheet edge, left and right.
    frame_x_tex: f32,
    /// Picture edge to sheet edge, above and below.
    frame_y_tex: f32,
    white: u8,
    black: u8,
}

/// How far the black edge is painted, in sheet pixels, before the stage
/// cuts it to the sheet. With no white border that is the whole margin:
/// a uniform inset leaves a strip beyond `black_px` on a sheet that is
/// not square, and that strip is black. With a white border it is the
/// asked `black_px`; the strip beyond it stays paper.
fn stage_black_px(border_px: usize, black_px: usize, margin_x: usize, margin_y: usize) -> usize {
    if border_px == 0 && black_px > 0 {
        margin_x.max(margin_y)
    } else {
        black_px
    }
}

impl Rings {
    /// The black edge as painted: cut where it would leave the sheet.
    fn black_shown(&self) -> Vec2 {
        Vec2::new(self.black_tex.min(self.frame_x_tex), self.black_tex.min(self.frame_y_tex))
    }

    fn frame(&self) -> Vec2 {
        Vec2::new(self.frame_x_tex, self.frame_y_tex)
    }
}

/// What is drawn over and around the picture on the stage from the edit:
/// the sheet's rings and the crosshair (the 1:1 box's spot, in picture
/// fractions). Held as one while the picture belongs to the previous file.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct StageDress {
    rings: Rings,
    cross: Option<[f64; 2]>,
}

/// What is kept of a session let go for room: enough for the recipe
/// question and the sidecar's name while the edit is still its edit.
/// That is while its picture stands on the stage as a texture, and after
/// its own development failed and took the picture with it
/// (`released_after_failure`).
#[derive(Clone, Debug, PartialEq)]
struct Released {
    path: PathBuf,
    /// What the session was developed with, as the recipe file carries
    /// it. `None` for a monochrome sensor: its file carries no
    /// development, no mix and no plate. A film negative photographed
    /// with one carries the film, and still no mix and no plate.
    develop: Option<Develop>,
    /// The sensor records luminance only.
    mono: bool,
}

/// The taking filters resolved for one session, one plate choice and one
/// base mix, so the resolution runs when those change, not every frame.
struct PlateResolved {
    session: u64,
    params: PlateParams,
    base: Weights,
    weights: Result<PlateWeights, String>,
}

/// What one print box was asked with: session id, weights, plate, recipe,
/// orientation, point, box side in print pixels.
type LoupeKey = (u64, Weights, Option<PlateView>, Recipe, u16, [f64; 2], usize);

/// Beside what the Mac App Store build writes after its purchase alone.
const LOCKED_MARK: &str = "🔒";

/// The file the Export button writes, as its box names it: the container
/// and, for the TIFF, its depth.
fn file_kind_name(format: ExportFormat, tiff_eight_bit: bool) -> &'static str {
    match (format, tiff_eight_bit) {
        (ExportFormat::Tiff, false) => "TIFF 16 bit",
        (ExportFormat::Tiff, true) => "TIFF 8 bit",
        (ExportFormat::Jpeg, _) => "JPEG",
    }
}

/// The channels a grey sheet is written in, as their box names them.
fn grey_channels_name(as_rgb: bool) -> &'static str {
    if as_rgb {
        "RGB"
    } else {
        "grey"
    }
}

/// The primaries as the window names them.
fn space_name(space: PlateSpace) -> &'static str {
    match space {
        PlateSpace::AdobeRgb => "Adobe RGB",
        PlateSpace::Srgb => "sRGB",
    }
}

/// Whether a development of `need` bytes must have the current session's
/// memory first: it does not fit in `available` with the worker's headroom
/// to spare. `available` is what is free now, with the current session's
/// planes already taken out of it, so the session's own size is not added
/// to `need`. Unknown free memory (0) never releases anything.
fn must_make_room(need: u64, available: u64) -> bool {
    !memory_fits(need, available)
}

/// A sheet of whole pixels at `dpi`, in inches as the recipe holds it.
/// The longest side the sheet fields take, cm: what a recipe may hold.
const SHEET_MAX_CM: f64 = mimizan_core::print::SIZE_MAX_IN * 2.54;

fn sheet_px(bw: f64, bh: f64, dpi: f64) -> PrintSize {
    PrintSize::Physical { width_in: bw / dpi, height_in: bh / dpi }
}

/// The sheet that is a `uw`×`uh` picture plus `frame` pixels of rings on
/// every side, at `dpi`. `layout` gives these pixels back exactly. Absent
/// without a picture or a dpi.
fn sheet_of_pixels_at(uw: usize, uh: usize, frame: usize, dpi: f64) -> Option<PrintSize> {
    if uw == 0 || uh == 0 || dpi <= 0.0 {
        return None;
    }
    Some(sheet_px((uw + 2 * frame) as f64, (uh + 2 * frame) as f64, dpi))
}

/// The sheet whose `side` is `typed` centimetres, to the nearest pixel at
/// `dpi`; the other side follows the picture's proportion, so the sheet
/// is always the crop's shape. Absent without a picture or a dpi.
fn sheet_for_side(uw: usize, uh: usize, dpi: f64, typed_cm: f64, side: SheetSide) -> Option<PrintSize> {
    if uw == 0 || uh == 0 || dpi <= 0.0 {
        return None;
    }
    let typed_px = (typed_cm / 2.54 * dpi).round().max(1.0);
    let (bw, bh) = match side {
        SheetSide::Width => (typed_px, (typed_px * uh as f64 / uw as f64).round().max(1.0)),
        SheetSide::Height => ((typed_px * uw as f64 / uh as f64).round().max(1.0), typed_px),
    };
    Some(sheet_px(bw, bh, dpi))
}

/// The sheet with both sides as typed, centimetres, each to the nearest
/// pixel at `dpi`: a paper size of its own, whatever the picture's
/// proportion. Absent without a dpi.
fn sheet_as_typed(typed_cm: [f64; 2], dpi: f64) -> Option<PrintSize> {
    if dpi <= 0.0 {
        return None;
    }
    let px = |cm: f64| (cm / 2.54 * dpi).round().max(1.0);
    Some(sheet_px(px(typed_cm[0]), px(typed_cm[1]), dpi))
}

/// Whether the black edge lies at the sheet's edge, where a print service
/// trims: there is one, and no white border outside it.
fn black_edge_is_trimmed(border_px: usize, black_px: usize) -> bool {
    black_px > 0 && border_px == 0
}

/// `sheet` in the proportion of a `uw`×`uh` picture, its long side held:
/// the long side goes where the picture's long side is, the short side is
/// that times the picture's ratio. Absent without a picture or a dpi.
fn sheet_following(sheet: PrintSize, uw: usize, uh: usize, dpi: f64) -> Option<PrintSize> {
    let PrintSize::Physical { width_in, height_in } = sheet;
    if uw == 0 || uh == 0 || dpi <= 0.0 {
        return None;
    }
    let long_px = (width_in.max(height_in) * dpi).round().max(1.0);
    let short_px = (long_px * uw.min(uh) as f64 / uw.max(uh) as f64).round().max(1.0);
    let (bw, bh) = if uw >= uh { (long_px, short_px) } else { (short_px, long_px) };
    Some(sheet_px(bw, bh, dpi))
}

/// `sheet` with the pixels it had at `dpi_before` kept at `dpi`: the px
/// ruler's rule when the dpi moves.
fn sheet_keeping_pixels(sheet: PrintSize, dpi_before: f64, dpi: f64) -> PrintSize {
    let (bw, bh) = sheet.pixels(dpi_before);
    sheet_px(bw as f64, bh as f64, dpi)
}

/// Millimetres that are `px` whole pixels at `dpi`; `Recipe::mm_px`
/// rounds them back to `px`.
fn mm_of_pixels(px: usize, dpi: f64) -> f64 {
    px as f64 / dpi * 25.4
}

/// Whether a development that landed is another file than the edit's:
/// the session held, else the one let go for room (`make_room`), else
/// nothing was open. The same file developed again keeps its edit and
/// its history.
fn opened_is_fresh(held: Option<&Path>, released: Option<&Path>, opened: &Path) -> bool {
    held.or(released).is_none_or(|before| before != opened)
}

/// Whether the radius and the amount in the fields stay when the file is
/// developed again. `held`: they are not the measurement's (the user set
/// them, a recipe brought them, or a reset put the defaults back).
/// `at_measured`: they are, all the same, the numbers that were measured.
/// Those follow the new measurement: they were the old pixels' radius.
fn peak_held_after_redevelopment(held: bool, at_measured: bool) -> bool {
    held && !at_measured
}

/// What a peak measurement reads of the development. Sharpening, the peak,
/// the size and the rings are set aside before the render, so they are not
/// here. The tone, the crop, the angle, the burns, the place and the mix
/// are, and the resample of a straighten.
#[derive(Clone, PartialEq)]
struct PeakRead {
    session: u64,
    weights: Weights,
    orientation: u16,
    place: f64,
    curve: Tone,
    resample: ResampleKernel,
    angle: f64,
    crop: Option<CropRect>,
    burns: Vec<Stroke>,
}

/// Whether a reset drops a measurement that has not landed and arms another.
///
/// `running`: one is in flight for the session on the stage. `same`: that
/// one already reads the development the reset leaves. A reset puts the
/// tone, the crop, the angle, the burns, the place and the mix back, so a
/// measurement of the development before it is not the reset print's. A
/// second reset, with nothing changed since, finds the one running already
/// reading that paper and leaves it.
fn peak_rearm_after_reset(running: bool, same: bool) -> bool {
    !running || !same
}

/// What a development that failed leaves of the file let go for it; `job`
/// is the file that development was of. The picture is gone either way.
/// When the job was the file's own (a re-development, or its open sent
/// again), the file stays the edit's: the recipe may hold work that is
/// not saved, and the question on leaving needs the file to write it
/// beside. Another file's open came after that question was answered.
fn released_after_failure(released: Option<Released>, job: Option<&Path>) -> Option<Released> {
    released.filter(|r| job == Some(r.path.as_path()))
}

/// What `open` does with a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenStep {
    /// The file is on the stage already.
    Stay,
    /// The recipe is not saved: the question first.
    Ask,
    Open,
}

/// `released` is the file the edit belongs to while no session is held.
/// Opening that one brings its picture back under the same edit
/// (`opened_is_fresh`), so the recipe goes nowhere and nothing is asked.
fn open_step(held: Option<&Path>, released: Option<&Path>, path: &Path, unsaved: bool) -> OpenStep {
    if held == Some(path) {
        OpenStep::Stay
    } else if released == Some(path) {
        OpenStep::Open
    } else if unsaved {
        OpenStep::Ask
    } else {
        OpenStep::Open
    }
}

/// Another file is on its way: an open was started and its file is not
/// the one on the stage.
fn another_file_on_the_way(busy: bool, opening: Option<&Path>, shown: Option<&Path>) -> bool {
    busy && opening != shown
}

/// What the heavy thread sent, as far as the save question cares.
enum FromHeavy {
    Status,
    Opened,
    Failed,
    Other,
}

fn from_heavy(ev: &Event) -> FromHeavy {
    match ev {
        Event::Status(_) => FromHeavy::Status,
        Event::Opened(_) => FromHeavy::Opened,
        Event::Failed(_) => FromHeavy::Failed,
        Event::Exported { .. } | Event::Refused { .. } => FromHeavy::Other,
    }
}

/// Whether `event` is taken while the save question is up. An open that
/// finished waits, and so does the failure of an open of another file.
/// A status line does not.
fn taken_while_asked(loading_other: bool, event: FromHeavy) -> bool {
    match event {
        FromHeavy::Opened => false,
        FromHeavy::Failed => !loading_other,
        FromHeavy::Status | FromHeavy::Other => true,
    }
}

/// What answering the question does. `saved` is whether Save left the
/// shown file's recipe written: a refused save did not, and the question
/// stays up. The open that finished during the question lands once the
/// question is no longer up, which Save and Don't save and Cancel each do
/// when the answer is finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Answered {
    /// The shown file's recipe was to be written.
    write_shown: bool,
    /// The leave goes on: the window closes, or the file asked for opens.
    proceed: bool,
}

fn answered(choice: SaveChoice, saved: bool) -> Answered {
    match choice {
        SaveChoice::Save => Answered { write_shown: true, proceed: saved },
        SaveChoice::Discard => Answered { write_shown: false, proceed: true },
        SaveChoice::Cancel => Answered { write_shown: false, proceed: false },
    }
}

/// The recipe file Save writes while `on_the_way` has not landed. It is
/// the picture on the stage, not the file that is still opening.
fn shown_recipe(shown: &Path, _on_the_way: &Path) -> Option<PathBuf> {
    sidecar_of(shown)
}

/// What a session was developed with, as its recipe file carries it.
/// `None` for a monochrome sensor: the file is the measurement, there is
/// no balance and no mask to choose. A film negative photographed with
/// one is still a film negative, and its file says so.
fn file_development(s: &Session) -> Option<Develop> {
    (!s.is_mono() || s.develop.film.is_some()).then_some(s.develop)
}

/// A file's name without its folder, for a message.
fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// A file moved out of the way of the one about to be written under its
/// name: `<name>.<suffix>`, or the first of `<name>.<suffix>-2`, `-3`, …
/// that is free. `None` when no file is there.
fn set_aside(path: &Path, suffix: &str) -> std::io::Result<Option<PathBuf>> {
    if !path.is_file() {
        return Ok(None);
    }
    let named = |n: u32| {
        let mut name = path.as_os_str().to_owned();
        let tail = if n == 1 { format!(".{suffix}") } else { format!(".{suffix}-{n}") };
        name.push(tail);
        PathBuf::from(name)
    };
    let aside = (1..=999)
        .map(named)
        .find(|p| !p.exists())
        .ok_or_else(|| std::io::Error::other(format!("no free name to keep the {suffix} recipe under")))?;
    std::fs::rename(path, &aside)?;
    Ok(Some(aside))
}

/// A recipe file that could not be read, moved out of the way of the one
/// about to be written under its name.
fn set_aside_unread(path: &Path) -> std::io::Result<Option<PathBuf>> {
    set_aside(path, "unread")
}

/// What this window last saw in the developed file's recipe file.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    /// No file of that name.
    Absent,
    /// A file was there. The bytes are kept when the file is under a
    /// megabyte, which a recipe is; past that the length and the time
    /// are what is remembered.
    There { len: u64, modified: SystemTime, bytes: Option<Vec<u8>> },
}

/// A megabyte. The bytes of a smaller file are remembered with its length
/// and its time.
const SEEN_BYTES: u64 = 1024 * 1024;

/// The recipe file as it is now, or [`Seen::Absent`] when nothing is there.
fn seen_of(path: &Path) -> Seen {
    let Ok(meta) = std::fs::metadata(path) else {
        return Seen::Absent;
    };
    if !meta.is_file() {
        return Seen::Absent;
    }
    let len = meta.len();
    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let bytes = (len < SEEN_BYTES).then(|| std::fs::read(path).ok()).flatten();
    Seen::There { len, modified, bytes }
}

/// The sidecar is not what was seen. A file that merely went away is not
/// this: the save writes it. When the bytes were kept they decide, so a
/// write that did not move the clock is still seen. The time is the test
/// only for a file too large to keep.
fn sidecar_changed(path: &Path, seen: &Seen) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let Seen::There { len, modified, bytes } = seen else {
        return true;
    };
    if meta.len() != *len {
        return true;
    }
    match bytes {
        Some(seen_bytes) => {
            std::fs::read(path).map(|now| now.as_slice() != seen_bytes.as_slice()).unwrap_or(true)
        }
        None => meta.modified().ok() != Some(*modified),
    }
}

/// What [`store_recipe`] did.
enum Stored {
    /// The recipe is in the file, and `seen` is that file.
    Saved,
    /// Someone else's recipe was kept at this path. Nothing was written,
    /// and `seen` is absent so the next save writes.
    Kept(PathBuf),
}

/// Write `recipe` to `path` when the file is still what `seen` recorded.
/// A file someone else has changed, or one that appeared where none was,
/// is moved aside and not replaced.
fn store_recipe(path: &Path, seen: &mut Seen, recipe: &Recipe) -> mimizan_core::Result<Stored> {
    if sidecar_changed(path, seen) {
        match set_aside(path, "other") {
            Ok(Some(kept)) => {
                *seen = Seen::Absent;
                return Ok(Stored::Kept(kept));
            }
            Ok(None) => {}
            Err(e) => return Err(e.into()),
        }
    }
    recipe.save(path)?;
    *seen = seen_of(path);
    Ok(Stored::Saved)
}

/// The log line when a save finds a recipe someone else has written.
fn changed_by_another(kept: &Path) -> String {
    format!(
        "the recipe beside the file was changed by another program since it was opened. Save again to replace it; it is kept as {}",
        kept.display()
    )
}

/// The same fact, in one sentence, under the question.
fn changed_sentence(kept: &Path) -> String {
    format!(
        "The recipe beside the file was changed by another program since it was opened; Save again to replace it, and it is kept as {}.",
        file_label(kept)
    )
}

/// Bytes a grey export holds at its widest, for the whole negative of
/// `w` by `h` (already turned; the estimate is asked with orientation 1).
/// The estimate leaves out the source plane. A colour file builds that
/// plane for the print and keeps it until the file is written, so
/// `mixes` counts it once. A monochrome sensor is already that plane.
fn grey_export_memory(w: usize, h: usize, params: &mimizan_core::print::PrintParams, mixes: bool) -> u64 {
    let held = memory_estimate(w, h, 1, params);
    if !mixes {
        return held;
    }
    let plane = (w as u64).saturating_mul(h as u64).saturating_mul(8);
    held.saturating_add(plane)
}

/// Bytes the development of the file about to open will hold: from its
/// size when the browser has read it, else the current session's own, the
/// next file being most often from the same camera. Nothing to go by
/// without either.
fn opening_memory(
    target: Option<(usize, usize, bool)>,
    current: Option<u64>,
    bayer_demosaic: bool,
    lmmse: bool,
    dht: bool,
    xtrans_markesteijn: bool,
) -> Option<u64> {
    target
        .map(|(w, h, xtrans)| {
            if xtrans {
                let reading = crate::fuji::Reading::choose(xtrans_markesteijn, 3, 0);
                crate::fuji::reading_memory(w, h, reading)
            } else if bayer_demosaic {
                let develop =
                    mimizan_core::pipeline::develop_memory(w, h, mimizan_core::decode::SensorKind::Rgb);
                develop.saturating_add(bayer_working_bytes(lmmse, dht, w, h))
            } else {
                develop_memory_of_size(w, h)
            }
        })
        .or(current)
}

/// Bytes a Bayer demosaic holds while it works, on top of the
/// development: the working planes of LMMSE and of DHT. The others
/// hold none.
#[cfg(feature = "ports")]
fn bayer_working_bytes(lmmse: bool, dht: bool, w: usize, h: usize) -> u64 {
    if lmmse {
        mimizan_cli::lmmse::working_bytes(w, h)
    } else if dht {
        mimizan_cli::dht::working_bytes(w, h)
    } else {
        0
    }
}

/// A build without the demosaics of others runs none of them.
#[cfg(not(feature = "ports"))]
fn bayer_working_bytes(_lmmse: bool, _dht: bool, _w: usize, _h: usize) -> u64 {
    0
}

/// AMaZE, RCD, LMMSE, DCB and DHT are one choice. A settings file that
/// asks for more than one keeps AMaZE, and otherwise RCD, then LMMSE,
/// then DCB, then DHT.
fn one_bayer_demosaic(
    amaze: bool,
    rcd: bool,
    lmmse: bool,
    dcb: bool,
    dht: bool,
) -> (bool, bool, bool, bool, bool) {
    if amaze {
        (true, false, false, false, false)
    } else if rcd {
        (false, true, false, false, false)
    } else if lmmse {
        (false, false, true, false, false)
    } else if dcb {
        (false, false, false, true, false)
    } else {
        (false, false, false, false, dht)
    }
}

/// The print box has a newer exposure than the picture on screen.
fn tile_must_wait(tile_has_picture: bool, tile_matches_shown: bool) -> bool {
    tile_has_picture && !tile_matches_shown
}

/// The dress to hold while another file takes the edit: the one on the
/// stage now, if a picture is there. A dress already held stays held: the
/// stage still shows the file it was taken from.
/// The capture waits until the histograms are the picture's. Nothing is
/// open, or a stroke is being painted and the last count stands: there is
/// nothing to wait for.
fn histograms_of_the_picture(open: bool, picture: u64, histograms: u64, burn_live: bool) -> bool {
    !open || burn_live || picture == histograms
}

fn dress_to_hold(
    held: Option<StageDress>,
    stage_has_picture: bool,
    now: impl FnOnce() -> StageDress,
) -> Option<StageDress> {
    held.or_else(|| stage_has_picture.then(now))
}

/// The whole desktop state: the open session, the edit and its history,
/// the folder browser, the worker handles and the per-frame UI bookkeeping.
/// `App::new` builds it; `eframe::App::ui` draws one frame.
pub struct App {
    heavy: Heavy,
    preview: Preview,
    thumbs: Thumbs,
    session: Option<Arc<Session>>,
    /// A session let go to make room for the development under way
    /// (`make_room`). The picture stays on screen as its texture, and the
    /// recipe is still its recipe until the result lands; the result
    /// decides whether it was the same file. When the file's own
    /// development fails, the picture goes and this stays: the edit is
    /// still that file's until another one opens.
    released: Option<Released>,
    /// "Apply" was pressed: the re-development starts with the next frame.
    redevelop: Option<Develop>,

    // Folder browser
    /// The window's context, so a folder thread can ask for another frame
    /// when its listing is ready. Cloning it does not keep the window.
    ctx: egui::Context,
    folder: Option<Folder>,
    contact: contact::Sheet,
    folder_generation: u64,
    /// The path last asked for. The bar names it while the listing is on
    /// its way, and an open in it does not ask again. It is not the folder
    /// the settings file stores: that waits until the listing is in.
    folder_asked: Option<PathBuf>,
    /// The folder the settings file may name. The one on screen once a
    /// listing has succeeded, and until then the folder the file already
    /// named. An ask that has not been read does not replace it.
    folder_stored: Option<PathBuf>,
    /// The listing under way. A newer ask replaces it, so the older
    /// result is never read.
    folder_list: Option<std::sync::mpsc::Receiver<browser::Listed>>,
    /// The sort the listing under way was started with. A change while it
    /// reads is applied when the folder arrives.
    listing_sort: Sort,
    /// A file opened while its folder was still being read: the lines
    /// about files that share its recipe are logged when the listing comes.
    shared_recipe_owed: bool,
    sort: Sort,
    /// The quick guide stands in the Negative window in place of the
    /// negative. Without a picture it stands there whatever this says.
    help: bool,
    /// Thumbnails inverted (the film), not the print: one choice per
    /// process, monochrome and plate.
    thumb_negative: bool,
    thumb_negative_plate: bool,
    /// The process: the three-colour plate or the monochrome negative.
    /// With a file open it is the edit's (`edit.plate`); this is what the
    /// next file without a recipe opens in, and what the switch shows
    /// with nothing open.
    plate_default: bool,
    /// Bayer files open through AMaZE. The three channels are computed as
    /// the file opens and the RAW stays the file. Off, the measured separation.
    bayer_amaze: bool,
    /// Bayer files open through RCD, the same way. AMaZE, RCD, LMMSE, DCB
    /// and DHT are one choice: turning one on turns the others off.
    bayer_rcd: bool,
    /// Bayer files open through LMMSE, the same way.
    bayer_lmmse: bool,
    /// Bayer files open through DCB, the same way. Two iterations and
    /// enhance, the measured RawTherapee setting.
    bayer_dcb: bool,
    /// Bayer files open through DHT, the same way.
    bayer_dht: bool,
    /// A Bayer file is the separation. One of the five demosaics turns
    /// this off while it is the reading.
    pixel_sharp: bool,
    /// X-Trans opens through Markesteijn. Off, the program's own demosaic.
    xtrans_markesteijn: bool,
    /// 1 or 3. Remembered with the checkbox.
    xtrans_passes: u8,
    /// False-colour steps, 0 to 5. The 1-pass writes 0.
    xtrans_suppression: u8,
    /// The X-Trans controls have moved and that choice has not been
    /// demosaiced yet. It stays set while the pointer is down and while a
    /// demosaic is running, so a drag, and the clicks during a run, become
    /// one demosaic on the frame both are clear.
    xtrans_pending: bool,
    /// The program's own X-Trans demosaic works on the graphics card
    /// where one answers. Off, on the processor.
    xtrans_card: bool,
    /// Deliberately not persisted. Even after a driver crash the next
    /// launch uses the reference preview until explicitly opted in.
    preview_card: bool,
    preview_backend: Option<String>,
    detail_backend: Option<String>,
    /// The graphics card, or why none answers. The system is asked the
    /// first time the box is on, and not before: a window that never
    /// uses the card never opens it.
    card_answer: Option<Arc<OnceLock<Result<String, String>>>>,
    /// The file on the stage is a DNG this program wrote from an X-Trans RAF.
    /// Set when a file opens, not read again each frame.
    xtrans_ours: bool,
    /// The file on the stage is an X-Trans mosaic. Opening it demosaics
    /// in memory and leaves the file as it is. Set when a file opens.
    xtrans_mosaic: bool,
    /// Moves of the paper strip that changed the grade or the exposure.
    /// The sentence in the strip stays while this is under three.
    grade_moves: u8,
    /// The plate's filters and primaries last chosen, so switching the
    /// process back on returns to them.
    plate_last: PlateParams,
    /// The settings differ from the file. It stays set while the pointer
    /// is down; the frame the pointer is up writes `pending_settings`.
    settings_dirty: bool,
    /// The settings `persist` last marked, in the form the file holds.
    /// A later mark replaces this one, and the file is written once.
    pending_settings: Option<Persisted>,
    /// `gui.json` was there and was not a JSON object, or it could not be
    /// read. This run uses the defaults and does not write the file, so
    /// those bytes are not replaced.
    settings_unread: bool,
    /// Docked windows open: 0 Negative (left), 1 Print (right), 2 Enlarger (bottom).
    panels: [bool; 3],
    /// Open panels that had no rectangle last frame. The toolbar button
    /// stays lit; the panel returns when the window has room again.
    waiting: [bool; 3],
    /// Measured height of the enlarger window (docked at the bottom); the
    /// stage above it is laid out with it.
    enlarger_h: Option<f32>,
    /// RAW counts of the sheet's subfolders, arriving in the background.
    dir_counts: Option<std::sync::mpsc::Receiver<(u64, PathBuf, usize)>>,
    /// Windows volumes for the drive menu. Empty until the thread answers.
    #[cfg(windows)]
    drives: Vec<crate::drives::Volume>,
    /// The volume query under way. None before the first one and after it
    /// has answered.
    #[cfg(windows)]
    drive_scan: Option<std::sync::mpsc::Receiver<Vec<crate::drives::Volume>>>,
    /// When the last answer arrived. Opening the menu asks again once this
    /// is a few seconds old, so a drive plugged in since is there.
    #[cfg(windows)]
    drives_at: Option<std::time::Instant>,
    /// Priority list last sent to the thumbnail worker.
    last_wanted: Vec<PathBuf>,
    /// The folder on screen has not sent its thumbnail list yet. A listing
    /// sets it; sending a list clears it. An empty list is a list, and it
    /// is what stops the previous folder's files.
    listing_unsent: bool,
    /// What the sheet's textures were made for: the plate process, and
    /// inverted.
    thumbnail_look: (bool, bool),
    /// Picture the contact sheet marks OPEN (the one opening or open).
    current_path: Option<PathBuf>,

    busy: Option<String>,
    log: Vec<String>,
    /// Core loads for the negative panel. Sampled only while that section is open.
    cpu: CpuMeter,

    /// The development being edited (weights, recipe, turns) and its
    /// history. The export renders exactly `edit`.
    edit: Edit,
    history: History,
    /// The enlarger's look last taken with C. It is not written anywhere,
    /// and it is gone when the program closes.
    copied_look: Option<(PathBuf, sheet_look::Source)>,
    // Export section
    /// The sheet in the printer as the fields show it, centimetres. The
    /// recipe always has a sheet once a file is open; 1:1 is the sheet
    /// that is the picture's pixels, not a mode of its own.
    sheet_cm: [f64; 2],
    /// What the Print window's lengths are shown and typed in.
    ruler: Ruler,
    /// The file the Export button writes, TIFF or JPEG.
    format: ExportFormat,
    /// The TIFF is written in 8 bits a sample, not 16.
    tiff_eight_bit: bool,
    /// A grey print is written as RGB with three equal channels.
    grey_as_rgb: bool,
    /// The sheet's two sides are typed apart: a paper size of its own,
    /// not the picture's proportion.
    sheet_free: bool,
    /// The export estimate the user was warned about. A second click with
    /// the same estimate goes ahead; a different one warns again.
    export_warned: Option<u64>,
    /// The next print is written in strips: it does not fit in memory,
    /// and the file is a TIFF. A JPEG that does not fit is still refused.
    export_strips: bool,
    /// Memory in the machine, bytes, read once. Zero when unknown.
    ram_total: u64,
    /// Where the loupe looks, as a fraction of the upright picture.
    sharpen_at: Option<[f64; 2]>,
    /// The next click on the picture reads a grey card for the white balance.
    pick_card: bool,
    /// What the last grey card read, shown under the white-balance row.
    card_status: Option<String>,
    /// Radius and amount in the fields are not a measurement's: the user
    /// set them, a recipe brought them, or a reset put the defaults back.
    /// A measurement will not replace those numbers.
    peak_held: bool,
    /// Start one measurement on the next frame. Cleared when it starts.
    peak_arm: bool,
    /// The measurement in flight and the exact print it is reading.
    peak_measure: Option<(PeakRead, PeakMeasure)>,
    /// Radius and amount Peak measured on this negative, in negative pixels.
    /// The fields may have been moved; reset puts these back.
    peak_measured: Option<(f64, f64)>,
    /// The pointer went down on the crosshair, so this gesture moves the spot.
    cross_drag: bool,
    loupe: Loupe,
    loupe_sent: u64,
    loupe_shown: u64,
    /// Last request (session id, weights, plate, recipe, orientation, point,
    /// box side in print pixels), so an unchanged frame does not send another.
    loupe_key: Option<LoupeKey>,
    /// Box side asked for this frame, in print pixels (one screen pixel each).
    loupe_px: usize,
    /// The print window was drawn this frame, so the box is requested after the sliders.
    loupe_open: bool,
    loupe_tex: Option<TextureHandle>,
    loupe_size: [usize; 2],
    /// Exposure last sent to the preview and to the print box, and the one
    /// on screen. The box keeps its pixels until the main picture shows
    /// that exposure. A drag of the crosshair does not change it.
    preview_picture: Option<SharedPicture>,
    loupe_picture: Option<SharedPicture>,
    shown_picture: Option<SharedPicture>,
    /// Preview generation that carries the new main picture.
    picture_gen: u64,
    /// A finished print box kept back until the main picture shows its exposure.
    held_loupe: Option<LoupeResult>,
    /// The dress of the picture still on the stage while the next file's
    /// first preview is on its way. The edit is already that file's, so its
    /// rings would dress the old pixels in the new recipe's border (and
    /// refit them), and its crosshair would jump to the old picture's
    /// centre, for that moment. Taken before the edit changes, let go when
    /// the new picture lands.
    held_dress: Option<StageDress>,

    /// "1:1" button pressed; applied by the preview panel, which knows the fit scale.
    zoom_to_1to1: bool,

    // Development
    wb_choice: WbChoice,
    wb_manual: [f64; 3],
    mask_mode: MaskMode,
    /// The bands a Bayer file is separated with: the default set.
    bands: Bands,
    /// The bands a file that names no development opens with. The
    /// settings carry them over a restart.
    bands_kept: Bands,
    /// Take chroma at the noise floor out of the separation.
    chroma_noise: bool,
    /// The chroma-noise choice last made. A file that names no
    /// development opens with it.
    chroma_noise_kept: bool,
    /// Correct geometric lens distortion. Off until turned on.
    distortion: bool,
    /// The distortion choice last made.
    distortion_kept: bool,
    /// The panel's film: the file is a photographed negative of this
    /// kind, or a picture of the scene.
    film_choice: Option<FilmKind>,
    /// Its clear film: read from the frame, or measured where the
    /// pipette was put down.
    film_base: FilmBase,
    /// The film last developed here. A file that names no development
    /// opens as the next negative of it, until the program closes.
    film_kept: Option<FilmKind>,
    /// The film the edit's two exposures were last set for: a
    /// development that changes it measures the negative again.
    film_shown: Option<FilmKind>,
    /// The pipette is armed for the clear film.
    pick_base: bool,
    /// The plate's taking filters for the current edit, or why there are none.
    plate_resolved: Option<PlateResolved>,

    // Preview
    texture: Option<TextureHandle>,
    tex_size: [usize; 2],
    /// Rotation the shown texture was rendered with.
    tex_rotation: u8,
    /// Fit scale (points per texel) of the last frame, the opening it was
    /// measured in, and an absolute scale the next frame must restore after
    /// the texture changed shape.
    last_fit: Option<f32>,
    last_stage: Option<Rect>,
    keep_scale: Option<f32>,
    /// Sharp window of the zoomed view and its texture. At 1:1, `step` is 1
    /// and every file pixel is here. Below that, `step` is the screen grid.
    detail_texture: Option<TextureHandle>,
    detail_rect: Option<DetailAsk>,
    /// The sessions whose pixels the picture on the stage and the sharp
    /// tile over it are. The picture of a file just opened arrives before
    /// its tile: until that one is there, the tile up is the file before.
    texture_of: Option<u64>,
    detail_of: Option<u64>,
    /// Window the view currently wants (None when the fit preview suffices).
    wanted_detail: Option<DetailAsk>,
    last_detail_request: Option<DetailAsk>,
    /// Fitted-print recipe last sent for the 100% window. `None` is the negative.
    last_inspect: Option<Recipe>,
    generation: u64,
    shown_generation: u64,
    last_view: Option<ViewParams>,
    preview_ms: u128,
    /// How long the last detail window took, ms.
    detail_ms: u128,
    /// Generation of the picture on screen, and of the histograms shown
    /// with it. The capture waits until they are the same request.
    preview_generation: u64,
    hist_generation: u64,
    hist_view: Histogram,
    hist_negative: Histogram,
    /// The plate's three channels, outlines over the print histogram.
    hist_rgb: Option<[[u32; 256]; 3]>,
    hist_source: HistSource,
    hist_log: bool,
    zoom: f32,
    pan: Vec2,
    /// The orange easel is up. The draft is not the picture until Apply.
    crop_open: bool,
    crop_format: PaperFormat,
    /// The paper ratio stands across the picture's long side.
    crop_turned: bool,
    /// Draft window, in file-upright frame pixels (before the user's
    /// turns, after the draft straighten).
    crop_draft: CropRect,
    crop_drag: Option<CropDrag>,
    /// Draft straighten while the easel is up, degrees clockwise. The
    /// view shows its frame; Apply writes it into the recipe with the crop.
    angle_draft: f64,
    /// The straighten mode of the easel: a drag on the picture draws the
    /// line that is to be level or upright, instead of moving the window.
    straighten_on: bool,
    /// The line being drawn, in screen points.
    line_drag: Option<[Pos2; 2]>,
    /// The burn tool is up: the brush is set on the stage, or, locked,
    /// paints strokes into the recipe. The strokes apply at once.
    burn_on: bool,
    /// The brush is locked: a primary drag paints. Open, the tip stands
    /// in the middle of the stage with its handles and nothing in the
    /// picture changes.
    burn_locked: bool,
    /// The one brush, kept with the program's settings.
    brush: Brush,
    /// The brush was set and locked once, on this or an earlier run; a
    /// first use opens it instead.
    brush_set: bool,
    burn_drag: Option<BrushDrag>,
    /// The spotting brush is in the hand: a click takes a speck of dust
    /// off the negative, a drag a hair or a scratch.
    spot_on: bool,
    /// Its diameter in pixels of the negative, kept with the settings.
    spot_px: f64,
    /// The wheel moved the diameter, and the settings have not got it yet.
    spot_px_unsaved: bool,
    /// The spots are shown on the picture, as they are while Alt is held:
    /// a click on one takes it away.
    spot_show: bool,
    /// The path being drawn, in the shown picture's normalised
    /// coordinates. It is a spot of the recipe when the button comes up.
    spot_drag: Option<Vec<[f64; 2]>>,
    spotter: Spotter,
    /// Keep the exact request until we hear back, even on disconnect:
    /// a failure must not be attributed to a more recent stroke.
    spot_sent: Option<(u64, Vec<Spot>)>,
    /// A change worked out and not yet laid on the planes: a thread still
    /// reads them.
    spot_plan: Option<SpotPlan>,
    /// Spots that could not be taken off. They are not asked for again.
    spot_refused: Option<Vec<Spot>>,
    /// An export that waits for the spots, the RAW it is of and the file
    /// to write: the file is written from the negative as the recipe has it.
    export_waiting: Option<(PathBuf, PathBuf)>,
    /// The session's id before and after its spots last changed. A
    /// picture of the old one still on its way is of this file.
    renumbered: Option<(u64, u64)>,
    /// The Print window's content ran past its edge, and the log has it.
    print_overflow_logged: bool,

    dialog: FileDialog,
    /// The save dialog was up when this frame began: the keys of the
    /// frame are the dialog's, the Enter that names the file included.
    dialog_up: bool,
    /// The window was asked to close while an export was being written,
    /// and closes when the file is whole.
    close_waits: bool,
    /// A text field had the keyboard when this frame began, which is
    /// when the last one ended.
    typing: bool,
    /// A list was open when this frame began. The Escape that closes it
    /// is still in the input afterwards and is not the easel's as well.
    list_open: bool,
    /// The folder the Mac sandbox is allowed to read. Held for the whole
    /// time that folder (and its subfolders) stay open.
    #[cfg(target_os = "macos")]
    folder_grant: Option<mimizan_mac::FolderGrant>,
    /// The grant of a picture that is still open after its folder was
    /// replaced. Dropped when that picture is gone.
    #[cfg(target_os = "macos")]
    session_grant: Option<mimizan_mac::FolderGrant>,
    /// The save panel's address, held until that export is written or
    /// given up. One export runs at a time.
    #[cfg(target_os = "macos")]
    save_grant: Option<mimizan_mac::SaveGrant>,
    /// The remembered folder, resolved off the main thread so a missing
    /// volume does not hold the first frame.
    #[cfg(target_os = "macos")]
    restore_rx: Option<std::sync::mpsc::Receiver<Remembered>>,
    /// The folder the settings named, applied when the bookmark resolves
    /// inside it.
    #[cfg(target_os = "macos")]
    restore_within: Option<PathBuf>,
    /// What the open save dialog will write when a name is picked.
    export_kind: ExportKind,
    cameras_dir: PathBuf,
    /// Recipe as opened, as reset, or as last saved next to the RAW.
    recipe_baseline: Recipe,
    /// The recipe file beside the open RAW when it is there and could not
    /// be read, with the reason: one a later version wrote, or one with a
    /// slip in it. Saving sets it aside instead of writing over it.
    unread_recipe: Option<(PathBuf, String)>,
    /// What this window last saw in the developed file's recipe file.
    /// Set when the file is opened and after each save this window makes.
    recipe_seen: Seen,
    /// A recipe someone else wrote, kept aside when a save was refused.
    /// The question stays up and names the file.
    recipe_kept: Option<PathBuf>,
    /// A file change or a close is waiting on the save question.
    pending_leave: Option<Leave>,
    /// An open that finished while the save question was up, or the
    /// failure of an open of another file. Taken on the first frame after
    /// the question is answered, so Save still writes the picture on the stage.
    held_open: Option<Event>,
    /// An export is waiting on the question whether this file, which is
    /// already there, is to be replaced.
    pending_replace: Option<PathBuf>,
    /// The Mac App Store build's one purchase, the TIFF and the negative.
    /// Every other build has nothing behind it and locks nothing.
    unlock: Unlock,
    /// The close question was answered; the window may go.
    close_allowed: bool,

    /// `MIMIZAN_SCREENSHOT=<png>`: capture the window once the first preview
    /// is on screen, then quit. Used for unattended checks and the README.
    screenshot_to: Option<PathBuf>,
    screenshot_state: u8,
}

/// Zoom relative to "fit"; enough for 1:1 on a 100 MP file in a small window.
const MAX_ZOOM: f32 = 40.0;

/// "yellow-green" -> "Yellow-Green".
fn capitalise(s: &str) -> String {
    s.split('-')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("-")
}

/// The texture of a rendered picture: the plate in colour when its bytes
/// are there and fit, else the grey.
fn colour_or_gray(size: [usize; 2], gray: &[u8], rgb: Option<&[u8]>) -> ColorImage {
    match rgb {
        Some(c) if c.len() == size[0].saturating_mul(size[1]).saturating_mul(3) => {
            ColorImage::from_rgb(size, c)
        }
        _ => ColorImage::from_gray(size, gray),
    }
}

/// The program's own resources, not a folder of that name in the place
/// the window happened to be started from.
fn resource_dir(name: &str) -> PathBuf {
    mimizan_core::calib::program_dir(name)
}

impl App {
    /// Start the workers, restore the saved settings and open `initial`
    /// (a file or a folder); without one, show the last folder.
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        // The panels are always dark. Pin the preference as well, so the native
        // title bar follows. A light Windows caption would otherwise stay light.
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let loaded = Persisted::load();
        let mut app = Self::with_settings(&cc.egui_ctx, &loaded.settings, loaded.unread.is_some());
        if let Some(kept) = loaded.unread {
            app.log(format!("the settings could not be read; the bytes are kept in {}", kept.display()));
        }
        match initial {
            Some(p) if p.is_dir() => app.browse_folder(&p),
            Some(p) => app.open(p),
            None => app.open_remembered(&loaded.settings, &cc.egui_ctx),
        }
        app
    }

    fn with_settings(ctx: &egui::Context, persisted: &Persisted, settings_unread: bool) -> Self {
        let cameras_dir = resource_dir("cameras");
        // The demosaics of others are in the downloads and not in a store
        // package. Without them a setting that asks for one is read as
        // off: a Bayer file is the separation, X-Trans the program's own.
        let ported = cfg!(feature = "ports");
        let (bayer_amaze, bayer_rcd, bayer_lmmse, bayer_dcb, bayer_dht) = one_bayer_demosaic(
            ported && persisted.bayer_amaze.unwrap_or(false),
            ported && persisted.bayer_rcd.unwrap_or(false),
            ported && persisted.bayer_lmmse.unwrap_or(false),
            ported && persisted.bayer_dcb.unwrap_or(false),
            ported && persisted.bayer_dht.unwrap_or(false),
        );
        // A Bayer file is the separation. A saved demosaic is the one
        // reading that is not.
        let pixel_sharp = !(bayer_amaze || bayer_rcd || bayer_lmmse || bayer_dcb || bayer_dht);
        // Where the program's own X-Trans demosaic works is one choice for
        // every file this window opens.
        let xtrans_card = persisted.xtrans_card.unwrap_or(false);
        mimizan_cli::xtrans_dng::use_card(xtrans_card);
        Self {
            heavy: Heavy::spawn(ctx.clone()),
            preview: Preview::spawn(ctx.clone()),
            thumbs: Thumbs::spawn(ctx.clone(), cameras_dir.clone()),
            session: None,
            released: None,
            redevelop: None,
            ctx: ctx.clone(),
            folder: None,
            contact: contact::Sheet::default(),
            folder_generation: 0,
            folder_asked: None,
            folder_stored: persisted.folder.clone(),
            folder_list: None,
            listing_sort: persisted.sort,
            shared_recipe_owed: false,
            sort: persisted.sort,
            help: persisted.guide.unwrap_or(true),
            thumb_negative: persisted.thumb_negative.unwrap_or(true),
            thumb_negative_plate: persisted.thumb_negative_plate.unwrap_or(false),
            plate_default: persisted.plate.unwrap_or(false),
            bayer_amaze,
            bayer_rcd,
            bayer_lmmse,
            bayer_dcb,
            bayer_dht,
            pixel_sharp,
            xtrans_markesteijn: ported && persisted.xtrans_markesteijn.unwrap_or(false),
            xtrans_passes: if persisted.xtrans_passes == Some(1) { 1 } else { 3 },
            xtrans_suppression: persisted.xtrans_suppression.unwrap_or(0).min(5),
            xtrans_pending: false,
            xtrans_card,
            preview_card: std::env::var_os("MIMIZAN_SCREENSHOT").is_some()
                && std::env::var("MIMIZAN_SCREENSHOT_PREVIEW_GPU").as_deref() == Ok("1"),
            preview_backend: None,
            detail_backend: None,
            card_answer: None,
            xtrans_ours: false,
            xtrans_mosaic: false,
            grade_moves: persisted.grade_moves,
            plate_last: PlateParams {
                filters: persisted.plate_filters.unwrap_or_default(),
                space: persisted.plate_space.unwrap_or_default(),
            },
            settings_dirty: false,
            pending_settings: None,
            settings_unread,
            panels: persisted.panels.unwrap_or([true; 3]),
            waiting: [false; 3],
            enlarger_h: None,
            dir_counts: None,
            #[cfg(windows)]
            drives: Vec::new(),
            #[cfg(windows)]
            drive_scan: None,
            #[cfg(windows)]
            drives_at: None,
            last_wanted: Vec::new(),
            listing_unsent: false,
            thumbnail_look: (false, false),
            current_path: None,
            busy: None,
            log: Vec::new(),
            cpu: CpuMeter::new(),
            edit: Edit::new(Weights::default()),
            history: History::new(Edit::new(Weights::default())),
            copied_look: None,
            export_warned: None,
            export_strips: false,
            ram_total: {
                let mut sys = sysinfo::System::new();
                sys.refresh_memory();
                sys.total_memory()
            },
            sheet_cm: [30.0, 40.0],
            ruler: persisted.ruler.unwrap_or_default(),
            format: persisted.format.unwrap_or_default(),
            tiff_eight_bit: persisted.tiff_eight_bit.unwrap_or(false),
            grey_as_rgb: persisted.grey_as_rgb.unwrap_or(false),
            sheet_free: persisted.sheet_free.unwrap_or(false),
            sharpen_at: None,
            pick_card: false,
            card_status: None,
            peak_held: false,
            peak_arm: false,
            peak_measure: None,
            peak_measured: None,
            cross_drag: false,
            loupe: Loupe::spawn(ctx.clone()),
            loupe_sent: 0,
            loupe_shown: 0,
            loupe_key: None,
            loupe_px: 0,
            loupe_open: false,
            loupe_tex: None,
            loupe_size: [0, 0],
            preview_picture: None,
            loupe_picture: None,
            shown_picture: None,
            picture_gen: 0,
            held_loupe: None,
            held_dress: None,
            zoom_to_1to1: false,
            wb_choice: WbChoice::AsShot,
            wb_manual: [2.0, 1.0, 1.5],
            mask_mode: Develop::default().mask,
            bands: persisted.bands.unwrap_or_default(),
            bands_kept: persisted.bands.unwrap_or_default(),
            chroma_noise: persisted.chroma_noise.unwrap_or(false),
            chroma_noise_kept: persisted.chroma_noise.unwrap_or(false),
            distortion: persisted.distortion.unwrap_or(false),
            distortion_kept: persisted.distortion.unwrap_or(false),
            film_choice: None,
            film_base: FilmBase::Auto,
            // `MIMIZAN_SCREENSHOT_FILM=bw|colour`: the unattended capture
            // opens its file as a negative of that film.
            film_kept: std::env::var_os("MIMIZAN_SCREENSHOT")
                .and(std::env::var("MIMIZAN_SCREENSHOT_FILM").ok())
                .and_then(|v| FilmKind::parse(&v)),
            film_shown: None,
            pick_base: false,
            plate_resolved: None,
            texture: None,
            tex_size: [0, 0],
            tex_rotation: 0,
            last_fit: None,
            last_stage: None,
            keep_scale: None,
            detail_texture: None,
            detail_rect: None,
            texture_of: None,
            detail_of: None,
            wanted_detail: None,
            last_detail_request: None,
            last_inspect: None,
            generation: 0,
            shown_generation: 0,
            last_view: None,
            preview_ms: 0,
            detail_ms: 0,
            preview_generation: 0,
            hist_generation: 0,
            hist_view: Histogram::empty(),
            hist_negative: Histogram::empty(),
            hist_rgb: None,
            hist_source: HistSource::View,
            hist_log: false,
            zoom: 1.0,
            pan: Vec2::ZERO,
            crop_open: false,
            crop_format: PaperFormat::R8x10,
            crop_turned: false,
            crop_draft: CropRect { x: 0, y: 0, w: 1, h: 1 },
            crop_drag: None,
            angle_draft: 0.0,
            straighten_on: false,
            line_drag: None,
            burn_on: false,
            burn_locked: false,
            brush: persisted.brush.map(Brush::sanitized).unwrap_or_default(),
            brush_set: persisted.brush.is_some(),
            burn_drag: None,
            spot_on: false,
            spot_px: persisted
                .spot_px
                .filter(|px| px.is_finite())
                .map_or(SPOT_PX_DEFAULT, |px| px.clamp(SPOT_PX_MIN, SPOT_PX_MAX)),
            spot_px_unsaved: false,
            spot_show: false,
            spot_drag: None,
            spotter: Spotter::spawn(ctx.clone()),
            spot_sent: None,
            spot_plan: None,
            spot_refused: None,
            export_waiting: None,
            renumbered: None,
            print_overflow_logged: false,
            // A launch from the Store has its working directory in System32.
            // The save dialog always opens on the directory set for this export.
            export_kind: ExportKind::Print,
            dialog: {
                let mut dialog = FileDialog::new();
                dialog.config_mut().opening_mode = OpeningMode::AlwaysInitialDir;
                dialog
            },
            dialog_up: false,
            close_waits: false,
            typing: false,
            list_open: false,
            #[cfg(target_os = "macos")]
            folder_grant: None,
            #[cfg(target_os = "macos")]
            session_grant: None,
            #[cfg(target_os = "macos")]
            save_grant: None,
            #[cfg(target_os = "macos")]
            restore_rx: None,
            #[cfg(target_os = "macos")]
            restore_within: None,
            cameras_dir,
            recipe_baseline: Recipe::on_paper(),
            unread_recipe: None,
            recipe_seen: Seen::Absent,
            recipe_kept: None,
            pending_leave: None,
            held_open: None,
            pending_replace: None,
            unlock: Unlock::new(ctx),
            close_allowed: false,
            screenshot_to: std::env::var_os("MIMIZAN_SCREENSHOT").map(PathBuf::from),
            screenshot_state: 0,
        }
    }

    /// Mark the settings for the file. The file is written on a frame the
    /// pointer is up (`settings_due`), and several marks before that frame
    /// are one write. The file receives this mark, so a field that moves
    /// afterwards without another mark is left as it was. A failure to
    /// write stays silent.
    fn persist(&mut self) {
        self.settings_dirty = true;
        self.pending_settings = Some(Persisted {
            folder: browser::folder_to_store(
                self.folder.as_ref().map(|f| f.path.as_path()),
                self.folder_stored.as_deref(),
            ),
            sort: self.sort,
            thumb_negative: Some(self.thumb_negative),
            thumb_negative_plate: Some(self.thumb_negative_plate),
            panels: Some(self.panels),
            guide: Some(self.help),
            plate: Some(self.plate_default),
            bayer_amaze: Some(self.bayer_amaze),
            bayer_rcd: Some(self.bayer_rcd),
            bayer_lmmse: Some(self.bayer_lmmse),
            bayer_dcb: Some(self.bayer_dcb),
            bayer_dht: Some(self.bayer_dht),
            pixel_sharp: Some(self.pixel_sharp),
            bands: Some(self.bands_kept),
            chroma_noise: Some(self.chroma_noise_kept),
            distortion: Some(self.distortion_kept),
            xtrans_markesteijn: Some(self.xtrans_markesteijn),
            xtrans_passes: Some(self.xtrans_passes),
            xtrans_suppression: Some(self.xtrans_suppression),
            xtrans_card: Some(self.xtrans_card),
            grade_moves: self.grade_moves,
            plate_filters: Some(self.plate_last.filters),
            plate_space: Some(self.plate_last.space),
            ruler: Some(self.ruler),
            format: Some(self.format),
            tiff_eight_bit: Some(self.tiff_eight_bit),
            grey_as_rgb: Some(self.grey_as_rgb),
            sheet_free: Some(self.sheet_free),
            brush: self.brush_set.then_some(self.brush),
            spot_px: Some(self.spot_px),
            folder_bookmark: self.saved_bookmark(),
        });
    }

    /// Write the marked settings on a frame the pointer is up. The frames
    /// `settle_brush` runs ask `settings_due` here. A button held down
    /// leaves the mark until the pointer is up, so those frames are one write.
    /// A file that could not be read is not written: the defaults would
    /// replace the unread bytes.
    fn flush_settings(&mut self, pointer_down: bool) {
        if !settings_due(self.settings_unread, self.settings_dirty, pointer_down) {
            return;
        }
        self.settings_dirty = false;
        if let Some(settings) = self.pending_settings.take() {
            settings.save();
        }
    }

    /// The sandbox grant, when this process is inside one. A Mac build that
    /// is not sandboxed keeps the last path and the pictures folder.
    /// Inside the sandbox the bookmark is resolved on another thread: the
    /// window is up first, and a volume that is not there is not mounted.
    fn open_remembered(&mut self, persisted: &Persisted, ctx: &egui::Context) {
        #[cfg(target_os = "macos")]
        if sandboxed() {
            if let Some(bytes) = persisted.folder_bookmark.clone() {
                self.restore_within = persisted.folder.clone();
                let ctx = ctx.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                let spawned = std::thread::Builder::new().name("folder-restore".into()).spawn(move || {
                    let remembered = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        mimizan_mac::restore(&bytes)
                    })) {
                        Ok(Some(grant)) => Remembered::Opened(grant),
                        Ok(None) => Remembered::Missing,
                        Err(_) => Remembered::Failed,
                    };
                    let _ = tx.send(remembered);
                    ctx.request_repaint();
                });
                if spawned.is_ok() {
                    self.restore_rx = Some(rx);
                } else {
                    self.log("the last folder could not be opened");
                }
            }
            return;
        }
        let _ = ctx;
        let last = persisted.folder.clone().filter(|f| f.is_dir());
        if let Some(f) = last.or_else(start_folder) {
            self.set_folder(&f);
        }
    }

    /// Take the remembered folder when its thread has finished. A folder
    /// the user already opened wins: the late result is dropped. A picture
    /// opened on its own does not, so the remembered folder still arrives.
    fn poll_restore(&mut self) {
        #[cfg(target_os = "macos")]
        {
            let ready = match self.restore_rx.as_ref().map(|rx| rx.try_recv()) {
                Some(Ok(remembered)) => remembered,
                Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => Remembered::Failed,
                _ => return,
            };
            self.restore_rx = None;
            let within = self.restore_within.take();
            if !remembered_folder_applies(self.folder.is_some(), self.folder_grant.is_some()) {
                return;
            }
            match ready {
                Remembered::Opened(grant) => {
                    let root = grant.path().to_path_buf();
                    let open = within.filter(|f| grant_covers(f, &root)).unwrap_or(root);
                    self.install_folder_grant(grant);
                    self.set_folder(&open);
                }
                Remembered::Missing => {
                    self.log("the last folder is not available, so it was not opened");
                }
                Remembered::Failed => {
                    self.log("the last folder could not be opened");
                }
            }
        }
    }

    fn saved_bookmark(&self) -> Option<Vec<u8>> {
        #[cfg(target_os = "macos")]
        {
            self.folder_grant.as_ref().and_then(|g| g.bookmark().map(|b| b.to_vec()))
        }
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// The folder the sandbox grant covers. Absent outside a sandbox, so
    /// every breadcrumb stays a button.
    fn grant_root(&self) -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        if sandboxed() {
            return self.folder_grant.as_ref().map(|g| g.path().to_path_buf());
        }
        None
    }

    /// A folder passed at launch or dropped on either view opens the
    /// contact sheet. Listing the parent of a RAW must not switch views.
    fn browse_folder(&mut self, path: &Path) {
        self.hold_grant(path);
        self.set_folder(path);
        self.enter_sheet();
    }

    /// Keep a dropped or launched folder when the system will bookmark it.
    fn hold_grant(&mut self, path: &Path) {
        #[cfg(target_os = "macos")]
        if let Some(grant) = mimizan_mac::adopt(path) {
            self.install_folder_grant(grant);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = path;
    }

    /// Put `grant` on the open folder. When the picture still sits in the
    /// folder this replaces, that grant stays until the picture is gone.
    #[cfg(target_os = "macos")]
    fn install_folder_grant(&mut self, grant: mimizan_mac::FolderGrant) {
        if let Some(old) = self.folder_grant.take() {
            let (in_old, in_new, name) = {
                let picture = self.developed_path();
                let in_old = picture.is_some_and(|p| grant_covers(p, old.path()));
                let in_new = picture.is_some_and(|p| grant_covers(p, grant.path()));
                let name = picture
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (in_old, in_new, name)
            };
            if keep_grant_for_open_picture(in_old, in_new) {
                self.session_grant = Some(old);
                self.log(format!("{name} keeps its folder open until the picture closes"));
            }
        }
        self.folder_grant = Some(grant);
    }

    /// Drop the parked grant once the picture it covered is gone.
    fn retire_session_grant(&mut self) {
        #[cfg(target_os = "macos")]
        {
            let root = self.session_grant.as_ref().map(|g| g.path().to_path_buf());
            let still =
                root.is_some_and(|root| self.developed_path().is_some_and(|p| grant_covers(p, &root)));
            if !still {
                self.session_grant = None;
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn choose_folder(&mut self) {
        let Some(grant) = mimizan_mac::pick_folder() else { return };
        let path = grant.path().to_path_buf();
        self.install_folder_grant(grant);
        self.set_folder(&path);
    }

    /// The process shown and switched: the edit's with a file open, the
    /// default otherwise.
    fn plate_process(&self) -> bool {
        match &self.session {
            Some(_) => self.edit.plate.is_some(),
            None => self.plate_default,
        }
    }

    /// Switch the process. With a file open the development follows (and
    /// the history records it); the default for the next file follows
    /// always. A monochrome sensor has no plate and stays as it is.
    fn set_process(&mut self, plate: bool) {
        if self.session.as_ref().is_some_and(|s| s.is_mono()) {
            return;
        }
        if let Some(p) = self.edit.plate {
            self.plate_last = p;
        }
        if self.session.is_some() {
            self.edit.plate = plate.then_some(self.plate_last);
        }
        self.plate_default = plate;
        self.persist();
    }

    /// Whether the sheet's frames are inverted in the current process.
    fn thumbnails_inverted(&self) -> bool {
        if self.plate_process() {
            self.thumb_negative_plate
        } else {
            self.thumb_negative
        }
    }

    /// Rebuild thumbnails when the process or inversion changes.
    fn drop_thumbnail_textures(&mut self) {
        if let Some(f) = &mut self.folder {
            for e in &mut f.entries {
                e.texture = None;
            }
        }
    }

    /// Keep the default and the remembered filters in step with the edit,
    /// which undo, redo and a loaded recipe change behind the switch.
    fn follow_process(&mut self) {
        if self.session.as_ref().is_some_and(|s| !s.is_mono()) {
            let plate = self.edit.plate.is_some();
            let mut changed = false;
            if let Some(p) = self.edit.plate.filter(|p| *p != self.plate_last) {
                self.plate_last = p;
                changed = true;
            }
            if plate != self.plate_default {
                self.plate_default = plate;
                changed = true;
            }
            if changed {
                self.persist();
            }
        }
    }

    /// Ask for a folder's RAW files. The bar names the path at once and
    /// the listing arrives on a later frame. The folder on screen stays
    /// until that listing is in, so one that cannot be read does not empty
    /// the sheet. Nothing here reads the disk: a slow folder must not hold
    /// the window.
    fn set_folder(&mut self, path: &Path) {
        self.folder_generation += 1;
        self.folder_asked = Some(path.to_path_buf());
        self.listing_sort = self.sort;
        self.folder_list =
            Some(browser::list(self.folder_generation, path.to_path_buf(), self.sort, self.ctx.clone()));
    }

    /// The listing failed, or the thread ended without an answer. The
    /// folder on screen stays and the settings are not marked.
    fn keep_shown_folder(&mut self) {
        let open = self.folder.as_ref().map(|f| f.path.clone());
        let kept = browser::failed_read(open.as_deref(), self.folder_asked.as_deref());
        if kept.shown != open {
            self.folder = None;
        }
        self.folder_asked = kept.asked;
        if kept.mark {
            self.persist();
        }
    }

    /// Take the listing the folder thread has finished, when it is the
    /// one this window is still waiting for.
    fn take_listing(&mut self) {
        let outcome = {
            let Some(rx) = &self.folder_list else { return };
            match rx.try_recv() {
                Ok(listed) => Some(listed),
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
            }
        };
        self.folder_list = None;
        let Some(listed) = outcome else {
            // The thread ended without an answer, or was never started.
            if let Some(path) = self.folder_asked.clone() {
                self.contact.folder_error(&path);
                self.log(format!("folder {}: could not be read", path.display()));
            }
            self.keep_shown_folder();
            return;
        };
        if !browser::listing_is_current(
            listed.generation,
            self.folder_generation,
            &listed.asked,
            self.folder_asked.as_deref(),
        ) {
            return;
        }
        match listed.result {
            Ok(mut f) => {
                let files = f.entries.len();
                self.log(format!("{}: {} RAW files, {} folders", f.path.display(), files, f.subdirs.len()));
                if self.sort != self.listing_sort {
                    f.resort(self.sort);
                }
                self.dir_counts = (!f.subdirs.is_empty()).then(|| {
                    browser::count_raws(
                        f.generation,
                        f.subdirs.iter().map(|d| d.path.clone()).collect(),
                        self.ctx.clone(),
                    )
                });
                // The priority list belongs to the folder that was on
                // screen. This folder's tiles are a new listing.
                self.last_wanted.clear();
                self.listing_unsent = true;
                self.folder_stored = Some(f.path.clone());
                if let Some(previous) = &mut self.folder {
                    f.inherit_metadata(previous);
                }
                self.contact.new_listing(&f, self.folder.as_ref());
                self.folder = Some(f);
                self.persist();
                if self.shared_recipe_owed {
                    self.log_shared_recipe();
                }
            }
            Err(e) => {
                self.contact.folder_error(&listed.path);
                self.log(format!("folder {}: {e}", listed.path.display()));
                // The unread path is not stored. An open in it asks again:
                // the folder may be readable by then.
                self.keep_shown_folder();
            }
        }
    }

    /// The previous folder may still be on screen when a RAW opens.
    /// Only the listing beside this RAW can settle the warning.
    fn log_shared_recipe(&mut self) {
        let Some(opened) = self.developed_path() else { return };
        let Some(folder) = self.folder.as_ref().filter(|f| opened.parent() == Some(&f.path)) else {
            self.shared_recipe_owed = true;
            return;
        };
        let lines = shared_recipe_lines(opened, folder.entries.iter().map(|e| &e.path));
        self.shared_recipe_owed = false;
        for line in lines {
            self.log(line);
        }
    }

    /// Open the neighbouring picture in folder order (`step` = ±1).
    fn open_neighbour(&mut self, step: isize) {
        if self.busy.is_some() || self.folder_list.is_some() || self.question_open() {
            return;
        }
        let Some(f) = &self.folder else { return };
        if f.entries.is_empty() {
            return;
        }
        let i = self.current_path.as_ref().and_then(|p| f.index_of(p));
        let next = match i {
            Some(i) => i as isize + step,
            None if step > 0 => 0,
            None => f.entries.len() as isize - 1,
        };
        if next < 0 || next >= f.entries.len() as isize {
            return;
        }
        let path = f.entries[next as usize].path.clone();
        self.open(path);
    }

    fn log(&mut self, s: impl Into<String>) {
        let s = s.into();
        tracing::info!("{s}");
        self.log.push(s);
        if self.log.len() > 200 {
            self.log.drain(0..100);
        }
    }

    fn weights(&self) -> Weights {
        self.edit.weights
    }

    fn set_weights(&mut self, w: Weights) {
        // Weights that are no numbers are no mix: the edit keeps its own.
        if !(w.r.is_finite() && w.g.is_finite() && w.b.is_finite()) {
            return;
        }
        let r = w.r.clamp(0.0, 1.0);
        let b = w.b.clamp(0.0, 1.0 - r);
        self.edit.weights = Weights { r, g: 1.0 - r - b, b };
    }

    /// The 90° turns of the picture, clockwise, on top of the file's
    /// orientation: the recipe's.
    fn rotation(&self) -> u8 {
        self.edit.recipe.quarter_turns % 4
    }

    /// Replace the whole development (undo, redo, a loaded recipe) and drop
    /// tool state that pointed into the old one. The edit is taken as it
    /// is, so undo and redo land exactly on the history's entries.
    fn set_edit(&mut self, e: Edit) {
        if e.recipe.quarter_turns != self.edit.recipe.quarter_turns {
            self.keep_scale = None;
        }
        let angle_changed = e.recipe.angle != self.edit.recipe.angle;
        self.edit = e;
        // The draft frame lay in the old angle's frame; the easel is set
        // up again on the recipe as it now stands.
        if self.crop_open && angle_changed {
            self.arm_crop();
        }
        // The stroke under the pointer may be gone from this state.
        self.burn_drag = None;
        self.spot_drag = None;
        // A recipe without a sheet (the defaults, or an older file) meant
        // the picture's pixels with the rings added outside. That file,
        // said as a sheet: the same pixels, the same TIFF.
        if self.edit.recipe.size.is_none() {
            self.edit.recipe.size = self.sheet_of_pixels(self.edit.recipe.frame_px());
        }
        self.show_sheet();
    }

    /// The sheet that is the picture's pixels plus `frame` pixels of rings
    /// on every side, at the recipe's dpi. `layout` gives these pixels
    /// back exactly. Absent until a file is open.
    fn sheet_of_pixels(&self, frame: usize) -> Option<PrintSize> {
        let (uw, uh) = self.picture_size();
        sheet_of_pixels_at(uw, uh, frame, self.edit.recipe.dpi)
    }

    /// 1:1: the sheet is the picture's pixels, no border, no black edge, no
    /// scaling. The start; a length typed from here is a sheet of its
    /// own, and a ring set from here is taken from these pixels.
    fn set_one_to_one(&mut self) {
        self.edit.recipe.border_mm = 0.0;
        self.edit.recipe.black_mm = 0.0;
        if let Some(sheet) = self.sheet_of_pixels(0) {
            self.edit.recipe.size = Some(sheet);
        }
        self.show_sheet();
    }

    /// Whether the file is the picture's pixels with nothing around them.
    fn is_one_to_one(&self) -> bool {
        let Some(l) = self.print_layout() else { return false };
        let (uw, uh) = self.picture_size();
        (l.out_w, l.out_h) == (uw, uh) && (l.image_w, l.image_h) == (uw, uh)
    }

    /// The file's size in centimetres, from the layout the recipe produces:
    /// the sheet, turned the picture's way.
    fn file_cm(&self) -> Option<[f64; 2]> {
        let l = self.print_layout()?;
        let dpi = self.edit.recipe.dpi;
        if dpi <= 0.0 {
            return None;
        }
        Some([l.out_w as f64 / dpi * 2.54, l.out_h as f64 / dpi * 2.54])
    }

    /// Put the file's size in the sheet fields.
    fn show_sheet(&mut self) {
        if let Some(cm) = self.file_cm() {
            self.sheet_cm = cm;
        }
    }

    /// Write the sheet whose `side` is the field the user typed, exactly.
    /// The other side follows the picture's proportion, so the sheet is
    /// the crop's shape; on a free sheet it stays as its field shows it,
    /// and the sheet is that paper. The rings are taken from inside it
    /// and the picture sits centred with paper left over on two sides
    /// where the shapes differ. Then show the sheet the file has: turned
    /// the picture's way, so a side typed across the picture is shown in
    /// the other field.
    fn apply_sheet(&mut self, side: SheetSide) {
        let (uw, uh) = self.picture_size();
        let dpi = self.edit.recipe.dpi;
        let sheet = if self.sheet_free {
            sheet_as_typed(self.sheet_cm, dpi)
        } else {
            let typed = match side {
                SheetSide::Width => self.sheet_cm[0],
                SheetSide::Height => self.sheet_cm[1],
            };
            sheet_for_side(uw, uh, dpi, typed, side)
        };
        // A side that follows the picture can pass what a sheet may be
        // where the typed one does not. Such a sheet is not taken, and
        // the fields go back to the sheet there is.
        if let Some(sheet) = sheet.filter(|s| s.validate().is_ok()) {
            self.edit.recipe.size = Some(sheet);
        }
        self.show_sheet();
    }

    /// The format the Export button writes. The chosen one, except in
    /// the Mac App Store build before its purchase: there it is the JPEG,
    /// and the choice waits for the purchase.
    fn file_format(&self) -> ExportFormat {
        if self.unlock.locked() {
            ExportFormat::Jpeg
        } else {
            self.format
        }
    }

    /// How the sheet goes into its file: the program's settings.
    fn file_options(&self) -> FileOptions {
        FileOptions { eight_bit: self.tiff_eight_bit, rgb: self.grey_as_rgb }
    }

    /// The dpi moved from `dpi_before`. With the px ruler the pixels the
    /// fields show stay and the inches follow; with cm or in the sheet
    /// keeps its size (the recipe holds inches) and the pixels follow.
    /// `rings_before` are the border and the black edge in pixels at the
    /// old dpi.
    fn follow_dpi(&mut self, dpi_before: f64, rings_before: (usize, usize)) {
        let dpi = self.edit.recipe.dpi;
        if dpi <= 0.0 || dpi_before <= 0.0 {
            return;
        }
        if self.ruler == Ruler::Pixels {
            let (border_px, black_px) = rings_before;
            self.edit.recipe.border_mm = mm_of_pixels(border_px, dpi);
            self.edit.recipe.black_mm = mm_of_pixels(black_px, dpi);
            if let Some(sheet) = self.edit.recipe.size {
                self.edit.recipe.size = Some(sheet_keeping_pixels(sheet, dpi_before, dpi));
            }
        }
        self.show_sheet();
    }

    fn undo(&mut self) {
        if let Some(e) = self.history.undo().cloned() {
            self.set_edit(e);
            self.refresh_film();
            self.close_crop();
        }
    }

    fn redo(&mut self) {
        if let Some(e) = self.history.redo().cloned() {
            self.set_edit(e);
            self.refresh_film();
            self.close_crop();
        }
    }

    /// Record the frame's state once the pointer and keyboard let go of the
    /// widgets, so a slider drag is one history step, not sixty.
    fn commit_history(&mut self, ctx: &egui::Context) {
        if ctx.egui_is_using_pointer() || text_edit_focused(ctx) {
            return;
        }
        self.history.commit(&self.edit);
    }

    /// The Development panel set to `d`: what a file was developed with
    /// when it opens. The manual multipliers are shown with green at one,
    /// as the panel keeps them.
    fn show_development(&mut self, d: Develop) {
        self.mask_mode = if self.pixel_sharp { MaskMode::Dubois } else { d.mask };
        self.bands = d.bands;
        self.chroma_noise = d.chroma_noise;
        self.distortion = d.distortion;
        self.film_choice = d.film.map(|f| f.kind);
        self.film_base = d.film.map(|f| f.base).unwrap_or_default();
        self.wb_choice = match d.wb {
            WhiteBalance::AsShot => WbChoice::AsShot,
            WhiteBalance::GrayWorld => WbChoice::GrayWorld,
            WhiteBalance::None => WbChoice::None,
            WhiteBalance::Manual([r, g, b]) => {
                self.wb_manual = [r / g, 1.0, b / g];
                WbChoice::Manual
            }
        };
    }

    /// The development the panel asks for.
    fn develop_params(&self) -> Develop {
        let wb = match self.wb_choice {
            WbChoice::AsShot => WhiteBalance::AsShot,
            WbChoice::GrayWorld => WhiteBalance::GrayWorld,
            WbChoice::None => WhiteBalance::None,
            WbChoice::Manual => WhiteBalance::Manual(self.wb_manual),
        };
        let film = self.film_choice.map(|kind| film::Film { kind, base: self.film_base });
        Develop {
            wb,
            mask: self.mask_mode,
            pixel_sharp: false,
            bands: self.bands,
            film,
            chroma_noise: self.chroma_noise,
            distortion: self.distortion,
        }
        .with_pixel_sharp(self.pixel_sharp)
    }

    /// Read a grey card at `(nx, ny)`, a fraction of the picture on the
    /// stage, and put its balance into the manual white balance. The point
    /// goes back through the crop and the turns to the sensor, where a
    /// 32×32 photosite window is averaged per colour. Apply develops with it.
    fn read_card(&mut self, nx: f64, ny: f64) {
        let Some(s) = self.session.clone() else { return };
        if s.is_mono() {
            self.card_status = Some("a grey card needs a colour sensor".into());
            return;
        }
        let Some(centre) = self.frame_point(&s, nx, ny) else { return };
        let params = mimizan_core::ingest::IngestParams::default();
        match mimizan_core::ingest::card_balance(&s.frame, &params, centre, 16) {
            Ok(r) => {
                self.wb_manual = r.wb;
                self.wb_choice = WbChoice::Manual;
                let [mr, mg, mb] = r.mean;
                let mut status = format!(
                    "card at {}, {} · R {:.3} G {:.3} B {:.3} · {} of {} clipped",
                    centre.0, centre.1, mr, mg, mb, r.clipped, r.total
                );
                if r.clipped > 0 {
                    status.push_str(" · clipped sites left out: a dimmer spot reads truer");
                } else if mg < 0.02 {
                    status.push_str(" · dark: the reading is noisy");
                }
                self.log(format!("grey card: R {:.3} G 1 B {:.3} ({})", r.wb[0], r.wb[2], status));
                self.card_status = Some(status);
            }
            Err(e) => {
                let msg = format!("grey card: {e}");
                self.log(msg.clone());
                self.card_status = Some(msg);
            }
        }
    }

    /// Read the clear film at `(nx, ny)`, a fraction of the picture on
    /// the stage: the rebate, or the gap between two frames. A 32×32
    /// photosite window is averaged per colour, and the panel's film
    /// takes it as its base. Apply develops with it.
    fn read_base(&mut self, nx: f64, ny: f64) {
        let Some(s) = self.session.clone() else { return };
        let Some(centre) = self.frame_point(&s, nx, ny) else { return };
        let params = mimizan_core::ingest::IngestParams::default();
        let status = match film::base_at(&s.frame, &params, centre, 16) {
            Ok(base) => {
                self.film_base = FilmBase::Measured(base);
                format!(
                    "clear film at {}, {} · R {:.3} G {:.3} B {:.3}",
                    centre.0, centre.1, base[0], base[1], base[2]
                )
            }
            Err(e) => format!("clear film: {e}"),
        };
        self.log(status.clone());
        self.card_status = Some(status);
    }

    /// The photosite of the frame under `(nx, ny)`, a fraction of the
    /// picture on the stage. The point goes back through the crop, the
    /// straighten and the turns to the sensor.
    fn frame_point(&self, s: &Session, nx: f64, ny: f64) -> Option<(usize, usize)> {
        // Picture on the stage: the crop window unless the easel is up.
        let (pw, ph) = if self.crop_open { self.export_size() } else { self.picture_size() };
        let (ox, oy) = match (self.crop_open, self.print_recipe().crop) {
            (false, Some(c)) => (c.x as usize, c.y as usize),
            _ => (0, 0),
        };
        if pw == 0 || ph == 0 {
            return None;
        }
        let ux = ox + ((nx * pw as f64) as usize).min(pw - 1);
        let uy = oy + ((ny * ph as f64) as usize).min(ph - 1);
        // Frame point through the straighten to the upright negative, then
        // to the sensor, then to the frame.
        let (sensor_w, sensor_h) = s.size();
        let orientation = self.export_orientation();
        let (tw, th) = if matches!(orientation, 5..=8) { (sensor_h, sensor_w) } else { (sensor_w, sensor_h) };
        let angle = self.view_angle();
        let (ux, uy) = if straighten::turns(angle) {
            let (u, v) = straighten::frame_to_upright(tw, th, angle).apply(ux as f64 + 0.5, uy as f64 + 0.5);
            (
                (u - 0.5).round().clamp(0.0, tw.saturating_sub(1) as f64) as usize,
                (v - 0.5).round().clamp(0.0, th.saturating_sub(1) as f64) as usize,
            )
        } else {
            (ux, uy)
        };
        if self.distortion {
            if let Some(profile) = &s.negative.info.distortion {
                let (u, v) = straighten::orient_map(orientation, sensor_w, sensor_h)
                    .inverse()
                    .unwrap_or(straighten::Affine::IDENTITY)
                    .apply(ux as f64 + 0.5, uy as f64 + 0.5);
                let (sx, sy) = profile.source(u, v, sensor_w, sensor_h);
                let crop = s.negative.info.report.crop;
                return Some((
                    crop.x + (sx - 0.5).round().clamp(0.0, sensor_w.saturating_sub(1) as f64) as usize,
                    crop.y + (sy - 0.5).round().clamp(0.0, sensor_h.saturating_sub(1) as f64) as usize,
                ));
            }
        }
        let spot = crate::session::source_rect(
            orientation,
            sensor_w,
            sensor_h,
            crate::session::DetailRect { x: ux, y: uy, w: 1, h: 1 },
        );
        let crop = s.negative.info.report.crop;
        Some((crop.x + spot.x, crop.y + spot.y))
    }

    /// The paper of the edit lies under the film while the picture on
    /// the stage is a film negative, and under the model's negative
    /// while it is not. The recipe's file does not carry that; the
    /// development does. Runs at the top of every frame.
    fn refresh_film(&mut self) {
        let Some(s) = &self.session else { return };
        let is_film = s.negative.info.film.is_some();
        if let Some(split) = self.edit.recipe.curve.as_paper_mut() {
            if split.film != is_film {
                split.film = is_film;
            }
        }
    }

    /// Set the two exposures the film negative on the stage measures
    /// for (`film::meter`): its densest place at the paper's first tone,
    /// its thinnest at the near-black. The reading is taken in the crop
    /// when there is one, as an analyser's probe is laid in the picture,
    /// and in the middle of the frame when there is none. A colour
    /// negative's plate is read frame by frame: the pair is green's, and
    /// the lamps lay red and blue on it. A place to start from, as any
    /// pair is.
    fn meter_film(&mut self) {
        let Some(s) = self.session.clone() else { return };
        let Some(info) = s.negative.info.film.clone() else { return };
        // The crop of the recipe, also while the easel shows the whole
        // negative.
        let window = crate::session::crop_window(
            &s,
            &ViewParams { crop: self.edit.recipe.crop, ..self.view_params() },
        );
        let channels = (self.edit.plate.is_some() && info.kind == FilmKind::Colour)
            .then(|| s.separation().and_then(|sep| film::meter_channels(sep, window)))
            .flatten();
        let split = match &channels {
            Some(rgb) => Some(SplitGrade::metered(rgb[1].thin, rgb[1].dense)),
            None => match s.separation() {
                Some(sep) => film::meter_mix(sep, &self.weights(), window),
                None => film::meter(&s.negative.plane, window),
            }
            .map(|m| SplitGrade::metered(m.thin, m.dense)),
        };
        let place = if window.is_some() { "the crop" } else { "the middle of the frame" };
        let Some(split) = split else {
            self.log(format!("film: no light came through {place}, nothing to measure"));
            return;
        };
        let mut line = format!(
            "film measured in {place}: grade {}, soft {:+.2} hard {:+.2}",
            paper::grade_label(split.curve().grade()),
            split.soft,
            split.hard
        );
        if let Some(rgb) = &channels {
            let lamps = film::lamps(rgb);
            self.edit.lamps = [lamps[0], lamps[2]];
            line.push_str(&format!(", lamps R {:+.2} B {:+.2}", lamps[0], lamps[2]));
        }
        self.log(line);
        self.edit.recipe.curve = Tone::Paper(split);
        self.edit.recipe.place = 0.0;
    }

    fn view_params(&self) -> ViewParams {
        let r = &self.edit.recipe;
        ViewParams {
            weights: self.weights(),
            tone: r.curve.clone(),
            place: r.place,
            rotation: self.rotation(),
            angle: self.view_angle(),
            // While the easel is up the whole negative is shown.
            crop: if self.crop_open { None } else { r.crop },
            burns: r.burns.clone(),
            burn_live: matches!(self.burn_drag, Some(BrushDrag::Paint { .. } | BrushDrag::Push { .. })),
            plate: self.plate_view(),
            distortion: self.distortion,
        }
    }

    /// Resolve the plate's taking filters for the current session, choice
    /// and base mix, once per change. Runs at the top of every frame.
    fn refresh_plate(&mut self) {
        let (Some(s), Some(params)) = (self.session.clone(), self.edit.plate) else {
            self.plate_resolved = None;
            return;
        };
        if s.is_mono() {
            self.plate_resolved = None;
            return;
        }
        // The emulsion behind the Wratten glass is the file's, not the mix.
        let base = s.default_weights();
        let same = self
            .plate_resolved
            .as_ref()
            .is_some_and(|r| r.session == s.id && r.params == params && r.base == base);
        if same {
            return;
        }
        // A set built on the matrix would log a warning on every resolution
        // of a file without one; the panel says so instead, and the
        // channels are taken.
        let mut asked = params;
        if asked.filters.needs_matrix() && !s.has_colour_matrix() {
            asked.filters = PlateFilters::Channels;
        }
        // A film negative's plate is its three layers (`film.rs`).
        if s.negative.info.film.is_some() {
            asked.filters = PlateFilters::Channels;
        }
        let weights = s.plate_weights(&asked, base).map_err(|e| e.to_string());
        if let Err(e) = &weights {
            self.log(format!("plate: {e}"));
        }
        self.plate_resolved = Some(PlateResolved { session: s.id, params, base, weights });
    }

    /// The plate the view, the box and the export render, when it is on
    /// and its filters resolved.
    fn plate_view(&self) -> Option<PlateView> {
        let params = self.edit.plate?;
        let r = self.plate_resolved.as_ref()?;
        let weights = r.weights.as_ref().ok()?;
        Some(PlateView { weights: *weights, space: params.space, lamps: self.edit.lamps_rgb() })
    }

    /// What the screen shows the print's values as: the samples of the
    /// file the print would be written to. The picture comes from the
    /// worker so; the paper strip and the print's rings are painted here.
    fn screen(&self) -> Screen {
        Screen::of(&self.edit.recipe.curve, self.plate_view().as_ref())
    }

    /// The orientation of the picture on the stage: the file's plus the
    /// recipe's 90° turns. The print box, the measurement and the linear
    /// export apply it with `print_recipe`; the print export hands the
    /// turns to the core as the recipe's number.
    fn export_orientation(&self) -> u16 {
        let base = self.session.as_ref().map(|s| s.negative.orientation).unwrap_or(1);
        mimizan_core::print::rotated(base, self.rotation())
    }

    /// The straighten the stage shows: the draft while the easel is up,
    /// the recipe's otherwise.
    fn view_angle(&self) -> f64 {
        if self.crop_open {
            self.angle_draft
        } else {
            self.edit.recipe.angle
        }
    }

    /// The picture after the straighten by `angle`: the frame of the
    /// file-upright negative, before the user's turns. The whole negative
    /// at zero.
    fn frame_at(&self, angle: f64) -> (u32, u32) {
        let Some(s) = &self.session else { return (0, 0) };
        let (w, h) = s.frame_size(angle);
        (w as u32, h as u32)
    }

    /// The frame at `angle`, upright, after the user's turns.
    fn export_size_at(&self, angle: f64) -> (usize, usize) {
        let (w, h) = self.frame_at(angle);
        let (w, h) = (w as usize, h as usize);
        if self.rotation() % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Size of the whole picture on the stage, upright, after the user's
    /// turns: the frame at the view's straighten.
    fn export_size(&self) -> (usize, usize) {
        self.export_size_at(self.view_angle())
    }

    /// File-upright frame at the view's straighten, before the user's turns.
    fn file_size(&self) -> (u32, u32) {
        self.frame_at(self.view_angle())
    }

    /// The recipe the print box uses. While the easel is up the box is the
    /// whole negative, which is what the view shows.
    fn loupe_recipe(&self) -> Recipe {
        let mut recipe = self.print_recipe();
        if self.crop_open {
            recipe.crop = None;
            recipe.angle = self.angle_draft;
        }
        recipe
    }

    /// The recipe on the current upright picture: its 90° turns carried
    /// out, so its window and its burns are turned with the picture and it
    /// has no turn left (`export_orientation` has them). The window is
    /// clamped to the picture (a sidecar from another file may be larger).
    /// What the stage, the print box and the measurements work on; the
    /// export takes the edit's recipe and lets the core do the same.
    fn print_recipe(&self) -> Recipe {
        let (w, h) = self.session.as_ref().map(|s| s.upright_size()).unwrap_or((0, 0));
        let (_, mut recipe) = self.edit.recipe.with_turns_applied(1, w, h);
        let mut develop = recipe.develop.unwrap_or_default();
        develop.distortion = self.distortion;
        recipe.develop = Some(develop);
        if let Some(c) = recipe.crop {
            let (uw, uh) = self.export_size_at(recipe.angle);
            recipe.crop = Some(c.sanitized(uw as u32, uh as u32));
        }
        recipe
    }

    /// The window the print is made from (upright, after the user's turns).
    fn picture_size(&self) -> (usize, usize) {
        let (w, h) = self.export_size_at(self.edit.recipe.angle);
        match self.print_recipe().crop {
            Some(c) => (c.w as usize, c.h as usize),
            None => (w, h),
        }
    }

    /// The print box's layout: the whole negative while the easel is up.
    fn loupe_layout(&self) -> Option<mimizan_core::print::Layout> {
        // `layout` takes the whole negative and applies the recipe's
        // straighten itself; the frame is not handed in twice.
        let (w, h) = self.export_size_at(0.0);
        if w == 0 || h == 0 {
            return None;
        }
        let params = mimizan_core::print::PrintParams { recipe: self.loupe_recipe(), ..Default::default() };
        Some(mimizan_core::print::layout(w, h, 1, &params))
    }

    /// Output size of the print TIFF (after size step and border).
    fn print_layout(&self) -> Option<mimizan_core::print::Layout> {
        // The whole negative: `layout` applies the straighten and the crop.
        let (w, h) = self.export_size_at(0.0);
        if w == 0 || h == 0 {
            return None;
        }
        let params = mimizan_core::print::PrintParams { recipe: self.print_recipe(), ..Default::default() };
        // Already upright: orientation 1.
        Some(mimizan_core::print::layout(w, h, 1, &params))
    }

    /// The rings the edit asks for around the texture on the stage. Flat
    /// values, painted under the picture, not rendered into it. The open
    /// crop is not a sheet. Only meaningful while the texture is this
    /// session's picture: `held_dress` covers the moment it is not.
    fn rings(&self) -> Rings {
        let [tw, _] = self.tex_size;
        if self.crop_open || tw == 0 {
            return Rings::default();
        }
        let Some(l) = self.print_layout() else { return Rings::default() };
        let scale = tw as f32 / l.image_w.max(1) as f32;
        let tone = self.edit.recipe.curve.compile();
        // The paper round the picture is the picture's paper: the same
        // screen value for the same print value.
        let screen = self.screen();
        Rings {
            black_tex: stage_black_px(l.border_px, l.black_px, l.picture_x, l.picture_y) as f32 * scale,
            frame_x_tex: l.picture_x as f32 * scale,
            frame_y_tex: l.picture_y as f32 * scale,
            white: screen.byte(tone.white()),
            black: screen.byte(tone.clear_film()),
        }
    }

    /// The dress the edit asks for: its rings and its crosshair.
    fn dress(&self) -> StageDress {
        // The loupe starts right over the hand's exposure handle. It
        // must not take the press from the handle or from a paint stroke.
        let cross = if self.burn_on { None } else { self.sharpen_at };
        StageDress { rings: self.rings(), cross }
    }

    /// The dress to paint now: the held one while the stage still shows
    /// the previous file, otherwise the edit's.
    fn stage_dress(&self) -> StageDress {
        self.held_dress.unwrap_or_else(|| self.dress())
    }

    /// Whether the texture on the stage is this session's picture: no
    /// dress is held over a previous file's pixels, and the preview that
    /// was shown last came from this session.
    fn stage_shows_session(&self) -> bool {
        let Some(s) = &self.session else { return false };
        self.held_dress.is_none() && self.shown_picture.as_ref().is_some_and(|p| p.session == s.id)
    }

    /// Another file is about to take the edit while this one's picture
    /// stays on the stage: keep its dress until the new picture lands. A
    /// third file opened before that keeps the dress already held; the
    /// edit's would belong to the second.
    fn hold_dress(&mut self) {
        self.held_dress = dress_to_hold(self.held_dress, self.texture.is_some(), || self.dress());
    }

    /// Pixel size the 100% view addresses. A centimetre size addresses the
    /// fitted print; otherwise the negative (the crop, when one is committed).
    fn inspect_size(&self) -> (usize, usize) {
        if self.crop_open {
            return self.export_size();
        }
        if let Some(lay) = self.print_layout() {
            return (lay.image_w, lay.image_h);
        }
        self.picture_size()
    }

    /// The print recipe when 100% is a window of the fitted picture.
    /// `None` keeps 100% on the negative's own pixels.
    fn inspect_recipe(&self) -> Option<Recipe> {
        if self.session.is_none() || self.crop_open {
            return None;
        }
        let recipe = self.print_recipe();
        recipe.size?;
        let (nw, nh) = self.picture_size();
        let lay = self.print_layout()?;
        if lay.image_w == nw && lay.image_h == nh {
            None
        } else {
            Some(recipe)
        }
    }

    fn close_crop(&mut self) {
        self.crop_open = false;
        self.crop_drag = None;
        self.line_drag = None;
        self.straighten_on = false;
    }

    /// Crop on: the whole frame at the recipe's straighten, with the
    /// committed window or a fresh 8×10.
    fn arm_crop(&mut self) {
        self.angle_draft = self.edit.recipe.angle;
        let (fw, fh) = self.frame_at(self.angle_draft);
        if fw == 0 || fh == 0 {
            return;
        }
        self.line_drag = None;
        // The easel shows the whole frame; the brushes work on the window.
        self.close_burn();
        self.close_spot();
        if let Some(c) = self.edit.recipe.crop {
            let c = c.sanitized(fw, fh);
            let (format, turned) = PaperFormat::match_window(fw, fh, c.w, c.h, self.crop_format);
            self.crop_format = format;
            self.crop_turned = turned;
            self.crop_draft = c;
        } else {
            let (a, b) = self.crop_format.frame(fw, fh, self.crop_turned);
            self.crop_draft = CropRect::inscribed(fw, fh, a, b);
        }
        self.crop_open = true;
        self.crop_drag = None;
        self.cross_drag = false;
        self.sharpen_at = Some([0.5, 0.5]);
        self.loupe_key = None;
        self.loupe_tex = None;
    }

    fn reinscribe(&mut self) {
        let (fw, fh) = self.file_size();
        if fw == 0 || fh == 0 {
            return;
        }
        let (a, b) = self.crop_format.frame(fw, fh, self.crop_turned);
        self.crop_draft = CropRect::inscribed(fw, fh, a, b);
        self.crop_drag = None;
    }

    /// Apply: the straighten and the window go into the recipe together,
    /// one step of the history.
    fn apply_crop(&mut self) {
        let (fw, fh) = self.file_size();
        if fw == 0 || fh == 0 {
            return;
        }
        let was_one_to_one = self.is_one_to_one();
        self.edit.recipe.angle = self.angle_draft;
        self.edit.recipe.crop = Some(self.crop_draft.sanitized(fw, fh));
        self.close_crop();
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.sharpen_at = Some([0.5, 0.5]);
        self.loupe_key = None;
        self.loupe_tex = None;
        self.cross_drag = false;
        // A new window is a new picture, and the sheet takes its
        // proportion. No sheet set yet (1:1 lit): the window's pixels,
        // still 1:1. A sheet set: its long side stays, the short side
        // follows the crop. A free sheet is the paper and stays; the new
        // picture is fitted into it.
        if was_one_to_one {
            self.set_one_to_one();
        } else if self.sheet_free {
            self.show_sheet();
        } else {
            self.sheet_follows_crop();
        }
    }

    /// The sheet in the crop's proportion, its long side held: the long
    /// side goes where the picture's long side is, the short side is that
    /// times the picture's ratio.
    fn sheet_follows_crop(&mut self) {
        let (uw, uh) = self.picture_size();
        let Some(sheet) = self.edit.recipe.size else { return };
        if let Some(followed) = sheet_following(sheet, uw, uh, self.edit.recipe.dpi) {
            self.edit.recipe.size = Some(followed);
        }
        self.show_sheet();
    }

    /// A new draft straighten. The frame changes with it, and the draft
    /// window follows: the same place and share of the frame, its format
    /// kept. Whole frame stays whole frame.
    fn set_draft_angle(&mut self, angle: f64) {
        if !self.crop_open {
            return;
        }
        let angle = if angle.is_finite() {
            ((angle * 100.0).round() / 100.0).clamp(-straighten::ANGLE_LIMIT, straighten::ANGLE_LIMIT)
        } else {
            0.0
        };
        let old = self.file_size();
        self.angle_draft = angle;
        let new = self.file_size();
        if old.0 == 0 || old.1 == 0 || new.0 == 0 || new.1 == 0 {
            return;
        }
        self.crop_draft = if self.crop_format == PaperFormat::Free {
            let c = self.crop_draft;
            let scale =
                |v: u32, from: u32, to: u32| (f64::from(v) * f64::from(to) / f64::from(from)).round() as u32;
            CropRect {
                x: scale(c.x, old.0, new.0),
                y: scale(c.y, old.1, new.1),
                w: scale(c.w, old.0, new.0),
                h: scale(c.h, old.1, new.1),
            }
            .sanitized(new.0, new.1)
        } else {
            let aspect = self.crop_format.frame(new.0, new.1, self.crop_turned);
            scaled_draft(self.crop_draft, old, new, aspect)
        };
        self.crop_drag = None;
        self.loupe_key = None;
        self.loupe_tex = None;
    }

    /// The line drawn in straighten mode is let go: the turn that puts it
    /// level or upright is added to the draft, and the mode is over, so
    /// the next drag moves the window. A line too short to be one turns
    /// nothing and leaves the mode on.
    fn finish_line(&mut self, line: [Pos2; 2]) {
        if let Some(delta) = line_turn(line) {
            self.set_draft_angle(self.angle_draft + delta);
            self.straighten_on = false;
        }
    }

    /// Draft window in the picture currently on screen, and that picture's size.
    fn turned_window(&self) -> Option<(CropRect, u32, u32)> {
        if !self.crop_open {
            return None;
        }
        let (fw, fh) = self.file_size();
        if fw == 0 || fh == 0 {
            return None;
        }
        let q = self.rotation() % 4;
        let (uw, uh) = if q % 2 == 1 { (fh, fw) } else { (fw, fh) };
        Some((self.crop_draft.turned(q, fw, fh).sanitized(uw, uh), uw, uh))
    }

    fn store_turned(&mut self, shown: CropRect) {
        let (fw, fh) = self.file_size();
        let q = self.rotation() % 4;
        let (uw, uh) = if q % 2 == 1 { (fh, fw) } else { (fw, fh) };
        let back = (4 - q) % 4;
        self.crop_draft = shown.turned(back, uw, uh).sanitized(fw, fh);
    }

    fn crop_interact(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect) {
        // The preview senses clicks as well as drags, so `dragged()` stays false
        // until the pointer has moved a few points. Hitting the frame only then
        // misses it, and the picture pans instead. A press inside the frame owns the
        // gesture from that frame.
        let down_on = response.is_pointer_button_down_on();
        if !down_on {
            self.crop_drag = None;
        }
        if self.straighten_on {
            self.crop_drag = None;
            self.line_interact(ui, response, rect);
            return;
        }
        self.line_drag = None;
        let Some((shown, uw, uh)) = self.turned_window() else { return };
        let Some(ptr) = ui.input(|i| i.pointer.latest_pos()) else { return };
        if rect.width() <= 1.0 || rect.height() <= 1.0 || uw == 0 || uh == 0 {
            return;
        }
        let (px, py) = image_pos(ptr, rect, uw, uh);
        let px_per_pt = uw as f32 / rect.width();
        let (corner_slop, edge_slop) = (10.0 * px_per_pt, 8.0 * px_per_pt);
        let free = self.crop_format == PaperFormat::Free;
        if down_on && ui.input(|i| i.pointer.primary_pressed()) {
            let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(ptr);
            let (sx, sy) = image_pos(at, rect, uw, uh);
            if let Some(hit) = hit_crop(sx, sy, shown, corner_slop, edge_slop, free) {
                self.crop_drag = Some(CropDrag { hit, origin: shown, start_x: sx, start_y: sy });
            }
        }
        if let Some(drag) = self.crop_drag {
            let aspect = (!free).then(|| self.crop_format.frame(uw, uh, self.crop_turned));
            let dx = (px - drag.start_x).round() as i32;
            let dy = (py - drag.start_y).round() as i32;
            self.store_turned(moved_crop(drag.origin, drag.hit, dx, dy, uw, uh, aspect));
            ui.ctx().set_cursor_icon(crop_cursor(drag.hit, true));
        } else if let Some(hit) = hit_crop(px, py, shown, corner_slop, edge_slop, free) {
            response.clone().on_hover_cursor(crop_cursor(hit, false));
        }
    }

    /// Straighten mode: a press on the picture starts the line, the drag
    /// draws it, the release turns the draft so the line lies level or
    /// upright.
    fn line_interact(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect) {
        let down_on = response.is_pointer_button_down_on();
        let ptr = ui.input(|i| i.pointer.latest_pos());
        if down_on && ui.input(|i| i.pointer.primary_pressed()) {
            let at = ui.input(|i| i.pointer.press_origin()).or(ptr);
            if let Some(at) = at {
                if rect.contains(at) {
                    self.line_drag = Some([at, at]);
                }
            }
        }
        match (self.line_drag, down_on) {
            (Some([a, _]), true) => {
                if let Some(p) = ptr {
                    self.line_drag = Some([a, p]);
                }
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            (Some(line), false) => {
                self.line_drag = None;
                self.finish_line(line);
            }
            (None, _) => {
                if response.hover_pos().is_some_and(|p| rect.contains(p)) {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                }
            }
        }
    }

    /// The line being drawn in straighten mode.
    fn paint_line(&self, painter: &egui::Painter) {
        let Some([a, b]) = self.line_drag else { return };
        let ink = Color32::from_rgb(255, 210, 60);
        painter.line_segment([a, b], egui::Stroke::new(1.5, ink));
        for p in [a, b] {
            painter.circle_filled(p, 3.5, ink);
        }
        if let Some(d) = line_turn([a, b]) {
            let txt = format!("{:+.1}°", self.angle_draft + d);
            let galley = painter.layout_no_wrap(txt, egui::FontId::proportional(13.0), ink);
            let pos = b + Vec2::new(10.0, -galley.size().y / 2.0);
            painter.rect_filled(
                Rect::from_min_size(pos, galley.size()).expand(3.0),
                3.0,
                Color32::from_black_alpha(150),
            );
            painter.galley(pos, galley, ink);
        }
    }

    fn paint_crop(&self, painter: &egui::Painter, rect: Rect) {
        let Some((shown, uw, uh)) = self.turned_window() else { return };
        // Written so that a rectangle that is not a number is no rectangle.
        if uw == 0 || uh == 0 || !(rect.width() > 0.0 && rect.height() > 0.0) {
            return;
        }
        let x = rect.left() + shown.x as f32 / uw as f32 * rect.width();
        let y = rect.top() + shown.y as f32 / uh as f32 * rect.height();
        let w = shown.w as f32 / uw as f32 * rect.width();
        let h = shown.h as f32 / uh as f32 * rect.height();
        let frame = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        let dim = Color32::from_black_alpha(150);
        let (left, right, top, bottom) = (rect.left(), rect.right(), rect.top(), rect.bottom());
        let fl = frame.left().clamp(left, right);
        let fr = frame.right().clamp(left, right);
        let ft = frame.top().clamp(top, bottom);
        let fb = frame.bottom().clamp(top, bottom);
        painter.rect_filled(Rect::from_min_max(Pos2::new(left, top), Pos2::new(fl, bottom)), 0.0, dim);
        painter.rect_filled(Rect::from_min_max(Pos2::new(fr, top), Pos2::new(right, bottom)), 0.0, dim);
        painter.rect_filled(Rect::from_min_max(Pos2::new(fl, top), Pos2::new(fr, ft)), 0.0, dim);
        painter.rect_filled(Rect::from_min_max(Pos2::new(fl, fb), Pos2::new(fr, bottom)), 0.0, dim);
        let orange = Color32::from_rgb(232, 120, 24);
        painter.rect_stroke(frame, 0.0, egui::Stroke::new(2.0, orange), egui::StrokeKind::Inside);
        for p in [frame.left_top(), frame.right_top(), frame.right_bottom(), frame.left_bottom()] {
            painter.rect_filled(Rect::from_center_size(p, Vec2::splat(12.0)), 1.0, orange);
        }
        if self.crop_format == PaperFormat::Free {
            for p in [frame.left_center(), frame.right_center(), frame.center_top(), frame.center_bottom()] {
                painter.rect_filled(Rect::from_center_size(p, Vec2::splat(10.0)), 1.0, orange);
            }
        }
    }

    // ---- The burn tool: the brush over the picture ------------------------

    /// Burn on. The easel goes down: the strokes are painted on the
    /// picture as it prints, window and all. A brush that was set before
    /// comes up locked, ready to paint; a fresh one comes up open.
    fn arm_burn(&mut self) {
        if self.crop_open {
            self.close_crop();
        }
        self.close_spot();
        self.cross_drag = false;
        self.burn_on = true;
        self.burn_drag = None;
        self.burn_locked = self.brush_set;
    }

    fn close_burn(&mut self) {
        self.burn_on = false;
        self.burn_drag = None;
    }

    /// The brush locked: it is now the tool, and it is kept.
    fn lock_brush(&mut self) {
        self.burn_locked = true;
        self.burn_drag = None;
        self.brush_set = true;
        self.persist();
    }

    fn open_brush(&mut self) {
        self.burn_locked = false;
        self.burn_drag = None;
    }

    /// From a point of the picture on the stage (0..1 across and down it)
    /// to the shown picture's normalised coordinates, and back. The
    /// picture is the window, through the straighten, onto the upright
    /// negative after the user's turns: the same chain the render reads
    /// the strokes through.
    fn burn_map(&self) -> Option<(straighten::Affine, straighten::Affine)> {
        let (pw, ph) = self.picture_size();
        let (tw, th) = self.export_size_at(0.0);
        if pw == 0 || ph == 0 || tw == 0 || th == 0 {
            return None;
        }
        let (ox, oy) = match self.print_recipe().crop {
            Some(c) => (f64::from(c.x), f64::from(c.y)),
            None => (0.0, 0.0),
        };
        let unit_to_window =
            straighten::Affine { a: pw as f64, b: 0.0, c: 0.0, d: ph as f64, tx: ox, ty: oy };
        let to_norm = burn::normalize(tw, th)
            .after(&straighten::frame_to_upright(tw, th, self.edit.recipe.angle))
            .after(&unit_to_window);
        let back = to_norm.inverse()?;
        Some((to_norm, back))
    }

    /// A point of the corrected picture, upright and normalised, to the
    /// same grain on the uncorrected negative. Without a correction the
    /// two pictures are the same.
    fn stored_norm(&self, x: f64, y: f64) -> (f64, f64) {
        self.map_norm(x, y, true)
    }

    /// The inverse of [`Self::stored_norm`]: where a stored grain appears
    /// on the corrected picture.
    fn shown_norm(&self, x: f64, y: f64) -> (f64, f64) {
        self.map_norm(x, y, false)
    }

    fn map_norm(&self, x: f64, y: f64, to_stored: bool) -> (f64, f64) {
        let (tw, th) = self.export_size_at(0.0);
        map_norm_owned(
            self.distortion,
            self.session.as_ref().and_then(|s| s.negative.info.distortion.as_ref()),
            self.export_orientation(),
            self.session.as_ref().map(|s| s.size()),
            tw,
            th,
            x,
            y,
            to_stored,
        )
    }

    fn map_stroke(&self, s: Stroke, to_stored: bool) -> Stroke {
        let map = |p: [f64; 2]| {
            let (x, y) = if to_stored { self.stored_norm(p[0], p[1]) } else { self.shown_norm(p[0], p[1]) };
            [x, y]
        };
        match s {
            Stroke::Hand { tip, stops, light, points } => {
                Stroke::Hand { tip, stops, light, points: points.into_iter().map(map).collect() }
            }
            Stroke::Card { x, y, angle, travel, feather, stops, light } => {
                let (sn, cs) = angle.to_radians().sin_cos();
                let a = map([x, y]);
                let b = map([x + cs * travel, y + sn * travel]);
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                Stroke::Card {
                    x: a[0],
                    y: a[1],
                    angle: dy.atan2(dx).to_degrees(),
                    travel: dx.hypot(dy),
                    feather,
                    stops,
                    light,
                }
            }
        }
    }

    /// A stroke as shown, stored file-upright.
    fn store_shown_stroke(&mut self, index: usize, s: Stroke) {
        let s = self.map_stroke(s, true);
        let back = (4 - self.rotation() % 4) % 4;
        if let Some(slot) = self.edit.recipe.burns.get_mut(index) {
            *slot = s.turned(back);
        }
    }

    /// One stroke of the recipe as shown, turned into the picture on view.
    fn shown_stroke(&self, index: usize) -> Option<Stroke> {
        self.edit.recipe.burns.get(index).map(|s| self.map_stroke(s.turned(self.rotation()), false))
    }

    /// Where the open brush stands: the middle of the picture on view.
    fn brush_centre(&self, rect: Rect, to_norm: &straighten::Affine) -> (f64, f64) {
        let shown = self.shown_stage(rect);
        brush::stage_to_norm(shown.center(), rect, to_norm)
    }

    /// The part of the picture's `rect` that is on the stage.
    fn shown_stage(&self, rect: Rect) -> Rect {
        let shown = self.last_stage.map_or(rect, |stage| rect.intersect(stage));
        if shown.is_positive() {
            shown
        } else {
            rect
        }
    }

    /// The three lights under the open brush, in screen points: the row
    /// kept on the stage, so it can be read with a large tip or one near
    /// an edge.
    fn light_row(
        &self,
        rect: Rect,
        centre: (f64, f64),
        k: f64,
        back: &straighten::Affine,
    ) -> [(Light, Pos2); 3] {
        let row = brush::lights(&self.brush, centre.0, centre.1, k);
        let mut at = row.map(|(l, x, y)| (l, brush::norm_to_stage(x, y, rect, back)));
        let shown = self.shown_stage(rect);
        let (hw, hh) = (brush::LIGHT_SIZE_PT.0 / 2.0, brush::LIGHT_SIZE_PT.1 / 2.0);
        let (left, right) = (at[0].1.x - hw, at[2].1.x + hw);
        let dx = (shown.left() + 4.0 - left).max(0.0) + (shown.right() - 4.0 - right).min(0.0);
        let dy = (shown.top() + 4.0 - (at[0].1.y - hh)).max(0.0)
            + (shown.bottom() - 4.0 - (at[0].1.y + hh)).min(0.0);
        for (_, p) in &mut at {
            *p += Vec2::new(dx, dy);
        }
        at
    }

    /// The light under a press at `p`, in the open brush's row.
    fn light_at(
        &self,
        rect: Rect,
        centre: (f64, f64),
        k: f64,
        back: &straighten::Affine,
        p: Pos2,
    ) -> Option<Light> {
        let size = Vec2::new(brush::LIGHT_SIZE_PT.0, brush::LIGHT_SIZE_PT.1);
        self.light_row(rect, centre, k, back)
            .into_iter()
            .find(|(_, c)| Rect::from_center_size(*c, size).contains(p))
            .map(|(l, _)| l)
    }

    /// The brush's light chosen on the stage; kept with a brush that is kept.
    fn choose_light(&mut self, light: Light) {
        if self.brush.light() != light {
            self.brush.set_light(light);
            if self.brush_set {
                self.persist();
            }
        }
    }

    /// An open brush whose handles have left the picture is pulled back
    /// in, so they can be taken hold of again. A shape already kept is
    /// marked for the settings then, unless a handle is still in the
    /// hand. The frames this runs on share that mark: the file is written
    /// once, on the frame the pointer is up.
    fn settle_brush(&mut self, centre: (f64, f64), k: f64, rect: Rect, back: &straighten::Affine) {
        if self.burn_locked {
            return;
        }
        let next = brush::contain(self.brush, centre.0, centre.1, k, rect, back);
        if next == self.brush {
            return;
        }
        self.brush = next;
        if self.brush_set && !matches!(self.burn_drag, Some(BrushDrag::Handle { .. })) {
            self.persist();
        }
    }

    /// The burn tool on the stage. Open, a press on a handle of the tip
    /// sets the brush, a click on a light chooses it, and nothing else
    /// moves. Locked, a primary press
    /// starts a stroke: the hand's path follows the pointer, the card is
    /// pushed from the press to where the pointer lets go. Every change
    /// goes straight into the recipe, so the preview follows the hand;
    /// the release is one step of the history.
    fn burn_interact(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect) {
        let down_on = response.is_pointer_button_down_on();
        if rect.width() <= 1.0 || rect.height() <= 1.0 {
            self.burn_drag = None;
            return;
        }
        let Some((to_norm, back)) = self.burn_map() else {
            self.burn_drag = None;
            return;
        };
        let k = brush::points_per_unit(rect, &back);
        if k <= 0.0 || k.is_nan() {
            return;
        }
        let slop = f64::from(brush::HANDLE_PT) / k;
        let ptr = ui.input(|i| i.pointer.latest_pos());
        let centre = self.brush_centre(rect, &to_norm);
        if !down_on {
            self.burn_drag = None;
        }
        self.settle_brush(centre, k, rect, &back);
        if !down_on {
            if let Some(p) = response.hover_pos().filter(|p| rect.contains(*p)) {
                let icon = if self.burn_locked {
                    CursorIcon::None
                } else {
                    let (x, y) = brush::stage_to_norm(p, rect, &to_norm);
                    match brush::hit(&self.brush, centre.0, centre.1, k, x, y, slop) {
                        Some(h) => brush_cursor(h, false),
                        None if self.light_at(rect, centre, k, &back, p).is_some() => {
                            CursorIcon::PointingHand
                        }
                        None => CursorIcon::Default,
                    }
                };
                ui.ctx().set_cursor_icon(icon);
            }
            return;
        }
        let Some(ptr) = ptr else { return };
        if self.burn_drag.is_none() && ui.input(|i| i.pointer.primary_pressed()) {
            let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(ptr);
            if !rect.contains(at) {
                return;
            }
            let (x, y) = brush::stage_to_norm(at, rect, &to_norm);
            if !self.burn_locked {
                if let Some(hit) = brush::hit(&self.brush, centre.0, centre.1, k, x, y, slop) {
                    self.burn_drag =
                        Some(BrushDrag::Handle { hit, origin: self.brush, centre, start: (x, y) });
                } else if let Some(light) = self.light_at(rect, centre, k, &back, at) {
                    // A click, not a drag: the press is used up here.
                    self.choose_light(light);
                    return;
                }
            } else if self.brush.stops() != 0.0 && self.edit.recipe.burns.len() < burn::MAX_STROKES {
                let index = self.edit.recipe.burns.len();
                let (x, y) = (brush::clamp_reach(x), brush::clamp_reach(y));
                let fresh = match self.brush.tool {
                    Tool::Hand => self.brush.hand_stroke(vec![[x, y]]),
                    Tool::Card => self.brush.card_stroke((x, y), (x, y)),
                };
                self.edit.recipe.burns.push(fresh.clone());
                self.store_shown_stroke(index, fresh);
                self.burn_drag = Some(match self.brush.tool {
                    Tool::Hand => BrushDrag::Paint { index, last: (x, y) },
                    Tool::Card => BrushDrag::Push { index, from: (x, y) },
                });
            }
        }
        let Some(d) = self.burn_drag.clone() else { return };
        let (x, y) = brush::stage_to_norm(ptr, rect, &to_norm);
        match d {
            BrushDrag::Handle { hit, origin, centre, start } => {
                let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
                self.brush = brush::dragged(&origin, hit, centre, start, (x, y), k, fine);
                self.settle_brush(centre, k, rect, &back);
                ui.ctx().set_cursor_icon(brush_cursor(hit, true));
            }
            BrushDrag::Paint { index, last } => {
                ui.ctx().set_cursor_icon(CursorIcon::None);
                let Some(Stroke::Hand { mut points, .. }) = self.shown_stroke(index) else {
                    self.burn_drag = None;
                    return;
                };
                let (x, y) = (brush::clamp_reach(x), brush::clamp_reach(y));
                if (x - last.0).hypot(y - last.1) >= self.brush.spacing() && points.len() < burn::MAX_POINTS {
                    points.push([x, y]);
                    let stroke = self.brush.hand_stroke(points);
                    self.store_shown_stroke(index, stroke);
                    self.burn_drag = Some(BrushDrag::Paint { index, last: (x, y) });
                }
            }
            BrushDrag::Push { index, from } => {
                ui.ctx().set_cursor_icon(CursorIcon::None);
                if index >= self.edit.recipe.burns.len() {
                    self.burn_drag = None;
                    return;
                }
                let to = brush::pushed_to(from, (brush::clamp_reach(x), brush::clamp_reach(y)), k);
                let stroke = self.brush.card_stroke(from, to);
                self.store_shown_stroke(index, stroke);
            }
        }
    }

    /// The brush over the picture. Open: the tip in the middle of the
    /// stage with its handles, its penumbra dashed, its stops at the
    /// centre, the three lights in a row beneath it. Locked: the tip under the pointer, the stroke being made,
    /// and with Alt held the paths of every stroke.
    fn paint_burns(&self, ui: &egui::Ui, painter: &egui::Painter, response: &egui::Response, rect: Rect) {
        let Some((to_norm, back)) = self.burn_map() else { return };
        let k = brush::points_per_unit(rect, &back);
        if k <= 0.0 || k.is_nan() {
            return;
        }
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
        let at = |x: f64, y: f64| brush::norm_to_stage(x, y, rect, &back);
        let b = &self.brush;
        let ink = brush::ink(b.stops());
        let stroke = egui::Stroke::new(1.5, ink);
        let faint = egui::Stroke::new(1.0, ink.gamma_multiply(0.6));
        // The tip at normalised (cx, cy): outline and penumbra.
        let tip_at = |cx: f64, cy: f64| match b.tool {
            Tool::Hand => {
                let tip = &b.hand.tip;
                painter.add(egui::Shape::closed_line(brush::tip_outline(tip, cx, cy, 0.0, &at), stroke));
                if tip.feather > 0.0 {
                    for off in [-tip.feather, tip.feather] {
                        // Empty inside a tip that is full nowhere.
                        let mut pts = brush::tip_outline(tip, cx, cy, off, &at);
                        if let Some(&first) = pts.first() {
                            pts.push(first);
                            painter.extend(egui::Shape::dashed_line(&pts, faint, 4.0, 4.0));
                        }
                    }
                }
            }
            Tool::Card => {
                let (s, c) = b.card.angle.to_radians().sin_cos();
                let (dx, dy) = (-s, c);
                let reach = 2.0 * burn::REACH;
                let line = |off: f64| {
                    [
                        at(cx + c * off - dx * reach, cy + s * off - dy * reach),
                        at(cx + c * off + dx * reach, cy + s * off + dy * reach),
                    ]
                };
                painter.line_segment(line(0.0), stroke);
                if b.card.feather > 0.0 {
                    for off in [-b.card.feather, b.card.feather] {
                        painter.extend(egui::Shape::dashed_line(&line(off), faint, 4.0, 4.0));
                    }
                }
                // Ticks into the lit side, every 24 points along the edge.
                let step = 24.0 / k;
                let tick = 8.0 / k;
                let n = (reach / step).ceil() as i32;
                for j in -n..=n {
                    let (px, py) = (cx + dx * step * j as f64, cy + dy * step * j as f64);
                    painter.line_segment([at(px, py), at(px + c * tick, py + s * tick)], faint);
                }
            }
        };
        if !self.burn_locked {
            let (cx, cy) = self.brush_centre(rect, &to_norm);
            tip_at(cx, cy);
            for (hit, hx, hy) in brush::handles(b, cx, cy, k) {
                let p = at(hx, hy);
                match hit {
                    Hit::Rotate(_) => {
                        // A stalk from the tip to the turn handle.
                        let (sx, sy) = match b.tool {
                            Tool::Hand => {
                                let (s, c) = b.hand.tip.angle.to_radians().sin_cos();
                                (cx + b.hand.tip.rx * c, cy + b.hand.tip.rx * s)
                            }
                            Tool::Card => (cx, cy),
                        };
                        painter.line_segment([at(sx, sy), p], faint);
                        painter.circle_stroke(p, 5.0, egui::Stroke::new(1.5, ink));
                    }
                    Hit::Feather => {
                        painter.rect_filled(Rect::from_center_size(p, Vec2::splat(8.0)), 1.0, ink);
                    }
                    Hit::Stops => {
                        brush_label(&painter, p, &brush::label(b.stops(), b.light()), ink, 13.0);
                    }
                    Hit::Axis(_) => {
                        painter.circle_filled(p, 4.5, ink);
                    }
                }
            }
            // The light, chosen here: both passes, or one alone.
            let chosen = b.light();
            for (light, p) in self.light_row(rect, (cx, cy), k, &back) {
                brush_choice(&painter, p, light.name(), ink, light == chosen);
            }
            return;
        }
        // Locked: the strokes' paths while Alt is held, and the card being
        // pushed. A hand being painted shows only in the picture.
        let show_paths = ui.input(|i| i.modifiers.alt);
        let pushing = match &self.burn_drag {
            Some(BrushDrag::Push { index, .. }) => Some(*index),
            _ => None,
        };
        for (i, s) in self.edit.recipe.burns.iter().enumerate() {
            if !show_paths && pushing != Some(i) {
                continue;
            }
            let s = self.map_stroke(s.turned(self.rotation()), false);
            let ink = brush::ink(s.stops());
            let path = egui::Stroke::new(1.5, ink.gamma_multiply(if pushing == Some(i) { 1.0 } else { 0.8 }));
            match &s {
                Stroke::Hand { points, .. } => {
                    let pts: Vec<Pos2> = points.iter().map(|&[x, y]| at(x, y)).collect();
                    if pts.len() == 1 {
                        painter.circle_filled(pts[0], 3.0, path.color);
                    } else {
                        painter.add(egui::Shape::line(pts.clone(), path));
                    }
                    if let Some(p) = pts.first() {
                        painter.circle_stroke(*p, 4.0, path);
                    }
                }
                Stroke::Card { x, y, angle, travel, .. } => {
                    let (s, c) = angle.to_radians().sin_cos();
                    let half = 40.0 / k;
                    let edge = |px: f64, py: f64| {
                        [at(px + s * half, py - c * half), at(px - s * half, py + c * half)]
                    };
                    painter.line_segment(edge(*x, *y), path);
                    let (ex, ey) = if *travel > 0.0 {
                        (x + c * travel, y + s * travel)
                    } else {
                        (x + c * 12.0 / k, y + s * 12.0 / k)
                    };
                    if *travel > 0.0 {
                        painter.line_segment(edge(ex, ey), path);
                    }
                    painter.arrow(at(*x, *y), at(ex, ey) - at(*x, *y), path);
                }
            }
        }
        // The tip under the pointer.
        if let Some(p) = response.hover_pos().filter(|p| rect.contains(*p)) {
            let (cx, cy) = brush::stage_to_norm(p, rect, &to_norm);
            tip_at(cx, cy);
            brush_label(&painter, p + Vec2::new(14.0, 14.0), &brush::label(b.stops(), b.light()), ink, 11.0);
        }
    }

    // ---- Spotting: dust, hairs and scratches taken off the negative ------

    /// The spotting brush into the hand. Like the burn brush it works on
    /// the picture as it prints, so the easel goes down.
    fn arm_spot(&mut self) {
        if self.crop_open {
            self.close_crop();
        }
        self.close_burn();
        self.spot_on = true;
        self.spot_drag = None;
    }

    fn close_spot(&mut self) {
        self.spot_on = false;
        self.spot_show = false;
        self.spot_drag = None;
    }

    /// The long side of the upright negative in pixels: the unit the
    /// spots are told in.
    fn spot_unit(&self) -> Option<f64> {
        let (w, h) = self.session.as_ref()?.upright_size();
        (w > 0 && h > 0).then(|| burn::unit(w, h))
    }

    /// The widest brush the open negative takes, in its pixels.
    fn spot_px_limit(&self) -> f64 {
        self.spot_unit().map_or(SPOT_PX_MAX, |unit| (spot::DIAMETER_LIMIT * unit).floor().max(SPOT_PX_MIN))
    }

    /// The brush's diameter on the open negative, in its pixels.
    fn spot_px_here(&self) -> f64 {
        self.spot_px.clamp(SPOT_PX_MIN, self.spot_px_limit())
    }

    fn spots_differ(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.spots.list() != self.edit.recipe.spots)
    }

    fn spots_failed(&self) -> bool {
        self.spot_refused.as_ref() == Some(&self.edit.recipe.spots) && self.spots_differ()
    }

    fn spots_unsettled(&self) -> bool {
        self.spots_differ() && self.spot_refused.as_ref() != Some(&self.edit.recipe.spots)
    }

    /// A change of the spots is worked out and waits for the planes.
    /// Nothing new is asked of them then, so the threads that read them
    /// let go. Not while a file is written or the peak is measured: those
    /// hold the negative for seconds, and the view goes on meanwhile.
    fn spots_wait_for_planes(&self) -> bool {
        self.spot_plan.is_some() && !self.heavy.writing() && self.peak_measure.is_none()
    }

    /// Bring the open negative to the recipe's spots. The change is
    /// worked out on a thread of its own and laid on the planes here,
    /// once no thread reads them; one spot more or less leaves the others
    /// as they are. An export that waited for this starts when it is done.
    fn sync_spots(&mut self, ctx: &egui::Context) {
        match self.spotter.poll() {
            SpotPoll::Ready(plan) => {
                self.spot_sent = None;
                self.spot_plan = Some(plan);
            }
            SpotPoll::Lost => {
                if let Some((session, spots)) = self.spot_sent.take() {
                    self.spot_plan = Some(SpotPlan {
                        session,
                        spots,
                        change: Err("spotting worker stopped".into()),
                        ms: 0,
                    });
                }
            }
            SpotPoll::Waiting => {}
        }
        let Some(id) = self.session.as_ref().map(|s| s.id) else {
            // The picture was let go: what was worked out on it fits
            // nothing. An export that waited goes on when it is back, and
            // is given up when it will not be.
            self.spot_plan = None;
            if self.released.is_none() && self.export_waiting.take().is_some() {
                self.release_save();
            }
            return;
        };
        // Another file is on the stage: the export was of the one before.
        let here = self.session.as_ref().map(|s| s.path.clone());
        if let Some((source, path)) =
            self.export_waiting.take_if(|(source, _)| Some(&*source) != here.as_ref())
        {
            let name = source.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            self.log(format!(
                "{} not written: {name} was put away before its spots were off",
                path.display()
            ));
            self.release_save();
        }
        if self.spot_refused.as_ref().is_some_and(|spots| *spots != self.edit.recipe.spots) {
            self.spot_refused = None;
        }
        // Undo can overtake the brush even after it returns a plan, while
        // another reader holds the planes. Never lay or refuse an old edit.
        if let Some(plan) =
            self.spot_plan.take().filter(|plan| plan.session == id && plan.spots == self.edit.recipe.spots)
        {
            let SpotPlan { session, spots, change, ms } = plan;
            match change {
                Err(e) => {
                    self.log(format!("spots not taken off: {e}"));
                    self.spot_refused = Some(spots);
                }
                Ok(change) => match self.session.as_mut().and_then(Arc::get_mut) {
                    Some(s) => {
                        let (before, after) = (s.spots.list().len(), spots.len());
                        let laid = s.lay_spots(spots, change);
                        let new = s.id;
                        self.session_renumbered(id, new);
                        if let Err(e) = laid {
                            self.log(format!("spots: the small picture was not made again: {e}"));
                        }
                        // One spot is not news. A recipe's worth is.
                        if after.abs_diff(before) > 1 {
                            self.log(format!("{} in {ms} ms", spots_text(after)));
                        }
                    }
                    None => {
                        // A picture being painted, the print box, a
                        // measurement or an export still reads the planes.
                        self.spot_plan = Some(SpotPlan { session, spots, change: Ok(change), ms });
                        // The threads asked for nothing new let go within
                        // a frame or two. A file being written or a peak
                        // being measured says when it is done.
                        if self.spots_wait_for_planes() {
                            ctx.request_repaint_after(std::time::Duration::from_millis(16));
                        }
                        return;
                    }
                },
            }
        }
        if !self.spots_unsettled() {
            if let Some((_, path)) = self.export_waiting.take() {
                self.export_now(path);
            }
            return;
        }
        // A file being written holds the negative until it is whole.
        if self.spot_sent.is_none() && !self.heavy.writing() {
            if let Some(s) = &self.session {
                self.spot_sent = Some((s.id, self.edit.recipe.spots.clone()));
                self.spotter
                    .request(SpotRequest { session: Arc::clone(s), spots: self.edit.recipe.spots.clone() });
            }
        }
    }

    /// The session has another id: its negative has other spots. What
    /// the window keeps by the id is of this same file, and follows it;
    /// the pictures are asked for again.
    fn session_renumbered(&mut self, old: u64, new: u64) {
        for id in [&mut self.texture_of, &mut self.detail_of].into_iter().flatten() {
            if *id == old {
                *id = new;
            }
        }
        for picture in [&mut self.preview_picture, &mut self.loupe_picture, &mut self.shown_picture]
            .into_iter()
            .flatten()
        {
            if picture.session == old {
                picture.session = new;
            }
        }
        if let Some(resolved) = self.plate_resolved.as_mut().filter(|r| r.session == old) {
            resolved.session = new;
        }
        self.renumbered = Some((old, new));
        self.last_view = None;
        self.loupe_key = None;
    }

    /// The spot of the recipe under a point of the shown picture, the
    /// last made first. `slop` widens every spot, in the same unit.
    fn spot_under(&self, shown: [f64; 2], slop: f64) -> Option<usize> {
        let p = turned_point(shown, (4 - self.rotation() % 4) % 4);
        self.edit.recipe.spots.iter().rposition(|s| path_distance(&s.points, p) <= 0.5 * s.d + slop)
    }

    /// The spotting brush on the stage. A press sets it down, a drag
    /// draws it along a hair or a scratch, and when the button comes up
    /// the path is a spot of the recipe: one step of the history, taken
    /// off the negative at once. While the spots are shown, with Alt held
    /// or by the toolbar, a click on one takes it away; with Alt held a
    /// click beside them does nothing, so looking never spots.
    fn spot_interact(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect) {
        let map = if rect.width() > 1.0 && rect.height() > 1.0 { self.burn_map() } else { None };
        let (Some((to_norm, back)), Some(unit)) = (map, self.spot_unit()) else {
            self.spot_drag = None;
            return;
        };
        let k = brush::points_per_unit(rect, &back);
        if k <= 0.0 || k.is_nan() {
            self.spot_drag = None;
            return;
        }
        let d = self.spot_px_here() / unit;
        // A path does not leave the film: half the negative as shown.
        let (tw, th) = self.export_size_at(0.0);
        let (hx, hy) = (0.5 * tw as f64 / unit, 0.5 * th as f64 / unit);
        let distortion = self.distortion;
        let profile = self.session.as_ref().and_then(|s| s.negative.info.distortion.clone());
        let orientation = self.export_orientation();
        let sensor = self.session.as_ref().map(|s| s.size());
        let at = |p: Pos2| {
            let (x, y) = brush::stage_to_norm(p, rect, &to_norm);
            let (x, y) =
                map_norm_owned(distortion, profile.as_ref(), orientation, sensor, tw, th, x, y, true);
            [x.clamp(-hx, hx), y.clamp(-hy, hy)]
        };
        let ptr = ui.input(|i| i.pointer.latest_pos());
        let alt = ui.input(|i| i.modifiers.alt);
        let showing = alt || self.spot_show;
        let slop = 3.0 / k;
        let down_on = response.is_pointer_button_down_on();
        if self.spot_drag.is_none() {
            if let Some(p) = response.hover_pos().filter(|p| rect.contains(*p)) {
                let icon = if showing && self.spot_under(at(p), slop).is_some() {
                    CursorIcon::PointingHand
                } else if alt {
                    CursorIcon::Default
                } else if 0.5 * d * k >= SPOT_RING_ALONE_PT {
                    CursorIcon::None
                } else {
                    // A ring too small to aim with keeps a cross beside it.
                    CursorIcon::Crosshair
                };
                ui.ctx().set_cursor_icon(icon);
            }
            let pressed = ui.input(|i| i.pointer.primary_pressed());
            // A quick click on a slow frame goes down and comes up within it.
            let whole = pressed && ui.input(|i| i.pointer.primary_released()) && response.contains_pointer();
            if !(pressed && (down_on || whole)) {
                return;
            }
            let origin = ui.input(|i| i.pointer.press_origin()).or(ptr);
            let Some(origin) = origin.filter(|p| rect.contains(*p)) else { return };
            let shown = if showing { self.spot_under(at(origin), slop) } else { None };
            if let Some(i) = shown {
                self.edit.recipe.spots.remove(i);
            } else if alt {
                // Looking at the spots is not spotting.
            } else if self.edit.recipe.spots.len() < spot::MAX_SPOTS {
                self.spot_drag = Some(vec![at(origin)]);
            } else {
                self.log(format!("no more than {} spots on one picture", spot::MAX_SPOTS));
            }
            if !whole {
                return;
            }
        }
        if down_on && ui.input(|i| i.pointer.primary_down()) {
            ui.ctx().set_cursor_icon(CursorIcon::None);
            if let (Some(path), Some(ptr)) = (self.spot_drag.as_mut(), ptr) {
                let p = at(ptr);
                let far = path.last().is_none_or(|l| (p[0] - l[0]).hypot(p[1] - l[1]) >= SPOT_SPACING * d);
                if far && path.len() < spot::MAX_POINTS {
                    path.push(p);
                }
            }
            return;
        }
        // The button came up: the path, stored file-upright.
        if let Some(mut path) = self.spot_drag.take() {
            // The last movement can arrive with the release. On a fast
            // stroke the previous frame may be several brush widths back.
            if let Some(p) = ptr.filter(|_| ui.input(|i| i.pointer.primary_released())).map(at) {
                if let Some(last) = path.last() {
                    let distance = (p[0] - last[0]).hypot(p[1] - last[1]);
                    if path.len() < spot::MAX_POINTS
                        && distance > 0.
                        && (path.len() > 1 || distance >= SPOT_SPACING * d)
                    {
                        path.push(p);
                    }
                }
            }
            let back = (4 - self.rotation() % 4) % 4;
            let points = path.into_iter().map(|p| turned_point(p, back)).collect();
            let Some(session) = self.session.as_ref() else { return };
            let film = session.negative.info.film.as_ref();
            let spots = &mut self.edit.recipe.spots;
            spots.push(Spot::stroke(d, points, film.is_some()));
            // Resolve repeats before history, autosave or the background
            // worker sees them, including clicks made while it is busy.
            let medium = spot::Medium::for_negative(film);
            if let std::borrow::Cow::Owned(list) =
                medium.distinct_clicks(spots, session.size(), session.negative.orientation)
            {
                *spots = list;
            }
        }
    }

    /// The spotting brush over the picture: its ring under the pointer,
    /// exactly as wide as the film it takes off, the path being drawn,
    /// the spots still being taken off, and, with Alt held or when the
    /// toolbar shows them, every spot the picture has. `live` is the
    /// brush able to work this frame.
    fn paint_spots(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        response: &egui::Response,
        rect: Rect,
        live: bool,
    ) {
        let (Some((to_norm, back)), Some(unit)) = (self.burn_map(), self.spot_unit()) else { return };
        let k = brush::points_per_unit(rect, &back);
        if k <= 0.0 || k.is_nan() {
            return;
        }
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
        let at = |p: [f64; 2]| brush::norm_to_stage(p[0], p[1], rect, &back);
        // A spot as the brush went: its ring where it was set down once,
        // its band along a path.
        let mark = |points: &[Pos2], d: f64, ink: Color32| {
            let width = (d * k) as f32;
            match points {
                [] => {}
                [p] => {
                    painter.circle_stroke(*p, 0.5 * width, egui::Stroke::new(1.5, ink));
                }
                _ => {
                    let band = egui::Stroke::new(width.max(1.5), ink.gamma_multiply(0.3));
                    painter.add(egui::Shape::line(points.to_vec(), band));
                    painter.add(egui::Shape::line(points.to_vec(), egui::Stroke::new(1.0, ink)));
                }
            }
        };
        let turns = self.rotation();
        let shown = |s: &Spot| -> Vec<Pos2> {
            s.points
                .iter()
                .map(|&p| {
                    let p = turned_point(p, turns);
                    let (x, y) = self.shown_norm(p[0], p[1]);
                    at([x, y])
                })
                .collect()
        };
        let spots = &self.edit.recipe.spots;
        let hover = response.hover_pos().filter(|p| rect.contains(*p));
        let d = self.spot_px_here() / unit;
        let alt = live && ui.input(|i| i.modifiers.alt);
        if alt || self.spot_show {
            let under = hover.filter(|_| live).and_then(|p| {
                let (x, y) = brush::stage_to_norm(p, rect, &to_norm);
                let (x, y) = self.stored_norm(x, y);
                self.spot_under([x, y], 3.0 / k)
            });
            for (i, s) in spots.iter().enumerate() {
                let ink = if under == Some(i) { SPOT_AWAY } else { crate::paper_strip::AMBER };
                mark(&shown(s), s.d, ink);
            }
        } else {
            // The spots the negative has not had taken off yet.
            let done = self.session.as_ref().map_or(&[][..], |s| s.spots.list());
            if done != &spots[..] {
                let same = done.iter().zip(spots).take_while(|(a, b)| a == b).count();
                for s in spots[same..].iter().filter(|s| !done[same..].contains(s)) {
                    mark(&shown(s), s.d, Color32::from_white_alpha(140));
                }
            }
        }
        if let Some(path) = &self.spot_drag {
            let points: Vec<Pos2> = path
                .iter()
                .map(|&p| {
                    let (x, y) = self.shown_norm(p[0], p[1]);
                    at([x, y])
                })
                .collect();
            if points.len() > 1 {
                mark(&points, d, Color32::from_white_alpha(200));
            }
        }
        // While a path is drawn the pointer may be off the picture's widget.
        let tip = if self.spot_drag.is_some() { ui.input(|i| i.pointer.latest_pos()) } else { hover };
        if let Some(p) = tip.filter(|_| live && !alt) {
            let r = (0.5 * d * k) as f32;
            painter.circle_stroke(p, r + 1.0, egui::Stroke::new(1.0, Color32::from_black_alpha(170)));
            painter.circle_stroke(p, r, egui::Stroke::new(1.0, Color32::from_white_alpha(235)));
        }
    }

    fn start_export(&mut self) {
        let stem = self
            .session
            .as_ref()
            .and_then(|s| s.path.file_stem().map(|f| f.to_string_lossy().to_string()))
            .unwrap_or_else(|| "mimizan".into());
        let name = format!("{stem}.{}", self.file_format().extension());
        self.export_kind = ExportKind::Print;
        if self.save_with_panel(&name) {
            return;
        }
        if let Some(dir) = self.export_directory() {
            self.dialog.config_mut().initial_directory = dir;
        }
        self.dialog.config_mut().default_file_name = name;
        self.dialog.save_file();
    }

    /// The linear export's dialog, beside the RAW, under
    /// [`linear_export_name`].
    fn start_linear_export(&mut self) {
        if self.unlock.locked() {
            self.unlock.ask();
            return;
        }
        if let Some(dir) = self.export_directory() {
            self.dialog.config_mut().initial_directory = dir;
        }
        let name = linear_export_name(self.session.as_ref().map(|s| s.path.as_path()), self.linear_is_dng());
        self.export_kind = ExportKind::Linear;
        if self.save_with_panel(&name) {
            return;
        }
        self.dialog.config_mut().default_file_name = name;
        self.dialog.save_file();
    }

    /// The sandboxed Mac build writes through the system save dialog, which
    /// is the grant for that file. Anywhere else the egui dialog stays.
    /// `true` means the system dialog already ran (including a cancel).
    fn save_with_panel(&mut self, name: &str) -> bool {
        #[cfg(target_os = "macos")]
        if sandboxed() {
            // The panel appends the extension itself, so the path it hands
            // back is written as it is: the grant is for that path alone.
            let extensions = self.export_extensions();
            if let Some(grant) = mimizan_mac::pick_save(self.export_directory().as_deref(), name, extensions)
            {
                let path = grant.path().to_path_buf();
                self.save_grant = Some(grant);
                self.export_to(path, true);
            }
            return true;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = name;
        false
    }

    /// The save panel's address has done its job.
    fn release_save(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.save_grant = None;
        }
    }

    /// A failure ends the address only when a write was under way. The
    /// question about replacing a file is still waiting, and an unrelated
    /// failure must not drop it.
    fn release_save_after_failure(&mut self) {
        if self.pending_replace.is_none() {
            self.release_save();
        }
    }

    /// A path came from a save dialog. `granted` is a path from the system
    /// save panel: it is written as it is, extension and all, because the
    /// sandbox allows that file and no other. The egui dialog's path gets
    /// the extension it may lack, and with it the name may be a file the
    /// dialog never asked about: that one waits for a yes. The RAW itself
    /// is never the target.
    fn export_to(&mut self, path: PathBuf, granted: bool) {
        let Some(source) = self.session.as_ref().map(|s| s.path.clone()) else {
            self.release_save();
            return;
        };
        let extensions = self.export_extensions();
        match export_target(path, granted, extensions, &source) {
            ExportTarget::Write(path) => self.export_now(path),
            ExportTarget::Ask(path) => self.pending_replace = Some(path),
            ExportTarget::Source(path) => {
                self.release_save();
                self.log(format!(
                    "not exported: {} is the RAW this picture is developed from. Give the export another name",
                    path.display()
                ));
            }
        }
    }

    /// The extensions this export's name may carry.
    fn export_extensions(&self) -> &'static [&'static str] {
        export_extensions(self.export_kind, self.linear_is_dng(), self.file_format(), self.unlock.locked())
    }

    /// The question [`ExportTarget::Ask`] waits on.
    fn replace_prompt(&mut self, ctx: &egui::Context) {
        let Some(path) = self.pending_replace.clone() else { return };
        let name =
            path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().to_string());
        let mut answer = None;
        egui::Modal::new(egui::Id::new("replace_export")).show(ctx, |ui| {
            ui.set_min_width(320.0);
            ui.label(format!("{name} is already there. Replace it?"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Replace").clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                answer = Some(false);
            }
        });
        if let Some(replace) = answer {
            self.pending_replace = None;
            if replace {
                self.export_now(path);
            } else {
                self.release_save();
            }
        }
    }

    /// A question or the save dialog is on screen and has the keyboard:
    /// no key reaches the picture or the sheet behind it. An arrow in the
    /// dialog's list would open the next file, and the print of that one
    /// would be saved under this one's name.
    /// This frame's keys are not the shortcuts': a question is up, or a
    /// text field has the keyboard or had it when the frame began. The
    /// Enter or Escape that ends typing in a number is still in the input
    /// after the field has given the keyboard back, and would otherwise
    /// keep the crop or put the brush down as well.
    fn keys_are_taken(&self, ctx: &egui::Context) -> bool {
        self.question_open() || self.typing || text_edit_focused(ctx)
    }

    /// The save dialog is up now. `dialog_up` is what it was when the
    /// frame began, and is a frame late in the frame the dialog opens.
    fn dialog_is_open(&self) -> bool {
        matches!(self.dialog.state(), DialogState::Open)
    }

    fn question_open(&self) -> bool {
        self.pending_leave.is_some()
            || self.pending_replace.is_some()
            || self.dialog_up
            || self.dialog_is_open()
            || self.unlock.open()
            || self.contact.modal()
    }

    /// Start the export to `path`, which is settled.
    fn export_now(&mut self, path: PathBuf) {
        if self.session.is_none() {
            self.release_save();
            return;
        }
        // The last door before the file: whatever name a dialog handed
        // back, the store build writes the TIFF and the negative after
        // the purchase alone.
        if self.unlock.locked() && unlock::is_paid(self.export_kind == ExportKind::Linear, &path) {
            self.release_save();
            self.unlock.ask();
            return;
        }
        // The linear negative writes its mask beside it, a file no dialog
        // named. The sandbox allows that only inside the folder grant.
        if self.export_kind == ExportKind::Linear && !self.linear_is_dng() && !self.may_write_beside(&path) {
            self.log(format!(
                "the mask beside {} may not be written there: the program has no right to that folder, \
                 only to the file named. Save inside the folder opened through Open for the mask",
                path.display()
            ));
        }
        // The file is the negative as the recipe has it: spots still on
        // their way are taken off first, and the export starts after.
        if self.spots_failed() {
            self.busy = None;
            self.release_save();
            self.log(format!(
                "Export stopped: spotting failed. Retry or undo the change before writing {}",
                path.display()
            ));
            return;
        }
        if self.spots_unsettled() {
            if let Some(s) = &self.session {
                self.busy = Some("exporting".into());
                self.export_waiting = Some((s.path.clone(), path));
            }
            return;
        }
        let Some(s) = &self.session else {
            self.release_save();
            return;
        };
        match self.export_kind {
            ExportKind::Print => {
                self.busy = Some("exporting".into());
                self.heavy.send(Job::Export {
                    session: Arc::clone(s),
                    weights: self.weights(),
                    plate: self.plate_view(),
                    // The recipe as the file beside the RAW has it, its
                    // 90° turns a number: the print carries them out on
                    // the file's orientation and says this recipe.
                    recipe: {
                        let mut recipe = self.edit.recipe.clone();
                        let mut develop = recipe.develop.unwrap_or_default();
                        develop.distortion = self.distortion;
                        recipe.develop = Some(develop);
                        recipe
                    },
                    file: self.file_options(),
                    strips: self.export_strips,
                    path,
                });
            }
            ExportKind::Linear => {
                let plate = self.linear_is_dng();
                self.busy = Some("exporting".into());
                let recipe = self.print_recipe();
                self.heavy.send(Job::ExportLinear {
                    session: Arc::clone(s),
                    weights: self.weights(),
                    plate,
                    framing: mimizan_core::linear::Framing {
                        orientation: self.export_orientation(),
                        angle: recipe.angle,
                        crop: recipe.crop,
                        distortion: s.negative.info.distortion.clone(),
                        correct: mimizan_core::distortion::asked(&recipe),
                    },
                    path,
                });
            }
        }
    }

    /// ", straightened +1.20°" for the hover texts; nothing at zero.
    fn straighten_text(&self) -> String {
        let a = self.edit.recipe.angle;
        if straighten::turns(a) {
            format!(", straightened {a:+.2}°")
        } else {
            String::new()
        }
    }

    /// The linear export is a DNG in the plate process of a Bayer file.
    fn linear_is_dng(&self) -> bool {
        self.edit.plate.is_some() && self.session.as_ref().is_some_and(|s| !s.is_mono())
    }

    /// The TIFF belongs next to the RAW. With no file open, the sheet's
    /// folder is the place. The process working directory is not used.
    fn export_directory(&self) -> Option<PathBuf> {
        let beside_the_file =
            self.session.as_ref().and_then(|s| s.path.parent()).filter(|p| p.is_dir()).map(Path::to_path_buf);
        beside_the_file.or_else(|| self.folder.as_ref().map(|f| f.path.clone()).filter(|p| p.is_dir()))
    }

    fn open(&mut self, path: PathBuf) {
        // Absolute like the sheet's entries, so the tile lights up.
        let path = browser::readable_path(&path);
        let step = open_step(
            self.session.as_ref().map(|s| s.path.as_path()),
            self.released.as_ref().map(|r| r.path.as_path()),
            &path,
            self.should_ask_to_save(),
        );
        match step {
            OpenStep::Stay => {}
            OpenStep::Ask => self.pending_leave = Some(Leave::Open(path)),
            OpenStep::Open => self.start_open(path),
        }
    }

    /// Open `path` although it may be the file on the stage: the way it
    /// is opened has changed (a Bayer demosaic), so it is another picture.
    /// picture, with another recipe beside it. An unsaved recipe is asked
    /// about first, as for any other file.
    fn open_anew(&mut self, path: PathBuf) {
        let path = browser::readable_path(&path);
        if self.should_ask_to_save() {
            self.pending_leave = Some(Leave::Open(path));
        } else {
            self.start_open(path);
        }
    }

    fn start_open(&mut self, path: PathBuf) {
        self.busy = Some(format!("opening {}", path.display()));
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            // The folder just asked for is not on screen yet. Asking again
            // would empty the sheet for a spelling `canonicalize` differs on.
            let same = browser::folder_is_asked(
                self.folder.as_ref().map(|f| f.path.as_path()),
                self.folder_asked.as_deref(),
                parent,
            );
            if !same {
                self.set_folder(parent);
            }
        }
        self.current_path = Some(path.clone());
        // The size the browser read for this file, when it has. An X-Trans
        // tile is the conversion, not a Bayer development.
        let target = self
            .folder
            .as_ref()
            .and_then(|f| f.entries.iter().find(|e| e.path == path))
            .and_then(|e| e.meta.as_ref())
            .map(|m| (m.width, m.height, m.xtrans));
        let current = self.session.as_ref().map(|s| develop_memory(&s.frame));
        if let Some(need) = opening_memory(
            target,
            current,
            self.bayer_amaze || self.bayer_rcd || self.bayer_lmmse || self.bayer_dcb || self.bayer_dht,
            self.bayer_lmmse,
            self.bayer_dht,
            self.xtrans_markesteijn,
        ) {
            self.make_room(need);
        }
        // The worker takes the development from the recipe beside the
        // file it reads, which may be the DNG beside this one. Only the
        // edit's own file comes back as the panel has it; a file without
        // a development takes the bands last chosen.
        let own = self
            .developed_path()
            .filter(|p| !self.contact.reloading(p))
            .map(|p| (p.to_path_buf(), self.develop_params()));
        self.heavy.send(Job::Open {
            path,
            panel: Panel {
                own,
                bands: self.bands_kept,
                film: self.film_kept,
                chroma_noise: self.chroma_noise_kept,
                distortion: self.distortion_kept,
            },
            cameras_dir: self.cameras_dir.clone(),
            bayer_amaze: self.bayer_amaze,
            bayer_rcd: self.bayer_rcd,
            bayer_lmmse: self.bayer_lmmse,
            bayer_dcb: self.bayer_dcb,
            bayer_dht: self.bayer_dht,
            xtrans_markesteijn: self.xtrans_markesteijn,
            xtrans_passes: self.xtrans_passes,
            xtrans_suppression: self.xtrans_suppression,
        });
    }

    /// Let the session go before a development of `need` bytes when that
    /// would not fit in the free memory beside it. The worker checks the
    /// real frame once it is decoded, and sends the job back if it still
    /// does not fit (`Event::Refused`). The picture stays on screen as its
    /// texture, dressed as it was, until the new one arrives; the `Opened`
    /// event finds the path in `released`.
    fn make_room(&mut self, need: u64) {
        if self.session.is_none() {
            return;
        }
        let available = available_memory();
        if !must_make_room(need, available) {
            return;
        }
        self.release_session(format!(
            "to make room: a development holds about {}, {} is free",
            memory_text(need),
            memory_text(available)
        ));
    }

    /// Drop the session so its planes are freed, keeping its picture on
    /// the stage with the rings and the crosshair it has now. `why`
    /// completes "<file> let go ". The measurement of this picture is
    /// dropped first: its thread ends at the next check, and the result
    /// is not applied to the picture that follows. A new file arms its
    /// own. The preview thread is told to forget what it kept. A picture
    /// it is already painting finishes; one that has not been started
    /// is not started, so those planes are free for the development.
    fn release_session(&mut self, why: String) {
        let Some(s) = self.session.as_ref() else { return };
        let (path, develop, mono) = (s.path.clone(), file_development(s), s.is_mono());
        let name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        self.peak_measure = None;
        self.log(format!("{name} let go {why}"));
        // The dress first, while the session can still measure the rings.
        self.hold_dress();
        self.released = Some(Released { path, develop, mono });
        self.session = None;
        self.preview.forget();
    }

    /// The file the edit belongs to: the session's, or the one let go for
    /// room while its development is under way.
    fn developed_path(&self) -> Option<&Path> {
        match (&self.session, &self.released) {
            (Some(s), _) => Some(&s.path),
            (None, Some(r)) => Some(&r.path),
            (None, None) => None,
        }
    }

    /// What the file the edit belongs to was developed with, as its
    /// recipe file carries it. `None` for a monochrome sensor, and when
    /// no file is open.
    fn developed_with(&self) -> Option<Develop> {
        match (&self.session, &self.released) {
            (Some(s), _) => file_development(s),
            (None, Some(r)) => r.develop,
            (None, None) => None,
        }
    }

    /// The film the picture on the stage was developed as, if it was.
    fn shown_film(&self) -> Option<FilmKind> {
        self.session.as_ref().and_then(|s| s.negative.info.film.as_ref().map(|f| f.kind))
    }

    /// Another file is on its way: an open was started, and its file is
    /// not the one on the stage. The edit of the picture shown waits.
    fn another_file_on_the_way(&self) -> bool {
        another_file_on_the_way(self.busy.is_some(), self.current_path.as_deref(), self.developed_path())
    }

    /// The re-development "Apply" asked for, sent now that no panel holds
    /// a clone of the session.
    fn start_redevelop(&mut self) {
        let Some(develop) = self.redevelop.take() else { return };
        let Some(source) = self.session.as_ref().map(|s| Redevelop::of(s)) else {
            self.busy = None;
            return;
        };
        let need = develop_memory(&source.frame);
        self.make_room(need);
        self.heavy.send(Job::Redevelop { source, develop });
    }

    /// The worker could not hold the development. With the session still
    /// here its planes are what stands in the way: let it go and send the
    /// job once more. Already gone, there is nothing left to free, and the
    /// message is the answer.
    fn retry_refused(&mut self, job: Box<Job>, message: String) {
        if self.session.is_some() && job.developed_path().is_some() {
            self.release_session("after the worker refused: ".to_string() + &message);
            let name = job
                .developed_path()
                .and_then(|p| p.file_name())
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            self.busy = Some(format!("opening {name} again"));
            self.heavy.send(*job);
            return;
        }
        // Nothing of this program's is left to free.
        self.contact.failed_reload(&message);
        self.log(format!("error: {message}. Close other programs and open it again"));
        self.busy = None;
        self.release_save_after_failure();
        self.picture_gone_if_released();
    }

    /// A picture let go for room is gone with its texture once the job it
    /// made room for has failed. `current_path` is still that job's file;
    /// afterwards it is the file the edit belongs to, so the sheet points
    /// at what is left and not at the failure.
    fn picture_gone_if_released(&mut self) {
        if self.released.is_some() {
            self.released = released_after_failure(self.released.take(), self.current_path.as_deref());
            self.texture = None;
            self.shown_picture = None;
            self.detail_texture = None;
            self.detail_rect = None;
            self.held_dress = None;
            self.held_loupe = None;
            self.loupe_tex = None;
        }
        self.current_path = self.developed_path().map(Path::to_path_buf);
    }

    /// Controls back to the session's defaults; the negative stays. A new
    /// file starts a new history; on the same file the reset is one step.
    fn reset(&mut self, fresh: bool) {
        self.export_warned = None;
        let weights = self.session.as_ref().map(|s| s.default_weights()).unwrap_or_default();
        let mut e = Edit::new(weights);
        // The process is a mode, not a control: a reset keeps it, and a
        // fresh file opens in the process the darkroom is in.
        if self.session.as_ref().is_some_and(|s| !s.is_mono()) && self.plate_default {
            e.plate = Some(self.plate_last);
        }
        // The edit first: `set_edit` gives the defaults their sheet (the
        // picture's pixels, 1:1), and a fresh history starts on that.
        self.set_edit(e);
        if fresh {
            self.history = History::new(self.edit.clone());
            // A pipette armed on the previous file is not meant for this one.
            self.pick_card = false;
            self.pick_base = false;
            self.card_status = None;
        }
        // The baseline stays the recipe the file was opened with. Reset is a
        // different development, so closing or opening another file still asks.
        // The file next to the RAW is written only when that question is saved.
        self.tex_rotation = 0;
        self.keep_scale = None;
        // Sharpening and the peak are off in every measurement. The tone,
        // the crop, the angle, the burns, the place and the mix are not,
        // and a reset puts those back. A measurement of the development
        // before that is dropped and another armed, so the reset print
        // has a target of its own. One that already reads what the reset
        // leaves is that measurement: a second reset does not start
        // another. A fresh file arms its own after this. One that has
        // landed stays.
        let running = self.peak_measure.is_some();
        let same = self.peak_measure.as_ref().is_some_and(|(was, _)| self.peak_current(was));
        if fresh || peak_rearm_after_reset(running, same) {
            self.peak_measure = None;
            self.peak_arm = !fresh
                && self.peak_measured.is_none()
                && self.session.is_some()
                && self.screenshot_to.is_none();
        } else {
            self.peak_arm = false;
        }
        self.peak_held = true;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.close_crop();
        self.close_burn();
        self.close_spot();
        // The easel's own state goes with the development: the draft
        // straighten and the chosen sheet, so the toolbar says what the
        // picture is.
        self.angle_draft = 0.0;
        self.crop_format = PaperFormat::R8x10;
        self.crop_turned = false;
    }

    /// The recipe file next to the RAW the edit belongs to. A file that
    /// is still opening is not this one: the picture on the stage is.
    fn recipe_sidecar(&self) -> Option<PathBuf> {
        let shown = self.developed_path()?;
        let on_the_way = self.current_path.as_deref().unwrap_or(shown);
        shown_recipe(shown, on_the_way)
    }

    /// Read a recipe file into the edit, as the window prints it
    /// (`recipe_for_window`). Returns the recipe as the file has it.
    fn load_recipe(&mut self, path: &Path) -> Option<Recipe> {
        match Recipe::load(path) {
            Ok(read) => {
                let (mut r, changed) = recipe_for_window(read.clone());
                if let Tone::Look(l) = &r.curve {
                    self.log(format!("recipe prints through the look \"{}\", not on paper", l.name));
                }
                let mut e = self.edit.clone();
                // A monochrome sensor has no mix and no plate; the file's
                // entries, if any, are dropped.
                if self.session.as_ref().is_some_and(|s| s.is_mono()) {
                    r.mix = None;
                    r.plate = None;
                }
                e.take_recipe(r);
                self.set_edit(e);
                self.follow_process();
                self.close_crop();
                self.note_peak_source();
                self.log(format!("loaded recipe {}", path.display()));
                if !changed.is_empty() {
                    self.log(format!(
                        "the recipe is not printed as it is written: {}. Leaving the file asks whether \
                         to save it so",
                        changed.join(", ")
                    ));
                }
                Some(read)
            }
            Err(e) => {
                self.log(format!(
                    "recipe not loaded: {e}. The file stays as it is; saving a new recipe keeps it \
                     under another name"
                ));
                self.unread_recipe = Some((path.to_path_buf(), e.to_string()));
                None
            }
        }
    }

    /// The recipe as the file beside the RAW gets it: the print, and
    /// what the negative under it was made with, the development, the
    /// mix and the plate.
    fn recipe_for_file(&self) -> Recipe {
        let mut r = self.edit.recipe_for_file(self.developed_with());
        // A monochrome sensor's file that is a film negative names its
        // development, and has no mix and no plate for all that.
        let mono = match (&self.session, &self.released) {
            (Some(s), _) => s.is_mono(),
            (None, Some(released)) => released.mono,
            (None, None) => false,
        };
        if mono {
            r.mix = None;
            r.plate = None;
        }
        r
    }

    fn save_recipe(&mut self, path: &Path) {
        let r = self.recipe_for_file();
        // What is written is what `Recipe::load` reads again. A recipe it
        // would refuse is refused here, while the edit is still on screen.
        if let Err(e) = r.validate_for_strips() {
            self.say_save_failed(path, &e);
            return;
        }
        let sidecar = self.recipe_sidecar().as_deref() == Some(path);
        // The file under this name was never read: it is not this
        // recipe's earlier state, and is kept. One that has changed
        // since is someone else's, and is kept the same way as that.
        let unread = self.unread_recipe.as_ref().is_some_and(|(p, _)| p == path);
        if unread && sidecar && !sidecar_changed(path, &self.recipe_seen) {
            let kept = match set_aside_unread(path) {
                Ok(kept) => kept,
                Err(e) => {
                    self.log(format!(
                        "recipe not saved: {} could not be read and could not be moved out of the way: {e}",
                        path.display()
                    ));
                    return;
                }
            };
            match r.save(path) {
                Ok(()) => {
                    self.unread_recipe = None;
                    self.recipe_kept = None;
                    self.recipe_seen = seen_of(path);
                    match kept {
                        Some(kept) => self.log(format!(
                            "saved recipe {}; the one that could not be read is kept as {}",
                            path.display(),
                            kept.display()
                        )),
                        None => self.log(format!("saved recipe {}", path.display())),
                    }
                    self.recipe_baseline = r;
                }
                Err(e) => self.say_save_failed(path, &e),
            }
            return;
        }
        // The sidecar is written when it is still the file this window
        // read. A save under some other name is not that file.
        let stored = if sidecar {
            store_recipe(path, &mut self.recipe_seen, &r)
        } else {
            r.save(path).map(|()| Stored::Saved)
        };
        match stored {
            Ok(Stored::Saved) => {
                if unread {
                    self.unread_recipe = None;
                }
                self.log(format!("saved recipe {}", path.display()));
                if sidecar {
                    self.recipe_baseline = r;
                    self.recipe_kept = None;
                }
            }
            Ok(Stored::Kept(kept)) => {
                self.recipe_kept = Some(kept.clone());
                self.log(changed_by_another(&kept));
            }
            Err(e) => self.say_save_failed(path, &e),
        }
    }

    /// The last log line is on the toolbar: a refused write says where
    /// and why, not only that it failed. On a sandboxed Mac a RAW dropped
    /// or opened on its own brings no right to its folder; the Open button does.
    fn say_save_failed(&mut self, path: &Path, e: &mimizan_core::Error) {
        match e {
            mimizan_core::Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
                self.log(format!(
                    "recipe not saved: no permission to write in {}{}",
                    path.parent().unwrap_or(path).display(),
                    if sandboxed() { " (open the folder through Open to allow it)" } else { "" }
                ));
            }
            other => self.log(format!("recipe not saved: {other}")),
        }
    }

    /// Whether the program may write beside the file: inside the sandbox
    /// only within the open folder or the folder the picture still holds;
    /// elsewhere always, as far as this can tell without trying.
    fn may_write_beside(&self, path: &Path) -> bool {
        let in_open = self.grant_root().is_some_and(|root| grant_covers(path, &root));
        let in_picture = self.picture_grant_root().is_some_and(|root| grant_covers(path, &root));
        beside_is_allowed(sandboxed(), in_open, in_picture)
    }

    /// The folder a picture kept after the browser moved on. Absent outside
    /// a sandbox.
    fn picture_grant_root(&self) -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        if sandboxed() {
            return self.session_grant.as_ref().map(|g| g.path().to_path_buf());
        }
        None
    }

    /// A session let go for room still has its recipe on the edit, so the
    /// question is asked for it as for one that is held.
    fn should_ask_to_save(&self) -> bool {
        self.screenshot_to.is_none()
            && recipe_needs_saving(
                self.developed_path().is_some(),
                &self.recipe_for_file(),
                &self.recipe_baseline,
            )
    }

    /// The window was asked to close. An export on its way is written
    /// out first: the program ends with the window and the file would
    /// stay cut off. A changed recipe stays until the question is
    /// answered. An unattended screenshot is never asked.
    fn guard_close(&mut self, ctx: &egui::Context) {
        let requested = ctx.input(|i| i.viewport().close_requested());
        if self.contact.running() {
            if requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_waits = true;
                self.contact.cancel();
            }
            return;
        }
        if self.screenshot_to.is_some() {
            return;
        }
        let writing = self.heavy.writing() || self.export_waiting.is_some();
        match close_step(requested, self.close_allowed, self.close_waits, writing, self.should_ask_to_save())
        {
            CloseStep::Stay => {}
            CloseStep::Wait => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_waits = true;
                self.log(
                    "the export is still being written: the window closes when the file is whole. \
                     Close once more to close now and leave the file cut off",
                );
            }
            CloseStep::Ask => {
                if requested {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
                self.close_waits = false;
                self.pending_leave = Some(Leave::Quit);
            }
            CloseStep::Close => {
                self.close_waits = false;
                if !requested {
                    self.follow_leave(ctx, Leave::Quit);
                }
            }
        }
    }

    fn follow_leave(&mut self, ctx: &egui::Context, leave: Leave) {
        match leave {
            Leave::Open(path) => self.start_open(path),
            Leave::Quit => {
                self.close_allowed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn answer_save(&mut self, ctx: &egui::Context, leave: Leave, choice: SaveChoice) {
        let saved = if choice == SaveChoice::Save {
            let Some(path) = self.recipe_sidecar() else {
                self.log("recipe not saved: no negative open");
                return;
            };
            self.save_recipe(&path);
            self.recipe_for_file() == self.recipe_baseline
        } else {
            false
        };
        // A refused save leaves the baseline where it was, so the question
        // stays up. The picture shown is still the developed file: an open
        // that finished during the question has not landed.
        let answer = answered(choice, saved);
        if !matches!(choice, SaveChoice::Save) || answer.proceed {
            self.pending_leave = None;
        }
        if answer.proceed {
            self.follow_leave(ctx, leave);
        }
    }

    fn save_prompt(&mut self, ctx: &egui::Context) {
        let Some(leave) = self.pending_leave.clone() else { return };
        let when = match &leave {
            Leave::Quit => "before closing",
            Leave::Open(_) => "before opening another negative",
        };
        let mut choice = None;
        // Inside the sandbox a RAW that came on its own has no folder the
        // program may write in: the button says so instead of failing.
        let writable = self.recipe_sidecar().is_some_and(|p| self.may_write_beside(&p));
        egui::Modal::new(egui::Id::new("save_recipe")).show(ctx, |ui| {
            ui.set_min_width(320.0);
            ui.label(format!("Save the recipe next to the RAW {when}?"));
            if let Some(kept) = &self.recipe_kept {
                ui.set_max_width(460.0);
                ui.add_space(6.0);
                ui.label(changed_sentence(kept));
            } else if let Some((path, why)) = &self.unread_recipe {
                ui.set_max_width(460.0);
                ui.add_space(6.0);
                ui.label(format!(
                    "{} is already there and could not be read ({why}). Save keeps it as \
                     {}.unread and writes the new recipe.",
                    file_label(path),
                    file_label(path)
                ));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(writable, egui::Button::new("Save"))
                    .on_disabled_hover_text(
                        "The program may not write in this file's folder. Open the folder through \
                         Open, then save.",
                    )
                    .clicked()
                {
                    choice = Some(SaveChoice::Save);
                }
                if ui.button("Don't save").clicked() {
                    choice = Some(SaveChoice::Discard);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(SaveChoice::Cancel);
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                choice = Some(SaveChoice::Cancel);
            }
        });
        if let Some(choice) = choice {
            self.answer_save(ctx, leave, choice);
        }
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
        self.take_listing();
        // An open that finished while the question was up is taken now
        // that it has been answered, before anything newer in the queue.
        let mut queued = Vec::new();
        if self.pending_leave.is_none() {
            if let Some(ev) = self.held_open.take() {
                queued.push(ev);
            }
        }
        while self.held_open.is_none() {
            let Some(ev) = self.heavy.poll() else { break };
            if self.pending_leave.is_some()
                && !taken_while_asked(self.another_file_on_the_way(), from_heavy(&ev))
            {
                self.held_open = Some(ev);
                break;
            }
            queued.push(ev);
        }
        for ev in queued {
            match ev {
                Event::Status(s) => self.busy = Some(s),
                Event::Opened(s) => {
                    let opened = s.path.clone();
                    let xtrans_ours = crate::fuji::dng_is_ours(&opened);
                    let xtrans_mosaic = mimizan_cli::xtrans_dng::is_mosaic(&opened);
                    // A scan already under way might have seen only the RAF.
                    // Restart that scan, but never redirect a user who has
                    // since navigated to another folder.
                    let other = self.current_path.as_deref() != Some(opened.as_path());
                    if other {
                        if let Some(parent) = opened.parent().filter(|p| !p.as_os_str().is_empty()) {
                            if self.folder_list.is_some() && self.folder_asked.as_deref() == Some(parent)
                                || self.folder_list.is_none() && self.folder.is_none()
                            {
                                self.set_folder(parent);
                            }
                        }
                    }
                    if other {
                        if let Some(asked) = self.current_path.clone() {
                            if let Some(folder) = self.folder.as_mut() {
                                if xtrans_ours && folder.show_instead(&asked, &opened, self.sort) {
                                    self.contact.converted(&asked, &opened);
                                    self.listing_unsent = true;
                                }
                            }
                        }
                        self.current_path = Some(opened);
                    }
                    let released = self.released.take();
                    let fresh = self.contact.finish_reload(&s.path)
                        || opened_is_fresh(
                            self.session.as_ref().map(|old| old.path.as_path()),
                            released.as_ref().map(|r| r.path.as_path()),
                            &s.path,
                        );
                    if fresh {
                        // Before the session and the edit are the new file's:
                        // the rings are measured against the old session's size.
                        self.hold_dress();
                        // A preview of the old file still on its way is not
                        // this file's picture: it must not land on the stage
                        // and let the rings go. The next request is numbered
                        // above every one sent so far.
                        self.picture_gen = self.generation + 1;
                    }
                    let t = &s.negative.info.timing;
                    let name =
                        s.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    if let Some(note) = &s.note {
                        self.log(format!("{name}: {note}"));
                    }
                    let (sw, sh) = s.size();
                    self.log(if s.is_mono() {
                        format!("{name}: decode {} ms, ingest {} ms, {}x{}", t.decode_ms, t.ingest_ms, sw, sh)
                    } else {
                        format!(
                            "{name}: decode {} ms, ingest {} ms, separate {} ms ({} rounds), {}x{}",
                            t.decode_ms, t.ingest_ms, t.separate_ms, s.negative.info.rounds, sw, sh
                        )
                    });
                    let developed_with = s.develop;
                    self.xtrans_ours = xtrans_ours;
                    self.xtrans_mosaic = xtrans_mosaic;
                    self.session = Some(s);
                    self.spot_refused = None;
                    if fresh {
                        self.log_shared_recipe();
                        // The panel shows this file's development, not
                        // the one the file before was left with.
                        self.show_development(developed_with);
                        self.cross_drag = false;
                        self.sharpen_at = Some([0.5, 0.5]);
                        self.loupe_key = None;
                        self.held_loupe = None;
                        self.loupe_tex = None;
                        self.loupe_size = [0, 0];
                        self.reset(true);
                        // A recipe saved next to the file comes back with it.
                        self.unread_recipe = None;
                        self.recipe_kept = None;
                        let mut read = None;
                        if let Some(p) = self.recipe_sidecar().filter(|p| p.is_file()) {
                            read = self.load_recipe(&p);
                            self.history = History::new(self.edit.clone());
                        }
                        self.recipe_seen =
                            self.recipe_sidecar().as_deref().map(seen_of).unwrap_or(Seen::Absent);
                        if self.screenshot_to.is_some()
                            && std::env::var_os("MIMIZAN_SCREENSHOT_ZONES").is_some()
                        {
                            // Moved exposures in the unattended capture.
                            self.edit.recipe.curve = Tone::Paper(SplitGrade::new(0.25, -0.5));
                        }
                        if let Some(mm) = self
                            .screenshot_to
                            .as_ref()
                            .and_then(|_| std::env::var("MIMIZAN_SCREENSHOT_BORDER").ok())
                            .and_then(|v| v.parse::<f64>().ok())
                        {
                            // A paper border in the unattended capture,
                            // around the whole picture: the sheet is the
                            // pixels plus the border.
                            self.edit.recipe.border_mm = mm.clamp(0.0, 100.0);
                            self.edit.recipe.size = self.sheet_of_pixels(self.edit.recipe.frame_px());
                        }
                        if self.screenshot_to.is_some()
                            && std::env::var_os("MIMIZAN_SCREENSHOT_UNLOCK").is_some()
                        {
                            // The purchase question in the unattended
                            // capture. A build without the store has none.
                            self.unlock.ask();
                        }
                        if let Some(filters) = self
                            .screenshot_to
                            .as_ref()
                            .and_then(|_| std::env::var("MIMIZAN_SCREENSHOT_PLATE").ok())
                            .and_then(|v| PlateFilters::parse(&v))
                        {
                            // The plate in the unattended capture.
                            self.edit.plate = Some(PlateParams { filters, ..PlateParams::default() });
                            self.follow_process();
                        }
                        if let Some(which) =
                            self.screenshot_to.as_ref().and(std::env::var_os("MIMIZAN_SCREENSHOT_BURN"))
                        {
                            // Two strokes in the unattended capture, the brush
                            // open on the stage: a dodge of the hand in the
                            // lower left, a burn of the card pushed into the sky.
                            // `=card` opens the card instead of the hand.
                            if which == "card" {
                                self.brush.tool = Tool::Card;
                            }
                            let mut dodge = self.brush;
                            dodge.hand.stops = -0.5;
                            let mut sky = self.brush;
                            sky.card.stops = 1.0;
                            sky.card.light = Light::Soft;
                            self.edit.recipe.burns = vec![
                                dodge.hand_stroke(vec![[-0.3, 0.12], [-0.22, 0.16], [-0.12, 0.14]]),
                                sky.card_stroke((0.0, -0.1), (0.0, -0.25)),
                            ];
                            self.arm_burn();
                            self.burn_locked = false;
                        }
                        // A film negative that brings no recipe starts at
                        // the pair it measures for, and that is the state
                        // the file opened in: leaving it asks nothing.
                        self.refresh_film();
                        self.film_shown = self.shown_film();
                        if read.is_none() && self.film_shown.is_some() {
                            self.meter_film();
                            self.history = History::new(self.edit.clone());
                        }
                        self.recipe_baseline = baseline_after_open(self.recipe_for_file(), read.as_ref());
                    } else if self.shown_film() != self.film_shown {
                        // Developed again as a film, as another film, or as
                        // the scene: the exposures of the one do not print
                        // the other. Measure, or go back to the base print.
                        self.refresh_film();
                        self.film_shown = self.shown_film();
                        if self.film_shown.is_some() {
                            self.meter_film();
                        } else if let Some(split) = self.edit.recipe.curve.as_paper_mut() {
                            *split = SplitGrade::default();
                            self.edit.lamps = [0.0; 2];
                        }
                    }
                    // A re-development has new pixels: the measured radius
                    // belongs to the old ones.
                    if fresh {
                        self.note_peak_source();
                    } else {
                        self.note_redeveloped();
                    }
                    self.busy = None;
                    self.last_view = None;
                }
                Event::Exported { path, width, height, ms } => {
                    self.log(format!("wrote {} ({width}x{height}) in {ms} ms", path.display()));
                    self.busy = None;
                    // The file is whole. The save panel's address can go.
                    self.release_save();
                }
                Event::Refused { job, message } => self.retry_refused(job, message),
                Event::Failed(e) => {
                    self.contact.failed_reload(&e);
                    self.log(format!("error: {e}"));
                    self.busy = None;
                    self.release_save_after_failure();
                    // A failed open leaves the previous picture on the stage;
                    // the sheet must point at that one, not at the failure.
                    // A picture let go for room is gone with its texture.
                    self.picture_gone_if_released();
                }
            }
        }
        if let Some(r) = self.loupe.poll() {
            self.accept_loupe(ctx, r);
        }
        self.poll_peak();
        for r in self.thumbs.poll() {
            if let Some(f) = &mut self.folder {
                let path = r.path.clone();
                f.take_thumb(r);
                if self.contact.open {
                    if let Some(i) = f.index_of(&path) {
                        self.contact.index.note_meta(&f.entries[i]);
                    }
                }
            }
        }
        for mut r in self.preview.poll() {
            if r.generation < self.shown_generation {
                continue;
            }
            // Painted before the last spot: this file still, by its id of then.
            if let Some((_, new)) = self.renumbered.filter(|&(old, _)| old == r.session) {
                r.session = new;
            }
            self.shown_generation = r.generation;
            if let Some(msg) = r.failed {
                if r.generation != self.generation
                    || !self.session.as_ref().is_some_and(|s| s.id == r.session)
                {
                    continue;
                }
                if self.shown_picture != self.preview_picture || self.held_dress.is_some() {
                    // Never leave the previous photograph under the new
                    // name. Retry must ask for a full picture, not a patch.
                    self.preview.forget();
                    self.texture = None;
                    self.detail_texture = None;
                    self.detail_rect = None;
                    self.shown_picture = None;
                    self.held_dress = None;
                }
                if self.screenshot_to.is_some() {
                    tracing::error!("screenshot: preview failed: {msg}");
                    self.screenshot_state = 3;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                self.log(format!("preview failed: {msg}"));
                continue;
            }
            self.accept_preview(ctx, r);
        }
        let dropped: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if let Some(p) = dropped.into_iter().next().filter(|_| self.can_browse_sheet()) {
            if p.is_dir() {
                self.browse_folder(&p);
            } else if self.busy.is_none() {
                // Not behind a question or the save dialog: the answer
                // would then be about this file, and the export under the
                // name offered for the one before.
                if self.contact.open {
                    self.leave_sheet();
                }
                self.open(p);
            }
        }
        self.screenshot_step(ctx);
    }

    /// The histograms on screen are the picture's. A stroke being painted
    /// does not count, and the bars already up stay.
    fn histograms_settled(&self) -> bool {
        let burn_live = matches!(self.burn_drag, Some(BrushDrag::Paint { .. } | BrushDrag::Push { .. }));
        histograms_of_the_picture(
            self.session.is_some(),
            self.preview_generation,
            self.hist_generation,
            burn_live,
        )
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot_to.clone() else { return };
        match self.screenshot_state {
            // Wait until a preview is on screen, or until the open has
            // failed or there was nothing to open: the capture then shows
            // the empty stage instead of never happening.
            0 if self.busy.is_none()
                && (self.texture.is_some() || self.session.is_none())
                && self.histograms_settled() =>
            {
                if std::env::var_os("MIMIZAN_SCREENSHOT_1TO1").is_some() {
                    self.zoom_to_1to1 = true;
                    self.screenshot_state = 4;
                } else {
                    self.screenshot_state = 1;
                }
                ctx.request_repaint();
            }
            // A small negative is already full resolution in the fit
            // texture. After the zoom is applied it needs no extra tile.
            4 if !self.zoom_to_1to1 && self.wanted_detail == self.detail_rect => {
                self.screenshot_state = 1;
                ctx.request_repaint();
            }
            4 => ctx.request_repaint(),
            // One extra frame so the texture is painted before the capture.
            // An open print box is waited for as well: its own worker
            // renders it, and it lands after the preview.
            1 if !(self.loupe_open && self.loupe_shown != self.loupe_sent) => {
                self.screenshot_state = 2;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            1 => ctx.request_repaint(),
            2 => {
                let shot = ctx.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Screenshot { image, .. } => Some(Arc::clone(image)),
                        _ => None,
                    })
                });
                if let Some(img) = shot {
                    let [w, h] = img.size;
                    // `MIMIZAN_SCREENSHOT_WIDTH`: scaled to that width for
                    // a document. A `.jpg` has no alpha.
                    let width =
                        std::env::var("MIMIZAN_SCREENSHOT_WIDTH").ok().and_then(|v| v.parse::<u32>().ok());
                    let res = image::RgbaImage::from_raw(w as u32, h as u32, img.as_raw().to_vec())
                        .ok_or_else(|| anyhow::anyhow!("screenshot buffer"))
                        .and_then(|im| {
                            let mut im = image::DynamicImage::ImageRgba8(im);
                            if let Some(tw) = width.filter(|tw| *tw > 0 && *tw < im.width()) {
                                let th =
                                    (u64::from(im.height()) * u64::from(tw) / u64::from(im.width())) as u32;
                                im = im.resize_exact(tw, th.max(1), image::imageops::FilterType::Lanczos3);
                            }
                            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg")) {
                                im = image::DynamicImage::ImageRgb8(im.to_rgb8());
                            }
                            im.save(&path).map_err(Into::into)
                        });
                    match res {
                        Ok(()) => tracing::info!("screenshot {}", path.display()),
                        Err(e) => tracing::error!("screenshot: {e}"),
                    }
                    self.screenshot_state = 3;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            _ => {}
        }
    }

    /// The exposure both pictures are made from. The crosshair is absent,
    /// so moving the box does not change this.
    fn shared_picture(&self) -> Option<SharedPicture> {
        let session = self.session.as_ref()?;
        let r = &self.edit.recipe;
        Some(SharedPicture {
            session: session.id,
            weights: self.weights(),
            tone: r.curve.clone(),
            place: r.place,
            rotation: self.rotation(),
            angle: self.view_angle(),
            crop: if self.crop_open { None } else { r.crop },
            plate: self.plate_view(),
        })
    }

    fn accept_preview(&mut self, ctx: &egui::Context, r: PreviewResult) {
        // A paint already running when the session was released can
        // finish even if no newer exposure was ever requested.
        if r.generation < self.picture_gen || self.session.as_ref().is_none_or(|s| s.id != r.session) {
            return;
        }
        let shows_picture = r.image.is_some();
        let latest = r.generation == self.generation;
        self.apply_preview(ctx, r);
        // The paint of this generation has already read the spotted film.
        // An older result must not drop that list: the next paint still
        // needs it.
        if latest {
            if let Some(s) = self.session.as_mut().and_then(Arc::get_mut) {
                s.spots.clear_touch();
            }
        }
        if shows_picture {
            // The stage shows this session's pixels: the edit's dress fits them.
            self.held_dress = None;
            self.shown_picture = self.preview_picture.clone();
            if let Some(tile) = self.held_loupe.take() {
                self.accept_loupe(ctx, tile);
            }
        }
    }

    fn accept_loupe(&mut self, ctx: &egui::Context, r: LoupeResult) {
        // The last request can still be the previous negative's, even
        // though its generation matches and its pixels are still on stage.
        let (Some(session), Some(key)) = (&self.session, &self.loupe_key) else { return };
        if r.generation != self.loupe_sent || key.0 != session.id {
            return;
        }
        let matches = self.loupe_picture == self.shown_picture;
        if tile_must_wait(self.loupe_picture.is_some(), matches) {
            self.held_loupe = Some(r);
        } else {
            self.apply_loupe(ctx, r);
        }
    }

    fn apply_preview(&mut self, ctx: &egui::Context, r: PreviewResult) {
        if (r.image.is_some() || r.detail.is_some())
            && self.screenshot_to.is_some()
            && std::env::var_os("MIMIZAN_SCREENSHOT_PREVIEW_GPU").is_some()
        {
            tracing::info!("Preview: {} ({} ms)", r.backend.as_deref().unwrap_or("CPU"), r.ms);
        }
        if r.image.is_some() {
            self.preview_backend = r.backend;
            self.preview_ms = r.ms;
        } else if r.detail.is_some() {
            self.detail_backend = r.backend;
            self.detail_ms = r.ms;
        }
        if let Some(im) = r.image {
            if let Some(p) = im.patch {
                // The hand moved: this rectangle replaces itself in the
                // picture already up. The histograms stay the last count.
                let n = p.w.saturating_mul(p.h);
                let fits = p.w > 0
                    && p.h > 0
                    && im.gray.len() == n
                    && p.x.saturating_add(p.w) <= im.width
                    && p.y.saturating_add(p.h) <= im.height
                    && self.tex_size == [im.width, im.height];
                if fits {
                    if let Some(t) = &mut self.texture {
                        let img = colour_or_gray([p.w, p.h], &im.gray, im.rgb.as_deref());
                        t.set_partial([p.x, p.y], img, TextureOptions::LINEAR);
                        self.preview_generation = r.generation;
                    }
                } else if p.w > 0 {
                    self.log("preview patch was the wrong size");
                }
            } else if im.width > 0 && im.height > 0 && im.gray.len() == im.width.saturating_mul(im.height) {
                // A turned picture keeps its magnification and its centre:
                // turn the pan with it, and let the panel re-derive the zoom
                // (which is relative to "fit") from the absolute scale.
                let turns = (4 + im.rotation - self.tex_rotation) % 4;
                for _ in 0..turns {
                    self.pan = Vec2::new(-self.pan.y, self.pan.x);
                }
                if turns % 2 == 1 {
                    if let Some(f) = self.last_fit {
                        self.keep_scale = Some(f * self.zoom);
                    }
                }
                self.tex_rotation = im.rotation;
                let img = colour_or_gray([im.width, im.height], &im.gray, im.rgb.as_deref());
                let opts = TextureOptions::LINEAR;
                match &mut self.texture {
                    Some(t) if self.tex_size == [im.width, im.height] => t.set(img, opts),
                    _ => self.texture = Some(ctx.load_texture("preview", img, opts)),
                }
                self.tex_size = [im.width, im.height];
                self.texture_of = Some(r.session);
            } else {
                self.log("preview was the wrong size");
            }
            if im.patch.is_none() {
                self.hist_rgb = im.hist_rgb;
            }
            self.preview_generation = r.generation;
        }
        if let Some(h) = r.histograms {
            // Kept until a later request's counts arrive, so a picture
            // that is still being counted does not blank the bars.
            self.hist_view = h.view;
            self.hist_negative = h.negative;
            self.hist_generation = r.generation;
        }
        if let Some(d) = r.detail {
            if let Some(p) = d.patch {
                let n = p.w.saturating_mul(p.h);
                let fits = p.w > 0
                    && p.h > 0
                    && d.gray.len() == n
                    && p.x.saturating_add(p.w) <= d.ask.w
                    && p.y.saturating_add(p.h) <= d.ask.h
                    && self.detail_rect.is_some_and(|r| (r.w, r.h) == (d.ask.w, d.ask.h));
                if fits {
                    if let Some(t) = &mut self.detail_texture {
                        let img = colour_or_gray([p.w, p.h], &d.gray, d.rgb.as_deref());
                        t.set_partial([p.x, p.y], img, TextureOptions::NEAREST);
                    }
                } else if p.w > 0 {
                    self.log("detail patch was the wrong size");
                }
                return;
            }
            let n = d.ask.w.saturating_mul(d.ask.h);
            if d.ask.w == 0 || d.ask.h == 0 || d.gray.len() != n {
                self.log("detail window was the wrong size");
                return;
            }
            let img = colour_or_gray([d.ask.w, d.ask.h], &d.gray, d.rgb.as_deref());
            // One sample is one screen pixel, or one file pixel at 1:1.
            // Nearest keeps that sample; it does not blend it with a neighbour.
            let opts = TextureOptions::NEAREST;
            match &mut self.detail_texture {
                Some(t) if self.detail_rect.is_some_and(|r| (r.w, r.h) == (d.ask.w, d.ask.h)) => {
                    t.set(img, opts)
                }
                _ => self.detail_texture = Some(ctx.load_texture("detail", img, opts)),
            }
            self.detail_rect = Some(d.ask);
            self.detail_of = Some(r.session);
        }
    }

    fn apply_loupe(&mut self, ctx: &egui::Context, r: LoupeResult) {
        self.loupe_shown = r.generation;
        if r.image.width > 0 && r.image.height > 0 && r.image.gray.len() == r.image.width * r.image.height {
            let w = r.image.width;
            let h = r.image.height;
            let image = colour_or_gray([w, h], &r.image.gray, r.image.rgb.as_deref());
            self.loupe_tex = Some(ctx.load_texture("sharpen-loupe", image, TextureOptions::NEAREST));
            self.loupe_size = [w, h];
        } else {
            // Same controls are not sent again. The previous box stays
            // up; the next change of size, dpi or kernel asks once more.
            self.log("print box failed");
        }
    }

    fn request_preview_if_needed(&mut self) {
        if self.spots_wait_for_planes() {
            return;
        }
        let Some(s) = &self.session else { return };
        let view = self.view_params();
        let view_changed = self.last_view.as_ref() != Some(&view);
        let detail_changed = self.wanted_detail != self.last_detail_request;
        let inspect = self.inspect_recipe();
        let inspect_changed = self.last_inspect != inspect;
        let need = view_changed || detail_changed || (inspect_changed && self.wanted_detail.is_some());
        if !need {
            return;
        }
        // The sharp window stays up until its replacement is applied.
        // Clearing it here would leave the soft fit copy on screen for the
        // whole wait, and the picture would flicker on every slider step.
        self.generation += 1;
        if view_changed {
            let picture = self.shared_picture();
            if picture != self.preview_picture {
                self.picture_gen = self.generation;
                self.preview_picture = picture;
            }
        }
        self.preview.request(PreviewRequest {
            gpu: self.preview_card,
            session: Arc::clone(s),
            view: view.clone(),
            detail: self.wanted_detail,
            inspect: inspect.clone(),
            generation: self.generation,
        });
        self.last_view = Some(view);
        self.last_detail_request = self.wanted_detail;
        self.last_inspect = inspect;
    }

    fn handle_dialog(&mut self, ctx: &egui::Context) {
        // Read before the update: the dialog closes in the frame its name
        // is entered, and that Enter is still not one for the picture.
        self.dialog_up = self.dialog_is_open();
        self.dialog.update(ctx);
        let Some(path) = self.dialog.take_picked() else { return };
        self.export_to(path, false);
    }

    /// Two rows of one height. The first shows the contact sheet button
    /// and the three panels in the order of the steps, the way back
    /// on the right, the note in what is left. The process stands in the
    /// Enlarger's title. The second is what is done to the picture: the
    /// turn and the two tools, and beside them only what the tool in the
    /// hand needs. With no tool in the hand it says what the picture
    /// carries. Neither row changes its height, so a fitted picture stays
    /// where it is when a tool is taken up.
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        // The picture on the stage is not edited while another file is on
        // its way. Navigation and the log stay available.
        let editing = !self.another_file_on_the_way();
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        ui.spacing_mut().interact_size.y = toolbar::FIELD_H;
        ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
        ui.horizontal(|ui| {
            ui.set_min_height(toolbar::ROW_H);
            self.toolbar_windows(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.toolbar_help(ui);
                toolbar::sep(ui);
                ui.add_enabled_ui(editing, |ui| self.toolbar_history(ui));
                ui.add_space(8.0);
                // The note takes only what is left and is cut, never painted over the controls.
                self.toolbar_status(ui);
            });
        });
        ui.add_enabled_ui(editing, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(toolbar::ROW_H);
                self.toolbar_tools(ui);
                toolbar::sep(ui);
                if self.crop_open {
                    self.toolbar_crop(ui);
                } else if self.burn_on {
                    self.toolbar_burn(ui);
                } else if self.spot_on {
                    self.toolbar_spot(ui);
                } else {
                    let carries = self.picture_carries();
                    if !carries.is_empty() {
                        toolbar::note(ui, &carries).on_hover_text(
                            "What this picture carries: its crop, its straighten, its strokes, its spots.",
                        );
                    }
                }
            });
        });
    }

    /// The quick guide is what the Negative window shows: asked for, or
    /// because there is no picture to show the negative of.
    ///
    /// A window that photographs itself for a document shows the negative,
    /// whatever the settings say, unless `MIMIZAN_SCREENSHOT_GUIDE` asks
    /// for the guide. The settings keep what they said.
    fn guide_shown(&self) -> bool {
        let help = if self.screenshot_to.is_some() {
            std::env::var_os("MIMIZAN_SCREENSHOT_GUIDE").is_some()
        } else {
            self.help
        };
        guide_stands(help, self.session.is_some())
    }

    /// *Help* and F1: the guide into the Negative window, opening that
    /// window if it is closed, or the negative back into it.
    fn toggle_help(&mut self) {
        let (help, window) = help_toggled(self.help, self.session.is_some(), self.panels[0]);
        self.help = help;
        self.panels[0] = window;
        self.persist();
    }

    /// The way to the guide, at the right end where help is looked for.
    fn toolbar_help(&mut self, ui: &mut egui::Ui) {
        let up = self.panels[0] && !self.waiting[0] && self.guide_shown();
        if ui
            .add(Chip::toggle("Help", up))
            .on_hover_text(
                "The quick guide (F1): the way from the file to the print in four steps. It stands in \
                 the Negative window, beside the picture, until it is put away.",
            )
            .clicked()
        {
            self.toggle_help();
        }
    }

    fn toolbar_windows(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_enabled(self.can_browse_sheet(), Chip::action("Contact sheet").icon(Icon::ContactSheet))
            .on_hover_text("Browse folders and open a frame (G or B). Left and Right open neighbouring files in the darkroom.")
            .clicked()
        {
            self.enter_sheet();
        }
        toolbar::sep(ui);
        // Panel indices: 0 left, 1 right, 2 bottom — shown in the order
        // of the three steps, each with its number.
        for (i, step, name, hover) in [
            (
                0,
                "1",
                "Negative",
                "1 · Judge the negative: file, histograms, development. The key 1 shows or hides it; Tab \
                 hides every panel.",
            ),
            (
                2,
                "2",
                "Enlarger",
                "2 · Expose: mix (the filter), placing, the two paper exposures (the grade). The key 2 \
                 shows or hides it.",
            ),
            (1, "3", "Print", "3 · The print: size, border, export. The key 3 shows or hides it."),
        ] {
            let hover = if self.waiting[i] {
                "No room at this size. It returns when the window is larger. Click to close it."
            } else {
                hover
            };
            if ui.add(Chip::toggle(name, self.panels[i]).step(step)).on_hover_text(hover).clicked() {
                self.panels[i] = !self.panels[i];
                self.persist();
            }
        }
    }

    /// The process: the monochrome negative or the three-colour plate.
    /// One of the two is always lit. A monochrome sensor has no plate:
    /// the plate is shown, not offered, and both say why. The pair is
    /// drawn in the Enlarger's title; P still switches while it is closed.
    fn process_choice(&self) -> (bool, [(&'static str, &'static str, bool); 2]) {
        let mono_sensor = self.session.as_ref().is_some_and(|s| s.is_mono());
        let plate = self.plate_process() && !mono_sensor;
        let (mono_tip, plate_tip) = if mono_sensor {
            (
                "The sensor has no colour filter: this file is the measurement, and it prints monochrome.",
                "No plate from a monochrome sensor.",
            )
        } else if self.session.as_ref().is_some_and(|s| s.is_channels()) {
            (
                "The monochrome negative: the luminance of the file's three channels, printed split-grade (P \
                 switches)",
                "The three-colour plate: the file's channels mixed through three taking filters, printed \
                 through the same paper into one colour file, Prokudin-Gorsky's way (P switches)",
            )
        } else {
            (
                "The monochrome negative: the luminance separated from the mosaic, printed split-grade (P switches)",
                "The three-colour plate: the same separation mixed through three taking filters, printed \
                 through the same paper into one colour file, Prokudin-Gorsky's way (P switches)",
            )
        };
        let options = [("Monochrome", mono_tip, false), ("Plate", plate_tip, mono_sensor)];
        (plate, options)
    }

    /// The turn and the two tools, in the recipe's order: the turn, then
    /// the easel, then the brush. One tool is in the hand at a time.
    fn toolbar_tools(&mut self, ui: &mut egui::Ui) {
        const NO_FILE: &str = "Open a file first.";
        let has = self.session.is_some();
        let turn = if ui.available_width() < 880.0 {
            Chip::icon_only(Icon::Turn, "Rotate 90° clockwise")
        } else {
            Chip::action("90°").icon(Icon::Turn)
        };
        if ui
            .add_enabled(has, turn)
            .on_hover_text("Rotate the picture 90° clockwise (preview and export)")
            .on_disabled_hover_text(NO_FILE)
            .clicked()
        {
            self.edit.recipe.quarter_turns = (self.rotation() + 1) % 4;
        }
        if ui
            .add_enabled(has, Chip::tool("Crop", Icon::Crop, self.crop_open))
            .on_hover_text(
                "Frame the negative. Apply crop makes that window the picture; Cancel leaves the picture \
                 as it was.",
            )
            .on_disabled_hover_text(NO_FILE)
            .clicked()
        {
            if self.crop_open {
                self.close_crop();
            } else {
                self.arm_crop();
            }
        }
        if ui
            .add_enabled(has, Chip::tool("Dodge & burn", Icon::Dodge, self.burn_on))
            .on_hover_text(
                "Shape the brush on the picture, then Paint (Enter). Choose Dodge to lighten or Burn to \
                 darken. Set the strength with the slider or type the EV value. Alt shows the strokes.",
            )
            .on_disabled_hover_text(NO_FILE)
            .clicked()
        {
            if self.burn_on {
                self.close_burn();
            } else {
                self.arm_burn();
            }
        }
        if ui
            .add_enabled(has, Chip::tool("Spotting", Icon::Spot, self.spot_on))
            .on_hover_text(
                "Cover the whole speck and click, or draw along a hair. On a digital picture only the \
                 painted area changes. On a film negative the brush matches the grain around it. \
                 Shift and the wheel size the ring, Space moves the picture.",
            )
            .on_disabled_hover_text(NO_FILE)
            .clicked()
        {
            if self.spot_on {
                self.close_spot();
            } else {
                self.arm_spot();
            }
        }
    }

    /// The spotting brush is in the hand: its diameter, and at the right
    /// the spots the picture has and the way to take them all away.
    fn toolbar_spot(&mut self, ui: &mut egui::Ui) {
        toolbar::caption(ui, "Brush");
        let limit = self.spot_px_limit();
        let mut px = self.spot_px_here();
        if ui
            .add(
                egui::DragValue::new(&mut px)
                    .range(SPOT_PX_MIN..=limit)
                    .speed(0.25)
                    .fixed_decimals(0)
                    .suffix(" px"),
            )
            .on_hover_text(
                "The brush's diameter in pixels of the negative: a little wider than the dust. Drag, or \
                 type; over the picture, hold Shift and turn the wheel.",
            )
            .changed()
        {
            self.spot_px = px.clamp(SPOT_PX_MIN, limit);
            self.persist();
        }
        toolbar::sep(ui);
        if ui
            .add(Chip::toggle("Show spots", self.spot_show))
            .on_hover_text(
                "Show where the brush went: a ring for a speck, a band for a path. A click on one takes \
                 that spot away, and the picture is as photographed there again. Holding Alt shows them \
                 for as long as it is held.",
            )
            .clicked()
        {
            self.spot_show = !self.spot_show;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let n = self.edit.recipe.spots.len();
            if ui
                .add_enabled(n > 0, Chip::action("Clear spots"))
                .on_hover_text("Take every spot away: the negative as photographed. Undo brings them back.")
                .on_disabled_hover_text("No spots on this picture.")
                .clicked()
            {
                self.edit.recipe.spots.clear();
                self.spot_drag = None;
            }
            if n > 0 {
                toolbar::note(ui, &spots_text(n));
            }
            if self.spots_failed() {
                ui.colored_label(crate::paper_strip::AMBER, "Spotting failed");
                if ui.small_button("Retry").clicked() {
                    self.spot_refused = None;
                    ui.ctx().request_repaint();
                }
            } else if self.spots_unsettled() {
                toolbar::pending(ui, "taking off").on_hover_text(
                    "The film around each spot is being read. The picture follows when it is done.",
                );
            }
            // What is left of the row, and cut where the row ends.
            toolbar::note(ui, "Click a speck · draw along a hair · Shift and the wheel size the ring")
                .on_hover_text(
                    "Each spot is one step: Undo takes the last one back. Hold Space and drag to move the \
                     picture, Shift and the wheel to size the ring. Show spots, or Alt, shows where the \
                     brush went; a click on a spot there takes that one away.",
                );
        });
    }

    /// The easel is up: the sheet, the straighten, and at the right the
    /// two ways out, with a mark while the window is not the picture yet.
    fn toolbar_crop(&mut self, ui: &mut egui::Ui) {
        toolbar::caption(ui, "Sheet");
        egui::ComboBox::from_id_salt("crop_format")
            .width(framed_combo_width(ui))
            .height(340.0)
            .selected_text(self.frame_label(self.crop_format, self.crop_turned))
            .show_ui(ui, |ui| self.crop_format_table(ui))
            .response
            .on_hover_text("Choose a format, or Free to drag each edge independently.");
        toolbar::sep(ui);
        // The straighten: a line drawn on the picture, or a number. The
        // frame is the largest rectangle of the negative's proportion that
        // fits inside the turned negative.
        if ui
            .add(Chip::toggle("Straighten", self.straighten_on))
            .on_hover_text(
                "Draw a line along something that should be level or upright; the picture turns to \
                 make it so, and the frame is the largest rectangle that fits inside the turned \
                 negative. It goes off when the line is drawn, and drags move the window again; \
                 press it once more for another line.",
            )
            .clicked()
        {
            self.straighten_on = !self.straighten_on;
            self.line_drag = None;
            self.crop_drag = None;
        }
        let mut angle = self.view_angle();
        if ui
            .add(
                egui::DragValue::new(&mut angle)
                    .range(-straighten::ANGLE_LIMIT..=straighten::ANGLE_LIMIT)
                    .speed(0.05)
                    .fixed_decimals(2)
                    .suffix("°"),
            )
            .on_hover_text("The turn, degrees clockwise. Drag, or type; 0 is the negative as it is.")
            .changed()
        {
            self.set_draft_angle(angle);
        }
        if ui
            .add_enabled(self.view_angle() != 0.0, Chip::icon_only(Icon::Cross, "No straighten"))
            .on_hover_text("No straighten: the whole negative is the frame again.")
            .on_disabled_hover_text("No straighten on the easel.")
            .clicked()
        {
            self.set_draft_angle(0.0);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // In a narrow window the keys go first, then the mark; the two
            // buttons stay.
            const PENDING: &str = "not applied";
            let gap = ui.spacing().item_spacing.x;
            let room = ui.available_width();
            let pending = self.crop_pending();
            let buttons = |keys: bool| {
                Chip::keep("Apply crop").key(keys.then_some("Enter")).width(ui)
                    + gap
                    + Chip::action("Cancel").key(keys.then_some("Esc")).width(ui)
            };
            let mark = if pending { gap + toolbar::pending_width(ui, PENDING) } else { 0.0 };
            let keys = room >= buttons(true) + mark;
            let marked = pending && room >= buttons(keys) + mark;
            if ui
                .add(Chip::keep("Apply crop").key(keys.then_some("Enter")))
                .on_hover_text(
                    "Keep this window and straighten (Enter). The print, the histograms and the export \
                     use only it.",
                )
                .clicked()
            {
                self.apply_crop();
            }
            if ui
                .add(Chip::action("Cancel").key(keys.then_some("Esc")))
                .on_hover_text("Put the easel down (Escape). The picture stays as it was.")
                .clicked()
            {
                self.close_crop();
            }
            if marked {
                toolbar::pending(ui, PENDING).on_hover_text(
                    "The window on the easel is not the picture yet. Undo, Reset all, the brush and \
                     another file put the easel down without keeping it.",
                );
            }
        });
    }

    /// The brush is in the hand: its tip, whether it is being shaped or
    /// paints, and at the right the strokes the picture has and the way
    /// to take them all away.
    fn toolbar_burn(&mut self, ui: &mut egui::Ui) {
        let compact = ui.available_width() < 650.0;
        if !compact {
            toolbar::caption(ui, "Tip");
        }
        let tips = [
            ("Hand", "The hand: an ellipse with a soft edge, painted along a path.", false),
            (
                "Card",
                "The card: a straight edge with a soft shadow, pushed from one place to another.",
                false,
            ),
        ];
        let tip = usize::from(self.brush.tool == Tool::Card);
        if let Some(k) = toolbar::choice(ui, "tip-choice", &tips, tip) {
            self.brush.tool = if k == 1 { Tool::Card } else { Tool::Hand };
            self.burn_drag = None;
        }
        if !compact {
            toolbar::sep(ui);
            toolbar::caption(ui, "Brush");
        }
        let states = [
            (
                "Shape",
                "Open the brush: its handles on the picture, nothing in the picture changes (Escape).",
                false,
            ),
            (
                "Paint",
                "Lock the brush and paint with it (Enter). The brush is kept for every picture.",
                false,
            ),
        ];
        match toolbar::choice(ui, "brush-choice", &states, usize::from(self.burn_locked)) {
            Some(0) => self.open_brush(),
            Some(_) => self.lock_brush(),
            None => {}
        }
        if !compact {
            toolbar::sep(ui);
        }
        let clear = Chip::action(if compact { "Clear" } else { "Clear strokes" });
        let room = ui.available_width() - clear.width(ui);
        self.brush_strength(ui, room);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let n = self.edit.recipe.burns.len();
            if ui
                .add_enabled(n > 0, clear)
                .on_hover_text("Take every stroke away. The brush stays as it is; Undo brings them back.")
                .on_disabled_hover_text("No strokes on this picture.")
                .clicked()
            {
                self.edit.recipe.burns.clear();
                self.burn_drag = None;
            }
            if n > 0 && ui.available_width() >= 60.0 {
                toolbar::note(ui, &strokes_text(n));
            }
        });
    }

    /// A signed change to the paper exposure, shared with the on-picture
    /// handle. Only the next stroke uses it, even when already painting.
    fn brush_strength(&mut self, ui: &mut egui::Ui, room: f32) {
        let mut stops = self.brush.stops();
        let fields = [
            Field::new("Dodge", brush::ink(-1.0), "Lighten the print with less exposure."),
            Field::new("Burn", brush::ink(1.0), "Darken the print with more exposure."),
        ];
        let selected = (stops != 0.0).then_some(usize::from(stops > 0.0));
        let width = filter_strip::fitted_min_width(ui, &["Dodge", "Burn"]);
        if let Some(side) = filter_strip(ui, "brush-exposure", &fields, selected, width) {
            let strength = if stops == 0.0 { 0.25 } else { stops.abs() };
            stops = if side == 0 { -strength } else { strength };
        }
        // Leave room for the signed value and Clear at the minimum window width.
        ui.spacing_mut().slider_width = (room - width - 88.0).clamp(60.0, 170.0);
        ui.add(
            egui::Slider::new(&mut stops, -burn::STOP_LIMIT..=burn::STOP_LIMIT)
                .smart_aim(false)
                .step_by(brush::STOPS_STEP)
                .drag_value_speed(brush::STOPS_STEP)
                .fixed_decimals(2)
                .custom_formatter(|v, _| format!("{v:+.2}"))
                .custom_parser(|s| {
                    s.trim().replace('−', "-").replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
                })
                .suffix(" EV"),
        )
        .on_hover_text(
            "Strength of the next stroke. Drag or click the number and type. Negative lightens, \
             positive darkens. At zero the brush does nothing.",
        );
        if stops.is_finite() && stops != self.brush.stops() {
            self.brush.set_stops(stops);
            if self.brush_set {
                self.persist();
            }
        }
    }

    /// Whether the easel holds what the picture has not got: another
    /// window than the recipe's, or another straighten.
    fn crop_pending(&self) -> bool {
        if !self.crop_open {
            return false;
        }
        let (fw, fh) = self.file_size();
        if fw == 0 || fh == 0 {
            return false;
        }
        let whole = CropRect { x: 0, y: 0, w: fw, h: fh };
        let kept = self.edit.recipe.crop.map_or(whole, |c| c.sanitized(fw, fh));
        self.angle_draft != self.edit.recipe.angle || self.crop_draft.sanitized(fw, fh) != kept
    }

    /// What the picture carries, for the second row while no tool is in
    /// the hand: the crop by its sheet, the straighten, the strokes, the spots.
    /// Empty for a picture that has none of them.
    fn picture_carries(&self) -> String {
        let recipe = &self.edit.recipe;
        let mut parts = Vec::new();
        if let Some(c) = recipe.crop {
            let (fw, fh) = self.frame_at(recipe.angle);
            if fw > 0 && fh > 0 {
                let c = c.sanitized(fw, fh);
                let (format, turned) = PaperFormat::match_window(fw, fh, c.w, c.h, self.crop_format);
                parts.push(format!("crop {}", self.frame_label(format, turned)));
            }
        }
        if recipe.angle != 0.0 {
            parts.push(format!("straighten {:.2}°", recipe.angle));
        }
        if !recipe.burns.is_empty() {
            parts.push(strokes_text(recipe.burns.len()));
        }
        if !recipe.spots.is_empty() {
            parts.push(spots_text(recipe.spots.len()));
        }
        parts.join(" · ")
    }

    /// A sheet by its name. Papers keep theirs; the picture is read from its pixels.
    fn frame_label(&self, format: PaperFormat, turned: bool) -> String {
        let (w, h) = self.export_size();
        if format == PaperFormat::Film645 {
            return format.framed(turned ^ (w < h)).to_owned();
        }
        if format != PaperFormat::Image {
            return format.framed(turned).to_owned();
        }
        let (a, b) = if turned { (h, w) } else { (w, h) };
        let (a, b) = picture_terms(a as u32, b as u32);
        format!("{a}:{b}")
    }

    /// Two columns: the written ratio, and the same ratio the other way.
    /// Free and square span both columns.
    fn crop_format_table(&mut self, ui: &mut egui::Ui) {
        let cell = frame_side_button_width(ui);
        let gap = 4.0;
        ui.set_min_width(cell * 2.0 + gap);
        if frame_cell(ui, "Free", self.crop_format == PaperFormat::Free, cell * 2.0 + gap)
            .on_hover_text("Drag any edge or corner. Drag inside to move the crop.")
            .clicked()
        {
            self.choose_frame(PaperFormat::Free, false);
        }
        let (pw, ph) = self.export_size();
        let picture = (pw > 0 && ph > 0).then(|| {
            let (a, b) = picture_terms(pw as u32, ph as u32);
            (format!("{a}:{b}"), format!("{b}:{a}"), format!("The picture is {pw}×{ph}."), a == b)
        });
        if let Some((along, _, hint, true)) = &picture {
            if frame_cell(ui, along, self.crop_format == PaperFormat::Image, cell * 2.0 + gap)
                .on_hover_text(hint)
                .clicked()
            {
                self.choose_frame(PaperFormat::Image, false);
            }
        }
        egui::Grid::new("crop_sides").num_columns(2).spacing(egui::vec2(gap, 2.0)).show(ui, |ui| {
            if let Some((along, across, hint, false)) = &picture {
                self.frame_side_cell(ui, PaperFormat::Image, false, cell, along, Some(hint));
                self.frame_side_cell(ui, PaperFormat::Image, true, cell, across, Some(hint));
                ui.end_row();
            }
            for format in PaperFormat::FIXED {
                if format == PaperFormat::Square {
                    continue;
                }
                for turned in [false, true] {
                    let hint = (format == PaperFormat::Film645).then_some(if turned ^ (pw < ph) {
                        "Portrait film frame (3:4)"
                    } else {
                        "Landscape film frame (4:3)"
                    });
                    self.frame_side_cell(ui, format, turned, cell, &self.frame_label(format, turned), hint);
                }
                ui.end_row();
            }
        });
        if frame_cell(
            ui,
            PaperFormat::Square.label(),
            self.crop_format == PaperFormat::Square,
            cell * 2.0 + gap,
        )
        .clicked()
        {
            self.choose_frame(PaperFormat::Square, false);
        }
    }

    fn frame_side_cell(
        &mut self,
        ui: &mut egui::Ui,
        format: PaperFormat,
        turned: bool,
        width: f32,
        label: &str,
        hint: Option<&str>,
    ) {
        let active = self.crop_format == format && self.crop_turned == turned;
        let mut response = frame_cell(ui, label, active, width);
        if let Some(hint) = hint {
            response = response.on_hover_text(hint);
        }
        if response.clicked() {
            self.choose_frame(format, turned);
        }
    }

    fn choose_frame(&mut self, format: PaperFormat, turned: bool) {
        if self.crop_format == format && self.crop_turned == turned {
            return;
        }
        self.crop_format = format;
        self.crop_turned = turned;
        if format != PaperFormat::Free {
            self.reinscribe();
        }
    }

    /// The way back, laid from the right edge inwards: the reset stands
    /// apart from the two steps, behind a bar, because it takes
    /// everything.
    fn toolbar_history(&mut self, ui: &mut egui::Ui) {
        if ui
            .add(Chip::action("Reset all"))
            .on_hover_text(
                "Every control back to its default, the crop, the strokes and the spots with them; the \
                 negative stays. Undo brings them back. Closing, or opening another file, still asks \
                 whether to keep this.",
            )
            .clicked()
        {
            self.reset(false);
        }
        toolbar::sep(ui);
        let (pos, len) = self.history.position();
        if ui
            .add_enabled(self.history.can_redo(), Chip::icon_only(Icon::Redo, "Redo"))
            .on_hover_text(format!("Redo ({COMMAND_KEY}+Shift+Z / {COMMAND_KEY}+Y)"))
            .on_disabled_hover_text("Nothing to redo.")
            .clicked()
        {
            self.redo();
        }
        if ui
            .add_enabled(self.history.can_undo(), Chip::icon_only(Icon::Undo, "Undo"))
            .on_hover_text(format!("Undo ({COMMAND_KEY}+Z) — step {pos} of {len}"))
            .on_disabled_hover_text("Nothing to undo.")
            .clicked()
        {
            self.undo();
        }
    }

    fn toolbar_status(&mut self, ui: &mut egui::Ui) {
        if let Some(b) = self.busy.clone() {
            ui.spinner();
            ui.add(egui::Label::new(b).truncate());
        } else if let Some(msg) = self.log.last().cloned() {
            ui.add(egui::Label::new(RichText::new(msg).weak()).truncate());
        }
    }

    /// The quick guide in the Negative window. With a picture open, the
    /// way back to the negative stands under it. Without one, the box
    /// for the graphics card does: an X-Trans file is demosaiced as it
    /// is first opened, so the box is here before there is a file.
    fn guide_panel(&mut self, ui: &mut egui::Ui) {
        crate::guide::show(ui, COMMAND_KEY);
        ui.add_space(8.0);
        if self.session.is_some() {
            if ui
                .button("Show the negative")
                .on_hover_text("Put the guide away. Help or F1 brings it back.")
                .clicked()
            {
                self.toggle_help();
            }
        } else {
            ui.separator();
            ui.add_space(4.0);
            self.card_box(ui);
            self.preview_card_box(ui);
        }
    }

    /// Left panel: what the file is, the histograms, the development
    /// settings that recompute the negative, the log, the cores.
    fn analysis_panel(&mut self, ui: &mut egui::Ui) {
        if self.guide_shown() {
            self.guide_panel(ui);
            return;
        }
        let Some(s) = self.session.clone() else { return };
        let n = &s.negative;
        let info = &n.info;
        // Value cells never widen the panel: long text is elided (the full
        // text is the tooltip), so the header and the body stay one width.
        fn val(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
            ui.add(egui::Label::new(text).truncate())
        }
        egui::Grid::new("file-info").num_columns(2).spacing([8.0, 3.0]).show(ui, |ui| {
            ui.label("name");
            val(ui, s.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())
                .on_hover_text(s.path.display().to_string());
            ui.end_row();
            ui.label("camera");
            val(ui, format!("{} {}", info.camera.make.trim(), info.camera.model.trim()));
            ui.end_row();
            let exposure = info.camera.exposure.summary();
            ui.label("exposure");
            if exposure.is_empty() {
                val(ui, RichText::new("not in file").weak());
            } else {
                val(ui, RichText::new(&exposure).strong());
            }
            ui.end_row();
            if let Some(lens) = &info.camera.exposure.lens {
                ui.label("lens");
                val(ui, lens.trim());
                ui.end_row();
            }
            let (sensor_w, sensor_h) = s.size();
            ui.label("sensor");
            val(ui, format!("{} x {} @ {} bit", sensor_w, sensor_h, info.camera.bits));
            ui.end_row();
            ui.label("pattern");
            val(
                ui,
                match &info.phase {
                    Some(p) => format!("Bayer {p}"),
                    None if s.is_channels() => "three channels (linear DNG)".into(),
                    None => "monochrome".into(),
                },
            )
            .on_hover_text(if s.is_channels() {
                "The file holds red, green and blue at every pixel: whatever wrote it made them. \
                 Nothing is separated here."
            } else {
                ""
            });
            ui.end_row();
            ui.label("orientation");
            val(
                ui,
                if self.rotation() == 0 {
                    format!("{}", n.orientation)
                } else {
                    format!("{} + {}° cw", n.orientation, 90 * self.rotation() as u16)
                },
            );
            ui.end_row();
            ui.label("balance");
            val(ui, format!("R {:.3}  B {:.3} ({})", info.wb[0], info.wb[2], info.report.wb_source));
            ui.end_row();
            ui.label("process");
            val(ui, self.process_label(&s)).on_hover_text(self.process_hover(&s));
            ui.end_row();
            let px = (sensor_w * sensor_h) as f64;
            ui.label("saturated");
            val(
                ui,
                format!(
                    "{:.2} % ({:.2} % dilated, {:.2} % above the range)",
                    100.0 * info.report.saturated_raw as f64 / px,
                    100.0 * info.report.saturated_dilated as f64 / px,
                    100.0 * info.report.above_ceiling as f64 / px
                ),
            )
            .on_hover_text(
                "Photosites at the sensor's clip, and the mask grown around them where no sharpening is \
                 applied. Above the range are the photosites that read more than the level at which \
                 the first channel burns out, green on nearly every file. What they read above it \
                 counts as light and not as colour: a burnt-out highlight is white, with no false \
                 magenta, and a channel that is still measured beside burnt-out ones keeps its \
                 colour. This goes for the plates and a filtered negative; the native negative is \
                 unchanged.",
            );
            ui.end_row();
            ui.label("defects");
            val(ui, format!("{} ({:.3} %)", info.report.defects, 100.0 * info.report.defects as f64 / px))
                .on_hover_text(
                    "Photosites more than eight sigma outside the range of their same-colour neighbours. \
                     Counted, not touched: every photosite stays as measured. The command's \
                     --repair-defects replaces them for a hot pixel from a long exposure.",
                );
            ui.end_row();
            ui.label("camera file");
            match &s.camera_file_path {
                Some(p) => {
                    val(ui, p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())
                        .on_hover_text(p.display().to_string())
                }
                None => val(ui, RichText::new("none (defaults)").weak()),
            };
            ui.end_row();
            if s.is_mono() {
                ui.label("colour");
                val(ui, "none: the sensor has no colour filter");
            } else if s.is_channels() {
                ui.label("colour");
                val(ui, "the file's three channels, not separated");
            } else {
                ui.label("mask");
                val(ui, format!("{:?}, {} round(s)", info.mask, info.rounds));
            }
            ui.end_row();
            ui.label("timing");
            val(
                ui,
                if s.is_mono() || s.is_channels() {
                    format!("decode {} · ingest {} ms", info.timing.decode_ms, info.timing.ingest_ms)
                } else {
                    format!(
                        "decode {} · ingest {} · separate {} ms",
                        info.timing.decode_ms, info.timing.ingest_ms, info.timing.separate_ms
                    )
                },
            );
            ui.end_row();
            ui.label("preview");
            val(
                ui,
                format!(
                    "{} x {} ({:.1} %), {} ms, window {} ms",
                    self.tex_size[0],
                    self.tex_size[1],
                    100.0 * s.preview.scale,
                    self.preview_ms,
                    self.detail_ms
                ),
            );
            ui.end_row();
        });
        ui.add_space(6.0);
        self.preview_card_box(ui);

        ui.add_space(10.0);
        ui.separator();
        self.histogram_section(ui);
        egui::CollapsingHeader::new("Development").show(ui, |ui| {
            let editing = !self.another_file_on_the_way();
            ui.add_enabled_ui(editing, |ui| {
                if s.is_mono() {
                    ui.label(
                        RichText::new(
                            "This sensor records luminance only: the file is the measurement, there is \
                             nothing to develop. White balance and the mask do not apply.",
                        )
                        .weak(),
                    );
                    self.film_box(ui, &s);
                    self.apply_development(ui, &s);
                    return;
                }
                if self.xtrans_ours || self.xtrans_mosaic {
                    self.card_box(ui);
                }
                // The choice of another demosaic. A store package has none
                // to choose, and shows neither box.
                #[cfg(feature = "ports")]
                {
                    if self.xtrans_ours || self.xtrans_mosaic {
                        self.xtrans_box(ui, &s);
                    }
                    if !s.is_channels()
                        || s.from_amaze
                        || s.from_rcd
                        || s.from_lmmse
                        || s.from_dcb
                        || s.from_dht
                    {
                        self.bayer_demosaic_box(ui, &s);
                    }
                }
                ui.label(RichText::new(self.reading_line(&s)).weak());
                self.film_box(ui, &s);
                // A film negative is balanced on its clear film.
                ui.add_enabled_ui(self.film_choice.is_none(), |ui| {
                    self.white_balance_box(ui);
                });
                if !s.is_channels() {
                    self.chroma_noise_box(ui);
                }
                self.distortion_box(ui, &s);
                self.apply_development(ui, &s);
            });
        });

        ui.collapsing("Log", |ui| {
            egui::ScrollArea::vertical().max_height(160.0).stick_to_bottom(true).show(ui, |ui| {
                for line in self.log.iter().rev().take(30).rev() {
                    ui.label(RichText::new(line).small().weak());
                }
            });
        });
        ui.collapsing("CPU", |ui| self.cpu_section(ui));
    }

    /// The film row of the Development panel: is the file a photographed
    /// film negative, of which kind, and where is its clear film.
    fn film_box(&mut self, ui: &mut egui::Ui, s: &Session) {
        let label = |film: Option<FilmKind>| match film {
            None => "no",
            Some(FilmKind::BlackAndWhite) => "black-and-white",
            Some(FilmKind::Colour) => "colour",
        };
        // The row is longer than a narrow panel: it wraps, a whole label or
        // button at a time.
        ui.horizontal_wrapped(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.label("Film negative").on_hover_text(
                "The file is a film negative photographed on a light table. Nothing is inverted: the \
                 picture stays the light the film lets through, and the paper darkens where more of it \
                 arrives. Apply recomputes, and sets the grade and the time the negative measures for. \
                 What is chosen here stays for the files opened after it, until the program closes: \
                 the next frame of the roll.",
            );
            egui::ComboBox::from_id_salt("film").selected_text(label(self.film_choice)).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.film_choice, None, label(None))
                    .on_hover_text("The file is a picture of the scene.");
                let bw = Some(FilmKind::BlackAndWhite);
                ui.selectable_value(&mut self.film_choice, bw, label(bw)).on_hover_text(
                    "A black-and-white negative. The paper is exposed through it, as under an enlarger. \
                     The colour the camera saw in it is its lamp and its noise, and is dropped: the \
                     negative is the luminance at the sensor's full resolution.",
                );
                let colour = Some(FilmKind::Colour);
                ui.selectable_value(&mut self.film_choice, colour, label(colour)).on_hover_text(
                    "A colour negative (C-41). Its orange mask leaves with the balance on the clear \
                     film, and its three layers are brought to one contrast. Process Plate prints it \
                     in colour, Negative in black and white.",
                );
            });
            if self.film_choice.is_some() {
                let base = ui
                    .add_enabled(self.busy.is_none(), egui::Button::selectable(self.pick_base, "base"))
                    .on_hover_text(
                        "Measure the clear film: click the rebate in the picture, or the gap between \
                         two frames (the easel shows the whole negative). The next click averages a \
                         32×32 photosite window. Esc cancels. Apply recomputes. Without it the clear \
                         film is the thinnest place in the middle of the frame.",
                    );
                if base.clicked() {
                    self.pick_base = !self.pick_base;
                    self.pick_card = false;
                }
                if matches!(self.film_base, FilmBase::Measured(_))
                    && ui
                        .small_button("auto")
                        .on_hover_text("Read the clear film from the frame again. Apply recomputes.")
                        .clicked()
                {
                    self.film_base = FilmBase::Auto;
                }
                if s.negative.info.film.is_some()
                    && ui
                        .add_enabled(self.busy.is_none(), egui::Button::new("measure").small())
                        .on_hover_text(
                            "Set the grade and the time this negative measures for: its densest place \
                             at the paper's first tone, its thinnest at the near-black. Read in the \
                             crop when there is one, so a holder or a second frame in the file is \
                             left out; in the middle of the frame when there is none. A colour plate \
                             gets its two lamps as well. One step back undoes it.",
                        )
                        .clicked()
                {
                    self.meter_film();
                }
            }
        });
        if self.pick_base {
            ui.label(RichText::new("click the clear film in the picture (Esc cancels)").strong());
        } else if let (Some(info), true) = (&s.negative.info.film, self.film_choice.is_some()) {
            let [r, g, b] = info.base;
            ui.label(
                RichText::new(format!("clear film R {r:.3} G {g:.3} B {b:.3} ({})", info.source))
                    .small()
                    .weak(),
            )
            .on_hover_text(
                "The level of the clear film on the raw channels, each a part of its full scale: what \
                 this development was balanced on. A low figure is an exposure on the light table that \
                 left the sensor's range unused.",
            );
        }
    }

    /// The Apply button of the Development panel.
    fn apply_development(&mut self, ui: &mut egui::Ui, s: &Session) {
        let differs = {
            let mut a = self.develop_params();
            let mut b = s.develop;
            a.distortion = false;
            b.distortion = false;
            a != b
        };
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(differs && self.busy.is_none(), egui::Button::new("Apply")).clicked() {
                apply = true;
            }
            ui.label(RichText::new("Apply recomputes").weak());
        });
        if apply {
            // Sent at the start of the next frame, when this panel's
            // clone of the session is gone and `make_room` can free it.
            self.busy = Some("re-developing".into());
            self.redevelop = Some(self.develop_params());
            // The roll goes on as this film, or stops being one.
            self.film_kept = self.film_choice;
        }
    }

    /// The white balance row of the Development panel, the grey card's
    /// pipette and the manual multipliers.
    fn white_balance_box(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("White balance");
            egui::ComboBox::from_id_salt("white balance")
                .selected_text(match self.wb_choice {
                    WbChoice::AsShot => "as shot",
                    WbChoice::GrayWorld => "gray world",
                    WbChoice::None => "none",
                    WbChoice::Manual => "manual",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.wb_choice, WbChoice::AsShot, "as shot");
                    ui.selectable_value(&mut self.wb_choice, WbChoice::GrayWorld, "gray world");
                    ui.selectable_value(&mut self.wb_choice, WbChoice::None, "none");
                    ui.selectable_value(&mut self.wb_choice, WbChoice::Manual, "manual");
                });
            let card = ui
                .add_enabled(self.busy.is_none(), egui::Button::selectable(self.pick_card, "grey card"))
                .on_hover_text(
                    "Read a grey card: click the card in the picture. The next click averages a \
                     32×32 photosite window, leaving out clipped sites, and puts the balance \
                     into manual. Esc cancels. Apply recomputes.",
                );
            if card.clicked() {
                self.pick_card = !self.pick_card;
                self.pick_base = false;
            }
        });
        if self.pick_card {
            ui.label(RichText::new("click the grey card in the picture (Esc cancels)").strong());
        } else if let Some(status) = &self.card_status {
            ui.label(RichText::new(status).small().weak());
        }
        if self.wb_choice == WbChoice::Manual {
            ui.horizontal(|ui| {
                ui.label("R");
                ui.add(egui::DragValue::new(&mut self.wb_manual[0]).range(0.1..=8.0).speed(0.01));
                ui.label("B");
                ui.add(egui::DragValue::new(&mut self.wb_manual[2]).range(0.1..=8.0).speed(0.01));
            });
            self.wb_manual[1] = 1.0;
        }
    }

    /// The chroma-noise gate of this Bayer file. Apply recomputes. The
    /// plate shows the difference; the luminance stays.
    fn chroma_noise_box(&mut self, ui: &mut egui::Ui) {
        let before = self.chroma_noise;
        ui.checkbox(&mut self.chroma_noise, "Reduce colour noise").on_hover_text(
            "Takes colour blotches at this file's noise floor out of the separation. \
             Colour above that floor stays. The luminance stays. Off until you turn it on. \
             Apply recomputes. A file with a saved recipe opens with the choice it was saved with.",
        );
        if self.chroma_noise != before {
            self.chroma_noise_kept = self.chroma_noise;
            self.persist();
        }
    }

    /// Geometric distortion of this lens. The negative stays on the sensor
    /// grid; the picture on the stage reads the corrected frame.
    fn distortion_box(&mut self, ui: &mut egui::Ui, s: &Session) {
        let before = self.distortion;
        ui.checkbox(&mut self.distortion, "Correct distortion").on_hover_text(
            "Reads the picture through the lens distortion of this file, or of the lens database \
             when the file carries none. The negative stays on the sensor grid. Off until you turn it on.",
        );
        let line = match &s.negative.info.distortion {
            Some(p) => p.source.line(),
            None => "No correction data for this lens",
        };
        ui.label(RichText::new(line).small().weak());
        if self.distortion != before {
            self.distortion_kept = self.distortion;
            self.edit.recipe.develop = Some(self.develop_params());
            self.persist();
            self.picture_gen = self.picture_gen.wrapping_add(1);
        }
    }

    /// What the picture on the stage is: the demosaic that made it, the
    /// file's own three channels, or the separation.
    #[cfg(feature = "ports")]
    fn reading_line(&self, s: &Session) -> &'static str {
        if s.from_amaze {
            "AMaZE demosaic: three colour values a pixel, computed as this file opened. Nothing is written beside it."
        } else if s.from_rcd {
            "RCD demosaic: three colour values a pixel, computed as this file opened. Nothing is written beside it."
        } else if s.from_lmmse {
            "LMMSE demosaic: three colour values a pixel, computed as this file opened. Nothing is written beside it."
        } else if s.from_dcb {
            "DCB demosaic: three colour values a pixel, computed as this file opened. Nothing is written beside it."
        } else if s.from_dht {
            "DHT demosaic: three colour values a pixel, computed as this file opened. Nothing is written beside it."
        } else if self.xtrans_mosaic && self.xtrans_markesteijn {
            "Markesteijn demosaic: the other reading of this X-Trans mosaic. Nothing is written beside the file."
        } else if self.xtrans_mosaic {
            "This program's X-Trans demosaic, computed as this file opened. Nothing is written beside it. Markesteijn is the other reading."
        } else if self.xtrans_ours && self.xtrans_markesteijn {
            "Markesteijn demosaic: the other reading of this X-Trans file. The DNG beside the RAF is written again, and the view stays."
        } else if self.xtrans_ours {
            "This program's X-Trans demosaic, written out as the DNG beside the RAF. Markesteijn is the other reading."
        } else if s.is_channels() {
            "The file's three channels. Nothing is separated."
        } else if self.bayer_amaze {
            "AMaZE demosaic: three colour values a pixel, computed as this file opens. Nothing is written beside it."
        } else if self.bayer_rcd {
            "RCD demosaic: three colour values a pixel, computed as this file opens. Nothing is written beside it."
        } else if self.bayer_lmmse {
            "LMMSE demosaic: three colour values a pixel, computed as this file opens. Nothing is written beside it."
        } else if self.bayer_dcb {
            "DCB demosaic: three colour values a pixel, computed as this file opens. Nothing is written beside it."
        } else if self.bayer_dht {
            "DHT demosaic: three colour values a pixel, computed as this file opens. Nothing is written beside it."
        } else {
            "Separation: every pixel a sum of photosites."
        }
    }

    /// The same line in a build without the demosaics of others: X-Trans
    /// is the program's own demosaic, a Bayer file the separation.
    #[cfg(not(feature = "ports"))]
    fn reading_line(&self, s: &Session) -> &'static str {
        if self.xtrans_mosaic {
            "This program's X-Trans demosaic, computed as this file opened. Nothing is written beside it."
        } else if self.xtrans_ours {
            "This program's X-Trans demosaic, written out as the DNG beside the RAF."
        } else if s.is_channels() {
            "The file's three channels. Nothing is separated."
        } else {
            "Separation: every pixel a sum of photosites."
        }
    }

    /// One reading of a Bayer file: the separation, or one comparison
    /// demosaic. The RAW stays the file. A change reopens it.
    #[cfg(feature = "ports")]
    fn bayer_demosaic_box(&mut self, ui: &mut egui::Ui, s: &Session) {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Reading {
            Separation,
            Demosaic,
        }
        let demosaic_name = if self.bayer_rcd {
            "RCD"
        } else if self.bayer_lmmse {
            "LMMSE"
        } else if self.bayer_dcb {
            "DCB"
        } else if self.bayer_dht {
            "DHT"
        } else {
            "AMaZE"
        };
        let mut reading =
            if self.bayer_amaze || self.bayer_rcd || self.bayer_lmmse || self.bayer_dcb || self.bayer_dht {
                Reading::Demosaic
            } else {
                Reading::Separation
            };
        let mut chosen = demosaic_name;
        let mut changed = false;
        ui.label("Reading").on_hover_text(
            "How this Bayer file is read. Separation is every pixel a sum of photosites. \
             A comparison demosaic makes three colour values a pixel as the file opens. \
             The RAW stays the file: nothing is written beside it. Changing the reading \
             opens the file again.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            if ui
                .add_enabled(
                    self.busy.is_none(),
                    egui::RadioButton::new(reading == Reading::Separation, "Separation"),
                )
                .on_hover_text("Every pixel a sum of photosites. This is how a Bayer file opens.")
                .clicked()
            {
                reading = Reading::Separation;
                changed = true;
            }
            if ui
                .add_enabled(
                    self.busy.is_none(),
                    egui::RadioButton::new(reading == Reading::Demosaic, "Demosaic"),
                )
                .on_hover_text(
                    "A comparison demosaic: three colour values a pixel, computed as this file opens. \
                     The darkroom then treats those channels as it treats a linear DNG.",
                )
                .clicked()
            {
                reading = Reading::Demosaic;
                changed = true;
            }
            if reading == Reading::Demosaic {
                ui.add_enabled_ui(self.busy.is_none(), |ui| {
                    egui::ComboBox::from_id_salt("bayer reading").selected_text(chosen).show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut chosen, "AMaZE", "AMaZE")
                            .on_hover_text(
                                "Demosaic this Bayer file with AMaZE when it opens. The picture is three \
                                 colour values a pixel, and the file stays the RAW: nothing is written \
                                 beside it.",
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(&mut chosen, "RCD", "RCD")
                            .on_hover_text(
                                "Demosaic this Bayer file with RCD when it opens. The picture is three \
                                 colour values a pixel, and the file stays the RAW: nothing is written \
                                 beside it.",
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(&mut chosen, "LMMSE", "LMMSE")
                            .on_hover_text(
                                "Demosaic this Bayer file with LMMSE when it opens. The picture is three \
                                 colour values a pixel, and the file stays the RAW: nothing is written \
                                 beside it.",
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(&mut chosen, "DCB", "DCB")
                            .on_hover_text(
                                "Demosaic this Bayer file with DCB when it opens, two iterations and \
                                 enhance. The picture is three colour values a pixel, and the file stays \
                                 the RAW: nothing is written beside it.",
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(&mut chosen, "DHT", "DHT")
                            .on_hover_text(
                                "Demosaic this Bayer file with DHT when it opens. The picture is three \
                                 colour values a pixel, and the file stays the RAW: nothing is written \
                                 beside it.",
                            )
                            .changed();
                    });
                });
            }
        });
        if !changed {
            return;
        }
        let amaze = reading == Reading::Demosaic && chosen == "AMaZE";
        let rcd = reading == Reading::Demosaic && chosen == "RCD";
        let lmmse = reading == Reading::Demosaic && chosen == "LMMSE";
        let dcb = reading == Reading::Demosaic && chosen == "DCB";
        let dht = reading == Reading::Demosaic && chosen == "DHT";
        if amaze == self.bayer_amaze
            && rcd == self.bayer_rcd
            && lmmse == self.bayer_lmmse
            && dcb == self.bayer_dcb
            && dht == self.bayer_dht
        {
            return;
        }
        self.bayer_amaze = amaze;
        self.bayer_rcd = rcd;
        self.bayer_lmmse = lmmse;
        self.bayer_dcb = dcb;
        self.bayer_dht = dht;
        self.pixel_sharp = !(amaze || rcd || lmmse || dcb || dht);
        if self.pixel_sharp {
            self.mask_mode = MaskMode::Dubois;
        }
        self.persist();
        self.open_anew(s.path.clone());
    }

    fn preview_card_box(&mut self, ui: &mut egui::Ui) {
        if ui
            .checkbox(&mut self.preview_card, "Darkroom preview on the graphics card")
            .on_hover_text(
                "Experimental · grade, exposure and dodge & burn. Applies now, for this run only. \
                Exports, full-resolution histogram counts and the print loupe stay on the CPU. Independent of X-Trans. \
                Turn off and back on to retry after a fallback.",
            )
            .changed()
        {
            // A pending result may have exactly the same recipe. It must
            // not overwrite the new backend's pixels or its timing.
            self.preview.reset_backend();
            self.last_view = None;
            self.picture_gen = self.generation + 1;
            self.preview_backend = None;
            self.detail_backend = None;
            self.preview_ms = 0;
            self.detail_ms = 0;
        }
        if self.session.is_some() {
            let (ms, backend) = if self.wanted_detail.is_some() {
                (self.detail_ms, &self.detail_backend)
            } else {
                (self.preview_ms, &self.preview_backend)
            };
            let status =
                backend.as_deref().unwrap_or(if self.preview_card { "Checking GPU…" } else { "CPU" });
            let text = format!("{ms} ms · {status}");
            ui.add(egui::Label::new(&text).truncate()).on_hover_text(format!(
                "{text}\nPreview: {} ms · Detail window: {} ms, including transfers. \
                    Compare after the first frame, which includes setup.",
                self.preview_ms, self.detail_ms
            ));
        }
    }

    /// *X-Trans on the graphics card*: where the program's own demosaic
    /// of the next X-Trans file does most of its arithmetic. It is the
    /// same demosaic, so the file on the stage is not read again. The
    /// line under the box names the card, or says why the processor does
    /// the work.
    fn card_box(&mut self, ui: &mut egui::Ui) {
        let mut on = self.xtrans_card;
        let changed = ui
            .checkbox(&mut on, "X-Trans on the graphics card")
            .on_hover_text(
                "This program's X-Trans demosaic does most of its arithmetic on the graphics card: \
                 Metal on a Mac, DirectX 12 on Windows, Vulkan on Linux. It is the same demosaic, \
                 in less time where the card is the faster of the two. The card works in single \
                 precision, so some values of the picture come out a step of sixteen bits beside \
                 the processor's. Where no card answers, the card is slower than the processor \
                 or gives up on the way, the processor does the work and the picture is its own. \
                 It applies to the next X-Trans file that is opened.",
            )
            .changed();
        if changed {
            self.xtrans_card = on;
            mimizan_cli::xtrans_dng::use_card(on);
            self.persist();
        }
        if !self.xtrans_card {
            return;
        }
        let answer = self.card_answer.get_or_insert_with(|| {
            let answer = Arc::new(OnceLock::new());
            let told = Arc::clone(&answer);
            if let Err(e) = crate::worker::background("mimizan-card", &self.ctx, move || {
                let result = std::panic::catch_unwind(mimizan_cli::xtrans_dng::card)
                    .unwrap_or_else(|_| Err("graphics card check stopped".into()));
                let _ = told.set(result);
            }) {
                let _ = answer.set(Err(e.to_string()));
            }
            answer
        });
        let line = match answer.get() {
            None => "Asking the system for its graphics card.".to_owned(),
            Some(Ok(name)) => name.clone(),
            Some(Err(why)) => format!("Graphics card check failed: {why}."),
        };
        ui.label(RichText::new(line).weak());
    }

    /// *Markesteijn demosaic*, the other reading of an X-Trans file this
    /// program wrote. Off, the program's own demosaic. The DNG beside the
    /// RAF is written again, and the view stays where it is. A 1-pass has
    /// no false-colour suppression. The writing waits until the pointer is
    /// up, so dragging the slider is one demosaic.
    #[cfg(feature = "ports")]
    fn xtrans_box(&mut self, ui: &mut egui::Ui, s: &Session) {
        let mut on = self.xtrans_markesteijn;
        let mut passes = if self.xtrans_passes == 1 { 1u8 } else { 3 };
        let mut suppression = self.xtrans_suppression.min(5);
        let hover = if self.xtrans_mosaic {
            "Demosaic this X-Trans mosaic with Markesteijn. Nothing is written beside the file, and the \
             view stays where it is. Off, the file is this program's own demosaic, which is where it \
             opens. 1-pass or 3-pass. False-colour suppression is the 3-pass, from 0 to 5, and 0 is none. \
             A drag demosaics once."
        } else {
            "Demosaic this X-Trans file with Markesteijn. The DNG beside the RAF is written again \
             when the control is released, and the view stays where it is. Off, the file is this \
             program's own demosaic, which is where it opens. 1-pass or 3-pass. False-colour \
             suppression is the 3-pass, from 0 to 5, and 0 is none. A drag writes once."
        };
        let on_changed = ui.checkbox(&mut on, "Markesteijn demosaic").on_hover_text(hover).changed();
        let mut pass_changed = false;
        ui.add_enabled_ui(on, |ui| {
            ui.horizontal(|ui| {
                pass_changed |= ui.radio_value(&mut passes, 1, "1-pass (medium)").changed();
                pass_changed |= ui.radio_value(&mut passes, 3, "3-pass (best)").changed();
            });
        });
        let suppression_changed = ui
            .add_enabled(
                on && passes == 3,
                egui::Slider::new(&mut suppression, 0..=5).integer().text("false colour"),
            )
            .on_hover_text(if self.xtrans_mosaic {
                "False-colour suppression on the 3-pass. 0 is none. The 1-pass leaves it off. \
                 The picture is demosaiced when the slider is released, once."
            } else {
                "False-colour suppression on the 3-pass. 0 is none. The 1-pass leaves it off. \
                 The picture is written when the slider is released, once."
            })
            .changed();
        if !on_changed && !pass_changed && !suppression_changed {
            return;
        }
        if on == self.xtrans_markesteijn
            && passes == self.xtrans_passes
            && suppression == self.xtrans_suppression
        {
            return;
        }
        if !self.xtrans_mosaic && crate::fuji::raf_beside(&s.path).is_none() {
            self.log(crate::fuji::RAF_GONE.to_owned());
            return;
        }
        self.xtrans_markesteijn = on;
        self.xtrans_passes = passes;
        self.xtrans_suppression = suppression;
        self.xtrans_pending = true;
        self.persist();
    }

    /// One demosaic for the choice the controls settled on. A drag keeps
    /// the latest value and waits. A demosaic already running finishes,
    /// and the frame it is done starts one more when the choice moved.
    fn settle_xtrans(&mut self, pointer_down: bool) {
        if !xtrans_due(self.xtrans_pending, pointer_down, self.busy.is_some()) {
            return;
        }
        let Some(path) = self.session.as_ref().map(|s| s.path.clone()) else {
            self.xtrans_pending = false;
            return;
        };
        self.xtrans_pending = false;
        if !self.xtrans_ours && !self.xtrans_mosaic {
            return;
        }
        if !self.xtrans_mosaic && crate::fuji::raf_beside(&path).is_none() {
            self.log(crate::fuji::RAF_GONE.to_owned());
            return;
        }
        let ask = crate::fuji::Reading::choose(
            self.xtrans_markesteijn,
            self.xtrans_passes,
            self.xtrans_suppression,
        );
        if !crate::fuji::file_has(&path, ask) {
            self.open_anew(path);
        }
    }

    /// What the process line explains: for a plate, the weights the
    /// taking filters resolve to on the balanced channels, and the
    /// emulsion behind the Wratten glass.
    fn process_hover(&self, s: &Session) -> String {
        let mut text = String::from(
            "The process this file is developed in: the monochrome negative, or the three-colour \
             plate with its taking filters. The switch is in the Enlarger's title (P); the filters \
             and the lamps are there too, the primaries in Print.",
        );
        let Some(p) = self.edit.plate else {
            // The monochrome mix: R + G + B = 1 on the balanced channels.
            let w = self.weights();
            let raw = w.balanced_to_raw(s.wb());
            text.push_str(&format!(
                "\n\nThe mix on the balanced channels: R {:.3} G {:.3} B {:.3}; on the sensor \
                 channels before white balance R {:.3} G {:.3} B {:.3}. A Wratten glass is an \
                 approximation from typical filter curves, not a measured fit; resolution and grain \
                 are unchanged, only band-limited chroma noise is added.",
                w.r, w.g, w.b, raw.r, raw.g, raw.b
            ));
            return text;
        };
        if p.filters == PlateFilters::Wratten {
            // The emulsion behind the glass is a fact of the file, not a choice.
            match s.camera_file_path.as_ref().and_then(|f| f.file_name()) {
                Some(f) => text.push_str(&format!(
                    "\n\nBehind Wratten 25, 58 and 47: the panchromatic response calibrated for this \
                     sensor ({}). It sets how much the three plates overlap.",
                    f.to_string_lossy()
                )),
                None => text.push_str(
                    "\n\nBehind Wratten 25, 58 and 47: the native 0.25 / 0.50 / 0.25, red and blue equally \
                     sensitive, as no camera file calibrates this sensor. It sets how much the three \
                     plates overlap.",
                ),
            }
        }
        match self.plate_resolved.as_ref().map(|r| &r.weights) {
            Some(Ok(w)) => {
                text.push_str("\n\nThe three taking filters on the balanced channels R G B:");
                for (n, r) in ["red", "green", "blue"].iter().zip(w.rows.iter()) {
                    text.push_str(&format!("\n{n:<6} {:+.3} {:+.3} {:+.3}", r[0], r[1], r[2]));
                }
                if p.filters.needs_matrix() && !s.has_colour_matrix() {
                    text.push_str("\nNo matrix in this file: the channels are taken.");
                }
            }
            Some(Err(e)) => text.push_str(&format!("\n\nNo plate: {e}")),
            None => {}
        }
        text
    }

    fn process_label(&self, s: &Session) -> String {
        if s.is_mono() {
            return "monochrome (the sensor)".into();
        }
        match self.edit.plate {
            None => "monochrome negative".into(),
            Some(p) => {
                let filters = match self.plate_resolved.as_ref().map(|r| &r.weights) {
                    Some(Ok(w)) if w.filters != p.filters => {
                        format!("{} (no matrix: {})", p.filters.name(), w.filters.name())
                    }
                    _ => p.filters.name().to_string(),
                };
                format!("plate · {filters} · {}", space_name(p.space))
            }
        }
    }

    /// The plate's taking filters as the row over the paper, where the
    /// monochrome mix stands: the same decision, the filter in front of
    /// the paper. The camera set and the looks, which stand on it, are
    /// shown and not offered when the file carries no matrix: the
    /// channels would be taken.
    fn plate_filter_strip(&mut self, ui: &mut egui::Ui, s: &Session, width: f32) {
        let Some(mut params) = self.edit.plate else { return };
        if let Some(film) = &s.negative.info.film {
            let (note, more) = match film.kind {
                FilmKind::Colour => (
                    "A colour negative: the plate is its three layers, as the camera's channels saw them.",
                    "A camera's matrix and the Wratten glasses are made for the light of a scene. Behind a \
                     colour negative there is none: there are three layers of dye, and each channel reads \
                     one. The two lamps lay the layers on one another.",
                ),
                FilmKind::BlackAndWhite => (
                    "A black-and-white film: the three frames of the plate are one picture.",
                    "The film has no colour, so the plate prints it three times alike. The two lamps then \
                     tone the print, warm or cold. Monochrome is the same picture in one frame.",
                ),
            };
            ui.label(RichText::new(note).weak()).on_hover_text(more);
            return;
        }
        let has_matrix = s.has_colour_matrix();
        let fields: Vec<Field> = PlateFilters::ALL
            .into_iter()
            .map(|f| {
                let what = match f {
                    PlateFilters::Camera => "The camera's colour matrix, as a RAW converter applies it",
                    PlateFilters::Wratten => {
                        "Wratten 25, 58 and 47 in front of the panchromatic emulsion: the softer palette of \
                         the historical glass"
                    }
                    PlateFilters::Channels => "The sensor's channels as they are, straight into R, G and B",
                    PlateFilters::Standard => {
                        "A look on the camera's matrix: the everyday palette, fuller than the matrix alone"
                    }
                    PlateFilters::Vivid => "A look on the camera's matrix: strong, saturated colour",
                    PlateFilters::Documentary => {
                        "A look on the camera's matrix: quiet colour, blue and green held back"
                    }
                    PlateFilters::Album => {
                        "A look on the camera's matrix: the palette of a print from colour negative film, \
                         blue towards cyan, green cooler"
                    }
                    PlateFilters::Bleach => {
                        "A look on the camera's matrix: most of the colour taken out, as a bleach bypass \
                         leaves it"
                    }
                };
                let missing = f.needs_matrix() && !has_matrix;
                let hover =
                    if missing { format!("{what}: this file carries none.") } else { format!("{what}.") };
                Field::new(capitalise(f.name()), Color32::WHITE, hover).dimmed(missing)
            })
            .collect();
        let selected = PlateFilters::ALL.iter().position(|f| *f == params.filters);
        if let Some(k) = filter_strip(ui, "plate-strip", &fields, selected, width) {
            params.filters = PlateFilters::ALL[k];
        }
        if self.edit.plate != Some(params) {
            self.edit.plate = Some(params);
        }
    }

    /// The machine's cores. The body runs only while the section is open,
    /// and that is the only time a reading is taken.
    fn cpu_section(&mut self, ui: &mut egui::Ui) {
        ui.ctx().request_repaint_after(crate::cpu::SAMPLE_EVERY);
        ui.label(RichText::new("The machine's cores, four times a second.").weak().small());
        match self.cpu.sample() {
            CpuView::Waiting => {
                ui.label(RichText::new("reading…").weak());
            }
            CpuView::Cores(loads) if loads.is_empty() => {
                ui.label(RichText::new("no cores").weak());
            }
            CpuView::Cores(loads) => {
                for (i, load) in loads.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            Vec2::new(28.0, ui.spacing().interact_size.y),
                            egui::Label::new(RichText::new(format!("{i}")).weak().small()),
                        );
                        ui.add(egui::ProgressBar::new((load / 100.0).clamp(0.0, 1.0)).show_percentage());
                    });
                }
            }
        }
    }

    fn histogram_section(&mut self, ui: &mut egui::Ui) {
        ui.heading("Histogram");
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.hist_source, HistSource::View, "print").on_hover_text(
                "The full-resolution negative after placing and the paper or look, as the TIFF gets it. \
                 black/white: pixels at 0 and 65535 in 16 bit",
            );
            ui.radio_value(&mut self.hist_source, HistSource::Negative, "negative").on_hover_text(
                "The full-resolution linear mix before any placing or curve, drawn on a gamma-2.2 axis, as \
                 the negative's TIFF holds it: the axis ends at 1, or at the highest value when highlights \
                 stand above 1. black/white: pixels at 0 and 65535 in 16 bit",
            );
            let raw_tip = if self.session.as_ref().is_some_and(|s| s.is_mono()) {
                "The sensor as shot, one channel, normalised by its black and white level, on a gamma-2.2 axis. \
                 The percentage is pixels at the white level."
            } else if self.session.as_ref().is_some_and(|s| s.is_channels()) {
                "The file's three channels (R, G, B) as it holds them, each normalised by its black and \
                 white level, on a gamma-2.2 axis. The percentages are pixels at the white level."
            } else {
                "The four sensor channels as shot (R, G1, G2, B by tile position), each normalised by its \
                 black and white level, on a gamma-2.2 axis. The percentages are pixels at the white level."
            };
            ui.radio_value(&mut self.hist_source, HistSource::Raw, "raw").on_hover_text(raw_tip);
            ui.checkbox(&mut self.hist_log, "log");
        });
        let width = ui.available_width().min(300.0);
        if self.hist_source == HistSource::Raw {
            match &self.session {
                Some(s) => raw_histogram_widget(ui, &s.raw_hist, egui::vec2(width, 96.0), self.hist_log),
                None => {
                    ui.label(RichText::new("no file").weak());
                }
            }
            ui.add_space(10.0);
            ui.separator();
            return;
        }
        let h = match self.hist_source {
            HistSource::Negative => &self.hist_negative,
            _ => &self.hist_view,
        };
        let channels = (self.hist_source == HistSource::View).then_some(self.hist_rgb.as_ref()).flatten();
        histogram_widget(ui, h, channels, egui::vec2(width, 96.0), self.hist_log);
        if h.total > 0 {
            let lo = 100.0 * h.clipped_low();
            let hi = 100.0 * h.clipped_high();
            let warn = |v: f64| v >= 0.5;
            ui.horizontal(|ui| {
                let t = format!("black {lo:.2} %");
                ui.label(if warn(lo) {
                    RichText::new(t).color(Color32::from_rgb(255, 120, 80))
                } else {
                    RichText::new(t).weak()
                });
                ui.label(RichText::new(format!("mean {:.1} %", 100.0 * h.mean)).weak());
                let t = format!("white {hi:.2} %");
                ui.label(if warn(hi) {
                    RichText::new(t).color(Color32::from_rgb(255, 120, 80))
                } else {
                    RichText::new(t).weak()
                });
            });
        }
        ui.add_space(10.0);
        ui.separator();
    }

    /// The mix as one row over the paper: Native, Pan (the camera file) and
    /// the classic glasses in front of it, each field its explanation as
    /// hover text; no field lit while the weights stand elsewhere.
    fn mix_strip(&mut self, ui: &mut egui::Ui, width: f32) {
        let cam = self.session.as_ref().and_then(|s| {
            s.camera_file.as_ref().map(|c| (s.default_weights(), c.weights(), c.weights_space))
        });
        // Filters sit in front of the calibrated response; native without a file.
        let base = cam.map(|c| c.0).unwrap_or_default();
        let current = self.weights();
        let same = |a: &Weights, b: &Weights| (a.r - b.r).abs() < 5e-4 && (a.b - b.b).abs() < 5e-4;
        let mut fields: Vec<Field> = Vec::new();
        let mut targets: Vec<Option<Weights>> = Vec::new();
        // The field the weights stand on, if any; a later one wins a tie.
        let mut selected: Option<usize> = None;
        let native = Weights::default();
        fields.push(Field::new(
            MIX_NATIVE,
            Color32::WHITE,
            "¼ ½ ¼: the Bayer luminance, no colour weighed in.",
        ));
        targets.push(Some(native));
        if same(&current, &native) {
            selected = Some(0);
        }
        match cam {
            Some((w, _, _)) => {
                fields.push(Field::new(
                    filter_short(ColorFilter::None),
                    Color32::WHITE,
                    "The panchromatic response, calibrated for this sensor.",
                ));
                targets.push(Some(w));
                if same(&current, &w) {
                    selected = Some(1);
                }
            }
            None => {
                fields.push(
                    Field::new(
                        filter_short(ColorFilter::None),
                        Color32::WHITE,
                        "The panchromatic response, calibrated for the sensor: no camera file for this one.",
                    )
                    .dimmed(true),
                );
                targets.push(None);
            }
        }
        for f in ColorFilter::ALL.into_iter().filter(|f| *f != ColorFilter::None) {
            let w = base.filtered(f);
            let hover = format!("Wratten {}, {}: {}.", f.wratten().unwrap_or(0), f.colour(), f.effect());
            // A response with nothing behind this glass (all its weight on
            // a channel the filter stops) has no mix to offer.
            if w.validate().is_err() {
                let hover = format!("{hover} This sensor's response passes nothing through it.");
                fields.push(Field::new(filter_short(f), filter_ink(f), hover).dimmed(true));
                targets.push(None);
                continue;
            }
            fields.push(Field::new(filter_short(f), filter_ink(f), hover));
            targets.push(Some(w));
            if same(&current, &w) {
                selected = Some(fields.len() - 1);
            }
        }
        if let Some(w) = filter_strip(ui, "mix-strip", &fields, selected, width).and_then(|k| targets[k]) {
            self.set_weights(w);
        }
    }

    /// The Enlarger window's body, laid out at the width its controls need
    /// ([`enlarger_content_width`]) and clipped to the glass: nothing
    /// wraps, nothing shrinks, and this window does not scroll.
    fn enlarger_panel(&mut self, ui: &mut egui::Ui) {
        let visible = ui.available_width().max(0.0);
        let plate = self.edit.plate.is_some() && !self.session.as_ref().is_some_and(|s| s.is_mono());
        let width = visible.max(enlarger_content_width(ui, plate));
        let origin = ui.cursor().min;
        // Taller than the glass, so a short window does not squeeze the rows.
        // The clip stays the glass. The used rectangle is what sizes the dock.
        let wide = Rect::from_min_size(origin, Vec2::new(width, 420.0));
        let clip = ui.clip_rect();
        let mut body = ui.new_child(
            egui::UiBuilder::new().max_rect(wide).layout(egui::Layout::top_down(egui::Align::Min)),
        );
        body.set_clip_rect(clip);
        let editing = !self.another_file_on_the_way();
        body.add_enabled_ui(editing, |ui| self.zones_column(ui, width));
        let used = body.min_rect();
        drop(body);
        ui.advance_cursor_after_rect(used);
    }

    /// The paper strip and lamp bars remember their settings by file.
    fn picture_id(&self) -> egui::Id {
        egui::Id::new(self.session.as_ref().map(|s| s.path.as_path()))
    }

    /// The filter as one row, what it leaves to say, the paper strip, the
    /// pair it stands for and the paper's ends.
    fn zones_column(&mut self, ui: &mut egui::Ui, width: f32) {
        let mono = self.session.as_ref().is_some_and(|s| s.is_mono());
        let plate = !mono && self.edit.plate.is_some();
        let session = self.session.clone();
        // The filter, the width of the paper under it.
        if mono {
            ui.label(RichText::new("The sensor has no colour filter. This is the measurement.").weak());
        } else if plate {
            if let Some(s) = &session {
                self.plate_filter_strip(ui, s, width);
            }
        } else if self.shown_film() == Some(FilmKind::BlackAndWhite) {
            ui.label(
                RichText::new("A black-and-white film: there is no colour for a filter to take.").weak(),
            );
        } else {
            self.mix_strip(ui, width);
        }
        ui.add_space(6.0);
        let Some(split) = self.edit.recipe.curve.as_paper().cloned() else {
            // A look from a file or an older recipe: no paper to expose.
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "This recipe prints through the look \"{}\", not on paper.",
                        self.edit.recipe.curve.name()
                    ))
                    .weak(),
                )
                .wrap_mode(egui::TextWrapMode::Extend),
            );
            if ui
                .button("Print on paper")
                .on_hover_text("Replace the look by the paper at its base exposure")
                .clicked()
            {
                self.edit.recipe.curve = Tone::paper();
            }
            return;
        };
        let mut split = split;
        let moved = paper_strip(
            ui,
            self.picture_id(),
            &mut split,
            width,
            self.screen(),
            grade_hint_shows(self.grade_moves),
        );
        if moved > 0 {
            let next = grade_hint_advance(self.grade_moves, moved);
            if next != self.grade_moves {
                self.grade_moves = next;
                self.persist();
            }
        }
        if self.edit.recipe.curve.as_paper() != Some(&split) {
            self.edit.recipe.curve = Tone::Paper(split.clone());
        }
        ui.add_space(4.0);
        let curve = split.curve();
        // A plate's lamps stand under this line as two bars. They are set
        // by eye and say no number, and neither does the line. C and V
        // carry them to another picture.
        ui.add(
            egui::Label::new(
                RichText::new(grade_line(&paper::grade_label(curve.grade()), curve.scene_range_stops()))
                    .weak(),
            )
            .wrap_mode(egui::TextWrapMode::Extend),
        )
        .on_hover_text(
            "The single filter grade this pair of exposures equals (by its ISO range), and the scene \
             stops between the paper's first tone and its near-black. The two exposures themselves \
             are in the recipe file.",
        );
        if self.plate_view().is_some() {
            self.lamp_bars(ui, width);
        }
        if self.edit.recipe.place != 0.0 {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("place {:+.2}", self.edit.recipe.place)).weak().small())
                    .on_hover_text(
                        "A placing from the recipe, in scene stops; the strip moves both exposures instead.",
                    );
                if ui.small_button("0").on_hover_text("Drop the placing").clicked() {
                    self.edit.recipe.place = 0.0;
                }
            });
        }
    }

    /// The projector's lamps, under the paper: stops added to the red and
    /// the blue positive. Green is the reference and has none. The only
    /// colour control a plate has: two bars the width of the paper.
    fn lamp_bars(&mut self, ui: &mut egui::Ui, width: f32) {
        ui.add_space(6.0);
        let [mut red, mut blue] = self.edit.lamps;
        let picture = self.picture_id();
        lamp_bar(ui, picture, Lamp::Red, &mut red, width);
        ui.add_space(4.0);
        lamp_bar(ui, picture, Lamp::Blue, &mut blue, width);
        let lamps = [red.clamp(-LAMP_LIMIT, LAMP_LIMIT), blue.clamp(-LAMP_LIMIT, LAMP_LIMIT)];
        if lamps != self.edit.lamps {
            self.edit.lamps = lamps;
            // The line over the bars was written before they moved.
            ui.ctx().request_repaint();
        }
    }

    /// Right window, step 3: the print and its export. The export stands
    /// at the foot and stays there; the print's controls are above it and
    /// scroll when the window is short. A window too short to hold both
    /// scrolls as one, the export last.
    fn print_dock(&mut self, ui: &mut egui::Ui) {
        if ui.available_height() < PRINT_FOOT_ROOM {
            dock_scroll(ui, |ui| {
                let width = ui.available_width();
                self.print_panel(ui);
                ui.add_space(6.0);
                self.print_foot(ui, width, false);
            });
            return;
        }
        let width = ui.available_width();
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            self.print_foot(ui, width, true);
            let above = ui.available_rect_before_wrap();
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(above).layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| dock_scroll(ui, |ui| self.print_panel(ui)),
            );
        });
    }

    /// The print's controls: the file, the sheet, the print box and the
    /// sharpening.
    fn print_panel(&mut self, ui: &mut egui::Ui) {
        // The window's width, taken once. egui widens a ui to hold a row
        // that runs past it, and every later row would then be laid out
        // against that wider edge: a right-aligned control walks out of the
        // window, a full-width button grows past it. Rows that reach the
        // right edge are measured against this width instead, and a row
        // that still runs past it is reported, once, in the log.
        let editing = !self.another_file_on_the_way();
        ui.add_enabled_ui(editing, |ui| {
            let width = ui.available_width();
            let left = ui.max_rect().left();
            self.print_section(ui, width);
            ui.add_space(8.0);
            self.peak_controls(ui, width);
            self.note_print_overflow(ui, left, width);
        });
    }

    /// The export, at the foot of the Print window: a line, the button
    /// that writes the print, named by its file; the negative for another
    /// program; and what the export holds in memory. `upward` is the foot
    /// that stays: laid from the floor up, so the last comes first.
    fn print_foot(&mut self, ui: &mut egui::Ui, width: f32, upward: bool) {
        let left = ui.max_rect().left();
        let idle = self.busy.is_none();
        let has = self.session.is_some();
        let mut parts = [Foot::Line, Foot::Export, Foot::Negative, Foot::Memory];
        if upward {
            parts.reverse();
        }
        for part in parts {
            match part {
                Foot::Line => {
                    ui.separator();
                }
                Foot::Export => {
                    let hover = self.export_hover_text();
                    let label =
                        format!("Export {}…", file_kind_name(self.file_format(), self.tiff_eight_bit));
                    if ui
                        .add_enabled(idle && has, Chip::keep(&label).wide(width).height(30.0))
                        .on_disabled_hover_text(hover.clone())
                        .on_hover_text(hover)
                        .clicked()
                        && self.export_memory_allows()
                    {
                        self.start_export();
                    }
                }
                Foot::Negative => {
                    let mut hover = self.linear_hover_text();
                    // Part of the purchase in the Mac App Store build: the
                    // button says so and opens the question.
                    let negative = if self.unlock.locked() {
                        hover
                            .push_str("\n\nPart of the one purchase that unlocks the TIFF and the negative.");
                        format!("Negative…  {LOCKED_MARK}")
                    } else {
                        "Negative…".to_string()
                    };
                    if ui
                        .add_enabled(
                            idle && has,
                            egui::Button::new(negative).min_size(Vec2::new(width, 24.0)),
                        )
                        .on_disabled_hover_text(hover.clone())
                        .on_hover_text(hover)
                        .clicked()
                    {
                        self.start_linear_export();
                    }
                }
                Foot::Memory => self.print_memory_line(ui),
            }
        }
        self.note_print_overflow(ui, left, width);
    }

    /// What the export holds at once, by its name: beside a picture's
    /// pixels the bare figure read as the size of the file. Red once the
    /// machine cannot; and the note of a first click that was held back,
    /// while the estimate it was about is the current one.
    fn print_memory_line(&self, ui: &mut egui::Ui) {
        let Some(need) = self.export_memory() else { return };
        let samples = self.print_recipe().sheet_samples();
        let (text, colour) = if samples.is_some_and(|n| n > STRIP_SHEET_MAX_PX) {
            (
                format!(
                    "the sheet is {} samples, past the {} a strip TIFF can hold",
                    samples.unwrap_or(0),
                    STRIP_SHEET_MAX_PX
                ),
                ui.visuals().error_fg_color,
            )
        } else if self.print_recipe().sheet_needs_strips() && self.file_format() != ExportFormat::Tiff {
            (
                "a sheet past one plane is a TIFF, and this export is a JPEG".to_string(),
                ui.visuals().error_fg_color,
            )
        } else if self.print_recipe().sheet_needs_strips() {
            (
                format!(
                    "the sheet is past one plane of memory, so the TIFF is written in strips ({})",
                    memory_text(need)
                ),
                ui.visuals().warn_fg_color,
            )
        } else if self.export_warned == Some(need) {
            (
                format!("About {} at once, more than is free. Export again to go ahead.", memory_text(need)),
                ui.visuals().warn_fg_color,
            )
        } else if self.ram_total > 0 && need > self.ram_total && self.file_format() == ExportFormat::Tiff {
            (
                format!(
                    "the export holds about {} of memory, so the TIFF is written in strips",
                    memory_text(need)
                ),
                ui.visuals().warn_fg_color,
            )
        } else if self.ram_total > 0 && need > self.ram_total {
            (
                format!("the export holds about {} of memory, more than this machine has", memory_text(need)),
                ui.visuals().error_fg_color,
            )
        } else {
            (
                format!("the export holds about {} of memory", memory_text(need)),
                ui.visuals().weak_text_color(),
            )
        };
        ui.add(egui::Label::new(RichText::new(text).color(colour)).wrap()).on_hover_text(
            "Memory the export holds at its widest point. \
             A TIFF above what the machine has is written in strips, the same file. \
             A JPEG above that is refused. \
             Above what is free, and still within the machine, it asks twice.",
        );
    }

    /// A row that runs past the window's right edge is said once, in the log.
    fn note_print_overflow(&mut self, ui: &egui::Ui, left: f32, width: f32) {
        let over = ui.min_rect().right() - (left + width);
        if over > 0.5 && !self.print_overflow_logged {
            self.print_overflow_logged = true;
            self.log(format!("the Print window's content runs {over:.0} pt past its right edge"));
        }
    }

    /// The phone's sharpening mode stays off on the desktop. Peak is a
    /// separate field and is not cleared here. Assigned only when it is
    /// not already off, so the history stays still.
    fn clear_desktop_sharpen(&mut self) {
        if self.edit.recipe.sharpen != Sharpen::Off {
            self.edit.recipe.sharpen = Sharpen::Off;
        }
    }

    /// The print: size, resolution, border and resampling. The phone's
    /// sharpening mode stays off. Peak, below the tile, is the desktop
    /// high-pass. The 1:1 box is the print pixels.
    fn print_section(&mut self, ui: &mut egui::Ui, width: f32) {
        // The file the export writes, first: it is the process's. The
        // container, its depth and the grey sheet's channels are the
        // program's, remembered across files: the same sheet as the file
        // the archive keeps or as the file a print service takes. Two
        // boxes, so the row fits the window with "Adobe RGB" in the second.
        let bits = self.export_bits();
        let settings_changed = ui
            .horizontal(|ui| {
                print_field_label(ui, "file");
                let mut changed = false;
                let kinds = [
                    (
                        ExportFormat::Tiff,
                        false,
                        "65 536 steps a channel, the ICC profile embedded, the recipe in the description.                          The print for the archive and one's own printer.",
                    ),
                    (
                        ExportFormat::Tiff,
                        true,
                        "256 steps a channel, half the file, the ICC profile embedded, the recipe in the                          description. What most print services ask for.",
                    ),
                    (
                        ExportFormat::Jpeg,
                        self.tiff_eight_bit,
                        "8 bit at quality 100, no chroma subsampling, the same ICC profile and the dpi                          embedded, no description. The print for the screen, the web, and a print service                          with a limit on the file's size.",
                    ),
                ];
                // The Mac App Store build before its purchase writes the
                // JPEG. A TIFF chosen there is kept as the wish and asks
                // for the purchase; the JPEG stays the file until then.
                let locked = self.unlock.locked();
                let current = self.file_format();
                egui::ComboBox::from_id_salt("export-file")
                    .selected_text(file_kind_name(current, self.tiff_eight_bit))
                    .show_ui(ui, |ui| {
                        for (format, eight_bit, hover) in kinds {
                            let chosen = current == format
                                && (format == ExportFormat::Jpeg || self.tiff_eight_bit == eight_bit);
                            let paid = locked && format == ExportFormat::Tiff;
                            let name = file_kind_name(format, eight_bit);
                            let label = if paid { format!("{name}  {LOCKED_MARK}") } else { name.to_string() };
                            if ui.selectable_label(chosen, label).on_hover_text(hover).clicked() && !chosen {
                                self.format = format;
                                self.tiff_eight_bit = eight_bit;
                                changed = true;
                                if paid {
                                    self.unlock.ask();
                                }
                            }
                        }
                    })
                    .response
                    .on_hover_text("The file the Export button writes.");
                match self.edit.plate {
                    Some(mut params) => {
                        // The primaries the plates are projected through: the file's profile.
                        egui::ComboBox::from_id_salt("plate-space")
                            .selected_text(space_name(params.space))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut params.space, PlateSpace::AdobeRgb, "Adobe RGB")
                                    .on_hover_text(
                                        "The primaries and the gamma of Adobe RGB (1998): its curve is the                                          paper's gamma 2.2 and its gamut holds the saturated primaries. The                                          profile in the file is made here and says \"compatible with Adobe \
                                         RGB (1998)\"; a print service that looks for Adobe's own profile by \
                                         its name may not know it.",
                                    );
                                ui.selectable_value(&mut params.space, PlateSpace::Srgb, "sRGB").on_hover_text(
                                    "sRGB, primaries and curve, under the profile sRGB IEC61966-2.1: the                                      file every print service and every screen reads. The print's values                                      are encoded again on the sRGB curve; the light they stand for is the                                      same.",
                                );
                            })
                            .response
                            .on_hover_text(format!(
                                "The three positives as the channels of one {bits} RGB file. These are the                                  projection primaries, and the profile of the file."
                            ));
                        if self.edit.plate != Some(params) {
                            self.edit.plate = Some(params);
                        }
                    }
                    None => {
                        let channels = [
                            (
                                false,
                                "The sheet as one grey channel with a gamma 2.2 profile: the smallest file,                                  for the archive and a printer driven as grey.",
                            ),
                            (
                                true,
                                "The sheet as RGB with three equal channels, in sRGB under the profile sRGB                                  IEC61966-2.1, for a print service that takes no greyscale file. Three                                  times the file, the same print.",
                            ),
                        ];
                        egui::ComboBox::from_id_salt("grey-channels")
                            .selected_text(grey_channels_name(self.grey_as_rgb))
                            .show_ui(ui, |ui| {
                                for (rgb, hover) in channels {
                                    changed |= ui
                                        .selectable_value(&mut self.grey_as_rgb, rgb, grey_channels_name(rgb))
                                        .on_hover_text(hover)
                                        .changed();
                                }
                            })
                            .response
                            .on_hover_text(format!(
                                "The channels of the {bits} file. Its profile: {}.",
                                self.export_profile()
                            ));
                    }
                }
                changed
            })
            .inner;
        if settings_changed {
            // These are settings of the program, not of the recipe.
            self.persist();
        }
        // One rule for the sheet: the fields are the sheet in the printer.
        // It has the crop's proportion: type one side and the other
        // follows the picture. Or it is free: both sides as typed, a
        // paper a print service offers. Either way the rings are taken
        // from inside the sheet and the picture fills what they leave,
        // centred. 1:1 is the sheet that is the picture's pixels, nothing
        // more: the start, lit while the file is still that.
        let has_file = self.session.is_some();
        let one_to_one_now = self.is_one_to_one();
        let row_h = ui.spacing().interact_size.y;
        let (one_to_one, ruler_changed) = ui
            .allocate_ui_with_layout(
                Vec2::new(width, row_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    print_field_label(ui, "size");
                    let one = ui
                        .add_enabled(has_file, Chip::toggle("1:1", one_to_one_now).height(row_h))
                        .on_hover_text(
                            "The sheet is the picture's pixels: no border, no black edge, no scaling. \
                         The start, lit while the sheet is that; the sheet typed from here stands, \
                         and rings, crop and dpi fit the picture inside it.",
                        )
                        .clicked();
                    // The ruler, at the right of the same row: the unit every
                    // length below is shown and typed in. The recipe keeps inches
                    // and millimetres whichever is chosen.
                    let ruler_changed = ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let rulers = Ruler::ALL.map(|r| {
                                let hover = match r {
                                    Ruler::Metric => {
                                        "Centimetres for the sheet, millimetres for the border and the black edge"
                                    }
                                    Ruler::Imperial => "Inches",
                                    Ruler::Pixels => "Pixels of the file, at the dpi below",
                                };
                                (r.name(), hover, false)
                            });
                            let now = Ruler::ALL.iter().position(|r| *r == self.ruler).unwrap_or(0);
                            match toolbar::choice(ui, "ruler-choice", &rulers, now) {
                                Some(k) => {
                                    self.ruler = Ruler::ALL[k];
                                    true
                                }
                                None => false,
                            }
                        })
                        .inner;
                    (one, ruler_changed)
                },
            )
            .inner;
        if ruler_changed {
            // The ruler is a setting of the program, not of the recipe: it
            // is written down as soon as it is switched.
            self.persist();
        }
        if one_to_one {
            self.set_one_to_one();
        }
        let dpi_before = self.edit.recipe.dpi;
        let rings_before = (self.edit.recipe.border_px(), self.edit.recipe.black_px());
        let (width_changed, height_changed, free_clicked) = ui
            .horizontal(|ui| {
                print_field_label(ui, "");
                let ruler = self.ruler;
                let dpi = self.edit.recipe.dpi;
                // The rings must leave the picture at least a millimetre.
                let least = 2.0 * self.edit.recipe.frame_px() as f64 / dpi.max(1.0) * 2.54 + 0.1;
                let hover = if self.sheet_free {
                    "The sheet in the printer, each side as typed: a paper size of its own. Shown the                      picture's way, the long side where the picture's long side is. The border and the                      black edge are taken from inside it and the picture is fitted into what they leave,                      centred, with paper left over on two sides."
                } else {
                    "The sheet in the printer, in the crop's proportion: type one side, the other                      follows the picture. Shown the picture's way, the long side where the                      picture's long side is. The border and the black edge are taken from inside                      it and the picture fills what they leave, centred."
                };
                let width =
                    length_field(ui, &mut self.sheet_cm[0], Base::Cm, ruler, dpi, least..=SHEET_MAX_CM, has_file)
                        .on_hover_text(hover);
                ui.label("×");
                let height =
                    length_field(ui, &mut self.sheet_cm[1], Base::Cm, ruler, dpi, least..=SHEET_MAX_CM, has_file)
                        .on_hover_text(hover);
                let mut free = self.sheet_free;
                let free = ui
                    .checkbox(&mut free, "free")
                    .on_hover_text(
                        "Off: the sheet has the picture's proportion, and one side follows the other. On:                          the two sides are typed apart, for a paper a print service offers, such as                          30 × 40 cm for a picture of 2:3. The picture is fitted into it and centred; a                          new crop leaves the sheet as it is.",
                    )
                    .changed();
                (width.changed(), height.changed(), free)
            })
            .inner;
        if free_clicked {
            // A setting of the program, as the ruler is. Back to the
            // picture's proportion the sheet follows at once, its long
            // side held, as it does under a new crop.
            self.sheet_free = !self.sheet_free;
            self.persist();
            if !self.sheet_free && !self.is_one_to_one() {
                self.sheet_follows_crop();
            }
        }
        let dpi_changed = ui
            .horizontal(|ui| {
                print_field_label(ui, "dpi");
                // Taken on Enter or when the field is left, as the lengths
                // are: "300" typed is not 36, 36 and then 300 dpi, each
                // with a sheet that follows it.
                ui.add(
                    egui::DragValue::new(&mut self.edit.recipe.dpi)
                        .update_while_editing(false)
                        .range(36.0..=1200.0)
                        .clamp_existing_to_range(false)
                        .speed(1.0)
                        .suffix(" dpi"),
                )
                .on_hover_text(
                    "Pixels per inch, written into the TIFF. With the cm or in ruler the sheet keeps its size \
                     and the pixels follow; with the px ruler the pixels stay and the size follows.",
                )
                .changed()
            })
            .inner;
        if width_changed {
            self.apply_sheet(SheetSide::Width);
        } else if height_changed {
            self.apply_sheet(SheetSide::Height);
        } else if dpi_changed && (dpi_before - self.edit.recipe.dpi).abs() > f64::EPSILON {
            self.follow_dpi(dpi_before, rings_before);
        } else {
            self.show_sheet();
        }
        // border and black share the row. Wrapped, so a long value breaks
        // inside the column instead of widening the dock. The sheet stands
        // under a changed ring; the picture refits inside it.
        let ruler = self.ruler;
        let dpi = self.edit.recipe.dpi;
        ui.horizontal_wrapped(|ui| {
            print_field_label(ui, "border");
            length_field(ui, &mut self.edit.recipe.border_mm, Base::Mm, ruler, dpi, 0.0..=100.0, true)
                .on_hover_text(
                    "White paper around the picture, outside the black edge, taken from the sheet: at least this much; \
                     more on two sides where the sheet's ratio is not the picture's. Zero is off.",
                );
            ui.label(RichText::new("black").weak());
            length_field(ui, &mut self.edit.recipe.black_mm, Base::Mm, ruler, dpi, 0.0..=100.0, true).on_hover_text(
                "Black film edge against the picture, inside the white border when there is one, taken from the sheet. Either ring stands on its own. Zero is off.",
            );
            // The black edge is the outermost ring: it lies where a print
            // service cuts. Said on the row, which wraps when it is full.
            if black_edge_is_trimmed(self.edit.recipe.border_px(), self.edit.recipe.black_px()) {
                ui.label(RichText::new("at the trim").color(ui.visuals().warn_fg_color)).on_hover_text(
                    "The black edge reaches the sheet's edge. A print service prints a little larger                      than the paper and trims: about 2 mm on every side, and never quite evenly, so the                      edge comes back thinner and of unequal width. A white border outside it keeps it                      whole; or leave the rings off and let the service add its own.",
                );
            }
        });
        // What the sheet and its rings leave the picture, under them.
        self.print_sheet_line(ui);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            print_field_label(ui, "resample");
            let r = &mut self.edit.recipe.resample;
            egui::ComboBox::from_id_salt("resample").selected_text(r.name()).show_ui(ui, |ui| {
                for k in ResampleKernel::ALL {
                    ui.selectable_value(r, k, k.name()).on_hover_text(match k {
                        ResampleKernel::Lanczos3 => "Sharpest; rings at hard edges. The benchmark kernel",
                        ResampleKernel::Mitchell => {
                            "Mitchell–Netravali B=C=⅓: slight softness, little ringing"
                        }
                        ResampleKernel::CatmullRom => "Interpolating cubic; rings like a short Lanczos",
                        ResampleKernel::BSpline => "Default. No overshoot, visibly soft",
                        ResampleKernel::Area => {
                            "Box area. Down: the mean of the covered pixels. Up: the pixel, held"
                        }
                    });
                }
            });
        });
        self.sharpen_loupe(ui);
    }

    /// The picture inside the sheet and its scale from the negative's
    /// pixels, as a row of its own under the rings that leave it. Absent
    /// until a file is open.
    fn print_sheet_line(&self, ui: &mut egui::Ui) {
        let Some(l) = self.print_layout() else { return };
        let dpi = self.edit.recipe.dpi;
        if dpi <= 0.0 {
            return;
        }
        // The picture inside the sheet: what the fields above leave it.
        let inches = |px: usize| px as f64 / dpi;
        let physical = match self.ruler {
            Ruler::Metric => {
                format!("{:.1} × {:.1} cm · ", inches(l.image_w) * 2.54, inches(l.image_h) * 2.54)
            }
            Ruler::Imperial => format!("{:.2} × {:.2} in · ", inches(l.image_w), inches(l.image_h)),
            Ruler::Pixels => String::new(),
        };
        // The scale, so a sheet that resamples says so at a glance. It
        // stands here alone: the print box below is this scale's pixels.
        let (uw, uh) = self.picture_size();
        let scale = if l.image_w == uw && l.image_h == uh {
            "1:1".to_string()
        } else {
            format!("×{:.2}", l.image_w as f64 / uw.max(1) as f64)
        };
        ui.horizontal(|ui| {
            print_field_label(ui, "picture");
            // A long one breaks inside its column.
            let text = format!("{physical}{} × {} px · {scale}", l.image_w, l.image_h);
            ui.add(egui::Label::new(RichText::new(text).weak()).wrap()).on_hover_text(
                "The picture inside the rings, and its scale from the negative's pixels. \
                 The fields above are the whole file.",
            );
        });
    }

    /// Bytes the export holds at its widest, from the same layout the
    /// panel shows. Absent until a file is open.
    fn export_memory(&self) -> Option<u64> {
        // The whole negative; the estimate applies the straighten itself.
        let (w, h) = self.export_size_at(0.0);
        if w == 0 || h == 0 {
            return None;
        }
        let params = mimizan_core::print::PrintParams { recipe: self.print_recipe(), ..Default::default() };
        if self.plate_view().is_none() {
            // The mixed plane is built for this print and held to the end.
            // A monochrome sensor already is that plane.
            let mixes = self.session.as_ref().is_some_and(|s| !s.is_mono());
            return Some(grey_export_memory(w, h, &params, mixes));
        }
        // A plate holds its three mixed planes while one of them is
        // printed, and the finished positives beside the third: the same
        // figure the command refuses by.
        Some(mimizan_core::print::plate_memory_estimate(w, h, 1, &params))
    }

    /// Whether the export may start. A print that fits in free memory
    /// goes; one above everything the machine has is refused with the two
    /// figures; in between, the first click warns and the second goes.
    fn export_memory_allows(&mut self) -> bool {
        self.export_strips = false;
        let samples = self.print_recipe().sheet_samples();
        if samples.is_some_and(|n| n > STRIP_SHEET_MAX_PX) {
            self.export_warned = None;
            self.log(format!(
                "export not started: {} samples is past the {} a strip TIFF can hold",
                samples.unwrap_or(0),
                STRIP_SHEET_MAX_PX
            ));
            return false;
        }
        if self.print_recipe().sheet_needs_strips() {
            self.export_warned = None;
            if self.file_format() == ExportFormat::Tiff {
                self.export_strips = true;
                self.log("the sheet is past what one plane can hold; writing the TIFF in strips".to_string());
                return true;
            }
            self.log(
                "export not started: a sheet past one plane is a TIFF, and this export is a JPEG".to_string(),
            );
            return false;
        }
        let Some(need) = self.export_memory() else { return true };
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        let (total, available) = (sys.total_memory(), sys.available_memory());
        if total == 0 {
            return true;
        }
        if need as f64 <= available as f64 / 1.3 {
            self.export_warned = None;
            return true;
        }
        if need > total {
            self.export_warned = None;
            if self.file_format() == ExportFormat::Tiff {
                self.export_strips = true;
                self.log(format!(
                    "the print would hold about {} at once and this machine has {} in all; writing the TIFF in strips",
                    memory_text(need),
                    memory_text(total)
                ));
                return true;
            }
            self.log(format!(
                "export not started: it would hold about {} at once, this machine has {} in all",
                memory_text(need),
                memory_text(total)
            ));
            return false;
        }
        if self.export_warned == Some(need) {
            self.export_warned = None;
            return true;
        }
        self.export_warned = Some(need);
        self.log(format!(
            "export would hold about {} at once; {} is free. Export again to go ahead",
            memory_text(need),
            memory_text(available)
        ));
        false
    }

    /// The 1:1 box, as wide as this panel. Print pixels after the size
    /// step, the same ones the TIFF gets. Peak is in them only while the
    /// checkbox is on.
    fn sharpen_loupe(&mut self, ui: &mut egui::Ui) {
        self.loupe_open = true;
        let ppp = ui.pixels_per_point().max(f32::MIN_POSITIVE);
        let side = (ui.available_width() * ppp).round() as usize;
        self.loupe_px = side.clamp(64, 960);
        let mut drag = None;
        if self.session.is_none() {
            print_frame(ui, "Open a RAW file.");
        } else if let Some(tex) = &self.loupe_tex {
            let ppp = ui.pixels_per_point().max(f32::MIN_POSITIVE);
            let [w, h] = self.loupe_size;
            let size = Vec2::new(w as f32 / ppp, h as f32 / ppp);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::drag());
            if resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            let id = tex.id();
            ui.painter().image(id, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            ui.painter().rect(
                rect,
                0.0,
                Color32::TRANSPARENT,
                egui::Stroke::new(1.0, Color32::from_white_alpha(20)),
                egui::StrokeKind::Inside,
            );
            let resp = resp.on_hover_text(format!("{w} × {h} print px · 1:1 · drag to move"));
            if resp.dragged() {
                drag = Some((resp.drag_delta(), ppp));
            }
        } else {
            print_frame(ui, "rendering the print box…");
        }
        if self.session.is_some() {
            // What the box is and that it moves, where it was said in the
            // hover alone. The scale is the picture row's.
            let mut text = "the print's pixels · drag to move".to_string();
            if self.loupe_shown != self.loupe_sent {
                text.push_str(" · updating");
            }
            ui.label(RichText::new(text).weak());
        }
        if let Some((delta, ppp)) = drag {
            // The picture follows the hand. One screen pixel is one print pixel.
            self.nudge_loupe(delta, ppp);
        }
    }

    /// Move the loupe centre by a drag. `delta` is in points; the box is one
    /// print pixel per screen pixel, and the picture follows the pointer.
    fn nudge_loupe(&mut self, delta: Vec2, ppp: f32) {
        let Some(l) = self.loupe_layout() else { return };
        let Some(at) = self.sharpen_at.as_mut() else { return };
        let iw = (l.image_w.saturating_sub(1) as f64).max(1.0);
        let ih = (l.image_h.saturating_sub(1) as f64).max(1.0);
        at[0] = (at[0] - f64::from(delta.x * ppp) / iw).clamp(0.0, 1.0);
        at[1] = (at[1] - f64::from(delta.y * ppp) / ih).clamp(0.0, 1.0);
    }

    fn request_loupe(&mut self) {
        if self.spots_wait_for_planes() {
            return;
        }
        let Some([nx, ny]) = self.sharpen_at else { return };
        let Some(session) = self.session.clone() else { return };
        let key = (
            session.id,
            self.weights(),
            self.plate_view(),
            self.loupe_recipe(),
            self.export_orientation(),
            [nx, ny],
            self.loupe_px,
        );
        if self.loupe_key.as_ref() == Some(&key) {
            return;
        }
        self.loupe_key = Some(key);
        self.loupe_picture = self.shared_picture();
        self.loupe_sent = self.loupe_sent.wrapping_add(1);
        self.loupe.request(LoupeRequest {
            session,
            weights: self.weights(),
            plate: self.plate_view(),
            recipe: self.loupe_recipe(),
            orientation: self.export_orientation(),
            nx,
            ny,
            view: self.loupe_px,
            generation: self.loupe_sent,
        });
    }

    /// A picture is open, so the print box has a point. A new file and Apply
    /// put that point in the middle; this only fills a gap.
    fn ensure_loupe_point(&mut self) {
        if self.session.is_some() && self.sharpen_at.is_none() {
            self.sharpen_at = Some([0.5, 0.5]);
        }
    }

    /// The depth of the file the Export button writes.
    fn export_bits(&self) -> &'static str {
        match (self.file_format(), self.tiff_eight_bit) {
            (ExportFormat::Tiff, false) => "16 bit",
            (ExportFormat::Tiff, true) | (ExportFormat::Jpeg, _) => "8 bit",
        }
    }

    /// The description of the profile the export embeds.
    fn export_profile(&self) -> &'static str {
        let plate = self.plate_view().map(|p| p.space);
        mimizan_core::print::profile_name(&self.edit.recipe, plate, self.file_options())
    }

    /// What one export writes, for the Export button in the Print window.
    fn export_hover_text(&self) -> String {
        if self.session.is_none() {
            return "Open a RAW file first.".into();
        }
        let look = match &self.edit.recipe.curve {
            Tone::Paper(s) if s.soft == 0.0 && s.hard == 0.0 => "base paper".to_string(),
            Tone::Paper(s) => format!("paper (soft {:+.2}, hard {:+.2})", s.soft, s.hard),
            Tone::Look(l) => format!("look \"{}\"", l.name),
        };
        let (uw, uh) = self.picture_size();
        let (ow, oh) = self.print_layout().map(|l| (l.out_w, l.out_h)).unwrap_or((uw, uh));
        let rot = if self.rotation() != 0 {
            format!(", rotated {}°", 90 * self.rotation() as u16)
        } else {
            String::new()
        };
        let rot = format!("{rot}{}", self.straighten_text());
        let r = &self.edit.recipe;
        let local = if r.place != 0.0 { format!(", place {:+.2}", r.place) } else { String::new() };
        let sharpen = if r.peak.on {
            let radius = peak_print_radius(r.peak.radius, self.peak_scale());
            format!(", radius {radius:.2} px, amount {:.2}", r.peak.amount)
        } else {
            ", no sharpening".to_string()
        };
        // The JPEG has no description: the recipe stays in the file beside the RAW.
        let (ext, bits, described) = match (self.file_format(), self.tiff_eight_bit) {
            (ExportFormat::Tiff, false) => ("tif", "16 bit", true),
            (ExportFormat::Tiff, true) => ("tif", "8 bit", true),
            (ExportFormat::Jpeg, _) => ("jpg", "8 bit, quality 100", false),
        };
        let profile = self.export_profile();
        match self.plate_view() {
            Some(p) => {
                let lamps = if p.lamps[0] != 0.0 || p.lamps[2] != 0.0 {
                    format!(", lamps R {:+.2} B {:+.2}", p.lamps[0], p.lamps[2])
                } else {
                    String::new()
                };
                let desc = if described { ", recipe and plate in the description" } else { "" };
                format!(
                    "Writes the three-colour plate on the {look}{rot}{local}{lamps}:\n\
                     <name>.{ext}  {ow} x {oh} px, {bits} RGB, profile \"{profile}\", {} filters{sharpen}{desc}",
                    p.weights.filters.name()
                )
            }
            None => {
                let desc = if described { ", recipe in the description" } else { "" };
                let channels = if self.grey_as_rgb { "RGB, three equal channels" } else { "grey" };
                format!(
                    "Writes the print on the {look}{rot}{local}:\n\
                     <name>.{ext}  {ow} x {oh} px, {bits} {channels}, profile \"{profile}\"{sharpen}{desc}"
                )
            }
        }
    }

    /// What the linear export writes, for the Negative button.
    fn linear_hover_text(&self) -> String {
        let Some(s) = &self.session else { return "Open a RAW file first.".into() };
        let (w, h) = self.picture_size();
        let rot = if self.rotation() != 0 {
            format!(", turned {}°", 90 * self.rotation() as u16)
        } else {
            String::new()
        };
        let rot = format!("{rot}{}", self.straighten_text());
        let crop = if self.edit.recipe.crop.is_some() { ", the crop" } else { ", the whole frame" };
        if self.linear_is_dng() {
            format!(
                "Writes the separation for another program, no print{rot}{crop}:\n\
                 <name>.linear.dng  {w} x {h} px, linear DNG, three 16-bit channels a pixel (no demosaicing left to \
                 do), the camera's colour matrix and as-shot white balance in the tags. A RAW converter opens \
                 it as a RAW of this camera; the colour is band-limited to the carriers under the full \
                 luminance."
            )
        } else {
            // The mask is a second file no dialog names; the sandbox writes
            // it only inside the folder grant.
            let mask = if sandboxed() {
                " (inside the folder opened through Open; elsewhere the sandbox allows only the file named)"
            } else {
                ""
            };
            if s.is_mono() {
                format!(
                    "Writes the negative for another program, no print{rot}{crop}:\n\
                     <name>.tif  {w} x {h} px, 16 bit linear grey, the mask beside it as <name>.mask.tif{mask}"
                )
            } else {
                format!(
                    "Writes the mixed negative for another program, no print{rot}{crop}:\n\
                     <name>.tif  {w} x {h} px, 16 bit linear grey (the mix as it stands, weights in the \
                     description), the mask beside it as <name>.mask.tif{mask}"
                )
            }
        }
    }

    /// Long-side scale of the print, destination / source. The radius field
    /// shows print pixels: the stored negative radius times this scale.
    fn peak_scale(&self) -> f64 {
        self.print_layout().map(|l| l.enlargement).unwrap_or(1.0)
    }

    /// A new file, or a recipe just loaded. A saved peak stays in the fields.
    /// The measurement still runs, so reset can return to it.
    fn note_peak_source(&mut self) {
        self.peak_measure = None;
        self.peak_measured = None;
        self.peak_held = !self.edit.recipe.peak.is_unset();
        self.peak_arm = self.session.is_some() && self.screenshot_to.is_none();
    }

    /// The same file developed again: the pixels are new, so they are
    /// measured again. Whether the fields take that measurement is not
    /// read off the numbers, as it is for a new file: the first
    /// measurement filled them, and they would pass for the user's.
    fn note_redeveloped(&mut self) {
        let held = peak_held_after_redevelopment(self.peak_held, self.peak_at_measured());
        self.peak_measure = None;
        self.peak_measured = None;
        self.peak_held = held;
        self.peak_arm = self.session.is_some() && self.screenshot_to.is_none();
    }

    /// What a measurement started now would read. The size, the rings,
    /// the sharpening and the peak are set aside inside the measurement.
    fn peak_inputs(&self, session: &Session, recipe: &Recipe) -> PeakRead {
        PeakRead {
            session: session.id,
            weights: self.weights(),
            orientation: self.export_orientation(),
            place: recipe.place,
            curve: recipe.curve.clone(),
            resample: recipe.resample,
            angle: recipe.angle,
            crop: recipe.crop,
            burns: recipe.burns.clone(),
        }
    }

    fn peak_current(&self, was: &PeakRead) -> bool {
        self.session.as_ref().is_some_and(|s| *was == self.peak_inputs(s, &self.print_recipe()))
    }

    fn start_peak_tune(&mut self, ctx: &egui::Context) {
        if !self.peak_arm || self.busy.is_some() || self.spots_differ() || ctx.input(|i| i.pointer.any_down())
        {
            return;
        }
        let Some(session) = self.session.clone() else { return };
        self.peak_arm = false;
        let recipe = self.print_recipe();
        let inputs = self.peak_inputs(&session, &recipe);
        let measure = PeakMeasure::start(ctx.clone(), session, inputs.weights, recipe, inputs.orientation);
        self.peak_measure = Some((inputs, measure));
    }

    fn poll_peak(&mut self) {
        let Some((inputs, measure)) = &self.peak_measure else { return };
        // Let the brush have the planes first. A finished result can also
        // belong to an earlier crop, exposure or mix. Only replace an
        // interrupted measurement; a settled one stays put during edits.
        if self.spots_unsettled() {
            self.peak_measure = None;
            self.peak_arm = true;
            return;
        }
        match measure.poll() {
            PeakPoll::Ready(result) => {
                let current = self.peak_current(inputs);
                self.peak_measure = None;
                if !current {
                    self.peak_arm = true;
                    return;
                }
                self.peak_measured = Some((result.radius, result.amount));
                if !self.peak_held {
                    self.apply_measured_peak(result.radius, result.amount, result.found);
                }
            }
            PeakPoll::Lost => {
                self.peak_measure = None;
                self.log("peak measure failed");
            }
            PeakPoll::Waiting => {}
        }
    }

    /// Fill the fields from the measurement. The checkbox is left as it is.
    /// The baseline takes the same numbers, so opening a file does not by
    /// itself ask to save.
    fn apply_measured_peak(&mut self, radius: f64, amount: f64, found: bool) {
        self.edit.recipe.peak.radius = radius;
        self.edit.recipe.peak.amount = amount;
        self.recipe_baseline.peak.radius = radius;
        self.recipe_baseline.peak.amount = amount;
        self.history.fill_peak(radius, amount);
        if found {
            self.log(format!("peak {radius:.2} px, amount {amount:.2}"));
        } else {
            self.log("peak found no edge");
        }
    }

    /// High-pass controls, directly above Export. The method and the
    /// automatic measurement are on the panel, not only in a hover. Radius
    /// and amount share a row. The fields stay editable while the checkbox
    /// is off. The tile and the TIFF sharpen only while it is on.
    fn peak_controls(&mut self, ui: &mut egui::Ui, width: f32) {
        let has = self.session.is_some();
        let row_h = ui.spacing().interact_size.y;
        // The word is the checkbox's, and the way back to the measurement
        // stands at the right of the same row.
        ui.allocate_ui_with_layout(
            Vec2::new(width, row_h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                print_field_label(ui, "sharpen");
                let mut on = self.edit.recipe.peak.on;
                let response = ui.add_enabled(has, egui::Checkbox::new(&mut on, "high-pass")).on_hover_text(
                    "Sharpen this print with a high-pass: the print plus an amount of itself minus a \
                     Gaussian blur. The radius is that blur. The print box and the file use the radius \
                     and the amount. Off leaves both as they were.",
                );
                if response.changed() {
                    self.edit.recipe.peak.on = on;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.peak_reset(ui, has);
                });
            },
        );
        // The two numbers are the sharpening's: with it off they are
        // shown, not offered.
        let on = has && self.edit.recipe.peak.on;
        let off_hint = if has { "Sharpening is off." } else { "Open a RAW file first." };
        let scale = self.peak_scale();
        ui.horizontal_wrapped(|ui| {
            print_field_label(ui, "radius");
            let mut shown = self.edit.recipe.peak.radius * scale;
            let response = ui
                .add_enabled(
                    on,
                    egui::DragValue::new(&mut shown)
                        .range(
                            mimizan_core::recipe::PEAK_RADIUS_MIN * scale
                                ..=mimizan_core::recipe::PEAK_RADIUS_MAX * scale,
                        )
                        .speed(0.05 * scale)
                        .fixed_decimals(2)
                        .suffix(" px"),
                )
                .on_hover_text(
                    "Radius of the Gaussian blur, in print pixels. The print's scale multiplies the radius measured on the negative; the amount stays.",
                )
                .on_disabled_hover_text(off_hint);
            if response.changed() {
                let stored = (shown / scale)
                    .clamp(mimizan_core::recipe::PEAK_RADIUS_MIN, mimizan_core::recipe::PEAK_RADIUS_MAX);
                if (stored - self.edit.recipe.peak.radius).abs() > 1e-9 {
                    self.edit.recipe.peak.radius = stored;
                    self.peak_held = true;
                }
            }
            ui.label(RichText::new("amount").weak());
            let response = ui
                .add_enabled(
                    on,
                    egui::DragValue::new(&mut self.edit.recipe.peak.amount)
                        .range(0.0..=mimizan_core::recipe::PEAK_AMOUNT_MAX)
                        .clamp_existing_to_range(false)
                        .speed(0.02)
                        .fixed_decimals(2),
                )
                .on_hover_text(
                    "How much of the high-pass is added back. The print's scale does not change it. Zero leaves the picture as it was.",
                )
                .on_disabled_hover_text(off_hint);
            if response.changed() {
                self.peak_held = true;
            }
        });
    }

    fn peak_at_measured(&self) -> bool {
        let Some((radius, amount)) = self.peak_measured else {
            return false;
        };
        (self.edit.recipe.peak.radius - radius).abs() < 1e-6
            && (self.edit.recipe.peak.amount - amount).abs() < 1e-6
    }

    fn peak_reset_hint(&self, has: bool) -> &'static str {
        if !has {
            "Open a RAW file first."
        } else if self.peak_measure.is_some() {
            "Peak is still measuring this negative."
        } else if self.peak_measured.is_none() {
            "No measurement for this negative."
        } else {
            "Radius and amount are already the measured values."
        }
    }

    /// The way back to the measurement, and the word that it is still
    /// being made. The checkbox stays.
    fn peak_reset(&mut self, ui: &mut egui::Ui, has: bool) {
        let measuring = self.peak_measure.is_some();
        let label = if measuring { "measuring…" } else { "Reset to measured" };
        let ready = has && !measuring && self.peak_measured.is_some() && !self.peak_at_measured();
        let response = ui
            .add_enabled(ready, egui::Button::new(label))
            .on_hover_text(
                "Back to the radius and the amount an algorithm measured on this negative. The checkbox \
                 stays as it is.",
            )
            .on_disabled_hover_text(self.peak_reset_hint(has));
        if response.clicked() {
            if let Some((radius, amount)) = self.peak_measured {
                self.edit.recipe.peak.radius = radius;
                self.edit.recipe.peak.amount = amount;
            }
        }
    }

    /// `stage` is the opening between the windows, and the fit is measured
    /// there. Zoomed, the sheet keeps that scale and that centre and runs on
    /// into the room, and the windows lie on it. `docks` are those windows.
    fn preview_panel(&mut self, ui: &mut egui::Ui, stage: Rect, docks: [Option<Rect>; 3]) {
        let room = ui.available_rect_before_wrap();
        let hit = if picture_is_fitted(self.zoom) { stage } else { room };
        let response = ui.allocate_rect(hit, Sense::click_and_drag());
        let on_dock = |p: Pos2| docks.iter().flatten().any(|r| r.contains(p));
        let Some(tex) = self.texture.as_ref().map(|t| t.id()) else {
            let painter = ui.painter_at(stage);
            painter.rect_filled(stage, 0.0, Color32::from_gray(28));
            if self.session.is_some()
                && self.busy.is_none()
                && self.last_view.is_some()
                && self.shown_generation == self.generation
            {
                let rect = Rect::from_center_size(stage.center(), Vec2::new(140., 28.));
                if ui.put(rect, egui::Button::new("Retry preview")).clicked() {
                    self.last_view = None;
                }
            } else if self.session.is_none() {
                painter.text(
                    stage.center(),
                    egui::Align2::CENTER_CENTER,
                    "Mimizan Lab",
                    egui::FontId::proportional(28.0),
                    Color32::from_gray(90),
                );
                // Where to begin, for whoever closed the guide.
                if self.busy.is_none() {
                    painter.text(
                        stage.center() + Vec2::new(0.0, 30.0),
                        egui::Align2::CENTER_CENTER,
                        "Drop a RAW file here, or open Contact sheet (G).",
                        egui::FontId::proportional(14.0),
                        Color32::from_gray(120),
                    );
                }
            }
            return;
        };
        let [tw, th] = self.tex_size;
        if tw == 0 || th == 0 {
            return;
        }
        // The rings and the crosshair belong to the pixels on the stage, not
        // to the edit alone: see `held_dress`.
        let StageDress { rings, cross } = self.stage_dress();
        let Rings { white, black, .. } = rings;
        let frame_tex = rings.frame();
        // The sheet (picture plus the paper around it) is what fits the
        // opening. A zoom grows it from this same fit, so the first step
        // does not jump.
        let fit = (stage.width() / (tw as f32 + 2.0 * frame_tex.x))
            .min(stage.height() / (th as f32 + 2.0 * frame_tex.y));
        // The windows have left the stage no room. Nothing is drawn, and
        // the zoom is not worked out from a fit of zero: it would be no
        // number from then on, with no picture until the next double
        // click. A scale kept for a turn waits for the frame with room.
        if !(fit > 0.0 && fit.is_finite()) {
            return;
        }
        if let Some(scale) = self.keep_scale.take() {
            self.zoom = (scale / fit).clamp(1.0, MAX_ZOOM);
        } else if let (Some(old_fit), Some(old_stage)) = (self.last_fit, self.last_stage) {
            // A window changed the opening. A chosen magnification
            // stays, and the sheet stays where it was. Fit still refits.
            if opening_moved(old_stage, stage) {
                let (zoom, pan) =
                    hold_magnification(self.zoom, self.pan, old_fit, fit, old_stage.center(), stage.center());
                self.zoom = zoom;
                self.pan = pan;
            }
        }
        self.last_fit = Some(fit);
        self.last_stage = Some(stage);
        let over_picture = response.hovered() && response.hover_pos().is_none_or(|p| !on_dock(p));
        // With the spotting brush in the hand, Shift and the wheel size
        // its ring. The wheel alone still zooms.
        let sizing = self.spot_on && ui.input(|i| i.modifiers.shift);
        let turned = if over_picture && sizing {
            // Shift turns the wheel sideways on some systems.
            ui.input(|i| i.smooth_scroll_delta.x + i.smooth_scroll_delta.y)
        } else {
            0.0
        };
        if turned != 0.0 {
            let px = self.spot_px_here() * f64::from((turned / SPOT_WHEEL).exp());
            self.spot_px = px.clamp(SPOT_PX_MIN, self.spot_px_limit());
            self.spot_px_unsaved = true;
        } else if std::mem::take(&mut self.spot_px_unsaved) {
            self.persist();
        }
        if over_picture && !sizing {
            let zoom_delta = ui.input(|i| i.zoom_delta());
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            let factor = if zoom_delta != 1.0 { zoom_delta } else { (scroll / 300.0).exp() };
            if factor != 1.0 {
                let old = self.zoom;
                self.zoom = (self.zoom * factor).clamp(1.0, MAX_ZOOM);
                // Zoom about the pointer: keep the image point under it fixed.
                if let Some(ptr) = response.hover_pos() {
                    let c = stage.center() + self.pan;
                    let rel = ptr - c;
                    self.pan += rel - rel * (self.zoom / old);
                }
            }
        }
        let (uw, uh) = self.inspect_size();
        let ppp = ui.pixels_per_point();
        // Zoom at which one picture pixel is one screen pixel. Without a
        // centimetre size that pixel is a negative pixel; with one, it is a
        // pixel of the fitted print.
        let zoom_1to1 = (uw as f32 / (tw as f32 * fit * ppp)).clamp(1.0, MAX_ZOOM);
        if std::mem::take(&mut self.zoom_to_1to1) {
            // About the viewport centre.
            self.pan *= zoom_1to1 / self.zoom;
            self.zoom = zoom_1to1;
        }
        let place = |zoom: f32, pan: Vec2| {
            let scale = fit * zoom;
            let size = Vec2::new(tw as f32 * scale, th as f32 * scale);
            let frame_pts = frame_tex * scale;
            let black_pts = rings.black_shown() * scale;
            let bounds = pan_bounds(size + 2.0 * frame_pts, stage, room);
            let pan = pan.clamp(bounds.0, bounds.1);
            (sheet_rect(stage, pan, size), frame_pts, black_pts, bounds, pan)
        };
        let (rect_now, _, _, _, _) = place(self.zoom, self.pan);
        // The cross that is drawn is the one that can be grabbed.
        let on_cross = |rect: Rect, p: Pos2| {
            cross.is_some_and(|[nx, ny]| {
                let c =
                    Pos2::new(rect.left() + nx as f32 * rect.width(), rect.top() + ny as f32 * rect.height());
                c.distance(p) <= CROSS_GRAB
            })
        };
        // Where the button went down, while it is down: the grab below.
        let pressed_on_cross =
            ui.input(|i| i.pointer.press_origin()).is_some_and(|p| !on_dock(p) && on_cross(rect_now, p));
        // A double click on the crosshair leaves the zoom alone. One beside
        // it still toggles fit and 1:1. The place is the response's: a
        // click is reported when the button comes up, and by then the
        // input no longer has where it went down.
        let clicked_on_cross =
            response.interact_pointer_pos().is_some_and(|p| !on_dock(p) && on_cross(rect_now, p));
        // With the spotting brush two quick clicks are two specks.
        if response.double_clicked() && !clicked_on_cross && !self.spot_on {
            let old = self.zoom;
            self.zoom = if picture_is_fitted(self.zoom) { zoom_1to1 } else { 1.0 };
            if let Some(ptr) = response.interact_pointer_pos() {
                let c = stage.center() + self.pan;
                let rel = ptr - c;
                self.pan += rel - rel * (self.zoom / old);
            }
            if self.zoom <= 1.0 {
                self.pan = Vec2::ZERO;
            }
        }
        let (mut rect, frame_pts, black_pts, bounds, pan) = place(self.zoom, self.pan);
        self.pan = pan;
        if !response.is_pointer_button_down_on() {
            self.cross_drag = false;
        } else if ui.input(|i| i.pointer.primary_pressed()) {
            self.cross_drag = pressed_on_cross;
            if self.cross_drag {
                self.crop_drag = None;
                self.burn_drag = None;
                self.spot_drag = None;
            }
        }
        // The spotting brush works on the pixels of the open negative:
        // not under the pipette, not while another file is on its way,
        // and not on a stage that still shows the picture before. With
        // Space held the hand moves the picture instead.
        let spot_ready = self.spot_on
            && !self.cross_drag
            && !self.another_file_on_the_way()
            && !self.pick_card
            && !self.pick_base
            && self.stage_shows_session();
        let spot_hand = spot_ready && !self.typing && ui.input(|i| i.key_down(egui::Key::Space));
        let spot_live = spot_ready && !spot_hand;
        if !spot_live {
            self.spot_drag = None;
        }
        if self.cross_drag {
            // The spot follows the pointer. The 1:1 box reads it.
            if let Some(ptr) = ui.input(|i| i.pointer.latest_pos()) {
                if rect.width() > 1.0 && rect.height() > 1.0 {
                    self.sharpen_at = Some([
                        ((ptr.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64,
                        ((ptr.y - rect.top()) / rect.height()).clamp(0.0, 1.0) as f64,
                    ]);
                }
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else {
            // Brush, crop and the card wait while another file is on its
            // way. The picture still zooms and pans.
            let editing = !self.another_file_on_the_way();
            if editing && self.crop_open {
                self.crop_interact(ui, &response, rect);
            }
            // The armed pipette has the next click on the picture. The
            // brush under it would take the same press for a stroke, and
            // the card would be read with a burn left in the recipe.
            let brush_on = editing && self.burn_on && !self.pick_card && !self.pick_base;
            if brush_on {
                self.burn_interact(ui, &response, rect);
            }
            // With the brush locked the first button paints, open it may hold
            // a handle; the others still pan.
            if spot_live {
                self.spot_interact(ui, &response, rect);
            } else if spot_hand && response.hover_pos().is_some_and(|p| rect.contains(p)) {
                let held = response.is_pointer_button_down_on();
                ui.ctx().set_cursor_icon(if held { CursorIcon::Grabbing } else { CursorIcon::Grab });
            }
            let drawing = (brush_on
                && response.dragged_by(egui::PointerButton::Primary)
                && (self.burn_locked || self.burn_drag.is_some()))
                || (spot_live && response.dragged_by(egui::PointerButton::Primary));
            if response.dragged() && self.crop_drag.is_none() && self.line_drag.is_none() && !drawing {
                self.pan = (self.pan + response.drag_delta()).clamp(bounds.0, bounds.1);
                (rect, _, _, _, _) = place(self.zoom, self.pan);
            }
        }
        let clicked_on_picture = response.clicked()
            && response.interact_pointer_pos().is_some_and(|p| rect.contains(p) && !on_dock(p));
        // A grey card is read where the picture is clicked while `card` is
        // armed. Esc puts the pipette down. A click lands only while the
        // pixels on the stage are the session's: between a file opening
        // and its first preview the stage still shows the previous one,
        // and the spot clicked there is not a spot of the new negative.
        // Nor while another file is on its way: the picture is still the previous one.
        if !self.another_file_on_the_way() && (self.pick_card || self.pick_base) {
            // The key is used up here: it puts the pipette down and is not
            // the brush's Escape as well.
            if !self.typing && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.pick_card = false;
                self.pick_base = false;
            } else if clicked_on_picture && self.stage_shows_session() {
                if let Some(ptr) = response.interact_pointer_pos() {
                    let nx = ((ptr.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64;
                    let ny = ((ptr.y - rect.top()) / rect.height()).clamp(0.0, 1.0) as f64;
                    // The pipette reads what it was armed for: the clear
                    // film, or the grey card.
                    if self.pick_base {
                        self.read_base(nx, ny);
                    } else {
                        self.read_card(nx, ny);
                    }
                }
                self.pick_card = false;
                self.pick_base = false;
            } else if over_picture && response.hover_pos().is_some_and(|p| rect.contains(p)) {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
        }
        // Fitted, the sheet stays in the opening. Zoomed, it paints across
        // the room; the windows are drawn afterwards and lie on it.
        let clip = if picture_is_fitted(self.zoom) { stage } else { room };
        let painter = ui.painter_at(clip);
        ui.painter_at(stage).rect_filled(stage, 0.0, Color32::from_gray(28));
        if frame_pts.x > 0.0 || frame_pts.y > 0.0 {
            painter.rect_filled(rect.expand2(frame_pts), 0.0, Color32::from_gray(white));
        }
        if black_pts.x > 0.0 || black_pts.y > 0.0 {
            painter.rect_filled(rect.expand2(black_pts), 0.0, Color32::from_gray(black));
        }
        painter.image(tex, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

        // Magnification in screen pixels per picture pixel (negative, or the
        // fitted print when a centimetre size is set).
        let size = rect.size();
        let mag = size.x * ppp / uw.max(1) as f32;
        // The fit copy stays while its texels are smaller than the screen.
        // Past that, the visible window is the file. A fitted print waits
        // until one of its pixels covers a screen pixel: building it earlier
        // would resample the whole sheet on every exposure.
        let pts_per_px = size.x / uw.max(1) as f32;
        let texel_px = size.x * ppp / tw as f32;
        let inspecting = self.inspect_recipe().is_some();
        // 0.999 absorbs the rounding of the 1:1 zoom, which lands on 1.
        let show_file = if inspecting { mag >= 0.999 } else { texel_px > 1.0 };
        // Below 1:1 each screen pixel already shows one file pixel. The step
        // is that ratio, so the window is the size of the screen. At 1:1 the
        // step is 1 and every file pixel in view is rendered.
        let step =
            if inspecting || mag >= 0.999 { 1 } else { (1.0 / mag.max(1.0e-3)).floor().max(1.0) as usize };
        let max_side = ui.ctx().input(|i| i.max_texture_side);
        let visible = if show_file && uw > 0 && uh > 0 {
            // Zoomed, this is the whole room, so the sharp picture continues
            // under the windows.
            let vis = clip.intersect(rect);
            let x0 = ((vis.left() - rect.left()) / pts_per_px).floor().max(0.0) as usize;
            let y0 = ((vis.top() - rect.top()) / pts_per_px).floor().max(0.0) as usize;
            let x1 = (((vis.right() - rect.left()) / pts_per_px).ceil() as usize).min(uw);
            let y1 = (((vis.bottom() - rect.top()) / pts_per_px).ceil() as usize).min(uh);
            // Between half size and 1:1 the window is up to twice the
            // screen's pixels a side, which a wide screen takes past the
            // largest texture the graphics card holds. The grid is then
            // the next coarser one that fits. A print that is inspected
            // stays on every pixel; `within` keeps its middle.
            let step = if inspecting {
                step
            } else {
                detail_step(step, x1.saturating_sub(x0), y1.saturating_sub(y0), max_side)
            };
            (x1 > x0 && y1 > y0).then(|| DetailAsk::covering(x0, y0, x1, y1, step, uw, uh)).flatten()
        } else {
            None
        };
        // A pan that stays inside the margin is already rendered. The tile
        // keeps its place on the picture, so the hand just slides it.
        self.wanted_detail = match visible {
            Some(v) if self.detail_rect.is_some_and(|have| have.covers(&v)) => self.detail_rect,
            Some(v) => Some(v.expand(DETAIL_MARGIN, uw, uh).within(max_side)),
            None => None,
        };
        if self.wanted_detail.is_none() {
            self.detail_rect = None;
        }
        // The tile of the file before is not laid over this file's picture.
        let tile = self.detail_texture.as_ref().filter(|_| self.detail_of == self.texture_of);
        if let (Some(dt), Some(dr)) = (tile, self.detail_rect) {
            let step = dr.step() as f32;
            let min = rect.min + Vec2::new(dr.x as f32, dr.y as f32) * pts_per_px;
            let drect =
                Rect::from_min_size(min, Vec2::new(dr.w as f32 * step, dr.h as f32 * step) * pts_per_px);
            painter.image(
                dt.id(),
                drect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        if self.crop_open {
            self.paint_crop(&painter, rect);
            self.paint_line(&painter);
        }
        if self.burn_on {
            self.paint_burns(ui, &painter, &response, rect);
        }
        if self.spot_on {
            self.paint_spots(ui, &painter, &response, rect, spot_live);
        }
        // After the sharp tile and the crop shade, or the cross disappears
        // under them once the preview would be upscaled.
        if let Some([nx, ny]) = cross {
            let p = Pos2::new(rect.left() + nx as f32 * rect.width(), rect.top() + ny as f32 * rect.height());
            let mark = Color32::from_rgb(255, 210, 60);
            let arm = 7.0;
            painter.line_segment(
                [Pos2::new(p.x - arm, p.y), Pos2::new(p.x + arm, p.y)],
                egui::Stroke::new(1.0, mark),
            );
            painter.line_segment(
                [Pos2::new(p.x, p.y - arm), Pos2::new(p.x, p.y + arm)],
                egui::Stroke::new(1.0, mark),
            );
            let near = response.hover_pos().is_some_and(|h| h.distance(p) <= CROSS_GRAB);
            if self.cross_drag {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else if near && self.crop_drag.is_none() && self.burn_drag.is_none() && self.spot_drag.is_none()
            {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                response.clone().on_hover_text("Drag moves the 1:1 box.");
            }
        }

        // The old print stays until the new preview lands. Make it clear
        // that it is not the frame just opened from the contact sheet.
        if self.another_file_on_the_way() || self.held_dress.is_some() {
            if let Some(path) = &self.current_path {
                let text = format!("Opening {}…", truncate_middle(&file_label(path), 32));
                brush_label(&painter, stage.center(), &text, Color32::WHITE, 16.);
            }
        } else if self.session.is_some() {
            let txt = if self.detail_rect.is_some() {
                if inspecting {
                    format!("{:.0} % · print pixels", 100.0 * mag)
                } else {
                    format!("{:.0} % · the file's pixels", 100.0 * mag)
                }
            } else {
                format!("{:.0} % of full size", 100.0 * mag)
            };
            let galley =
                painter.layout_no_wrap(txt, egui::FontId::proportional(13.0), Color32::from_gray(220));
            let pos = stage.left_bottom() + Vec2::new(8.0, -8.0 - galley.size().y);
            let bg = Rect::from_min_size(pos, galley.size()).expand(4.0);
            painter.rect_filled(bg, 3.0, Color32::from_black_alpha(150));
            painter.galley(pos, galley, Color32::from_gray(220));
        }
    }
}

fn image_pos(ptr: Pos2, rect: Rect, uw: u32, uh: u32) -> (f32, f32) {
    ((ptr.x - rect.left()) / rect.width() * uw as f32, (ptr.y - rect.top()) / rect.height() * uh as f32)
}

// ---- Burn tool: cursors and labels ---------------------------------------

fn brush_cursor(hit: Hit, held: bool) -> CursorIcon {
    match hit {
        Hit::Axis(0 | 2) => CursorIcon::ResizeHorizontal,
        Hit::Axis(_) => CursorIcon::ResizeVertical,
        Hit::Rotate(_) | Hit::Feather => CursorIcon::PointingHand,
        Hit::Stops => {
            if held {
                CursorIcon::ResizeVertical
            } else {
                CursorIcon::Grab
            }
        }
    }
}

/// One of a row of choices on the stage: the chosen one a pill of the
/// ink with dark text, the others the ink's text on the dark pill.
fn brush_choice(painter: &egui::Painter, p: Pos2, txt: &str, ink: Color32, chosen: bool) {
    let size = Vec2::new(brush::LIGHT_SIZE_PT.0, brush::LIGHT_SIZE_PT.1);
    let pill = Rect::from_center_size(p, size);
    let (fill, text) = if chosen {
        (ink, Color32::from_black_alpha(230))
    } else {
        (Color32::from_black_alpha(150), ink.gamma_multiply(0.8))
    };
    painter.rect_filled(pill, 4.0, fill);
    let galley = painter.layout_no_wrap(txt.to_owned(), egui::FontId::proportional(12.0), text);
    painter.galley(p - galley.size() / 2.0, galley, text);
}

/// Text on a dark pill, centred at `p`.
fn brush_label(painter: &egui::Painter, p: Pos2, txt: &str, ink: Color32, size: f32) {
    let galley = painter.layout_no_wrap(txt.to_owned(), egui::FontId::proportional(size), ink);
    let pos = p - galley.size() / 2.0;
    painter.rect_filled(
        Rect::from_min_size(pos, galley.size()).expand(3.0),
        3.0,
        Color32::from_black_alpha(150),
    );
    painter.galley(pos, galley, ink);
}

/// Corners win. Only free crops have independent edge handles.
fn hit_crop(px: f32, py: f32, r: CropRect, corner: f32, edge: f32, free: bool) -> Option<CropHit> {
    let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
    let corners = [
        (x, y, CropCorner::Nw),
        (x + w, y, CropCorner::Ne),
        (x + w, y + h, CropCorner::Se),
        (x, y + h, CropCorner::Sw),
    ];
    for (cx, cy, which) in corners {
        if (px - cx).abs() <= corner && (py - cy).abs() <= corner {
            return Some(CropHit::Corner(which));
        }
    }
    let inside = px >= x - edge && px <= x + w + edge && py >= y - edge && py <= y + h + edge;
    if !inside {
        return None;
    }
    if free {
        for (distance, hit) in [
            (px - x, CropHit::Left),
            (px - x - w, CropHit::Right),
            (py - y, CropHit::Top),
            (py - y - h, CropHit::Bottom),
        ] {
            if distance.abs() <= edge {
                return Some(hit);
            }
        }
    }
    Some(CropHit::Move)
}

fn corner_xy(r: CropRect, corner: CropCorner) -> (i32, i32) {
    let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
    match corner {
        CropCorner::Nw => (x, y),
        CropCorner::Ne => (x + w, y),
        CropCorner::Se => (x + w, y + h),
        CropCorner::Sw => (x, y + h),
    }
}

/// The shortest line, in points, that is a line and not a slip of the hand.
const LINE_MIN_PT: f32 = 8.0;

/// The turn, in degrees clockwise, that puts a line drawn on the stage
/// level or upright, whichever is nearer. `None` for a line too short to
/// have been meant.
fn line_turn([a, b]: [Pos2; 2]) -> Option<f64> {
    if a.distance(b) < LINE_MIN_PT {
        return None;
    }
    straighten::angle_of_line(a.x as f64, a.y as f64, b.x as f64, b.y as f64)
}

/// The draft window carried from the frame `old` to the frame `new`: the
/// same share of the frame about the same place, in `aspect`, inside.
/// A window that was the whole frame is the whole new frame.
fn scaled_draft(draft: CropRect, old: (u32, u32), new: (u32, u32), aspect: (u32, u32)) -> CropRect {
    let (ow, oh) = (old.0.max(1) as f64, old.1.max(1) as f64);
    let (nw, nh) = (new.0.max(1), new.1.max(1));
    let (aw, ah) = (u64::from(aspect.0.max(1)), u64::from(aspect.1.max(1)));
    let whole = draft.x == 0 && draft.y == 0 && draft.w >= old.0 && draft.h >= old.1;
    let max = CropRect::inscribed(nw, nh, aspect.0, aspect.1);
    if whole {
        return max;
    }
    let kx = f64::from(nw) / ow;
    let ky = f64::from(nh) / oh;
    let w = ((f64::from(draft.w) * kx).round() as u32).clamp(1, max.w);
    let h = ((u64::from(w) * ah / aw) as u32).clamp(1, max.h);
    let w = ((u64::from(h) * aw / ah) as u32).clamp(1, max.w);
    let cx = (f64::from(draft.x) + f64::from(draft.w) / 2.0) * kx;
    let cy = (f64::from(draft.y) + f64::from(draft.h) / 2.0) * ky;
    let x = (cx - f64::from(w) / 2.0).round().clamp(0.0, f64::from(nw - w)) as u32;
    let y = (cy - f64::from(h) / 2.0).round().clamp(0.0, f64::from(nh - h)) as u32;
    CropRect { x, y, w, h }
}

/// Move or scale `origin` by a pointer delta. A zero delta leaves it where it
/// was grabbed: the corner follows the movement, it does not jump to the pointer.
fn moved_crop(
    origin: CropRect,
    hit: CropHit,
    dx: i32,
    dy: i32,
    img_w: u32,
    img_h: u32,
    aspect: Option<(u32, u32)>,
) -> CropRect {
    if hit == CropHit::Move {
        return origin.shift(dx, dy, img_w, img_h);
    }
    if let (CropHit::Corner(c), Some(ratio)) = (hit, aspect) {
        let (cx, cy) = corner_xy(origin, c);
        return origin.scale_corner(c, (cx + dx, cy + dy), img_w, img_h, ratio);
    }
    // Move only the grabbed sides. Never force a crop already smaller
    // than the normal eight-pixel minimum to grow on a press.
    use CropCorner::{Ne, Nw, Se, Sw};
    use CropHit::{Bottom, Corner, Left, Right, Top};
    let (mut x, mut y) = (origin.x, origin.y);
    let (mut right, mut bottom) = (x + origin.w, y + origin.h);
    let (min_w, min_h) = (origin.w.min(8), origin.h.min(8));
    match hit {
        Left | Corner(Nw | Sw) => x = x.saturating_add_signed(dx).min(right - min_w),
        Right | Corner(Ne | Se) => right = right.saturating_add_signed(dx).clamp(x + min_w, img_w),
        _ => {}
    }
    match hit {
        Top | Corner(Nw | Ne) => y = y.saturating_add_signed(dy).min(bottom - min_h),
        Bottom | Corner(Sw | Se) => bottom = bottom.saturating_add_signed(dy).clamp(y + min_h, img_h),
        _ => {}
    }
    CropRect { x, y, w: right - x, h: bottom - y }
}

fn crop_cursor(hit: CropHit, dragging: bool) -> CursorIcon {
    match hit {
        CropHit::Move => {
            if dragging {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            }
        }
        CropHit::Corner(CropCorner::Nw | CropCorner::Se) => CursorIcon::ResizeNwSe,
        CropHit::Corner(CropCorner::Ne | CropCorner::Sw) => CursorIcon::ResizeNeSw,
        CropHit::Left | CropHit::Right => CursorIcon::ResizeHorizontal,
        CropHit::Top | CropHit::Bottom => CursorIcon::ResizeVertical,
    }
}

/// `APP_SANDBOX_CONTAINER_ID` is set only inside an App Sandbox. The
/// unsigned Mac zip does not set it, so that build keeps the old folders.
fn sandboxed() -> bool {
    std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some()
}

/// What the remembered-folder thread found. `Missing` is a volume that is
/// not there: it was not mounted, and no dialog was shown.
#[cfg(target_os = "macos")]
enum Remembered {
    Opened(mimizan_mac::FolderGrant),
    Missing,
    Failed,
}

/// A path sits inside a granted folder. A sibling whose name only starts
/// with the folder's name does not.
fn grant_covers(path: &Path, root: &Path) -> bool {
    path.starts_with(root)
}

/// A folder resolved after the window is up replaces nothing the user has
/// already opened. A picture opened on its own is not such a folder.
/// Called from the Mac path; the tests cover it on every build.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn remembered_folder_applies(has_folder: bool, has_grant: bool) -> bool {
    !has_folder && !has_grant
}

/// The old folder stays open when the picture is in it and the folder
/// just opened does not contain that picture.
/// Called from the Mac path; the tests cover it on every build.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn keep_grant_for_open_picture(picture_in_old: bool, picture_in_new: bool) -> bool {
    picture_in_old && !picture_in_new
}

/// A write beside a file is allowed inside the open folder or the folder
/// the picture still holds. Outside a sandbox it is allowed as far as
/// this can tell.
fn beside_is_allowed(sandboxed: bool, in_open_folder: bool, in_picture_folder: bool) -> bool {
    in_open_folder || in_picture_folder || !sandboxed
}

/// A breadcrumb step can be opened when it sits inside the sandbox grant.
/// With no grant, a sandboxed build only keeps the current step.
fn crumb_is_open(sandboxed: bool, root: Option<&Path>, anc: &Path, last: bool) -> bool {
    match root {
        Some(root) => anc.starts_with(root),
        None => !sandboxed || last,
    }
}

/// One step of the folder breadcrumb. A directory keeps its name. The root
/// is `/` on Unix and `C:` on Windows.
fn crumb_label(path: &Path) -> String {
    if let Some(name) = path.file_name() {
        let name = name.to_string_lossy();
        if !name.is_empty() {
            return name.into_owned();
        }
    }
    let text = path.to_string_lossy();
    let trimmed = text.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

/// The drive letter as a menu of the volumes Windows has. `current` is the
/// letter of this crumb, or none when the path has no letter (a network
/// folder, or no folder yet) and the menu stands in front of it.
#[cfg(windows)]
fn drive_menu(
    ui: &mut egui::Ui,
    current: Option<&str>,
    volumes: &[crate::drives::Volume],
    strong: bool,
    scanning: bool,
    menu_open: &mut bool,
) -> Option<PathBuf> {
    let caption = match current {
        Some(letter) => format!("{letter} ⏷"),
        None => "Drives ⏷".to_string(),
    };
    let mut text = RichText::new(caption);
    if strong {
        text = text.strong();
    }
    let menu = ui.menu_button(text, |ui| {
        ui.set_min_width(160.0);
        let entries = crate::drives::menu_volumes(volumes, current);
        if entries.is_empty() {
            let waiting = if scanning { "Reading the drives…" } else { "No drive" };
            ui.label(RichText::new(waiting).weak());
            return None;
        }
        let mut chosen = None;
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for volume in &entries {
                let here = current.is_some_and(|letter| letter.eq_ignore_ascii_case(&volume.letter));
                let line = crate::drives::volume_line(&volume.letter, &volume.label);
                if ui.selectable_label(here, line).clicked() {
                    chosen = Some(volume.root.clone());
                    ui.close();
                }
            }
        });
        chosen
    });
    if menu.inner.is_some() {
        *menu_open = true;
    }
    menu.response.on_hover_text("Open a drive");
    menu.inner.flatten()
}

/// The breadcrumb of `path`. Ancestors are buttons when `buttons` is set
/// and the sandbox allows them; while a listing is read they are labels,
/// except the Windows drive, which stays a menu so a slow volume can be
/// left. The chosen folder, when a step was clicked.
#[cfg_attr(not(windows), allow(unused_variables))]
fn folder_crumbs(
    ui: &mut egui::Ui,
    path: &Path,
    buttons: bool,
    grant_root: Option<&Path>,
    volumes: &[crate::drives::Volume],
    scanning: bool,
    menu_open: &mut bool,
) -> Option<PathBuf> {
    let mut go_to = None;
    #[cfg(windows)]
    if crate::drives::drive_letter(path).is_none() {
        if let Some(root) = drive_menu(ui, None, volumes, false, scanning, menu_open) {
            go_to = Some(root);
        }
    }
    let comps: Vec<PathBuf> = path.ancestors().map(Path::to_path_buf).collect();
    for anc in comps.iter().rev() {
        let name = crumb_label(anc);
        if name.is_empty() {
            continue;
        }
        let last = anc.as_path() == path;
        #[cfg(windows)]
        if crate::drives::is_drive_root(anc) {
            // A sandbox that does not cover the drive keeps the old text.
            // While the listing is read the menu stays, so the drive can
            // still be changed.
            let allowed = !buttons || crumb_is_open(sandboxed(), grant_root, anc, last);
            if !allowed {
                ui.label(RichText::new(name).weak());
            } else if let Some(root) = drive_menu(ui, Some(&name), volumes, last, scanning, menu_open) {
                go_to = Some(root);
            }
            if !last {
                ui.label(RichText::new("›").weak());
            }
            continue;
        }
        if !buttons {
            let text = if last { RichText::new(name).strong() } else { RichText::new(name).weak() };
            ui.label(text);
        } else {
            let allowed = crumb_is_open(sandboxed(), grant_root, anc, last);
            if !allowed {
                ui.label(RichText::new(name).weak());
            } else {
                let text = if last { RichText::new(name).strong() } else { RichText::new(name) };
                if ui.add(egui::Button::new(text).frame(false)).clicked() && !last {
                    go_to = Some(anc.clone());
                }
            }
        }
        if !last {
            ui.label(RichText::new("›").weak());
        }
    }
    go_to
}

/// The widest of `8×10` and `10×8`, in the button font.
fn widest_frame_text(ui: &egui::Ui) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    PaperFormat::FIXED
        .into_iter()
        .flat_map(|format| [format.label(), format.swapped()])
        .map(|label| ui.painter().layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x)
        .fold(0.0_f32, f32::max)
}

/// One cell of the format table. Every ratio fits, so the two columns stay even.
fn frame_side_button_width(ui: &egui::Ui) -> f32 {
    let gaps = ui.spacing().icon_spacing * 2.0;
    let pad = ui.spacing().button_padding.x * 2.0;
    (widest_frame_text(ui) + gaps + pad + 2.0).max(ui.spacing().interact_size.x)
}

/// The closed box. Wide enough for `20×24` and the arrow, so `1:1` does not shrink it.
fn framed_combo_width(ui: &egui::Ui) -> f32 {
    let icon = ui.spacing().icon_spacing + ui.spacing().icon_width;
    let pad = ui.spacing().button_padding.x * 2.0;
    widest_frame_text(ui) + icon + pad + 2.0
}

/// A table cell. The side that is framed is sunk; the others stay ordinary buttons.
fn frame_cell(ui: &mut egui::Ui, label: &str, active: bool, width: f32) -> egui::Response {
    let mut button = egui::Button::new((egui::Atom::grow(), label, egui::Atom::grow())).frame(true);
    if active {
        button =
            button.fill(ui.visuals().extreme_bg_color).stroke(egui::Stroke::new(1.0, Color32::from_gray(96)));
    }
    ui.add_sized([width, ui.spacing().interact_size.y], button)
}

/// The strokes a picture has, counted.
fn strokes_text(n: usize) -> String {
    format!("{n} stroke{}", if n == 1 { "" } else { "s" })
}

/// The spots a picture has, counted.
fn spots_text(n: usize) -> String {
    format!("{n} spot{}", if n == 1 { "" } else { "s" })
}

/// The spotting brush as it comes, in pixels of the negative: a speck
/// of dust on a photographed negative is a few pixels to a few tens.
const SPOT_PX_DEFAULT: f64 = 24.0;
/// The narrowest brush the field offers.
const SPOT_PX_MIN: f64 = 3.0;
/// The widest brush a setting may name. A negative takes no more than
/// `spot::DIAMETER_LIMIT` of its long side, which is less on most.
const SPOT_PX_MAX: f64 = 400.0;
/// Along a drag a point is kept every so many diameters.
const SPOT_SPACING: f64 = 0.25;
/// From this radius on, in screen points, the ring is the pointer.
/// Below it the ring is too small to aim with, and a cross stays.
const SPOT_RING_ALONE_PT: f64 = 6.0;
/// One turn of the wheel's notch against the brush's diameter: 300
/// points of scroll are a factor of e, as for the zoom.
const SPOT_WHEEL: f32 = 300.0;
/// The spot a click would take away, among the spots shown.
const SPOT_AWAY: Color32 = Color32::from_rgb(255, 96, 72);

/// Shown upright normalised coordinates to stored ones, or back, through
/// the distortion. Owned inputs so a drag can map without borrowing `App`.
#[allow(clippy::too_many_arguments)]
fn map_norm_owned(
    distortion: bool,
    profile: Option<&mimizan_core::distortion::Profile>,
    orientation: u16,
    sensor: Option<(usize, usize)>,
    tw: usize,
    th: usize,
    x: f64,
    y: f64,
    to_stored: bool,
) -> (f64, f64) {
    if !distortion || tw == 0 || th == 0 {
        return (x, y);
    }
    let (Some(profile), Some((sw, sh))) = (profile, sensor) else { return (x, y) };
    let unit = tw.max(th) as f64;
    let ux = x * unit + tw as f64 / 2.0;
    let uy = y * unit + th as f64 / 2.0;
    let (sx, sy) = straighten::orient_map(orientation, sw, sh)
        .inverse()
        .unwrap_or(straighten::Affine::IDENTITY)
        .apply(ux, uy);
    let (sx, sy) = if to_stored { profile.source(sx, sy, sw, sh) } else { profile.corrected(sx, sy, sw, sh) };
    let (ux, uy) = straighten::orient_map(orientation, sw, sh).apply(sx, sy);
    mimizan_core::burn::normalize(tw, th).apply(ux, uy)
}

/// A point of the picture after `quarters` clockwise quarter turns about
/// its centre, as `Stroke::turned` turns a stroke's.
fn turned_point([x, y]: [f64; 2], quarters: u8) -> [f64; 2] {
    match quarters % 4 {
        0 => [x, y],
        1 => [-y, x],
        2 => [-x, -y],
        _ => [y, -x],
    }
}

/// How far `p` is from a path: from its one point, or from the nearest
/// of its segments.
fn path_distance(points: &[[f64; 2]], p: [f64; 2]) -> f64 {
    let to = |a: [f64; 2]| (p[0] - a[0]).hypot(p[1] - a[1]);
    let Some(&first) = points.first() else { return f64::INFINITY };
    points.windows(2).fold(to(first), |least, w| {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let t =
            if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
        least.min(to([a[0] + t * dx, a[1] + t * dy]))
    })
}

/// The key the undo and redo shortcuts are written with: they are read
/// with the platform's command key, which a Mac calls Cmd.
const COMMAND_KEY: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

/// Where the browser starts when nothing is remembered: the pictures folder
/// if there is one, else home.
fn start_folder() -> Option<PathBuf> {
    let home = mimizan_core::home::home_dir()?;
    ["Pictures", "Bilder", "Images", "Photos"]
        .iter()
        .map(|d| home.join(d))
        .find(|p| p.is_dir())
        .or(Some(home))
        .filter(|p| p.is_dir())
}

/// The file extensions an export may carry: the first is the one given
/// to a name that has none, the rest are accepted as they are. The print
/// is a TIFF or a JPEG, the chosen format first and the other still
/// accepted when typed; the linear negative is a TIFF under either
/// spelling; the linear plate is a DNG and nothing else. `locked` is the
/// Mac App Store build before its purchase: the print is a JPEG there,
/// and a TIFF typed into the dialog becomes one.
fn export_extensions(
    kind: ExportKind,
    dng: bool,
    format: ExportFormat,
    locked: bool,
) -> &'static [&'static str] {
    match (kind, dng, format) {
        (ExportKind::Print, _, _) if locked => &["jpg", "jpeg"],
        (ExportKind::Linear, true, _) => &["dng"],
        (ExportKind::Linear, false, _) => &["tif", "tiff"],
        (ExportKind::Print, _, ExportFormat::Tiff) => &["tif", "tiff", "jpg", "jpeg"],
        (ExportKind::Print, _, ExportFormat::Jpeg) => &["jpg", "jpeg", "tif", "tiff"],
    }
}

/// Every extension an export can carry. One of these on a name says a
/// format; anything else after a dot is part of the name.
const EXPORT_EXTENSIONS: [&str; 5] = ["tif", "tiff", "jpg", "jpeg", "dng"];

/// `p` with one of `allowed` as its extension: kept when it has one of
/// them already (in any case), else given the first. Another format's
/// extension is replaced by it; a dotted tail that is no format
/// (`frame.v2`) stays, and the extension follows it.
fn with_ext(p: PathBuf, allowed: &[&str]) -> PathBuf {
    let Some(first) = allowed.first() else { return p };
    let among = |list: &[&str]| p.extension().is_some_and(|e| list.iter().any(|a| e.eq_ignore_ascii_case(a)));
    if among(allowed) {
        p
    } else if among(&EXPORT_EXTENSIONS) || p.extension().is_some_and(|e| e.is_empty()) {
        p.with_extension(first)
    } else {
        let mut name = p.into_os_string();
        name.push(".");
        name.push(first);
        PathBuf::from(name)
    }
}

/// Where a named export goes.
#[derive(Debug, PartialEq, Eq)]
enum ExportTarget {
    /// The path is written.
    Write(PathBuf),
    /// The name got its extension after the dialog had asked about the
    /// name as typed, and a file of the full name is there. It is
    /// replaced only on a yes.
    Ask(PathBuf),
    /// The path is the file the picture was developed from. That file is
    /// the negative, and no export writes over it.
    Source(PathBuf),
}

/// The path an export writes for the one `picked` in a dialog, and
/// whether it may. `granted` is a path from the system save panel, which
/// has asked about that very path and is written as it is.
fn export_target(picked: PathBuf, granted: bool, allowed: &[&str], source: &Path) -> ExportTarget {
    let path = if granted { picked.clone() } else { with_ext(picked.clone(), allowed) };
    if mimizan_core::outfile::same_file(&path, source) {
        ExportTarget::Source(path)
    } else if path != picked && path.exists() {
        ExportTarget::Ask(path)
    } else {
        ExportTarget::Write(path)
    }
}

/// The linear export's name beside the RAW: `<stem>.linear.dng` for the
/// plate, `<stem>.negative.tif` otherwise. The plate carries `.linear`
/// so the export is not another RAW of the stem, which would share the
/// recipe.
fn linear_export_name(source: Option<&Path>, dng: bool) -> String {
    let stem = source
        .and_then(Path::file_stem)
        .map_or_else(|| "mimizan".into(), |f| f.to_string_lossy().to_string());
    if dng {
        format!("{stem}.linear.dng")
    } else {
        format!("{stem}.negative.tif")
    }
}

/// One line for each other listed RAW of `opened`'s stem. The recipe is
/// named by the stem, so those files share one recipe file. The listing
/// is the folder's; nothing is read from the disk.
fn shared_recipe_lines<'a>(opened: &Path, listed: impl IntoIterator<Item = &'a PathBuf>) -> Vec<String> {
    let Some(recipe) =
        sidecar_of(opened).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
    else {
        return Vec::new();
    };
    listed
        .into_iter()
        .filter(|other| shares_the_stem(opened, other))
        // A converted DNG and its RAF are one picture by design.
        .filter(|other| !crate::fuji::stands_in(opened, other))
        .filter_map(|other| other.file_name().map(|n| n.to_string_lossy().into_owned()))
        .map(|name| {
            format!("`{name}` beside this file has the same name: the two share one recipe file, `{recipe}`.")
        })
        .collect()
}

/// Another listed RAW of `opened`'s stem. The recipe is named by that
/// stem, so the two files share one recipe file.
fn shares_the_stem(opened: &Path, other: &Path) -> bool {
    opened != other
        && opened.file_stem().and_then(|s| s.to_str()).is_some_and(|stem| {
            other
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case(stem) && crate::browser::is_raw(other))
        })
}

/// Keep more rows of thumbnails than the 2.5 screens requested ahead
/// of scrolling, so eviction and prefetch never fight.
const THUMB_KEEP_SCREENS: f32 = 4.0;
/// Frame proportions at the default height: 150 x 108 pt picture area.
const TILE_W: f32 = 150.0;
const TILE_IMG_H: f32 = 108.0;
const PERF_H: f32 = 13.0;
const EDGE_H: f32 = 17.0;

const FILM_BASE: Color32 = Color32::from_rgb(16, 15, 14);
const FILM_HOLE: Color32 = Color32::from_rgb(38, 38, 40);

/// Perforation holes along a band.
fn draw_perforation(painter: &egui::Painter, band: Rect) {
    let (hole_w, hole_h, pitch) = (8.0, 6.0, 15.0);
    let n = (band.width() / pitch).floor().max(1.0);
    let start = band.left() + (band.width() - (n - 1.0) * pitch) * 0.5;
    for i in 0..n as usize {
        let c = Pos2::new(start + i as f32 * pitch, band.center().y);
        let r = Rect::from_center_size(c, Vec2::new(hole_w, hole_h));
        painter.rect_filled(r, 1.5, FILM_HOLE);
        painter.rect_stroke(
            r,
            1.5,
            egui::Stroke::new(1.0, Color32::from_white_alpha(10)),
            egui::StrokeKind::Inside,
        );
    }
}

impl App {
    /// The sheet owns its own keys. A view change and an arrow in the
    /// same frame must never start opening a file behind it.
    fn browse_keys(&mut self, ctx: &egui::Context) {
        if self.contact.open
            || self.keys_are_taken(ctx)
            || self.list_open
            || egui::Popup::is_any_open(ctx)
            || !self.can_browse_sheet()
        {
            return;
        }
        if ctx.input(contact::sheet_shortcut) {
            self.enter_sheet();
        } else if ctx.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::ArrowLeft)) {
            self.open_neighbour(-1);
        } else if ctx.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::ArrowRight)) {
            self.open_neighbour(1);
        }
    }

    /// Take whatever the volume thread has finished, and start the first
    /// query. A later query waits until the menu is opened and the last
    /// answer is old (`refresh_drives`).
    #[cfg(windows)]
    fn take_drives(&mut self) {
        let scan = self.drive_scan.take();
        if let Some(rx) = scan {
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(volumes) => {
                        self.drives = volumes;
                        self.drives_at = Some(std::time::Instant::now());
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if !disconnected {
                self.drive_scan = Some(rx);
            } else if self.drives_at.is_none() {
                self.drives_at = Some(std::time::Instant::now());
            }
        }
        if self.drive_scan.is_none() && self.drives_at.is_none() {
            self.drive_scan = Some(crate::drives::scan(self.ctx.clone()));
        }
    }

    /// Ask again while the menu is open, once the last answer is a few
    /// seconds old. A scan that is still running is left to finish.
    #[cfg(windows)]
    fn refresh_drives(&mut self) {
        let stale = self.drives_at.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(3));
        if self.drive_scan.is_none() && stale {
            self.drive_scan = Some(crate::drives::scan(self.ctx.clone()));
        }
    }

    fn folder_bar(&mut self, ui: &mut egui::Ui) {
        let mut go_to: Option<PathBuf> = None;
        let mut rescan = false;
        #[cfg(target_os = "macos")]
        let mut choose = false;
        #[cfg(not(target_os = "macos"))]
        let choose = false;
        let grant_root = self.grant_root();
        #[cfg(windows)]
        self.take_drives();
        #[cfg(windows)]
        let drive_list = self.drives.clone();
        #[cfg(windows)]
        let scanning = self.drive_scan.is_some();
        #[cfg(not(windows))]
        let drive_list: Vec<crate::drives::Volume> = Vec::new();
        #[cfg(not(windows))]
        let scanning = false;
        let mut menu_open = false;
        ui.horizontal(|ui| {
            #[cfg(target_os = "macos")]
            if ui.small_button("Open").on_hover_text("Choose a folder of negatives").clicked() {
                choose = true;
            }
            if self.folder_list.is_some() {
                // The path that was asked for, in the breadcrumb's place,
                // until the listing arrives. The controls on the right stay.
                if let Some(path) = self.folder_asked.clone() {
                    if let Some(root) = folder_crumbs(
                        ui,
                        &path,
                        false,
                        grant_root.as_deref(),
                        &drive_list,
                        scanning,
                        &mut menu_open,
                    ) {
                        go_to = Some(root);
                    }
                    ui.label(RichText::new("reading…").weak());
                }
            } else {
                match &self.folder {
                    None => {
                        #[cfg(windows)]
                        if let Some(root) = drive_menu(ui, None, &drive_list, false, scanning, &mut menu_open)
                        {
                            go_to = Some(root);
                        }
                        let text = if sandboxed() {
                            "No folder. Open a folder, or drop one on the window."
                        } else {
                            "No folder. Drop a folder or a RAW file on the window."
                        };
                        ui.label(RichText::new(text).weak());
                    }
                    Some(f) => {
                        // Breadcrumb: every ancestor is a button. The root is `/`
                        // on Unix. On Windows the drive letter is the menu of the
                        // other drives. Above a sandbox grant the steps stay
                        // visible and are not buttons.
                        if let Some(root) = folder_crumbs(
                            ui,
                            &f.path,
                            true,
                            grant_root.as_deref(),
                            &drive_list,
                            scanning,
                            &mut menu_open,
                        ) {
                            go_to = Some(root);
                        }
                        // Going down: the subfolders of the current one as a menu.
                        if !f.subdirs.is_empty() {
                            let n = f.subdirs.len();
                            ui.menu_button(RichText::new(format!("› {n} ⏷")).weak(), |ui| {
                                ui.set_min_width(160.0);
                                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                    for d in &f.subdirs {
                                        if ui.button(&d.name).clicked() {
                                            go_to = Some(d.path.clone());
                                            ui.close();
                                        }
                                    }
                                });
                            })
                            .response
                            .on_hover_text(format!("{n} subfolder{}", if n == 1 { "" } else { "s" }));
                        }
                        ui.label(RichText::new(format!("{} RAW", f.entries.len())).weak());
                        if ui.small_button("↻").on_hover_text("Read the folder again").clicked() {
                            rescan = true;
                        }
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let plate = self.plate_process();
                let negative = self.thumbnails_inverted();
                let tip = if plate {
                    "Show the frames as slides, or inverted, a colour negative without its mask"
                } else {
                    "Show the frames as the film holds them (inverted), or as the print"
                };
                if ui
                    .add_enabled(!self.contact.prints, egui::Button::selectable(negative, "negative"))
                    .on_hover_text(tip)
                    .on_disabled_hover_text("Turn off Print previews to invert thumbnails.")
                    .clicked()
                {
                    if plate {
                        self.thumb_negative_plate = !negative;
                    } else {
                        self.thumb_negative = !negative;
                    }
                    self.persist();
                }
                let mut sort = self.sort;
                egui::ComboBox::from_id_salt("folder-sort").selected_text(sort.label()).width(70.0).show_ui(
                    ui,
                    |ui| {
                        for s in Sort::ALL {
                            ui.selectable_value(&mut sort, s, s.label());
                        }
                    },
                );
                if sort != self.sort {
                    self.sort = sort;
                    if let Some(f) = &mut self.folder {
                        f.resort(sort);
                    }
                    self.contact.index.invalidate();
                    self.last_wanted.clear();
                    self.contact.reveal_current = true;
                    self.persist();
                }
                ui.label(RichText::new("sort").weak());
            });
        });
        #[cfg(windows)]
        if menu_open {
            self.refresh_drives();
        }
        if choose {
            #[cfg(target_os = "macos")]
            self.choose_folder();
        } else if let Some(p) = go_to {
            self.set_folder(&p);
        } else if rescan {
            if let Some(p) = self.folder.as_ref().map(|f| f.path.clone()) {
                self.set_folder(&p);
            }
        }
    }

    fn prepare_frames(&mut self) {
        // Subfolder counts arriving from the background.
        if let Some(rx) = &self.dir_counts {
            while let Ok((generation, path, n)) = rx.try_recv() {
                if let Some(f) = self.folder.as_mut().filter(|f| f.generation == generation) {
                    if let Some(d) = f.subdirs.iter_mut().find(|d| d.path == path) {
                        d.raws = Some(n);
                    }
                }
            }
        }
        let plate = self.plate_process();
        let negative = self.thumbnails_inverted();
        // The frames are made for one look. It follows the switches and
        // the file: a monochrome sensor has no plate whatever the darkroom
        // is set to, and frames made before it opened are not its look.
        if self.thumbnail_look != (plate, negative) {
            self.thumbnail_look = (plate, negative);
            self.drop_thumbnail_textures();
        }
    }

    fn request_frames(&mut self, mut wanted: Vec<(f32, usize)>, bad_thumbs: Vec<String>) {
        let Some(folder) = &self.folder else { return };
        let generation = folder.generation;
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Compared without allocating; the list is rebuilt only when it
        // changed, or when this listing has not sent one yet.
        if thumbnail_list_due(
            wanted.iter().map(|(_, i)| folder.entries[*i].path.as_path()),
            &self.last_wanted,
            self.listing_unsent,
        ) {
            let jobs: Vec<ThumbJob> = wanted
                .iter()
                .map(|(_, i)| {
                    let e = &folder.entries[*i];
                    ThumbJob {
                        generation,
                        path: e.path.clone(),
                        size: e.size,
                        modified: e.modified,
                        ask: e.ask,
                    }
                })
                .collect();
            self.last_wanted = jobs.iter().map(|j| j.path.clone()).collect();
            self.listing_unsent = false;
            self.thumbs.want(jobs);
        }
        if !bad_thumbs.is_empty() {
            self.log(format!("thumbnail was the wrong size: {}", bad_thumbs.join(", ")));
        }
    }
}

/// Fit the folder icon above its name, preserving its proportions.
fn folder_icon_rect(tile: Rect) -> Rect {
    const ASPECT: f32 = (TILE_W * 0.64) / (TILE_IMG_H * 0.68);
    let available = tile.height() - EDGE_H;
    let width = (tile.width() * 0.64).min((available - 8.0) * ASPECT);
    let centre = Pos2::new(tile.center().x, tile.top() + available * 0.5);
    Rect::from_center_size(centre, Vec2::new(width, width / ASPECT))
}

fn paint_folder_tile(ui: &egui::Ui, d: &browser::SubDir, rect: Rect, resp: egui::Response) -> egui::Response {
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, FILM_BASE);
    if resp.hovered() {
        let frame = Rect::from_min_max(rect.min, rect.max - Vec2::new(0.0, EDGE_H));
        painter.rect_filled(frame, 0.0, Color32::from_white_alpha(10));
    }
    let flap = draw_folder(painter, folder_icon_rect(rect), resp.hovered());
    let count = match d.raws {
        Some(0) => String::new(),
        Some(n) => format!("{n} RAW"),
        None => "…".to_string(),
    };
    if !count.is_empty() {
        painter.text(
            flap.center(),
            egui::Align2::CENTER_CENTER,
            count,
            egui::FontId::proportional(11.0),
            Color32::from_rgb(50, 38, 18),
        );
    }
    painter.text(
        Pos2::new(rect.center().x, rect.max.y - EDGE_H * 0.5),
        egui::Align2::CENTER_CENTER,
        truncate_middle(&d.name, (rect.width() / 7.5) as usize),
        egui::FontId::proportional(11.0),
        Color32::from_rgb(200, 190, 170),
    );
    painter.line_segment(
        [rect.right_top(), rect.right_bottom()],
        egui::Stroke::new(1.0, Color32::from_white_alpha(8)),
    );
    resp.on_hover_text(d.path.display().to_string())
}

enum FrameView<'a> {
    Thumbnail(bool, bool),
    Proof(&'a TextureHandle),
    Failed(&'a str),
}

/// Both views share the film and edge print. A developed proof never
/// replaces the sheet's cached thumbnail.
fn paint_frame(
    ui: &egui::Ui,
    e: &mut browser::Entry,
    rect: Rect,
    resp: egui::Response,
    selected: bool,
    view: FrameView<'_>,
    bad_thumbs: &mut Vec<String>,
) -> egui::Response {
    let tile_w = rect.width();
    let img_h = (rect.height() - 2.0 * PERF_H - EDGE_H).max(30.0);
    if let FrameView::Thumbnail(plate, negative) = view {
        if e.texture.is_none() {
            let bad = e.thumb.as_ref().is_some_and(|t| {
                let n = t.width.saturating_mul(t.height);
                t.width == 0 || t.height == 0 || t.gray.len() != n || t.rgb.len() != 3 * n
            });
            if bad {
                // Same failure as the 1:1 window: from_gray closes
                // the process. Drop the buffer so the next frame
                // does not try again.
                bad_thumbs.push(e.name.clone());
                e.thumb = None;
                e.state = ThumbState::Failed;
            } else if let Some(t) = &e.thumb {
                let size = [t.width, t.height];
                let img = match (plate, negative) {
                    (true, false) => ColorImage::from_rgb(size, &t.rgb),
                    (true, true) => {
                        let inv: Vec<u8> = t.rgb.iter().map(|&v| 255 - v).collect();
                        ColorImage::from_rgb(size, &inv)
                    }
                    (false, true) => ColorImage::from_gray_iter(size, t.gray.iter().map(|&g| 255 - g)),
                    (false, false) => ColorImage::from_gray(size, &t.gray),
                };
                e.texture =
                    Some(ui.ctx().load_texture(format!("thumb-{}", e.name), img, TextureOptions::LINEAR));
            }
        }
    }
    let painter = ui.painter();
    let vis = ui.visuals();
    painter.rect_filled(rect, 0.0, FILM_BASE);
    // Perforation above and below the frame.
    draw_perforation(painter, Rect::from_min_size(rect.min, Vec2::new(tile_w, PERF_H)));
    draw_perforation(
        painter,
        Rect::from_min_size(Pos2::new(rect.left(), rect.top() + PERF_H + img_h), Vec2::new(tile_w, PERF_H)),
    );
    let frame = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + PERF_H), Vec2::new(tile_w, img_h));
    let img_rect = frame.shrink2(Vec2::new(5.0, 2.0));
    if resp.hovered() && !selected {
        painter.rect_filled(frame, 0.0, Color32::from_white_alpha(10));
    }
    let texture = match view {
        FrameView::Thumbnail(..) => e.texture.as_ref(),
        FrameView::Proof(proof) => Some(proof),
        _ => None,
    };
    match texture {
        Some(tex) => {
            let [w, h] = tex.size();
            let scale = (img_rect.width() / w as f32).min(img_rect.height() / h as f32);
            let size = Vec2::new(w as f32 * scale, h as f32 * scale);
            let r = Rect::from_center_size(img_rect.center(), size);
            painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            let (txt, col) = match view {
                FrameView::Failed(_) => ("!", vis.warn_fg_color),
                FrameView::Thumbnail(..) if e.state == ThumbState::Failed => ("?", vis.warn_fg_color),
                _ => ("…", vis.weak_text_color()),
            };
            painter.text(
                img_rect.center(),
                egui::Align2::CENTER_CENTER,
                txt,
                egui::FontId::proportional(22.0),
                col,
            );
        }
    }
    // Frame separator.
    painter.line_segment(
        [rect.right_top(), rect.right_bottom()],
        egui::Stroke::new(1.0, Color32::from_white_alpha(8)),
    );
    if selected {
        painter.rect_stroke(
            frame.shrink(1.0),
            2.0,
            egui::Stroke::new(2.0, Color32::from_rgb(255, 170, 60)),
            egui::StrokeKind::Inside,
        );
    }
    // Edge print: the name in the film's orange.
    let label_pos = Pos2::new(rect.center().x, rect.max.y - EDGE_H * 0.5);
    let name = truncate_middle(&e.name, (tile_w / 7.5) as usize);
    painter.text(
        label_pos,
        egui::Align2::CENTER_CENTER,
        name,
        egui::FontId::proportional(11.0),
        if selected { Color32::from_rgb(255, 190, 90) } else { Color32::from_rgb(170, 130, 70) },
    );
    resp.on_hover_ui(|ui| {
        ui.label(RichText::new(&e.name).strong());
        if let Some(original) = &e.original {
            ui.label(format!("Mimizan DNG · Original kept: {}", file_label(original)));
        }
        if let FrameView::Failed(message) = view {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        if let Some(m) = &e.meta {
            ui.label(format!("{} {}", m.make.trim(), m.model.trim()));
            let ex = m.exposure.summary();
            if !ex.is_empty() {
                ui.label(ex);
            }
            if let Some(d) = &m.exposure.captured {
                ui.label(d.replacen(':', "-", 2));
            }
            ui.label(
                RichText::new(format!("{} x {} px, {:.1} MB", m.width, m.height, e.size as f64 / 1e6)).weak(),
            );
        } else {
            ui.label(RichText::new(format!("{:.1} MB", e.size as f64 / 1e6)).weak());
        }
    })
}

/// Whether the sheet sends this thumbnail list.
///
/// `wanted` is the paths in the order they would be sent, and `last` is
/// the list already sent. The list is sent when a path differs, or when
/// `listing_unsent` is set. Both empty and the flag clear: nothing is
/// sent. Both empty and the flag set: the empty list is sent, and it
/// stops the previous folder's files.
fn thumbnail_list_due<'a>(
    wanted: impl IntoIterator<Item = &'a Path>,
    last: &[PathBuf],
    listing_unsent: bool,
) -> bool {
    let mut wanted = wanted.into_iter();
    let mut sent = last.iter();
    loop {
        match (wanted.next(), sent.next()) {
            (None, None) => return listing_unsent,
            (Some(path), Some(previous)) if path == previous.as_path() => {}
            _ => return true,
        }
    }
}

/// Tiles whose span meets `[clip_left, clip_right]`.
///
/// Tile `k` covers `[origin + k * tile_w, origin + (k + 1) * tile_w]`. A
/// shared edge counts, as `Rect::intersects` does, so a frame that only
/// touches the viewport is still one of them.
fn visible_tiles(
    origin: f32,
    tile_w: f32,
    n: usize,
    clip_left: f32,
    clip_right: f32,
) -> std::ops::Range<usize> {
    if n == 0
        || !tile_w.is_finite()
        || tile_w <= 0.0
        || !clip_left.is_finite()
        || !clip_right.is_finite()
        || clip_left > clip_right
    {
        return 0..0;
    }
    let origin = f64::from(origin);
    let tile_w = f64::from(tile_w);
    let left = f64::from(clip_left);
    let right = f64::from(clip_right);
    let first = ((left - origin) / tile_w - 1.0).ceil().max(0.0);
    let last = ((right - origin) / tile_w).floor();
    if !(first.is_finite() && last.is_finite()) || last < 0.0 || first > last {
        return 0..0;
    }
    let first = (first as usize).min(n);
    let end = (last as usize).saturating_add(1).min(n);
    first..end
}

/// The tile at position `k` in the row of subfolders.
fn tile_rect(origin: Pos2, tile_w: f32, tile_h: f32, k: usize) -> Rect {
    Rect::from_min_size(Pos2::new(origin.x + k as f32 * tile_w, origin.y), Vec2::new(tile_w, tile_h))
}

/// A folder as the file managers draw it: tab, body, a lighter front flap.
/// Paints a folder icon into `r` and returns its front flap, the place for a
/// label.
fn draw_folder(painter: &egui::Painter, r: Rect, hovered: bool) -> Rect {
    let back = if hovered { Color32::from_rgb(150, 120, 70) } else { Color32::from_rgb(120, 96, 56) };
    let front = if hovered { Color32::from_rgb(205, 170, 100) } else { Color32::from_rgb(180, 146, 84) };
    let tab_w = r.width() * 0.38;
    let tab_h = (r.height() * 0.14).max(4.0);
    painter.rect_filled(
        Rect::from_min_size(r.left_top(), Vec2::new(tab_w, tab_h + 3.0)),
        egui::CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 },
        back,
    );
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(r.left(), r.top() + tab_h), r.right_bottom()),
        3.0,
        back,
    );
    let flap = Rect::from_min_max(Pos2::new(r.left(), r.top() + tab_h + r.height() * 0.22), r.right_bottom());
    painter.rect_filled(flap, 3.0, front);
    flap
}

/// `DSC_0001_very_long_name.NEF` -> `DSC_0001_…name.NEF` within `max` chars.
fn truncate_middle(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let keep_end = 8.min(max / 2);
    let keep_start = max.saturating_sub(keep_end + 1);
    let start: String = s.chars().take(keep_start).collect();
    let end: String = s.chars().skip(n - keep_end).collect();
    format!("{start}…{end}")
}

impl eframe::App for App {
    /// Worker results are collected here: eframe calls `logic` even while the
    /// window is hidden or covered, so an export finishes and logs regardless.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_restore();
        self.start_redevelop();
        self.handle_events(ctx);
        self.poll_contact();
        self.sync_spots(ctx);
        self.retire_session_grant();
        self.guard_close(ctx);
    }

    /// A window that photographs itself is not under the pointer: where
    /// the mouse happens to rest, the capture would carry that control's
    /// hover.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if self.screenshot_to.is_some() {
            raw_input.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::PointerMoved(_)
                        | egui::Event::MouseMoved(_)
                        | egui::Event::PointerButton { .. }
                )
            });
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.loupe_open = false;
        self.ensure_loupe_point();
        self.follow_process();
        self.refresh_film();
        self.refresh_plate();
        self.handle_dialog(&ctx);

        if self.contact.open {
            self.contact_sheet(ui);
            self.finish_frame(&ctx);
            return;
        }
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(2.0);
            self.toolbar(ui);
            ui.add_space(2.0);
        });
        // Fitted, the picture sits in the opening. Zoomed, it fills this
        // room and Negative, Enlarger and Print lie on it.
        let fill = ui.visuals().panel_fill;
        let docks = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(fill))
            .show(ui, |ui| {
                let full = ui.available_rect_before_wrap();
                let docks = self.docks(full);
                let covered = [docks.left, docks.right, docks.bottom];
                ui.scope_builder(egui::UiBuilder::new().max_rect(full), |ui| {
                    self.preview_panel(ui, docks.stage, covered);
                });
                self.dock_windows(ui, &docks);
                docks
            })
            .inner;
        self.waiting = [
            self.panels[0] && docks.left.is_none(),
            self.panels[1] && docks.right.is_none(),
            self.panels[2] && docks.bottom.is_none(),
        ];

        self.edit_keys(&ctx);
        self.clear_desktop_sharpen();
        self.commit_history(&ctx);
        // The panels may have changed the plate this frame; resolve before asking.
        self.refresh_film();
        self.refresh_plate();
        self.request_preview_if_needed();
        // After every slider. The print window is drawn before the enlarger,
        // so a request from inside it would still carry the previous exposure.
        if self.loupe_open {
            self.request_loupe();
        }
        self.start_peak_tune(&ctx);
        self.browse_keys(&ctx);
        self.finish_frame(&ctx);
    }
}

impl App {
    fn finish_frame(&mut self, ctx: &egui::Context) {
        self.save_prompt(ctx);
        self.replace_prompt(ctx);
        self.unlock.show(ctx);
        // For the keys of the next frame.
        self.typing = text_edit_focused(ctx);
        self.list_open = egui::Popup::is_any_open(ctx);
        self.settle_xtrans(ctx.input(|i| i.pointer.any_down()));
        self.flush_settings(ctx.input(|i| i.pointer.any_down()));
    }
}

/// Whether this frame writes the settings. A dirty window waits while a
/// button is down, so the frames that pull a brush back are one write,
/// on the frame the pointer is up. A file that could not be read is not
/// written: the defaults would replace its bytes.
fn settings_due(unread: bool, dirty: bool, pointer_down: bool) -> bool {
    !unread && dirty && !pointer_down
}

/// Whether this frame starts the X-Trans demosaic the controls asked for.
/// A drag's frames, and the frames a demosaic is already running, wait.
/// The frame the pointer is up and nothing is running starts one.
fn xtrans_due(pending: bool, pointer_down: bool, busy: bool) -> bool {
    pending && !pointer_down && !busy
}

/// The docked windows' places for one frame.
struct Docks {
    left: Option<Rect>,
    right: Option<Rect>,
    bottom: Option<Rect>,
    /// What is left for the picture.
    stage: Rect,
}

/// The line under the paper strip: the grade the pair of exposures equals
/// and the scene it holds. A plate's two lamps are not in it.
fn grade_line(grade: &str, scene_stops: f64) -> String {
    format!("≈ grade {grade} · {scene_stops:.1} stops of scene")
}

/// Width of the side panels, points.
const PANEL_W: f32 = 318.0;
/// Width the enlarger controls are drawn at. The glass may be narrower
/// and then clips them. Nothing in the enlarger wraps to fit. `plate`:
/// the process is the three-colour plate.
fn enlarger_content_width(ui: &egui::Ui, plate: bool) -> f32 {
    let body = egui::TextStyle::Body.resolve(ui.style());
    let paint =
        |text: &str| ui.painter().layout_no_wrap(text.to_owned(), body.clone(), Color32::WHITE).size().x;
    let grade = paint(&grade_line("00", 10.0));
    let labels: Vec<&str> =
        std::iter::once(MIX_NATIVE).chain(ColorFilter::ALL.into_iter().map(filter_short)).collect();
    let strip = filter_strip::min_width(ui, &labels);
    if !plate {
        return grade.max(strip);
    }
    // The plate's strip stands where the mix stands and holds more words:
    // at least the room each of them needs.
    let sets: Vec<String> = PlateFilters::ALL.into_iter().map(|f| capitalise(f.name())).collect();
    let sets: Vec<&str> = sets.iter().map(String::as_str).collect();
    grade.max(strip).max(filter_strip::fitted_min_width(ui, &sets))
}

/// The first field of the monochrome mix: the Bayer luminance. The others
/// are the glasses by their short names, the panchromatic one first.
const MIX_NATIVE: &str = "Native";

/// Gap between the stage edge and a panel.
const PANEL_GAP: f32 = 12.0;
/// Shortest outer height that still holds the name and the ×.
const DOCK_MIN_H: f32 = 48.0;
/// Room under the Print window's name below which its foot no longer
/// stays: the export takes about 90 points of it, and what is left
/// above that is less than four rows, no place to scroll in.
const PRINT_FOOT_ROOM: f32 = 200.0;

/// The parts of the Print window's foot, from the top.
#[derive(Clone, Copy)]
enum Foot {
    Line,
    Export,
    Negative,
    Memory,
}
/// Narrowest enlarger that still holds its name and the ×.
const ENLARGER_MIN_W: f32 = 64.0;
/// Grab radius of the crosshair, points. Covers its arms.
const CROSS_GRAB: f32 = 14.0;

/// What a frame does about closing the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseStep {
    /// Nothing to do: nobody asked, or the answer was given already.
    Stay,
    /// Not yet: an export is being written, and the window closes after it.
    Wait,
    /// Not yet: the recipe has changes, and the question is put.
    Ask,
    /// The window closes.
    Close,
}

/// `requested`: the window was asked to close in this frame. `allowed`:
/// the question about the recipe is answered. `waits`: an earlier request
/// is waiting for an export. `writing`: an export is on its way.
/// `unsaved`: the recipe has changes to ask about.
///
/// The first request during an export waits for the file; the second
/// does not, so a write that hangs cannot hold the window for good.
fn close_step(requested: bool, allowed: bool, waits: bool, writing: bool, unsaved: bool) -> CloseStep {
    let asked = requested && !allowed;
    let written = waits && !writing;
    if !asked && !written {
        return CloseStep::Stay;
    }
    if asked && writing && !waits {
        CloseStep::Wait
    } else if unsaved && !allowed {
        CloseStep::Ask
    } else {
        CloseStep::Close
    }
}

/// A text field has the keyboard. egui's own `wants_keyboard_input` is
/// also true while a button holds focus (after Tab), which would mute every
/// shortcut; only a text edit should.
fn text_edit_focused(ctx: &egui::Context) -> bool {
    let Some(id) = ctx.memory(|m| m.focused()) else { return false };
    egui::TextEdit::load_state(ctx, id).is_some()
}

/// The process drawn in the middle of a window's title, and how wide it is.
struct TitleSwitch<'a> {
    draw: &'a mut dyn FnMut(&mut egui::Ui),
    width: f32,
}

/// Name on the left, × on the right. `switch` is drawn in the middle of
/// the bar, clear of both: the Enlarger's process. Without it, the name
/// and the × share the line, as the other windows do.
fn panel_heading_with(ui: &mut egui::Ui, title: &str, switch: Option<TitleSwitch<'_>>) -> bool {
    let Some(TitleSwitch { draw: center, width: choice_w }) = switch else {
        let mut hide = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = ui.small_button("×").on_hover_text("Hide this panel");
                if button.clicked() {
                    hide = true;
                }
            });
        });
        ui.separator();
        return hide;
    };
    let mut hide = false;
    let width = ui.available_width();
    let height = toolbar::ROW_H;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::empty());
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(title.to_owned(), font, ui.visuals().text_color());
    let title_w = galley.size().x;
    let title_rect = egui::Rect::from_min_size(rect.left_top(), egui::vec2(title_w + 4.0, height));
    let mut title_ui = ui.new_child(
        egui::UiBuilder::new().max_rect(title_rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    title_ui.set_clip_rect(title_rect);
    title_ui.label(RichText::new(title).strong());

    let close_w = 28.0;
    let close_rect =
        egui::Rect::from_min_max(egui::pos2(rect.right() - close_w, rect.top()), rect.right_bottom());
    let mut close_ui = ui.new_child(
        egui::UiBuilder::new().max_rect(close_rect).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    close_ui.set_clip_rect(close_rect);
    if close_ui.small_button("×").on_hover_text("Hide this panel").clicked() {
        hide = true;
    }

    let gap_left = rect.left() + title_w + 12.0;
    let gap_right = close_rect.left() - 4.0;
    let room = (gap_right - gap_left).max(0.0);
    let w = choice_w.min(room);
    if w > 1.0 {
        let mid = rect.center().x.clamp(gap_left + w * 0.5, (gap_right - w * 0.5).max(gap_left + w * 0.5));
        let choice_rect =
            egui::Rect::from_center_size(egui::pos2(mid, rect.center().y), egui::vec2(w, height));
        let mut choice_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(choice_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        choice_ui.set_clip_rect(choice_rect);
        center(&mut choice_ui);
    }
    ui.separator();
    hide
}

/// What a length field holds underneath: the recipe's centimetres (the
/// picture) or millimetres (the rings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Base {
    Cm,
    Mm,
}

impl Base {
    fn per_inch(self) -> f64 {
        match self {
            Base::Cm => 2.54,
            Base::Mm => 25.4,
        }
    }
}

/// Shown = held × factor: from a length held in `base` to the ruler's
/// unit, through `dpi` for pixels. Dividing by it takes a typed length
/// back; a dpi below 1 counts as 1, so the factor is never 0.
fn ruler_factor(ruler: Ruler, base: Base, dpi: f64) -> f64 {
    match ruler {
        Ruler::Metric => 1.0,
        Ruler::Imperial => 1.0 / base.per_inch(),
        Ruler::Pixels => dpi.max(1.0) / base.per_inch(),
    }
}

/// A length on the ruler. `value` stays in `base`; the field shows and
/// takes it in the ruler's unit, converted through `dpi` for pixels.
/// `range` is in `base`. The same widget whichever unit is on, so the
/// rows keep their place when the ruler changes.
fn length_field(
    ui: &mut egui::Ui,
    value: &mut f64,
    base: Base,
    ruler: Ruler,
    dpi: f64,
    range: std::ops::RangeInclusive<f64>,
    enabled: bool,
) -> egui::Response {
    let k = ruler_factor(ruler, base, dpi);
    let (decimals, speed, suffix) = match (ruler, base) {
        (Ruler::Metric, Base::Cm) => (1, 0.1, " cm"),
        (Ruler::Metric, Base::Mm) => (1, 0.2, " mm"),
        (Ruler::Imperial, Base::Cm) => (2, 0.05, " in"),
        (Ruler::Imperial, Base::Mm) => (2, 0.01, " in"),
        (Ruler::Pixels, _) => (0, 1.0, " px"),
    };
    let mut shown = *value * k;
    // Typed text is taken on Enter or when the field is left, not per
    // keystroke: the value is read back from the layout after every
    // change, and egui drops text whose value moved under it, so a live
    // update would rewrite "1" to the clamped minimum before the next
    // digit. Dragging still updates as it moves.
    let response = ui.add_enabled(
        enabled,
        egui::DragValue::new(&mut shown)
            .update_while_editing(false)
            .range(range.start() * k..=range.end() * k)
            .clamp_existing_to_range(false)
            .speed(speed)
            .fixed_decimals(decimals)
            .suffix(suffix),
    );
    if response.changed() {
        *value = shown / k;
    }
    response
}

/// Left column of the print dock. Wide enough for the longest word, so
/// dpi, border and resample start their numbers on the same line.
fn print_field_label(ui: &mut egui::Ui, text: &str) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = ui.painter().layout_no_wrap("resample".to_owned(), font.clone(), Color32::WHITE).size().x;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ui.spacing().interact_size.y), Sense::hover());
    if text.is_empty() {
        return;
    }
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        ui.visuals().weak_text_color(),
    );
}

/// The 1:1 slot when it has no pixels yet. Same square the picture will fill.
fn print_frame(ui: &mut egui::Ui, text: &str) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, w), Sense::hover());
    ui.painter().rect(
        rect,
        0.0,
        Color32::from_gray(20),
        egui::Stroke::new(1.0, Color32::from_white_alpha(20)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().weak_text_color(),
    );
}

/// The body of a side dock, under the title line. The window no longer
/// scrolls as a whole, so the title stays put.
fn dock_scroll(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let height = ui.available_height();
    egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show(ui, |ui| add(ui));
}

/// The negative window scrolls. One quiet line stays centred on its floor.
/// A tall window leaves the dark glass between the CPU section and the name.
/// A window too short for that line scrolls as before, so the name is never cut.
fn negative_body(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let credit_h = ui.text_style_height(&egui::TextStyle::Small);
    let spacing = ui.spacing().item_spacing.y;
    let room = ui.available_height().max(0.0);
    let reserve = credit_h + spacing;
    if room <= reserve {
        dock_scroll(ui, add);
        return;
    }
    // The default minimum would hold the scroll open and push the line
    // through the floor of a short window.
    egui::ScrollArea::vertical()
        .max_height(room - reserve)
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, add);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, credit_h), egui::Sense::hover());
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "© 2026 Dragan Bojovic",
        egui::TextStyle::Small.resolve(ui.style()),
        ui.visuals().weak_text_color(),
    );
}

/// The dark translucent glass the panels are made of. Plain alpha, no
/// backdrop blur: it has to look the same on every GPU driver and in software.
/// The shadow stays inside the dock; the clip is set before this is painted.
fn glass_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(14, 14, 16, 222))
        .stroke(egui::Stroke::new(1.0, Color32::from_white_alpha(20)))
        .corner_radius(10.0)
        .inner_margin(12.0)
        .shadow(egui::Shadow { offset: [0, 6], blur: 26, spread: 0, color: Color32::from_black_alpha(150) })
}

/// Glass painted on `rect`, contents clipped to it. Drawn in the darkroom,
/// not as a floating area: an area remembers last frame's size and, while
/// the window is being resized, paints a faint copy beside the new rectangle.
/// The clip is the dock, set before the glass, so the shadow cannot leave it.
/// The returned height is the outer height the contents wanted, frame included.
fn show_dock(
    ui: &mut egui::Ui,
    salt: &str,
    rect: Rect,
    title: &str,
    mut switch: Option<TitleSwitch<'_>>,
    add: impl FnOnce(&mut egui::Ui),
) -> (bool, f32) {
    let frame = glass_frame();
    let margin = frame.total_margin();
    let inner = rect - margin;
    let mut hide = false;
    let mut content_h = 0.0;
    ui.scope_builder(
        egui::UiBuilder::new()
            .id(egui::Id::new(salt))
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_clip_rect(rect);
            ui.allocate_rect(rect, Sense::click_and_drag());
            ui.painter().add(frame.paint(inner));
            let mut child = ui.new_child(
                egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(inner);
            hide = panel_heading_with(&mut child, title, switch.take());
            add(&mut child);
            content_h = child.min_rect().height();
        },
    );
    (hide, content_h + margin.sum().y)
}

/// Zoomed means the sheet has left the fit. The threshold absorbs the
/// rounding of a zoom that lands on 1.
fn picture_is_fitted(zoom: f32) -> bool {
    zoom <= 1.0 + 1e-3
}

/// The opening changed enough that a fitted sheet would move.
fn opening_moved(old: Rect, new: Rect) -> bool {
    (old.min - new.min).length_sq() > 0.25 || (old.max - new.max).length_sq() > 0.25
}

/// Keep a magnification the user set when the opening changes. The absolute
/// scale `fit * zoom` stays, and the pan holds the sheet still on screen.
/// A fitted sheet is left alone, so it can sit in the new opening.
fn hold_magnification(
    zoom: f32,
    pan: Vec2,
    old_fit: f32,
    new_fit: f32,
    old_center: Pos2,
    new_center: Pos2,
) -> (f32, Vec2) {
    if picture_is_fitted(zoom) || !(old_fit > 0.0 && new_fit > 0.0) {
        return (zoom, pan);
    }
    let zoom = ((old_fit * zoom) / new_fit).clamp(1.0, MAX_ZOOM);
    if picture_is_fitted(zoom) {
        (zoom, Vec2::ZERO)
    } else {
        (zoom, pan + (old_center - new_center))
    }
}

/// How far the sheet may slide and still cover the opening. The rest runs
/// past the opening, into the room and under the windows.
fn pan_limit(sheet: Vec2, opening: Vec2) -> Vec2 {
    ((sheet - opening) * 0.5).max(Vec2::ZERO)
}

/// The pan's low and high bound: the sheet covers the opening
/// ([`pan_limit`]), and on each axis where it fits in the room it stays
/// inside the room. Centred on an opening that sits high in the room (the
/// enlarger below it), a sheet taller than the opening would otherwise run
/// out above the room, where nothing paints it, while the room below lay
/// empty: the top of the print was cut off at 1:1. Only when the sheet is
/// taller than the room itself does it run past both edges.
fn pan_bounds(sheet: Vec2, opening: Rect, room: Rect) -> (Vec2, Vec2) {
    let limit = pan_limit(sheet, opening.size());
    let (mut lo, mut hi) = (-limit, limit);
    let c = opening.center();
    // `c + pan ± sheet / 2` within the room.
    let in_lo = room.min - c + sheet * 0.5;
    let in_hi = room.max - c - sheet * 0.5;
    for axis in 0..2 {
        if sheet[axis] <= room.size()[axis] {
            lo[axis] = lo[axis].max(in_lo[axis]);
            hi[axis] = hi[axis].min(in_hi[axis]);
            // An opening that reaches out of the room (it never does) would
            // leave nothing; the nearer bound then stands for both.
            if lo[axis] > hi[axis] {
                let mid = 0.5 * (lo[axis] + hi[axis]);
                lo[axis] = mid;
                hi[axis] = mid;
            }
        }
    }
    (lo, hi)
}

/// The sheet stays centred on the opening. Pan moves it inside [`pan_bounds`].
fn sheet_rect(opening: Rect, pan: Vec2, size: Vec2) -> Rect {
    Rect::from_center_size(opening.center() + pan, size)
}

/// True when the rectangles share an interior. A shared edge is room, not a stack.
fn docks_cross(a: Rect, b: Rect) -> bool {
    a.right() > b.left() && b.right() > a.left() && a.bottom() > b.top() && b.bottom() > a.top()
}

/// The three windows, or none where the rectangle would cross another window
/// or leave the darkroom. Print keeps the right edge. Negative yields first.
/// The enlarger exists only in the gap that remains. An omitted window stays
/// open in `open`: the toolbar brings it back when the room returns.
fn place_docks(full: Rect, open: [bool; 3], enlarger_h: f32) -> Docks {
    let gap = PANEL_GAP;
    let h = full.height() - 2.0 * gap;
    let columns = h >= DOCK_MIN_H;
    let left_rect = Rect::from_min_size(full.left_top() + Vec2::splat(gap), Vec2::new(PANEL_W, h));
    let right_rect =
        Rect::from_min_size(Pos2::new(full.right() - gap - PANEL_W, full.top() + gap), Vec2::new(PANEL_W, h));
    let inside = |r: Rect| {
        r.width() > 0.0
            && r.height() > 0.0
            && full.min.x <= r.min.x
            && full.min.y <= r.min.y
            && r.max.x <= full.max.x
            && r.max.y <= full.max.y
    };
    let mut show_left = open[0] && columns && inside(left_rect);
    let show_right = open[1] && columns && inside(right_rect);
    if show_left && show_right && docks_cross(left_rect, right_rect) {
        show_left = false;
    }
    let left = show_left.then_some(left_rect);
    let right = show_right.then_some(right_rect);
    let x0 = left.map(|r| r.right() + gap).unwrap_or(full.left() + gap);
    let x1 = right.map(|r| r.left() - gap).unwrap_or(full.right() - gap);
    let bottom = open[2]
        .then(|| {
            let bh = enlarger_h.min(h);
            Rect::from_min_max(Pos2::new(x0, full.bottom() - gap - bh), Pos2::new(x1, full.bottom() - gap))
        })
        .filter(|r| {
            r.width() >= ENLARGER_MIN_W
                && r.height() >= DOCK_MIN_H
                && inside(*r)
                && left.is_none_or(|l| !docks_cross(l, *r))
                && right.is_none_or(|c| !docks_cross(c, *r))
        });
    let stage_bottom = bottom.map(|r| r.top() - gap).unwrap_or(full.bottom());
    let stage = if x1 > x0 && stage_bottom > full.top() {
        Rect::from_min_max(Pos2::new(x0, full.top()), Pos2::new(x1, stage_bottom))
    } else {
        Rect::from_min_size(full.left_top(), Vec2::ZERO)
    };
    Docks { left, right, bottom, stage }
}

impl App {
    /// Where the three windows stand and what is left for the picture.
    fn docks(&self, full: Rect) -> Docks {
        place_docks(full, self.panels, self.enlarger_h.unwrap_or(190.0))
    }

    /// The three docked windows: the negative left, the print right (both
    /// at the stage's full height), the enlarger at the bottom between them.
    /// A window with no rectangle is left closed on screen and open in
    /// `panels`, so the toolbar can dismiss it or the next wider frame
    /// brings it back. Nothing is movable; × closes a window that is up.
    /// The name sits on one line. Each window is drawn in the darkroom and
    /// clipped to its rectangle, so the contents cannot change its size.
    fn dock_windows(&mut self, ui: &mut egui::Ui, docks: &Docks) {
        let mut open = self.panels;
        let mut hide = [false; 3];
        if let Some(r) = docks.left {
            let title = if self.guide_shown() { "Quick guide" } else { "Negative" };
            hide[0] = show_dock(ui, "dock-negative", r, title, None, |ui| {
                negative_body(ui, |ui| self.analysis_panel(ui));
            })
            .0;
        }
        if let Some(r) = docks.right {
            hide[1] = show_dock(ui, "dock-print", r, "Print", None, |ui| {
                self.print_dock(ui);
            })
            .0;
        }
        if let Some(r) = docks.bottom {
            // Height follows the content; the stage is laid out with the
            // measured value of the last frame. The width stays the gap.
            // The process sits in the middle of the title. P still switches
            // while this window is closed.
            let editing = !self.another_file_on_the_way();
            let (plate, options) = self.process_choice();
            let choice_w = toolbar::choice_width(ui, &["Monochrome", "Plate"]);
            let mut picked = None;
            let (closed, h) = show_dock(
                ui,
                "dock-enlarger",
                r,
                "Enlarger",
                Some(TitleSwitch {
                    draw: &mut |choice: &mut egui::Ui| {
                        choice.add_enabled_ui(editing, |choice| {
                            if let Some(k) =
                                toolbar::choice(choice, "process-choice", &options, usize::from(plate))
                            {
                                picked = Some(k);
                            }
                        });
                    },
                    width: choice_w,
                }),
                |ui| {
                    self.enlarger_panel(ui);
                },
            );
            if let Some(k) = picked {
                self.set_process(k == 1);
            }
            hide[2] = closed;
            if h >= DOCK_MIN_H && self.enlarger_h.is_none_or(|old| (old - h).abs() > 0.5) {
                self.enlarger_h = Some(h);
                ui.ctx().request_repaint();
            }
        }
        for (i, hide) in hide.into_iter().enumerate() {
            if hide {
                open[i] = false;
            }
        }
        if open != self.panels {
            self.panels = open;
            self.persist();
        }
    }

    /// Remember the enlarger's look. The line in the toolbar says so. Nothing
    /// is written: the memory goes when the program closes.
    fn copy_look(&mut self) {
        if let Some(path) = self.developed_path() {
            let source = sheet_look::Source::from_recipe(&self.recipe_for_file());
            self.copied_look = Some((path.to_owned(), source));
            self.log("Look copied.");
        }
    }

    /// Write the remembered look over the open picture's enlarger. The
    /// recipe is saved when the picture is, like any other change, and
    /// undo takes the paste back. With nothing remembered, the toolbar
    /// says so and the picture stays.
    fn paste_look(&mut self) {
        let Some((_, source)) = &self.copied_look else {
            self.log("No look copied.");
            return;
        };
        let mono = self.session.as_ref().is_some_and(|s| s.is_mono());
        let space = self.edit.plate.map(|p| p.space).unwrap_or(self.plate_last.space);
        self.edit.take_copied_look(&source.copied_look(), mono, space);
        self.log("Look pasted.");
    }

    /// Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y: undo and redo; Tab hides or shows
    /// every panel, and 1, 2 and 3 the one with that number. Enter keeps
    /// the crop, Escape cancels it. C copies the enlarger's look and V
    /// pastes it. Not while a text field has the keyboard.
    fn edit_keys(&mut self, ctx: &egui::Context) {
        if self.keys_are_taken(ctx) {
            return;
        }
        // The picture on the stage is not edited while another file is on
        // its way. Showing and hiding the panels stays.
        let editing = !self.another_file_on_the_way();
        // The easel: Enter keeps the window, Escape puts the easel down
        // and the picture stays as it was. An Escape that closed the list
        // of sheets has done its work.
        if editing
            && self.crop_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            self.apply_crop();
        }
        if editing
            && self.crop_open
            && !self.list_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.close_crop();
        }
        // The burn tool: Enter locks the brush, Escape opens it, and puts
        // the tool down when it is open. Not while the pointer holds it.
        if editing && self.burn_on && self.burn_drag.is_none() {
            if !self.burn_locked && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                self.lock_brush();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                if self.burn_locked {
                    self.open_brush();
                } else {
                    self.close_burn();
                }
            }
        }
        // The spotting brush: Escape puts it down. Not while it draws.
        if editing
            && self.spot_on
            && self.spot_drag.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.close_spot();
        }
        if editing && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::P)) {
            self.set_process(!self.plate_process());
        }
        // C and V are those keys alone. With Ctrl or Cmd they belong to
        // the text field, and `consume_key` without modifiers leaves them.
        if editing && self.session.is_some() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::C)) {
                self.copy_look();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::V)) {
                self.paste_look();
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            self.toggle_help();
        }
        let numbered = ctx.input_mut(panel_keys);
        if numbered.contains(&true) {
            for (shown, pressed) in self.panels.iter_mut().zip(numbered) {
                *shown ^= pressed;
            }
            self.persist();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Tab)) {
            let any = self.panels.iter().any(|&p| p);
            self.panels = [!any; 3];
            self.persist();
            // egui also hands Tab to the first focusable widget drawn this
            // frame. Keyboard focus on a button would mute ←/→, B and the
            // next Tab, so it is given back at once.
            if let Some(id) = ctx.memory(|m| m.focused()) {
                if egui::TextEdit::load_state(ctx, id).is_none() {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
            }
        }
        if editing {
            let (undo, redo) = ctx.input_mut(undo_redo_keys);
            if undo {
                self.undo();
            }
            if redo {
                self.redo();
            }
        }
    }
}

/// Whether the Negative window shows the quick guide: when it was asked
/// for, and whenever there is no picture, whose negative it would show.
fn guide_stands(help: bool, picture: bool) -> bool {
    help || !picture
}

/// *Help* pressed: `(help, window)` after it, from what they were, with
/// `window` the Negative window being open. Where the guide is up it is
/// put away: the negative comes back, or, without a picture, the window
/// closes. Where it is not up it comes up, and the window opens for it.
fn help_toggled(help: bool, picture: bool, window: bool) -> (bool, bool) {
    if window && guide_stands(help, picture) {
        (false, picture)
    } else {
        (true, true)
    }
}

#[cfg(test)]
mod grade_line_tests {
    use super::grade_line;

    /// The grade and the scene, for a monochrome print and for a plate
    /// alike: the lamps are set by eye and the line says no number for them.
    #[test]
    fn the_line_is_the_grade_and_the_scene() {
        assert_eq!(grade_line("2", 5.23), "≈ grade 2 · 5.2 stops of scene");
        assert_eq!(grade_line("2½", 5.2), "≈ grade 2½ · 5.2 stops of scene");
    }
}

#[cfg(test)]
mod guide_tests {
    use super::{guide_stands, help_toggled};

    /// Without a picture the Negative window has the guide and nothing
    /// else. With one it has the negative, until the guide is asked for.
    #[test]
    fn the_guide_stands_where_there_is_no_picture_or_it_was_asked_for() {
        assert!(guide_stands(false, false));
        assert!(guide_stands(true, false));
        assert!(guide_stands(true, true));
        assert!(!guide_stands(false, true));
    }

    /// Help brings the guide up beside the picture and opens the window
    /// for it; pressed again, the negative is back and the window stays.
    /// Without a picture there is no negative to go back to: the window
    /// closes, and Help opens it again.
    #[test]
    fn help_brings_the_guide_and_puts_it_away() {
        // A picture, the negative shown: the guide comes.
        assert_eq!(help_toggled(false, true, true), (true, true));
        // And goes: the negative is back in the open window.
        assert_eq!(help_toggled(true, true, true), (false, true));
        // The window closed, whatever it would show: it opens on the guide.
        assert_eq!(help_toggled(false, true, false), (true, true));
        assert_eq!(help_toggled(true, true, false), (true, true));
        // No picture: the guide is up, so the window closes, and opens again.
        assert_eq!(help_toggled(false, false, true), (false, false));
        assert_eq!(help_toggled(false, false, false), (true, true));
        // Twice is where it began, with a picture and an open window.
        for help in [false, true] {
            let (once, window) = help_toggled(help, true, true);
            assert_eq!(help_toggled(once, true, window), (help, true));
        }
    }
}

/// The panels this frame's keys show or hide, in the order `panels`
/// keeps them: the number a panel carries in the toolbar is its key, 1 the
/// Negative, 2 the Enlarger, 3 the Print. With Ctrl or Cmd held the key is
/// not this one.
fn panel_keys(i: &mut egui::InputState) -> [bool; 3] {
    use egui::{Key, Modifiers};
    // Indices: 0 the Negative, left; 1 the Print, right; 2 the Enlarger.
    [Key::Num1, Key::Num3, Key::Num2].map(|key| i.consume_key(Modifiers::NONE, key))
}

/// `(undo, redo)` of this frame's keys: Ctrl+Z undoes, Ctrl+Shift+Z and
/// Ctrl+Y redo. A shortcut also matches with Shift held on top of it, so
/// the one that names Shift is asked first; asked second, Ctrl+Z had
/// taken Ctrl+Shift+Z for itself and it undid.
fn undo_redo_keys(i: &mut egui::InputState) -> (bool, bool) {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let redo = i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z))
        || i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Y));
    let undo = i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z));
    (undo, redo)
}

#[cfg(test)]
mod key_tests {
    use super::{panel_keys, text_edit_focused, undo_redo_keys};
    use egui::{Event, InputState, Key, Modifiers};

    /// One frame with a number field in it and `key` pressed: whether a
    /// text field has the keyboard when the frame is drawn, and whether
    /// the key is still there for a shortcut to take.
    fn frame_with_field(ctx: &egui::Context, value: &mut f64, key: Option<Key>) -> (bool, bool) {
        let mut input = egui::RawInput::default();
        if let Some(key) = key {
            let modifiers = Modifiers::NONE;
            input.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            });
        }
        let mut seen = (false, false);
        let mut output = ctx.run_ui(input, |ui| {
            let field = ui.add(egui::DragValue::new(value));
            if key.is_none() {
                field.request_focus();
            }
            let typing = text_edit_focused(ui.ctx());
            let left = key.is_some_and(|key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)));
            seen = (typing, left);
        });
        // The test has no renderer. The font atlas is left unapplied on purpose.
        output.textures_delta.clear();
        seen
    }

    /// Why the stage asks its response where a double click was made: in
    /// the frame that reports it the input has no press origin any more.
    #[test]
    fn a_double_click_has_its_place_on_the_response_alone() {
        use egui::{pos2, PointerButton, Rect, Sense};
        let ctx = egui::Context::default();
        let at = pos2(120.0, 80.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut time = 0.0;
        let mut frame = |events: Vec<Event>| {
            time += 0.02;
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(400.0, 300.0)));
            let input = egui::RawInput { events, time: Some(time), screen_rect, ..Default::default() };
            let mut seen = (false, None, None);
            let mut output = ctx.run_ui(input, |ui| {
                let stage = Rect::from_min_size(pos2(20.0, 20.0), egui::vec2(300.0, 200.0));
                let response = ui.allocate_rect(stage, Sense::click_and_drag());
                let origin = ui.input(|i| i.pointer.press_origin());
                seen = (response.double_clicked(), origin, response.interact_pointer_pos());
            });
            // The test has no renderer. The font atlas is left unapplied on purpose.
            output.textures_delta.clear();
            seen
        };
        frame(vec![Event::PointerMoved(at)]);
        assert_eq!(frame(vec![button(true)]), (false, Some(at), Some(at)));
        assert!(!frame(vec![button(false)]).0);
        frame(vec![button(true)]);
        assert_eq!(frame(vec![button(false)]), (true, None, Some(at)));
    }

    /// Why the shortcuts ask who had the keyboard when the frame began:
    /// Enter and Escape end typing in a number, and in the frame of that
    /// key the field no longer has the keyboard and the key is still in
    /// the input.
    #[test]
    fn the_key_that_ends_typing_is_still_there_after_the_field() {
        for key in [Key::Enter, Key::Escape] {
            let ctx = egui::Context::default();
            let mut value = 3.0;
            // The field takes the keyboard and shows its text.
            frame_with_field(&ctx, &mut value, None);
            assert_eq!(frame_with_field(&ctx, &mut value, None), (true, false), "{key:?}");
            assert_eq!(frame_with_field(&ctx, &mut value, Some(key)), (false, true), "{key:?}");
        }
    }

    /// Why Escape asks whether a list was open when the frame began: the
    /// key closes the list and is still in the input after it, and
    /// would put the easel down as well.
    #[test]
    fn the_escape_that_closes_a_list_is_still_there_after_the_list() {
        let ctx = egui::Context::default();
        // Whether a list is open once the frame is drawn, and whether
        // the key is still there for a shortcut to take.
        let frame = |key: Option<Key>, open: bool| -> (bool, bool) {
            let mut input = egui::RawInput::default();
            if let Some(key) = key {
                let modifiers = Modifiers::NONE;
                input.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                });
            }
            let mut seen = (false, false);
            let mut output = ctx.run_ui(input, |ui| {
                let list = egui::ComboBox::from_id_salt("sheet")
                    .selected_text("8×10")
                    .show_ui(ui, |ui| {
                        ui.label("4×5");
                    })
                    .response;
                if open {
                    egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&list));
                }
                let left = key.is_some_and(|key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)));
                seen = (egui::Popup::is_any_open(ui.ctx()), left);
            });
            // The test has no renderer. The font atlas is left unapplied on purpose.
            output.textures_delta.clear();
            seen
        };
        assert_eq!(frame(None, true), (true, false));
        assert_eq!(frame(None, false), (true, false));
        assert_eq!(frame(Some(Key::Escape), false), (false, true));
    }

    /// The number on a panel's name in the toolbar is its key, and the
    /// panels are kept left, right, bottom: 2 is the third of them.
    #[test]
    fn a_panel_is_shown_and_hidden_by_its_number() {
        let panels = |key: Key, modifiers: Modifiers| {
            let mut i = InputState::default();
            i.modifiers = modifiers;
            i.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
            let first = panel_keys(&mut i);
            // Taken: a second reader of the same frame finds nothing.
            assert_eq!(panel_keys(&mut i), [false; 3]);
            first
        };
        assert_eq!(panels(Key::Num1, Modifiers::NONE), [true, false, false]);
        assert_eq!(panels(Key::Num2, Modifiers::NONE), [false, false, true]);
        assert_eq!(panels(Key::Num3, Modifiers::NONE), [false, true, false]);
        assert_eq!(panels(Key::Num4, Modifiers::NONE), [false; 3]);
        assert_eq!(panels(Key::Num1, Modifiers::COMMAND), [false; 3]);
        assert_eq!(panels(Key::Num1, Modifiers::CTRL), [false; 3]);
    }

    /// C and V are those keys alone. Ctrl stays with the text field.
    #[test]
    fn c_and_v_are_free_of_the_command_key() {
        let take = |key: Key, modifiers: Modifiers| {
            let mut i = InputState::default();
            i.modifiers = modifiers;
            i.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
            i.consume_key(Modifiers::NONE, key)
        };
        assert!(take(Key::C, Modifiers::NONE));
        assert!(take(Key::V, Modifiers::NONE));
        assert!(!take(Key::C, Modifiers::COMMAND));
        assert!(!take(Key::V, Modifiers::CTRL));
    }

    /// Why the number keys ask who had the keyboard when the frame began,
    /// as every shortcut does: a digit typed into a number is in the
    /// input for a shortcut to take as well.
    #[test]
    fn a_digit_typed_into_a_number_is_still_in_the_input() {
        let ctx = egui::Context::default();
        let mut value = 3.0;
        frame_with_field(&ctx, &mut value, None);
        assert_eq!(frame_with_field(&ctx, &mut value, None), (true, false));
        assert_eq!(frame_with_field(&ctx, &mut value, Some(Key::Num2)), (true, true));
    }

    fn pressed(key: Key, modifiers: Modifiers) -> (bool, bool) {
        let mut i = InputState::default();
        i.modifiers = modifiers;
        i.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
        undo_redo_keys(&mut i)
    }

    #[test]
    fn shift_makes_the_undo_key_redo() {
        let shifted = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(pressed(Key::Z, Modifiers::COMMAND), (true, false));
        assert_eq!(pressed(Key::Z, shifted), (false, true));
        assert_eq!(pressed(Key::Y, Modifiers::COMMAND), (false, true));
        // Neither without the command key, and no other letter.
        assert_eq!(pressed(Key::Z, Modifiers::NONE), (false, false));
        assert_eq!(pressed(Key::X, Modifiers::COMMAND), (false, false));
    }
}

#[cfg(test)]
mod close_tests {
    use super::{close_step, CloseStep};

    /// `close_step(requested, allowed, waits, writing, unsaved)`.
    #[test]
    fn the_window_waits_for_an_export_and_asks_for_the_recipe() {
        // Nobody asked.
        assert_eq!(close_step(false, false, false, false, true), CloseStep::Stay);
        assert_eq!(close_step(false, false, false, true, true), CloseStep::Stay);
        // Asked with nothing on its way: closed, or the recipe's question.
        assert_eq!(close_step(true, false, false, false, false), CloseStep::Close);
        assert_eq!(close_step(true, false, false, false, true), CloseStep::Ask);
        // The question is answered and the close it sent arrives.
        assert_eq!(close_step(true, true, false, false, true), CloseStep::Stay);

        // Asked while a file is written: not yet, whatever the recipe.
        assert_eq!(close_step(true, false, false, true, false), CloseStep::Wait);
        assert_eq!(close_step(true, false, false, true, true), CloseStep::Wait);
        // Still writing, and nothing more is done about it.
        assert_eq!(close_step(false, false, true, true, false), CloseStep::Stay);
        // The file is whole: what the first request would have done.
        assert_eq!(close_step(false, false, true, false, false), CloseStep::Close);
        assert_eq!(close_step(false, false, true, false, true), CloseStep::Ask);
        // Asked once more while it is still writing: no second wait.
        assert_eq!(close_step(true, false, true, true, false), CloseStep::Close);
        assert_eq!(close_step(true, false, true, true, true), CloseStep::Ask);
    }
}

#[cfg(test)]
mod leave_tests {
    use super::{
        another_file_on_the_way, answered, shown_recipe, taken_while_asked, Answered, FromHeavy, SaveChoice,
    };
    use std::path::Path;

    #[test]
    fn another_file_is_on_its_way_only_while_its_open_is_not_the_picture() {
        let shown = Path::new("/photos/first.nef");
        let opening = Path::new("/photos/second.nef");
        assert!(another_file_on_the_way(true, Some(opening), Some(shown)));
        assert!(!another_file_on_the_way(true, Some(shown), Some(shown)));
        assert!(!another_file_on_the_way(false, Some(opening), Some(shown)));
        assert!(another_file_on_the_way(true, Some(opening), None));
        assert!(!another_file_on_the_way(false, None, None));
    }

    #[test]
    fn an_open_that_finishes_during_the_question_waits_and_save_writes_the_shown_file() {
        assert!(!taken_while_asked(true, FromHeavy::Opened));
        assert!(!taken_while_asked(false, FromHeavy::Opened));
        assert!(!taken_while_asked(true, FromHeavy::Failed));
        assert!(taken_while_asked(false, FromHeavy::Failed));
        assert!(taken_while_asked(true, FromHeavy::Status));
        assert!(taken_while_asked(true, FromHeavy::Other));

        let dir = std::env::temp_dir().join(format!("mimizan-leave-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shown = dir.join("first.nef");
        let opening = dir.join("second.nef");
        let path = shown_recipe(&shown, &opening).unwrap();
        assert_eq!(path, dir.join("first.recipe.json"));
        let mut recipe = mimizan_core::recipe::Recipe::on_paper();
        recipe.border_mm = 4.0;
        recipe.save(&path).unwrap();
        assert_eq!(mimizan_core::recipe::Recipe::load(&path).unwrap().border_mm, 4.0);
        assert!(!dir.join("second.recipe.json").exists());

        // Quit and Open share the answer. The leave, when it goes on, is
        // what differs, and that is the leave that was asked.
        let saved = Answered { write_shown: true, proceed: true };
        let discarded = Answered { write_shown: false, proceed: true };
        let cancelled = Answered { write_shown: false, proceed: false };
        assert_eq!(answered(SaveChoice::Save, true), saved);
        assert_eq!(answered(SaveChoice::Discard, false), discarded);
        assert_eq!(answered(SaveChoice::Cancel, false), cancelled);
        // A refused save does not let the leave go on.
        assert_eq!(answered(SaveChoice::Save, false), Answered { write_shown: true, proceed: false });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod path_tests {
    use super::{
        changed_by_another, changed_sentence, crumb_label, export_extensions, export_target, file_label,
        linear_export_name, seen_of, set_aside_unread, shared_recipe_lines, sidecar_changed, store_recipe,
        with_ext, ExportFormat, ExportKind, ExportTarget, Seen, Stored, SEEN_BYTES,
    };
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    /// A recipe a later version wrote, or one with a slip in it, is not
    /// written over: it moves to a free name beside the new one.
    #[test]
    fn a_recipe_that_was_not_read_is_kept_under_another_name() {
        let dir = std::env::temp_dir().join(format!("mimizan-unread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let recipe = dir.join("a.recipe.json");
        assert_eq!(set_aside_unread(&recipe).unwrap(), None);
        std::fs::write(&recipe, "first").unwrap();
        let kept = set_aside_unread(&recipe).unwrap().unwrap();
        assert_eq!(kept, dir.join("a.recipe.json.unread"));
        assert!(!recipe.exists());
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "first");
        // The name is taken: the next one is kept as well.
        std::fs::write(&recipe, "second").unwrap();
        let kept = set_aside_unread(&recipe).unwrap().unwrap();
        assert_eq!(kept, dir.join("a.recipe.json.unread-2"));
        assert_eq!(std::fs::read_to_string(dir.join("a.recipe.json.unread")).unwrap(), "first");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "second");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Move `path`'s modification time an hour off `seen`, so the quick
    /// test cannot call an unchanged clock the same file.
    fn time_apart(path: &Path, seen: &Seen) {
        let Seen::There { modified, .. } = seen else { return };
        let apart = modified.checked_add(Duration::from_secs(3600)).unwrap_or(SystemTime::UNIX_EPOCH);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(apart).unwrap();
    }

    #[test]
    fn a_recipe_changed_since_it_was_read_is_kept_and_the_next_save_writes() {
        let dir = std::env::temp_dir().join(format!("mimizan-seen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ours = mimizan_core::recipe::Recipe::on_paper();
        let mut edited = ours.clone();
        edited.border_mm = 3.0;

        // Unchanged since it was read: the save writes.
        let path = dir.join("shot.recipe.json");
        ours.save(&path).unwrap();
        let mut seen = seen_of(&path);
        assert!(matches!(seen, Seen::There { bytes: Some(_), .. }));
        assert!(matches!(store_recipe(&path, &mut seen, &edited).unwrap(), Stored::Saved));
        assert_eq!(mimizan_core::recipe::Recipe::load(&path).unwrap().border_mm, 3.0);

        // Changed after the load: the first save refuses and keeps the
        // other's bytes; the second writes.
        let foreign = b"the other program's recipe";
        std::fs::write(&path, foreign).unwrap();
        time_apart(&path, &seen);
        match store_recipe(&path, &mut seen, &edited).unwrap() {
            Stored::Kept(kept) => {
                assert_eq!(kept, dir.join("shot.recipe.json.other"));
                assert_eq!(std::fs::read(&kept).unwrap(), foreign);
                assert!(!path.exists());
            }
            Stored::Saved => panic!("the other's recipe was replaced"),
        }
        assert_eq!(seen, Seen::Absent);
        assert!(matches!(store_recipe(&path, &mut seen, &edited).unwrap(), Stored::Saved));
        assert_eq!(mimizan_core::recipe::Recipe::load(&path).unwrap().border_mm, 3.0);
        assert!(path.exists());

        // A file that appeared where none was read is the same refusal.
        let bare = dir.join("bare.recipe.json");
        let appeared = b"appeared beside the file";
        std::fs::write(&bare, appeared).unwrap();
        let mut seen = Seen::Absent;
        match store_recipe(&bare, &mut seen, &edited).unwrap() {
            Stored::Kept(kept) => {
                assert_eq!(kept, dir.join("bare.recipe.json.other"));
                assert_eq!(std::fs::read(&kept).unwrap(), appeared);
            }
            Stored::Saved => panic!("a recipe that appeared was replaced"),
        }
        assert!(matches!(store_recipe(&bare, &mut seen, &edited).unwrap(), Stored::Saved));
        assert_eq!(mimizan_core::recipe::Recipe::load(&bare).unwrap().border_mm, 3.0);

        // A file that went away is not a conflict: the save writes.
        let gone = dir.join("gone.recipe.json");
        ours.save(&gone).unwrap();
        let mut seen = seen_of(&gone);
        std::fs::remove_file(&gone).unwrap();
        assert!(!sidecar_changed(&gone, &seen));
        let mut next = edited.clone();
        next.border_mm = 1.0;
        assert!(matches!(store_recipe(&gone, &mut seen, &next).unwrap(), Stored::Saved));
        assert_eq!(mimizan_core::recipe::Recipe::load(&gone).unwrap().border_mm, 1.0);

        // The time moved and the bytes did not: the bytes decide, and the save writes.
        let same = dir.join("same.recipe.json");
        std::fs::write(&same, b"same bytes").unwrap();
        let mut seen = seen_of(&same);
        let bytes = std::fs::read(&same).unwrap();
        time_apart(&same, &seen);
        assert!(!sidecar_changed(&same, &seen));
        assert!(matches!(store_recipe(&same, &mut seen, &edited).unwrap(), Stored::Saved));
        assert_ne!(std::fs::read(&same).unwrap(), bytes, "the save did write");

        // The clock did not move and the bytes did: still someone else's file.
        let quiet = dir.join("quiet.recipe.json");
        std::fs::write(&quiet, b"read bytes").unwrap();
        let mut seen = seen_of(&quiet);
        let Seen::There { modified, .. } = seen else { panic!("the file was read") };
        std::fs::write(&quiet, b"other bytes").unwrap();
        std::fs::File::options().write(true).open(&quiet).unwrap().set_modified(modified).unwrap();
        assert!(sidecar_changed(&quiet, &seen));
        match store_recipe(&quiet, &mut seen, &edited).unwrap() {
            Stored::Kept(kept) => assert_eq!(std::fs::read(&kept).unwrap(), b"other bytes"),
            Stored::Saved => panic!("a change the clock hid was replaced"),
        }

        // Past a megabyte only the length and the time are remembered.
        let big = dir.join("big.recipe.json");
        std::fs::write(&big, vec![b'x'; SEEN_BYTES as usize]).unwrap();
        assert!(matches!(seen_of(&big), Seen::There { bytes: None, .. }));

        let kept = Path::new("/photos/shot.recipe.json.other");
        let line = changed_by_another(kept);
        assert_eq!(
            line,
            "the recipe beside the file was changed by another program since it was opened. Save again to replace it; it is kept as /photos/shot.recipe.json.other"
        );
        assert_eq!(
            changed_sentence(kept),
            "The recipe beside the file was changed by another program since it was opened; Save again to replace it, and it is kept as shot.recipe.json.other."
        );
        assert_eq!(file_label(kept), "shot.recipe.json.other");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_breadcrumb_root_keeps_its_name() {
        assert_eq!(crumb_label(Path::new("/")), "/");
        assert_eq!(crumb_label(Path::new("/home")), "home");
        #[cfg(windows)]
        {
            assert_eq!(crumb_label(Path::new(r"C:\")), "C:");
            assert_eq!(crumb_label(Path::new(r"C:\Users")), "Users");
        }
    }

    #[test]
    fn before_the_purchase_the_print_is_a_jpeg_under_any_name() {
        for format in [ExportFormat::Tiff, ExportFormat::Jpeg] {
            let locked = export_extensions(ExportKind::Print, false, format, true);
            assert_eq!(with_ext(PathBuf::from("print"), locked), PathBuf::from("print.jpg"));
            assert_eq!(with_ext(PathBuf::from("print.tif"), locked), PathBuf::from("print.jpg"));
            assert_eq!(with_ext(PathBuf::from("print.TIFF"), locked), PathBuf::from("print.jpg"));
            assert_eq!(with_ext(PathBuf::from("print.dng"), locked), PathBuf::from("print.jpg"));
            assert_eq!(with_ext(PathBuf::from("print.JPEG"), locked), PathBuf::from("print.JPEG"));
            // Every name the dialog can hand back is one the lock lets through.
            for typed in ["print", "print.tif", "print.dng", "print.v2", "print.jpg"] {
                let path = with_ext(PathBuf::from(typed), locked);
                assert!(!crate::unlock::is_paid(false, &path), "{typed} -> {}", path.display());
            }
        }
    }

    #[test]
    fn an_export_name_gets_its_kind_of_extension() {
        let tiff = export_extensions(ExportKind::Print, false, ExportFormat::Tiff, false);
        let jpeg = export_extensions(ExportKind::Print, false, ExportFormat::Jpeg, false);
        let negative = export_extensions(ExportKind::Linear, false, ExportFormat::Jpeg, false);
        let dng = export_extensions(ExportKind::Linear, true, ExportFormat::Tiff, false);
        // Either spelling of TIFF stands, in any case; a name without one
        // gets the first; a DNG accepts no TIFF and a TIFF no DNG.
        assert_eq!(with_ext(PathBuf::from("print.TIFF"), tiff), PathBuf::from("print.TIFF"));
        assert_eq!(with_ext(PathBuf::from("print.tif"), tiff), PathBuf::from("print.tif"));
        assert_eq!(with_ext(PathBuf::from("print"), tiff), PathBuf::from("print.tif"));
        assert_eq!(with_ext(PathBuf::from("print.dng"), tiff), PathBuf::from("print.tif"));
        // The other print format, typed, is kept; a bare name takes the chosen one.
        assert_eq!(with_ext(PathBuf::from("print.JPG"), tiff), PathBuf::from("print.JPG"));
        assert_eq!(with_ext(PathBuf::from("print"), jpeg), PathBuf::from("print.jpg"));
        assert_eq!(with_ext(PathBuf::from("print.tiff"), jpeg), PathBuf::from("print.tiff"));
        // The linear negative is a TIFF whatever the print's format.
        assert_eq!(with_ext(PathBuf::from("neg.jpg"), negative), PathBuf::from("neg.tif"));
        assert_eq!(with_ext(PathBuf::from("neg.tiff"), negative), PathBuf::from("neg.tiff"));
        assert_eq!(with_ext(PathBuf::from("plate.tiff"), dng), PathBuf::from("plate.dng"));
        assert_eq!(with_ext(PathBuf::from("plate.DNG"), dng), PathBuf::from("plate.DNG"));
        assert_eq!(with_ext(PathBuf::from("plate"), dng), PathBuf::from("plate.dng"));
        // The first of each list is what the save panel appends.
        assert_eq!((tiff[0], negative[0], dng[0]), ("tif", "tif", "dng"));
    }

    /// A dot in a name is not an extension: only another export format's
    /// extension is replaced, anything else is part of the name.
    #[test]
    fn a_dotted_export_name_keeps_its_tail() {
        let tiff = export_extensions(ExportKind::Print, false, ExportFormat::Tiff, false);
        let jpeg = export_extensions(ExportKind::Print, false, ExportFormat::Jpeg, false);
        assert_eq!(with_ext(PathBuf::from("frame.v2"), tiff), PathBuf::from("frame.v2.tif"));
        assert_eq!(with_ext(PathBuf::from("2026.11.10 Köln"), jpeg), PathBuf::from("2026.11.10 Köln.jpg"));
        assert_eq!(with_ext(PathBuf::from("a.b/frame.v2"), tiff), PathBuf::from("a.b/frame.v2.tif"));
        assert_eq!(with_ext(PathBuf::from("print."), tiff), PathBuf::from("print.tif"));
        assert_eq!(with_ext(PathBuf::from(".hidden"), tiff), PathBuf::from(".hidden.tif"));
    }

    /// The egui dialog asks about the name as typed. The extension comes
    /// after that, so the file it then names is asked about here, and the
    /// RAW is refused under every spelling.
    #[test]
    fn an_export_replaces_no_file_unasked_and_never_the_raw() {
        use ExportTarget::{Ask, Source, Write};
        let dir = std::env::temp_dir().join(format!("mimizan-gui-export-target-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let raw = dir.join("IMG_1.dng");
        let old = dir.join("old.tif");
        std::fs::write(&raw, b"raw").unwrap();
        std::fs::write(&old, b"print").unwrap();
        let tiff = export_extensions(ExportKind::Print, false, ExportFormat::Tiff, false);
        let dng = export_extensions(ExportKind::Linear, true, ExportFormat::Tiff, false);

        // A bare name that becomes a file which is there: asked.
        assert_eq!(export_target(dir.join("old"), false, tiff, &raw), Ask(old.clone()));
        assert_eq!(export_target(dir.join("old.dng"), false, tiff, &raw), Ask(old.clone()));
        // Typed in full, the dialog has asked already; a new name is free.
        assert_eq!(export_target(old.clone(), false, tiff, &raw), Write(old.clone()));
        assert_eq!(export_target(dir.join("new"), false, tiff, &raw), Write(dir.join("new.tif")));
        // The RAW: by its own name, by a bare name, by another extension,
        // and through the system panel too.
        assert_eq!(export_target(raw.clone(), false, dng, &raw), Source(raw.clone()));
        assert_eq!(export_target(dir.join("IMG_1"), false, dng, &raw), Source(raw.clone()));
        assert_eq!(export_target(dir.join("IMG_1.tif"), false, dng, &raw), Source(raw.clone()));
        assert_eq!(
            export_target(dir.join(".").join("IMG_1.dng"), true, dng, &raw),
            Source(dir.join(".").join("IMG_1.dng"))
        );
        // The system panel's path is written as it is and was asked there.
        assert_eq!(export_target(dir.join("old"), true, tiff, &raw), Write(dir.join("old")));
        assert_eq!(export_target(old.clone(), true, tiff, &raw), Write(old));
        // Nothing was written by asking.
        assert_eq!(std::fs::read(&raw).unwrap(), b"raw");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_plate_is_named_so_it_does_not_share_the_raws_recipe() {
        let name = |p: &str, dng| linear_export_name(Some(Path::new(p)), dng);
        assert_eq!(name("a/IMG_1.NEF", true), "IMG_1.linear.dng");
        assert_eq!(name("a/IMG_1.dng", true), "IMG_1.linear.dng");
        assert_eq!(name("a/IMG_1.DNG", true), "IMG_1.linear.dng");
        assert_eq!(name("a/IMG_1.dng", false), "IMG_1.negative.tif");
        assert_eq!(name("a/IMG_1.NEF", false), "IMG_1.negative.tif");
        assert_eq!(linear_export_name(None, true), "mimizan.linear.dng");
    }

    #[test]
    fn two_files_of_one_stem_are_told_they_share_a_recipe() {
        let opened = PathBuf::from("/photos/DSC_1.CR2");
        let listed = vec![
            opened.clone(),
            PathBuf::from("/photos/DSC_1.CR3"),
            PathBuf::from("/photos/DSC_2.CR2"),
            PathBuf::from("/photos/DSC_1.mimizan.dng"),
            PathBuf::from("/photos/DSC_1.jpg"),
        ];
        assert_eq!(
            shared_recipe_lines(&opened, &listed),
            vec![
                "`DSC_1.CR3` beside this file has the same name: the two share one recipe file, `DSC_1.recipe.json`."
                    .to_string()
            ]
        );
        assert!(shared_recipe_lines(&opened, std::slice::from_ref(&opened)).is_empty());
        let mixed = vec![PathBuf::from("/photos/a.NEF"), PathBuf::from("/photos/A.cr2")];
        let lines = shared_recipe_lines(&mixed[0], &mixed);
        assert_eq!(
            lines,
            vec![
                "`A.cr2` beside this file has the same name: the two share one recipe file, `a.recipe.json`."
                    .to_string()
            ]
        );
    }
}

#[cfg(test)]
mod sheet_tests {
    use super::{
        black_edge_is_trimmed, mm_of_pixels, ruler_factor, sheet_as_typed, sheet_following, sheet_for_side,
        sheet_keeping_pixels, sheet_of_pixels_at, Base, SheetSide,
    };
    use crate::browser::Ruler;
    use mimizan_core::print::{layout, PrintParams, PrintSize};
    use mimizan_core::recipe::Recipe;

    fn px(sheet: PrintSize, dpi: f64) -> (usize, usize) {
        sheet.pixels(dpi)
    }

    /// 1:1 is a fixed point: the sheet made of the picture's pixels gives
    /// those pixels back at every dpi the field allows, with and without
    /// a ring taken from inside.
    #[test]
    fn the_sheet_of_the_pixels_is_the_pixels() {
        for &(uw, uh) in &[(6048usize, 4032usize), (4032, 6048), (1, 1), (6001, 3999), (9504, 6336)] {
            for dpi in [36.0, 72.0, 150.0, 254.0, 300.0, 299.7, 600.0, 1200.0] {
                let sheet = sheet_of_pixels_at(uw, uh, 0, dpi).unwrap();
                assert_eq!(px(sheet, dpi), (uw, uh), "{uw}x{uh} at {dpi}");
                let framed = sheet_of_pixels_at(uw, uh, 207, dpi).unwrap();
                assert_eq!(px(framed, dpi), (uw + 414, uh + 414), "{uw}x{uh} at {dpi} framed");
            }
        }
        assert_eq!(sheet_of_pixels_at(0, 4032, 0, 300.0), None);
        assert_eq!(sheet_of_pixels_at(6048, 4032, 0, 0.0), None);
    }

    /// Type one side: that side is exact to the pixel, the other is in the
    /// picture's proportion, and the fields read back what was typed.
    #[test]
    fn a_typed_side_stands_and_the_other_follows_the_picture() {
        let (uw, uh, dpi) = (6048usize, 4032usize, 300.0);
        let wide = sheet_for_side(uw, uh, dpi, 30.0, SheetSide::Width).unwrap();
        let (bw, bh) = px(wide, dpi);
        assert_eq!(bw, (30.0 / 2.54 * 300.0_f64).round() as usize);
        assert_eq!(bh, (bw as f64 * 4032.0 / 6048.0).round() as usize);
        // The centimetres the file then shows round to the typed figure.
        assert!(((bw as f64 / dpi * 2.54) - 30.0).abs() < 0.01);
        let tall = sheet_for_side(uw, uh, dpi, 30.0, SheetSide::Height).unwrap();
        let (bw, bh) = px(tall, dpi);
        assert_eq!(bh, (30.0 / 2.54 * 300.0_f64).round() as usize);
        assert_eq!(bw, (bh as f64 * 6048.0 / 4032.0).round() as usize);
        // A portrait picture gets a portrait sheet.
        let portrait = sheet_for_side(uh, uw, dpi, 30.0, SheetSide::Width).unwrap();
        let (bw, bh) = px(portrait, dpi);
        assert!(bh > bw);
        // Nothing to type against.
        assert_eq!(sheet_for_side(0, 0, dpi, 30.0, SheetSide::Width), None);
        assert_eq!(sheet_for_side(uw, uh, 0.0, 30.0, SheetSide::Width), None);
    }

    /// A new crop keeps the sheet's long side and takes the crop's shape,
    /// the long side where the picture's long side is.
    #[test]
    fn the_sheet_follows_the_crop_by_its_long_side() {
        let dpi = 300.0;
        let sheet = sheet_for_side(6048, 4032, dpi, 40.0, SheetSide::Width).unwrap();
        let (long, _) = px(sheet, dpi);
        // A square crop: both sides the long side.
        assert_eq!(px(sheet_following(sheet, 3000, 3000, dpi).unwrap(), dpi), (long, long));
        // A portrait crop: the long side moves to the height.
        let (bw, bh) = px(sheet_following(sheet, 3000, 4000, dpi).unwrap(), dpi);
        assert_eq!(bh, long);
        assert_eq!(bw, (long as f64 * 3000.0 / 4000.0).round() as usize);
        // A landscape crop keeps it on the width.
        let (bw, bh) = px(sheet_following(sheet, 4000, 3000, dpi).unwrap(), dpi);
        assert_eq!(bw, long);
        assert_eq!(bh, (long as f64 * 3000.0 / 4000.0).round() as usize);
        assert_eq!(sheet_following(sheet, 0, 3000, dpi), None);
    }

    /// A free sheet is the paper as typed, each side to the pixel,
    /// whatever the picture's shape. The print turns it the picture's
    /// way, takes the rings from inside it and centres the picture, with
    /// paper left over on two sides; the field left alone, which shows
    /// the file's centimetres, is the same pixels typed again.
    #[test]
    fn a_free_sheet_is_the_paper_as_typed() {
        let dpi = 300.0;
        let sheet = sheet_as_typed([30.0, 40.0], dpi).unwrap();
        assert_eq!(px(sheet, dpi), (3543, 4724));
        // A 3:2 landscape picture on it, with a centimetre of border.
        let recipe = Recipe { size: Some(sheet), dpi, border_mm: 10.0, ..Recipe::on_paper() };
        let lay = layout(6000, 4000, 1, &PrintParams { recipe, ..Default::default() });
        assert_eq!((lay.out_w, lay.out_h), (4724, 3543));
        assert_eq!((lay.image_w, lay.image_h), (4724 - 2 * 118, 2992));
        assert_eq!((lay.picture_x, lay.picture_y), (118, (3543 - 2992) / 2));
        let shown = [lay.out_w as f64 / dpi * 2.54, lay.out_h as f64 / dpi * 2.54];
        assert_eq!(px(sheet_as_typed(shown, dpi).unwrap(), dpi), (4724, 3543));
        // The sheet's own shape is kept where one side follows the picture
        // it is not: 30 cm wide gives 20 cm, not 40.
        let followed = sheet_for_side(6000, 4000, dpi, 30.0, SheetSide::Height).unwrap();
        assert_eq!(px(followed, dpi), (5315, 3543));
        assert_eq!(sheet_as_typed([30.0, 40.0], 0.0), None);
    }

    /// The trim is named when the black edge is the outermost ring: with
    /// a white border outside it, or without a black edge, there is
    /// nothing to say.
    #[test]
    fn the_trim_is_named_when_the_black_edge_is_at_the_sheets_edge() {
        assert!(black_edge_is_trimmed(0, 30));
        assert!(!black_edge_is_trimmed(118, 30));
        assert!(!black_edge_is_trimmed(118, 0));
        assert!(!black_edge_is_trimmed(0, 0));
    }

    /// With the px ruler a dpi change keeps the pixels: the sheet's and the
    /// rings', the latter through the recipe's own rounding.
    #[test]
    fn the_px_ruler_keeps_the_pixels_when_the_dpi_moves() {
        let sheet = sheet_for_side(6048, 4032, 300.0, 30.0, SheetSide::Width).unwrap();
        let before = px(sheet, 300.0);
        for dpi in [36.0, 72.0, 240.0, 360.0, 1200.0] {
            assert_eq!(px(sheet_keeping_pixels(sheet, 300.0, dpi), dpi), before, "{dpi}");
            for ring in [0usize, 1, 59, 207, 1181] {
                let r = Recipe { dpi, border_mm: mm_of_pixels(ring, dpi), ..Recipe::on_paper() };
                assert_eq!(r.border_px(), ring, "{ring} px at {dpi}");
            }
        }
    }

    /// Shown = held × factor; typed ÷ factor is held again, so a value
    /// shown in any unit comes back as it was, to the pixel for px.
    #[test]
    fn a_length_round_trips_through_every_ruler() {
        let dpi = 300.0;
        for (base, held) in [(Base::Cm, 30.0), (Base::Cm, 29.997), (Base::Mm, 5.0), (Base::Mm, 17.526)] {
            for ruler in Ruler::ALL {
                let k = ruler_factor(ruler, base, dpi);
                let shown = held * k;
                assert!((shown / k - held).abs() < 1e-9, "{ruler:?} {base:?}: {held} -> {shown}");
            }
        }
        // The factors themselves: centimetres to inches, to pixels; the
        // same for millimetres.
        assert_eq!(ruler_factor(Ruler::Metric, Base::Cm, dpi), 1.0);
        assert!((ruler_factor(Ruler::Imperial, Base::Cm, dpi) - 1.0 / 2.54).abs() < 1e-12);
        assert!((ruler_factor(Ruler::Pixels, Base::Cm, dpi) - 300.0 / 2.54).abs() < 1e-12);
        assert!((ruler_factor(Ruler::Imperial, Base::Mm, dpi) - 1.0 / 25.4).abs() < 1e-12);
        assert!((ruler_factor(Ruler::Pixels, Base::Mm, dpi) - 300.0 / 25.4).abs() < 1e-12);
        // 30 cm at 300 dpi shows as 3543 px and 11.81 in.
        assert_eq!((30.0 * ruler_factor(Ruler::Pixels, Base::Cm, dpi)).round(), 3543.0);
        assert!(((30.0 * ruler_factor(Ruler::Imperial, Base::Cm, dpi)) - 11.811).abs() < 1e-3);
        // A dpi under 1 does not make a factor of 0.
        assert!(ruler_factor(Ruler::Pixels, Base::Cm, 0.0) > 0.0);
    }
}

#[cfg(test)]
mod crop_drag_tests {
    use super::{
        baseline_after_open, dress_to_hold, histograms_of_the_picture, hit_crop, moved_crop, must_make_room,
        one_bayer_demosaic, open_step, opened_is_fresh, opening_memory, peak_held_after_redevelopment,
        peak_rearm_after_reset, picture_terms, recipe_for_window, recipe_needs_saving,
        released_after_failure, stage_black_px, tile_must_wait, CropHit, OpenStep, PaperFormat, Released,
        Rings, StageDress,
    };
    use crate::edit::Edit;
    use crate::worker::{develop_memory_of_size, memory_fits, MEMORY_HEADROOM};
    use mimizan_core::recipe::{CropCorner, CropRect, Develop, Recipe};
    use std::path::Path;

    #[test]
    fn black_alone_paints_the_whole_margin() {
        // 196 asked, margins 196 and 244: the long side is painted to the sheet.
        assert_eq!(stage_black_px(0, 196, 196, 244), 244);
        let rings = Rings { black_tex: 244.0, frame_x_tex: 196.0, frame_y_tex: 244.0, ..Rings::default() };
        assert_eq!(rings.black_shown(), egui::Vec2::new(196.0, 244.0));
        // Inside a white border the asked ring stays, and the strip beyond it is paper.
        assert_eq!(stage_black_px(207, 196, 403, 451), 196);
    }

    #[test]
    fn the_rings_on_the_stage_stay_with_its_picture() {
        // The picture on the stage has no border; the file taking the edit
        // has one. Until that file's picture lands, the stage keeps its own
        // (empty) rings: the new border must not dress the old pixels.
        let none = StageDress { rings: Rings::default(), cross: Some([0.3, 0.7]) };
        let wide = StageDress {
            rings: Rings { frame_x_tex: 118.8, frame_y_tex: 118.8, ..Rings::default() },
            cross: Some([0.5, 0.5]),
        };
        assert_eq!(dress_to_hold(None, true, || none), Some(none));
        // An empty stage has nothing to hold.
        assert_eq!(dress_to_hold(None, false, || wide), None);
        // A third file opened before the second's picture lands: the stage
        // still shows the first, so the first's dress stays held.
        assert_eq!(dress_to_hold(Some(none), true, || wide), Some(none));
    }

    #[test]
    fn the_session_goes_when_the_next_development_would_not_fit() {
        // A 24 MP development, about 1.0 GB: with 1 GB free the picture on
        // the stage goes first; with 6 GB free it stays; a machine that
        // cannot say keeps everything.
        let need = mimizan_core::pipeline::develop_memory(
            6048,
            4032,
            mimizan_core::decode::SensorKind::Bayer(mimizan_core::cfa::BayerPhase::RGGB),
        );
        assert!(must_make_room(need, 1_000_000_000));
        assert!(!must_make_room(need, 6_000_000_000));
        assert!(!must_make_room(need, 0));
        // The same rule the worker refuses by, from the same figure.
        assert_eq!(must_make_room(need, 1_000_000_000), !memory_fits(need, 1_000_000_000));
        assert!(memory_fits(1_000, (1_000.0 * MEMORY_HEADROOM) as u64 + 1));
        assert!(!memory_fits(1_000, (1_000.0 * MEMORY_HEADROOM) as u64 - 1));
    }

    #[test]
    fn the_room_is_measured_for_the_file_that_opens() {
        // The folder listing knows the next file is 61 MP: that is the need, not the
        // 24 MP picture on the stage. Without the listing's size the session's
        // own stands in; without either there is nothing to go by.
        let small = develop_memory_of_size(6048, 4032);
        let big = opening_memory(Some((9504, 6336, false)), Some(small), false, false, false, false).unwrap();
        assert!(big > small * 2, "{big} vs {small}");
        // An X-Trans file of the same pixels is the conversion, which
        // holds about four times a Bayer development. Markesteijn is the
        // other reading and holds far less. A Bayer demosaic holds the
        // three-channel development, and no DNG. LMMSE and DHT hold their
        // working planes on top of that.
        let writing =
            opening_memory(Some((6048, 4032, true)), Some(small), false, false, false, false).unwrap();
        assert!(writing > small * 3, "{writing} vs {small}");
        let markesteijn =
            opening_memory(Some((6048, 4032, true)), Some(small), false, false, false, true).unwrap();
        let amaze =
            opening_memory(Some((6048, 4032, false)), Some(small), true, false, false, false).unwrap();
        assert!(amaze > small, "{amaze} vs {small}");
        assert!(amaze < writing, "{amaze} vs {writing}");
        let lmmse = opening_memory(Some((6048, 4032, false)), Some(small), true, true, false, false).unwrap();
        let dht = opening_memory(Some((6048, 4032, false)), Some(small), true, false, true, false).unwrap();
        #[cfg(feature = "ports")]
        {
            assert!(markesteijn < writing, "{markesteijn} vs {writing}");
            assert!(lmmse > amaze, "{lmmse} vs {amaze}");
            assert!(dht > amaze, "{dht} vs {amaze}");
        }
        // A store package has the one X-Trans reading, and no demosaic
        // whose working planes would count.
        #[cfg(not(feature = "ports"))]
        {
            assert_eq!(markesteijn, writing);
            assert_eq!(lmmse, amaze);
            assert_eq!(dht, amaze);
        }
        assert_eq!(opening_memory(None, Some(small), false, false, false, false), Some(small));
        assert_eq!(opening_memory(None, None, true, true, true, false), None);
        assert_eq!(one_bayer_demosaic(true, true, true, true, true), (true, false, false, false, false));
        assert_eq!(one_bayer_demosaic(false, true, true, true, true), (false, true, false, false, false));
        assert_eq!(one_bayer_demosaic(false, false, true, true, true), (false, false, true, false, false));
        assert_eq!(one_bayer_demosaic(false, false, false, true, true), (false, false, false, true, false));
        assert_eq!(one_bayer_demosaic(false, false, false, false, true), (false, false, false, false, true));
        assert_eq!(one_bayer_demosaic(true, false, false, false, false), (true, false, false, false, false));
        assert_eq!(
            one_bayer_demosaic(false, false, false, false, false),
            (false, false, false, false, false)
        );
    }

    /// A re-development the machine cannot hold takes the picture with
    /// it: the session was let go to make room. The edit is still that
    /// file's, with whatever was not saved, so the file stays its file:
    /// the question on leaving finds the recipe's name, and opening the
    /// file again brings the picture back under the same edit.
    #[test]
    fn a_failed_development_leaves_the_edit_its_file() {
        let a = Path::new("a.nef");
        let b = Path::new("b.nef");
        let let_go =
            || Some(Released { path: a.to_path_buf(), develop: Some(Develop::default()), mono: false });
        // Its own job failed: a re-development, or its open sent again.
        assert_eq!(released_after_failure(let_go(), Some(a)), let_go());
        // Another file's open failed: the question was answered before.
        assert_eq!(released_after_failure(let_go(), Some(b)), None);
        assert_eq!(released_after_failure(let_go(), None), None);
        assert_eq!(released_after_failure(None, Some(a)), None);
    }

    #[test]
    fn opening_asks_for_the_recipe_unless_the_file_is_the_edits() {
        let a = Path::new("a.nef");
        let b = Path::new("b.nef");
        // On the stage already.
        assert_eq!(open_step(Some(a), None, a, true), OpenStep::Stay);
        // Another file: the question when the recipe is not saved.
        assert_eq!(open_step(Some(a), None, b, true), OpenStep::Ask);
        assert_eq!(open_step(Some(a), None, b, false), OpenStep::Open);
        assert_eq!(open_step(None, None, b, false), OpenStep::Open);
        // The file whose picture was lost comes back to its edit: there
        // is nothing to ask, the recipe goes nowhere.
        assert_eq!(open_step(None, Some(a), a, true), OpenStep::Open);
        assert_eq!(open_step(None, Some(a), b, true), OpenStep::Ask);
    }

    /// Developed again (another white balance, another mask) the file has
    /// new pixels and is measured again. The radius and the amount the
    /// first measurement put in the fields are the measurement's, and
    /// follow the new one; what the user set stays.
    #[test]
    fn a_redevelopment_measures_the_peak_again_for_fields_it_filled() {
        // (held, at the measured numbers)
        // The measurement filled the fields.
        assert!(!peak_held_after_redevelopment(false, true));
        // Still measuring when Apply was pressed.
        assert!(!peak_held_after_redevelopment(false, false));
        // The user moved a field, the recipe brought other numbers, or
        // the controls were reset to the defaults.
        assert!(peak_held_after_redevelopment(true, false));
        // Moved, then put back with the row's reset; or a recipe that was
        // saved with the measured numbers: the measurement's again.
        assert!(!peak_held_after_redevelopment(true, true));
    }

    /// A reset puts the tone, the crop, the angle, the burns, the place
    /// and the mix back. A measurement of the development before that is
    /// dropped and another armed. One that already reads the paper the
    /// reset leaves stays, so pressing reset again does not start a third.
    #[test]
    fn a_second_reset_does_not_start_another_measurement() {
        assert!(peak_rearm_after_reset(false, false));
        assert!(peak_rearm_after_reset(true, false));
        assert!(!peak_rearm_after_reset(true, true));
    }

    /// A recipe the window does not print as it is written, one from the
    /// command line with its unsharp mask and its neutral look, is
    /// changed by being opened: the print on screen and the export are
    /// not what the file beside the RAW says. That is said, and leaving
    /// the file asks whether to save the recipe as it is printed. A
    /// recipe the window wrote reads back as it is, and nothing is asked.
    #[test]
    fn a_recipe_the_window_changes_on_reading_is_unsaved() {
        use mimizan_core::mix::Weights;
        use mimizan_core::recipe::Sharpen;
        use mimizan_core::tone::Tone;
        let develop = Some(Develop::default());
        let opened = |on_disk: &Recipe| {
            let (taken, said) = recipe_for_window(on_disk.clone());
            let mut edit = Edit::new(Weights::default());
            edit.take_recipe(taken);
            let baseline = baseline_after_open(edit.recipe_for_file(develop), Some(on_disk));
            (edit, baseline, said)
        };

        let from_cli = Recipe { sharpen: Sharpen::Usm { amount: 0.8 }, ..Recipe::default() };
        assert!(matches!(from_cli.curve, Tone::Look(_)), "the command line's default is the neutral look");
        let (edit, baseline, said) = opened(&from_cli);
        assert_eq!(edit.recipe.sharpen, Sharpen::Off);
        assert_eq!(edit.recipe.curve, Tone::paper());
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(recipe_needs_saving(true, &edit.recipe_for_file(develop), &baseline));

        // One of the two is enough.
        let (edit, baseline, said) =
            opened(&Recipe { sharpen: Sharpen::Usm { amount: 0.8 }, ..Recipe::on_paper() });
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(recipe_needs_saving(true, &edit.recipe_for_file(develop), &baseline));

        // Saved from the window and opened again: the same recipe.
        let own = edit.recipe_for_file(develop);
        let (again, baseline, said) = opened(&own);
        assert!(said.is_empty(), "{said:?}");
        assert!(!recipe_needs_saving(true, &again.recipe_for_file(develop), &baseline));
        // Without a recipe beside the file there is nothing to compare with.
        assert_eq!(baseline_after_open(own.clone(), None), own);
    }

    #[test]
    fn a_development_is_fresh_when_it_is_another_file() {
        let a = Path::new("a.nef");
        let b = Path::new("b.nef");
        // The session held decides; the same file developed again is not fresh.
        assert!(!opened_is_fresh(Some(a), None, a));
        assert!(opened_is_fresh(Some(a), None, b));
        // Let go for room, the released file stands for the session.
        assert!(!opened_is_fresh(None, Some(a), a));
        assert!(opened_is_fresh(None, Some(a), b));
        // Nothing open: every file is fresh.
        assert!(opened_is_fresh(None, None, a));
    }

    #[test]
    fn grabbing_does_not_jump() {
        let origin = CropRect::inscribed(100, 100, 10, 8);
        let hits = [
            CropHit::Move,
            CropHit::Corner(CropCorner::Nw),
            CropHit::Corner(CropCorner::Ne),
            CropHit::Corner(CropCorner::Se),
            CropHit::Corner(CropCorner::Sw),
        ];
        for hit in hits {
            assert_eq!(moved_crop(origin, hit, 0, 0, 100, 100, Some((10, 8))), origin);
            assert_eq!(moved_crop(origin, hit, 0, 0, 100, 100, None), origin);
        }
    }

    #[test]
    fn the_frame_follows_the_pointer() {
        let origin = CropRect { x: 10, y: 12, w: 40, h: 32 };
        let next = moved_crop(origin, CropHit::Move, 5, -3, 100, 100, Some((10, 8)));
        assert_eq!(next, CropRect { x: 15, y: 9, w: 40, h: 32 });
    }

    #[test]
    fn inside_the_frame_moves_it_and_outside_pans() {
        let r = CropRect { x: 10, y: 20, w: 40, h: 30 };
        for free in [false, true] {
            assert_eq!(hit_crop(30.0, 35.0, r, 4.0, 3.0, free), Some(CropHit::Move));
            assert_eq!(hit_crop(0.0, 0.0, r, 4.0, 3.0, free), None);
            assert_eq!(hit_crop(10.0, 20.0, r, 4.0, 3.0, free), Some(CropHit::Corner(CropCorner::Nw)));
        }
        assert_eq!(hit_crop(8.0, 35.0, r, 4.0, 3.0, false), Some(CropHit::Move));
    }

    #[test]
    fn free_crop_moves_only_the_grabbed_sides_and_cannot_flip_or_escape() {
        let r = CropRect { x: 10, y: 20, w: 40, h: 30 };
        for (x, y, hit, expected) in [
            (8., 35., CropHit::Left, CropRect { x: 15, w: 35, ..r }),
            (50., 35., CropHit::Right, CropRect { w: 45, ..r }),
            (30., 21., CropHit::Top, CropRect { y: 17, h: 33, ..r }),
            (30., 50., CropHit::Bottom, CropRect { h: 27, ..r }),
            (50., 20., CropHit::Corner(CropCorner::Ne), CropRect { y: 17, w: 45, h: 33, ..r }),
        ] {
            assert_eq!(hit_crop(x, y, r, 4., 3., true), Some(hit));
            assert_eq!(moved_crop(r, hit, 5, -3, 100, 100, None), expected);
        }
        let hit = CropHit::Corner(CropCorner::Sw);
        assert_eq!(moved_crop(r, hit, -120, 110, 100, 100, None), CropRect { x: 0, y: 20, w: 50, h: 80 });
        assert_eq!(moved_crop(r, hit, 120, -110, 100, 100, None), CropRect { x: 42, y: 20, w: 8, h: 8 });
    }

    #[test]
    fn film_645_is_four_by_three_and_unmatched_recipes_reopen_free() {
        let f = PaperFormat::Film645;
        assert_eq!(f.frame(6000, 4000, false), (4, 3));
        assert_eq!(f.frame(4000, 6000, false), (3, 4));
        assert_eq!(f.frame(4000, 6000, true), (4, 3));
        assert_eq!(PaperFormat::match_window(6000, 4000, 4000, 3000, PaperFormat::Image), (f, false));
        assert_eq!(PaperFormat::match_window(6000, 4000, 4100, 3000, f), (PaperFormat::Free, false));
    }

    #[test]
    fn a_corner_follows_the_movement() {
        let origin = CropRect::inscribed(100, 100, 10, 8);
        let next = moved_crop(origin, CropHit::Corner(CropCorner::Se), -20, -16, 100, 100, Some((10, 8)));
        assert_eq!(next.x, origin.x);
        assert_eq!(next.y, origin.y);
        assert_eq!(next.w, origin.w - 20);
        assert_eq!(next.h, origin.h - 16);
    }

    #[test]
    fn turning_the_ratio_stands_it_the_other_way() {
        assert_eq!(PaperFormat::R4x5.frame(100, 80, false), (5, 4));
        assert_eq!(PaperFormat::R4x5.frame(100, 80, true), (4, 5));
        assert_eq!(PaperFormat::R4x5.frame(80, 100, false), (4, 5));
        assert_eq!(PaperFormat::R4x5.frame(80, 100, true), (5, 4));
        assert_eq!(PaperFormat::Square.frame(100, 80, true), (1, 1));
    }

    #[test]
    fn the_closed_box_names_the_side_that_is_framed() {
        assert_eq!(PaperFormat::R8x10.framed(false), "8×10");
        assert_eq!(PaperFormat::R8x10.framed(true), "10×8");
        assert_eq!(PaperFormat::R20x24.framed(true), "24×20");
        assert_eq!(PaperFormat::Square.framed(false), "1:1");
        assert_eq!(PaperFormat::Square.framed(true), "1:1");
    }

    #[test]
    fn the_picture_row_is_read_from_its_pixels() {
        assert_eq!(picture_terms(6048, 4024), (3, 2));
        assert_eq!(picture_terms(4024, 6048), (2, 3));
        assert_eq!(picture_terms(100, 80), (5, 4));
        assert_eq!(PaperFormat::Image.frame(6048, 4024, false), (6048, 4024));
        assert_eq!(PaperFormat::Image.frame(6048, 4024, true), (4024, 6048));
        assert_eq!(
            PaperFormat::match_window(6048, 4024, 6048, 4024, PaperFormat::R8x10),
            (PaperFormat::Image, false)
        );
        assert_eq!(
            PaperFormat::match_window(100, 80, 50, 40, PaperFormat::Square),
            (PaperFormat::R4x5, false)
        );
    }

    /// A window of the picture's own shape, a pixel off after rounding,
    /// is still the picture's format and not the square.
    #[test]
    fn a_window_of_the_pictures_shape_is_the_picture_not_the_square() {
        let now = PaperFormat::R8x10;
        let (format, turned) = PaperFormat::match_window(6048, 4024, 3025, 2012, now);
        assert_eq!((format, turned), (PaperFormat::Image, false));
        let (format, turned) = PaperFormat::match_window(6048, 4024, 2012, 3025, now);
        assert_eq!((format, turned), (PaperFormat::Image, true));
        // A square is a square, and 5×7 is 5×7 on a picture of any size.
        assert_eq!(PaperFormat::match_window(6048, 4024, 2000, 2001, now).0, PaperFormat::Square);
        assert_eq!(PaperFormat::match_window(6048, 4024, 2800, 2001, now), (PaperFormat::R5x7, false));
        assert_eq!(PaperFormat::match_window(60480, 40240, 28000, 20010, now), (PaperFormat::R5x7, false));
    }

    /// 4×5, 8×10 and 16×20 are one shape. The window of an 8×10 is found
    /// as the 8×10 it was cut for, and with none of them chosen as the
    /// first of the three.
    #[test]
    fn formats_of_one_shape_keep_the_one_chosen() {
        for now in [PaperFormat::R4x5, PaperFormat::R8x10, PaperFormat::R16x20] {
            assert_eq!(PaperFormat::match_window(6048, 4024, 5030, 4024, now), (now, false));
            assert_eq!(PaperFormat::match_window(6048, 4024, 3219, 4024, now), (now, true));
        }
        assert_eq!(PaperFormat::match_window(6048, 4024, 5030, 4024, PaperFormat::R5x7).0, PaperFormat::R4x5);
        // A picture that is 5:4 itself: its whole is the picture, a part of
        // it the format chosen, and the picture when that was chosen.
        assert_eq!(PaperFormat::match_window(100, 80, 100, 80, PaperFormat::R8x10).0, PaperFormat::Image);
        assert_eq!(PaperFormat::match_window(100, 80, 50, 40, PaperFormat::R8x10).0, PaperFormat::R8x10);
        assert_eq!(PaperFormat::match_window(100, 80, 50, 40, PaperFormat::Image).0, PaperFormat::Image);
    }

    #[test]
    fn a_portrait_window_on_a_landscape_picture_remembers_the_turn() {
        let (format, turned) = PaperFormat::match_window(100, 80, 40, 50, PaperFormat::R4x5);
        assert_eq!((format, turned), (PaperFormat::R4x5, true));
        let (format, turned) = PaperFormat::match_window(100, 80, 50, 40, PaperFormat::R4x5);
        assert_eq!((format, turned), (PaperFormat::R4x5, false));
    }

    #[test]
    fn a_recipe_is_saved_only_when_it_differs_from_the_one_opened() {
        let opened = Recipe::on_paper();
        assert!(!recipe_needs_saving(false, &opened, &opened));
        assert!(!recipe_needs_saving(true, &opened, &opened));
        let mut changed = opened.clone();
        changed.place = 0.25;
        assert!(recipe_needs_saving(true, &changed, &opened));
        assert!(!recipe_needs_saving(true, &changed, &changed));
    }

    #[test]
    fn the_tile_waits_until_the_picture_shows_its_exposure() {
        assert!(tile_must_wait(true, false));
        assert!(!tile_must_wait(true, true));
        assert!(!tile_must_wait(false, false));
    }

    /// The capture waits until the histograms belong to the picture it
    /// shows. Nothing open, and a stroke being painted, do not wait.
    #[test]
    fn the_capture_waits_for_the_histograms_of_the_picture() {
        assert!(histograms_of_the_picture(false, 0, 0, false));
        assert!(histograms_of_the_picture(true, 0, 0, false));
        assert!(!histograms_of_the_picture(true, 3, 2, false));
        assert!(histograms_of_the_picture(true, 3, 3, false));
        assert!(histograms_of_the_picture(true, 4, 3, true));
    }
}

#[cfg(test)]
mod dock_tests {
    use super::{
        docks_cross, hold_magnification, opening_moved, pan_bounds, pan_limit, picture_is_fitted,
        place_docks, sheet_rect, DOCK_MIN_H, ENLARGER_MIN_W, PANEL_GAP, PANEL_W,
    };
    use egui::{Pos2, Rect, Vec2};

    fn area(w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))
    }

    fn apart(dock: Rect, other: Option<Rect>) {
        if let Some(other) = other {
            assert!(!docks_cross(dock, other), "{dock:?} crosses {other:?}");
        }
    }

    #[test]
    fn a_wide_window_keeps_all_three_apart() {
        let full = area(1200.0, 700.0);
        let d = place_docks(full, [true; 3], 190.0);
        let left = d.left.unwrap();
        let right = d.right.unwrap();
        let bottom = d.bottom.unwrap();
        assert!((left.left() - PANEL_GAP).abs() < 0.1);
        assert!((right.right() - (1200.0 - PANEL_GAP)).abs() < 0.1);
        assert_eq!(left.width(), PANEL_W);
        assert_eq!(right.width(), PANEL_W);
        apart(left, Some(right));
        apart(bottom, Some(left));
        apart(bottom, Some(right));
        assert!(bottom.width() >= ENLARGER_MIN_W && bottom.height() >= DOCK_MIN_H);
        apart(d.stage, Some(left));
        apart(d.stage, Some(right));
        apart(d.stage, Some(bottom));
    }

    #[test]
    fn a_narrow_window_drops_the_negative_and_keeps_print() {
        let full = area(500.0, 700.0);
        let d = place_docks(full, [true; 3], 190.0);
        assert!(d.left.is_none());
        let right = d.right.unwrap();
        assert!((right.right() - (500.0 - PANEL_GAP)).abs() < 0.1);
        assert!(right.left() >= full.left());
        if let Some(bottom) = d.bottom {
            apart(bottom, Some(right));
            assert!(bottom.right() <= right.left());
        }
        apart(d.stage, Some(right));
    }

    #[test]
    fn a_window_narrower_than_one_column_shows_no_column() {
        let d = place_docks(area(200.0, 700.0), [true; 3], 190.0);
        assert!(d.left.is_none() && d.right.is_none());
    }

    #[test]
    fn the_enlarger_yields_when_its_gap_cannot_hold_the_heading() {
        // Both columns fit (wider than 660). The gap between them is too
        // small for the enlarger's name and ×.
        let d = place_docks(area(700.0, 700.0), [true; 3], 190.0);
        assert!(d.left.is_some() && d.right.is_some());
        assert!(d.bottom.is_none());
        apart(d.left.unwrap(), d.right);
    }

    #[test]
    fn a_short_window_shows_no_dock() {
        let d = place_docks(area(1200.0, 40.0), [true; 3], 190.0);
        assert!(d.left.is_none() && d.right.is_none() && d.bottom.is_none());
    }

    #[test]
    fn room_brings_the_negative_back_without_a_new_click() {
        let open = [true; 3];
        assert!(place_docks(area(500.0, 700.0), open, 190.0).left.is_none());
        assert!(place_docks(area(1200.0, 700.0), open, 190.0).left.is_some());
    }

    #[test]
    fn a_zoomed_sheet_runs_past_the_opening() {
        let room = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
        let opening = Rect::from_min_max(Pos2::new(330.0, 0.0), Pos2::new(670.0, 560.0));
        assert!(picture_is_fitted(1.0));
        assert!(!picture_is_fitted(1.2));
        assert_eq!(pan_limit(opening.size(), opening.size()), Vec2::ZERO);
        let gap = Pos2::new(opening.left() - 6.0, opening.center().y);
        let fitted = sheet_rect(opening, Vec2::ZERO, opening.size());
        assert!(!fitted.contains(gap));
        let sheet = opening.size() * 2.0;
        let zoomed = sheet_rect(opening, Vec2::ZERO, sheet);
        assert!(room.intersect(zoomed).contains(gap));
        assert!(zoomed.contains(opening.center()));
        let limit = pan_limit(sheet, opening.size());
        let slid = sheet_rect(opening, Vec2::new(limit.x, 0.0), sheet);
        assert!((slid.left() - opening.left()).abs() < 0.01);
    }

    #[test]
    fn a_sheet_that_fits_the_room_stays_in_it() {
        // The opening sits high in the room (the enlarger lies below). A
        // 1:1 print taller than the opening, but not than the room, is not
        // cut off above the room: it covers the opening and keeps inside.
        let room = Rect::from_min_max(Pos2::new(0.0, 40.0), Pos2::new(1000.0, 540.0));
        let opening = Rect::from_min_max(Pos2::new(330.0, 40.0), Pos2::new(670.0, 360.0));
        let sheet = Vec2::new(300.0, 400.0);
        let (lo, hi) = pan_bounds(sheet, opening, room);
        // Narrower than the opening: centred on it.
        assert_eq!((lo.x, hi.x), (0.0, 0.0));
        let centred = sheet_rect(opening, Vec2::ZERO.clamp(lo, hi), sheet);
        assert!(centred.top() >= room.top() - 0.01, "{centred:?}");
        assert!(centred.bottom() <= room.bottom() + 0.01);
        // Every bound still covers the opening's height and keeps in the room.
        for pan in [lo, hi] {
            let r = sheet_rect(opening, pan, sheet);
            assert!(r.top() <= opening.top() && r.bottom() >= opening.bottom(), "{r:?} uncovers {opening:?}");
            assert!(room.contains_rect(r), "{r:?} leaves {room:?}");
        }
        // Taller than the room: the old rule, it runs past both edges.
        let tall = Vec2::new(300.0, 900.0);
        let (lo, hi) = pan_bounds(tall, opening, room);
        let limit = pan_limit(tall, opening.size());
        assert_eq!((lo.y, hi.y), (-limit.y, limit.y));
    }

    #[test]
    fn a_chosen_magnification_survives_a_new_opening() {
        let old = Rect::from_min_max(Pos2::new(100.0, 40.0), Pos2::new(700.0, 500.0));
        let shrunk = Rect::from_min_max(Pos2::new(100.0, 40.0), Pos2::new(500.0, 400.0));
        assert!(opening_moved(old, shrunk));
        assert!(!opening_moved(old, old));
        let (fitted, pan) =
            hold_magnification(1.0, Vec2::new(12.0, 4.0), 0.2, 0.1, old.center(), shrunk.center());
        assert!(picture_is_fitted(fitted));
        assert_eq!(pan, Vec2::new(12.0, 4.0));
        let (zoom, pan) = hold_magnification(4.0, Vec2::ZERO, 0.2, 0.1, old.center(), shrunk.center());
        assert!((0.2 * 4.0 - 0.1 * zoom).abs() < 1e-3);
        assert_eq!(pan, old.center() - shrunk.center());
        let (back, pan) = hold_magnification(1.5, Vec2::new(8.0, 8.0), 0.2, 0.5, old.center(), old.center());
        assert!(picture_is_fitted(back));
        assert_eq!(pan, Vec2::ZERO);
    }
}

#[cfg(test)]
mod crumb_tests {
    use super::crumb_is_open;
    use std::path::Path;

    #[test]
    fn a_sandbox_grant_stops_above_its_folder() {
        let root = Path::new("negatives");
        let above = Path::new("other");
        let here = Path::new("negatives");
        let below = Path::new("negatives").join("roll");
        assert!(!crumb_is_open(true, Some(root), above, false));
        assert!(crumb_is_open(true, Some(root), here, true));
        assert!(crumb_is_open(true, Some(root), &below, false));
        assert!(crumb_is_open(false, None, above, false));
        assert!(!crumb_is_open(true, None, above, false));
        assert!(crumb_is_open(true, None, here, true));
    }

    #[test]
    fn a_late_restore_leaves_a_folder_the_user_already_opened() {
        use super::{grant_covers, remembered_folder_applies};
        assert!(remembered_folder_applies(false, false));
        assert!(!remembered_folder_applies(true, false));
        assert!(!remembered_folder_applies(false, true));
        let root = Path::new("/roll/a");
        let inside = Path::new("/roll/a/night");
        let sibling = Path::new("/roll/ab");
        assert!(grant_covers(inside, root));
        assert!(grant_covers(root, root));
        assert!(!grant_covers(sibling, root));
    }

    #[test]
    fn the_open_picture_keeps_its_folder_until_it_closes() {
        use super::{beside_is_allowed, keep_grant_for_open_picture};
        assert!(keep_grant_for_open_picture(true, false));
        assert!(!keep_grant_for_open_picture(true, true));
        assert!(!keep_grant_for_open_picture(false, false));
        assert!(!keep_grant_for_open_picture(false, true));
        assert!(beside_is_allowed(true, false, true));
        assert!(beside_is_allowed(true, true, false));
        assert!(!beside_is_allowed(true, false, false));
        assert!(beside_is_allowed(false, false, false));
    }
}

#[cfg(test)]
mod straighten_tests {
    use super::{line_turn, scaled_draft};
    use egui::pos2;
    use mimizan_core::recipe::CropRect;
    use mimizan_core::straighten::frame_size;

    /// The draft follows the frame through a change of the straighten:
    /// the whole frame stays whole, a window keeps its share and its
    /// proportion, and nothing leaves the frame.
    #[test]
    fn the_draft_follows_the_frame() {
        let old = (6048u32, 4032u32);
        let (fw, fh) = frame_size(old.0 as usize, old.1 as usize, 3.0);
        let new = (fw as u32, fh as u32);
        assert!(new.0 < old.0 && new.1 < old.1);
        let whole = CropRect { x: 0, y: 0, w: old.0, h: old.1 };
        assert_eq!(scaled_draft(whole, old, new, new), CropRect { x: 0, y: 0, w: new.0, h: new.1 });
        // An 8×10 window in the picture's middle.
        let win = CropRect::inscribed(old.0, old.1, 10, 8);
        let moved = scaled_draft(win, old, new, (10, 8));
        assert!(moved.x + moved.w <= new.0 && moved.y + moved.h <= new.1);
        assert!((moved.w as f64 / moved.h as f64 - 1.25).abs() < 0.002);
        let share = moved.h as f64 / new.1 as f64;
        assert!((share - 1.0).abs() < 0.002, "the window filled the height before, {share}");
        // A small window in the top left keeps its place.
        let small = CropRect { x: 100, y: 100, w: 1000, h: 800 };
        let s = scaled_draft(small, old, new, (10, 8));
        let k = new.0 as f64 / old.0 as f64;
        assert!((s.x as f64 - 100.0 * k).abs() <= 2.0);
        assert!((s.w as f64 - 1000.0 * k).abs() <= 2.0);
        // And back to zero the whole frame is the whole negative again.
        let back = scaled_draft(scaled_draft(whole, old, new, new), new, old, old);
        assert_eq!(back, whole);
    }

    /// A line drawn turns the picture, and with that the mode is over. A
    /// press that hardly moved is no line: it turns nothing, and the mode
    /// stays for the line that was meant.
    #[test]
    fn a_line_turns_the_picture_and_a_slip_of_the_hand_does_not() {
        // A horizon that falls to the right by one in ten.
        let turn = line_turn([pos2(100.0, 200.0), pos2(400.0, 230.0)]).expect("a line");
        assert!((turn + 30.0f64.atan2(300.0).to_degrees()).abs() < 1e-4, "{turn}");
        // A wall that leans.
        let turn = line_turn([pos2(300.0, 100.0), pos2(310.0, 400.0)]).expect("a line");
        assert!(turn > 1.0 && turn < 3.0, "{turn}");
        assert_eq!(line_turn([pos2(100.0, 200.0), pos2(105.0, 203.0)]), None);
        assert_eq!(line_turn([pos2(100.0, 200.0), pos2(100.0, 200.0)]), None);
        assert!(line_turn([pos2(100.0, 200.0), pos2(108.0, 200.0)]).is_some());
    }
}

#[cfg(test)]
mod visible_tile_tests {
    use super::visible_tiles;

    /// The frames a viewport meets: none, the start, a shared edge, the
    /// middle, the end, and a viewport wider than the film.
    #[test]
    fn the_tiles_on_screen_are_the_ones_the_clip_meets() {
        assert_eq!(visible_tiles(0.0, 100.0, 0, 0.0, 300.0), 0..0);
        assert_eq!(visible_tiles(0.0, 100.0, 10, 0.0, 250.0), 0..3);
        // Tile 3 starts where the clip ends, and a shared edge counts.
        assert_eq!(visible_tiles(0.0, 100.0, 10, 0.0, 300.0), 0..4);
        assert_eq!(visible_tiles(-450.0, 100.0, 20, 0.0, 200.0), 4..7);
        // Tile 7 ends where the clip starts.
        assert_eq!(visible_tiles(-800.0, 100.0, 10, 0.0, 200.0), 7..10);
        assert_eq!(visible_tiles(0.0, 100.0, 3, -50.0, 1000.0), 0..3);
    }

    /// The same rule as `Rect::intersects` on the tile's own rectangle.
    #[test]
    fn the_range_matches_a_closed_edge_on_every_tile() {
        fn touches(origin: f32, tile_w: f32, k: usize, left: f32, right: f32) -> bool {
            let start = origin + k as f32 * tile_w;
            let end = start + tile_w;
            start <= right && left <= end
        }
        let cases = [
            (0.0_f32, 100.0, 10, 0.0, 300.0),
            (0.0, 100.0, 10, 0.0, 250.0),
            (-450.0, 100.0, 20, 0.0, 200.0),
            (-800.0, 100.0, 10, 0.0, 200.0),
            (0.0, 100.0, 3, -50.0, 1000.0),
            (12.5, 73.0, 40, -20.0, 500.0),
            (-1000.0, 150.0, 100, 0.0, 1400.0),
            (0.0, 41.0, 8, 2000.0, 2100.0),
            (3.0, 17.5, 30, -400.0, -10.0),
        ];
        for (origin, tile_w, n, left, right) in cases {
            let got: Vec<usize> = visible_tiles(origin, tile_w, n, left, right).collect();
            let brute: Vec<usize> = (0..n).filter(|k| touches(origin, tile_w, *k, left, right)).collect();
            assert_eq!(got, brute, "origin {origin} tile {tile_w} n {n} clip {left}..{right}");
        }
    }
}

#[cfg(test)]
mod thumb_list_tests {
    use super::thumbnail_list_due;
    use std::path::PathBuf;

    fn due(wanted: &[&str], last: &[&str], listing_unsent: bool) -> bool {
        let wanted: Vec<PathBuf> = wanted.iter().map(PathBuf::from).collect();
        let last: Vec<PathBuf> = last.iter().map(PathBuf::from).collect();
        thumbnail_list_due(wanted.iter().map(PathBuf::as_path), &last, listing_unsent)
    }

    /// An empty folder is a list. It is sent once, when its listing has
    /// not sent one, so the previous folder's files stop. The same empty
    /// list on the next frame is not sent again. A different path is sent
    /// whether or not the listing is new.
    #[test]
    fn an_empty_folder_sends_its_list_and_a_different_path_does_too() {
        assert!(!due(&[], &[], false), "both empty, and the list was already sent");
        assert!(due(&[], &[], true), "both empty, and the listing has not sent");
        assert!(due(&["a.nef"], &["b.nef"], false));
        assert!(due(&["a.nef"], &["b.nef"], true));
        assert!(due(&["b.nef", "a.nef"], &["a.nef", "b.nef"], false), "the order is the list");
        assert!(!due(&["a.nef"], &["a.nef"], false));
        assert!(due(&["a.nef"], &["a.nef"], true));
        assert!(due(&["a.nef"], &[], false));
        assert!(!due(&[], &[], false));
    }
}

#[cfg(test)]
mod settings_write_tests {
    use super::{settings_due, xtrans_due};

    /// The frames a kept brush is pulled back through, then the frame the
    /// pointer is up. One of them writes. A window that is not dirty never does.
    #[test]
    fn a_dirty_window_writes_on_the_frame_the_pointer_is_up() {
        assert!(!settings_due(false, false, false));
        assert!(!settings_due(false, false, true));
        let mut writes = 0;
        for pointer_down in [true, true, true] {
            if settings_due(false, true, pointer_down) {
                writes += 1;
            }
        }
        assert_eq!(writes, 0);
        assert!(settings_due(false, true, false));
    }

    /// Dragging the false-colour slider, then letting go. The frames the
    /// pointer is down do not demosaic. The frame it is up does, once.
    /// A demosaic already running holds the latest choice for one more.
    #[test]
    fn a_drag_demosaics_once_when_the_pointer_is_up() {
        let mut launches = 0;
        for (pending, pointer_down, busy) in [(true, true, false), (true, true, false), (true, true, false)] {
            if xtrans_due(pending, pointer_down, busy) {
                launches += 1;
            }
        }
        assert_eq!(launches, 0, "the frames of the drag");
        assert!(xtrans_due(true, false, false), "the frame the slider is released");
        assert!(!xtrans_due(true, false, true), "a demosaic is already running");
        assert!(xtrans_due(true, false, false), "that run has finished and the choice moved");
        assert!(!xtrans_due(false, false, false), "the choice has been written");
    }

    /// The file could not be read. The frame the pointer is up does not
    /// write, and neither does a frame while a button is down.
    #[test]
    fn an_unread_settings_file_is_not_written() {
        assert!(!settings_due(true, true, false));
        assert!(!settings_due(true, true, true));
        assert!(!settings_due(true, false, false));
    }
}

#[cfg(test)]
mod export_memory_tests {
    use super::grey_export_memory;
    use mimizan_core::print::{memory_estimate, PrintParams};
    use mimizan_core::recipe::Recipe;

    /// Native size, so the mixed plane is the whole of the difference.
    /// Without it the figure is the estimate. With it, one plane more.
    #[test]
    fn a_grey_export_without_a_mix_is_the_estimate_and_a_mix_adds_one_plane() {
        let params = PrintParams { recipe: Recipe::on_paper(), ..Default::default() };
        let (w, h) = (6000usize, 4000usize);
        let bare = memory_estimate(w, h, 1, &params);
        assert_eq!(grey_export_memory(w, h, &params, false), bare);
        assert_eq!(grey_export_memory(w, h, &params, true), bare + (w as u64) * (h as u64) * 8);
    }
}
