//! The confirmation owns a snapshot of the selection. Nothing is written
//! because a filter changed or a thumbnail arrived behind the question.
use super::*;
use anyhow::{ensure, Context, Result};
use sheet_export::{Batch, Kind, Options};
use sheet_look::{Change, Parts, Source};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

enum Question {
    Paste { paths: Vec<PathBuf>, parts: Parts, choose: bool },
    Export(Vec<PathBuf>),
    Undo,
    Report(Vec<String>),
}

#[derive(Default)]
pub(super) struct State {
    question: Option<Question>,
    job: Option<Running>,
    undo: Vec<Arc<Change>>,
    options: Options,
    reload: Option<PathBuf>,
}

impl State {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
}

impl Sheet {
    pub(in crate::app) fn modal(&self) -> bool {
        self.batch.question.is_some() || self.running() || self.comparison.is_some()
    }

    pub(in crate::app) fn running(&self) -> bool {
        self.batch.job.is_some()
    }

    pub(in crate::app) fn cancel(&self) {
        if let Some(job) = &self.batch.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(in crate::app) fn reloading(&self, path: &Path) -> bool {
        self.batch.reload.as_deref() == Some(path)
    }

    pub(in crate::app) fn finish_reload(&mut self, path: &Path) -> bool {
        self.batch.reload.take().as_deref() == Some(path)
    }

    pub(in crate::app) fn failed_reload(&mut self, message: &str) {
        if let Some(path) = self.batch.reload.take() {
            self.note = format!("Could not reopen {}: {message}", file_label(&path));
        }
    }
}

struct Running {
    events: Receiver<Message>,
    cancel: Arc<AtomicBool>,
    progress: (usize, usize, String),
}

enum Message {
    Progress(usize, usize, String),
    Done(Result<Outcome>),
}

enum Work {
    Paste { paths: Vec<PathBuf>, source: Box<Source>, parts: Parts, panel: Panel },
    Undo(Vec<Arc<Change>>),
    Export(Box<Batch>),
}

struct Outcome {
    note: String,
    errors: Vec<String>,
    undo: Option<Vec<Arc<Change>>>,
    touched: Vec<PathBuf>,
}

impl Work {
    fn run(self, cancel: &AtomicBool, progress: impl Fn(usize, usize, String)) -> Result<Outcome> {
        let mut errors = Vec::new();
        let mut touched = Vec::new();
        let mut changes = Vec::new();
        let stopped = || cancel.load(Ordering::Relaxed);
        let undoing = matches!(self, Self::Undo(_));
        match self {
            Self::Export(batch) => {
                let r = batch.run(cancel, progress)?;
                let prefix = if r.cancelled { "Cancelled. " } else { "" };
                let note = format!(
                    "{prefix}{} written, {} already there, {} failed   ·   {}",
                    r.written,
                    r.skipped,
                    r.failed,
                    r.directory.display()
                );
                return Ok(Outcome { note, errors: r.errors, undo: None, touched });
            }
            Self::Paste { paths, source, parts, panel } => {
                for (i, path) in paths.iter().enumerate() {
                    if stopped() {
                        break;
                    }
                    progress(i, paths.len(), file_label(path));
                    match sheet_look::apply(path, &source, parts, &panel) {
                        Ok(Some(change)) => {
                            touched.push(path.clone());
                            changes.push(Arc::new(change));
                        }
                        Ok(None) => {}
                        Err(e) => errors.push(format!("{}: {e:#}", file_label(path))),
                    }
                }
            }
            Self::Undo(undo) => {
                let total = undo.len();
                for (i, change) in undo.into_iter().enumerate() {
                    if stopped() {
                        changes.push(change);
                        continue;
                    }
                    progress(i, total, file_label(change.raw()));
                    match change.undo() {
                        Ok(()) => touched.push(change.raw().to_owned()),
                        Err(e) => {
                            errors.push(format!("{}: {e:#}", file_label(change.raw())));
                            changes.push(change);
                        }
                    }
                }
            }
        }
        let verb = if undoing { "Restored" } else { "Changed" };
        let prefix = if stopped() { "Cancelled. " } else { "" };
        let note = format!("{prefix}{verb} {} recipes. {} failed.", touched.len(), errors.len());
        let undo = (undoing || !touched.is_empty()).then_some(changes);
        Ok(Outcome { note, errors, undo, touched })
    }
}

/// Each stem has exactly one sidecar. In particular, never write a
/// selected file's recipe on behalf of another, unselected RAW.
fn unique_targets<'a>(listing: impl Iterator<Item = &'a Path>, targets: &[PathBuf]) -> Result<()> {
    let key = |p: &Path| p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut counts = HashMap::new();
    for path in listing {
        *counts.entry(key(path)).or_insert(0) += 1;
    }
    for path in targets {
        ensure!(
            counts.get(&key(path)) == Some(&1),
            "{} is missing or shares a recipe with another frame. Deselect it first.",
            file_label(path)
        );
    }
    Ok(())
}

