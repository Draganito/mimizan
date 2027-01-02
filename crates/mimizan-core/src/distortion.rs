//! Geometric lens distortion: coefficients from the RAW file, and the
//! lensfun database when the file carries none.
//!
//! The negative stays on the sensor grid. Preview, print and linear export
//! read the corrected picture through [`Profile::source`], which maps a
//! pixel of the corrected frame back onto the sensor. Only distortion is
//! corrected: no chromatic aberration, no vignetting.
//!
//! This product includes DNG technology under license by Adobe.

use crate::decode::RawFrame;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod file;
mod lensfun;

/// Where the coefficients came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Written into this file for this lens and this focal length.
    File,
    /// The lensfun database, another copy of the same lens name.
    Lensfun,
}

impl Source {
    /// The line under the Development switch.
    pub fn line(self) -> &'static str {
        match self {
            Source::File => "From this file",
            Source::Lensfun => "From the lens database",
        }
    }
}

/// One distortion profile of one frame, on the cropped negative the
/// pipeline writes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub source: Source,
    /// Lens name as the file or the database gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focal_mm: Option<f64>,
    /// Optical centre on the cropped negative, pixel units, origin at the
    /// top-left of pixel (0, 0). Pixel `i` is centred at `i + 0.5`.
    pub cx: f64,
    pub cy: f64,
    pub model: Model,
}

/// The radial map from the corrected radius to the sensor radius.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Model {
    /// DNG WarpRectilinear, and the vendor polynomials that share it.
    /// `r` is the distance from the centre divided by the distance to the
    /// farthest corner of the frame. Tangential terms stay for DNG files
    /// that carry them.
    Warp {
        kr: [f64; 4],
        #[serde(default)]
        kt: [f64; 2],
    },
    /// Lensfun PTLens: `Rd = Ru · (a Ru³ + b Ru² + c Ru + 1 − a − b − c)`.
    /// Radius 1 is half the shorter side.
    Ptlens { a: f64, b: f64, c: f64 },
    /// Lensfun poly3: `Rd = Ru · (1 − k1 + k1 Ru²)`.
    Poly3 { k1: f64 },
    /// Lensfun poly5: `Rd = Ru · (1 + k1 Ru² + k2 Ru⁴)`.
    Poly5 { k1: f64, k2: f64 },
    /// Knots of a spline: `(radius, scale)` with radius 1 at the corner
    /// (Sony, Fuji). `scale` multiplies the corrected radius to reach the
    /// sensor.
    Spline { knots: Vec<(f64, f64)> },
    /// Nikon Z: `r_src = r_out · (1 + k3 ρ² + k2 ρ⁴ + k1 ρ⁶) / (1 + q)`,
    /// `ρ` the radius divided by the half-diagonal of the frame.
    NikonZ { k1: f64, k2: f64, k3: f64, q: f64 },
    /// Panasonic: the stored polynomial maps the sensor radius to the
    /// corrected radius; sampling inverts it.
    Panasonic { scale: f64, a: f64, b: f64, c: f64 },
}

impl Profile {
    /// Sensor coordinates of the corrected pixel `(x, y)` on a `w×h` frame.
    /// Pixel centres, same units as [`Self::cx`].
    pub fn source(&self, x: f64, y: f64, w: usize, h: usize) -> (f64, f64) {
        let (dx, dy) = (x - self.cx, y - self.cy);
        match &self.model {
            Model::Warp { kr, kt } => warp_source(dx, dy, self.cx, self.cy, w, h, kr, kt),
            Model::Ptlens { a, b, c } => lensfun_source(dx, dy, self.cx, self.cy, w, h, |ru| {
                ru * (a * ru.powi(3) + b * ru * ru + c * ru + 1.0 - a - b - c)
            }),
            Model::Poly3 { k1 } => {
                lensfun_source(dx, dy, self.cx, self.cy, w, h, |ru| ru * (1.0 - k1 + k1 * ru * ru))
            }
            Model::Poly5 { k1, k2 } => lensfun_source(dx, dy, self.cx, self.cy, w, h, |ru| {
                ru * (1.0 + k1 * ru * ru + k2 * ru.powi(4))
            }),
            Model::Spline { knots } => spline_source(dx, dy, self.cx, self.cy, w, h, knots),
            Model::NikonZ { k1, k2, k3, q } => {
                nikon_source(dx, dy, self.cx, self.cy, w, h, *k1, *k2, *k3, *q)
            }
            Model::Panasonic { scale, a, b, c } => {
                panasonic_source(dx, dy, self.cx, self.cy, w, h, *scale, *a, *b, *c)
            }
        }
    }

