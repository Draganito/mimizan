//! `mimizan bench kodak`: fake-Bayer benchmark against external demosaicers.
//!
//! Every picture is linearised, mosaicked (RGGB, 16 bit) and handed both to
//! this pipeline and, as a DNG, to libraw (`dcraw_emu`) and RawTherapee
//! (`rawtherapee-cli`). Their demosaiced RGB is reduced to `(R + 2G + B)/4`,
//! the same luminance the ground truth and the `Native` mix use, so the
//! numbers compare reconstruction only. Converters that are not installed
//! are skipped and the report says so.

use anyhow::{bail, Context, Result};
use clap::Args;
use mimizan_core::baseline::bilinear_luminance;
use mimizan_core::cfa::BayerPhase;
use mimizan_core::kodak::{self, Quality};
use mimizan_core::mix::{mix, Weights};
use mimizan_core::plane::Plane;
use mimizan_core::separate::{separate, MaskMode, SeparateParams};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Args)]
pub struct KodakArgs {
    /// Directory with 8-bit sRGB PNG/JPEG pictures (kodim01.png ... kodim24.png)
    #[arg(long, default_value = "testdata/kodak")]
    pub images: PathBuf,
    /// Work directory: DNGs, converter outputs, full-size results, JSON
    #[arg(long, default_value = "out/kodak")]
    pub out: PathBuf,
    /// Directory for the comparison strips referenced by the report
    #[arg(long, default_value = "docs/kodak")]
    pub strips: PathBuf,
    /// Markdown report
    #[arg(long, default_value = "docs/KODAK.md")]
    pub report: PathBuf,
    /// Bayer phase the pictures are mosaicked with: RGGB, BGGR, GRBG or GBRG
    #[arg(long, default_value = "RGGB")]
    pub phase: String,
    /// Border (px) excluded from every metric; must leave some picture
    #[arg(long, default_value_t = 16)]
    pub border: usize,
    /// Crop size (px, before 2x magnification) of the comparison strips
    #[arg(long, default_value_t = 128)]
    pub crop: usize,
    /// Comma-separated stems to run (default: every picture in the directory)
    #[arg(long)]
    pub only: Option<String>,
    /// Do not call libraw / RawTherapee
    #[arg(long)]
    pub no_external: bool,
    /// Magnify the pictures (Lanczos-3) before mosaicking: 1 = pixel-sharp
    /// literature condition, 2 = content band-limited to half Nyquist, as a
    /// lens and sensor deliver it
    #[arg(long, default_value_t = 1)]
    pub scale: usize,
    /// Real RAW files instead of pictures: each 2x2 CFA cell is binned to one
    /// RGB pixel without interpolation (half size, every channel measured),
    /// that picture is the ground truth and is mosaicked again. Real optics,
    /// real noise, real colours; the camera's noise model is used.
    #[arg(long, num_args = 1.., conflicts_with = "only")]
    pub raw: Vec<PathBuf>,
    /// Gaussian blur (sigma, px) of the ground truth before mosaicking, a
    /// lens-like MTF that keeps content up to Nyquist: 0.75 puts MTF50 at
    /// 0.25 c/px. 0 = off.
    #[arg(long, default_value_t = 0.0)]
    pub blur: f64,
    /// Also score the bands measured for a pixel-sharp picture, beside the
    /// published separation. The published column stays the default.
    #[arg(long)]
    pub pixel_sharp: bool,
}

