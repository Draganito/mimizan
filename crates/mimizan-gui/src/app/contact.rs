//! The contact sheet browses the open folder, not a catalogue.
//! No editor shortcut or click on a frame develops a file behind the sheet.
mod batch;
mod compare;
mod folders;
mod grid;
mod proofs;
mod selection;

use super::*;
use crate::paper_strip::AMBER;
use egui::Key;
use selection::Selection;
use sheet_index::{Filter, Medium, SheetIndex};

/// B remains a shortcut for browsing. A held key must not switch back
/// as soon as the other view takes over the keyboard.
pub(super) fn sheet_shortcut(input: &egui::InputState) -> bool {
    input.events.iter().any(|event| {
        matches!(event, egui::Event::Key {
            key: Key::G | Key::B, pressed: true, repeat: false, modifiers, ..
        } if modifiers.is_none())
    })
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Close,
    Open,
    Pick,
    Rate(u8),
    Copy,
    Paste(bool),
    Undo,
    Export,
    Compare,
}

#[derive(Default)]
pub(super) struct Sheet {
    pub open: bool,
    pub index: SheetIndex,
    directory: PathBuf,
    filter: Filter,
    selection: Selection,
    columns: usize,
    fitted_columns: usize,
    reverse: bool,
    by_rating: bool,
    reset_scroll: bool,
    reveal: Option<usize>,
    pub(super) reveal_current: bool,
    action: Option<Action>,
    note: String,
    batch: batch::State,
    comparison: Option<compare::Comparison>,
    pub prints: bool,
    proofs: proofs::Proofs,
}

impl Sheet {
    pub fn new_listing(&mut self, f: &Folder, previous: Option<&Folder>) {
        self.index.invalidate();
        self.proofs.pause(true);
        if self.directory != f.path {
            self.proofs = proofs::Proofs::default();
            self.directory = f.path.clone();
            self.selection.clear();
            self.filter = Filter::default();
            self.reset_scroll = true;
            self.reveal = None;
            self.note.clear();
        } else if self.selection.has_selection() {
            // The DNG may have been created or removed outside this window.
            // Only use confirmed pairs, not a shared name stem.
            if let Some(old) = previous {
                let listed: std::collections::HashSet<_> = f.entries.iter().map(|e| &e.path).collect();
                for e in &old.entries {
                    if let Some(raf) = &e.original {
                        if !listed.contains(&e.path) && listed.contains(raf) {
                            self.selection.replace(&e.path, raf);
                        }
                    }
                }
            }
            for e in &f.entries {
                if let Some(raf) = &e.original {
                    self.selection.replace(raf, &e.path);
                }
            }
        }
    }

    pub fn converted(&mut self, raf: &Path, dng: &Path) {
        self.selection.replace(raf, dng);
        self.index.invalidate();
        self.proofs.pause(true);
        self.proofs.invalidate(&[raf.to_owned(), dng.to_owned()]);
    }

    pub fn folder_error(&mut self, path: &Path) {
        if self.open {
            self.note = format!("Cannot read folder: {}", path.display());
        }
    }

