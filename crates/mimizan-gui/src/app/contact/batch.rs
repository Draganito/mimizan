//! The confirmation owns a snapshot of the selection. Nothing is written
//! because a filter changed or a thumbnail arrived behind the question.
use super::*;
use anyhow::{ensure, Context, Result};
use sheet_export::{Batch, Kind, Options};
use sheet_look::{Change, Parts, Source, Target};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

enum Question {
    Paste { targets: Vec<Target>, parts: Parts, choose: bool },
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
    Paste { targets: Vec<Target>, source: Box<Source>, parts: Parts, panel: Panel },
    Undo(Vec<Arc<Change>>),
    Export(Box<Batch>),
}

struct Outcome {
    note: String,
    errors: Vec<String>,
    undo: Option<Vec<Arc<Change>>>,
    // Both names of each confirmed pair, so the preview and the open
    // edit refresh even if neither uses the original selection's path.
    touched: Vec<PathBuf>,
}

impl Work {
    fn run(self, cancel: &AtomicBool, progress: impl Fn(usize, usize, String)) -> Result<Outcome> {
        let mut errors = Vec::new();
        let mut touched = Vec::new();
        let mut count = 0;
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
            Self::Paste { targets, source, parts, panel } => {
                let frames = Frames::read(targets.first().map(|t| t.raw.as_path()), cancel)?;
                for (i, target) in targets.iter().enumerate() {
                    if stopped() {
                        break;
                    }
                    let path = &target.raw;
                    progress(i, targets.len(), file_label(path));
                    match frames
                        .peer(path)
                        .and_then(|peer| Ok((sheet_look::apply(target, &source, parts, &panel)?, peer)))
                    {
                        Ok((Some(change), peer)) => {
                            count += 1;
                            touched.push(path.clone());
                            touched.extend(peer.cloned());
                            changes.push(Arc::new(change));
                        }
                        Ok((None, _)) => {}
                        Err(e) => errors.push(format!("{}: {e:#}", file_label(path))),
                    }
                }
            }
            Self::Undo(undo) => {
                let frames = Frames::read(undo.first().map(|c| c.raw()), cancel)?;
                let total = undo.len();
                for (i, change) in undo.into_iter().enumerate() {
                    if stopped() {
                        changes.push(change);
                        continue;
                    }
                    progress(i, total, file_label(change.raw()));
                    match frames.peer(change.raw()).and_then(|peer| {
                        change.undo()?;
                        Ok(peer)
                    }) {
                        Ok(peer) => {
                            count += 1;
                            touched.push(change.raw().to_owned());
                            touched.extend(peer.cloned());
                        }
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
        let note = format!("{prefix}{verb} {count} recipes. {} failed.", errors.len());
        let undo = (undoing || !touched.is_empty()).then_some(changes);
        Ok(Outcome { note, errors, undo, touched })
    }
}

fn key(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// A common sidecar alone does not make two paths the same picture.
fn same_frame(a: &Path, b: &Path) -> bool {
    a == b
        || [(a, b), (b, a)].into_iter().any(|(dng, raf)| {
            crate::fuji::pair_names(dng, raf) && crate::fuji::raf_beside(dng).as_deref() == Some(raf)
        })
}

/// Snapshot the actual selected entries, not just a matching stem.
fn unique_targets(folder: &Folder, paths: Vec<PathBuf>) -> Result<Vec<Target>> {
    let mut listed = HashMap::new();
    for e in &folder.entries {
        listed.entry(key(&e.path)).and_modify(|v| *v = None).or_insert(Some(e));
    }
    paths
        .into_iter()
        .map(|raw| {
            let entry = listed.remove(&key(&raw)).flatten().filter(|e| e.path == raw).with_context(|| {
                format!(
                    "{} is missing or shares a recipe with another frame. Deselect it first.",
                    file_label(&raw)
                )
            })?;
            Ok(Target { raw, size: entry.size, modified: entry.modified })
        })
        .collect()
}

/// A conversion or a conflicting RAW may have arrived since the scan
/// or paste. Read the names once per batch on the worker. Verify the
/// headers only when about to use a pair, never from a cached tile.
#[derive(Default)]
struct Frames(HashMap<String, Vec<PathBuf>>);

impl Frames {
    fn read(first: Option<&Path>, cancel: &AtomicBool) -> Result<Self> {
        let mut frames = Self::default();
        if cancel.load(Ordering::Relaxed) {
            return Ok(frames);
        }
        let Some(dir) = first.and_then(Path::parent) else { return Ok(frames) };
        for entry in std::fs::read_dir(dir)? {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let entry = entry?;
            let path = entry.path();
            if !browser::is_raw(&path) {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_file() || (kind.is_symlink() && path.is_file()) {
                frames.0.entry(key(&path)).or_default().push(path);
            }
        }
        Ok(frames)
    }

    fn peer(&self, path: &Path) -> Result<Option<&PathBuf>> {
        match self.0.get(&key(path)).map(Vec::as_slice) {
            Some([only]) if only == path => Ok(None),
            Some([a, b])
                if (a == path || b == path)
                    && (crate::fuji::stands_in(a, b) || crate::fuji::stands_in(b, a)) =>
            {
                Ok(Some(if a == path { b } else { a }))
            }
            _ => anyhow::bail!("missing RAW or shared recipe; refresh the folder"),
        }
    }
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
                let source = if self.developed_path().is_some_and(|open| same_frame(open, &raw)) {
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
                paths.retain(|p| !same_frame(p, raw));
                ensure!(!paths.is_empty(), "Select frames other than the source.");
                let folder = self.folder.as_ref().context("Open a folder first.")?;
                let targets = unique_targets(folder, paths)?;
                self.check_targets(targets.iter().map(|t| t.raw.as_path()))?;
                self.contact.batch.question =
                    Some(Question::Paste { targets, parts: Parts::default(), choose });
            }
            Action::Undo => {
                ensure!(self.contact.batch.can_undo(), "No batch paste to undo.");
                self.check_targets(self.contact.batch.undo.iter().map(|c| c.raw()))?;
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

    fn check_targets<'a>(&self, paths: impl Iterator<Item = &'a Path>) -> Result<()> {
        let open = self.developed_path();
        let recipe = open.and_then(sidecar_of);
        for path in paths {
            ensure!(self.may_write_beside(path), "Open the folder with write access first.");
            if let Some(open) = open.filter(|_| sidecar_of(path) == recipe) {
                ensure!(same_frame(path, open), "Another frame shares the open picture's recipe.");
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
                Question::Paste {targets,parts,choose} => {
                    let (raw,source) = self.copied_look.as_ref().expect("paste has a source");
                    ui.heading(format!("Paste look to {} frames?",targets.len()));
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
            Question::Paste { targets, parts, .. } => {
                self.check_targets(targets.iter().map(|t| t.raw.as_path()))?;
                Work::Paste {
                    targets,
                    parts,
                    source: Box::new(self.copied_look.as_ref().unwrap().1.clone()),
                    panel: Panel {
                        own: None,
                        bands: self.bands_kept,
                        film: self.film_kept,
                        chroma_noise: self.chroma_noise_kept,
                        distortion: self.distortion_kept,
                    },
                }
            }
            Question::Undo => {
                self.check_targets(self.contact.batch.undo.iter().map(|c| c.raw()))?;
                Work::Undo(self.contact.batch.undo.clone())
            }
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
    use crate::fuji::{test_dng, test_raf};
    use crate::worker::Scratch;
    use std::fs;

    fn paste(paths: &[PathBuf]) -> Work {
        let folder = Folder::scan(paths[0].parent().unwrap(), Sort::Name, 1).unwrap();
        Work::Paste {
            targets: unique_targets(&folder, paths.to_vec()).unwrap(),
            source: Box::new(Source::from_recipe(&Recipe { place: 1.25, ..Recipe::on_paper() })),
            parts: Parts::default(),
            panel: Panel::default(),
        }
    }

    fn run(job: Work) -> Outcome {
        job.run(&AtomicBool::new(false), |_, _, _| {}).unwrap()
    }

    #[test]
    fn an_unselected_frame_can_share_the_target_recipe() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        for name in ["a.nef", "A.dng", "b.cr2"] {
            fs::write(dir.0.join(name), b"raw").unwrap();
        }
        let folder = Folder::scan(&dir.0, Sort::Name, 1).unwrap();
        assert!(unique_targets(&folder, vec![dir.0.join("a.nef")]).is_err());
        assert!(unique_targets(&folder, vec![dir.0.join("b.dng")]).is_err());
        assert!(unique_targets(&folder, vec![dir.0.join("b.cr2")]).is_ok());
    }

    #[test]
    fn copy_uses_the_open_edit_and_skips_the_source_across_a_conversion() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        let [raf, dng, other] = ["one.RaF", "one.dNg", "two.nef"].map(|name| dir.0.join(name));
        fs::write(&raf, test_raf()).unwrap();
        fs::write(&other, b"raw").unwrap();
        let mut app = App::with_settings(&egui::Context::default(), &Persisted::default(), true);
        app.screenshot_to = None;
        app.folder = Some(Folder::scan(&dir.0, Sort::Name, 1).unwrap());
        fs::write(&dng, test_dng()).unwrap();
        app.released = Some(Released { path: dng.clone(), develop: None, mono: false });
        app.recipe_baseline = app.recipe_for_file();
        app.edit.recipe.place = 1.25;
        assert!(app.check_targets([raf.as_path()].into_iter()).is_err());
        // The listing still shows the RAF. There is no saved recipe to copy.
        app.sheet_command(Action::Copy, vec![raf.clone()]).unwrap();
        let expected = Source::from_recipe(&app.recipe_for_file());
        assert_eq!(app.copied_look.as_ref().unwrap().1.copied_look(), expected.copied_look());
        app.folder = Some(Folder::scan(&dir.0, Sort::Name, 2).unwrap());
        app.sheet_command(Action::Paste(false), vec![dng.clone(), other.clone()]).unwrap();
        let Some(Question::Paste { targets, .. }) = app.contact.batch.question.take() else { panic!() };
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].raw, other);
        assert!(same_frame(&raf, &dng) && same_frame(&dng, &raf));
        let elsewhere = Scratch::new(&std::env::temp_dir()).unwrap();
        let stranger = elsewhere.0.join("one.dNg");
        fs::write(&stranger, test_dng()).unwrap();
        assert!(!same_frame(&raf, &stranger));
        fs::write(&dng, b"foreign DNG").unwrap();
        assert!(!same_frame(&raf, &dng));
        assert!(!same_frame(&raf, &dir.0.join("one.nef")));
    }

    #[test]
    fn a_surviving_dng_alone_cannot_authorize_undo_for_a_missing_raf() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        let raf = dir.0.join("one.raf");
        fs::write(&raf, test_raf()).unwrap();
        let pasted = run(paste(std::slice::from_ref(&raf)));
        let sidecar = sidecar_of(&raf).unwrap();
        let after = fs::read(&sidecar).unwrap();
        fs::write(raf.with_extension("dng"), test_dng()).unwrap();
        fs::remove_file(&raf).unwrap();
        let undo = run(Work::Undo(pasted.undo.unwrap()));
        assert_eq!(undo.errors.len(), 1);
        assert!(undo.touched.is_empty());
        assert_eq!(undo.undo.unwrap()[0].raw(), raf);
        assert_eq!(fs::read(sidecar).unwrap(), after);
    }

    #[test]
    fn undo_after_conversion_invalidates_both_names_but_restores_one_recipe() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        let [raf, dng, second] = ["one.RAF", "one.DnG", "two.nef"].map(|name| dir.0.join(name));
        fs::write(&raf, test_raf()).unwrap();
        fs::write(&second, b"raw").unwrap();
        let path = sidecar_of(&raf).unwrap();
        let before = serde_json::to_vec(&Recipe::on_paper()).unwrap();
        fs::write(&path, &before).unwrap();
        let pasted = run(paste(&[raf.clone(), second.clone()]));
        fs::write(&dng, test_dng()).unwrap();
        let cancel = AtomicBool::new(false);
        let restored = Work::Undo(pasted.undo.unwrap())
            .run(&cancel, |_, _, _| cancel.store(true, Ordering::Relaxed))
            .unwrap();
        assert_eq!(restored.touched, [raf, dng]);
        assert!(restored.note.starts_with("Cancelled. Restored 1 "));
        assert_eq!(fs::read(path).unwrap(), before);
        let remaining = restored.undo.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].raw(), second);
        assert_eq!(run(Work::Undo(remaining)).touched, [second]);
    }

    #[test]
    #[ignore = "set MIMIZAN_PAIR_DNG to a Mimizan conversion beside its original RAF"]
    fn batch_undo_reopens_the_actual_fuji_print() {
        let input = PathBuf::from(std::env::var_os("MIMIZAN_PAIR_DNG").unwrap());
        let original = crate::fuji::raf_beside(&input).unwrap();
        let scratch = Scratch::new(&std::env::temp_dir()).unwrap();
        let dir = browser::readable_path(&scratch.0);
        let raf = dir.join("print.RAF");
        let dng = dir.join("print.dng");
        fs::copy(original, &raf).unwrap();
        let before = Recipe { place: -0.5, ..Recipe::on_paper() };
        before.save(&sidecar_of(&raf).unwrap()).unwrap();
        let paste = run(paste(std::slice::from_ref(&raf)));
        fs::copy(input, &dng).unwrap();

        let ctx = egui::Context::default();
        let mut app = App::with_settings(&ctx, &Persisted::default(), true);
        app.screenshot_to = None;
        let settle = |app: &mut App| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
            while app.contact.running() || app.busy.is_some() || app.folder_list.is_some() {
                assert!(std::time::Instant::now() < deadline, "{:?}", app.log);
                app.handle_events(&ctx);
                app.poll_contact();
                std::thread::park_timeout(std::time::Duration::from_millis(5));
            }
            assert_eq!(app.developed_path(), Some(dng.as_path()), "{:?}", app.log);
        };
        app.open(dng.clone());
        settle(&mut app);
        assert_eq!(app.edit.recipe.place, 1.25);
        let id = app.session.as_ref().unwrap().id;
        app.contact.batch.undo = paste.undo.unwrap();
        app.sheet_command(Action::Undo, vec![]).unwrap();
        let question = app.contact.batch.question.take().unwrap();
        app.start_batch(question).unwrap();
        settle(&mut app);
        assert_ne!(app.session.as_ref().unwrap().id, id, "{:?}", app.log);
        assert_eq!(app.edit.recipe.place, before.place);
        assert!(!app.contact.batch.can_undo());
        assert_eq!(app.folder.as_ref().unwrap().entries.len(), 1);
    }

