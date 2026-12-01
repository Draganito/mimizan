//! The right pane: RawTherapee and dcraw, and their pictures brought to
//! the same frame and the same matrix as the left.

use crate::algos::{Kind, Rival};
use crate::frame::{Place, XTRANS_BORDER};
use crate::job::{run, run_reading, Out};
use crate::plate::{display_byte, project, read_tiff_u16, write_display, Crop, PlateMeta};
use anyhow::{bail, Result};
use std::path::Path;
use std::process::Command;

pub(crate) fn develop_rawtherapee(
    raw: &Path,
    work: &Path,
    rival: &Rival,
    file: &Path,
    bin: &Path,
    out: &Out,
) -> Result<()> {
    let (bayer, xtrans) = match rival.kind {
        Kind::Bayer(method) => (method, "3-pass (best)"),
        Kind::Xtrans(method) => ("rcd", method),
        Kind::Dht => bail!("DHT is developed by dcraw"),
    };
    let pp3 = work.join(format!("rt_{}.pp3", rival.key));
    std::fs::write(&pp3, rt_profile(bayer, xtrans))?;
    let mut cmd = Command::new(bin);
    cmd.args(["-q", "-Y", "-t", "-b16", "-o"]).arg(file).arg("-p").arg(&pp3).arg("-c").arg(raw);
    let name = bin.display().to_string();
    let ran = run(&mut cmd, &name, "RawTherapee… chooses the program.", out);
    // The profile was the tool's instructions. Nothing reads it afterwards.
    let _ = std::fs::remove_file(&pp3);
    ran?;
    if !file.is_file() {
        bail!("{name} wrote no {}", file.display());
    }
    Ok(())
}

pub(crate) fn develop_dht(raw: &Path, file: &Path, bin: &Path, out: &Out) -> Result<()> {
    let mut cmd = Command::new(bin);
    // Linear 16-bit (-4), camera channels (-o 0), camera white balance,
    // highlights clipped. -4 already refuses the automatic brightness.
    cmd.args(["-4", "-o", "0", "-w", "-H", "0", "-q", "11", "-T", "-Z"]).arg(file).arg(raw);
    let name = bin.display().to_string();
    run(&mut cmd, &name, "dcraw… chooses the program.", out)?;
    if !file.is_file() {
        bail!("{name} wrote no {}", file.display());
    }
    Ok(())
}

/// The RawTherapee the profile was written for and the X-Trans frame was
/// measured with.
const RAWTHERAPEE: &str = "5.11";

/// What to say of the RawTherapee at `bin` when it is not [`RAWTHERAPEE`].
/// Nothing when it is, and nothing when it cannot be asked: a program that
/// is not there is named by the pane it could not develop.
pub(crate) fn rawtherapee_remark(bin: &Path, out: &Out) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.arg("--version");
    let said = run_reading(&mut cmd, "rawtherapee-cli", "", out).ok()?;
    version_remark(&String::from_utf8_lossy(&said))
}

/// The remark for what `rawtherapee-cli --version` printed.
fn version_remark(said: &str) -> Option<String> {
    let version = version_in(said)?;
    (version != RAWTHERAPEE).then(|| {
        format!(
            "This RawTherapee is {version}. The loupe was made with {RAWTHERAPEE}: its profile and where it \
             finds the X-Trans frame may not fit, and the right pane can differ for that alone."
        )
    })
}

/// The version in `RawTherapee, version 5.11, command line.`
fn version_in(said: &str) -> Option<&str> {
    let after = said.split_once("version ")?.1;
    let version = after.split(|c: char| c == ',' || c.is_whitespace()).next()?;
    (!version.is_empty()).then_some(version)
}

