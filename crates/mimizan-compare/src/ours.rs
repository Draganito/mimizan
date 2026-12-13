//! The left pane: the separation, this program's demosaics, and the
//! camera matrix both panes share.

use crate::algos::{Algo, Sensor};
use crate::frame::Place;
use crate::job::{run, Out, Running};
use crate::plate::{display_byte, encode_plate, project, read_plate_samples, write_display, Crop, PlateMeta};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

/// EXIF orientation, the same choice the negative uses: the raw IFD, and
/// the EXIF value when that IFD says the frame is not turned.
pub(crate) fn camera_orientation(path: &Path) -> u8 {
    mimizan_core::decode::raw_source(path).map_or(1, |source| orientation_of(&source))
}

pub(crate) fn orientation_of(source: &rawler::rawsource::RawSource) -> u8 {
    let Ok(decoder) = rawler::get_decoder(source) else {
        return 1;
    };
    let params = rawler::decoders::RawDecodeParams::default();
    let Ok(img) = decoder.raw_image(source, &params, true) else {
        return 1;
    };
    let exif = decoder.raw_metadata(source, &params).ok().and_then(|md| md.exif.orientation);
    use rawler::Orientation as O;
    match img.orientation {
        O::Normal | O::Unknown => exif.filter(|o| (1..=8).contains(o)).map(|o| o as u8).unwrap_or(1),
        O::HorizontalFlip => 2,
        O::Rotate180 => 3,
        O::VerticalFlip => 4,
        O::Transpose => 5,
        O::Rotate90 => 6,
        O::Transverse => 7,
        O::Rotate270 => 8,
    }
}

/// The plate already on disk is encoded again. `anew` develops it first.
pub(crate) fn show_mimizan(raw: &Path, work: &Path, file: &Path, anew: bool, out: &Out) -> Result<PlateMeta> {
    let negative = work.join("negative.tif");
    if anew || !negative.is_file() {
        return develop_mimizan(raw, work, file, out);
    }
    let (meta, gray) = read_plate_samples(&negative)?;
    write_display(file, meta.frame_w, meta.frame_h, &encode_plate(&gray, &meta))?;
    Ok(meta)
}

fn develop_mimizan(raw: &Path, work: &Path, file: &Path, out: &Out) -> Result<PlateMeta> {
    let bin = find_mimizan();
    let negative = work.join("negative.tif");
    let cameras = find_cameras(&bin);
    let mut cmd = Command::new(&bin);
    cmd.arg("--log")
        .arg("warn")
        .arg("negative")
        .arg(raw)
        .arg("-o")
        .arg(&negative)
        .arg("--plate")
        .arg("camera");
    if let Some(dir) = &cameras {
        cmd.arg("--cameras").arg(dir);
    }
    {
        let _running = Running::new(&out.tools);
        let ran = run(&mut cmd, "mimizan", "It belongs beside this program.", out);
        // The mask is for a print. This view reads the plate and nothing else.
        let _ = std::fs::remove_file(mimizan_core::print::sidecar_path(&negative));
        ran?;
    }
    let (meta, gray) = read_plate_samples(&negative)?;
    write_display(file, meta.frame_w, meta.frame_h, &encode_plate(&gray, &meta))?;
    Ok(meta)
}

pub(crate) fn read_plate(negative: &Path) -> Result<PlateMeta> {
    Ok(read_plate_samples(negative)?.0)
}

/// The negative's matrix, developed when the folder does not have it yet.
pub(crate) fn ensure_plate(raw: &Path, work: &Path, anew: bool, out: &Out) -> Result<PlateMeta> {
    let negative = work.join("negative.tif");
    if anew || !negative.is_file() {
        develop_mimizan(raw, work, &work.join("mimizan.tif"), out)
    } else {
        read_plate(&negative)
    }
}

pub(crate) fn sensor_of(path: &Path) -> Result<Sensor> {
    let img = load_image(path, Depth::Header)?;
    match &img.photometric {
        rawler::rawimage::RawPhotometricInterpretation::Cfa(cfg)
            if cfg.cfa.width == 6
                && cfg.cfa.height == 6
                && mimizan_lab_xtrans::xtrans::XTile::from_name(&cfg.cfa.name).is_some() =>
        {
            Ok(Sensor::Xtrans)
        }
        rawler::rawimage::RawPhotometricInterpretation::Cfa(cfg)
            if cfg.cfa.width == 2 && cfg.cfa.height == 2 =>
        {
            Ok(Sensor::Bayer)
        }
        _ => bail!("this file is neither a Bayer nor an X-Trans mosaic"),
    }
}

