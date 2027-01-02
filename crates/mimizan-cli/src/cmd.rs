//! The production commands: `negative`, `print`, `info`, `dump`, and the
//! option parsers they share with the bench and calibration commands.

use crate::measure::{parse_list, parse_rect};
use anyhow::{bail, Context, Result};
use mimizan_core::calib::CameraFile;
use mimizan_core::cfa::BayerPhase;
use mimizan_core::decode::{RawlerDecoder, SensorKind};
use mimizan_core::dubois::Bands;
use mimizan_core::film::{Film, FilmBase, FilmKind};
use mimizan_core::icc::GrayTrc;
use mimizan_core::ingest::{ingest, IngestParams, WhiteBalance};
use mimizan_core::mix::{ColorFilter, WeightSpace, Weights};
use mimizan_core::pipeline::{self, NegativeParams};
use mimizan_core::plate::{PlateFilters, PlateParams, PlateSpace};
use mimizan_core::print::{sidecar_path, LAMP_LIMIT};
use mimizan_core::separate::{MaskMode, SeparateParams};
use mimizan_core::tiffout::{write_gray16, write_gray16_range, write_gray8, TiffMeta};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tracing::{info, warn};

/// Options of `mimizan negative`, already parsed by clap.
pub struct NegativeArgs {
    pub raw: PathBuf,
    pub out: PathBuf,
    pub cameras: PathBuf,
    pub camera: Option<PathBuf>,
    /// `None` is the recipe's mode, else the default.
    pub mask: Option<String>,
    /// `None` is the recipe's set of bands, else the default.
    pub bands: Option<String>,
    /// Take chroma at the noise floor out of the separation. `None` is
    /// the recipe's, else off.
    pub chroma_noise: Option<bool>,
    /// Correct lens distortion. `None` is the recipe's, else off.
    pub distortion: Option<bool>,
    /// Lensfun XML folder. `None` is the folder beside the program.
    pub lensfun: Option<PathBuf>,
    pub weights: Option<String>,
    pub weights_space: String,
    pub filter: Option<String>,
    /// `None` is the recipe's balance, else the default.
    pub wb: Option<String>,
    /// `Some` develops a photographed film negative of that kind. `None`
    /// is the recipe's, else no film.
    pub film: Option<String>,
    /// The clear film: `auto` or its level `r,g,b`. `None` is the
    /// recipe's, else `auto`.
    pub film_base: Option<String>,
    pub cutoff: f64,
    pub rounds: usize,
    pub repair_defects: bool,
    pub preview: Option<PathBuf>,
    pub preview_scale: usize,
    pub crop: Option<String>,
    /// `Some(filter set)` makes a three-colour plate.
    pub plate: Option<String>,
    pub plate_space: String,
    /// A recipe whose `develop`, `mix` and `plate` develop this negative,
    /// and whose `spots` are taken off it; the flags above override the
    /// first three.
    pub recipe: Option<PathBuf>,
    /// Write a linear DNG of the channels plate instead of the negative.
    pub dng: bool,
}

/// `camera`, `wratten`, `channels` or one of the looks.
pub fn parse_plate_filters(s: &str) -> Result<PlateFilters> {
    PlateFilters::parse(s).ok_or_else(|| {
        let names: Vec<&str> = PlateFilters::ALL.iter().map(|f| f.name()).collect();
        anyhow::anyhow!("unknown plate filters '{s}' ({})", names.join("|"))
    })
}

/// `adobe-rgb` or `srgb`.
pub fn parse_plate_space(s: &str) -> Result<PlateSpace> {
    PlateSpace::parse(s).ok_or_else(|| {
        let names: Vec<&str> = PlateSpace::ALL.iter().map(|f| f.name()).collect();
        anyhow::anyhow!("unknown plate space '{s}' ({})", names.join("|"))
    })
}

/// `"R,B"` lamp stops for a plate print, green fixed at zero.
pub fn parse_lamps(s: &str) -> Result<[f64; 3]> {
    let v = parse_list(s)?;
    if v.len() != 2 {
        bail!("--lamp wants two values R,B (stops; green is the reference)");
    }
    let lamps = [v[0], 0.0, v[1]];
    if lamps.iter().any(|l| !l.is_finite() || l.abs() > LAMP_LIMIT) {
        bail!("lamps must be within ±{LAMP_LIMIT} stops");
    }
    Ok(lamps)
}

/// `bw` or `colour`.
pub fn parse_film_kind(s: &str) -> Result<FilmKind> {
    FilmKind::parse(s).ok_or_else(|| anyhow::anyhow!("unknown film '{s}' (bw|colour)"))
}

/// `auto`, or the clear film's level `"r,g,b"` on the raw channels.
pub fn parse_film_base(s: &str) -> Result<FilmBase> {
    if s.eq_ignore_ascii_case("auto") {
        return Ok(FilmBase::Auto);
    }
    let v = parse_list(s).with_context(|| format!("film base '{s}' is not auto|r,g,b"))?;
    if v.len() != 3 {
        bail!("a film base needs three levels r,g,b, each a part of the channel's full scale");
    }
    Ok(FilmBase::Measured([v[0], v[1], v[2]]))
}

/// `"r,g,b"` mix weights, validated.
pub fn parse_weights(s: &str) -> Result<Weights> {
    let v = parse_list(s)?;
    if v.len() != 3 {
        bail!("weights need three values r,g,b");
    }
    let w = Weights { r: v[0], g: v[1], b: v[2] };
    w.validate()?;
    Ok(w)
}

/// `balanced` or `raw`.
pub fn parse_weight_space(s: &str) -> Result<WeightSpace> {
    match s.to_ascii_lowercase().as_str() {
        "balanced" | "bal" => Ok(WeightSpace::Balanced),
        "raw" | "sensor" => Ok(WeightSpace::Raw),
        other => bail!("unknown weight space '{other}' (balanced|raw)"),
    }
}

/// `as-shot`, `gray`, `none` or manual `"r,g,b"` multipliers.
pub fn parse_wb(s: &str) -> Result<WhiteBalance> {
    match s.to_ascii_lowercase().as_str() {
        "as-shot" | "asshot" | "camera" => Ok(WhiteBalance::AsShot),
        "gray" | "grey" | "gray-world" => Ok(WhiteBalance::GrayWorld),
        "none" | "off" => Ok(WhiteBalance::None),
        other => {
            let v = parse_list(other)
                .with_context(|| format!("white balance '{other}' is not as-shot|gray|none|r,g,b"))?;
            if v.len() != 3 || v.iter().any(|x| !(x.is_finite() && *x > 0.0)) {
                bail!("manual white balance needs three positive values r,g,b");
            }
            Ok(WhiteBalance::Manual([v[0], v[1], v[2]]))
        }
    }
}