    #[test]
    fn a_stale_listing_never_authorizes_writes_to_changed_or_ambiguous_files() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        let paths = ["one.raf", "two.raf", "three.nef", "four.raf"].map(|name| dir.0.join(name));
        for path in &paths {
            fs::write(path, test_raf()).unwrap();
        }
        let job = paste(&paths);
        let dng = paths[0].with_extension("dng");
        fs::write(&dng, test_dng()).unwrap();
        fs::write(paths[1].with_extension("dng"), b"unrelated").unwrap();
        fs::write(&paths[2], b"different RAW").unwrap();
        fs::remove_file(&paths[3]).unwrap();
        let pasted = run(job);
        assert_eq!(pasted.errors.len(), 3);
        assert_eq!(pasted.touched, [paths[0].clone(), dng.clone()]);
        for path in &paths[1..] {
            assert!(!sidecar_of(path).unwrap().exists());
        }
        let sidecar = sidecar_of(&dng).unwrap();
        let bytes = fs::read(&sidecar).unwrap();
        fs::write(&dng, b"not the conversion anymore").unwrap();
        let failed = run(Work::Undo(pasted.undo.unwrap()));
        assert!(failed.touched.is_empty());
        assert_eq!(failed.errors.len(), 1);
        assert_eq!(fs::read(&sidecar).unwrap(), bytes);
        fs::remove_file(dng).unwrap();
        fs::write(&paths[0], b"another negative").unwrap();
        let failed = run(Work::Undo(failed.undo.unwrap()));
        assert!(failed.touched.is_empty());
        assert_eq!(failed.undo.unwrap().len(), 1);
        assert_eq!(fs::read(sidecar).unwrap(), bytes);
    }

    #[test]
    fn interrupted_paste_and_conflicting_undo_keep_only_the_remaining_work() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        let paths = ["one.nef", "two.nef", "three.nef"].map(|name| dir.0.join(name));
        for path in &paths {
            fs::write(path, b"raw").unwrap();
        }
        let job = paste(&paths);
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