/// Whether the photosites are read. The mosaic and the matrix are there
/// either way; the photosites are the slow part, and a demosaic needs them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Depth {
    Header,
    Pixels,
}

pub(crate) fn load_image(path: &Path, depth: Depth) -> Result<rawler::RawImage> {
    let source = mimizan_core::decode::raw_source(path).context("cannot be read")?;
    let decoder = rawler::get_decoder(&source).context("not a raw file this program reads")?;
    decoder
        .raw_image(&source, &rawler::decoders::RawDecodeParams::default(), depth == Depth::Header)
        .context("cannot be decoded")
}

/// The matrix the separation uses, taken from the file the same way.
fn camera_rows(img: &rawler::RawImage) -> Result<[[f64; 3]; 3]> {
    use rawler::imgop::xyz::Illuminant as I;
    let from_flat = |m: &[f32]| -> Option<[[f64; 3]; 3]> {
        if m.len() < 9 || m.iter().take(9).all(|v| *v == 0.0) {
            return None;
        }
        let row = |i: usize| [f64::from(m[3 * i]), f64::from(m[3 * i + 1]), f64::from(m[3 * i + 2])];
        Some([row(0), row(1), row(2)])
    };
    let preferred = [I::D65, I::D55, I::Daylight, I::D50, I::D75, I::FineWeather, I::CloudyWeather];
    let found = preferred
        .iter()
        .find_map(|k| img.color_matrix.get(k).and_then(|m| from_flat(m)))
        .or_else(|| {
            let mut keys: Vec<_> = img.color_matrix.keys().collect();
            keys.sort_by_key(|k| **k as u16);
            keys.into_iter().find_map(|k| from_flat(&img.color_matrix[k]))
        })
        .or_else(|| {
            let m = img.xyz_to_cam;
            let nonzero = m.iter().take(3).flatten().any(|v| *v != 0.0);
            nonzero.then(|| {
                let row = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
                [row(0), row(1), row(2)]
            })
        })
        .context("the file has no colour matrix")?;
    mimizan_core::plate::PlateWeights::camera(&found, mimizan_core::plate::PlateSpace::Srgb)
        .map(|w| w.rows)
        .map_err(|e| anyhow::anyhow!("{e}"))
}

pub(crate) fn xtrans_meta(raw: &Path) -> Result<PlateMeta> {
    let head = load_image(raw, Depth::Header)?;
    match meta_of_xtrans(&head) {
        Ok(meta) => Ok(meta),
        Err(_) => meta_of_xtrans(&load_image(raw, Depth::Pixels)?),
    }
}

/// The matrix, and the frame both panes show: [`Place::shared`].
fn meta_of_xtrans(img: &rawler::RawImage) -> Result<PlateMeta> {
    mimizan_lab_xtrans::convert::frame_of(img).map_err(anyhow::Error::msg)?;
    let crop = Place::of(img).context("the file has no X-Trans frame")?.shared();
    Ok(PlateMeta { range: 1.0, rows: camera_rows(img)?, frame_w: crop.w, frame_h: crop.h, crop })
}

/// The pixels of `inner` out of a picture that covers `outer`, both in raw
/// pixels, three samples a pixel.
fn cut(data: &[u16], outer: Crop, inner: Crop) -> Result<Vec<u16>> {
    let inside = inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h;
    if !inside || data.len() != outer.w * outer.h * 3 {
        bail!(
            "the developed picture is {}×{} at {}, {} and does not hold the frame {}×{} at {}, {}",
            outer.w,
            outer.h,
            outer.x,
            outer.y,
            inner.w,
            inner.h,
            inner.x,
            inner.y
        );
    }
    let (left, top) = (inner.x - outer.x, inner.y - outer.y);
    if (left, top, inner.w, inner.h) == (0, 0, outer.w, outer.h) {
        return Ok(data.to_vec());
    }
    let mut out = Vec::with_capacity(inner.w * inner.h * 3);
    for y in 0..inner.h {
        let start = ((top + y) * outer.w + left) * 3;
        out.extend_from_slice(&data[start..start + inner.w * 3]);
    }
    Ok(out)
}