impl App {
    pub(super) fn sheet_command(&mut self, action: Action, mut paths: Vec<PathBuf>) -> Result<()> {
        ensure!(
            self.busy.is_none() && !self.spots_unsettled(),
            "Wait for the current development to finish."
        );
        match action {
            Action::Copy => {
                ensure!(paths.len() == 1, "Select one developed frame to copy its look.");
                let raw = paths.remove(0);
                let source = if self.developed_path() == Some(&raw) {
                    Source::from_recipe(&self.recipe_for_file())
                } else {
                    sheet_look::load(&raw).context("Open and develop this frame before copying")?
                };
                self.contact.note =
                    format!("Look copied from {}. Select other frames and press V.", file_label(&raw));
                self.copied_look = Some((raw, source));
            }
            Action::Paste(choose) => {
                let (raw, _) = self.copied_look.as_ref().context("Copy a look first (C).")?;
                paths.retain(|p| p != raw);
                ensure!(!paths.is_empty(), "Select frames other than the source.");
                let folder = self.folder.as_ref().context("Open a folder first.")?;
                unique_targets(folder.entries.iter().map(|e| e.path.as_path()), &paths)?;
                self.check_targets(&paths)?;
                self.contact.batch.question =
                    Some(Question::Paste { paths, parts: Parts::default(), choose });
            }
            Action::Undo => {
                ensure!(self.contact.batch.can_undo(), "No batch paste to undo.");
                let targets: Vec<_> = self.contact.batch.undo.iter().map(|c| c.raw().to_owned()).collect();
                self.check_targets(&targets)?;
                self.contact.batch.question = Some(Question::Undo);
            }
            Action::Export => {
                ensure!(!paths.is_empty(), "Select frames to export.");
                self.contact.batch.options.columns = self.contact.columns;
                self.contact.batch.question = Some(Question::Export(paths));
            }
            Action::Compare => self.begin_compare(paths)?,
            _ => unreachable!(),
        }
        self.ctx.request_repaint();
        Ok(())
    }

    fn check_targets(&self, paths: &[PathBuf]) -> Result<()> {
        ensure!(paths.iter().all(|p| self.may_write_beside(p)), "Open the folder with write access first.");
        if let Some(open) = self.developed_path() {
            if paths.iter().any(|p| sidecar_of(p) == sidecar_of(open)) {
                ensure!(
                    !self.should_ask_to_save()
                        && self.unread_recipe.is_none()
                        && self.recipe_sidecar().is_some_and(|p| !sidecar_changed(&p, &self.recipe_seen)),
                    "The open frame has unsaved or conflicting changes. Save or deselect it first."
                );
            }
        }
        Ok(())
    }

