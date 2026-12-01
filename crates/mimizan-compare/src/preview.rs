//! The picture beside the file list of the Open dialog.

use crate::dialog::is_raw_path;
use crate::ours::orientation_of;
use crate::picture::{turn, Picture};
use egui_file_dialog::FileDialog;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

/// The picture beside the file list. The camera's embedded preview, kept
/// for the files already seen this time. One thread reads them and takes
/// the newest request: the selection moves faster than a card is read.
pub(crate) struct Preview {
    shown: PathBuf,
    texture: Option<egui::TextureHandle>,
    missing: bool,
    asks: mpsc::Sender<PathBuf>,
    rx: Receiver<Loaded>,
    cache: Vec<(PathBuf, Cached)>,
}

struct Loaded {
    path: PathBuf,
    picture: Option<Picture>,
}

#[derive(Clone)]
enum Cached {
    Image(egui::TextureHandle),
    Missing,
}

impl Preview {
    pub(crate) fn new(ctx: egui::Context) -> Self {
        let (asks, asked) = mpsc::channel::<PathBuf>();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(mut path) = asked.recv() {
                while let Ok(newer) = asked.try_recv() {
                    path = newer;
                }
                // A file a decoder stops on has no preview.
                let picture = catch_unwind(|| load_preview(&path)).ok().flatten();
                if tx.send(Loaded { path, picture }).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { shown: PathBuf::new(), texture: None, missing: false, asks, rx, cache: Vec::new() }
    }

    pub(crate) fn panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, dia: &FileDialog) {
        let Some(entry) = dia.selected_entry().filter(|e| e.is_file()) else {
            ui.label("Select a file.");
            return;
        };
        let path = entry.to_path_buf();
        ui.label(entry.file_name());
        self.poll(ctx);
        self.ensure(&path);
        if let Some(texture) = &self.texture {
            let [w, h] = texture.size();
            let max_w = ui.available_width().max(1.0);
            let max_h = ui.available_height().max(1.0);
            let scale = (max_w / w as f32).min(max_h / h as f32);
            let size = egui::vec2(w as f32 * scale, h as f32 * scale);
            ui.image((texture.id(), size));
        } else if self.missing {
            ui.label("This file has no preview.");
        } else {
            ui.label("Reading the preview…");
        }
    }

    fn ensure(&mut self, path: &Path) {
        if self.shown == path {
            return;
        }
        self.shown = path.to_path_buf();
        self.texture = None;
        self.missing = false;
        match self.cache.iter().find(|(p, _)| p == path).map(|(_, cached)| cached.clone()) {
            Some(cached) => self.set(cached),
            // The reader is gone only with the program.
            None => self.missing = self.asks.send(path.to_path_buf()).is_err(),
        }
    }