    /// Inverse of [`Self::source`]: the corrected pixel that reads sensor
    /// `(u, v)`. Newton on the radial map; the centre stays.
    pub fn corrected(&self, u: f64, v: f64, w: usize, h: usize) -> (f64, f64) {
        let (dx, dy) = (u - self.cx, v - self.cy);
        let rd = (dx * dx + dy * dy).sqrt();
        if rd < 1e-12 {
            return (u, v);
        }
        let mut ru = rd;
        for _ in 0..12 {
            let (sx, sy) = self.source(self.cx + dx * ru / rd, self.cy + dy * ru / rd, w, h);
            let rs = ((sx - self.cx).powi(2) + (sy - self.cy).powi(2)).sqrt();
            let err = rs - rd;
            if err.abs() < 1e-8 {
                break;
            }
            let step = 0.5;
            let (sx2, sy2) =
                self.source(self.cx + dx * (ru + step) / rd, self.cy + dy * (ru + step) / rd, w, h);
            let rs2 = ((sx2 - self.cx).powi(2) + (sy2 - self.cy).powi(2)).sqrt();
            let deriv = (rs2 - rs) / step;
            if deriv.abs() < 1e-12 {
                break;
            }
            ru -= err / deriv;
            if !ru.is_finite() {
                ru = rd;
                break;
            }
        }
        (self.cx + dx * ru / rd, self.cy + dy * ru / rd)
    }

    /// Shift the optical centre from the full sensor onto the ingest crop.
    pub fn on_crop(mut self, crop_x: usize, crop_y: usize) -> Self {
        self.cx -= crop_x as f64;
        self.cy -= crop_y as f64;
        self
    }

    /// Sony and Fuji store a dest-to-source spline. The reference converter
    /// scales that spline so the strongest sample from the shorter side out
    /// to the corner stays on the frame. The same scale is applied here.
    /// Other models keep the coefficients as written.
    fn scaled_to_frame(mut self, w: usize, h: usize) -> Self {
        if self.source != Source::File {
            return self;
        }
        let Model::Spline { knots } = &mut self.model else { return self };
        if knots.is_empty() || w == 0 || h == 0 {
            return self;
        }
        let half_diag = 0.5 * ((w as f64).powi(2) + (h as f64).powi(2)).sqrt();
        let srr = 0.5 * (w.min(h) as f64) / half_diag.max(1e-9);
        let mut scale: f64 = 0.0;
        for i in 0..200 {
            let r = srr + (1.0 - srr) * (i as f64) / 199.0;
            scale = scale.max(spline_at(knots, r));
        }
        if scale.is_finite() && scale > 1e-6 && (scale - 1.0).abs() > 1e-9 {
            for knot in knots.iter_mut() {
                knot.0 *= scale;
                knot.1 /= scale;
            }
        }
        self
    }
}

fn farthest_corner(cx: f64, cy: f64, w: usize, h: usize) -> f64 {
    let xs = [0.0, w as f64];
    let ys = [0.0, h as f64];
    let mut m: f64 = 0.0;
    for x in xs {
        for y in ys {
            m = m.max(((x - cx).powi(2) + (y - cy).powi(2)).sqrt());
        }
    }
    m.max(1e-9)
}