/// This program's AMaZE, RCD, LMMSE, DCB or DHT, then the same matrix the rivals take.
pub(crate) fn develop_bayer(raw: &Path, meta: &PlateMeta, file: &Path, algo: Algo, out: &Out) -> Result<()> {
    out.status(format!("Developing Mimizan's {}…", algo.label()));
    let src = mimizan_core::pipeline::decode(raw)?;
    let frame = match algo {
        Algo::Amaze => mimizan_cli::amaze::rgb_frame(&src).map(|o| o.frame).map_err(anyhow::Error::msg)?,
        Algo::Rcd => mimizan_cli::rcd::rgb_frame(&src).map(|o| o.frame).map_err(anyhow::Error::msg)?,
        Algo::Lmmse => mimizan_cli::lmmse::rgb_frame(&src).map(|o| o.frame).map_err(anyhow::Error::msg)?,
        Algo::Dcb => mimizan_cli::dcb::rgb_frame(&src).map(|o| o.frame).map_err(anyhow::Error::msg)?,
        Algo::Dht => mimizan_cli::dht::rgb_frame(&src).map(|o| o.frame).map_err(anyhow::Error::msg)?,
        Algo::Separation | Algo::Xtrans | Algo::Markesteijn3 | Algo::Markesteijn1 => {
            bail!("{} is not a Bayer demosaic", algo.label())
        }
    };
    let (width, height) = (frame.width, frame.height);
    let balance = frame.wb_as_shot.context("the demosaic states no white balance")?;
    let mimizan_core::decode::RawData::Integer(data) = frame.data else {
        bail!("the demosaic wrote no integer samples");
    };
    let rgb = encode_balanced(&data, width, height, balance, meta.rows);
    write_display(file, width, height, &rgb)
}

pub(crate) fn develop_xtrans(raw: &Path, meta: &PlateMeta, file: &Path, out: &Out) -> Result<()> {
    out.status("Developing the X-Trans demosaic…");
    let img = load_image(raw, Depth::Pixels)?;
    let dev = mimizan_lab_xtrans::convert::develop_watched(
        &img,
        &mimizan_lab_xtrans::convert::Settings { keep_highlights: true, card: false },
        &|s| out.status(s),
        &|share| {
            out.status(format!("separating luminance and colour, {:.0}%", share.clamp(0.0, 1.0) * 100.0));
        },
    )
    .map_err(anyhow::Error::msg)?;
    let whole = Crop { x: dev.frame.x, y: dev.frame.y, w: dev.frame.width, h: dev.frame.height };
    let data = cut(&dev.data, whole, meta.crop)?;
    let rgb = encode_balanced(&data, meta.crop.w, meta.crop.h, dev.balance, meta.rows);
    write_display(file, meta.crop.w, meta.crop.h, &rgb)
}

/// This program's Markesteijn, then the same matrix the RawTherapee picture takes.
/// False colour stays off: the profile on the right leaves that slider at 0.
pub(crate) fn develop_markesteijn(
    raw: &Path,
    meta: &PlateMeta,
    file: &Path,
    passes: u8,
    out: &Out,
) -> Result<()> {
    let name = if passes == mimizan_cli::markesteijn::PASS_MEDIUM { "1-pass" } else { "3-pass" };
    out.status(format!("Developing Mimizan's Markesteijn, {name}…"));
    let img = load_image(raw, Depth::Pixels)?;
    let plate = mimizan_cli::markesteijn::develop_image(&img, passes, 0).map_err(anyhow::Error::msg)?;
    let whole = Crop { x: plate.x, y: plate.y, w: plate.width, h: plate.height };
    let data = cut(&plate.data, whole, meta.crop)?;
    let rgb = encode_balanced(&data, meta.crop.w, meta.crop.h, plate.balance, meta.rows);
    write_display(file, meta.crop.w, meta.crop.h, &rgb)
}

