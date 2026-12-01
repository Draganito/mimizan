//! A developed picture: read from the work folder, turned, put on the
//! graphics card and painted into a pane.

use anyhow::{Context, Result};
use std::path::Path;

pub(crate) struct Picture {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) rgba: Vec<u8>,
}

pub(crate) struct View {
    /// Screen points per pixel of the Mimizan picture.
    pub(crate) mag: f32,
    pub(crate) pan: egui::Vec2,
}

/// A picture on the graphics card: one texture, or a grid of them where
/// the picture is larger than the card's largest. A texture over that
/// limit is not refused by the renderer, it ends the program, and the
/// limit is 8192 pixels with the Windows build: under a 45-megapixel
/// frame.
pub(crate) struct Tiled {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Each tile's place in the picture, `[x, y, w, h]`, and its texture.
    tiles: Vec<([usize; 4], egui::TextureHandle)>,
}

impl Tiled {
    pub(crate) fn upload(ctx: &egui::Context, name: &str, picture: &Picture) -> Self {
        let options = egui::TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            minification: egui::TextureFilter::Linear,
            ..Default::default()
        };
        let max_side = ctx.input(|i| i.max_texture_side);
        let tiles = tile_grid(picture.width, picture.height, max_side)
            .into_iter()
            .map(|[x, y, w, h]| {
                let image = if (w, h) == (picture.width, picture.height) {
                    egui::ColorImage::from_rgba_unmultiplied([w, h], &picture.rgba)
                } else {
                    let mut rgba = Vec::with_capacity(4 * w * h);
                    for row in y..y + h {
                        let at = 4 * (row * picture.width + x);
                        rgba.extend_from_slice(&picture.rgba[at..at + 4 * w]);
                    }
                    egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba)
                };
                ([x, y, w, h], ctx.load_texture(format!("{name}-{x}-{y}"), image, options))
            })
            .collect();
        Self { width: picture.width, height: picture.height, tiles }
    }
}

/// The tiles, `[x, y, w, h]`, a `width` × `height` picture is cut into so
/// that none has a side over `max_side`: one tile when it fits.
fn tile_grid(width: usize, height: usize, max_side: usize) -> Vec<[usize; 4]> {
    let max_side = max_side.max(1);
    let mut tiles = Vec::new();
    for y in (0..height).step_by(max_side) {
        for x in (0..width).step_by(max_side) {
            tiles.push([x, y, max_side.min(width - x), max_side.min(height - y)]);
        }
    }
    tiles
}

pub(crate) fn paint(ui: &egui::Ui, pane: egui::Rect, title: &str, texture: Option<&Tiled>, view: &View) {
    let painter = ui.painter_at(pane);
    painter.rect_filled(pane, 0.0, egui::Color32::from_rgb(18, 18, 18));
    if let Some(picture) = texture {
        let shown = egui::vec2(picture.width as f32, picture.height as f32) * view.mag;
        let corner = origin(pane, shown, view.pan);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        // Neighbours share the edge they are computed to, so no gap opens.
        let at = |x: usize, y: usize| corner + egui::vec2(x as f32, y as f32) * view.mag;
        for ([x, y, w, h], texture) in &picture.tiles {
            let dest = egui::Rect::from_min_max(at(*x, *y), at(x + w, y + h));
            if dest.intersects(pane) {
                painter.image(texture.id(), dest, uv, egui::Color32::WHITE);
            }
        }
    }
    let label = egui::Rect::from_min_size(pane.min, egui::vec2(pane.width(), 22.0));
    painter.rect_filled(label, 0.0, egui::Color32::from_black_alpha(160));
    painter.text(
        label.left_center() + egui::vec2(8.0, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.0),
        egui::Color32::WHITE,
    );
}

/// The stored pixels, turned the way the camera asked. Four bytes a pixel.
pub(crate) fn turn(px: Vec<u8>, width: usize, height: usize, orientation: u8) -> (Vec<u8>, usize, usize) {
    if orientation <= 1 || width == 0 || height == 0 || px.len() != width * height * 4 {
        return (px, width, height);
    }
    let (nw, nh) = match orientation {
        5..=8 => (height, width),
        _ => (width, height),
    };
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = match orientation {
                2 => (width - 1 - x, y),
                3 => (width - 1 - x, height - 1 - y),
                4 => (x, height - 1 - y),
                5 => (y, x),
                6 => (height - 1 - y, x),
                7 => (height - 1 - y, width - 1 - x),
                8 => (y, width - 1 - x),
                _ => (x, y),
            };
            let s = (y * width + x) * 4;
            let d = (dy * nw + dx) * 4;
            out[d..d + 4].copy_from_slice(&px[s..s + 4]);
        }
    }
    (out, nw, nh)
}