/// One demosaicing reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum Tool {
    Bilinear,
    Libraw(u8),
    RawTherapee(&'static str),
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct Method {
    pub(crate) name: &'static str,
    pub(crate) tool: Tool,
}

/// Every standalone demosaicer libraw and RawTherapee 5.11 implement.
/// Dual blends (AMaZE+VNG4 and the like) are omitted: they are mixtures of
/// two entries already in this list, not a further algorithm.
pub(crate) const METHODS: &[Method] = &[
    Method { name: "Bilinear", tool: Tool::Bilinear },
    Method { name: "VNG (libraw)", tool: Tool::Libraw(1) },
    Method { name: "PPG (libraw)", tool: Tool::Libraw(2) },
    Method { name: "AHD (libraw)", tool: Tool::Libraw(3) },
    Method { name: "DCB (libraw)", tool: Tool::Libraw(4) },
    Method { name: "DHT (libraw)", tool: Tool::Libraw(11) },
    Method { name: "AAHD (libraw)", tool: Tool::Libraw(12) },
    Method { name: "fast (RawTherapee)", tool: Tool::RawTherapee("fast") },
    Method { name: "VNG4 (RawTherapee)", tool: Tool::RawTherapee("vng4") },
    Method { name: "AHD (RawTherapee)", tool: Tool::RawTherapee("ahd") },
    Method { name: "EAHD (RawTherapee)", tool: Tool::RawTherapee("eahd") },
    Method { name: "HPHD (RawTherapee)", tool: Tool::RawTherapee("hphd") },
    Method { name: "DCB (RawTherapee)", tool: Tool::RawTherapee("dcb") },
    Method { name: "LMMSE (RawTherapee)", tool: Tool::RawTherapee("lmmse") },
    Method { name: "IGV (RawTherapee)", tool: Tool::RawTherapee("igv") },
    Method { name: "AMaZE (RawTherapee)", tool: Tool::RawTherapee("amaze") },
    Method { name: "RCD (RawTherapee)", tool: Tool::RawTherapee("rcd") },
];

#[derive(Clone, Debug, Serialize)]
struct ImageResult {
    stem: String,
    width: usize,
    height: usize,
    /// Demosaic -> mono results in `METHODS` order, `None` where the tool is missing.
    demosaic: Vec<Option<Quality>>,
    /// Fixed separation (`--mask off`).
    mimizan_fixed: Quality,
    /// Block-spectrum mask (`--mask adaptive`).
    mimizan_block: Quality,
    /// Default pipeline (`--mask dubois`), the published separation.
    mimizan: Quality,
    /// Bands measured for a pixel-sharp picture, when the bench was asked for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    mimizan_pixel_sharp: Option<Quality>,
    /// Index into `METHODS` of the best external result on this picture.
    best: Option<usize>,
    crop: (usize, usize),
    strip: String,
}

#[derive(Clone, Debug, Serialize)]
struct Report {
    phase: String,
    border: usize,
    crop: usize,
    scale: usize,
    blur: f64,
    from_raw: bool,
    tools: Vec<(String, Option<String>)>,
    images: Vec<ImageResult>,
}

pub(crate) fn tool_version(cmd: &str, arg: &str) -> Option<String> {
    let mut c = Command::new(cmd);
    if !arg.is_empty() {
        c.arg(arg);
    }
    let out = c.output().ok()?;
    let text =
        String::from_utf8_lossy(if out.stdout.is_empty() { &out.stderr } else { &out.stdout }).to_string();
    Some(text.lines().next().unwrap_or("").trim().to_string())
}

/// RawTherapee profile: chosen demosaicer, everything else neutral, camera
/// channels taken as-is (no input matrix), sRGB output transfer curve
/// (undone when the PNG is read).
fn rt_profile(method: &str) -> String {
    format!(
        "[Version]\nAppVersion=5.11\nVersion=351\n\n\
[Exposure]\nAuto=false\nClip=0\nCompensation=0\nBrightness=0\nContrast=0\nSaturation=0\nBlack=0\n\
HighlightCompr=0\nHighlightComprThreshold=0\nShadowCompr=0\nHistogramMatching=false\n\
CurveFromHistogramMatching=false\nClampOOG=true\nCurveMode=Standard\nCurveMode2=Standard\nCurve=0\nCurve2=0\n\n\
[HLRecovery]\nEnabled=false\nMethod=Blend\n\n\
[White Balance]\nEnabled=true\nSetting=Camera\nTemperature=6504\nGreen=1\nEqual=1\n\n\
[Color Management]\nInputProfile=(none)\nToneCurve=false\nApplyLookTable=false\nApplyBaselineExposureOffset=false\n\
ApplyHueSatMap=false\nDCPIlluminant=0\nWorkingProfile=sRGB\nOutputProfile=RTv4_sRGB\nOutputProfileIntent=Relative\nOutputBPC=true\n\n\
[Sharpening]\nEnabled=false\n\n[SharpenEdge]\nEnabled=false\n\n[SharpenMicro]\nEnabled=false\n\n\
[Impulse Denoising]\nEnabled=false\n\n[Defringing]\nEnabled=false\n\n[Directional Pyramid Denoising]\nEnabled=false\n\n\
[RAW]\nCA=false\nHotPixelFilter=false\nDeadPixelFilter=false\nPreExposure=1\n\n\
[RAW Bayer]\nMethod={method}\nBorder=0\nCcSteps=0\nPreBlack0=0\nPreBlack1=0\nPreBlack2=0\nPreBlack3=0\n\
PreTwoGreen=true\nLineDenoise=0\nGreenEqThreshold=0\nDCBIterations=2\nDCBEnhance=true\nLMMSEIterations=2\n\
DualDemosaicAutoContrast=false\nDualDemosaicContrast=0\nPDAFLinesFilter=false\n\n\
[RAW X-Trans]\nMethod=3-pass (best)\n"
    )
}

/// File name without directory and extension; the path must name a file.
pub(crate) fn stem_of(path: &Path) -> Result<String> {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or_else(|| anyhow::anyhow!("{} is not a file name", path.display()))
}

/// Run one external converter on `dng`; returns the demosaiced linear RGB.
pub(crate) fn run_external(
    tool: Tool,
    dng: &Path,
    out_dir: &Path,
) -> Result<Option<mimizan_core::synth::Rgb>> {
    let stem = stem_of(dng)?;
    match tool {
        Tool::Bilinear => Ok(None),
        Tool::Libraw(q) => {
            let suffix = format!(".q{q}.ppm");
            let out = out_dir.join(format!("{stem}.dng{suffix}"));
            let status = Command::new("dcraw_emu")
                .args(["-4", "-o", "0", "-r", "1", "1", "1", "1", "-c", "0", "-H", "0", "-q"])
                .arg(q.to_string())
                .arg("-Z")
                .arg(&suffix)
                .arg(dng)
                .output()
                .with_context(|| "dcraw_emu")?;
            if !status.status.success() {
                bail!("dcraw_emu failed: {}", String::from_utf8_lossy(&status.stderr));
            }
            Ok(Some(kodak::read_ppm16(&out)?))
        }
        Tool::RawTherapee(m) => {
            let pp3 = out_dir.join(format!("rt_{m}.pp3"));
            std::fs::write(&pp3, rt_profile(m))?;
            let out = out_dir.join(format!("{stem}.{m}.png"));
            let status = Command::new("rawtherapee-cli")
                .arg("-o")
                .arg(&out)
                .args(["-n", "-b16", "-Y", "-q", "-p"])
                .arg(&pp3)
                .arg("-c")
                .arg(dng)
                .output()
                .with_context(|| "rawtherapee-cli")?;
            if !status.status.success() || !out.exists() {
                bail!(
                    "rawtherapee-cli failed: {}{}",
                    String::from_utf8_lossy(&status.stdout),
                    String::from_utf8_lossy(&status.stderr)
                );
            }
            Ok(Some(kodak::read_rgb_png(&out, true)?))
        }
    }
}

pub(crate) fn has_tool(tool: Tool, tools: &[(String, Option<String>)]) -> bool {
    match tool {
        Tool::Bilinear => true,
        Tool::Libraw(_) => tools[0].1.is_some(),
        Tool::RawTherapee(_) => tools[1].1.is_some(),
    }
}

pub fn kodak(a: &KodakArgs) -> Result<()> {
    let phase = BayerPhase::from_name(&a.phase)?;
    std::fs::create_dir_all(&a.out)?;
    std::fs::create_dir_all(&a.strips)?;
    if let Some(dir) = a.report.parent() {
        std::fs::create_dir_all(dir)?;
    }

    let tools: Vec<(String, Option<String>)> = if a.no_external {
        vec![("dcraw_emu".into(), None), ("rawtherapee-cli".into(), None)]
    } else {
        vec![
            ("dcraw_emu".into(), tool_version("dcraw_emu", "").filter(|s| s.contains("dcraw"))),
            (
                "rawtherapee-cli".into(),
                tool_version("rawtherapee-cli", "-h").filter(|s| s.contains("RawTherapee")),
            ),
        ]
    };
    for (name, v) in &tools {
        match v {
            Some(v) => eprintln!("{name}: {v}"),
            None => eprintln!("{name}: not found, skipped"),
        }
    }

    let mut files: Vec<PathBuf> = if a.raw.is_empty() {
        std::fs::read_dir(&a.images)
            .with_context(|| format!("reading {}", a.images.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                matches!(
                    p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
                    Some("png" | "jpg" | "jpeg")
                )
            })
            .collect()
    } else {
        a.raw.clone()
    };
    files.sort();
    if let Some(only) = &a.only {
        let keep: Vec<&str> = only.split(',').map(str::trim).collect();
        files.retain(|p| p.file_stem().is_some_and(|s| keep.contains(&s.to_string_lossy().as_ref())));
    }
    if files.is_empty() {
        bail!("no pictures in {}", a.images.display());
    }

    let native = Weights::default();
    let fixed = SeparateParams { mask: MaskMode::Off, ..SeparateParams::default() };
    let block = SeparateParams { mask: MaskMode::Adaptive, ..SeparateParams::default() };
    let default = SeparateParams::default();
    let mut images = Vec::new();

    for file in &files {
        let stem = stem_of(file)?;
        let (mut rgb, noise) = if a.raw.is_empty() {
            (kodak::load_srgb8(file)?, kodak::quantisation_noise())
        } else {
            kodak::binned_raw(file)?
        };
        if a.scale > 1 {
            let up = |p: &Plane| mimizan_core::resize::resize(p, p.width * a.scale, p.height * a.scale);
            rgb = mimizan_core::synth::Rgb { r: up(&rgb.r), g: up(&rgb.g), b: up(&rgb.b) };
        }
        if a.blur > 0.0 {
            let bl = |p: &Plane| mimizan_core::usm::gaussian_blur(p, a.blur);
            rgb = mimizan_core::synth::Rgb { r: bl(&rgb.r), g: bl(&rgb.g), b: bl(&rgb.b) };
        }
        let (w, h) = (rgb.width(), rgb.height());
        if w <= 2 * a.border || h <= 2 * a.border {
            bail!("{stem}: {w}x{h} leaves nothing inside a border of {} px", a.border);
        }
        let truth = rgb.luminance();
        let fb = kodak::mosaic_rgb(&rgb, phase, noise, &stem);
        let dng = a.out.join(format!("{stem}.dng"));
        kodak::write_dng(&dng, w, h, &fb.samples, phase, &stem)?;

        let mim_fixed = mix(&separate(&fb.mosaic, &fixed)?, &native);
        let mim_block = mix(&separate(&fb.mosaic, &block)?, &native);
        let mim = mix(&separate(&fb.mosaic, &default)?, &native);
        let q_fixed = kodak::quality(&mim_fixed, &truth, a.border);
        let q_block = kodak::quality(&mim_block, &truth, a.border);
        let q_mim = kodak::quality(&mim, &truth, a.border);
        let q_sharp = if a.pixel_sharp {
            let sharp = SeparateParams {
                dubois: mimizan_core::dubois::DuboisParams::pixel_sharp(),
                ..SeparateParams::default()
            };
            let plane = mix(&separate(&fb.mosaic, &sharp)?, &native);
            Some(kodak::quality(&plane, &truth, a.border))
        } else {
            None
        };

        let mut demosaic: Vec<Option<Quality>> = Vec::new();
        let mut best: Option<(usize, f64, Plane)> = None;
        for (i, m) in METHODS.iter().enumerate() {
            if !has_tool(m.tool, &tools) {
                demosaic.push(None);
                continue;
            }
            let mono = match m.tool {
                Tool::Bilinear => bilinear_luminance(&fb.mosaic.plane, phase),
                t => {
                    let rgb = run_external(t, &dng, &a.out)?.expect("external tool returns RGB");
                    if (rgb.width(), rgb.height()) != (w, h) {
                        bail!(
                            "{}: {} returned {}x{}, expected {}x{}",
                            stem,
                            m.name,
                            rgb.width(),
                            rgb.height(),
                            w,
                            h
                        );
                    }
                    rgb.luminance()
                }
            };
            let q = kodak::quality(&mono, &truth, a.border);
            demosaic.push(Some(q));
            if m.tool != Tool::Bilinear && best.as_ref().is_none_or(|b| q.psnr_db > b.1) {
                best = Some((i, q.psnr_db, mono));
            }
        }
        // Without any external converter the bilinear baseline stands in.
        if best.is_none() {
            if let Some(q) = demosaic[0] {
                best = Some((0, q.psnr_db, bilinear_luminance(&fb.mosaic.plane, phase)));
            }
        }
        let (best_idx, best_plane) = match &best {
            Some((i, _, p)) => (Some(*i), Some(p)),
            None => (None, None),
        };

        let mut ests: Vec<&Plane> = vec![&mim];
        if let Some(p) = best_plane {
            ests.push(p);
        }
        let (cx, cy) = kodak::hardest_window(&ests, &truth, a.crop, a.border);
        let strip_name = format!("{stem}.png");
        let mut panels: Vec<&Plane> = vec![&fb.mosaic.plane];
        if let Some(p) = best_plane {
            panels.push(p);
        }
        panels.push(&mim);
        panels.push(&truth);
        kodak::write_strip(&a.strips.join(&strip_name), &panels, cx, cy, a.crop, 2)?;
        kodak::write_gray_png(&a.out.join(format!("{stem}_mimizan.png")), &mim)?;
        kodak::write_gray_png(&a.out.join(format!("{stem}_truth.png")), &truth)?;
        if let Some(p) = best_plane {
            kodak::write_gray_png(&a.out.join(format!("{stem}_best_demosaic.png")), p)?;
        }

        let line: Vec<String> = METHODS
            .iter()
            .zip(&demosaic)
            .map(|(m, q)| match q {
                Some(q) => format!("{} {:.2}", m.name, q.psnr_db),
                None => format!("{} -", m.name),
            })
            .collect();
        eprintln!(
            "{stem}: {} | published {:.2} (fixed {:.2}, block mask {:.2}){}",
            line.join(" | "),
            q_mim.psnr_db,
            q_fixed.psnr_db,
            q_block.psnr_db,
            q_sharp.map(|q| format!(" | pixel-sharp {:.2}", q.psnr_db)).unwrap_or_default()
        );

        images.push(ImageResult {
            stem,
            width: w,
            height: h,
            demosaic,
            mimizan_fixed: q_fixed,
            mimizan_block: q_block,
            mimizan: q_mim,
            mimizan_pixel_sharp: q_sharp,
            best: best_idx,
            crop: (cx, cy),
            strip: strip_name,
        });
    }

    let report = Report {
        phase: phase.name().to_string(),
        border: a.border,
        crop: a.crop,
        scale: a.scale,
        blur: a.blur,
        from_raw: !a.raw.is_empty(),
        tools,
        images,
    };
    mimizan_core::outfile::write_bytes(
        &a.out.join("kodak.json"),
        serde_json::to_string_pretty(&report)?.as_bytes(),
    )?;
    let strips_rel = pathdiff(&a.strips, a.report.parent().unwrap_or(Path::new(".")));
    mimizan_core::outfile::write_bytes(&a.report, markdown(&report, &strips_rel).as_bytes())?;
    println!("wrote {} and {} strips in {}", a.report.display(), report.images.len(), a.strips.display());
    Ok(())
}

/// `target` relative to `base` for simple sibling/child layouts (both relative
/// to the working directory). Falls back to `target` as given.
fn pathdiff(target: &Path, base: &Path) -> PathBuf {
    if let Ok(rel) = target.strip_prefix(base) {
        return rel.to_path_buf();
    }
    let base_parts: Vec<_> = base.components().collect();
    let target_parts: Vec<_> = target.components().collect();
    let common = base_parts.iter().zip(&target_parts).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in common..base_parts.len() {
        out.push("..");
    }
    for c in &target_parts[common..] {
        out.push(c);
    }
    out
}

/// Mean of the values, `None` of an empty sequence.
fn mean(vals: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = vals.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / n as f64)
}