/// `dubois`, `adaptive` or `off`.
pub fn parse_mask(s: &str) -> Result<MaskMode> {
    match s.to_ascii_lowercase().as_str() {
        "off" => Ok(MaskMode::Off),
        "adaptive" | "on" => Ok(MaskMode::Adaptive),
        "dubois" => Ok(MaskMode::Dubois),
        other => bail!("unknown mask mode '{other}' (dubois|adaptive|off)"),
    }
}

/// `default`. Older names (`pixel-sharp`, `compromise`, `open`) still
/// read, and they are this set.
pub fn parse_bands(s: &str) -> Result<Bands> {
    Bands::parse(s).ok_or_else(|| {
        let names: Vec<&str> = Bands::ALL.iter().map(|b| b.name()).collect();
        anyhow::anyhow!("unknown bands '{s}' ({})", names.join("|"))
    })
}

/// Tell the user when `--cutoff`, `--rounds` or `--bands` were given but
/// the chosen mask mode does not read them.
pub fn warn_inert_flags(p: &SeparateParams, cutoff: f64, rounds: usize) {
    let d = SeparateParams::default();
    if p.mask == MaskMode::Dubois && cutoff != d.cutoff {
        warn!("--cutoff has no effect with --mask dubois (--bands names its bands)");
    }
    if p.mask != MaskMode::Dubois && p.dubois != d.dubois {
        warn!("the bands are those of --mask dubois and have no effect with another mask");
    }
    if p.mask != MaskMode::Adaptive && rounds != d.rounds_max {
        warn!("--rounds has no effect without --mask adaptive");
    }
}

/// No file a command writes may be one it reads: the input is in memory
/// by the time the output is written, and the RAW would be gone under the
/// picture made from it. Asked before any work is done.
fn never_over_an_input(inputs: &[&Path], outputs: &[(&str, PathBuf)]) -> Result<()> {
    for (flag, out) in outputs {
        if let Some(input) = inputs.iter().find(|input| mimizan_core::outfile::same_file(input, out)) {
            bail!("{flag} {} is the input {}: it would be written over", out.display(), input.display());
        }
    }
    Ok(())
}

/// The files beside `--preview` that a command writes.
fn preview_outputs(preview: Option<&Path>, crop: bool) -> Vec<(&'static str, PathBuf)> {
    let Some(p) = preview else { return Vec::new() };
    let mut outputs = vec![("--preview", p.to_path_buf())];
    if crop {
        outputs.push(("the crop beside --preview", p.with_extension("crop.png")));
    }
    outputs
}

/// Past the machine's whole memory the separation ends in the OOM
/// killer, not in an error; below it, it is only slow.
fn separation_fits(w: usize, h: usize, need: u64) -> Result<()> {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    if sys.total_memory() > 0 && need > sys.total_memory() {
        bail!(
            "{}x{} would hold about {} while separating, this machine has {} in all",
            w,
            h,
            mimizan_core::print::memory_text(need),
            mimizan_core::print::memory_text(sys.total_memory())
        );
    }
    Ok(())
}