#[allow(clippy::too_many_arguments)]
fn warp_source(
    dx: f64,
    dy: f64,
    cx: f64,
    cy: f64,
    w: usize,
    h: usize,
    kr: &[f64; 4],
    kt: &[f64; 2],
) -> (f64, f64) {
    let m = farthest_corner(cx, cy, w, h);
    let nx = dx / m;
    let ny = dy / m;
    let r2 = nx * nx + ny * ny;
    let f = kr[0] + kr[1] * r2 + kr[2] * r2 * r2 + kr[3] * r2 * r2 * r2;
    let dxt = kt[0] * (2.0 * nx * ny) + kt[1] * (r2 + 2.0 * nx * nx);
    let dyt = kt[1] * (2.0 * nx * ny) + kt[0] * (r2 + 2.0 * ny * ny);
    (cx + m * (f * nx + dxt), cy + m * (f * ny + dyt))
}

fn lensfun_source(
    dx: f64,
    dy: f64,
    cx: f64,
    cy: f64,
    w: usize,
    h: usize,
    rd_of: impl Fn(f64) -> f64,
) -> (f64, f64) {
    let half = 0.5 * (w.min(h) as f64).max(1.0);
    let ru = ((dx * dx + dy * dy).sqrt()) / half;
    if ru < 1e-15 {
        return (cx, cy);
    }
    let rd = rd_of(ru);
    let s = rd / ru;
    (cx + dx * s, cy + dy * s)
}

pub(crate) fn spline_at(knots: &[(f64, f64)], r: f64) -> f64 {
    if knots.is_empty() {
        return 1.0;
    }
    if r <= knots[0].0 {
        return knots[0].1;
    }
    for pair in knots.windows(2) {
        let (r0, s0) = pair[0];
        let (r1, s1) = pair[1];
        if r <= r1 {
            let t = if (r1 - r0).abs() < 1e-15 { 0.0 } else { (r - r0) / (r1 - r0) };
            return s0 + t * (s1 - s0);
        }
    }
    knots[knots.len() - 1].1
}

fn spline_source(dx: f64, dy: f64, cx: f64, cy: f64, w: usize, h: usize, knots: &[(f64, f64)]) -> (f64, f64) {
    let m = farthest_corner(cx, cy, w, h);
    let r = (dx * dx + dy * dy).sqrt() / m;
    let s = spline_at(knots, r);
    (cx + dx * s, cy + dy * s)
}

#[allow(clippy::too_many_arguments)]
fn nikon_source(
    dx: f64,
    dy: f64,
    cx: f64,
    cy: f64,
    w: usize,
    h: usize,
    k1: f64,
    k2: f64,
    k3: f64,
    q: f64,
) -> (f64, f64) {
    let half_diag = 0.5 * ((w as f64).powi(2) + (h as f64).powi(2)).sqrt();
    let r = (dx * dx + dy * dy).sqrt();
    let rho = r / half_diag.max(1e-9);
    let rho2 = rho * rho;
    let scale = (1.0 + k3 * rho2 + k2 * rho2 * rho2 + k1 * rho2 * rho2 * rho2) / (1.0 + q);
    (cx + dx * scale, cy + dy * scale)
}

fn panasonic_corrected_radius(rd: f64, scale: f64, a: f64, b: f64, c: f64) -> f64 {
    let r2 = rd * rd;
    scale * rd * (1.0 + a * r2 + b * r2 * r2 + c * r2 * r2 * r2)
}

#[allow(clippy::too_many_arguments)]
fn panasonic_source(
    dx: f64,
    dy: f64,
    cx: f64,
    cy: f64,
    w: usize,
    h: usize,
    scale: f64,
    a: f64,
    b: f64,
    c: f64,
) -> (f64, f64) {
    let m = farthest_corner(cx, cy, w, h);
    let ru = (dx * dx + dy * dy).sqrt() / m;
    if ru < 1e-15 {
        return (cx, cy);
    }
    // Invert Ru = f(Rd) by Newton.
    let mut rd = ru;
    for _ in 0..12 {
        let f = panasonic_corrected_radius(rd, scale, a, b, c);
        let err = f - ru;
        if err.abs() < 1e-10 {
            break;
        }
        let df = (panasonic_corrected_radius(rd + 1e-6, scale, a, b, c) - f) / 1e-6;
        if df.abs() < 1e-12 {
            break;
        }
        rd -= err / df;
    }
    let s = rd / ru;
    (cx + dx * s, cy + dy * s)
}

