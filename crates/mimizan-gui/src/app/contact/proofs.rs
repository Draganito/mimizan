//! The fast strip is a camera view. The optional print view develops
//! visible frames from their recipes, retaining only screen textures.
//! Request at most one frame at a time so scrolling replaces the queue.
use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

pub(super) enum Proof {
    Ready(TextureHandle),
    Failed(String),
}

struct Worker {
    request: SyncSender<PathBuf>,
    answer: Receiver<Result<ColorImage, String>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Worker {
    fn start(app: &App, target: sheet_export::Target) -> std::io::Result<Self> {
        let renderer = sheet_export::Renderer::new(app);
        let ctx = app.ctx.clone();
        let (request, paths) = mpsc::sync_channel::<PathBuf>(1);
        let (tx, answer) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::Builder::new().name("contact-proofs".into()).spawn(move || {
            while let Ok(path) = paths.recv() {
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                let image = renderer
                    .preview(&path, target, &flag)
                    .map(|rgb| ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], &rgb))
                    .map_err(|e| format!("{e:#}"));
                if tx.send(image).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        })?;
        Ok(Self { request, answer, stop })
    }
}

pub(super) struct Proofs {
    worker: Worker,
    current: Option<PathBuf>,
    pub tiles: HashMap<PathBuf, Proof>,
}

impl Proofs {
    pub fn developing(&self, path: &Path) -> bool {
        self.current.as_deref() == Some(path)
    }

    pub fn new(app: &App, target: sheet_export::Target) -> std::io::Result<Self> {
        Ok(Self { worker: Worker::start(app, target)?, current: None, tiles: HashMap::new() })
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(path) = &self.current else { return };
        let proof = match self.worker.answer.try_recv() {
            Ok(Ok(image)) => Proof::Ready(ctx.load_texture(file_label(path), image, TextureOptions::LINEAR)),
            Ok(Err(message)) => Proof::Failed(message),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Proof::Failed("Print worker stopped".into()),
        };
        self.tiles.insert(self.current.take().unwrap(), proof);
    }

    pub fn get(&mut self, path: &Path) -> Option<&Proof> {
        if self.current.is_none() && !self.tiles.contains_key(path) {
            if self.worker.request.try_send(path.to_owned()).is_ok() {
                self.current = Some(path.to_owned());
            } else {
                self.tiles.insert(path.to_owned(), Proof::Failed("Print worker stopped".into()));
            }
        }
        self.tiles.get(path)
    }
}