/// `mimizan negative`: RAW → linear 16-bit negative TIFF plus mask sidecar.
pub fn negative(a: &NegativeArgs) -> Result<()> {
    let mut inputs = vec![a.raw.as_path()];
    inputs.extend(a.recipe.as_deref());
    inputs.extend(a.camera.as_deref());
    let mut outputs = vec![("-o", a.out.clone())];
    if !a.dng {
        outputs.push(("the mask beside -o", sidecar_path(&a.out)));
    }
    outputs.extend(preview_outputs(a.preview.as_deref(), a.crop.is_some()));
    never_over_an_input(&inputs, &outputs)?;
    let t_all = Instant::now();
    let t = Instant::now();
    // The size is known before the pixels. A Bayer file is checked as a
    // separation; an X-Trans mosaic as the demosaic, which is the larger
    // of the two and finishes before the picture is developed.
    if let Ok((w, h)) = mimizan_core::decode::stated_size(&a.raw) {
        let need = if mimizan_cli::xtrans_dng::is_mosaic(&a.raw) {
            mimizan_cli::xtrans_dng::own_bytes(w, h)
        } else {
            pipeline::develop_memory(w, h, SensorKind::Bayer(BayerPhase::RGGB))
        };
        separation_fits(w, h, need)?;
    }
    let frame = mimizan_cli::xtrans_dng::open_frame(&a.raw, mimizan_cli::xtrans_dng::Reading::Own, &|line| {
        info!("{line}");
    })
    .map_err(anyhow::Error::msg)
    .with_context(|| format!("decoding {}", a.raw.display()))?;
    let decode_ms = t.elapsed().as_millis();
    info!("decode {} ms", decode_ms);

    separation_fits(frame.width, frame.height, pipeline::develop_memory_of(&frame))?;

    // The desktop's file beside the RAW: its development, its mix and
    // its plate, unless a flag says otherwise. The print half of it is
    // `print --recipe`'s.
    let recipe = a
        .recipe
        .as_ref()
        .map(|p| {
            mimizan_core::recipe::Recipe::load(p).with_context(|| format!("recipe file {}", p.display()))
        })
        .transpose()?;
    let develop = recipe.as_ref().and_then(|r| r.develop);
    if let Some(d) = develop.filter(|_| a.wb.is_none() || a.mask.is_none() || a.bands.is_none()) {
        info!(
            "recipe development: white balance {:?}, mask {:?}, pixel-sharp {}, bands {}",
            d.wb,
            d.mask,
            d.pixel_sharp,
            d.bands.name()
        );
    }
    let develop = develop.unwrap_or_default();

    let mut params = NegativeParams::default();
    params.ingest.repair_defects = a.repair_defects;
    params.ingest.wb = match &a.wb {
        Some(wb) => parse_wb(wb)?,
        None => develop.wb,
    };
    params.film = match (&a.film, develop.film) {
        (Some(kind), recipe) => {
            Some(Film { kind: parse_film_kind(kind)?, base: recipe.map(|f| f.base).unwrap_or_default() })
        }
        (None, recipe) => recipe,
    };
    match (&a.film_base, &mut params.film) {
        (Some(base), Some(film)) => film.base = parse_film_base(base)?,
        (Some(_), None) => bail!("--film-base is the clear film of a film negative: say --film bw or colour"),
        (None, _) => {}
    }
    if let Some(film) = &params.film {
        film.validate()?;
        if a.dng {
            bail!("--dng writes the scene's channels; a film negative has none to write");
        }
        if a.wb.is_some() {
            warn!("--wb does nothing on a film negative: its clear film is the balance");
        }
    }
    params.separate.mask = match &a.mask {
        Some(mask) => parse_mask(mask)?,
        None => develop.separate_params().mask,
    };
    params.separate.dubois = match &a.bands {
        Some(bands) => parse_bands(bands)?,
        None => develop.bands,
    }
    .params();
    params.separate.cutoff = a.cutoff;
    params.separate.rounds_max = a.rounds;
    params.separate.chroma_noise = a.chroma_noise.unwrap_or(develop.chroma_noise);
    params.distortion = mimizan_core::distortion::profile_of(&a.raw, &frame, a.lensfun.as_deref());
    if let Some(p) = &params.distortion {
        info!("distortion profile: {} ({})", p.source.line(), p.lens.as_deref().unwrap_or("lens"));
    } else if a.distortion == Some(true) {
        warn!("--distortion: this file and the lens database carry no coefficients for the lens");
    }
    warn_inert_flags(&params.separate, a.cutoff, a.rounds);

    let cam_path = match &a.camera {
        Some(p) => Some(p.clone()),
        None => CameraFile::find(&a.cameras, &frame.clean_make, &frame.clean_model),
    };
    match cam_path {
        Some(p) => {
            let cam = CameraFile::load(&p).with_context(|| format!("camera file {}", p.display()))?;
            info!("camera file {}", p.display());
            params = params.with_camera_file(cam);
        }
        None => info!("no camera file for '{} {}', using defaults", frame.clean_make, frame.clean_model),
    }
    if let Some(r) = &recipe {
        if let Some(m) = r.mix.filter(|_| a.weights.is_none()) {
            params = params.with_weights(m, WeightSpace::Balanced);
            info!("recipe mix R {:.3} G {:.3} B {:.3}", m.r, m.g, m.b);
        }
        if let Some(pl) = r.plate.filter(|_| a.plate.is_none()) {
            params.plate = Some(pl.params());
            info!("recipe plate: {} filters, {} primaries", pl.filters.name(), pl.space.name());
        }
        if !r.spots.is_empty() {
            params.spots = r.spots.clone();
            info!("recipe spots: {}", r.spots.len());
        }
    }
    if let Some(w) = &a.weights {
        params = params.with_weights(parse_weights(w)?, parse_weight_space(&a.weights_space)?);
    }
    if let Some(f) = &a.filter {
        params.filter = ColorFilter::parse(f).ok_or_else(|| {
            let names: Vec<&str> = ColorFilter::ALL.iter().map(|f| f.name()).collect();
            anyhow::anyhow!("unknown filter '{f}' ({})", names.join("|"))
        })?;
    }
    if let Some(f) = &a.plate {
        if a.filter.is_some() {
            bail!("--filter is a contrast filter for one negative; a plate has its own three (--plate)");
        }
        params.plate =
            Some(PlateParams { filters: parse_plate_filters(f)?, space: parse_plate_space(&a.plate_space)? });
    }
    if (params.plate.is_some() || a.dng) && a.weights.is_some() {
        warn!(
            "--weights is the mix of one negative; the plate's emulsion is the camera file's response or \
             the native one, so it has no effect here"
        );
    }
    // The DNG is the channels plate, nothing else: the converter does the
    // colour. It is framed as the recipe says: its 90° turns, its
    // straighten and its crop on the straightened frame.
    if a.dng {
        if frame.kind == SensorKind::Mono {
            bail!(
                "a linear DNG is the colour plate of a Bayer sensor; this file is monochrome, write the TIFF"
            );
        }
        // Said before the development, which takes seconds; the DNG writer
        // asks the same question of the frame afterwards.
        if frame.xyz_to_cam.is_none() {
            bail!(
                "the file carries no colour matrix, so no DNG can name the camera's colour; write the TIFF"
            );
        }
        if a.filter.is_some() {
            bail!("--filter is a contrast filter for one negative; the DNG carries the three channels");
        }
        if let Some(pl) = &params.plate {
            if pl.filters != PlateFilters::Channels {
                info!("DNG: the plate goes out as the channels, not through {} filters", pl.filters.name());
            }
        }
        params.plate =
            Some(PlateParams { filters: PlateFilters::Channels, space: parse_plate_space(&a.plate_space)? });
    }

    let neg = pipeline::negative_from_frame(&frame, &params, decode_ms)?;
    if let Some(pi) = &neg.info.plate {
        info!(
            "plate: three frames of {}x{} ({}), projected through {}",
            neg.plane.width,
            pi.frame_height,
            pi.frames.join(", "),
            pi.space.name()
        );
    }
    // The DNG's samples are the channels with the balance undone, to the
    // sensor's white: it has no range. The TIFF's samples are the plane
    // divided by the range its description states.
    let range = if a.dng { 1.0 } else { neg.info.range };
    let desc = serde_json::to_string(&pipeline::NegativeInfo { range, ..neg.info.clone() })?;
    let t = Instant::now();
    if a.dng {
        let pi = neg.info.plate.as_ref().context("the DNG needs the plate")?;
        let [r, g, b] = mimizan_core::plate::split(&neg.plane, pi)?;
        let meta = mimizan_core::linear::DngMeta::of(&frame, neg.info.wb, &desc)
            .context("the file carries no colour matrix, so no DNG can name the camera's colour")?;
        let framing = match &recipe {
            Some(recipe) => {
                // The window and the orientation of the turned picture.
                let (orientation, r) = recipe.with_turns_applied(neg.orientation, r.width, r.height);
                mimizan_core::linear::Framing {
                    orientation,
                    angle: r.angle,
                    crop: r.crop,
                    distortion: neg.info.distortion.clone(),
                    correct: mimizan_core::distortion::asked(&r),
                }
            }
            None => mimizan_core::linear::Framing::upright(neg.orientation),
        };
        let w = mimizan_core::linear::write_dng(&a.out, [&r, &g, &b], &framing, &meta)?;
        info!(
            "wrote {} ({}x{} linear DNG, {}{}) in {} ms",
            a.out.display(),
            w.width,
            w.height,
            match framing.crop {
                Some(_) => "the recipe's crop",
                None => "the whole frame",
            },
            if mimizan_core::straighten::turns(framing.angle) {
                format!(", straightened {:+.2}°", framing.angle)
            } else {
                String::new()
            },
            t.elapsed().as_millis()
        );
    } else {
        write_gray16_range(
            &a.out,
            &neg.plane,
            range,
            &TiffMeta { description: &desc, trc: GrayTrc::Linear, orientation: neg.orientation, dpi: None },
        )?;
        let side = sidecar_path(&a.out);
        // The mask is one frame: the same for the three plates of a plate.
        let mask_h = neg.info.plate.as_ref().map_or(neg.plane.height, |pi| pi.frame_height);
        write_gray8(&side, neg.plane.width, mask_h, &neg.mask8, "mimizan mask: 255*max(M), 255=saturated")?;
        info!("wrote {} + {} in {} ms", a.out.display(), side.display(), t.elapsed().as_millis());
    }

    if let Some(p) = &a.preview {
        mimizan_core::preview::write_png(&neg.plane, p, a.preview_scale, true)?;
        if let Some(c) = &a.crop {
            let r = parse_rect(c).context("--crop")?;
            let cp = p.with_extension("crop.png");
            mimizan_core::preview::write_png_crop(&neg.plane, &cp, r.x, r.y, r.w, r.h, true)?;
            info!("crop {}", cp.display());
        }
        info!("preview {}", p.display());
    }
    let pixels = neg.plane.data.len().max(1) as f64;
    let defects = neg.info.report.defects;
    if defects as f64 > 0.001 * pixels {
        warn!("defect rate {:.3} % is high; check the noise model", 100.0 * defects as f64 / pixels);
    } else if defects > 0 && !neg.info.report.defects_repaired {
        info!("{defects} defective photosite(s) left as measured (--repair-defects replaces them)");
    }
    info!("total {} ms", t_all.elapsed().as_millis());
    Ok(())
}

