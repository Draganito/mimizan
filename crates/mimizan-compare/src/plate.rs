//! The camera plate, its matrix and crop, and the TIFFs of the work
//! folder.

use anyhow::{bail, Context, Result};
use std::path::Path;

/// The camera plate: its matrix, the range the negative was stored with,
/// and the crop of the active area.
#[derive(Clone)]
pub(crate) struct PlateMeta {
    pub(crate) range: f64,
    pub(crate) rows: [[f64; 3]; 3],
    pub(crate) frame_w: usize,
    pub(crate) frame_h: usize,
    pub(crate) crop: Crop,
}

#[derive(Clone, Copy)]
pub(crate) struct Crop {
    pub(crate) x: usize,
    pub(crate) y: usize,
    pub(crate) w: usize,
    pub(crate) h: usize,
}

pub(crate) fn read_plate_samples(path: &Path) -> Result<(PlateMeta, Vec<u16>)> {
    let (width, height, samples, desc) = read_tiff_u16(path, 1)?;
    let meta = plate_meta(&desc, width, height)?;
    Ok((meta, samples))
}

fn plate_meta(desc: &str, width: usize, height: usize) -> Result<PlateMeta> {
    let v: serde_json::Value = serde_json::from_str(desc).context("the negative has no plate description")?;
    // A plate whose samples stay within 1 omits `range`. The print reads
    // that as 1, and so does this view.
    let range = match v.get("range") {
        None => 1.0,
        Some(n) => n
            .as_f64()
            .filter(|r| r.is_finite() && *r >= 1.0)
            .context("the negative states a range below 1")?,
    };
    let plate = v.get("plate").context("the negative is not a plate")?;
    let frames = plate.get("frames").and_then(|f| f.as_array()).context("the plate states no frames")?;
    let names: Vec<&str> = frames.iter().filter_map(|f| f.as_str()).collect();
    if names != ["blue", "green", "red"] {
        bail!("the plate frames are {}, and this view reads blue, green, red", names.join(", "));
    }
    let frame_h =
        plate.get("frame_height").and_then(|n| n.as_u64()).context("the plate states no frame height")?
            as usize;
    if frame_h == 0 || frame_h.checked_mul(3) != Some(height) {
        bail!("the plate is {width}x{height}, not three frames of {frame_h}");
    }
    let weights = plate.get("weights").and_then(|w| w.as_array()).context("the plate states no matrix")?;
    if weights.len() != 3 {
        bail!("the plate matrix has {} rows", weights.len());
    }
    let mut rows = [[0.0; 3]; 3];
    for (row, values) in rows.iter_mut().zip(weights) {
        let values = values.as_array().context("a plate matrix row is not a row")?;
        if values.len() != 3 {
            bail!("a plate matrix row has {} numbers", values.len());
        }
        for (out, value) in row.iter_mut().zip(values) {
            *out = value.as_f64().filter(|n| n.is_finite()).context("a plate matrix number is not finite")?;
        }
    }
    let crop = v.get("report").and_then(|r| r.get("crop")).map(read_crop).transpose()?.unwrap_or(Crop {
        x: 0,
        y: 0,
        w: width,
        h: frame_h,
    });
    Ok(PlateMeta { range, rows, frame_w: width, frame_h, crop })
}

fn read_crop(v: &serde_json::Value) -> Result<Crop> {
    let n = |key: &str| -> Result<usize> {
        v.get(key)
            .and_then(|n| n.as_u64())
            .map(|n| n as usize)
            .with_context(|| format!("the crop has no {key}"))
    };
    Ok(Crop { x: n("x")?, y: n("y")?, w: n("w")?, h: n("h")? })
}

/// The three stored frames, blue, green, red, as 8-bit sRGB. They are
/// already the camera matrix. `range` undoes the scaling of the file.
pub(crate) fn encode_plate(gray: &[u16], meta: &PlateMeta) -> Vec<u8> {
    let (w, h) = (meta.frame_w, meta.frame_h);
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let at = |frame: usize| {
                let v = f64::from(gray[(frame * h + y) * w + x]) / 65535.0 * meta.range;
                display_byte(v)
            };
            let i = (y * w + x) * 3;
            rgb[i] = at(2);
            rgb[i + 1] = at(1);
            rgb[i + 2] = at(0);
        }
    }
    rgb
}

pub(crate) fn project(cam: [f64; 3], rows: [[f64; 3]; 3]) -> [f64; 3] {
    [
        rows[0][0] * cam[0] + rows[0][1] * cam[1] + rows[0][2] * cam[2],
        rows[1][0] * cam[0] + rows[1][1] * cam[1] + rows[1][2] * cam[2],
        rows[2][0] * cam[0] + rows[2][1] * cam[1] + rows[2][2] * cam[2],
    ]
}

