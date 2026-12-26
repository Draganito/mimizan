//! Small prints only. Keep the editor, comparison loupe and single-file
//! exports on their original development path.

use super::{camera_for, check_hold, check_memory, develop_frame, negative_params};
use crate::session::Session;
use anyhow::{ensure, Context, Result};
use mimizan_cli::xtrans_dng;
use mimizan_core::decode::{self, SensorKind};
use mimizan_core::film::FilmBase;
use mimizan_core::recipe::{Develop, Recipe};
use mimizan_core::{ingest, pipeline, print, straighten, thumb};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub(crate) struct Reduced {
    pub session: Session,
    /// Upright dimensions before binning, in the recipe's coordinates.
    pub original: (usize, usize),
}

/// Leave about two samples per output pixel for the print resampler.
/// Never stretch a small crop to make up for unavailable detail.
fn factor(long: usize, edge: usize) -> usize {
    (long / edge / 2) & !1
}

pub(crate) fn open(
    path: &Path,
    cameras: &Path,
    mut develop: Develop,
    saved: Option<&Recipe>,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Option<Reduced>> {
    let edge = edge as usize;
    // A spot's diameter, source search and learned models depend on the
    // original pixel grid. Never reinterpret a saved spot on a proxy.
    if saved.is_some_and(|r| {
        !r.spots.is_empty() || r.crop.is_some_and(|c| factor(c.w.max(c.h) as usize, edge) < 2)
    }) {
        return Ok(None);
    }
    let status = |line: String| tracing::debug!("{line}");
    let start = Instant::now();
    let raf = crate::fuji::head(path);
    let cells = raf.is_some() || xtrans_dng::is_mosaic(path);
    let stated = raf.map(|h| (h.width, h.height)).or_else(|| decode::stated_size(path).ok());
    if let Some((w, h)) = stated {
        if w.max(h) / edge < if cells { 6 } else { 4 } {
            return Ok(None);
        }
        // No full-resolution separation here. Allow for the decoder,
        // including float RGB, and the reduced frame during binning.
        let bytes = (w as u64).saturating_mul(h as u64).saturating_mul(24);
        check_hold(path, w, h, bytes, &status)?;
    }
    ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
    let (frame, (w, h)) = if cells {
        xtrans_dng::open_cells(path).map_err(anyhow::Error::msg)?
    } else {
        let frame = pipeline::decode(path).with_context(|| format!("decoding {}", path.display()))?;
        let crop = if matches!(frame.kind, SensorKind::Bayer(_)) {
            ingest::even_crop(frame.crop)
        } else {
            frame.crop
        };
        (frame, (crop.w, crop.h))
    };
    ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
    let original = if (5..=8).contains(&frame.orientation) { (h, w) } else { (w, h) };
    let (fw, fh) = straighten::frame_size(original.0, original.1, saved.map_or(0., |r| r.angle));
    let (_, _, cw, ch) = print::source_window(fw, fh, saved.and_then(|r| r.crop));
    let long = cw.max(ch);
    let bin = factor(long, edge);
    if (cells && long / 6 < edge) || (!cells && (bin < 2 || bin > w.min(h))) {
        return Ok(None);
    }
    // Resolve the clear strip before averaging it into its neighbours.
    // As in the darkroom, a blank frame without a usable base opens as a scene.
    if let Some(mut film) = develop.film {
        let ingest = negative_params(&develop, None).ingest;
        develop.film = film.resolve(&frame, &ingest).ok().map(|info| {
            film.base = FilmBase::Measured(info.base);
            film
        });
    }
    let frame = if cells { frame } else { thumb::bin_for_print(frame, bin)? };
    ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
    check_memory(path, &frame, &status)?;
    let (camera, file) = camera_for(cameras, &frame);
    let session = develop_frame(
        path.to_owned(),
        Arc::new(frame),
        start.elapsed().as_millis(),
        camera,
        file,
        develop,
        &status,
    )?;
    Ok(Some(Reduced { session, original }))
}