/// Options of `mimizan print`, already parsed by clap. `usm_k` and
/// `distance_mm` describe the viewing model; they are recorded in the print's
/// metadata, not applied to the pixels.
pub struct PrintArgs {
    pub negative: PathBuf,
    pub out: PathBuf,
    /// The TIFF's depth and a grey print as RGB.
    pub file: mimizan_core::print::FileOptions,
    pub recipe: Option<PathBuf>,
    pub write_recipe: Option<PathBuf>,
    pub look: Option<PathBuf>,
    pub paper: Option<String>,
    pub place: Option<f64>,
    pub size: Option<String>,
    pub resample: Option<String>,
    pub border_mm: Option<f64>,
    pub black_mm: Option<f64>,
    /// The straighten, degrees clockwise.
    pub angle: Option<f64>,
    /// The 90° turns, clockwise, on top of the negative's orientation.
    pub quarter_turns: Option<u8>,
    pub dpi: Option<f64>,
    pub usm_amount: Option<f64>,
    pub usm_k: f64,
    pub distance_mm: Option<f64>,
    pub use_mask: bool,
    pub deconv: Option<u32>,
    pub cameras: PathBuf,
    /// `"R,B"` lamp stops, plates only.
    pub lamp: Option<String>,
    /// Correct lens distortion. `None` is the recipe's, else off.
    pub distortion: Option<bool>,
}

/// USM amount from the camera file of the camera the negative's description
/// names. `Ok(None)` when that description is absent, is not JSON, names no
/// camera, or the camera has no file. A description that is present and
/// cannot be read is that read's error. A file that will not open is left
/// for the print to refuse. A camera file that is there and does not load
/// is an error naming the file, as `negative` names it.
fn usm_default_from_negative(negative: &Path, cameras: &Path) -> Result<Option<f64>> {
    // A tag that is there and is not text is this error. A file that will
    // not open is refused when the print reads it, with that message.
    let text = match mimizan_core::tiffin::read_gray_header(negative) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(None),
        Err(err @ mimizan_core::Error::Invalid(_)) => return Err(err.into()),
        Err(_) => return Ok(None),
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(None);
    };
    let Some(cam) = v.get("camera") else {
        return Ok(None);
    };
    let (Some(make), Some(model)) = (
        cam.get("clean_make").and_then(serde_json::Value::as_str),
        cam.get("clean_model").and_then(serde_json::Value::as_str),
    ) else {
        return Ok(None);
    };
    let Some(p) = CameraFile::find(cameras, make, model) else {
        return Ok(None);
    };
    let c = CameraFile::load(&p).with_context(|| format!("camera file {}", p.display()))?;
    info!("usm amount {} from {}", c.usm_amount, p.display());
    Ok(Some(c.usm_amount))
}

/// The film part of a negative's description, when the file is a
/// photographed film negative.
fn film_of(negative: &Path) -> Option<mimizan_core::film::FilmInfo> {
    let text = mimizan_core::tiffin::read_gray_header(negative).ok()??;
    let v = serde_json::from_str::<serde_json::Value>(&text).ok()?;
    mimizan_core::film::FilmInfo::from_description(Some(&v))
}

/// The recipe of a `print` run: the file, then every explicit flag on top.
/// A sheet past one whole plane fails here. [`print`] asks again, for a
/// strip TIFF, before it refuses that sheet.
pub fn print_recipe(a: &PrintArgs) -> Result<mimizan_core::recipe::Recipe> {
    let r = assemble_print_recipe(a)?;
    r.validate()?;
    Ok(r)
}