fn fmt(v: Option<f64>, prec: usize) -> String {
    v.map(|x| format!("{x:.prec$}")).unwrap_or_else(|| "–".into())
}

/// Did every picture fall back to the bilinear baseline as "best"? Then the
/// report must not speak of external demosaicers.
fn only_bilinear(r: &Report) -> bool {
    r.images.iter().all(|im| im.best.is_none_or(|i| METHODS[i].tool == Tool::Bilinear))
}

fn markdown(r: &Report, strips_rel: &Path) -> String {
    let mut s = String::new();
    if r.from_raw {
        s.push_str("# Fake-Bayer benchmark on real RAW files\n\n");
        s.push_str(
            "Generated by `mimizan bench kodak --raw`. Each RAW is decoded and channel-balanced as the pipeline does \
             it, then every 2×2 CFA cell is binned to one RGB pixel (R and B measured, G the mean of the two \
             measured greens): a half-size picture in which every channel of every pixel was measured, from the \
             real lens, the real sensor and its real noise. That picture is the ground truth and is sampled through an ",
        );
        s.push_str(&format!("{} Bayer pattern again, quantised to 16 bit. ", r.phase));
        s.push_str(
            "Relative to the new pixel grid the content is about twice as sharp as the camera saw it, so this \
             sits between the pixel-sharp and the band-limited Kodak conditions, with real noise added. ",
        );
    } else {
        s.push_str("# Kodak fake-Bayer benchmark\n\n");
        s.push_str(
            "Generated by `mimizan bench kodak`. The 24 Kodak PhotoCD pictures (768×512, 8-bit sRGB, film scans \
             without CFA artefacts) are linearised, sampled through an ",
        );
        s.push_str(&format!("{} Bayer pattern and quantised to 16 bit. ", r.phase));
    }
    if r.from_raw && r.scale > 1 {
        s.push_str(&format!(
            "**Condition: binned, then {0}× magnified (Lanczos-3) before mosaicking**, so the ground truth has the \
             camera's own pixel count and its content is band-limited to 1/{0} of Nyquist: real lens, real noise, \
             and the sharpness the camera actually delivers, not twice it. ",
            r.scale
        ));
    } else if !r.from_raw && r.scale > 1 {
        s.push_str(&format!(
            "**Condition: {0}× magnified (Lanczos-3) before mosaicking**, so the content is band-limited to \
             1/{0} of Nyquist, the situation a lens and sensor produce (a real sensor never sees pixel-sharp \
             colour edges). ",
            r.scale
        ));
    } else if !r.from_raw && r.blur > 0.0 {
        let mtf50 = (2.0f64.ln() / (2.0 * std::f64::consts::PI.powi(2) * r.blur * r.blur)).sqrt();
        s.push_str(&format!(
            "**Condition: lens-like**, the pictures blurred with a Gaussian of σ = {:.2} px before mosaicking \
             (MTF50 at {:.2} c/px, MTF at Nyquist {:.0} %), the shape of a lens and pixel-aperture MTF: content \
             reaches Nyquist, attenuated, instead of stopping at half of it. ",
            r.blur,
            mtf50,
            100.0 * (-2.0 * std::f64::consts::PI.powi(2) * r.blur * r.blur * 0.25).exp()
        ));
    } else if !r.from_raw {
        s.push_str(
            "**Condition: pixel-sharp**, the pictures as they are, the convention of the demosaicing literature \
             (colour edges one pixel wide, which no lens delivers). ",
        );
    }
    s.push_str(
        "The identical mosaic goes to Mimizan and, as a DNG, to the external demosaicers. \
         Their RGB output is reduced with the same weights as the ground truth, `(R + 2G + B)/4` \
         (Mimizan's `Native` mix), so every number measures reconstruction of the luminance only: \
         no tone curve, no sharpening, no noise reduction anywhere.\n\n",
    );
    s.push_str(&format!(
        "Metrics on sRGB-encoded 8-bit-scale values, {} px border excluded: PSNR in dB and SSIM \
         (Gaussian 11×11, σ = 1.5). Higher is better. {}\n\n",
        r.border,
        if r.from_raw {
            "The mosaic reaches Mimizan with the camera's noise model, so the block mask works as in production."
        } else {
            "The mosaic reaches Mimizan with a noise model of the 8-bit quantisation only \
             (`σ ≈ 2.2·10⁻³·√s + 10⁻⁴`), so the block mask treats film grain as signal."
        }
    ));
    s.push_str("Converters:\n\n");
    for (name, v) in &r.tools {
        match v {
            Some(v) => s.push_str(&format!("- `{name}`: {v}\n")),
            None => s.push_str(&format!(
                "- `{name}`: not installed when this report was generated, columns empty\n"
            )),
        }
    }
    s.push_str("\nlibraw: `dcraw_emu -4 -o 0 -r 1 1 1 1 -c 0 -H 0 -q N` (linear 16-bit, camera channels, unit balance). \
                RawTherapee: `rawtherapee-cli -n -b16 -p <neutral profile with the demosaicer>`, sRGB transfer curve inverted on read. \
                Both were verified to return the source channels unchanged on a smooth picture.\n\n");

    let n = r.images.len();
    let header_methods: Vec<&str> = METHODS.iter().map(|m| m.name).collect();

    // PSNR table
    s.push_str("## PSNR (dB, luminance)\n\n");
    s.push_str(&format!(
        "| Picture | {} | Mimizan fixed | Mimizan block mask | Mimizan |\n",
        header_methods.join(" | ")
    ));
    s.push_str(&format!("|---|{}---|---|---|\n", "---|".repeat(METHODS.len())));
    for im in &r.images {
        let cols: Vec<String> = im.demosaic.iter().map(|q| fmt(q.map(|q| q.psnr_db), 2)).collect();
        let best_ext = im.best.and_then(|i| im.demosaic[i].map(|q| q.psnr_db));
        let bold = |v: f64| {
            if best_ext.is_some_and(|b| v >= b) {
                format!("**{v:.2}**")
            } else {
                format!("{v:.2}")
            }
        };
        s.push_str(&format!(
            "| {} | {} | {:.2} | {:.2} | {} |\n",
            im.stem,
            cols.join(" | "),
            im.mimizan_fixed.psnr_db,
            im.mimizan_block.psnr_db,
            bold(im.mimizan.psnr_db)
        ));
    }
    let means: Vec<String> = (0..METHODS.len())
        .map(|i| fmt(mean(r.images.iter().filter_map(|im| im.demosaic[i].map(|q| q.psnr_db))), 2))
        .collect();
    s.push_str(&format!(
        "| **mean ({n})** | {} | {:.2} | {:.2} | **{:.2}** |\n\n",
        means.iter().map(|m| format!("**{m}**")).collect::<Vec<_>>().join(" | "),
        mean(r.images.iter().map(|im| im.mimizan_fixed.psnr_db)).unwrap_or(f64::NAN),
        mean(r.images.iter().map(|im| im.mimizan_block.psnr_db)).unwrap_or(f64::NAN),
        mean(r.images.iter().map(|im| im.mimizan.psnr_db)).unwrap_or(f64::NAN)
    ));
    let reference = if only_bilinear(r) {
        "the bilinear baseline (no external converter ran)"
    } else {
        "the best external demosaicer"
    };
    s.push_str(&format!("Bold in the Mimizan column: at least as good as {reference} on that picture.\n\n"));

    // SSIM table
    s.push_str("## SSIM (luminance)\n\n");
    s.push_str(&format!(
        "| Picture | {} | Mimizan fixed | Mimizan block mask | Mimizan |\n",
        header_methods.join(" | ")
    ));
    s.push_str(&format!("|---|{}---|---|---|\n", "---|".repeat(METHODS.len())));
    for im in &r.images {
        let cols: Vec<String> = im.demosaic.iter().map(|q| fmt(q.map(|q| q.ssim), 4)).collect();
        s.push_str(&format!(
            "| {} | {} | {:.4} | {:.4} | {:.4} |\n",
            im.stem,
            cols.join(" | "),
            im.mimizan_fixed.ssim,
            im.mimizan_block.ssim,
            im.mimizan.ssim
        ));
    }
    let means: Vec<String> = (0..METHODS.len())
        .map(|i| fmt(mean(r.images.iter().filter_map(|im| im.demosaic[i].map(|q| q.ssim))), 4))
        .collect();
    s.push_str(&format!(
        "| **mean ({n})** | {} | {:.4} | {:.4} | **{:.4}** |\n\n",
        means.iter().map(|m| format!("**{m}**")).collect::<Vec<_>>().join(" | "),
        mean(r.images.iter().map(|im| im.mimizan_fixed.ssim)).unwrap_or(f64::NAN),
        mean(r.images.iter().map(|im| im.mimizan_block.ssim)).unwrap_or(f64::NAN),
        mean(r.images.iter().map(|im| im.mimizan.ssim)).unwrap_or(f64::NAN)
    ));

    // Wins
    let mut wins = 0;
    let mut compared = 0;
    for im in &r.images {
        if let Some(b) = im.best.and_then(|i| im.demosaic[i]) {
            compared += 1;
            if im.mimizan.psnr_db >= b.psnr_db {
                wins += 1;
            }
        }
    }
    if compared > 0 {
        s.push_str(&format!(
            "Mimizan is at or above {reference} on {wins} of {compared} pictures (PSNR). \
             \"Mimizan\" is the default pipeline (`--mask dubois`: pixel-adaptive weighting of the two C2 copies \
             and of two direction-dependent C1 bands, elongated pass bands). \"Mimizan fixed\" is the same \
             separation with square 0.15 c/px bands and the two C2 copies averaged (`--mask off`); \
             \"Mimizan block mask\" is the fixed separation with the 64 px block-spectrum mask (`--mask adaptive`). \
             The differences between the three columns are what the adaptive steps contribute. \
             Every Mimizan pixel is a fixed-weight sum of measured values; nothing is computed from a model \
             of the picture.\n\n"
        ));
    }

    // Gallery
    s.push_str("## Crops\n\n");
    s.push_str(&format!(
        "Each strip: **mosaic** as the sensor records it (grey, CFA pattern visible) · **{reference} → mono** · \
         **Mimizan** · **ground truth**. {0}×{0} px window at 2× (nearest neighbour), chosen automatically as the region \
         with the largest combined error of the two estimates, i.e. the hardest spot for both, not a hand-picked win.\n\n",
        r.crop
    ));
    for im in &r.images {
        let best_name = im.best.map(|i| METHODS[i].name).unwrap_or("–");
        let best_psnr = fmt(im.best.and_then(|i| im.demosaic[i].map(|q| q.psnr_db)), 2);
        s.push_str(&format!(
            "### {}\n\nMosaic · {} ({} dB) · Mimizan ({:.2} dB) · ground truth — window at ({}, {})\n\n![{}]({})\n\n",
            im.stem,
            best_name,
            best_psnr,
            im.mimizan.psnr_db,
            im.crop.0,
            im.crop.1,
            im.stem,
            strips_rel.join(&im.strip).display()
        ));
    }
    s.push_str("Kodak pictures: released by Eastman Kodak for unrestricted use; copies at <https://r0k.us/graphics/kodak/> \
                and <https://github.com/lemire/kodakimagecollection>.\n");
    if r.images.iter().any(|im| im.mimizan_pixel_sharp.is_some()) {
        s.push_str(&pixel_sharp_luminance(r));
    }
    s
}

