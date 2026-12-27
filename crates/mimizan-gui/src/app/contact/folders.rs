//! Folder tiles have their own scroll position, never a place in the frame order.
use super::*;

const WIDTH: f32 = 120.0;
const HEIGHT: f32 = 84.0;

impl App {
    pub(super) fn contact_folders(&mut self, ui: &mut egui::Ui) {
        let Some(folder) = &self.folder else { return };
        let enabled = self.folder_list.is_none() && self.can_browse_sheet();
        let chosen = ui
            .add_enabled_ui(enabled, |ui| folder_row(ui, folder, sandboxed(), self.grant_root().as_deref()));
        if let Some(path) = chosen.inner {
            // Leave the current listing, filter and selection alone until the read succeeds.
            self.set_folder(&path);
        }
    }
}

fn folder_row(ui: &mut egui::Ui, folder: &Folder, sandbox: bool, root: Option<&Path>) -> Option<PathBuf> {
    let parent =
        folder.path.parent().filter(|p| !p.as_os_str().is_empty() && crumb_is_open(sandbox, root, p, false));
    let n = folder.subdirs.len();
    // Remember the choice for mixed folders. A listing with only folders
    // starts open, but can still be folded until the next successful read.
    let only_folders = folder.entries.is_empty().then_some(folder.generation);
    let id = ui.id().with(("contact-folders", only_folders));
    let expanded = n > 0 && ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
    let mut chosen = None;
    ui.horizontal_top(|ui| {
        let buttons = |ui: &mut egui::Ui| {
            if n > 0 {
                let arrow = if expanded { "⏷" } else { "›" };
                if ui
                    .add(Chip::toggle(&format!("{arrow} Folders ({n})"), expanded))
                    .on_hover_text(if expanded { "Hide subfolders" } else { "Show subfolders" })
                    .clicked()
                {
                    ui.data_mut(|d| d.insert_temp(id, !expanded));
                }
            }
            let up = ui.add_enabled(parent.is_some(), Chip::action("Up one level"));
            if let Some(path) = parent {
                if up.on_hover_text(path.display().to_string()).clicked() {
                    chosen = Some(path.to_path_buf());
                }
            }
        };
        if !expanded {
            ui.horizontal(buttons);
            return;
        }
        ui.vertical(buttons);
        ui.spacing_mut().scroll.floating = false;
        ui.style_mut().always_scroll_the_only_direction = true;
        egui::ScrollArea::horizontal().id_salt(("contact-subdirs", folder.generation)).show(ui, |ui| {
            let (row, _) = ui.allocate_exact_size(Vec2::new(n as f32 * WIDTH, HEIGHT), Sense::hover());
            let clip = ui.clip_rect();
            for i in visible_tiles(row.left(), WIDTH, n, clip.left(), clip.right()) {
                let dir = &folder.subdirs[i];
                let rect = tile_rect(row.min, WIDTH, HEIGHT, i);
                let resp = ui.interact(rect, ui.id().with((folder.generation, i)), Sense::click());
                if paint_folder_tile(ui, dir, rect, resp).clicked()
                    && crumb_is_open(sandbox, root, &dir.path, false)
                {
                    chosen = Some(dir.path.clone());
                }
            }
        });
    });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Event, Modifiers, PointerButton};

    #[test]
    fn contact_folders_keep_the_strip_shape_and_clear_the_name() {
        let tile = tile_rect(pos2(12., 20.), WIDTH, HEIGHT, 1);
        let icon = folder_icon_rect(tile);
        let (w, h, _) = film_frame(1, 800., TILE_IMG_H + 2. * PERF_H + EDGE_H, 0.);
        let strip = folder_icon_rect(tile_rect(Pos2::ZERO, w, h, 0));
        assert!((strip.width() - 96.).abs() < 0.01);
        assert!((strip.height() - 73.44).abs() < 0.01);
        assert!((icon.aspect_ratio() - strip.aspect_ratio()).abs() < 0.001);
        assert!(icon.width() >= 76. && icon.width() < strip.width());
        assert_eq!(icon.center().x, tile.center().x);
        assert!(icon.top() >= tile.top() + 4.);
        assert!(icon.bottom() <= tile.bottom() - EDGE_H - 4.);
    }

    fn listing() -> Folder {
        let path = PathBuf::from("negatives/2026");
        let subdirs = (1..=100)
            .map(|i| {
                let name = format!("roll {i}");
                browser::SubDir { path: path.join(&name), name, raws: None }
            })
            .collect();
        Folder { path, subdirs, generation: 1, entries: vec![], asks: 0 }
    }

    fn click(ctx: &egui::Context, folder: &Folder, at: Pos2, enabled: bool, root: &Path) -> Option<PathBuf> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut chosen = None;
        for events in [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400., 300.)));
            let input = egui::RawInput { events, screen_rect, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let row = ui.add_enabled_ui(enabled, |ui| folder_row(ui, folder, true, Some(root)));
                assert!(row.response.rect.width() <= 400.);
                chosen = row.inner;
            });
            output.textures_delta.clear();
        }
        chosen
    }

    #[test]
    fn folder_only_listings_open_afresh_and_respect_disabled_controls() {
        let ctx = egui::Context::default();
        let mut folder = listing();
        let tile = pos2(160., 40.);
        let first = Some(folder.subdirs[0].path.clone());
        assert_eq!(click(&ctx, &folder, tile, true, &folder.path), first);
        assert_eq!(click(&ctx, &folder, tile, false, &folder.path), None);
        click(&ctx, &folder, pos2(25., 15.), true, &folder.path);
        assert_eq!(click(&ctx, &folder, tile, true, &folder.path), None);
        folder.generation += 1;
        assert_eq!(click(&ctx, &folder, tile, true, &folder.path), first);
    }

    #[test]
    fn even_a_leaf_has_an_up_button_but_it_stops_at_the_grant() {
        let mut folder = listing();
        folder.subdirs.clear();
        let ctx = egui::Context::default();
        let up = pos2(25., 15.);
        let root = Path::new("negatives");
        assert_eq!(click(&ctx, &folder, up, true, root).as_deref(), Some(root));
        assert_eq!(click(&ctx, &folder, up, true, &folder.path), None);
    }
}