fn assemble_print_recipe(a: &PrintArgs) -> Result<mimizan_core::recipe::Recipe> {
    use mimizan_core::calib::LookFile;
    use mimizan_core::paper::SplitGrade;
    use mimizan_core::print::PrintSize;
    use mimizan_core::recipe::{Recipe, Sharpen};
    use mimizan_core::resize::ResampleKernel;
    use mimizan_core::tone::Tone;

    let mut r = match &a.recipe {
        Some(p) => Recipe::load(p).with_context(|| format!("recipe file {}", p.display()))?,
        None => Recipe::default(),
    };
    if a.look.is_some() && a.paper.is_some() {
        bail!("--look and --paper exclude each other");
    }
    if let Some(p) = &a.look {
        r.curve = Tone::Look(LookFile::load(p).with_context(|| format!("look file {}", p.display()))?);
    }
    // A film negative was measured when it was developed. Without a word
    // about the tone it prints on paper at the pair it measured for.
    let film = film_of(&a.negative);
    let bare = a.recipe.is_none() && a.look.is_none() && a.paper.is_none();
    if a.paper.as_deref().is_some_and(|p| p.eq_ignore_ascii_case("auto")) || (bare && film.is_some()) {
        let film = film.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "--paper auto is for a film negative (negative --film): the scene has no analyser"
            )
        })?;
        let split = film
            .metered()
            .ok_or_else(|| anyhow::anyhow!("the film negative carries no reading; give --paper SOFT,HARD"))?;
        info!(
            "metered: grade {}, soft {:+.2} hard {:+.2}",
            mimizan_core::paper::grade_label(split.curve().grade()),
            split.soft,
            split.hard
        );
        r.curve = Tone::Paper(split);
    } else if let Some(p) = &a.paper {
        let (soft, hard) =
            p.split_once(',').ok_or_else(|| anyhow::anyhow!("--paper wants SOFT,HARD stops, or auto"))?;
        let split = SplitGrade::new(
            soft.trim().parse().with_context(|| format!("soft exposure '{soft}'"))?,
            hard.trim().parse().with_context(|| format!("hard exposure '{hard}'"))?,
        );
        split.validate()?;
        r.curve = Tone::Paper(split);
    }
    if let Some(v) = a.place {
        r.place = v;
    }
    if let Some(s) = &a.size {
        r.size = Some(PrintSize::parse(s)?);
    }
    if let Some(k) = &a.resample {
        r.resample = ResampleKernel::parse(k).ok_or_else(|| {
            let names: Vec<&str> = ResampleKernel::ALL.iter().map(|k| k.name()).collect();
            anyhow::anyhow!("unknown kernel '{k}' ({})", names.join("|"))
        })?;
    }
    if let Some(b) = a.border_mm {
        r.border_mm = b;
    }
    if let Some(b) = a.black_mm {
        r.black_mm = b;
    }
    if let Some(deg) = a.angle {
        r.angle = deg;
    }
    if let Some(q) = a.quarter_turns {
        r.quarter_turns = q;
    }
    if let Some(d) = a.dpi {
        r.dpi = d;
    }

    // Sharpening: explicit flags replace the recipe's mode; without any, a
    // recipe keeps its own, and a bare run takes the camera file's USM.
    let explicit = a.deconv.is_some() || a.usm_amount.is_some();
    if explicit {
        let usm_amount = match a.usm_amount {
            Some(v) => v,
            None => usm_default_from_negative(&a.negative, &a.cameras)?.unwrap_or(0.0),
        };
        r.sharpen = match a.deconv {
            Some(passes) => Sharpen::Deconv { passes, usm_amount },
            None if usm_amount > 0.0 => Sharpen::Usm { amount: usm_amount },
            None => Sharpen::Off,
        };
    } else if a.recipe.is_none() {
        let usm_amount = usm_default_from_negative(&a.negative, &a.cameras)?.unwrap_or(0.0);
        if usm_amount > 0.0 {
            r.sharpen = Sharpen::Usm { amount: usm_amount };
        }
    }
    Ok(r)
}

/// `mimizan print`: negative TIFF → print TIFF (or JPEG) through a recipe.
pub fn print(a: &PrintArgs) -> Result<()> {
    use mimizan_core::print::{self as pr, PrintParams};
    if !(a.usm_k.is_finite() && a.usm_k > 0.0) {
        bail!("--usm-k must be positive");
    }
    if a.distance_mm.is_some_and(|d| !(d.is_finite() && d > 0.0)) {
        bail!("--distance-mm must be positive");
    }
    let mask = sidecar_path(&a.negative);
    let mut inputs = vec![a.negative.as_path(), mask.as_path()];
    inputs.extend(a.recipe.as_deref());
    inputs.extend(a.look.as_deref());
    let mut outputs = vec![("-o", a.out.clone())];
    outputs.extend(a.write_recipe.clone().map(|p| ("--write-recipe", p)));
    never_over_an_input(&inputs, &outputs)?;
    if a.write_recipe.as_deref().is_some_and(|p| mimizan_core::outfile::same_file(p, &a.out) || p == a.out) {
        bail!("--write-recipe and -o name one file: {}", a.out.display());
    }
    let recipe = if pr::is_jpeg_path(&a.out) {
        print_recipe(a)?
    } else {
        let recipe = assemble_print_recipe(a)?;
        if recipe.sheet_needs_strips() {
            recipe.validate_for_strips()?;
        } else {
            recipe.validate()?;
        }
        recipe
    };
    let mut recipe = recipe;
    if let Some(on) = a.distortion {
        let mut d = recipe.develop.unwrap_or_default();
        d.distortion = on;
        recipe.develop = Some(d);
    }
    if let Some(p) = &a.write_recipe {
        recipe.save(p).with_context(|| format!("writing recipe {}", p.display()))?;
        info!("recipe {}", p.display());
    }
    // The lamps: the flag, else the recipe's plate, else off.
    // Of a film negative's plate without either, the lamps it measured for.
    let lamps = match &a.lamp {
        Some(l) => parse_lamps(l)?,
        None => recipe
            .plate
            .map(|p| p.lamps_rgb())
            .or_else(|| film_of(&a.negative).and_then(|f| f.metered_lamps()))
            .unwrap_or([0.0; 3]),
    };
    let distortion = mimizan_core::tiffin::read_gray_header(&a.negative)
        .ok()
        .flatten()
        .and_then(|text| mimizan_core::distortion::profile_from_description(&text));
    let p = PrintParams {
        recipe,
        usm_k: a.usm_k,
        viewing_distance_mm: a.distance_mm,
        use_mask: a.use_mask,
        lamps,
        distortion,
        orientation: 1,
    };
    // A JPEG above the machine's whole memory is refused. A TIFF is
    // written in strips, the same file. Below the whole memory, a print
    // larger than what is free is only slow.
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    let budget = (sys.total_memory() > 0).then_some(sys.total_memory());
    let rendered = pr::render_within(&a.negative, &p, budget);
    let strips = rendered.as_ref().err().is_some_and(|e| {
        !pr::is_jpeg_path(&a.out)
            && matches!(
                e,
                mimizan_core::Error::Invalid(m)
                    if m.starts_with("the print would hold about") || m.starts_with("the sheet is ")
            )
    });
    let out = if strips {
        info!("the print does not fit in memory; writing the TIFF in strips");
        None
    } else {
        Some(rendered.with_context(|| format!("rendering {}", a.negative.display()))?)
    };
    if let Some(out) = &out {
        if a.lamp.is_some() && out.plate.is_none() {
            warn!("--lamp has no effect: {} is not a plate", a.negative.display());
        }
        if let Some(pp) = &out.info.plate {
            info!("plate print: {} filters, {} primaries", pp.filters.name(), pp.space.name());
        }
        if a.file.rgb && out.plate.is_some() {
            info!("--rgb changes nothing: a plate print is RGB already");
        }
    }
    if a.file.eight_bit && pr::is_jpeg_path(&a.out) {
        info!("--bits 8 changes nothing: the JPEG is 8 bits already");
    }
    let t = Instant::now();
    let info = if let Some(out) = &out {
        pr::write_as(out, &a.out, &p, a.file)?;
        out.info.clone()
    } else {
        pr::write_negative_in_strips(&a.negative, &p, &a.out, a.file)
            .with_context(|| format!("rendering {}", a.negative.display()))?
    };
    let out_info = info;
    if out_info.deconvolution_iterations > 0 {
        info!(
            "richardson-lucy: {} passes, scale sigma {:.2} px, picture area",
            out_info.deconvolution_iterations, out_info.resample_sigma_px
        );
    }
    info!(
        "wrote {} ({}x{} @ {} dpi) in {} ms, render {} ms",
        a.out.display(),
        out_info.width,
        out_info.height,
        p.recipe.dpi,
        t.elapsed().as_millis(),
        out_info.ms
    );
    Ok(())
}