/// The sixteen demosaicers, bilinear excluded. A method is ahead on a picture
/// when its PSNR is at or above every one of them that ran.
fn ahead_of_sixteen(psnr: f64, demosaic: &[Option<Quality>]) -> bool {
    let mut any = false;
    for q in demosaic.iter().skip(1).flatten() {
        any = true;
        if psnr < q.psnr_db {
            return false;
        }
    }
    any
}

fn pixel_sharp_luminance(r: &Report) -> String {
    let n = r.images.len();
    let mut s = String::new();
    s.push_str("\n## Pixel-sharp bands beside the published separation\n\n");
    s.push_str(
        "Luminance `(R+2G+B)/4`, sRGB 0..255, the same border. \
         Ahead is the number of pictures at or above every one of the sixteen demosaicers \
         (bilinear excluded). The published separation is the default column above.\n\n",
    );
    s.push_str("| Picture | published | pixel-sharp | best of 16 |\n|---|---|---|---|\n");
    let mut pub_ahead = 0;
    let mut sharp_ahead = 0;
    for im in &r.images {
        let sharp = im.mimizan_pixel_sharp.expect("section is only built when the bands were scored");
        if ahead_of_sixteen(im.mimizan.psnr_db, &im.demosaic) {
            pub_ahead += 1;
        }
        if ahead_of_sixteen(sharp.psnr_db, &im.demosaic) {
            sharp_ahead += 1;
        }
        let best = im
            .demosaic
            .iter()
            .enumerate()
            .skip(1)
            .filter_map(|(i, q)| q.map(|q| (q.psnr_db, METHODS[i].name)))
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let best = best.map(|(v, name)| format!("{name} {v:.2}")).unwrap_or_else(|| "–".into());
        s.push_str(&format!(
            "| {} | {:.2} | {:.2} | {best} |\n",
            im.stem, im.mimizan.psnr_db, sharp.psnr_db
        ));
    }
    let published = mean(r.images.iter().map(|im| im.mimizan.psnr_db)).unwrap_or(f64::NAN);
    let sharp = mean(r.images.iter().filter_map(|im| im.mimizan_pixel_sharp.map(|q| q.psnr_db))).unwrap_or(f64::NAN);
    s.push_str(&format!(
        "| **mean ({n})** | **{published:.2}** | **{sharp:.2}** | |\n\n"
    ));
    s.push_str(&format!(
        "Published separation ahead on {pub_ahead} of {n}. Pixel-sharp bands ahead on {sharp_ahead} of {n}.\n"
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::{rt_profile, Method, Tool, METHODS};

    /// The five demosaicers in the program, named as the measurement ran them.
    /// DCB on that list is RawTherapee's; libraw's DCB is a different program
    /// and stays a different column.
    #[test]
    fn the_five_are_the_converters_the_paper_names() {
        let five = [
            ("AMaZE (RawTherapee)", Tool::RawTherapee("amaze")),
            ("RCD (RawTherapee)", Tool::RawTherapee("rcd")),
            ("LMMSE (RawTherapee)", Tool::RawTherapee("lmmse")),
            ("DCB (RawTherapee)", Tool::RawTherapee("dcb")),
            ("DHT (libraw)", Tool::Libraw(11)),
        ];
        for (name, tool) in five {
            let found = METHODS.iter().find(|m| m.name == name);
            assert_eq!(found.map(|m| m.tool), Some(tool), "{name}");
        }
        assert_eq!(METHODS.iter().find(|m| m.name == "DCB (libraw)").map(|m| m.tool), Some(Tool::Libraw(4)));
        let external: Vec<&Method> = METHODS.iter().filter(|m| m.tool != Tool::Bilinear).collect();
        assert_eq!(external.len(), 16, "the paper's sixteen, bilinear apart");
    }

    /// The profile the measurement handed RawTherapee. Sharpening and the
    /// tone curve stay off. DCB and LMMSE keep the iteration counts written
    /// here; changing them would be a different measurement.
    #[test]
    fn the_rawtherapee_profile_measures_the_demosaicer_alone() {
        let p = rt_profile("dcb");
        assert!(p.contains("Method=dcb\n"), "{p}");
        assert!(p.contains("[Sharpening]\nEnabled=false\n"), "{p}");
        assert!(p.contains("[SharpenEdge]\nEnabled=false\n"), "{p}");
        assert!(p.contains("[SharpenMicro]\nEnabled=false\n"), "{p}");
        assert!(p.contains("[Impulse Denoising]\nEnabled=false\n"), "{p}");
        assert!(p.contains("[Directional Pyramid Denoising]\nEnabled=false\n"), "{p}");
        assert!(p.contains("[Defringing]\nEnabled=false\n"), "{p}");
        assert!(p.contains("ToneCurve=false\n"), "{p}");
        assert!(p.contains("InputProfile=(none)\n"), "{p}");
        assert!(p.contains("CA=false\n"), "{p}");
        assert!(p.contains("DCBIterations=2\nDCBEnhance=true\nLMMSEIterations=2\n"), "{p}");
        assert!(p.contains("CcSteps=0\n"), "{p}");
        assert_eq!(rt_profile("lmmse").matches("Method=lmmse\n").count(), 1);
    }

    /// The saved RawTherapee and LibRaw files, the DNGs, and the separation
    /// against the Kodak JSON. Nothing here calls a converter again. The
    /// published plate is the weighted sum from 16 November 2026, before a
    /// negative channel was lifted; that later mix is checked to still differ.
    /// Ignored because `out/` is local and not in git; run it before publishing
    /// the Bayer pages.
    #[test]
    #[ignore = "local Kodak measurement under out/final and out/check-2026-11-16"]
    fn saved_measurement_matches_the_files_and_the_paper() {
        use mimizan_core::cfa::BayerPhase;
        use mimizan_core::kodak::{self, colour_quality, quality};
        use mimizan_core::mix::{mix, Weights};
        use mimizan_core::plate::{mix_plate, PlateWeights};
        use mimizan_core::separate::{separate, SeparateParams};
        use mimizan_core::synth::Rgb;
        use std::path::PathBuf;

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        // Set to a directory to write the six comparison pages after the checks pass.
        let pages = std::env::var_os("MIMIZAN_BAYER_PAGES").map(PathBuf::from);
        let mut all_straddles: Vec<String> = Vec::new();
        let mut plate_file_gap: Vec<(f64, String)> = Vec::new();
        let mut plate_now_means: Vec<(&str, f64)> = Vec::new();
        let images = root.join("testdata/kodak");
        let phase = BayerPhase::RGGB;

        // Paper §7.2, the default column and the two demosaicers it names.
        let mono = [
            ("sharp", 1usize, 0.0f64, 37.29f64, 34.60f64, 0usize),
            ("lens", 1, 0.75, 51.59, 43.95, 9),
            ("x2", 2, 0.0, 51.83, 44.02, 24),
        ];
        // docs/PLATE.md. The x2 DHT row is in the local report and not in that short table.
        let plate_pub = [
            ("plate_sharp", 33.46f64, 33.57, 36.57, 31.70, 0usize),
            ("plate_lens", 44.98, 47.16, 51.83, 41.92, 3),
            ("plate_x2", 47.24, 48.37, 53.09, 44.62, 22),
        ];

        for (cond, scale, blur, mim_pub, fixed_pub, wins_pub) in mono {
            let doc: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(root.join(format!("out/final/{cond}/kodak.json"))).unwrap(),
            )
            .unwrap();
            assert_eq!(doc["scale"].as_u64().unwrap() as usize, scale);
            assert!((doc["blur"].as_f64().unwrap() - blur).abs() < 1e-12);
            assert_eq!(doc["border"].as_u64().unwrap(), 16);
            assert_eq!(doc["phase"].as_str().unwrap(), "RGGB");
            let ims = doc["images"].as_array().unwrap();
            assert_eq!(ims.len(), 24);

            let mean =
                |key: &str| ims.iter().map(|im| im[key]["psnr_db"].as_f64().unwrap()).sum::<f64>() / 24.0;
            assert_eq!(round2(mean("mimizan")), mim_pub, "{cond} mimizan");
            assert_eq!(round2(mean("mimizan_fixed")), fixed_pub, "{cond} fixed");
            let paper_named = [
                ("sharp", "LMMSE (RawTherapee)", 43.09f64),
                ("sharp", "AMaZE (RawTherapee)", 40.72),
                ("lens", "DCB (RawTherapee)", 51.47),
                ("lens", "RCD (RawTherapee)", 50.59),
                ("x2", "DCB (RawTherapee)", 49.13),
                ("x2", "RCD (RawTherapee)", 48.88),
            ];
            for (c, name, published) in paper_named {
                if c != cond {
                    continue;
                }
                let i = METHODS.iter().position(|m| m.name == name).unwrap();
                let m =
                    ims.iter().map(|im| im["demosaic"][i]["psnr_db"].as_f64().unwrap()).sum::<f64>() / 24.0;
                assert_eq!(round2(m), published, "{cond} {name}");
            }

            let mut wins = 0usize;
            let mut false_wins = 0usize;
            // `mix_plate` now lifts a negative channel. The published plate
            // is the weighted sum from before that step (16 November 2026).
            let mut plate_now = 0.0f64;
            let mut straddles: Vec<String> = Vec::new();
            let mut luma_pics: Vec<serde_json::Value> = Vec::new();
            let mut plate_pics: Vec<serde_json::Value> = Vec::new();
            if let Some(pages) = &pages {
                let luma = page_dir(pages, luma_rel(cond));
                let plate = page_dir(pages, &plate_rel(cond));
                std::fs::create_dir_all(luma.join("img")).unwrap();
                std::fs::create_dir_all(luma.join("raw")).unwrap();
                std::fs::create_dir_all(plate.join("img")).unwrap();
            }
            for im in ims {
                let stem = im["stem"].as_str().unwrap();
                let mm = im["mimizan"]["psnr_db"].as_f64().unwrap();
                let scores: Vec<(f64, bool)> = METHODS
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.tool != Tool::Bilinear)
                    .map(|(i, m)| {
                        let five = matches!(
                            m.name,
                            "AMaZE (RawTherapee)"
                                | "RCD (RawTherapee)"
                                | "LMMSE (RawTherapee)"
                                | "DCB (RawTherapee)"
                                | "DHT (libraw)"
                        );
                        (im["demosaic"][i]["psnr_db"].as_f64().unwrap(), five)
                    })
                    .collect();
                let best16 = scores.iter().map(|s| s.0).fold(f64::NEG_INFINITY, f64::max);
                let best5 = scores.iter().filter(|s| s.1).map(|s| s.0).fold(f64::NEG_INFINITY, f64::max);
                let beat16 = mm >= best16;
                let beat5 = mm >= best5;
                if beat16 {
                    wins += 1;
                }
                if beat5 && !beat16 {
                    false_wins += 1;
                    eprintln!("{cond} {stem}: ahead of the five, behind another of the sixteen");
                }

                let file = images.join(format!("{stem}.png"));
                let (rgb, samples) = prepare(&file, scale, blur, phase, stem);
                let dir = root.join(format!("out/final/{cond}"));
                let (cfa, stored) = dng_samples(&dir.join(format!("{stem}.dng")));
                assert_eq!(cfa, vec![0, 1, 1, 2], "{stem} CFA");
                assert_eq!(stored, samples, "{cond} {stem}: DNG is not the mosaic this code writes");
                let truth = rgb.luminance();
                assert_eq!(
                    gray_png(&dir.join(format!("{stem}_truth.png"))),
                    gray_of(&truth),
                    "{cond} {stem}: truth png"
                );

                for (name, file) in [
                    ("AMaZE (RawTherapee)", format!("{stem}.amaze.png")),
                    ("RCD (RawTherapee)", format!("{stem}.rcd.png")),
                    ("LMMSE (RawTherapee)", format!("{stem}.lmmse.png")),
                    ("DCB (RawTherapee)", format!("{stem}.dcb.png")),
                    ("DHT (libraw)", format!("{stem}.dng.q11.ppm")),
                ] {
                    let i = METHODS.iter().position(|m| m.name == name).unwrap();
                    let est = if file.ends_with(".ppm") {
                        kodak::read_ppm16(&dir.join(&file)).unwrap()
                    } else {
                        kodak::read_rgb_png(&dir.join(&file), true).unwrap()
                    };
                    let mono = est.luminance();
                    let q = quality(&mono, &truth, 16);
                    let stored_q = im["demosaic"][i]["psnr_db"].as_f64().unwrap();
                    assert!(
                        (q.psnr_db - stored_q).abs() < 1e-6,
                        "{cond} {stem} {name}: file {:.6} json {:.6}",
                        q.psnr_db,
                        stored_q
                    );
                    if let Some(pages) = &pages {
                        let dest = page_dir(pages, luma_rel(cond))
                            .join("img")
                            .join(format!("{stem}-{}.png", five_key(name).unwrap()));
                        kodak::write_gray_png(&dest, &mono).unwrap();
                    }
                }

                let sep =
                    separate(&samples_mosaic_of(&rgb, phase, stem), &SeparateParams::default()).unwrap();
                let mim = mix(&sep, &Weights::default());
                let q = quality(&mim, &truth, 16);
                assert!(
                    (q.psnr_db - mm).abs() < 1e-6,
                    "{cond} {stem}: today's separation {:.6} json {:.6}",
                    q.psnr_db,
                    mm
                );
                assert_eq!(
                    gray_png(&dir.join(format!("{stem}_mimizan.png"))),
                    gray_of(&mim),
                    "{cond} {stem}: mimizan png is not today's default"
                );

                let plate_name = match cond {
                    "sharp" => "plate_sharp",
                    "lens" => "plate_lens",
                    "x2" => "plate_x2",
                    _ => unreachable!(),
                };
                let plate_doc: serde_json::Value = serde_json::from_str(
                    &std::fs::read_to_string(
                        root.join(format!("out/check-2026-11-16/{plate_name}/plate.json")),
                    )
                    .unwrap(),
                )
                .unwrap();
                let pim = plate_doc["images"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|p| p["stem"].as_str() == Some(stem))
                    .unwrap();
                let weights = PlateWeights::channels().weights();
                let measured =
                    Rgb { r: mix(&sep, &weights[0]), g: mix(&sep, &weights[1]), b: mix(&sep, &weights[2]) };
                let cq = colour_quality(&measured, &rgb, 16);
                let stored_c = pim["plate"]["cpsnr_db"].as_f64().unwrap();
                assert!(
                    (cq.cpsnr_db - stored_c).abs() < 1e-6,
                    "{cond} {stem}: measured plate {:.6} json {:.6}",
                    cq.cpsnr_db,
                    stored_c
                );
                for (got, key) in
                    [(cq.psnr_r_db, "psnr_r_db"), (cq.psnr_g_db, "psnr_g_db"), (cq.psnr_b_db, "psnr_b_db")]
                {
                    let exp = pim["plate"][key].as_f64().unwrap();
                    assert!((got - exp).abs() < 1e-6, "{cond} {stem} plate {key}");
                }
                let [r, g, b] = mix_plate(&sep, &PlateWeights::channels());
                plate_now += colour_quality(&Rgb { r, g, b }, &rgb, 16).cpsnr_db;
                if let Some(pages) = &pages {
                    let luma = page_dir(pages, luma_rel(cond));
                    let plate = page_dir(pages, &plate_rel(cond));
                    std::fs::copy(
                        dir.join(format!("{stem}.dng")),
                        luma.join("raw").join(format!("{stem}.dng")),
                    )
                    .unwrap();
                    kodak::write_gray_png(&luma.join("img").join(format!("{stem}-original.png")), &truth)
                        .unwrap();
                    kodak::write_gray_png(&luma.join("img").join(format!("{stem}-mimizan.png")), &mim)
                        .unwrap();
                    write_rgb_png(&plate.join("img").join(format!("{stem}-original.png")), &rgb);
                    write_rgb_png(&plate.join("img").join(format!("{stem}-plate.png")), &measured);
                }
                let mut drawn_colour = serde_json::Map::new();
                // The five colour files are the plate's demosaicers too: same mosaic, same read.
                for (name, file) in [
                    ("AMaZE (RawTherapee)", format!("{stem}.amaze.png")),
                    ("RCD (RawTherapee)", format!("{stem}.rcd.png")),
                    ("LMMSE (RawTherapee)", format!("{stem}.lmmse.png")),
                    ("DCB (RawTherapee)", format!("{stem}.dcb.png")),
                    ("DHT (libraw)", format!("{stem}.dng.q11.ppm")),
                ] {
                    let names = plate_doc["methods"].as_array().unwrap();
                    let i = names.iter().position(|n| n.as_str() == Some(name)).unwrap();
                    let est = if file.ends_with(".ppm") {
                        kodak::read_ppm16(&dir.join(&file)).unwrap()
                    } else {
                        kodak::read_rgb_png(&dir.join(&file), true).unwrap()
                    };
                    let cq = colour_quality(&est, &rgb, 16);
                    let stored_q = pim["demosaic"][i]["cpsnr_db"].as_f64().unwrap();
                    let d = (cq.cpsnr_db - stored_q).abs();
                    if d > 1e-6 {
                        plate_file_gap.push((
                            d,
                            format!("{cond} {stem} {name}: file {:.6} json {:.6}", cq.cpsnr_db, stored_q),
                        ));
                    }
                    for (got, key) in [
                        (cq.cpsnr_db, "cpsnr_db"),
                        (cq.psnr_r_db, "psnr_r_db"),
                        (cq.psnr_g_db, "psnr_g_db"),
                        (cq.psnr_b_db, "psnr_b_db"),
                    ] {
                        let exp = pim["demosaic"][i][key].as_f64().unwrap();
                        if round2(got) != round2(exp) {
                            straddles.push(format!(
                                "{cond} {stem} {name} {key}: file {got:.6} ({:.2}) json {exp:.6} ({:.2})",
                                round2(got),
                                round2(exp)
                            ));
                        }
                    }
                    if let Some(pages) = &pages {
                        drawn_colour.insert(five_key(name).unwrap().to_string(), colour_json(cq));
                        let dest = page_dir(pages, &plate_rel(cond))
                            .join("img")
                            .join(format!("{stem}-{}.png", five_key(name).unwrap()));
                        write_rgb_png(&dest, &est);
                    }
                }
                if pages.is_some() {
                    let mut sixteen = Vec::new();
                    for (i, m) in METHODS.iter().enumerate() {
                        assert_eq!(plate_doc["methods"][i].as_str().unwrap(), m.name);
                        if m.tool == Tool::Bilinear {
                            continue;
                        }
                        sixteen.push(im["demosaic"][i]["psnr_db"].as_f64().unwrap());
                    }
                    luma_pics.push(serde_json::json!({
                        "name": stem,
                        "width": rgb.width(),
                        "height": rgb.height(),
                        "mimizan": mm,
                        "amaze": im["demosaic"][METHODS.iter().position(|m| m.name == "AMaZE (RawTherapee)").unwrap()]["psnr_db"].as_f64().unwrap(),
                        "rcd": im["demosaic"][METHODS.iter().position(|m| m.name == "RCD (RawTherapee)").unwrap()]["psnr_db"].as_f64().unwrap(),
                        "lmmse": im["demosaic"][METHODS.iter().position(|m| m.name == "LMMSE (RawTherapee)").unwrap()]["psnr_db"].as_f64().unwrap(),
                        "dcb": im["demosaic"][METHODS.iter().position(|m| m.name == "DCB (RawTherapee)").unwrap()]["psnr_db"].as_f64().unwrap(),
                        "dht": im["demosaic"][METHODS.iter().position(|m| m.name == "DHT (libraw)").unwrap()]["psnr_db"].as_f64().unwrap(),
                        "sixteen": sixteen,
                    }));
                    let mut plate_sixteen = Vec::new();
                    for (i, m) in METHODS.iter().enumerate() {
                        if m.tool == Tool::Bilinear {
                            continue;
                        }
                        if let Some(key) = five_key(m.name) {
                            plate_sixteen.push(drawn_colour[key].clone());
                        } else {
                            let q = &pim["demosaic"][i];
                            plate_sixteen.push(serde_json::json!({
                                "cpsnr": q["cpsnr_db"].as_f64().unwrap(),
                                "r": q["psnr_r_db"].as_f64().unwrap(),
                                "g": q["psnr_g_db"].as_f64().unwrap(),
                                "b": q["psnr_b_db"].as_f64().unwrap(),
                            }));
                        }
                    }
                    plate_pics.push(serde_json::json!({
                        "name": stem,
                        "width": rgb.width(),
                        "height": rgb.height(),
                        "plate": colour_json(cq),
                        "amaze": drawn_colour["amaze"],
                        "rcd": drawn_colour["rcd"],
                        "lmmse": drawn_colour["lmmse"],
                        "dcb": drawn_colour["dcb"],
                        "dht": drawn_colour["dht"],
                        "sixteen": plate_sixteen,
                    }));
                }
            }
            if let Some(pages) = &pages {
                let names: Vec<&str> =
                    METHODS.iter().filter(|m| m.tool != Tool::Bilinear).map(|m| m.name).collect();
                let luma_doc = serde_json::json!({
                    "family": "luminance",
                    "condition": cond,
                    "border": 16,
                    "sixteenNames": names,
                    "pictures": luma_pics,
                });
                let plate_doc = serde_json::json!({
                    "family": "plate",
                    "condition": cond,
                    "border": 16,
                    "sixteenNames": names,
                    "pictures": plate_pics,
                });
                std::fs::write(
                    page_dir(pages, luma_rel(cond)).join("images.json"),
                    serde_json::to_string_pretty(&luma_doc).unwrap(),
                )
                .unwrap();
                std::fs::write(
                    page_dir(pages, &plate_rel(cond)).join("images.json"),
                    serde_json::to_string_pretty(&plate_doc).unwrap(),
                )
                .unwrap();
            }
            assert_eq!(wins, wins_pub, "{cond}: pictures at or above every one of the sixteen");
            assert_eq!(false_wins, 0, "{cond}: the five must not hide a loss to the other eleven");
            let now_mean = plate_now / 24.0;
            let published_plate = match cond {
                "sharp" => 33.46,
                "lens" => 44.98,
                "x2" => 47.24,
                _ => unreachable!(),
            };
            plate_now_means.push((cond, now_mean));
            eprintln!("{cond}: plate as the program mixes it now {now_mean:.4}, published table {published_plate:.2}");
            assert!(
                (now_mean - published_plate).abs() > 0.005,
                "{cond}: lifting a negative channel no longer moves the published plate ({now_mean:.4})"
            );
            all_straddles.extend(straddles);
        }

        for (dir, c, r, g, b, wins_pub) in plate_pub {
            let doc: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(root.join(format!("out/check-2026-11-16/{dir}/plate.json")))
                    .unwrap(),
            )
            .unwrap();
            let ims = doc["images"].as_array().unwrap();
            assert_eq!(ims.len(), 24);
            let mean =
                |key: &str| ims.iter().map(|im| im["plate"][key].as_f64().unwrap()).sum::<f64>() / 24.0;
            assert_eq!(round2(mean("cpsnr_db")), c, "{dir} cpsnr");
            assert_eq!(round2(mean("psnr_r_db")), r, "{dir} R");
            assert_eq!(round2(mean("psnr_g_db")), g, "{dir} G");
            assert_eq!(round2(mean("psnr_b_db")), b, "{dir} B");
            let names = doc["methods"].as_array().unwrap();
            let mut wins = 0usize;
            for im in ims {
                let mm = im["plate"]["cpsnr_db"].as_f64().unwrap();
                let best = (0..names.len())
                    .filter(|i| names[*i].as_str() != Some("Bilinear") && !im["demosaic"][*i].is_null())
                    .map(|i| im["demosaic"][i]["cpsnr_db"].as_f64().unwrap())
                    .fold(f64::NEG_INFINITY, f64::max);
                if mm >= best {
                    wins += 1;
                }
            }
            assert_eq!(wins, wins_pub, "{dir}");
        }
        plate_file_gap.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let over = plate_file_gap.iter().filter(|(d, _)| *d >= 0.01).count();
        eprintln!(
            "plate files against the November table: {} differ by more than 1e-6, {} by at least 0.01 dB, {} round to another 0.01",
            plate_file_gap.len(),
            over,
            all_straddles.len()
        );
        for (d, line) in plate_file_gap.iter().take(12) {
            eprintln!("  {d:.4} dB  {line}");
        }
        for line in all_straddles.iter().take(12) {
            eprintln!("  round  {line}");
        }
        // The program's later lift of a negative channel is not the published
        // plate. These are the means of that later mix on the same mosaics.
        for (cond, published_now) in [("sharp", 33.35), ("lens", 44.97), ("x2", 47.01)] {
            let got = plate_now_means.iter().find(|(c, _)| *c == cond).unwrap().1;
            assert_eq!(round2(got), published_now, "{cond}: plate after the lift");
        }
        // October's LibRaw files and the November plate table agree except
        // three DHT frames. One of those, kodim18 pixel-sharp, moves 0.011 dB.
        assert!(plate_file_gap.iter().all(|(_, line)| line.contains("DHT (libraw)")));
        assert_eq!(plate_file_gap.len(), 3, "{plate_file_gap:?}");
        assert_eq!(over, 1);
        assert!(plate_file_gap[0].1.starts_with("sharp kodim18 DHT"));
        assert!(plate_file_gap[0].0 < 0.012, "{}", plate_file_gap[0].0);
        assert_eq!(all_straddles.len(), 6, "{all_straddles:?}");
    }

    fn round2(v: f64) -> f64 {
        (v * 100.0).round() / 100.0
    }

    fn prepare(
        file: &std::path::Path,
        scale: usize,
        blur: f64,
        phase: mimizan_core::cfa::BayerPhase,
        stem: &str,
    ) -> (mimizan_core::synth::Rgb, Vec<u16>) {
        use mimizan_core::kodak::{self};
        use mimizan_core::plane::Plane;
        use mimizan_core::synth::Rgb;
        let mut rgb = kodak::load_srgb8(file).unwrap();
        if scale > 1 {
            let up = |p: &Plane| mimizan_core::resize::resize(p, p.width * scale, p.height * scale);
            rgb = Rgb { r: up(&rgb.r), g: up(&rgb.g), b: up(&rgb.b) };
        }
        if blur > 0.0 {
            let bl = |p: &Plane| mimizan_core::usm::gaussian_blur(p, blur);
            rgb = Rgb { r: bl(&rgb.r), g: bl(&rgb.g), b: bl(&rgb.b) };
        }
        let fb = kodak::mosaic_rgb(&rgb, phase, kodak::quantisation_noise(), stem);
        (rgb, fb.samples)
    }

    fn samples_mosaic_of(
        rgb: &mimizan_core::synth::Rgb,
        phase: mimizan_core::cfa::BayerPhase,
        stem: &str,
    ) -> mimizan_core::ingest::Mosaic {
        mimizan_core::kodak::mosaic_rgb(rgb, phase, mimizan_core::kodak::quantisation_noise(), stem).mosaic
    }

    fn gray_of(p: &mimizan_core::plane::Plane) -> Vec<u8> {
        use mimizan_core::kodak::srgb_encode;
        p.data.iter().map(|&v| (srgb_encode(v) * 255.0).round() as u8).collect()
    }

    fn gray_png(path: &std::path::Path) -> Vec<u8> {
        image::open(path).unwrap().to_luma8().into_raw()
    }

    fn dng_samples(path: &std::path::Path) -> (Vec<u8>, Vec<u16>) {
        let b = std::fs::read(path).unwrap();
        let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        assert_eq!(&b[0..4], b"II*\x00", "{}", path.display());
        let ifd = u32_at(4) as usize;
        let n = u16_at(ifd) as usize;
        let mut cfa = Vec::new();
        let mut strip_off = 0usize;
        let mut strip_len = 0usize;
        let mut photometric = 0u16;
        for i in 0..n {
            let e = ifd + 2 + 12 * i;
            let (tag, count, val) = (u16_at(e), u32_at(e + 4), e + 8);
            match tag {
                262 => photometric = u16_at(val),
                273 => strip_off = u32_at(val) as usize,
                279 => strip_len = u32_at(val) as usize,
                33422 => {
                    assert_eq!(count, 4);
                    cfa = b[val..val + 4].to_vec();
                }
                _ => {}
            }
        }
        assert_eq!(photometric, 32803, "{}", path.display());
        assert_eq!(strip_off + strip_len, b.len(), "{}", path.display());
        let samples = (0..strip_len / 2).map(|i| u16_at(strip_off + 2 * i)).collect();
        (cfa, samples)
    }

    fn luma_rel(cond: &str) -> &'static str {
        match cond {
            "lens" => "",
            "sharp" => "pixel",
            "x2" => "x2",
            _ => unreachable!(),
        }
    }

    fn plate_rel(cond: &str) -> String {
        match cond {
            "lens" => "plate".to_string(),
            "sharp" => "plate/pixel".to_string(),
            "x2" => "plate/x2".to_string(),
            _ => unreachable!(),
        }
    }

    fn page_dir(root: &std::path::Path, rel: &str) -> std::path::PathBuf {
        if rel.is_empty() {
            root.to_path_buf()
        } else {
            root.join(rel)
        }
    }

    fn five_key(name: &str) -> Option<&'static str> {
        Some(match name {
            "AMaZE (RawTherapee)" => "amaze",
            "RCD (RawTherapee)" => "rcd",
            "LMMSE (RawTherapee)" => "lmmse",
            "DCB (RawTherapee)" => "dcb",
            "DHT (libraw)" => "dht",
            _ => return None,
        })
    }

    fn colour_json(q: mimizan_core::kodak::ColourQuality) -> serde_json::Value {
        serde_json::json!({ "cpsnr": q.cpsnr_db, "r": q.psnr_r_db, "g": q.psnr_g_db, "b": q.psnr_b_db })
    }

    fn write_rgb_png(path: &std::path::Path, rgb: &mimizan_core::synth::Rgb) {
        use mimizan_core::kodak::srgb_encode;
        let (w, h) = (rgb.width(), rgb.height());
        let mut buf = vec![0u8; w * h * 3];
        for i in 0..w * h {
            buf[3 * i] = (srgb_encode(rgb.r.data[i]) * 255.0).round() as u8;
            buf[3 * i + 1] = (srgb_encode(rgb.g.data[i]) * 255.0).round() as u8;
            buf[3 * i + 2] = (srgb_encode(rgb.b.data[i]) * 255.0).round() as u8;
        }
        image::save_buffer(path, &buf, w as u32, h as u32, image::ColorType::Rgb8).unwrap();
    }
}