pub(crate) fn display_byte(linear: f64) -> u8 {
    let v = mimizan_core::kodak::srgb_encode(linear);
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Most bytes of samples a file in the work folder can hold: the largest
/// sheet the program writes, three 16-bit channels. A file that claims
/// more is not one of ours or a tool's, and is refused with an error and
/// not with an allocation the machine cannot make.
const SAMPLE_BYTES_MAX: usize = mimizan_core::recipe::SHEET_MAX_PX.saturating_mul(3 * 2);

pub(crate) fn read_tiff_u16(path: &Path, samples: usize) -> Result<(usize, usize, Vec<u16>, String)> {
    let file = std::io::BufReader::new(
        std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?,
    );
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = SAMPLE_BYTES_MAX;
    limits.intermediate_buffer_size = SAMPLE_BYTES_MAX;
    let mut decoder = tiff::decoder::Decoder::new(file)
        .map_err(|e| anyhow::anyhow!("{e}"))
        .with_context(|| format!("reading {}", path.display()))?
        .with_limits(limits);
    let desc = decoder.get_tag_ascii_string(tiff::tags::Tag::ImageDescription).unwrap_or_default();
    let (width, height) = decoder.dimensions().map_err(|e| anyhow::anyhow!("{e}"))?;
    let got = decoder.colortype().map_err(|e| anyhow::anyhow!("{e}"))?;
    let image = decoder.read_image().map_err(|e| anyhow::anyhow!("{e}"))?;
    let tiff::decoder::DecodingResult::U16(data) = image else {
        bail!("{} is not 16-bit", path.display());
    };
    let (width, height) = (width as usize, height as usize);
    if Some(data.len()) != width.checked_mul(height).and_then(|n| n.checked_mul(samples)) {
        bail!(
            "{} has {} samples a pixel ({got:?}), and this view reads {samples}",
            path.display(),
            data.len() / width.max(1) / height.max(1)
        );
    }
    Ok((width, height, data, desc))
}

/// An 8-bit RGB TIFF, there whole or not at all: a file cut off half way
/// would be read as a picture the next time.
pub(crate) fn write_display(path: &Path, width: usize, height: usize, rgb: &[u8]) -> Result<()> {
    let (w, h) = (u32::try_from(width)?, u32::try_from(height)?);
    mimizan_core::outfile::write_whole(path, |sink| {
        image::write_buffer_with_format(
            sink,
            rgb,
            w,
            h,
            image::ExtendedColorType::Rgb8,
            image::ImageFormat::Tiff,
        )
        .with_context(|| format!("writing {}", path.display()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch;

    #[test]
    fn the_curve_is_the_srgb_curve_and_white_is_white() {
        assert_eq!(display_byte(0.0), 0);
        assert_eq!(display_byte(1.0), 255);
        assert_eq!(display_byte(2.0), 255);
        assert_eq!(display_byte(-1.0), 0);
        let mid = mimizan_core::kodak::srgb_encode(0.5);
        assert!((mid - 0.735356983).abs() < 1e-6);
        assert!((mimizan_core::kodak::srgb_decode(mid) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn the_plate_description_gives_the_matrix_and_the_crop() {
        let desc = r#"{"range":1.5,"report":{"crop":{"x":8,"y":4,"w":6,"h":4}},"plate":{"frames":["blue","green","red"],"frame_height":4,"weights":[[1,0,0],[0,1,0],[0,0,1]]}}"#;
        let meta = plate_meta(desc, 6, 12).unwrap();
        assert_eq!(meta.range, 1.5);
        assert_eq!((meta.crop.x, meta.crop.y, meta.crop.w, meta.crop.h), (8, 4, 6, 4));
        let gray = vec![0u16; 6 * 12];
        let rgb = encode_plate(&gray, &meta);
        assert_eq!(rgb.len(), 6 * 4 * 3);
        assert!(rgb.iter().all(|&v| v == 0));
        let bare = r#"{"report":{"crop":{"x":8,"y":4,"w":6,"h":4}},"plate":{"frames":["blue","green","red"],"frame_height":4,"weights":[[1,0,0],[0,1,0],[0,0,1]]}}"#;
        assert_eq!(plate_meta(bare, 6, 12).unwrap().range, 1.0);
    }

    /// A frame height that does not make three frames of the file, including
    /// one whose triple does not fit in a `usize`, is not a plate we can read.
    #[test]
    fn a_plate_whose_frame_height_does_not_triple_is_refused() {
        let plate = |height: u128| {
            format!(
                r#"{{"plate":{{"frames":["blue","green","red"],"frame_height":{height},"weights":[[1,0,0],[0,1,0],[0,0,1]]}}}}"#
            )
        };
        let short = plate_meta(&plate(5), 6, 12).err().unwrap().to_string();
        assert!(short.contains("not three frames of 5"), "{short}");
        let huge = (usize::MAX / 3) as u128 + 1;
        let overflow = plate_meta(&plate(huge), 6, 12).err().unwrap().to_string();
        assert!(overflow.contains("not three frames"), "{overflow}");
    }

    #[test]
    fn a_tiff_with_the_wrong_number_of_samples_is_refused() {
        let dir = scratch("tiff");
        let rgb = dir.join("rgb.tif");
        let gray = dir.join("gray.tif");
        write_u16::<tiff::encoder::colortype::RGB16>(&rgb, &[1, 2, 3]);
        write_u16::<tiff::encoder::colortype::Gray16>(&gray, &[7]);
        let rgb_err = read_tiff_u16(&rgb, 1).unwrap_err().to_string();
        assert!(rgb_err.contains("reads 1"), "{rgb_err}");
        let gray_err = read_tiff_u16(&gray, 3).unwrap_err().to_string();
        assert!(gray_err.contains("reads 3"), "{gray_err}");
        let (w, h, samples, _) = read_tiff_u16(&gray, 1).unwrap();
        assert_eq!((w, h, samples.as_slice()), (1, 1, [7].as_slice()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_u16<C>(path: &Path, data: &[C::Inner])
    where
        C: tiff::encoder::colortype::ColorType,
        [C::Inner]: tiff::encoder::TiffValue,
    {
        let file = std::fs::File::create(path).unwrap();
        let mut enc = tiff::encoder::TiffEncoder::new(std::io::BufWriter::new(file)).unwrap();
        enc.write_image::<C>(1, 1, data).unwrap();
    }
}