    fn annotations(&self, entry: &browser::Entry) -> (bool, u8, bool) {
        let mark = self.index.mark(&entry.path);
        (mark.picked, mark.stars, self.index.edited(&entry.path) == Some(true))
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(Chip::action("Darkroom").icon(Icon::ContactSheet))
                .on_hover_text("Return to the darkroom (G)")
                .clicked()
            {
                self.action = Some(Action::Close);
            }
            toolbar::sep(ui);
            let old = self.filter.clone();
            let filter = &mut self.filter;
            ui.add(
                egui::TextEdit::singleline(&mut filter.query)
                    .hint_text("Find a frame…")
                    .desired_width((ui.available_width() - 640.).clamp(140., 310.)),
            )
            .on_hover_text(
                "Search by filename, RAW extension, camera, date or exposure. Separate words with spaces.",
            );
            egui::ComboBox::from_id_salt("contact-recipes")
                .selected_text(match filter.edited {
                    None => "All frames",
                    Some(true) => "Edited",
                    Some(false) => "Unedited",
                })
                .width(95.)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut filter.edited, None, "All frames");
                    ui.selectable_value(&mut filter.edited, Some(true), "Edited");
                    ui.selectable_value(&mut filter.edited, Some(false), "Unedited");
                })
                .response
                .on_hover_text("Edited means a recipe is saved beside the RAW (amber dot).");
            let media = [
                (None, "All media"),
                (Some(Medium::Bw), "B&W film"),
                (Some(Medium::Colour), "Colour film"),
                (Some(Medium::Digital), "Digital"),
            ];
            let what = media.iter().find(|(v, _)| *v == filter.medium).map_or("All media", |v| v.1);
            egui::ComboBox::from_id_salt("contact-medium")
                .selected_text(what)
                .width(96.)
                .show_ui(ui, |ui| {
                    for (medium, label) in media {
                        ui.selectable_value(&mut filter.medium, medium, label);
                    }
                })
                .response
                .on_hover_text(
                    "Film or digital as recorded in a saved recipe. All media includes unassigned files.",
                );
            let rating = |n| if n == 0 { "Any rating".to_string() } else { format!("{n}★ or more") };
            egui::ComboBox::from_id_salt("contact-rating")
                .selected_text(rating(filter.min_stars))
                .width(95.)
                .show_ui(ui, |ui| {
                    for n in 0..=5 {
                        ui.selectable_value(&mut filter.min_stars, n, rating(n));
                    }
                });
            ui.toggle_value(&mut filter.picked, "Picks");
            if ui
                .add_enabled(filter.active(), Chip::action("Reset"))
                .on_hover_text("Clear all filters")
                .clicked()
            {
                *filter = Filter::default();
            }
            if *filter != old {
                self.reset_scroll = true;
            }
            toolbar::sep(ui);
            ui.toggle_value(&mut self.by_rating, "Top rated")
                .on_hover_text("Sort by rating, then folder order");
            ui.toggle_value(&mut self.reverse, "Reverse").on_hover_text("Reverse the order of the sheet");
            toolbar::sep(ui);
            ui.toggle_value(&mut self.prints, "Print previews")
                .on_hover_text("Show visible prints with their edits. Small prints use grouped sensor samples when possible.");
        });
    }

    fn order(&mut self, folder: &Folder, ctx: &egui::Context) -> Vec<usize> {
        self.index.update(folder, ctx, &self.filter);
        let mut visible = self.index.visible().to_vec();
        if self.by_rating {
            visible
                .sort_by_cached_key(|&i| std::cmp::Reverse(self.index.mark(&folder.entries[i].path).stars));
        }
        if self.reverse {
            visible.reverse();
        }
        self.selection.restrict(&self.index);
        visible
    }

    fn zoom(&mut self, delta: isize, folder: &Folder, order: &[usize]) {
        self.columns = self.columns.saturating_add_signed(delta).clamp(2, 12);
        self.reveal = self.focused(folder, order);
    }

    fn focused(&self, folder: &Folder, order: &[usize]) -> Option<usize> {
        let path = self.selection.focus.as_ref()?;
        order.iter().position(|&i| folder.entries[i].path == *path)
    }

    fn controls(&mut self, ui: &mut egui::Ui, folder: &Folder, order: &[usize], copied: Option<&Path>) {
        let n = self.selection.len();
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{} / {}   ·   {n} selected", order.len(), folder.entries.len()))
                    .color(AMBER),
            );
            let pending = self.selection.pending_len();
            if pending > 0 {
                ui.weak(format!("{pending} pending")).on_hover_text(
                    "Only visible selections are used. Frames still being checked return if they match.",
                );
            }
            if ui
                .add(Chip::action("Select all"))
                .on_hover_text("Only matching frames (Ctrl / Cmd + A)")
                .clicked()
            {
                self.selection.select_all(order, folder);
            }
            if ui
                .add_enabled(self.selection.has_selection(), Chip::action("Clear"))
                .on_hover_text("Clear the selection (Esc)")
                .clicked()
            {
                self.selection.clear();
            }
            toolbar::sep(ui);
            if ui
                .add_enabled(n > 0, Chip::action("Pick"))
                .on_hover_text("Mark with a red pencil, or unmark (P)")
                .clicked()
            {
                self.action = Some(Action::Pick);
            }
            ui.add_enabled_ui(n > 0, |ui| {
                ui.menu_button("Rate", |ui| {
                    for rating in (0..=5).rev() {
                        let text =
                            if rating == 0 { "Unrated".to_string() } else { "★".repeat(rating as usize) };
                        if ui.button(format!("{rating}    {text}")).clicked() {
                            self.action = Some(Action::Rate(rating));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Set a rating (0–5)");
            });
            toolbar::sep(ui);
            if ui
                .add_enabled(n == 1, Chip::action("Open"))
                .on_hover_text("Develop the selected frame (Enter)")
                .clicked()
            {
                self.action = Some(Action::Open);
            }
            if ui
                .add_enabled((2..=4).contains(&n), Chip::action("Compare"))
                .on_hover_text("Compare 2–4 developed prints with linked zoom and pan")
                .clicked()
            {
                self.action = Some(Action::Compare);
            }
            toolbar::sep(ui);
            if ui
                .add_enabled(n == 1, Chip::action("Copy look").key(Some("C")))
                .on_hover_text("Copy from one saved recipe or the open frame")
                .clicked()
            {
                self.action = Some(Action::Copy);
            }
            if ui
                .add_enabled(n > 0 && copied.is_some(), Chip::action("Paste…").key(Some("V")))
                .on_hover_text(copied.map_or_else(
                    || "Copy a look first".to_string(),
                    |p| {
                        format!(
                            "From {}. Shift+V to choose settings or synchronise a measured base.",
                            file_label(p)
                        )
                    },
                ))
                .clicked()
            {
                self.action = Some(Action::Paste(false));
            }
            if ui
                .add_enabled(self.batch.can_undo(), Chip::icon_only(Icon::Undo, "Undo paste"))
                .on_hover_text("Undo the last batch paste (Ctrl / Cmd + Z)")
                .clicked()
            {
                self.action = Some(Action::Undo);
            }
            if ui
                .add_enabled(n > 0, Chip::keep("Export…"))
                .on_hover_text("Save individual prints or a contact sheet")
                .clicked()
            {
                self.action = Some(Action::Export);
            }
            toolbar::sep(ui);
            if ui.add_enabled(self.columns < 12, Chip::action("−")).on_hover_text("Smaller frames").clicked()
            {
                self.zoom(1, folder, order);
            }
            if ui
                .add(Chip::action(&format!("{} across", self.columns)))
                .on_hover_text("Reset to six across")
                .clicked()
            {
                self.columns = 6;
                self.reveal = self.focused(folder, order);
            }
            if ui.add_enabled(self.columns > 2, Chip::action("+")).on_hover_text("Larger frames").clicked() {
                self.zoom(-1, folder, order);
            }
        });
    }

    fn keys(&mut self, ctx: &egui::Context, folder: &Folder, order: &[usize], cols: usize) {
        ctx.input(|i| {
            if i.modifiers.command && i.key_pressed(Key::Z) && !i.modifiers.shift {
                self.action = Some(Action::Undo);
                return;
            }
            if i.modifiers.command && i.key_pressed(Key::A) {
                self.selection.select_all(order, folder);
                return;
            }
            for event in &i.events {
                if let egui::Event::MouseWheel { modifiers, delta, .. } = event {
                    if modifiers.command && delta.y != 0.0 {
                        self.zoom(if delta.y > 0.0 { -1 } else { 1 }, folder, order);
                    }
                }
            }
            if !i.modifiers.is_none() && !i.modifiers.shift_only() {
                return;
            }
            if i.key_pressed(Key::V) {
                self.action = Some(Action::Paste(i.modifiers.shift));
            }
            for (key, delta) in [
                (Key::ArrowLeft, -1),
                (Key::ArrowRight, 1),
                (Key::ArrowUp, -(cols as isize)),
                (Key::ArrowDown, cols as isize),
            ] {
                if i.key_pressed(key) && !order.is_empty() {
                    let pos = self
                        .focused(folder, order)
                        .map_or(0, |p| p.saturating_add_signed(delta).min(order.len() - 1));
                    self.selection.click(order, folder, pos, false, i.modifiers.shift);
                    self.reveal = Some(pos);
                }
            }
            if i.modifiers.is_none() {
                if i.key_pressed(Key::Escape) && self.selection.has_selection() {
                    self.selection.clear();
                } else if i.key_pressed(Key::Escape) {
                    self.action = Some(Action::Close);
                } else if i.key_pressed(Key::Enter) && self.selection.len() == 1 {
                    self.action = Some(Action::Open);
                } else if i.key_pressed(Key::P) {
                    self.action = Some(Action::Pick);
                } else if i.key_pressed(Key::C) {
                    self.action = Some(Action::Copy);
                }
                for (n, key) in
                    [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5].iter().enumerate()
                {
                    if i.key_pressed(*key) {
                        self.action = Some(Action::Rate(n as u8));
                    }
                }
            }
        });
    }

    fn mark(&mut self, paths: Vec<PathBuf>, action: Action) {
        let pick = paths.iter().any(|path| !self.index.mark(path).picked);
        let changes: Vec<_> = paths
            .into_iter()
            .map(|path| {
                let mut mark = self.index.mark(&path);
                if let Action::Rate(stars) = action {
                    mark.stars = stars;
                } else {
                    mark.picked = pick;
                }
                (path, mark)
            })
            .collect();
        self.note = match self.index.set_marks(&changes) {
            Ok(()) => format!("Marks saved for {} frames.", changes.len()),
            Err(err) => format!("Marks not saved: {err}"),
        };
    }
}