/// `mimizan info`: what the decoder reads from a RAW file.
pub fn info(raw: &Path, as_json: bool) -> Result<()> {
    // An X-Trans mosaic is named from its header. Demosaicing it is what
    // opening does; asking about the file does not.
    if mimizan_cli::xtrans_dng::is_mosaic(raw) {
        let (w, h) =
            mimizan_core::decode::stated_size(raw).with_context(|| format!("reading {}", raw.display()))?;
        let kind = "X-Trans mosaic (6x6); opening it demosaics, and the file is left as it is";
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "file": raw.display().to_string(),
                    "width": w,
                    "height": h,
                    "sensor": kind,
                }))?
            );
        } else {
            println!("{:<14} {} x {}", "sensor", w, h);
            println!("{:<14} {kind}", "pattern");
        }
        return Ok(());
    }
    let t = Instant::now();
    let frame = RawlerDecoder.decode(raw).with_context(|| format!("decoding {}", raw.display()))?;
    let decode_ms = t.elapsed().as_millis();
    let (lo, hi) = frame.raw_range();
    let kind = match frame.kind {
        SensorKind::Bayer(p) => format!("Bayer {p}"),
        SensorKind::Mono => "Mono (no CFA)".to_string(),
        SensorKind::Rgb => "none: three channels a pixel (linear DNG)".to_string(),
    };
    let v = json!({
        "file": raw.display().to_string(),
        "make": frame.make, "model": frame.model,
        "clean_make": frame.clean_make, "clean_model": frame.clean_model,
        "width": frame.width, "height": frame.height,
        "bits_container": frame.bits, "bits_effective": frame.effective_bits(),
        "sensor": kind,
        "black_tile": frame.black_tile,
        "white_rgb": frame.white_rgb,
        "crop": frame.crop,
        "orientation": frame.orientation,
        "raw_min": lo, "raw_max": hi,
        "wb_as_shot": frame.wb_as_shot,
        "xyz_to_cam": frame.xyz_to_cam,
        "exposure": frame.exposure,
        "decode_ms": decode_ms,
    });
    if as_json {
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        println!("{:<14} {} {}", "camera", frame.make.trim(), frame.model.trim());
        let exposure = frame.exposure.summary();
        if !exposure.is_empty() {
            println!("{:<14} {}", "exposure", exposure);
        }
        if let Some(lens) = &frame.exposure.lens {
            println!("{:<14} {}", "lens", lens.trim());
        }
        println!(
            "{:<14} {} x {} @ {} bit effective ({} bit container)",
            "sensor",
            frame.width,
            frame.height,
            frame.effective_bits(),
            frame.bits
        );
        println!("{:<14} {}", "pattern", kind);
        if frame.kind == SensorKind::Rgb {
            println!("{:<14} {:?} (R,G,B)", "black", &frame.black_tile[..3]);
        } else {
            println!("{:<14} {:?} (tile (0,0),(1,0),(0,1),(1,1))", "black", frame.black_tile);
        }
        println!("{:<14} {:?} (R,G,B)", "white", frame.white_rgb);
        println!(
            "{:<14} x={} y={} w={} h={}",
            "crop", frame.crop.x, frame.crop.y, frame.crop.w, frame.crop.h
        );
        println!("{:<14} {}", "orientation", frame.orientation);
        println!("{:<14} {} .. {}", "raw range", lo, hi);
        match frame.wb_as_shot {
            Some(w) => println!("{:<14} R {:.4}  G 1  B {:.4}", "wb as-shot", w[0], w[2]),
            None => println!("{:<14} none in file (gray-world fallback)", "wb as-shot"),
        }
        println!("{:<14} {} ms", "decode", decode_ms);
    }
    Ok(())
}

