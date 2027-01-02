//! `mimizan`: the command-line front end of Mimizan Lab.

mod calibrate;
mod cmd;
mod kodak;
mod measure;
mod plate_bench;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

// Full-resolution f64 planes are ~200 MB each; glibc hands such blocks straight
// back to the kernel on free, so every new plane pays its page faults again.
// mimalloc keeps and reuses them.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(
    name = "mimizan",
    version,
    about = "Bayer RAW to a linear monochrome negative or a three-colour plate; no demosaic"
)]
struct Cli {
    /// Log level filter (e.g. info, debug, mimizan_core=trace)
    #[arg(long, global = true, default_value = "info")]
    log: String,
    /// Demosaic an X-Trans mosaic on the graphics card (Metal, DirectX 12 or Vulkan). Some
    /// values of the picture come out a step of sixteen bits beside the processor's. Where
    /// no card answers or the card is slower than the processor, the processor does the work
    #[arg(long, global = true)]
    gpu: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print levels, phase, crop and camera of a RAW file
    Info {
        raw: PathBuf,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Write the normalised mosaic as 16-bit linear TIFF (no separation)
    Dump {
        raw: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        /// Replace defective photosites (far outside their same-colour neighbours) by the
        /// neighbour median. Off by default: every photosite stays as measured, the report
        /// counts the defects
        #[arg(long)]
        repair_defects: bool,
        /// Also write a gamma-encoded PNG quick look, downscaled by --preview-scale
        #[arg(long)]
        preview: Option<PathBuf>,
        /// Reduction factor of the quick look
        #[arg(long, default_value_t = 8)]
        preview_scale: usize,
    },
    /// RAW -> linear 16-bit monochrome negative (+ .mask.tif sidecar)
    Negative {
        raw: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        /// Directory with cameras/*.json (auto-picked by make/model)
        #[arg(long, default_value = "cameras")]
        cameras: PathBuf,
        /// Explicit camera file (overrides auto-pick)
        #[arg(long)]
        camera: Option<PathBuf>,
        /// Separation mode: dubois (pixel-adaptive) | adaptive (block mask) | off (fixed).
        /// Without the flag: the recipe's (--recipe), else dubois
        #[arg(long)]
        mask: Option<String>,
        /// Bands of the dubois separation: default.
        /// C1 at 0.116 and 0.284, the ring opened with power 1.20
        /// and the tensor 0.290. Older names (`pixel-sharp`, `compromise`,
        /// `open`) still read, and they are this set.
        /// Without the flag: the recipe's (--recipe), else default
        #[arg(long)]
        bands: Option<String>,
        /// Take chroma that sits at this file's noise floor out of the
        /// separation. Colour above that floor stays. The luminance stays.
        /// Without the flag: the recipe's (--recipe), else off
        #[arg(long)]
        chroma_noise: bool,
        /// Correct geometric lens distortion. Coefficients come from this
        /// file when it carries them; an X-Trans DNG reads them from the
        /// RAF beside it. Otherwise the lens database is used.
        /// The negative stays on the sensor grid; `print` and the linear
        /// export read the corrected picture. Without the flag: the
        /// recipe's (--recipe), else off
        #[arg(long)]
        distortion: bool,
        /// Folder of lensfun XML files. Default: the folder beside the program
        #[arg(long, value_name = "DIR")]
        lensfun: Option<PathBuf>,
        /// Override weights "r,g,b" (sum 1)
        #[arg(long)]
        weights: Option<String>,
        /// Channels --weights refers to: balanced (after --wb) | raw (sensor channels, illuminant-independent)
        #[arg(long, default_value = "balanced")]
        weights_space: String,
        /// Contrast filter on the weights (approximate): yellow-8 | yellow-green-11 | orange-16 | red-25 | green-58 | blue-47 (or the number)
        #[arg(long)]
        filter: Option<String>,
        /// Channel balance before separation: as-shot | gray | none | "r,g,b".
        /// Without the flag: the recipe's (--recipe), else as-shot
        #[arg(long)]
        wb: Option<String>,
        /// The file is a film negative photographed on a light table:
        /// bw (black-and-white) | colour (C-41). The channels are balanced
        /// on its clear film (in place of --wb), the negative holds the
        /// film's transmission above it, and `print` exposes its paper
        /// through it, at the grade and the time the negative measures
        /// for unless told otherwise. bw drops the colour the camera saw;
        /// colour matches the three layers' contrast, and with --plate
        /// the plate is those layers: a colour print.
        /// Without the flag: the recipe's (--recipe), else a picture of the scene
        #[arg(long, value_name = "KIND")]
        film: Option<String>,
        /// The clear film of --film: auto (read from the frame, the
        /// thinnest place in its middle) or its level "r,g,b" on the raw
        /// channels, each a part of full scale, as the log of a run gives it.
        /// Without the flag: the recipe's, else auto
        #[arg(long, value_name = "BASE")]
        film_base: Option<String>,
        /// Chrominance cut-off, c/px (adaptive and off only; dubois has its own bands)
        #[arg(long, default_value_t = 0.15)]
        cutoff: f64,
        /// Cross-term refinement rounds, 1 = single pass (adaptive only)
        #[arg(long, default_value_t = 1)]
        rounds: usize,
        /// Replace defective photosites (far outside their same-colour neighbours) by the
        /// neighbour median. Off by default: every photosite stays as measured, the report
        /// counts the defects
        #[arg(long)]
        repair_defects: bool,
        /// Also write a gamma-encoded PNG quick look, downscaled by --preview-scale
        #[arg(long)]
        preview: Option<PathBuf>,
        /// Reduction factor of the quick look
        #[arg(long, default_value_t = 8)]
        preview_scale: usize,
        /// Write a 1:1 crop PNG "x,y,w,h" next to the preview (name + .crop.png)
        #[arg(long)]
        crop: Option<String>,
        /// Three-colour plate instead of one negative (Prokudin-Gorsky):
        /// the three taking filters are camera (the file's colour matrix,
        /// default) | wratten (25/58/47 in front of the panchromatic emulsion: the camera file's response, or the native) |
        /// channels (the balanced channels as they are) | a look on the camera's
        /// matrix: standard | vivid | documentary | album | bleach. The file holds the
        /// three frames stacked, blue, green, red; `print` makes it a colour print.
        #[arg(long, value_name = "FILTERS", num_args = 0..=1, default_missing_value = "camera")]
        plate: Option<String>,
        /// Primaries the plate is projected through: srgb (default) | adobe-rgb
        #[arg(long, value_name = "SPACE", default_value = "srgb")]
        plate_space: String,
        /// Recipe JSON as the desktop writes it next to the RAW: its
        /// development (white balance, mask, bands), its mix and its plate
        /// (process, filters, primaries) develop this negative, and its
        /// spots are taken off it.
        /// --wb, --mask, --bands, --weights and --plate override them.
        #[arg(long)]
        recipe: Option<PathBuf>,
        /// Linear DNG instead of the negative TIFF: the three balanced
        /// channels of the separation with the white balance undone, three
        /// samples a pixel (LinearRaw), the camera's colour matrix and
        /// as-shot neutral in the tags. A RAW converter opens it as a RAW of
        /// the camera and skips its own demosaicing. Not from a monochrome
        /// sensor; the recipe's 90° turns, straighten and crop are applied; no
        /// mask sidecar.
        #[arg(long)]
        dng: bool,
    },
    /// Negative TIFF -> print file in one pass: size, place, paper or look, border,
    /// [Richardson-Lucy,] USM; 16-bit TIFF (gamma 2.2 grey ICC), or an 8-bit JPEG
    /// at quality 100 with the same profile when -o ends in .jpg. --bits 8 and
    /// --rgb make the file a print service takes. Every print decision can come
    /// from a recipe file (--recipe); explicit flags override its fields.
    Print {
        negative: PathBuf,
        /// The print: a .tif, or a .jpg for the 8-bit JPEG.
        #[arg(short, long)]
        out: PathBuf,
        /// Bits a sample of the TIFF: 16, or 8 for a print service that
        /// takes no 16-bit file. The JPEG is 8 bits either way.
        #[arg(long, default_value_t = 16, value_parser = tiff_bits)]
        bits: u8,
        /// A grey print as RGB with three equal channels, in sRGB, for a
        /// print service that takes no greyscale file. A plate is RGB already.
        #[arg(long)]
        rgb: bool,
        /// Recipe JSON (as written by --write-recipe or the GUI); flags override
        #[arg(long)]
        recipe: Option<PathBuf>,
        /// Write the recipe this run used (after overrides) to a JSON file
        #[arg(long)]
        write_recipe: Option<PathBuf>,
        /// Look file (look/*.json); default: neutral
        #[arg(long)]
        look: Option<PathBuf>,
        /// Print on paper: split-grade exposures "SOFT,HARD" in stops of time
        /// from the base exposure (e.g. "0,0" for the base print, "0,-0.5"
        /// for half a stop less hard light). Replaces --look. Of a film
        /// negative (negative --film) also "auto": the grade and the time
        /// the negative measured for, its densest place at the paper's
        /// first tone and its thinnest at the near-black. A film negative
        /// prints so without --paper, --look or --recipe.
        #[arg(long, value_name = "SOFT,HARD", allow_hyphen_values = true)]
        paper: Option<String>,
        /// Placing in stops before the curve: L * 2^place (0 = untouched)
        #[arg(long, value_name = "STOPS", allow_hyphen_values = true)]
        place: Option<f64>,
        /// Sheet "WxH<cm|mm|in>", e.g. 30x40cm: the file is this sheet, turned the
        /// picture's way; the picture is fitted into what the rings leave and
        /// centred. Without it, the file is the picture's pixels plus the rings
        #[arg(long)]
        size: Option<String>,
        /// Resampling kernel: b-spline (default, no overshoot) | area (alias
        /// box: mean of the covered pixels) | lanczos3 | catmull-rom | mitchell
        #[arg(long, value_name = "KERNEL")]
        resample: Option<String>,
        /// Paper border around the picture, mm, filled with paper white; with
        /// --size the least paper, more where the sheet's ratio is not the picture's
        #[arg(long, value_name = "MM")]
        border_mm: Option<f64>,
        /// Black film edge around the picture, mm, inside the white border
        /// when there is one; either ring stands on its own.
        #[arg(long, value_name = "MM")]
        black_mm: Option<f64>,
        /// Straighten: turn the picture by this many degrees, clockwise
        /// positive, within ±45, and keep the largest window of its own
        /// proportion; the recipe's crop lies in that window. One
        /// resampling together with the size: --resample's kernel when
        /// there is a size step, Catmull-Rom for a turn alone.
        #[arg(long, value_name = "DEG", allow_hyphen_values = true)]
        angle: Option<f64>,
        /// Turn the picture by this many quarter turns clockwise, 0 to 3,
        /// on top of the negative's orientation, before the straighten.
        /// The recipe's crop and burns turn with it.
        #[arg(long, value_name = "N")]
        quarter_turns: Option<u8>,
        /// Output resolution, dots per inch (default from the recipe, 360)
        #[arg(long)]
        dpi: Option<f64>,
        /// Scale compensation: USM amount of the enlargement blur (0 = off).
        /// Native size and reductions stay. Default from the camera file, else 0.
        #[arg(long)]
        usm_amount: Option<f64>,
        /// Recorded arc minute: r_px = usm_k * distance_mm * dpi. Not applied.
        #[arg(long, default_value_t = mimizan_core::usm::USM_K)]
        usm_k: f64,
        /// Viewing distance in mm recorded with the print; default: the diagonal
        #[arg(long)]
        distance_mm: Option<f64>,
        /// Ignore the .mask.tif sidecar (USM everywhere)
        #[arg(long)]
        no_mask: bool,
        /// Scale compensation: Richardson–Lucy passes (1..10) of that blur,
        /// before the USM. Native size and reductions stay.
        #[arg(long, value_name = "PASSES")]
        deconv: Option<u32>,
        /// Directory with cameras/*.json for the USM default
        #[arg(long, default_value = "cameras")]
        cameras: PathBuf,
        /// Plate only: the projector's lamps, stops added to the red and blue
        /// positive ("R,B"; green is the reference), within ±2
        #[arg(long, value_name = "R,B", allow_hyphen_values = true)]
        lamp: Option<String>,
        /// Correct geometric lens distortion from the profile stored with
        /// the negative. Without the flag: the recipe's, else off
        #[arg(long)]
        distortion: bool,
    },
    /// Generate a synthetic scene (mosaic + ground truth)
    Synth(measure::SynthArgs),
    /// Measurements: synthetic bench, star MTF, carrier energy, wedge linearity
    Measure {
        #[command(subcommand)]
        cmd: measure::MeasureCmd,
    },
    /// Benchmarks against external references
    Bench {
        #[command(subcommand)]
        cmd: BenchCmd,
    },
    /// Fits: look from a wedge, weights from colour patches, star MTF into the camera file
    Calibrate {
        #[command(subcommand)]
        cmd: calibrate::CalibrateCmd,
    },
}

#[derive(Subcommand)]
enum BenchCmd {
    /// Kodak pictures as fake Bayer mosaics: Mimizan vs libraw / RawTherapee demosaicers
    Kodak(kodak::KodakArgs),
    /// The same mosaics in colour: the three-colour plate vs the demosaicers' RGB (CPSNR)
    Plate(plate_bench::PlateBenchArgs),
}

/// `--bits` of `print`: the two depths a print's TIFF is written in.
fn tiff_bits(s: &str) -> Result<u8, String> {
    match s.trim() {
        "8" => Ok(8),
        "16" => Ok(16),
        other => Err(format!("{other} is not a depth of the print's TIFF: 8 or 16")),
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let filter = tracing_subscriber::EnvFilter::try_new(&cli.log)
        .with_context(|| format!("--log '{}' is not a valid filter", cli.log))?;
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).with_writer(std::io::stderr).init();
    mimizan_cli::xtrans_dng::use_card(cli.gpu);
    match cli.cmd {
        Cmd::Info { raw, json } => cmd::info(&raw, json),
        Cmd::Dump { raw, out, repair_defects, preview, preview_scale } => {
            cmd::dump(&raw, &out, repair_defects, preview.as_deref(), preview_scale)
        }
        Cmd::Negative {
            raw,
            out,
            cameras,
            camera,
            mask,
            bands,
            chroma_noise,
            distortion,
            lensfun,
            weights,
            weights_space,
            filter,
            wb,
            film,
            film_base,
            cutoff,
            rounds,
            repair_defects,
            preview,
            preview_scale,
            crop,
            plate,
            plate_space,
            recipe,
            dng,
        } => cmd::negative(&cmd::NegativeArgs {
            raw,
            out,
            cameras,
            camera,
            mask,
            bands,
            chroma_noise: chroma_noise.then_some(true),
            distortion: distortion.then_some(true),
            lensfun,
            weights,
            weights_space,
            filter,
            wb,
            film,
            film_base,
            cutoff,
            rounds,
            repair_defects,
            preview,
            preview_scale,
            crop,
            plate,
            plate_space,
            recipe,
            dng,
        }),
        Cmd::Print {
            negative,
            out,
            bits,
            rgb,
            recipe,
            write_recipe,
            look,
            paper,
            place,
            size,
            resample,
            border_mm,
            black_mm,
            angle,
            quarter_turns,
            dpi,
            usm_amount,
            usm_k,
            distance_mm,
            no_mask,
            deconv,
            cameras,
            lamp,
            distortion,
        } => cmd::print(&cmd::PrintArgs {
            negative,
            out,
            file: mimizan_core::print::FileOptions { eight_bit: bits == 8, rgb },
            recipe,
            write_recipe,
            look,
            paper,
            place,
            size,
            resample,
            border_mm,
            black_mm,
            angle,
            quarter_turns,
            dpi,
            usm_amount,
            usm_k,
            distance_mm,
            use_mask: !no_mask,
            deconv,
            cameras,
            lamp,
            distortion: distortion.then_some(true),
        }),
        Cmd::Synth(a) => measure::synth(&a),
        Cmd::Measure { cmd } => measure::measure(&cmd),
        Cmd::Bench { cmd: BenchCmd::Kodak(a) } => kodak::kodak(&a),
        Cmd::Bench { cmd: BenchCmd::Plate(a) } => plate_bench::plate_bench(&a),
        Cmd::Calibrate { cmd } => calibrate::calibrate(&cmd),
    }
}
