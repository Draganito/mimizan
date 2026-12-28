//! A roll of horizontal strips. Only the rows touching the viewport have
//! widgets. Print previews keep a bounded cache beyond the visible rows.
use super::proofs::Proof;
use super::*;

const GAP: f32 = 10.0;
const RED: Color32 = Color32::from_rgb(232, 72, 58);

#[derive(Clone, Copy)]
struct Grid {
    cols: usize,
    tile: Vec2,
}

impl Grid {
    fn fit(width: f32, columns: usize) -> Self {
        let cols = columns.min((width / 106.0).floor() as usize).max(1);
        let w = (width / cols as f32).floor().max(1.0);
        Self { cols, tile: Vec2::new(w, (w * TILE_IMG_H / TILE_W).round() + 2.0 * PERF_H + EDGE_H) }
    }

    fn pitch(self) -> f32 {
        self.tile.y + GAP
    }

    fn frame(self, origin: Pos2, pos: usize) -> Rect {
        let x = (pos % self.cols) as f32 * self.tile.x;
        let y = (pos / self.cols) as f32 * self.pitch();
        Rect::from_min_size(origin + Vec2::new(x, y), self.tile)
    }
}

/// Pencil and stars are annotations on the contact sheet, never on the print.
fn annotations(p: &egui::Painter, rect: Rect, picked: bool, stars: u8, edited: bool, current: bool) {
    let edge = rect.bottom() - EDGE_H - PERF_H * 0.5;
    if picked {
        let c = Pos2::new(rect.center().x, rect.center().y - EDGE_H * 0.5);
        let r = (rect.size() - Vec2::new(12., 2. * PERF_H + EDGE_H)) * 0.5;
        let stroke = (0..=54).map(|i| {
            let t = i as f32 * 0.125 - 1.2;
            let x = t.cos() * r.x;
            c + Vec2::new(x, t.sin() * r.y - x * 0.05 + (t * 3.).sin() * 1.7)
        });
        p.add(egui::Shape::line(stroke.collect(), egui::Stroke::new(2.5, RED)));
    }
    if stars > 0 {
        let label = "★".repeat(stars as usize);
        let start = Pos2::new(rect.left() + 5.0, edge);
        let size = Vec2::new(14.0 * stars as f32 + 4.0, PERF_H);
        p.rect_filled(Rect::from_min_size(start - Vec2::new(2., PERF_H / 2.), size), 0., FILM_BASE);
        p.text(start, egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(12.), AMBER);
    }
    if edited {
        let spot = Pos2::new(rect.right() - 10., edge);
        p.circle_filled(spot, 6., FILM_BASE);
        p.circle_filled(spot, 3., AMBER);
    }
    if current {
        let top = Pos2::new(rect.center().x, rect.top() + PERF_H * 0.5);
        p.rect_filled(Rect::from_center_size(top, Vec2::new(46., PERF_H)), 0., FILM_BASE);
        p.text(top, egui::Align2::CENTER_CENTER, "OPEN", egui::FontId::monospace(10.), AMBER);
    }
}