/// Neutral RawTherapee profile: the named demosaicer, camera white balance,
/// camera channels left as they are. No sharpening, no noise reduction, no
/// highlight recovery, no baseline exposure. The sRGB curve is only so the
/// 16-bit file has a known encoding; it is undone before the shared matrix.
///
/// The mosaic is scaled by the camera white balance before the demosaic,
/// as this program's demosaics scale it. Left to itself RawTherapee scales
/// it by a balance it computes from the picture, and its demosaic then
/// reads another mosaic than ours: mode 0 of *Preprocess WB* is the
/// camera's.
///
/// X-Trans keeps a border of seven. RawTherapee drops those pixels on every
/// side, and [`Place`] puts our frame back on what remains.
fn rt_profile(bayer: &str, xtrans: &str) -> String {
    format!(
        "[Version]\nAppVersion={RAWTHERAPEE}\nVersion=351\n\n\
[Exposure]\nAuto=false\nClip=0\nCompensation=0\nBrightness=0\nContrast=0\nSaturation=0\nBlack=0\n\
HighlightCompr=0\nHighlightComprThreshold=0\nShadowCompr=0\nHistogramMatching=false\n\
CurveFromHistogramMatching=false\nClampOOG=true\nCurveMode=Standard\nCurveMode2=Standard\nCurve=0\nCurve2=0\n\n\
[HLRecovery]\nEnabled=false\nMethod=Blend\n\n\
[White Balance]\nEnabled=true\nSetting=Camera\nTemperature=6504\nGreen=1\nEqual=1\n\n\
[Color Management]\nInputProfile=(none)\nToneCurve=false\nApplyLookTable=false\nApplyBaselineExposureOffset=false\n\
ApplyHueSatMap=false\nDCPIlluminant=0\nWorkingProfile=sRGB\nOutputProfile=RTv4_sRGB\nOutputProfileIntent=Relative\nOutputBPC=false\n\n\
[Sharpening]\nEnabled=false\n\n[SharpenEdge]\nEnabled=false\n\n[SharpenMicro]\nEnabled=false\n\n\
[Impulse Denoising]\nEnabled=false\n\n[Defringing]\nEnabled=false\n\n[Directional Pyramid Denoising]\nEnabled=false\n\n\
[RAW]\nCA=false\nHotPixelFilter=false\nDeadPixelFilter=false\nPreExposure=1\n\n\
[RAW Preprocess WB]\nMode=0\n\n\
[RAW Bayer]\nMethod={bayer}\nBorder=0\nCcSteps=0\nPreBlack0=0\nPreBlack1=0\nPreBlack2=0\nPreBlack3=0\n\
PreTwoGreen=true\nLineDenoise=0\nGreenEqThreshold=0\nDCBIterations=2\nDCBEnhance=true\nLMMSEIterations=2\n\
DualDemosaicAutoContrast=false\nDualDemosaicContrast=0\nPDAFLinesFilter=false\n\n\
[RAW X-Trans]\nMethod={xtrans}\nBorder={XTRANS_BORDER}\n"
    )
}

/// How a rival's file stores a sample.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transfer {
    /// Linear, as dcraw writes it.
    Linear,
    /// The sRGB curve RawTherapee writes, undone before the matrix.
    Srgb,
}

/// A rival's linear camera channels through the plate matrix and the sRGB
/// curve, cropped to the same frame the left pane developed. `place` is
/// where that frame lies in an X-Trans file, whose picture RawTherapee
/// frames its own way.
pub(crate) fn finish_demosaic(
    linear: &Path,
    meta: &PlateMeta,
    out: &Path,
    transfer: Transfer,
    orientation: u8,
    place: Option<Place>,
) -> Result<()> {
    let (width, height, samples, _) = read_tiff_u16(linear, 3)?;
    let unturned = if matches!(orientation, 5..=8) { (height, width) } else { (width, height) };
    let sensor = place.and_then(|place| place.in_rawtherapee(unturned)).unwrap_or(meta.crop);
    let crop = placed(width, height, turned_crop(width, height, sensor, orientation));
    let mut rgb = vec![0u8; crop.w * crop.h * 3];
    for y in 0..crop.h {
        for x in 0..crop.w {
            let p = ((crop.y + y) * width + crop.x + x) * 3;
            let cam = [samples[p], samples[p + 1], samples[p + 2]].map(|v| {
                let x = f64::from(v) / 65535.0;
                match transfer {
                    Transfer::Srgb => mimizan_core::kodak::srgb_decode(x),
                    Transfer::Linear => x,
                }
            });
            let lin = project(cam, meta.rows);
            let i = (y * crop.w + x) * 3;
            rgb[i] = display_byte(lin[0]);
            rgb[i + 1] = display_byte(lin[1]);
            rgb[i + 2] = display_byte(lin[2]);
        }
    }
    write_display(out, crop.w, crop.h, &rgb)
}

/// The negative's crop, which is the sensor's, in the coordinates of a
/// file the tool has already turned. A portrait file is the sensor on its
/// side, so the same rectangle has to be turned with it. A file that is
/// not that sensor is handed on as it is: [`placed`] keeps it whole when
/// the rectangle does not lie inside.
fn turned_crop(width: usize, height: usize, crop: Crop, orientation: u8) -> Crop {
    let (sensor_w, sensor_h) = if matches!(orientation, 5..=8) { (height, width) } else { (width, height) };
    let Crop { x, y, w, h } = crop;
    let (Some(x1), Some(y1)) = (x.checked_add(w), y.checked_add(h)) else {
        return crop;
    };
    if x1 > sensor_w || y1 > sensor_h || !(2..=8).contains(&orientation) {
        return crop;
    }
    let (x, y, w, h) = match orientation {
        2 => (sensor_w - x1, y, w, h),
        3 => (sensor_w - x1, sensor_h - y1, w, h),
        4 => (x, sensor_h - y1, w, h),
        5 => (y, x, h, w),
        6 => (sensor_h - y1, x, h, w),
        7 => (sensor_h - y1, sensor_w - x1, h, w),
        8 => (y, sensor_w - x1, h, w),
        _ => (x, y, w, h),
    };
    Crop { x, y, w, h }
}