    fn set(&mut self, cached: Cached) {
        match cached {
            Cached::Image(texture) => {
                self.texture = Some(texture);
                self.missing = false;
            }
            Cached::Missing => {
                self.texture = None;
                self.missing = true;
            }
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(loaded) = self.rx.try_recv() {
            let cached = match loaded.picture {
                Some(picture) => Cached::Image(ctx.load_texture(
                    loaded.path.display().to_string(),
                    egui::ColorImage::from_rgba_unmultiplied([picture.width, picture.height], &picture.rgba),
                    egui::TextureOptions::LINEAR,
                )),
                None => Cached::Missing,
            };
            if loaded.path == self.shown {
                self.set(cached.clone());
            }
            self.remember(loaded.path, cached);
        }
    }

    fn remember(&mut self, path: PathBuf, cached: Cached) {
        self.cache.retain(|(p, _)| p != &path);
        self.cache.push((path, cached));
        if self.cache.len() > 24 {
            self.cache.remove(0);
        }
    }
}

fn load_preview(path: &Path) -> Option<Picture> {
    let (image, orientation) = if is_raw_path(path) {
        let source = mimizan_core::decode::raw_source(path).ok()?;
        (raw_preview(&source)?, orientation_of(&source))
    } else {
        (image::open(path).ok()?, 1)
    };
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    let (rgba, width, height) = orient_preview(rgba.into_raw(), width as usize, height as usize, orientation);
    Some(fit_preview(rgba, width, height, 480))
}

/// The preview turned the way the camera asked. A frame whose sides were
/// already swapped is left as stored, so a portrait preview is not turned
/// a second time. A flip or a half turn does not swap the sides, and the
/// stored frame is the one to turn: an upside-down shot would stay so.
fn orient_preview(rgba: Vec<u8>, width: usize, height: usize, orientation: u8) -> (Vec<u8>, usize, usize) {
    let swaps = matches!(orientation, 5..=8);
    if matches!(orientation, 2..=4) || (swaps && width > height) {
        turn(rgba, width, height, orientation)
    } else {
        (rgba, width, height)
    }
}

fn raw_preview(source: &rawler::rawsource::RawSource) -> Option<image::DynamicImage> {
    // The largest embedded JPEG is often the full frame. The dialog wants
    // a preview, so the candidates are the small ones, largest first. One
    // that does not decode gives way to the next.
    for bytes in embedded_jpegs(source.buf()) {
        if let Ok(image) = image::load_from_memory(bytes) {
            return Some(image);
        }
    }
    let decoder = rawler::get_decoder(source).ok()?;
    let params = rawler::decoders::RawDecodeParams::default();
    decoder.thumbnail_image(source, &params).ok().flatten()
}

/// The JPEGs in the file that are still a preview: at least 8 KB, at most
/// 512 KB, largest first. Bigger than that is the full frame.
fn embedded_jpegs(bytes: &[u8]) -> Vec<&[u8]> {
    let mut found = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == 0xFF && bytes[i + 1] == 0xD8 {
            if let Some(end) = jpeg_end(bytes, i) {
                let len = end - i;
                if (8 * 1024..=512 * 1024).contains(&len) {
                    found.push(i..end);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    found.sort_by_key(|range| std::cmp::Reverse(range.len()));
    found.into_iter().map(|range| &bytes[range]).collect()
}

/// The byte after a JPEG that starts at `start` (the FF D8), if the markers
/// parse. Entropy data uses FF 00 for a literal FF and FF D0–D7 to restart
/// a scan, so a real end marker is not hidden in it.
fn jpeg_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start + 2;
    while j + 1 < bytes.len() {
        if bytes[j] != 0xFF {
            j += 1;
            continue;
        }
        while j < bytes.len() && bytes[j] == 0xFF {
            j += 1;
        }
        let marker = *bytes.get(j)?;
        j += 1;
        if marker == 0xD9 {
            return Some(j);
        }
        if marker == 0xD8 || marker == 0x00 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        let seglen = u16::from_be_bytes([*bytes.get(j)?, *bytes.get(j + 1)?]) as usize;
        if seglen < 2 || j + seglen > bytes.len() {
            return None;
        }
        j += seglen;
        if marker == 0xDA {
            while j + 1 < bytes.len() {
                if bytes[j] != 0xFF {
                    j += 1;
                    continue;
                }
                let next = bytes[j + 1];
                if next == 0x00 || (0xD0..=0xD7).contains(&next) {
                    j += 2;
                    continue;
                }
                if next == 0xD9 {
                    return Some(j + 2);
                }
                return None;
            }
            return None;
        }
    }
    None
}

fn fit_preview(rgba: Vec<u8>, width: usize, height: usize, edge: u32) -> Picture {
    let long = width.max(height).max(1) as u32;
    let Some(image) = image::RgbaImage::from_raw(width as u32, height as u32, rgba) else {
        return Picture { width: 0, height: 0, rgba: Vec::new() };
    };
    if long <= edge {
        let (width, height) = (image.width() as usize, image.height() as usize);
        return Picture { width, height, rgba: image.into_raw() };
    }
    let tw = (image.width() * edge / long).max(1);
    let th = (image.height() * edge / long).max(1);
    let out = image::imageops::resize(&image, tw, th, image::imageops::FilterType::Triangle);
    Picture { width: tw as usize, height: th as usize, rgba: out.into_raw() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_has_no_preview() {
        assert!(load_preview(Path::new("/no/such/file.nef")).is_none());
    }

    #[test]
    fn the_preview_fits_the_panel() {
        let px = vec![0u8; 8 * 4 * 4];
        let fitted = fit_preview(px, 8, 4, 4);
        assert_eq!((fitted.width, fitted.height), (4, 2));
        assert_eq!(fitted.rgba.len(), 4 * 2 * 4);
    }

    /// Orientation 3 is stored upside down and does not swap the sides, so
    /// the preview is turned. A portrait frame tagged as turned is already
    /// the right way up and is left.
    #[test]
    fn a_preview_stored_upside_down_is_turned_and_a_portrait_one_is_not() {
        let px = vec![255, 0, 0, 255, 0, 255, 0, 255];
        let (out, w, h) = orient_preview(px.clone(), 2, 1, 3);
        assert_eq!((w, h), (2, 1));
        assert_eq!(&out[..4], &[0, 255, 0, 255]);
        let (flipped, _, _) = orient_preview(px.clone(), 2, 1, 2);
        assert_eq!(&flipped[..4], &[0, 255, 0, 255]);
        let (_, w, h) = orient_preview(px, 2, 1, 6);
        assert_eq!((w, h), (1, 2));
        let tall = vec![9u8; 2 * 4];
        let (out, w, h) = orient_preview(tall.clone(), 1, 2, 8);
        assert_eq!((w, h), (1, 2));
        assert_eq!(out, tall);
    }

    #[test]
    fn a_restart_marker_does_not_hide_the_end_of_a_jpeg() {
        let bytes = [0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x04, 0x00, 0x00, 0x12, 0xFF, 0xD0, 0x34, 0xFF, 0xD9];
        assert_eq!(jpeg_end(&bytes, 0), Some(bytes.len()));
    }

    #[test]
    fn the_largest_preview_jpeg_is_tried_first() {
        let jpeg = |n: usize, mark: u8| {
            let mut bytes = vec![0u8; n];
            bytes[0] = 0xFF;
            bytes[1] = 0xD8;
            bytes[2] = mark;
            bytes[n - 2] = 0xFF;
            bytes[n - 1] = 0xD9;
            bytes
        };
        let mut bytes = jpeg(8 * 1024, 1);
        bytes.extend(jpeg(9 * 1024, 2));
        let found = embedded_jpegs(&bytes);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].len(), found[0][2]), (9 * 1024, 2));
        assert_eq!((found[1].len(), found[1][2]), (8 * 1024, 1));
    }
}