pub(crate) fn load_picture(path: &Path) -> Result<Picture> {
    let image = image::open(path).with_context(|| format!("reading {}", path.display()))?.into_rgba8();
    let (width, height) = image.dimensions();
    Ok(Picture { width: width as usize, height: height as usize, rgba: image.into_raw() })
}

pub(crate) fn fit_mag(pane: egui::Vec2, image: egui::Vec2) -> f32 {
    if image.x <= 0.0 || image.y <= 0.0 {
        return 1.0;
    }
    (pane.x / image.x).min(pane.y / image.y).clamp(0.02, 32.0)
}

fn origin(pane: egui::Rect, shown: egui::Vec2, pan: egui::Vec2) -> egui::Pos2 {
    pane.center() - shown * 0.5 + pan
}

fn image_norm(pane: egui::Rect, shown: egui::Vec2, pan: egui::Vec2, screen: egui::Pos2) -> egui::Vec2 {
    let top_left = origin(pane, shown, pan);
    (screen - top_left) / shown
}

pub(crate) fn pan_keeping(
    pane: egui::Rect,
    old: egui::Vec2,
    new: egui::Vec2,
    pan: egui::Vec2,
    cursor: egui::Pos2,
) -> egui::Vec2 {
    let norm = image_norm(pane, old, pan, cursor);
    (cursor - pane.center()) + new * 0.5 - new * norm
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the picture and the card, no tile is larger than the
    /// card takes, the tiles cover every pixel once, and a picture that
    /// fits is one texture as before.
    #[test]
    fn a_picture_is_cut_into_textures_the_card_takes() {
        assert_eq!(tile_grid(6048, 4032, 8192), vec![[0, 0, 6048, 4032]]);
        assert_eq!(tile_grid(8192, 8192, 8192), vec![[0, 0, 8192, 8192]]);
        assert_eq!(
            tile_grid(8256, 5504, 8192),
            vec![[0, 0, 8192, 5504], [8192, 0, 64, 5504]],
            "a 45 MP frame on the Windows build"
        );
        for (w, h, max) in [(9504, 6336, 8192), (11648, 8736, 4096), (5, 3, 2), (1, 1, 1), (7, 7, 0)] {
            let tiles = tile_grid(w, h, max);
            let mut seen = vec![0u8; w * h];
            for [x, y, tw, th] in tiles {
                assert!(tw >= 1 && th >= 1 && tw <= max.max(1) && th <= max.max(1));
                for row in y..y + th {
                    for col in x..x + tw {
                        seen[row * w + col] += 1;
                    }
                }
            }
            assert!(seen.iter().all(|n| *n == 1), "{w}x{h} at {max}");
        }
        assert!(tile_grid(0, 10, 8192).is_empty());
    }

    #[test]
    fn a_turned_camera_stands_up() {
        // Two pixels, red then green. Orientation 8 is rotate 270° clockwise,
        // so the green one is on top.
        let px = [255, 0, 0, 255, 0, 255, 0, 255];
        let (out, w, h) = turn(px.to_vec(), 2, 1, 8);
        assert_eq!((w, h), (1, 2));
        assert_eq!(out, [0, 255, 0, 255, 255, 0, 0, 255]);
        let (same, w, h) = turn(px.to_vec(), 2, 1, 1);
        assert_eq!((w, h), (2, 1));
        assert_eq!(same, px);
    }

    #[test]
    fn the_centre_of_the_pane_is_the_centre_of_the_picture() {
        let pane = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 200.0));
        let shown = egui::vec2(100.0, 50.0);
        let norm = image_norm(pane, shown, egui::Vec2::ZERO, pane.center());
        assert!((norm.x - 0.5).abs() < 1e-4);
        assert!((norm.y - 0.5).abs() < 1e-4);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let pane = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
        let old = egui::vec2(200.0, 150.0);
        let pan = egui::vec2(30.0, -10.0);
        let cursor = egui::pos2(420.0, 280.0);
        let before = image_norm(pane, old, pan, cursor);
        let new = old * 2.0;
        let kept = pan_keeping(pane, old, new, pan, cursor);
        let after = image_norm(pane, new, kept, cursor);
        assert!((before.x - after.x).abs() < 1e-4);
        assert!((before.y - after.y).abs() < 1e-4);
    }
}