/// Unbalanced camera channels, 0 at black and [`WHITE`](mimizan_lab_xtrans::convert::WHITE)
/// at white, times the balance, then the shared matrix and the sRGB curve.
fn encode_balanced(
    data: &[u16],
    width: usize,
    height: usize,
    balance: [f64; 3],
    rows: [[f64; 3]; 3],
) -> Vec<u8> {
    let white = f64::from(mimizan_lab_xtrans::convert::WHITE);
    let mut rgb = vec![0u8; width * height * 3];
    for (i, px) in data.as_chunks::<3>().0.iter().take(width * height).enumerate() {
        let cam = [0, 1, 2].map(|c| f64::from(px[c]) / white * balance[c]);
        let lin = project(cam, rows);
        let o = i * 3;
        rgb[o] = display_byte(lin[0]);
        rgb[o + 1] = display_byte(lin[1]);
        rgb[o + 2] = display_byte(lin[2]);
    }
    rgb
}

/// The command that develops the plate: `MIMIZAN`, the one that came
/// with this program, or the name on the path.
fn find_mimizan() -> PathBuf {
    if let Some(p) = std::env::var_os("MIMIZAN") {
        return PathBuf::from(p);
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| mimizan_beside(exe.parent()?))
        .unwrap_or_else(|| PathBuf::from("mimizan"))
}

/// The command that came with a loupe in `dir`: next to it, or inside the
/// app the Mac download puts next to it.
fn mimizan_beside(dir: &Path) -> Option<PathBuf> {
    [dir.to_path_buf(), dir.join("Mimizan Lab.app").join("Contents").join("MacOS")]
        .into_iter()
        .map(|dir| named(&dir, "mimizan"))
        .find(|p| p.is_file())
}

/// `stem` in `dir`, or `stem.exe` where the program is built that way.
fn named(dir: &Path, stem: &str) -> PathBuf {
    let path = dir.join(stem);
    if path.is_file() {
        return path;
    }
    let exe = dir.join(format!("{stem}.exe"));
    if exe.is_file() {
        return exe;
    }
    path
}

/// The camera files for the command at `bin`: `MIMIZAN_CAMERAS`, or the
/// folder installed with that command. A `cameras` folder of the user's,
/// in whatever folder the loupe was started from, is not the program's;
/// with it the same RAW would come out another picture. A command found
/// on the path looks for its own.
fn find_cameras(bin: &Path) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("MIMIZAN_CAMERAS").map(PathBuf::from).filter(|p| p.is_dir()) {
        return Some(dir);
    }
    let dir = bin.parent().filter(|dir| dir.is_absolute())?;
    mimizan_core::calib::beside_program(dir, std::ffi::OsStr::new("cameras"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch;

    /// The Mac download puts the loupe beside the app, and the command is
    /// inside the app.
    #[test]
    fn the_command_is_found_beside_the_loupe_and_inside_the_mac_app() {
        let dir = scratch("beside");
        assert_eq!(mimizan_beside(&dir), None);
        let inside = dir.join("Mimizan Lab.app").join("Contents").join("MacOS");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("mimizan"), b"").unwrap();
        assert_eq!(mimizan_beside(&dir), Some(inside.join("mimizan")));
        let resources = dir.join("Mimizan Lab.app").join("Contents").join("Resources").join("cameras");
        std::fs::create_dir_all(&resources).unwrap();
        let found = find_cameras(&inside.join("mimizan")).expect("the app's camera files");
        assert_eq!(found.canonicalize().unwrap(), resources.canonicalize().unwrap());
        std::fs::write(dir.join("mimizan"), b"").unwrap();
        assert_eq!(mimizan_beside(&dir), Some(dir.join("mimizan")), "next to it comes first");
        assert_eq!(find_cameras(Path::new("mimizan")), None, "a command on the path looks for its own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn balanced_camera_channels_take_the_matrix_once() {
        let white = mimizan_lab_xtrans::convert::WHITE;
        let rows = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let rgb = encode_balanced(&[white, 0, 0], 1, 1, [1.0, 1.0, 1.0], rows);
        assert_eq!(rgb, vec![255, 0, 0]);
        let doubled = encode_balanced(&[white / 2, 0, 0], 1, 1, [2.0, 1.0, 1.0], rows);
        assert_eq!(doubled[0], 255);
    }
}