    pub(super) fn batch_dialog(&mut self, ctx: &egui::Context) {
        let state = &mut self.contact.batch;
        if let Some(job) = &state.job {
            egui::Modal::new(egui::Id::new("contact-progress")).show(ctx, |ui| {
                ui.set_width(360.);
                let (done, total, name) = &job.progress;
                ui.heading("Contact sheet");
                ui.add_space(8.);
                if *total > 0 {
                    ui.add(
                        egui::ProgressBar::new(*done as f32 / *total as f32)
                            .text(format!("{done} / {total}")),
                    );
                }
                ui.label(name);
                if job.cancel.load(Ordering::Relaxed) {
                    ui.weak("Stopping after the current frame…");
                } else if ui.button("Cancel").clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            });
            return;
        }
        let Some(q) = state.question.as_mut() else { return };
        let mut start = false;
        let mut dismiss = false;
        egui::Modal::new(egui::Id::new("contact-dialog")).show(ctx, |ui| {
            ui.set_width(410.);
            let (button,enabled) = match q {
                Question::Paste {paths,parts,choose} => {
                    let (raw,source) = self.copied_look.as_ref().expect("paste has a source");
                    ui.heading(format!("Paste look to {} frames?",paths.len()));
                    ui.label(format!("From {}",file_label(raw)));
                    ui.add_space(8.);
                    ui.label("Writes recipes beside the RAWs. Crops, retouching and local exposures stay with each picture.");
                    ui.toggle_value(choose,"Choose settings");
                    if *choose {
                        parts_ui(ui,parts,source.has_base());
                    } else {
                        *parts = Parts::default();
                    }
                    if !state.undo.is_empty() {
                        ui.weak("This replaces the previous batch undo.");
                    }
                    ("Paste look",parts.any())
                }
                Question::Export(paths) => {
                    ui.heading(format!("Export {} frames",paths.len()));
                    export_ui(ui,&mut state.options,&self.contact.directory);
                    ("Export",true)
                }
                Question::Undo => {
                    ui.heading(format!("Undo paste on {} frames?",state.undo.len()));
                    if let Some(parent) = state.undo.first().and_then(|c|c.raw().parent()) {
                        ui.label(parent.display().to_string());
                    }
                    ui.label("Restore the previous recipes. Files changed since the paste will be left alone.");
                    ("Undo paste",true)
                }
                Question::Report(lines) => {
                    ui.heading("Contact sheet");
                    ui.label(&self.contact.note);
                    egui::ScrollArea::vertical().max_height(240.).show(ui, |ui| for line in lines {
                        ui.label(line.as_str());
                    });
                    ("Close",true)
                }
            };
            ui.add_space(10.);
            ui.horizontal(|ui| {
                start = ui.add_enabled(enabled,Chip::keep(button)).clicked();
                if !matches!(q, Question::Report(_)) {
                    dismiss = ui.add(Chip::action("Cancel")).clicked();
                }
            });
        });
        if dismiss || ctx.input(|i| i.key_pressed(Key::Escape)) {
            state.question = None;
        } else if start {
            let q = state.question.take().unwrap();
            if let Err(e) = self.start_batch(q) {
                self.contact.note = format!("{e:#}");
            }
        }
    }

    fn start_batch(&mut self, q: Question) -> Result<()> {
        let work = match q {
            Question::Paste { paths, parts, .. } => {
                self.check_targets(&paths)?;
                Work::Paste {
                    paths,
                    parts,
                    source: Box::new(self.copied_look.as_ref().unwrap().1.clone()),
                    panel: Panel { own: None, bands: self.bands_kept, film: self.film_kept },
                }
            }
            Question::Undo => Work::Undo(self.contact.batch.undo.clone()),
            Question::Export(paths) => {
                let options = self.contact.batch.options.clone();
                if self.unlock.locked() && options.kind == Kind::Tiff {
                    self.unlock.ask();
                    return Ok(());
                }
                Work::Export(Box::new(Batch::new(self, paths, options)?))
            }
            Question::Report(_) => return Ok(()),
        };
        self.contact.proofs.pause(false);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let ctx = self.ctx.clone();
        let (tx, events) = mpsc::channel();
        std::thread::Builder::new().name("contact-batch".into()).spawn(move || {
            let result = work.run(&flag, |n, total, name| {
                let _ = tx.send(Message::Progress(n, total, name));
                ctx.request_repaint();
            });
            let _ = tx.send(Message::Done(result));
            ctx.request_repaint();
        })?;
        self.contact.batch.job = Some(Running { events, cancel, progress: (0, 0, "Starting…".into()) });
        Ok(())
    }

    pub(in crate::app) fn poll_contact(&mut self) {
        let Some(job) = &mut self.contact.batch.job else { return };
        let result = loop {
            match job.events.try_recv() {
                Ok(Message::Progress(n, total, name)) => job.progress = (n, total, name),
                Ok(Message::Done(result)) => break result,
                Err(TryRecvError::Disconnected) => break Err(anyhow::anyhow!("Batch worker stopped.")),
                Err(TryRecvError::Empty) => {
                    self.ctx.request_repaint_after(std::time::Duration::from_millis(250));
                    return;
                }
            }
        };
        self.contact.batch.job = None;
        match result {
            Err(e) => self.contact.note = format!("{e:#}"),
            Ok(out) => {
                self.contact.note = out.note;
                self.contact.proofs.invalidate(&out.touched);
                if let Some(undo) = out.undo {
                    self.contact.batch.undo = undo;
                    self.contact.index.invalidate();
                }
                if !out.errors.is_empty() && !self.close_waits {
                    self.contact.batch.question = Some(Question::Report(out.errors));
                }
                if let Some(p) =
                    self.developed_path().filter(|p| out.touched.iter().any(|t| t == p)).map(Path::to_owned)
                {
                    self.contact.batch.reload = Some(p.clone());
                    self.start_open(p);
                }
            }
        }
        self.log(self.contact.note.clone());
        self.ctx.request_repaint();
    }
}