/// `mimizan dump`: the balanced mosaic after ingest as a 16-bit TIFF.
pub fn dump(
    raw: &Path,
    out: &Path,
    repair_defects: bool,
    preview: Option<&Path>,
    preview_scale: usize,
) -> Result<()> {
    let mut outputs = vec![("-o", out.to_path_buf())];
    outputs.extend(preview_outputs(preview, false));
    never_over_an_input(&[raw], &outputs)?;
    let t = Instant::now();
    let frame = RawlerDecoder.decode(raw).with_context(|| format!("decoding {}", raw.display()))?;
    info!("decoded in {} ms", t.elapsed().as_millis());
    let params = IngestParams { repair_defects, ..IngestParams::default() };
    let t = Instant::now();
    let mosaic = ingest(&frame, &params)?;
    info!("ingest in {} ms: {}", t.elapsed().as_millis(), serde_json::to_string(&mosaic.report)?);
    let desc = json!({
        "mimizan": env!("CARGO_PKG_VERSION"),
        "stage": "mosaic-dump",
        "camera": mosaic.camera,
        "phase": mosaic.phase.map(|p| p.name()),
        "noise": mosaic.noise,
        "report": mosaic.report,
    });
    let t = Instant::now();
    write_gray16(
        out,
        &mosaic.plane,
        &TiffMeta {
            description: &desc.to_string(),
            trc: GrayTrc::Linear,
            orientation: mosaic.orientation,
            dpi: None,
        },
    )?;
    info!("wrote {} in {} ms", out.display(), t.elapsed().as_millis());
    if let Some(p) = preview {
        mimizan_core::preview::write_png(&mosaic.plane, p, preview_scale, true)?;
        info!("preview {}", p.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_output_that_is_an_input_is_refused_under_any_spelling() {
        let dir = std::env::temp_dir().join(format!("mimizan-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let raw = dir.join("shot.dng");
        std::fs::write(&raw, b"the photograph").unwrap();
        let out = |p: PathBuf| vec![("-o", p)];

        let refused = never_over_an_input(&[&raw], &out(dir.join(".").join("shot.dng"))).unwrap_err();
        let text = refused.to_string();
        assert!(text.starts_with("-o ") && text.contains("would be written over"), "{text}");
        // Another file, and one that is not there yet, are written.
        never_over_an_input(&[&raw], &out(dir.join("shot.tif"))).unwrap();
        std::fs::write(dir.join("other.dng"), b"the photograph").unwrap();
        never_over_an_input(&[&raw], &out(dir.join("other.dng"))).unwrap();
        // The mask beside a negative is an output as well.
        let mask = dir.join("neg.mask.tif");
        std::fs::write(&mask, b"mask").unwrap();
        assert!(never_over_an_input(&[&mask], &[("the mask beside -o", sidecar_path(&dir.join("neg.tif")))])
            .is_err());
        // The RAW stands as it was.
        assert_eq!(std::fs::read(&raw).unwrap(), b"the photograph");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The film and its clear film, in the command's words.
    #[test]
    fn the_bands_flag_reads_the_default_set_and_the_older_names() {
        assert_eq!(parse_bands("default").unwrap(), Bands::Default);
        assert_eq!(parse_bands("Default").unwrap(), Bands::Default);
        assert_eq!(parse_bands("pixel-sharp").unwrap(), Bands::Default);
        assert_eq!(parse_bands("compromise").unwrap(), Bands::Default);
        assert_eq!(parse_bands("open").unwrap(), Bands::Default);
        assert!(parse_bands("wide").unwrap_err().to_string().contains("unknown bands"));
    }

    #[test]
    fn the_film_flags_are_read() {
        assert_eq!(parse_film_kind("bw").unwrap(), FilmKind::BlackAndWhite);
        assert_eq!(parse_film_kind("black-and-white").unwrap(), FilmKind::BlackAndWhite);
        assert_eq!(parse_film_kind("colour").unwrap(), FilmKind::Colour);
        assert_eq!(parse_film_kind("color").unwrap(), FilmKind::Colour);
        assert_eq!(parse_film_kind("C-41").unwrap(), FilmKind::Colour);
        assert!(parse_film_kind("slide").unwrap_err().to_string().contains("bw|colour"));
        assert_eq!(parse_film_base("auto").unwrap(), FilmBase::Auto);
        assert_eq!(parse_film_base("Auto").unwrap(), FilmBase::Auto);
        assert_eq!(parse_film_base("0.147,0.272,0.231").unwrap(), FilmBase::Measured([0.147, 0.272, 0.231]));
        assert!(parse_film_base("0.147,0.272").is_err());
        assert!(parse_film_base("rebate").is_err());
        // A level that lets no light through is read, and refused as a film.
        let dark = Film { kind: FilmKind::Colour, base: parse_film_base("0.1,0,0.1").unwrap() };
        assert!(dark.validate().is_err());
    }

    #[test]
    fn the_files_beside_a_preview_are_named() {
        assert!(preview_outputs(None, true).is_empty());
        let named = preview_outputs(Some(Path::new("p.png")), true);
        assert_eq!(named[0].1, PathBuf::from("p.png"));
        assert_eq!(named[1].1, PathBuf::from("p.crop.png"));
        assert_eq!(preview_outputs(Some(Path::new("p.png")), false).len(), 1);
    }

    /// One grey pixel and no `ImageDescription`.
    fn write_bare(path: &Path) {
        fn entry(bytes: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
            bytes.extend_from_slice(&tag.to_le_bytes());
            bytes.extend_from_slice(&kind.to_le_bytes());
            bytes.extend_from_slice(&count.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"II");
        bytes.extend_from_slice(&42u16.to_le_bytes());
        bytes.extend_from_slice(&10u32.to_le_bytes());
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(&9u16.to_le_bytes());
        let short = 3u16;
        let long = 4u16;
        entry(&mut bytes, 256, short, 1, 1);
        entry(&mut bytes, 257, short, 1, 1);
        entry(&mut bytes, 258, short, 1, 8);
        entry(&mut bytes, 259, short, 1, 1);
        entry(&mut bytes, 262, short, 1, 1);
        entry(&mut bytes, 273, long, 1, 8);
        entry(&mut bytes, 277, short, 1, 1);
        entry(&mut bytes, 278, short, 1, 1);
        entry(&mut bytes, 279, long, 1, 1);
        bytes.extend_from_slice(&0u32.to_le_bytes());
        std::fs::write(path, bytes).unwrap();
    }

    fn write_described(path: &Path, description: &str) {
        write_gray8(path, 1, 1, &[0], description).unwrap();
    }

    /// The encoder wrote this description as ASCII. Make that tag BYTE, so
    /// the tag is present and is not text.
    fn description_type_to_byte(path: &Path) {
        let mut bytes = std::fs::read(path).unwrap();
        let at = image_description_type_byte(&bytes);
        assert_eq!(bytes[at], 2, "the encoder writes ASCII");
        bytes[at] = 1;
        std::fs::write(path, bytes).unwrap();
    }

    /// Index of the byte that holds ASCII (2) on the description tag.
    fn image_description_type_byte(bytes: &[u8]) -> usize {
        assert!(bytes.len() > 8, "not a TIFF");
        let be = match &bytes[..2] {
            b"II" => false,
            b"MM" => true,
            other => panic!("not a TIFF: {other:?}"),
        };
        let u16_at = |i: usize| {
            let raw = [bytes[i], bytes[i + 1]];
            if be {
                u16::from_be_bytes(raw)
            } else {
                u16::from_le_bytes(raw)
            }
        };
        let u32_at = |i: usize| {
            let raw = [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]];
            if be {
                u32::from_be_bytes(raw)
            } else {
                u32::from_le_bytes(raw)
            }
        };
        assert_eq!(u16_at(2), 42, "a one-pixel file is a classic TIFF");
        let mut at = u32_at(4) as usize;
        let count = usize::from(u16_at(at));
        at += 2;
        for _ in 0..count {
            if u16_at(at) == 270 {
                assert_eq!(u16_at(at + 2), 2, "the encoder writes text");
                return if be { at + 3 } else { at + 2 };
            }
            at += 12;
        }
        panic!("the file has no ImageDescription");
    }

    fn camera_text(make: &str, model: &str) -> String {
        json!({"camera": {"clean_make": make, "clean_model": model}}).to_string()
    }

    /// `deconv` set and unset are the two places a print asks for this default.
    fn print_args(negative: &Path, cameras: &Path, deconv: Option<u32>) -> PrintArgs {
        PrintArgs {
            negative: negative.to_path_buf(),
            out: PathBuf::from("out.tif"),
            file: mimizan_core::print::FileOptions::default(),
            recipe: None,
            write_recipe: None,
            look: None,
            paper: None,
            place: None,
            size: None,
            resample: None,
            border_mm: None,
            black_mm: None,
            angle: None,
            quarter_turns: None,
            dpi: None,
            usm_amount: None,
            usm_k: 1.0,
            distance_mm: None,
            use_mask: false,
            deconv,
            cameras: cameras.to_path_buf(),
            lamp: None,
            distortion: None,
        }
    }

    fn takes_zero(negative: &Path, cameras: &Path) {
        let off = print_recipe(&print_args(negative, cameras, None)).unwrap();
        assert_eq!(off.sharpen, mimizan_core::recipe::Sharpen::Off);
        let deconv = print_recipe(&print_args(negative, cameras, Some(1))).unwrap();
        assert_eq!(deconv.sharpen, mimizan_core::recipe::Sharpen::Deconv { passes: 1, usm_amount: 0.0 });
    }

    /// A missing description, text that is not JSON, no camera name and no
    /// camera file are `Ok(None)`, and both places a print asks still take
    /// 0. A file that will not open is the same, and the print refuses it
    /// when it is read. A file that is there and is not a camera file is an
    /// error naming that file. A description whose tag is present and is not
    /// text is the error of that read. The recipe is decided here; no print
    /// is rendered.
    #[test]
    fn a_camera_file_that_does_not_load_stops_the_usm_default() {
        let dir = std::env::temp_dir().join(format!("mimizan-cmd-usm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cameras = dir.join("cameras");
        std::fs::create_dir_all(&cameras).unwrap();

        let bare = dir.join("bare.tif");
        write_bare(&bare);
        assert_eq!(usm_default_from_negative(&bare, &cameras).unwrap(), None);
        takes_zero(&bare, &cameras);

        let not_tiff = dir.join("not-tiff");
        std::fs::write(&not_tiff, b"not a tiff").unwrap();
        assert_eq!(usm_default_from_negative(&not_tiff, &cameras).unwrap(), None);
        takes_zero(&not_tiff, &cameras);

        let text = dir.join("text.tif");
        write_described(&text, "not json");
        assert_eq!(usm_default_from_negative(&text, &cameras).unwrap(), None);
        takes_zero(&text, &cameras);

        let unnamed = dir.join("unnamed.tif");
        write_described(&unnamed, r#"{"stage":"negative"}"#);
        assert_eq!(usm_default_from_negative(&unnamed, &cameras).unwrap(), None);
        let half = dir.join("half.tif");
        write_described(&half, r#"{"camera":{"clean_make":"Proof"}}"#);
        assert_eq!(usm_default_from_negative(&half, &cameras).unwrap(), None);
        takes_zero(&unnamed, &cameras);
        takes_zero(&half, &cameras);

        let missing = dir.join("missing.tif");
        write_described(&missing, &camera_text("Absent", "Body"));
        assert_eq!(usm_default_from_negative(&missing, &cameras).unwrap(), None);
        takes_zero(&missing, &cameras);

        let mut cam = CameraFile::defaults("Proof", "Body", BayerPhase::RGGB);
        cam.usm_amount = 0.5;
        cam.save(&cameras.join(CameraFile::file_name("Proof", "Body"))).unwrap();
        let named = dir.join("named.tif");
        write_described(&named, &camera_text("Proof", "Body"));
        assert_eq!(usm_default_from_negative(&named, &cameras).unwrap(), Some(0.5));
        let sharpened = print_recipe(&print_args(&named, &cameras, None)).unwrap();
        assert_eq!(sharpened.sharpen, mimizan_core::recipe::Sharpen::Usm { amount: 0.5 });
        let sharpened = print_recipe(&print_args(&named, &cameras, Some(1))).unwrap();
        assert_eq!(sharpened.sharpen, mimizan_core::recipe::Sharpen::Deconv { passes: 1, usm_amount: 0.5 });

        let broken_path = cameras.join(CameraFile::file_name("Broken", "Body"));
        std::fs::write(&broken_path, b"not a camera file").unwrap();
        let broken = dir.join("broken.tif");
        write_described(&broken, &camera_text("Broken", "Body"));
        let context = format!("camera file {}", broken_path.display());
        let err = usm_default_from_negative(&broken, &cameras).unwrap_err().to_string();
        assert!(err.contains(&context), "{err}");
        for deconv in [None, Some(1)] {
            let got = print_recipe(&print_args(&broken, &cameras, deconv)).unwrap_err().to_string();
            assert!(got.contains(&context), "{got}");
        }

        let bad = dir.join("byte.tif");
        write_described(&bad, "not json");
        description_type_to_byte(&bad);
        let read = mimizan_core::tiffin::read_gray_header(&bad).unwrap_err().to_string();
        assert!(read.contains("the description could not be read"), "{read}");
        let got = usm_default_from_negative(&bad, &cameras).unwrap_err().to_string();
        assert_eq!(got, read);
        for deconv in [None, Some(1)] {
            let got = print_recipe(&print_args(&bad, &cameras, deconv)).unwrap_err().to_string();
            assert_eq!(got, read);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