/// The profile of this file: coefficients in the RAW first, then lensfun.
/// `lensfun_dir` is the folder of XML files; a missing folder skips the
/// fallback. The profile sits on the ingest crop, the negative's own grid.
///
/// An X-Trans RAF is opened as the DNG beside it. That DNG carries the
/// picture, and the coefficients stay in the RAF. When the opened file
/// has none, the RAF of the same stem in the same folder is read.
pub fn profile_of(path: &Path, frame: &RawFrame, lensfun_dir: Option<&Path>) -> Option<Profile> {
    let crop = frame.crop;
    if let Some(p) = file_profile(path, frame) {
        return Some(p.on_crop(crop.x, crop.y).scaled_to_frame(crop.w, crop.h));
    }
    let dir = lensfun_dir.map(Path::to_path_buf).unwrap_or_else(|| crate::calib::program_dir("lensfun"));
    lensfun::from_database(&dir, frame).map(|p| p.on_crop(crop.x, crop.y))
}

fn file_profile(path: &Path, frame: &RawFrame) -> Option<Profile> {
    if let Some(p) = file::from_file_on(path, frame, frame.width, frame.height) {
        return Some(p);
    }
    let raf = raf_beside(path)?;
    file::from_file_on(&raf, frame, frame.width, frame.height)
}

/// The one RAF of this stem beside a DNG. Two RAFs, or none, leave the
/// DNG as it is.
fn raf_beside(path: &Path) -> Option<PathBuf> {
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("dng") {
        return None;
    }
    let stem = path.file_stem()?;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut found = None;
    for entry in std::fs::read_dir(dir).ok()? {
        let candidate = dir.join(entry.ok()?.file_name());
        if candidate.file_stem() != Some(stem) {
            continue;
        }
        let Some(ext) = candidate.extension().and_then(|e| e.to_str()) else { continue };
        if ext.eq_ignore_ascii_case("raf") && found.replace(candidate).is_some() {
            return None;
        }
    }
    found
}

/// Whether this recipe asks for the correction.
pub fn asked(recipe: &crate::recipe::Recipe) -> bool {
    recipe.develop.as_ref().is_some_and(|d| d.distortion)
}

/// Sensor coordinates of a print pixel, through crop, straighten,
/// orientation and the distortion. `upright_w×upright_h` is the oriented
/// negative; `sensor_w×sensor_h` is the plane as stored.
#[allow(clippy::too_many_arguments)]
pub fn print_to_sensor(
    profile: &Profile,
    orientation: u16,
    sensor_w: usize,
    sensor_h: usize,
    angle: f64,
    crop: Option<crate::recipe::CropRect>,
    dst_w: usize,
    dst_h: usize,
    x: f64,
    y: f64,
) -> (f64, f64) {
    let (uw, uh) = if matches!(orientation, 5..=8) { (sensor_h, sensor_w) } else { (sensor_w, sensor_h) };
    let map = crate::straighten::print_map(uw, uh, angle, crop, dst_w, dst_h);
    let (ux, uy) = map.apply(x, y);
    let (sx, sy) = crate::straighten::orient_map(orientation, sensor_w, sensor_h)
        .inverse()
        .unwrap_or(crate::straighten::Affine::IDENTITY)
        .apply(ux, uy);
    profile.source(sx, sy, sensor_w, sensor_h)
}

/// The sample a corrected print pixel reads. A straighten that lands
/// outside the sensor stays outside, so that corner stays empty. A
/// distortion that reads past the edge reads the edge, as the reference
/// converters do, and the picture keeps its frame.
#[allow(clippy::too_many_arguments)]
pub fn sample_to_sensor(
    profile: &Profile,
    orientation: u16,
    sensor_w: usize,
    sensor_h: usize,
    angle: f64,
    crop: Option<crate::recipe::CropRect>,
    dst_w: usize,
    dst_h: usize,
    x: f64,
    y: f64,
) -> (f64, f64) {
    let (uw, uh) = if matches!(orientation, 5..=8) { (sensor_h, sensor_w) } else { (sensor_w, sensor_h) };
    let map = crate::straighten::print_map(uw, uh, angle, crop, dst_w, dst_h);
    let (ux, uy) = map.apply(x, y);
    let (sx, sy) = crate::straighten::orient_map(orientation, sensor_w, sensor_h)
        .inverse()
        .unwrap_or(crate::straighten::Affine::IDENTITY)
        .apply(ux, uy);
    if sx < 0.0 || sy < 0.0 || sx > sensor_w as f64 || sy > sensor_h as f64 {
        return (sx, sy);
    }
    let (sx, sy) = profile.source(sx, sy, sensor_w, sensor_h);
    (sx.clamp(0.0, sensor_w as f64), sy.clamp(0.0, sensor_h as f64))
}

