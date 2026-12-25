//! Linked light table. Render the actual recipes one at a time, sending
//! just screen-sized proofs to the UI, never full-resolution sessions.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

enum Proof {
    Waiting,
    Ready(TextureHandle),
    Failed(String),
}

pub(super) struct Comparison {
    frames: Vec<(String, Proof)>,
    images: Receiver<(usize, Result<ColorImage, String>)>,
    cancel: Arc<AtomicBool>,
    zoom: f32,
    offset: Vec2,
}

impl Drop for Comparison {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl App {
    pub(super) fn begin_compare(&mut self, paths: Vec<PathBuf>) -> anyhow::Result<()> {
        anyhow::ensure!((2..=4).contains(&paths.len()), "Select two to four frames.");
        let renderer = sheet_export::Renderer::new(self);
        let ctx = self.ctx.clone();
        let frames = paths.iter().map(|path| (file_label(path), Proof::Waiting)).collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (tx, images) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("contact-compare".into()).spawn(move || {
            for (i, path) in paths.iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let image = renderer
                    .preview(path, 2400, &stop)
                    .map(|rgb| ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], &rgb))
                    .map_err(|e| format!("{e:#}"));
                if tx.send((i, image)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        })?;
        self.contact.comparison = Some(Comparison { frames, images, cancel, zoom: 1., offset: Vec2::ZERO });
        Ok(())
    }

    pub(super) fn compare_prints(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let comparison = self.contact.comparison.as_mut().unwrap();
        while let Ok((i, image)) = comparison.images.try_recv() {
            comparison.frames[i].1 = match image {
                Ok(image) => {
                    Proof::Ready(ctx.load_texture(format!("proof-{i}"), image, TextureOptions::LINEAR))
                }
                Err(message) => Proof::Failed(message),
            };
        }
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::G));
        egui::Panel::top("contact-compare").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.add(Chip::action("Contact sheet").icon(Icon::ContactSheet)).clicked() {
                    close = true;
                }
                toolbar::sep(ui);
                ui.label(format!("Compare   ·   {:.1}×", comparison.zoom));
                if ui.add(Chip::action("Fit")).clicked() {
                    comparison.zoom = 1.;
                    comparison.offset = Vec2::ZERO;
                }
                ui.weak(
                    "Scroll to zoom together, drag to pan. Double-click to fit.   ·   Proofs up to 2400 px",
                );
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(FILM_BASE)).show(ui, |ui| {
            let view = ui.available_rect_before_wrap();
            let rows = comparison.frames.len().div_ceil(2);
            let size = view.size() / Vec2::new(2., rows as f32);
            let (rect, resp) = ui.allocate_exact_size(view.size(), Sense::click_and_drag());
            if resp.hovered() {
                let scale = ui.input(|i| i.zoom_delta() * (i.smooth_scroll_delta.y / 300.).exp());
                comparison.zoom = (comparison.zoom * scale).clamp(1., 12.);
            }
            if resp.double_clicked() {
                comparison.zoom = 1.;
            }
            let limit = Vec2::splat((comparison.zoom - 1.) * 0.5);
            comparison.offset = (comparison.offset + resp.drag_delta() / size).clamp(-limit, limit);
            for (i, (name, proof)) in comparison.frames.iter().enumerate() {
                let origin = rect.min + size * Vec2::new((i % 2) as f32, (i / 2) as f32);
                let tile = Rect::from_min_size(origin, size).shrink(6.);
                let frame = Rect::from_min_max(tile.min, tile.max - Vec2::new(0., 22.));
                let p = ui.painter().with_clip_rect(frame);
                match proof {
                    Proof::Ready(tex) => {
                        let fit = (frame.size() / tex.size_vec2()).min_elem();
                        let dest = Rect::from_center_size(
                            frame.center() + comparison.offset * frame.size(),
                            tex.size_vec2() * fit * comparison.zoom,
                        );
                        p.image(
                            tex.id(),
                            dest,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                            Color32::WHITE,
                        );
                    }
                    Proof::Waiting => {
                        p.text(
                            frame.center(),
                            egui::Align2::CENTER_CENTER,
                            "Developing…",
                            egui::FontId::proportional(14.),
                            AMBER,
                        );
                    }
                    Proof::Failed(text) => {
                        let lines = p.layout(
                            text.clone(),
                            egui::FontId::proportional(14.),
                            Color32::LIGHT_RED,
                            frame.width(),
                        );
                        p.galley(frame.min, lines, Color32::LIGHT_RED);
                    }
                }
                ui.painter().text(
                    tile.center_bottom(),
                    egui::Align2::CENTER_BOTTOM,
                    truncate_middle(name, (tile.width() / 8.) as usize),
                    egui::FontId::proportional(13.),
                    AMBER,
                );
            }
        });
        if close {
            self.contact.comparison = None;
            ctx.request_repaint();
        }
    }
}
