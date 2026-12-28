//! The thumbnail view is a camera view. The optional print view develops
//! visible frames from their recipes, retaining only screen textures.
//! Request at most one frame at a time so scrolling replaces the queue.
use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

// Visible prints are pinned even when they exceed this budget: evicting
// one would immediately queue it again on the next paint.
const CACHE_BYTES: usize = 96 << 20;

#[derive(Clone, Copy, PartialEq)]
struct Inputs {
    raw: (u64, SystemTime),
    recipe: Option<(u64, SystemTime)>,
}

impl Inputs {
    // Recheck retained prints on the worker, never stat files on the UI.
    fn read(path: &Path) -> Option<Self> {
        let file = |p: &Path| -> std::io::Result<_> {
            let md = std::fs::metadata(p)?;
            Ok((md.len(), md.modified()?))
        };
        let recipe = match file(&sidecar_of(path)?) {
            Ok(stamp) => Some(stamp),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return None,
        };
        Some(Self { raw: file(path).ok()?, recipe })
    }
}

pub(super) enum Proof {
    Ready(TextureHandle),
    Failed(String),
}

struct Tile {
    proof: Proof,
    inputs: Option<Inputs>,
    seen: u64,
}

impl Tile {
    fn bytes(&self) -> usize {
        // Bound the number of cached errors and tiny prints, too.
        match &self.proof {
            Proof::Ready(tex) => tex.byte_size(),
            Proof::Failed(message) => message.len(),
        }
        .max(64 << 10)
    }
}

enum Answer {
    Checked(Vec<PathBuf>),
    Rendered(Result<ColorImage, String>, Option<Inputs>),
}

struct Worker {
    request: SyncSender<PathBuf>,
    answer: Receiver<Answer>,
    stop: Arc<AtomicBool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Worker {
    fn start(
        ctx: &egui::Context,
        renderer: sheet_export::Renderer,
        target: sheet_export::Target,
        checks: Vec<(PathBuf, Option<Inputs>)>,
    ) -> std::io::Result<Self> {
        let (request, paths) = mpsc::sync_channel::<PathBuf>(1);
        let (tx, answer) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let window = ctx.clone();
        crate::worker::background("contact-proofs", ctx, move || {
            if !checks.is_empty() {
                let mut stale = Vec::new();
                for (path, before) in checks {
                    if flag.load(Ordering::Relaxed) {
                        return;
                    }
                    if before.is_none() || Inputs::read(&path) != before {
                        stale.push(path);
                    }
                }
                if tx.send(Answer::Checked(stale)).is_err() {
                    return;
                }
                window.request_repaint();
            }
            while let Ok(path) = paths.recv() {
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                let inputs = Inputs::read(&path);
                let image = renderer
                    .preview(&path, target, &flag)
                    .map(|rgb| ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], &rgb))
                    .map_err(|e| format!("{e:#}"));
                if tx.send(Answer::Rendered(image, inputs)).is_err() {
                    break;
                }
                window.request_repaint();
            }
        })?;
        Ok(Self { request, answer, stop })
    }
}

#[derive(Default, PartialEq)]
struct Progress {
    total: usize,
    done: usize,
    failed: usize,
}

#[derive(Default)]
pub(super) struct Proofs {
    worker: Option<Worker>,
    renderer: Option<sheet_export::Renderer>,
    current: Option<(PathBuf, Instant)>,
    tiles: HashMap<PathBuf, Tile>,
    frame: u64,
    progress: Progress,
    checking: bool,
    recheck: bool,
    disconnected: bool,
}

impl Proofs {
    pub fn developing(&self, path: &Path) -> bool {
        self.current.as_ref().is_some_and(|(p, _)| p == path)
    }

    pub fn active(&self) -> bool {
        self.worker.is_some()
    }

    pub fn pause(&mut self, recheck: bool) {
        // A new worker gets fresh channels. A late result from an
        // interrupted development cannot become another picture's proof.
        self.worker = None;
        self.current = None;
        self.recheck |= recheck || self.checking;
        self.checking = false;
    }

    pub fn invalidate(&mut self, paths: &[PathBuf]) {
        for path in paths {
            self.tiles.remove(path);
        }
    }

