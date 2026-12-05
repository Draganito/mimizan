//! This program's Bayer demosaic: the least-squares separation the X-Trans
//! path uses, on the Bayer bank.
//!
//! The mosaic is taken apart under the sRGB curve, with the prior the
//! mosaic itself makes most probable, the colour scales and the eight
//! directions that leave the Nyquist lines to the colour. The edge step
//! then gives that colour the mosaic's own resolution. Nothing is written
//! beside the RAW.

use mimizan_core::cfa::{BayerPhase, Color};
use mimizan_core::decode::{RawData, RawFrame, Rect, SensorKind};
use mimizan_lab_xtrans::convert::{self, WHITE};
use mimizan_lab_xtrans::plane::Plane;
use mimizan_lab_xtrans::xtrans::XTile;

/// The three channels of a decoded Bayer frame, and how long the demosaic
/// took. The path of the file stays the RAW.
pub struct Opened {
    pub frame: RawFrame,
    /// Seconds in the demosaic itself.
    pub seconds: f64,
    /// Photosites that were at the sensor white.
    pub burnt: usize,
}

/// A picture smaller than this has no room for one tile of the solve.
const MIN_SIDE: usize = 16;

/// Bytes the solve holds beside the developed frame: the spectrum of every
/// tile, and a handful of full-frame planes. They live for the demosaic
/// and are freed before the development.
pub fn working_bytes(width: usize, height: usize) -> u64 {
    let up6 = |n: usize| n.div_ceil(6) * 6;
    let sx = 960.min(up6(width.max(1)));
    let sy = 960.min(up6(height.max(1)));
    let tw = up6(sx + 96);
    let th = up6(sy + 96);
    let tiles = (width.div_ceil(sx) as u64).saturating_mul(height.div_ceil(sy) as u64);
    let spectrum = (tw as u64).saturating_mul(th as u64).saturating_mul(16);
    let planes = (width as u64).saturating_mul(height as u64).saturating_mul(8 * 8);
    tiles.saturating_mul(spectrum).saturating_add(planes)
}

fn red_site(phase: BayerPhase) -> (usize, usize) {
    let i = phase.tile().iter().position(|c| *c == Color::R).unwrap_or(0);
    (i % 2, i / 2)
}

/// Channel of a photosite once the frame's corner is red: 0 red, 1 green, 2 blue.
fn channel_at(x: usize, y: usize) -> usize {
    match (x % 2, y % 2) {
        (0, 0) => 0,
        (1, 1) => 2,
        _ => 1,
    }
}

fn balance_of(as_shot: Option<[f64; 3]>, linear: &[f64], width: usize) -> [f64; 3] {
    if let Some(from_file) = as_shot {
        if from_file.iter().all(|v| v.is_finite() && *v > 0.0) {
            return [from_file[0] / from_file[1], 1.0, from_file[2] / from_file[1]];
        }
    }
    let mut sums = [(0.0, 0.0); 3];
    for (i, v) in linear.iter().enumerate() {
        let c = channel_at(i % width, i / width);
        sums[c] = (sums[c].0 + v, sums[c].1 + 1.0);
    }
    let mean = sums.map(|(s, n)| (s / n).max(1e-6));
    [mean[1] / mean[0], 1.0, mean[1] / mean[2]]
}

/// RGGB repeated across 6×6. The frame this runs on has a red photosite
/// in the corner, whichever phase the file had.
fn rggb_tile() -> XTile {
    XTile::from_name("RGRGRGGBGBGBRGRGRGGBGBGBRGRGRGGBGBGB").expect("RGGB tile")
}

