//! Linear input to a small print. Unlike the strip thumbnail, this must
//! still take a film base, a balance, a mix, and a paper curve.

use crate::decode::{RawData, RawFrame, Rect, SensorKind};
use crate::ingest::{check_crop, check_levels, even_crop};
use rayon::prelude::*;

/// Average a decoded sensor crop in unbalanced camera space. `factor`
/// is an even number of photosites. The result keeps the orientation,
/// matrix, exposure and as-shot balance, not the original pixel geometry.
/// Resolve any automatic film base on the original before calling this.
pub fn bin_for_print(mut frame: RawFrame, factor: usize) -> crate::Result<RawFrame> {
    let bayer = matches!(frame.kind, SensorKind::Bayer(_));
    let crop = if bayer { even_crop(frame.crop) } else { frame.crop };
    check_crop(&frame, crop)?;
    check_levels(&frame)?;
    if factor < 2 || !factor.is_multiple_of(2) || factor > crop.w.min(crop.h) {
        return Err(crate::Error::Invalid(format!("invalid print bin width {factor}")));
    }
    let (width, height) = (crop.w / factor, crop.h / factor);
    let channels = if frame.kind == SensorKind::Mono { 1 } else { 3 };
    let mut data = vec![0.0f32; width * height * channels];

    // Spread leftover pairs over the picture, rather than losing the
    // right and bottom edges, or giving the last bin a single colour.
    let bounds = |length: usize, count: usize| {
        (0..count)
            .map(|i| 2 * ((i as u64 * (length / 2) as u64) / count as u64) as usize)
            .chain([length])
            .collect::<Vec<_>>()
    };
    let xs = bounds(crop.w, width);
    let ys = bounds(crop.h, height);
    let tile = match frame.kind {
        SensorKind::Bayer(phase) => phase.tile().map(|c| c as usize),
        _ => [0; 4],
    };
    data.par_chunks_mut(width * channels).enumerate().for_each(|(j, row)| {
        let y0 = crop.y + ys[j];
        let y1 = crop.y + ys[j + 1];
        for (i, pixel) in row.chunks_exact_mut(channels).enumerate() {
            let x0 = crop.x + xs[i];
            let x1 = crop.x + xs[i + 1];
            if frame.kind == SensorKind::Rgb {
                let mut sum = [0.; 3];
                for y in y0..y1 {
                    for x in x0..x1 {
                        let rgb = frame.rgb_at(x, y);
                        for k in 0..3 {
                            sum[k] += rgb[k];
                        }
                    }
                }
                let n = ((x1 - x0) * (y1 - y0)) as f64;
                for k in 0..3 {
                    let (black, white) = frame.channel_levels(k);
                    pixel[k] = ((sum[k] / n - black) / (white - black)) as f32;
                }
            } else {
                // Two greens (and even a mono sensor's four positions)
                // may have different black levels. Subtract before mixing.
                let mut sums = [0.; 4];
                let mut counts = [0usize; 4];
                for y in y0..y1 {
                    for x in x0..x1 {
                        let k = (y & 1) * 2 + (x & 1);
                        sums[k] += frame.data.get(y * frame.width + x);
                        counts[k] += 1;
                    }
                }
                let mut sum = [0.; 3];
                let mut count = [0; 3];
                for k in 0..4 {
                    let black = frame.black_tile[k];
                    let white = frame.white_at(k % 2, k / 2);
                    sum[tile[k]] += (sums[k] - counts[k] as f64 * black) / (white - black);
                    count[tile[k]] += counts[k];
                }
                for k in 0..channels {
                    pixel[k] = (sum[k] / count[k] as f64) as f32;
                }
            }
        }
    });
    frame.width = width;
    frame.height = height;
    frame.crop = Rect { x: 0, y: 0, w: width, h: height };
    frame.black_tile = [0.; 4];
    frame.white_rgb = [1.; 3];
    if bayer {
        frame.kind = SensorKind::Rgb;
    }
    frame.data = RawData::Float(data);
    Ok(frame)
}