fn parts_ui(ui: &mut egui::Ui, p: &mut Parts, base: bool) {
    ui.checkbox(&mut p.tone, "Paper, grade and exposure times");
    ui.checkbox(&mut p.exposure, "Placement");
    ui.checkbox(&mut p.filter, "Process and filters");
    ui.checkbox(&mut p.lamps, "Plate lamps");
    ui.checkbox(&mut p.peak, "Peak sharpening");
    ui.add_enabled(base, egui::Checkbox::new(&mut p.base, "Measured film base"))
        .on_disabled_hover_text("Measure the clear film on the source first.");
    if p.base {
        ui.weak("Use only with the same film and scanning light. Other film types are skipped.");
    }
}

fn export_ui(ui: &mut egui::Ui, options: &mut Options, dir: &Path) {
    ui.add_space(8.);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut options.kind, Kind::Jpeg, "JPEG");
        ui.selectable_value(&mut options.kind, Kind::Tiff, "TIFF");
        ui.selectable_value(&mut options.kind, Kind::Contact, "Contact sheet · JPEG");
    });
    ui.add_space(6.);
    egui::Grid::new("contact-export-options").spacing([14., 8.]).show(ui, |ui| {
        ui.label("Subfolder");
        ui.text_edit_singleline(&mut options.folder);
        ui.end_row();
        ui.label("Name prefix");
        ui.text_edit_singleline(&mut options.prefix);
        ui.end_row();
        if options.kind == Kind::Contact {
            ui.label("Frames across");
            ui.add(egui::DragValue::new(&mut options.columns).range(1..=12));
            ui.end_row();
        } else {
            ui.label("Print size");
            ui.horizontal(|ui| {
                let mut limit = options.long_edge.is_some();
                if ui.checkbox(&mut limit, "Limit long edge").changed() {
                    options.long_edge = limit.then_some(2048);
                }
                if let Some(edge) = &mut options.long_edge {
                    ui.add(egui::DragValue::new(edge).range(64..=65535).suffix(" px"));
                }
            });
            ui.end_row();
            if options.kind == Kind::Tiff {
                ui.label("Depth");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut options.eight_bit, false, "16 bit");
                    ui.selectable_value(&mut options.eight_bit, true, "8 bit");
                });
                ui.end_row();
            }
        }
    });
    ui.add_space(8.);
    ui.label(dir.join(&options.folder).display().to_string());
    ui.weak("Uses the open edit and saved recipes. Existing files are skipped.");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_unselected_frame_can_share_the_target_recipe() {
        let listing = [Path::new("roll/a.nef"), Path::new("roll/A.dng"), Path::new("roll/b.cr2")];
        assert!(unique_targets(listing.into_iter(), &["roll/a.nef".into()]).is_err());
        assert!(unique_targets(listing.into_iter(), &["roll/b.cr2".into()]).is_ok());
    }

    #[test]
    fn interrupted_paste_and_conflicting_undo_keep_only_the_remaining_work() {
        use mimizan_core::recipe::Recipe;
        use std::fs;
        let dir = crate::worker::Scratch::new(&std::env::temp_dir()).unwrap();
        let paths = ["one.nef", "two.nef", "three.nef"].map(|name| dir.0.join(name));
        for path in &paths {
            fs::write(path, b"raw").unwrap();
        }
        let source = Source::from_recipe(&Recipe { place: 1.25, ..Recipe::on_paper() });
        let job = Work::Paste {
            paths: paths.to_vec(),
            source: Box::new(source),
            parts: Parts::default(),
            panel: Panel::default(),
        };
        let cancel = AtomicBool::new(false);
        let pasted = job
            .run(&cancel, |i, _, _| {
                if i == 1 {
                    cancel.store(true, Ordering::Relaxed);
                }
            })
            .unwrap();
        assert_eq!(pasted.touched, &paths[..2]);
        let [first, second, third] = paths.each_ref().map(|p| sidecar_of(p).unwrap());
        assert!(!third.exists());
        let original = fs::read(&second).unwrap();
        fs::write(&second, b"external edit").unwrap();
        cancel.store(false, Ordering::Relaxed);
        let undo = Work::Undo(pasted.undo.unwrap()).run(&cancel, |_, _, _| {}).unwrap();
        assert_eq!(undo.errors.len(), 1);
        assert!(!first.exists());
        assert_eq!(fs::read(&second).unwrap(), b"external edit");
        let retry = undo.undo.unwrap();
        assert_eq!(retry.len(), 1);
        fs::write(&second, original).unwrap();
        let done = Work::Undo(retry).run(&cancel, |_, _, _| {}).unwrap();
        assert!(done.undo.unwrap().is_empty());
        assert!(!second.exists());
    }
}