/// Demosaic `src` and hand back three channels in the camera's own colours.
/// The frame's corner is a red photosite. White balance goes in before the
/// solve and comes back out, so the samples stay the camera's and the
/// development balances them again. `say` hears each step.
pub fn rgb_frame(src: &RawFrame, say: &dyn Fn(&str)) -> Result<Opened, String> {
    let SensorKind::Bayer(phase) = src.kind else {
        return Err("the file holds no Bayer mosaic".into());
    };
    if !src.holds_its_samples() {
        return Err("the mosaic does not have one value per photosite".into());
    }
    let crop = src.crop;
    if crop.x + crop.w > src.width || crop.y + crop.h > src.height || crop.w == 0 || crop.h == 0 {
        return Err("the file's crop lies outside its mosaic".into());
    }
    let (rx, ry) = red_site(phase);
    let x0 = crop.x + usize::from(crop.x % 2 != rx);
    let y0 = crop.y + usize::from(crop.y % 2 != ry);
    let width = (crop.x + crop.w).saturating_sub(x0) & !1;
    let height = (crop.y + crop.h).saturating_sub(y0) & !1;
    if width < MIN_SIDE || height < MIN_SIDE {
        return Err("the frame is too small for this demosaic".into());
    }
    let tile = rggb_tile();
    if !tile.mirrors(width, height) {
        return Err("the frame's edges do not continue the Bayer tile".into());
    }
    let white = src.white_rgb[0];
    let black = src.black_tile.iter().sum::<f64>() / src.black_tile.len() as f64;
    if !(white.is_finite() && black.is_finite() && white > black && black >= 0.0 && white <= 65535.0) {
        return Err(format!("black {black} and white {white} are no range"));
    }
    let mut linear = vec![0.0f64; width * height];
    let mut burnt = 0usize;
    for y in 0..height {
        let src_y = y0 + y;
        for x in 0..width {
            let sample = src.data.get(src_y * src.width + x0 + x);
            linear[y * width + x] = (sample - src.black_at(x0 + x, src_y)) / (white - black);
            burnt += usize::from(sample >= white - 1.0);
        }
    }
    let balance = balance_of(src.wb_as_shot, &linear, width);
    let peak = balance.into_iter().fold(0.0_f64, f64::max);
    let mut mosaic = Plane::zeros(width, height);
    for (i, v) in linear.iter().enumerate() {
        mosaic.data[i] = *v * balance[channel_at(i % width, i / width)] / peak;
    }
    say("finding the prior");
    let started = std::time::Instant::now();
    let rgb = convert::separate_bayer(&mosaic, &tile, &|done| {
        say(&format!("separating {:.0}%", done * 100.0));
    });
    let seconds = started.elapsed().as_secs_f64();
    let mut data = vec![0u16; width * height * 3];
    let planes = [&rgb.r, &rgb.g, &rgb.b];
    for i in 0..width * height {
        for ch in 0..3 {
            // The solve saw this channel multiplied by its balance. Put
            // that back, so the development balances the camera's colours.
            let level = (planes[ch].data[i] * peak / balance[ch] * f64::from(WHITE)).round();
            data[i * 3 + ch] = level.clamp(0.0, f64::from(WHITE)) as u16;
        }
    }
    let white_out = f64::from(WHITE);
    Ok(Opened {
        frame: RawFrame {
            make: src.make.clone(),
            model: src.model.clone(),
            clean_make: src.clean_make.clone(),
            clean_model: src.clean_model.clone(),
            width,
            height,
            bits: 16,
            kind: SensorKind::Rgb,
            black_tile: [0.0; 4],
            white_rgb: [white_out; 3],
            crop: Rect { x: 0, y: 0, w: width, h: height },
            orientation: src.orientation,
            xyz_to_cam: src.xyz_to_cam,
            illuminant: src.illuminant,
            wb_as_shot: Some(balance),
            exposure: src.exposure.clone(),
            data: RawData::Integer(data),
        },
        seconds,
        burnt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grey_mosaic_stays_grey() {
        let (w, h) = (48, 36);
        let m = Plane::from_vec(w, h, vec![0.4; w * h]);
        let rgb = convert::separate_bayer(&m, &rggb_tile(), &|_| {});
        assert_eq!((rgb.width(), rgb.height()), (w, h));
        let n = w * h;
        let mean = |p: &Plane| p.data.iter().sum::<f64>() / n as f64;
        for (name, plane) in [("red", &rgb.r), ("green", &rgb.g), ("blue", &rgb.b)] {
            let m = mean(plane);
            assert!((m - 0.4).abs() < 0.02, "{name} mean {m}");
            assert!(plane.data.iter().all(|v| v.is_finite()), "{name}");
        }
    }
}