/// Upright coordinates of a sensor sample, the inverse of the distortion
/// then the orientation. Spots and burns live on the upright negative.
pub fn sensor_to_upright(
    profile: &Profile,
    orientation: u16,
    sensor_w: usize,
    sensor_h: usize,
    sx: f64,
    sy: f64,
) -> (f64, f64) {
    let (cx, cy) = profile.corrected(sx, sy, sensor_w, sensor_h);
    crate::straighten::orient_map(orientation, sensor_w, sensor_h).apply(cx, cy)
}

/// The profile stored in a negative's JSON description, if it has one.
pub fn profile_from_description(text: &str) -> Option<Profile> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    serde_json::from_value(v.get("distortion")?.clone()).ok()
}

/// The lensfun folder next to the program, or `None` when it is missing.
pub fn lensfun_dir() -> Option<PathBuf> {
    let dir = crate::calib::program_dir("lensfun");
    dir.is_dir().then_some(dir)
}

/// Build a profile on the full sensor, centre at the middle of `w×h`.
pub(crate) fn centred(
    source: Source,
    lens: Option<String>,
    focal_mm: Option<f64>,
    w: usize,
    h: usize,
    model: Model,
) -> Profile {
    Profile { source, lens, focal_mm, cx: w as f64 / 2.0, cy: h as f64 / 2.0, model }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_wh() -> (usize, usize) {
        (600, 400)
    }

    fn dummy_frame() -> crate::decode::RawFrame {
        crate::decode::RawFrame {
            make: String::new(),
            model: String::new(),
            clean_make: String::new(),
            clean_model: String::new(),
            width: 6000,
            height: 4000,
            bits: 14,
            kind: crate::decode::SensorKind::Mono,
            black_tile: [0.0; 4],
            white_rgb: [1.0; 3],
            crop: crate::decode::Rect { x: 0, y: 0, w: 6000, h: 4000 },
            orientation: 1,
            xyz_to_cam: None,
            illuminant: None,
            wb_as_shot: None,
            exposure: Default::default(),
            data: crate::decode::RawData::Integer(Vec::new()),
        }
    }

    #[test]
    fn identity_warp_leaves_the_centre_and_a_grid_line() {
        let (w, h) = frame_wh();
        let p =
            centred(Source::File, None, None, w, h, Model::Warp { kr: [1.0, 0.0, 0.0, 0.0], kt: [0.0, 0.0] });
        let (x, y) = p.source(300.5, 200.5, w, h);
        assert!((x - 300.5).abs() < 1e-12 && (y - 200.5).abs() < 1e-12);
        let (x, y) = p.source(10.5, 200.5, w, h);
        assert!((x - 10.5).abs() < 1e-12 && (y - 200.5).abs() < 1e-12);
    }

    #[test]
    fn poly3_moves_the_corner_and_keeps_the_centre() {
        let (w, h) = frame_wh();
        let p = centred(Source::Lensfun, None, Some(35.0), w, h, Model::Poly3 { k1: -0.05 });
        let (cx, cy) = p.source(p.cx, p.cy, w, h);
        assert!((cx - p.cx).abs() < 1e-12 && (cy - p.cy).abs() < 1e-12);
        let (sx, sy) = p.source(0.5, 0.5, w, h);
        assert!((sx - 0.5).abs() > 0.1 || (sy - 0.5).abs() > 0.1, "{sx},{sy}");
        // Inverse returns to the corrected pixel.
        let (ux, uy) = p.corrected(sx, sy, w, h);
        assert!((ux - 0.5).abs() < 1e-4 && (uy - 0.5).abs() < 1e-4, "{ux},{uy}");
    }

    #[test]
    fn ptlens_and_poly5_are_finite_at_the_corner() {
        let (w, h) = frame_wh();
        for model in [Model::Ptlens { a: 0.01, b: -0.03, c: 0.01 }, Model::Poly5 { k1: -0.02, k2: 0.005 }] {
            let p = centred(Source::Lensfun, None, None, w, h, model);
            let (sx, sy) = p.source(w as f64 - 0.5, h as f64 - 0.5, w, h);
            assert!(sx.is_finite() && sy.is_finite());
        }
    }

    #[test]
    fn nikon_zf_file_carries_radial_coefficients() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/NikonZF.nef");
        if !path.is_file() {
            return;
        }
        let frame = crate::decode::RawlerDecoder.decode(&path).expect("Z f");
        let p = file::from_file(&path, &frame).expect("Z f distortion in the file");
        assert_eq!(p.source, Source::File);
        match p.model {
            Model::NikonZ { k1, k2, k3, q } => {
                assert!((k1 + 0.00816).abs() < 1e-4, "{k1}");
                assert!((k2 - 0.00291).abs() < 1e-4, "{k2}");
                assert!((k3 - 0.01061).abs() < 1e-4, "{k3}");
                assert!(q.abs() < 0.05, "{q}");
            }
            other => panic!("expected Nikon Z, got {other:?}"),
        }
    }

    #[test]
    fn lensfun_finds_the_z_85() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lensfun");
        if !dir.is_dir() {
            return;
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/NikonZF.nef");
        if !path.is_file() {
            return;
        }
        let frame = crate::decode::RawlerDecoder.decode(&path).expect("Z f");
        let p = lensfun::from_database(&dir, &frame).expect("lensfun Z 85");
        assert_eq!(p.source, Source::Lensfun);
        assert!(matches!(p.model, Model::Ptlens { .. } | Model::Poly3 { .. } | Model::Poly5 { .. }));
    }

    #[test]
    fn file_wins_over_lensfun_on_the_zf() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lensfun");
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/NikonZF.nef");
        if !path.is_file() || !dir.is_dir() {
            return;
        }
        let frame = crate::decode::RawlerDecoder.decode(&path).expect("Z f");
        let p = profile_of(&path, &frame, Some(&dir)).expect("profile");
        assert_eq!(p.source, Source::File);
    }

    #[test]
    fn testdata_without_coefficients_stays_empty() {
        let testdata = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
        for path in [
            testdata.join("film-negatives/sw/clerian_DSCF7194.RAF"),
            testdata.join("film-negatives/sw/123sg_DSC04818.ARW"),
            testdata.join("MonoRef.dng"),
        ] {
            if !path.is_file() {
                continue;
            }
            assert!(file::from_file(&path, &dummy_frame()).is_none(), "{}", path.display());
        }
    }

    #[test]
    fn sony_fuji_and_panasonic_files_carry_splines_when_present() {
        let sony = Path::new("/home/dragan/Downloads/603e636acef7486fb1c557552cc392bc.arw");
        if sony.is_file() {
            let p = file::from_file(sony, &dummy_frame()).expect("Sony spline");
            assert!(matches!(p.model, Model::Spline { .. }));
        }
        let fuji = Path::new("/home/dragan/Downloads/20170525_0037TEST.RAF");
        if fuji.is_file() {
            let p = file::from_file(fuji, &dummy_frame()).expect("Fuji spline");
            assert!(matches!(p.model, Model::Spline { .. }));
        }
        let rw2 = Path::new("/home/dragan/Downloads/P1033119.RW2");
        if rw2.is_file() {
            let p = file::from_file(rw2, &dummy_frame()).expect("Panasonic");
            assert!(matches!(p.model, Model::Panasonic { .. }));
        }
    }

    #[test]
    fn d610_falls_back_to_lensfun() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lensfun");
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/film-negatives/farbe/latejunction_DSC2067.NEF");
        if !path.is_file() || !dir.is_dir() {
            return;
        }
        let frame = crate::decode::RawlerDecoder.decode(&path).expect("D610");
        assert!(file::from_file(&path, &frame).is_none(), "D610 has no embedded coefficients");
        let p = profile_of(&path, &frame, Some(&dir)).expect("lensfun fallback");
        assert_eq!(p.source, Source::Lensfun);
    }

    #[test]
    fn lensfun_finds_the_d850_105_14e() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lensfun");
        let path = Path::new("/home/dragan/Downloads/nikon_d850_01.nef");
        if !path.is_file() || !dir.is_dir() {
            return;
        }
        let frame = crate::decode::RawlerDecoder.decode(path).expect("D850");
        assert!(file::from_file(path, &frame).is_none(), "D850 has no embedded coefficients");
        let p = profile_of(path, &frame, Some(&dir)).expect("lensfun 105/1.4E");
        assert_eq!(p.source, Source::Lensfun);
        assert!(p.lens.as_deref().is_some_and(|n| n.contains("105mm f/1.4E")), "{:?}", p.lens);
        assert!(matches!(p.model, Model::Ptlens { .. } | Model::Poly3 { .. } | Model::Poly5 { .. }));
    }

    #[test]
    fn a_dng_reads_the_fuji_coefficients_of_the_raf_beside_it() {
        let raf = Path::new("/home/dragan/Downloads/20170525_0037TEST.RAF");
        if !raf.is_file() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("mimizan-raf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp");
        std::fs::copy(raf, dir.join("shot.raf")).expect("raf");
        std::fs::write(dir.join("shot.dng"), b"dng").expect("dng");
        let p = profile_of(&dir.join("shot.dng"), &dummy_frame(), None).expect("raf beside the dng");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(p.source, Source::File);
        assert!(matches!(p.model, Model::Spline { .. }));
        // The scaled spline keeps the corner sample on the dummy frame.
        let (sx, sy) = p.source(0.5, 0.5, 6000, 4000);
        assert!(sx.is_finite() && sy.is_finite(), "{sx},{sy}");
    }

    #[test]
    fn a_file_spline_is_scaled_so_the_strongest_outer_sample_stays_put() {
        let (w, h) = (6000usize, 4000usize);
        let mut p = centred(
            Source::File,
            None,
            None,
            w,
            h,
            Model::Spline { knots: vec![(0.0, 1.0), (0.5, 1.01), (1.0, 1.04)] },
        );
        p = p.scaled_to_frame(w, h);
        let Model::Spline { knots } = &p.model else { panic!("spline") };
        assert!((knots.last().unwrap().0 - 1.04).abs() < 1e-9, "knot radius follows the scale");
        let (sx, sy) = p.source(0.0, 0.0, w, h);
        assert!(sx > -2.0 && sy > -2.0, "scaled corner stays by the frame: {sx},{sy}");
        let raw = centred(
            Source::File,
            None,
            None,
            w,
            h,
            Model::Spline { knots: vec![(0.0, 1.0), (0.5, 1.01), (1.0, 1.04)] },
        );
        let (rx, ry) = raw.source(0.0, 0.0, w, h);
        assert!(rx < -50.0 && ry < -50.0, "unscaled corner reads past the frame: {rx},{ry}");
    }

    #[test]
    fn a_correction_that_reads_past_the_edge_stays_on_the_sensor() {
        let (w, h) = frame_wh();
        let p = centred(Source::File, None, None, w, h, Model::Poly3 { k1: 0.2 });
        let (sx, sy) = p.source(0.5, 0.5, w, h);
        assert!(sx < 0.0 || sy < 0.0, "the model reads past the corner: {sx},{sy}");
        let (cx, cy) = sample_to_sensor(&p, 1, w, h, 0.0, None, w, h, 0.5, 0.5);
        assert!((0.0..=w as f64).contains(&cx) && (0.0..=h as f64).contains(&cy), "{cx},{cy}");
        // A print coordinate whose straighten lands outside the sensor stays
        // outside, so that sample stays empty.
        let (ox, oy) = sample_to_sensor(&p, 1, w, h, 0.0, None, w, h, -2.0, 0.5);
        assert!(ox < 0.0 || oy < 0.0 || ox > w as f64 || oy > h as f64, "outside stays empty: {ox},{oy}");
    }
}