    pub fn start(
        &mut self,
        ctx: &egui::Context,
        renderer: sheet_export::Renderer,
        target: sheet_export::Target,
    ) -> std::io::Result<()> {
        if let Some(old) = &self.renderer {
            if !old.same_defaults(&renderer) {
                self.tiles.clear();
            } else if old.current_edit() != renderer.current_edit() {
                for (path, _) in [old.current_edit(), renderer.current_edit()].into_iter().flatten() {
                    self.tiles.remove(path);
                }
            }
        }
        let checks = if self.recheck {
            self.tiles.iter().map(|(p, t)| (p.clone(), t.inputs)).collect()
        } else {
            Vec::new()
        };
        let checking = !checks.is_empty();
        self.worker = Some(Worker::start(ctx, renderer.clone(), target, checks)?);
        self.checking = checking;
        self.disconnected = false;
        self.renderer = Some(renderer);
        self.recheck = false;
        Ok(())
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        let Some(worker) = &self.worker else { return };
        let (result, inputs) = match worker.answer.try_recv() {
            Ok(Answer::Checked(stale)) => {
                self.checking = false;
                self.invalidate(&stale);
                // The footer may still say “Checking” even when every
                // print is unchanged and the totals match the last frame.
                ctx.request_repaint();
                return;
            }
            Ok(Answer::Rendered(result, inputs)) => (result, inputs),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.disconnected = true;
                if self.checking {
                    self.tiles.clear();
                    self.checking = false;
                    ctx.request_repaint();
                }
                (Err("Print worker stopped".into()), None)
            }
        };
        let Some((path, _)) = self.current.take() else { return };
        ctx.request_repaint();
        let proof = match result {
            Ok(image) => Proof::Ready(ctx.load_texture(file_label(&path), image, TextureOptions::LINEAR)),
            Err(message) => Proof::Failed(message),
        };
        self.tiles.insert(path, Tile { proof, inputs, seen: 0 });
    }

    pub fn get(&mut self, path: &Path) -> Option<&Proof> {
        if self.checking {
            return None;
        }
        if self.current.is_none() && !self.tiles.contains_key(path) {
            if self.worker.as_ref()?.request.try_send(path.to_owned()).is_ok() {
                self.current = Some((path.to_owned(), Instant::now()));
            } else {
                self.disconnected = true;
                self.tiles.insert(
                    path.to_owned(),
                    Tile { proof: Proof::Failed("Print worker stopped".into()), inputs: None, seen: 0 },
                );
            }
        }
        let tile = self.tiles.get_mut(path)?;
        tile.seen = self.frame;
        Some(&tile.proof)
    }

    fn trim(&mut self, budget: usize) {
        let mut bytes: usize = self.tiles.values().map(Tile::bytes).sum();
        if bytes <= budget {
            return;
        }
        let mut cold: Vec<_> = self
            .tiles
            .iter()
            .filter(|(_, t)| t.seen != self.frame)
            .map(|(p, t)| (t.seen, p.clone()))
            .collect();
        cold.sort_unstable();
        for (_, path) in cold {
            bytes -= self.tiles.remove(&path).unwrap().bytes();
            if bytes <= budget {
                break;
            }
        }
    }

    pub fn finish_frame(&mut self, ctx: &egui::Context, total: usize) {
        if self.current.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let mut progress = Progress { total, ..Default::default() };
        for tile in self.tiles.values().filter(|t| t.seen == self.frame) {
            progress.done += 1;
            progress.failed += usize::from(matches!(tile.proof, Proof::Failed(_)));
        }
        if !self.checking {
            self.trim(CACHE_BYTES);
        }
        if progress != self.progress {
            self.progress = progress;
            // The footer is drawn before the grid.
            ctx.request_repaint();
        }
    }

    fn retry_visible(&mut self) {
        self.tiles.retain(|_, t| t.seen != self.frame || !matches!(t.proof, Proof::Failed(_)));
        // Only an explicit retry should restart a stopped thread. Leaving
        // it active would send the same paths to the dead channel again.
        if self.disconnected {
            self.pause(false);
        }
    }

    pub fn status(&mut self, ui: &mut egui::Ui) -> bool {
        let Progress { total, done, failed } = self.progress;
        if self.checking {
            ui.weak("Checking previews…");
        } else if total > 0 {
            if done == total && failed == 0 {
                ui.weak(format!("Previews ready · {total}"));
            } else {
                ui.weak(format!("Previews {done}/{total}"));
            }
            if failed > 0 && ui.small_button(format!("Retry {failed} failed")).clicked() {
                self.retry_visible();
                ui.ctx().request_repaint();
            }
        }
        if let Some((path, started)) = &self.current {
            let seconds = started.elapsed().as_secs();
            if seconds >= 5 {
                ui.weak(format!("{} · {seconds}s", truncate_middle(&file_label(path), 24)));
            }
        }
        (self.checking || self.current.is_some()) && ui.small_button("Stop").clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_workers_cannot_supply_a_late_print_and_failure_waits_for_retry() {
        let ctx = egui::Context::default();
        let mut proofs = Proofs::default();
        let path = Path::new("frame.dng");
        for _ in 0..100 {
            let (request, jobs) = mpsc::sync_channel(1);
            let (results, answer) = mpsc::sync_channel(1);
            let stop = Arc::new(AtomicBool::new(false));
            proofs.worker = Some(Worker { request, answer, stop: stop.clone() });
            proofs.poll(&ctx);
            assert!(proofs.get(path).is_none());
            assert_eq!(jobs.try_recv().unwrap(), path);
            proofs.pause(false);
            assert!(stop.load(Ordering::Relaxed));
            assert!(results.send(Answer::Rendered(Err("late".into()), None)).is_err());
            assert!(proofs.tiles.is_empty());
        }
        let (request, _) = mpsc::sync_channel(1);
        let (_, answer) = mpsc::sync_channel(1);
        proofs.worker = Some(Worker { request, answer, stop: Arc::default() });
        for _ in 0..100 {
            proofs.poll(&ctx);
            assert!(matches!(proofs.get(path), Some(Proof::Failed(_))));
            assert!(proofs.active() && !proofs.developing(path));
        }
        proofs.retry_visible();
        assert!(!proofs.active() && proofs.tiles.is_empty());
    }

    // Drive the real request and result channels with deterministic answers,
    // including one bad file. A repeated request would exceed the frame limit.
    #[test]
    fn visible_roll_settles_and_returning_does_not_restart_it() {
        let ctx = egui::Context::default();
        let (request, jobs) = mpsc::sync_channel(1);
        let (results, answer) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let mut proofs =
            Proofs { worker: Some(Worker { request, answer, stop: stop.clone() }), ..Default::default() };
        let mut visit = |range: std::ops::Range<usize>| {
            for count in 0..=range.len() {
                proofs.poll(&ctx);
                for i in range.clone() {
                    proofs.get(Path::new(&format!("{i}.dng")));
                }
                proofs.finish_frame(&ctx, range.len());
                let Ok(path) = jobs.try_recv() else {
                    assert_eq!(proofs.progress.done, range.len());
                    assert_eq!(proofs.progress.failed, usize::from(range.contains(&0)));
                    return count;
                };
                let result = if path == Path::new("0.dng") {
                    Err("bad file".to_owned())
                } else {
                    Ok(ColorImage::filled([1, 1], Color32::GRAY))
                };
                results.send(Answer::Rendered(result, None)).unwrap();
            }
            panic!("visible prints never finished");
        };
        assert_eq!(visit(0..30), 30);
        assert_eq!(visit(30..60), 30);
        assert_eq!(visit(0..30), 0);
        assert_eq!(visit(0..72), 12);
        assert_eq!(visit(0..72), 0);
        assert_eq!(visit(6..78), 6);
        assert_eq!(visit(0..72), 0);
        proofs.trim(1);
        assert_eq!(proofs.tiles.len(), 72);
        proofs.pause(false);
        assert!(stop.load(Ordering::Relaxed));
        assert!(proofs.get(Path::new("12.dng")).is_some());
        proofs.invalidate(&["12.dng".into()]);
        assert!(proofs.get(Path::new("12.dng")).is_none());
        assert_eq!(proofs.tiles.len(), 71);
    }

    #[test]
    fn cache_validation_detects_changes_to_either_file_and_missing_inputs() {
        let dir = crate::worker::Scratch::new(&std::env::temp_dir()).unwrap();
        let raw = dir.0.join("frame.dng");
        let recipe = sidecar_of(&raw).unwrap();
        assert!(Inputs::read(&raw).is_none());
        std::fs::write(&raw, b"raw").unwrap();
        let plain = Inputs::read(&raw).unwrap();
        std::fs::write(&recipe, b"{}").unwrap();
        let edited = Inputs::read(&raw).unwrap();
        assert!(edited != plain);
        std::fs::write(&recipe, b"changed").unwrap();
        assert!(Inputs::read(&raw) != Some(edited));
        std::fs::remove_file(recipe).unwrap();
        assert!(Inputs::read(&raw) == Some(plain));
        std::fs::write(&raw, b"new raw").unwrap();
        assert!(Inputs::read(&raw) != Some(plain));
    }

    #[test]
    fn pressure_removes_only_the_oldest_hidden_prints() {
        let mut proofs = Proofs { frame: 4, ..Default::default() };
        for seen in 1..=4 {
            proofs.tiles.insert(
                seen.to_string().into(),
                Tile { proof: Proof::Failed("failed".into()), inputs: None, seen },
            );
        }
        proofs.trim(3 * (64 << 10));
        assert!(!proofs.tiles.contains_key(Path::new("1")));
        assert_eq!(proofs.tiles.len(), 3);
        proofs.trim(0);
        assert_eq!(proofs.tiles.len(), 1);
        assert!(proofs.tiles.contains_key(Path::new("4")));
    }
}