impl App {
    pub(super) fn contact_grid(&mut self, ui: &mut egui::Ui, visible: &[usize]) {
        let Some(folder) = &mut self.folder else {
            ui.centered_and_justified(|ui| ui.label("Drop a folder of RAW files here."));
            return;
        };
        let sheet = &mut self.contact;
        let mut bad = Vec::new();
        let mut wanted = Vec::new();
        let mut click = None;
        let mut asks = folder.asks;
        let mut keep = vec![false; folder.entries.len()];
        let mut shown = 0;
        if sheet.prints {
            sheet.proofs.poll(ui.ctx());
        }
        let mut area = egui::ScrollArea::vertical().id_salt("contact-grid").auto_shrink([false; 2]);
        if sheet.reset_scroll {
            area = area.vertical_scroll_offset(0.0);
            sheet.reset_scroll = false;
        }
        ui.spacing_mut().scroll.floating = false;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        area.show_viewport(ui, |ui, view| {
            let grid = Grid::fit(ui.available_width(), sheet.columns);
            sheet.fitted_columns = grid.cols;
            let rows = visible.len().div_ceil(grid.cols);
            let height = (rows as f32 * grid.pitch() - GAP).max(0.);
            let width = grid.tile.x * grid.cols as f32;
            let (film, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            let clip = ui.clip_rect();
            if rows == 0 {
                let note = if folder.entries.is_empty() && !folder.subdirs.is_empty() {
                    "Choose a subfolder above"
                } else if folder.entries.is_empty() {
                    "No RAW files in this folder"
                } else {
                    "No matching frames"
                };
                ui.painter().text(
                    clip.center(),
                    egui::Align2::CENTER_CENTER,
                    note,
                    egui::FontId::proportional(16.),
                    ui.visuals().weak_text_color(),
                );
            }
            if let Some(pos) = sheet.reveal.take().filter(|&pos| pos < visible.len()) {
                ui.scroll_to_rect(grid.frame(film.min, pos), None);
            }
            let centre = view.center().y;
            let reach = view.height().max(grid.pitch());
            let near = visible_tiles(
                0.,
                grid.pitch(),
                rows,
                centre - reach * THUMB_KEEP_SCREENS,
                centre + reach * THUMB_KEEP_SCREENS,
            );
            let start = near.start * grid.cols;
            let end = (near.end * grid.cols).min(visible.len());
            for (pos, &i) in visible.iter().enumerate().take(end).skip(start) {
                let e = &mut folder.entries[i];
                let rect = grid.frame(film.min, pos);
                let dist = (rect.center().y - clip.center().y).abs();
                if !sheet.prints && e.state == ThumbState::Pending && dist < reach * 2.5 {
                    wanted.push((dist, i));
                }
                keep[i] = true;
                if !rect.intersects(clip) {
                    e.texture = None;
                    continue;
                }
                let resp = ui.interact(rect, ui.id().with(&e.path), Sense::click());
                let selected = sheet.selection.contains(&e.path);
                let thumbnail = FrameView::Thumbnail(self.thumbnail_look.0, self.thumbnail_look.1);
                let mut pending = sheet.prints;
                let view = if sheet.prints {
                    shown += 1;
                    let proof = sheet.proofs.get(&e.path);
                    pending = proof.is_none();
                    match proof {
                        Some(Proof::Ready(tex)) => FrameView::Proof(tex),
                        Some(Proof::Failed(err)) => FrameView::Failed(err),
                        None => thumbnail,
                    }
                } else {
                    thumbnail
                };
                let resp = paint_frame(ui, e, rect, resp, selected, view, &mut bad);
                // Keep the frame recognisable while the RAW develops,
                // but never pass a camera thumbnail off as a proof.
                if pending {
                    let active = sheet.proofs.developing(&e.path);
                    let status = if !sheet.proofs.active() {
                        "Paused"
                    } else if active {
                        "Developing…"
                    } else {
                        "Queued"
                    };
                    let mut image = rect.shrink2(Vec2::new(3., PERF_H + 3.));
                    image.max.y -= EDGE_H;
                    let painter = ui.painter();
                    painter.rect_filled(image, 0., Color32::from_black_alpha(140));
                    painter.rect_filled(
                        Rect::from_center_size(image.center(), Vec2::new(92., 24.)),
                        3.,
                        FILM_BASE,
                    );
                    painter.text(
                        image.center(),
                        egui::Align2::CENTER_CENTER,
                        status,
                        egui::FontId::proportional(13.),
                        if active { AMBER } else { Color32::LIGHT_GRAY },
                    );
                }
                let (picked, stars, edited) = sheet.annotations(e);
                annotations(
                    ui.painter(),
                    rect,
                    picked,
                    stars,
                    edited,
                    self.current_path.as_deref() == Some(&e.path),
                );
                // A pending command owns this frame. In particular, Copy
                // and Open must keep their source despite a later click.
                if resp.clicked() && sheet.action.is_none() {
                    click = Some((pos, resp.double_clicked(), ui.input(|i| i.modifiers)));
                }
            }
        });
        if sheet.prints {
            sheet.proofs.finish_frame(ui.ctx(), shown);
        }
        for (e, keep) in folder.entries.iter_mut().zip(keep) {
            if !keep {
                e.texture = None;
                if e.state == ThumbState::Ready {
                    e.thumb = None;
                    e.state = ThumbState::Pending;
                    asks = asks.wrapping_add(1);
                    e.ask = asks;
                }
            }
        }
        folder.asks = asks;
        if let Some((pos, double, mods)) = click {
            sheet.selection.click(visible, folder, pos, mods.command, mods.shift);
            if double && mods.is_none() {
                sheet.action = Some(Action::Open);
            }
        }
        self.request_frames(wanted, bad);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_strips_of_six_and_no_partial_overflow() {
        let grid = Grid::fit(1234., 6);
        let last = grid.frame(Pos2::ZERO, 35);
        assert_eq!(last.top(), grid.pitch() * 5.);
        assert!(last.right() <= 1234.);
        assert_eq!(grid.frame(Pos2::ZERO, 36).left(), 0.);
        assert_eq!(Grid::fit(1., 12).cols, 1);
        assert_eq!(Grid::fit(800., 12).cols, 7);
    }
}