impl App {
    pub(super) fn enter_sheet(&mut self) {
        self.contact.open = true;
        self.contact.reveal_current = true;
        self.ctx.request_repaint();
    }

    pub(super) fn can_browse_sheet(&self) -> bool {
        !self.question_open()
            && !self.dialog_is_open()
            && !self.heavy.writing()
            && self.export_waiting.is_none()
    }

    pub(super) fn contact_sheet(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.contact.comparison.is_some() {
            self.compare_prints(ui);
            return;
        }
        let blocked = self.contact.modal();
        if blocked {
            ui.disable();
        }
        if self.contact.columns == 0 {
            self.contact.columns = 6;
        }
        let mut order = Vec::new();
        egui::Panel::top("contact-tools").show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4., 4.);
            ui.spacing_mut().interact_size.y = toolbar::FIELD_H;
            self.contact.header(ui);
            ui.add_enabled_ui(self.can_browse_sheet(), |ui| self.folder_bar(ui));
            self.prepare_frames();
            self.contact_folders(ui);
            let keys_free = !self.keys_are_taken(&ctx) && !self.list_open && !egui::Popup::is_any_open(&ctx);
            // Returning to the darkroom is safe even before the first
            // listing arrives. No other shortcut may use the old listing.
            if keys_free && ctx.input(sheet_shortcut) {
                self.contact.action = Some(Action::Close);
            }
            if let Some(folder) = &self.folder {
                order = self.contact.order(folder, &ctx);
                if self.folder_list.is_none() && std::mem::take(&mut self.contact.reveal_current) {
                    // OPEN is not a selection: never change batch targets.
                    self.contact.reveal = order
                        .iter()
                        .position(|&i| self.current_path.as_ref() == Some(&folder.entries[i].path));
                }
                let copied = self.copied_look.as_ref().map(|(p, _)| p.as_path());
                ui.add_enabled_ui(self.folder_list.is_none(), |ui| {
                    self.contact.controls(ui, folder, &order, copied)
                });
                if self.folder_list.is_none() && keys_free && self.contact.action.is_none() {
                    let cols = self.contact.fitted_columns.max(1);
                    self.contact.keys(&ctx, folder, &order, cols);
                }
            } else if keys_free && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.contact.action = Some(Action::Close);
            }
        });
        let pause = if self.contact.running() {
            Some("Batch in progress")
        } else if self.folder_list.is_some() {
            Some("Reading folder")
        } else if self.busy.is_some() {
            Some("Darkroom busy")
        } else if self.spots_unsettled() {
            Some("Applying spotting")
        } else {
            None
        };
        if !self.contact.prints || pause.is_some() {
            self.contact.proofs.pause(!self.contact.prints || self.busy.is_some());
        } else if !self.contact.proofs.active() && self.folder.is_some() {
            let renderer = sheet_export::Renderer::new(self);
            if let Err(e) = self.contact.proofs.start(&ctx, renderer, sheet_export::Target::Sheet(480)) {
                self.contact.prints = false;
                self.contact.note = format!("Cannot start previews: {e}");
            }
        }
        egui::Panel::bottom("contact-foot").show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.contact.prints {
                    if let Some(reason) = pause {
                        ui.weak(format!("Previews paused · {reason}"));
                    } else if self.contact.proofs.status(ui) {
                        self.contact.prints = false;
                        self.contact.proofs.pause(true);
                    }
                }
                if self.contact.index.scanning() {
                    ui.spinner();
                    ui.weak("Reading metadata…");
                }
                if !self.contact.note.is_empty() && ui.small_button("×").clicked() {
                    self.contact.note.clear();
                }
                let info = if self.contact.note.is_empty() {
                    "Double-click to develop   ·   Shift for a range   ·   Ctrl / Cmd to toggle   ·   Ctrl + wheel to resize   ·   G to return"
                } else { &self.contact.note };
                toolbar::note(ui,info).on_hover_text(info);
            });
        });
        // Snapshot a keyboard command before processing a later grid
        // click in the same frame. In particular C must keep its source.
        if !blocked && self.contact.action.is_some() {
            self.act_on_selection(&order);
            if !self.contact.open {
                return;
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(FILM_HOLE).inner_margin(10)).show(
            ui,
            |ui| {
                ui.add_enabled_ui(self.folder_list.is_none() && !self.contact.modal(), |ui| {
                    self.contact_grid(ui, &order)
                });
            },
        );
        if blocked {
            self.batch_dialog(&ctx);
        } else if self.contact.action.is_some() {
            self.act_on_selection(&order);
        }
    }

    fn act_on_selection(&mut self, order: &[usize]) {
        if let Some(action) = self.contact.action.take() {
            let paths = self
                .folder
                .as_ref()
                .map(|f| {
                    self.contact
                        .selection
                        .indices(order, f)
                        .iter()
                        .map(|&i| f.entries[i].path.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            match action {
                Action::Close => self.leave_sheet(),
                Action::Open if paths.len() == 1 && self.busy.is_none() => {
                    self.leave_sheet();
                    self.open(paths[0].clone());
                }
                Action::Pick | Action::Rate(_) if !paths.is_empty() => self.contact.mark(paths, action),
                Action::Copy | Action::Paste(_) | Action::Undo | Action::Export | Action::Compare => {
                    if let Err(error) = self.sheet_command(action, paths) {
                        self.contact.note = format!("{error:#}");
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn leave_sheet(&mut self) {
        self.contact.open = false;
        self.contact.proofs.pause(true);
        self.contact.index.invalidate();
        self.ctx.request_repaint();
    }
}