/// The crop, when it lies inside `width`×`height`. A file that is already
/// the active area is kept whole.
pub(crate) fn placed(width: usize, height: usize, crop: Crop) -> Crop {
    if crop.w == width && crop.h == height {
        return Crop { x: 0, y: 0, w: width, h: height };
    }
    if crop.w > 0
        && crop.h > 0
        && crop.x.saturating_add(crop.w) <= width
        && crop.y.saturating_add(crop.h) <= height
    {
        return crop;
    }
    Crop { x: 0, y: 0, w: width, h: height }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::turn;

    #[test]
    fn the_profile_names_the_demosaicer() {
        let text = rt_profile("lmmse", "3-pass (best)");
        assert!(text.contains("Method=lmmse"));
        assert!(text.contains("Method=3-pass (best)"));
        assert!(text.contains("Sharpening]\nEnabled=false"));
        assert!(text.contains("DCBIterations=2\nDCBEnhance=true"), "the setting of this program's DCB");
        assert!(text.contains("HLRecovery]\nEnabled=false"));
        assert!(text.contains("ApplyBaselineExposureOffset=false"));
        assert!(text.contains("OutputBPC=false"));
        assert!(text.starts_with("[Version]\nAppVersion=5.11\n"));
        assert!(text.contains("[RAW Preprocess WB]\nMode=0\n"), "the camera balance before the demosaic");
        assert!(rt_profile("rcd", "1-pass (medium)")
            .contains("[RAW X-Trans]\nMethod=1-pass (medium)\nBorder=7\n"));
    }

    #[test]
    fn another_rawtherapee_than_the_profiles_is_remarked() {
        assert_eq!(version_in("RawTherapee, version 5.11, command line.\n"), Some("5.11"));
        assert_eq!(version_in("RawTherapee, version 5.12\n"), Some("5.12"));
        assert_eq!(
            version_in("RawTherapee, version 5.11-48-g1a2b3c4, command line."),
            Some("5.11-48-g1a2b3c4")
        );
        assert_eq!(version_in("usage: rawtherapee-cli"), None);
        assert_eq!(version_in("version "), None);
        assert_eq!(version_remark("RawTherapee, version 5.11, command line."), None);
        assert_eq!(version_remark("no such option"), None);
        let said = version_remark("RawTherapee, version 5.10, command line.").unwrap();
        assert!(said.starts_with("This RawTherapee is 5.10. The loupe was made with 5.11:"), "{said}");
        assert!(!said.contains("  "), "{said}");
    }

    #[test]
    fn the_matrix_is_applied_once_and_the_active_area_is_kept() {
        let rows = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert_eq!(project([0.2, 0.4, 0.6], rows), [0.2, 0.4, 0.6]);
        let full = placed(100, 80, Crop { x: 8, y: 4, w: 100, h: 80 });
        assert_eq!((full.x, full.y), (0, 0));
        let crop = placed(200, 100, Crop { x: 8, y: 4, w: 100, h: 80 });
        assert_eq!((crop.x, crop.y, crop.w, crop.h), (8, 4, 100, 80));
        let upright = turned_crop(200, 100, Crop { x: 8, y: 4, w: 100, h: 80 }, 1);
        assert_eq!((upright.x, upright.y, upright.w, upright.h), (8, 4, 100, 80));
    }

    /// A rival's file is already turned. The crop, which is the sensor's,
    /// has to cover the same pixels our pane turns into place. A file that
    /// is already just that area is kept whole.
    #[test]
    fn a_portrait_rivals_crop_covers_the_same_pixels_as_ours() {
        let (sw, sh) = (20usize, 12usize);
        let crop = Crop { x: 2, y: 1, w: 16, h: 8 };
        for orientation in 1..=8u8 {
            let mut px = vec![0u8; sw * sh * 4];
            for y in crop.y..crop.y + crop.h {
                for x in crop.x..crop.x + crop.w {
                    px[(y * sw + x) * 4] = 255;
                }
            }
            let (turned, fw, fh) = turn(px, sw, sh, orientation);
            let got = placed(fw, fh, turned_crop(fw, fh, crop, orientation));
            for y in 0..fh {
                for x in 0..fw {
                    let marked = turned[(y * fw + x) * 4] == 255;
                    let inside = x >= got.x && y >= got.y && x < got.x + got.w && y < got.y + got.h;
                    assert_eq!(marked, inside, "orientation {orientation} at {x},{y}");
                }
            }
            let (aw, ah) = if matches!(orientation, 5..=8) { (crop.h, crop.w) } else { (crop.w, crop.h) };
            let whole = placed(aw, ah, turned_crop(aw, ah, crop, orientation));
            assert_eq!((whole.x, whole.y, whole.w, whole.h), (0, 0, aw, ah), "{orientation}");
        }
    }
}
