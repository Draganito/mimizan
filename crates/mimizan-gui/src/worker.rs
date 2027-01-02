//! Background threads of the GUI. Nothing here draws; every thread takes a
//! request, computes, and sends the result back through a channel.
//!
//! * `Heavy`: decode, separate, export (seconds). One job at a time, in
//!   order; a panic in a job is caught and reported as `Event::Failed`.
//! * `Preview`: re-mix and tone the downscaled separation plus the zoomed
//!   detail window (milliseconds). Coalesces: only the newest request is
//!   rendered, older ones are dropped unseen. Told to forget, it drops
//!   what it kept. A picture already being painted finishes first. One
//!   that has not been started is not started.
//! * `Loupe`: one print box rendered exactly as the TIFF would be
//!   (resize, sharpen, peak). Coalesces like `Preview`.
//! * `PeakMeasure`: one-shot thread per measurement of the high-pass
//!   radius. Dropping it asks the thread to stop; a result sent after
//!   that has nowhere to land.
//! * `Spotter`: what takes the open negative from the spots it has to
//!   the spots the recipe has. It changes nothing; the view lays the
//!   result on the planes once no other thread reads them.
//!
//! The thumbnail thread and the folder counter live in `browser`.

use crate::session::gpu::PreviewGpu;
use crate::session::{
    clipped_window, cover_detail, detail_linear_map, detail_repaint, extract_rect, field_strokes,
    kept_negative, negative_params, next_session_id, paint_preview_rect, patch_linear_spots, preview_planes,
    preview_repaint, print_linear_map, render_detail_linear, render_preview, render_print_linear,
    render_sharpen_loupe, stitch_linear, tile_mask, tone_rect, tone_tile_masked, DetailAsk, DetailImage,
    DetailRect, DetailTile, HistCache, LinearTile, MaskRow, PlateView, PreviewHistograms, PreviewImage,
    PreviewStages, RawHistogram, Repaint, Session, SharpenLoupe, ToneHold, ToneTable, ViewParams,
};
use anyhow::{Context, Result};
use mimizan_core::burn::Stroke;
use mimizan_core::calib::CameraFile;
use mimizan_core::cfa::BayerPhase;
use mimizan_core::decode::SensorKind;
use mimizan_core::linear::Framing;
use mimizan_core::mix::{mix, Weights};
use mimizan_core::pipeline::{self, Negative};
use mimizan_core::plane::Plane;
use mimizan_core::plate::{mix_plate, PlateInfo, PlateSpace, PlateWeights};
use mimizan_core::print::{self as pr, FileOptions, PrintParams, PrintSource};
use mimizan_core::recipe::{CropRect, Develop, Recipe, Sharpen};
use mimizan_core::spot::Spot;
use mimizan_core::tone::Tone;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Instant;
use tracing::info;

pub(crate) mod sheet;

// Simulate an OS refusing thread creation without exhausting the machine
// or affecting tests on other threads.
#[cfg(test)]
thread_local! {
    pub(crate) static REFUSE_SPAWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Wake the window *after* the task drops its senders, including on an
/// unwind. Otherwise a poll during the last repaint can see an empty
/// channel and sleep through the disconnection.
pub(crate) fn background(
    name: &'static str,
    ctx: &egui::Context,
    run: impl FnOnce() + Send + 'static,
) -> std::io::Result<()> {
    struct Wake(egui::Context);
    impl Drop for Wake {
        fn drop(&mut self) {
            self.0.request_repaint();
        }
    }
    #[cfg(test)]
    if REFUSE_SPAWN.get() {
        return Err(std::io::Error::other("thread creation refused"));
    }
    let ctx = ctx.clone();
    thread::Builder::new().name(name.into()).spawn(move || {
        let _wake = Wake(ctx);
        run();
    })?;
    Ok(())
}

pub(crate) type Channels<Q, R> = (Sender<Q>, Receiver<R>);

/// A failed start leaves the worker dormant. Only a new request can try
/// again, never an idle poll. Keep replies and local failures in order
/// across restarts, including when a send discovers the disconnect first.
pub(crate) struct Worker<Q, R> {
    ctx: egui::Context,
    channels: Option<Channels<Q, R>>,
    ready: VecDeque<R>,
}

impl<Q, R> Worker<Q, R> {
    pub(crate) fn new(ctx: egui::Context, channels: std::io::Result<Channels<Q, R>>) -> Self {
        let channels = channels.inspect_err(|e| tracing::error!("worker not started: {e}")).ok();
        Self { ctx, channels, ready: VecDeque::new() }
    }

    /// Cancellation has nothing to do if there is no worker.
    pub(crate) fn send_if_running(&self, request: Q) {
        if let Some((tx, _)) = &self.channels {
            let _ = tx.send(request);
        }
    }

    pub(crate) fn send(
        &mut self,
        mut request: Q,
        start: impl FnOnce(&egui::Context, &mut VecDeque<R>) -> std::io::Result<Channels<Q, R>>,
        failed: impl FnOnce(Q, String, &mut VecDeque<R>),
    ) {
        if let Some((tx, rx)) = &self.channels {
            match tx.send(request) {
                Ok(()) => return,
                Err(e) => request = e.0,
            }
            self.ready.extend(rx.try_iter());
            self.channels = None;
        }
        let message = match start(&self.ctx, &mut self.ready) {
            Ok((tx, rx)) => match tx.send(request) {
                Ok(()) => {
                    self.channels = Some((tx, rx));
                    return;
                }
                Err(e) => {
                    request = e.0;
                    "worker stopped before receiving the job".to_owned()
                }
            },
            Err(e) => format!("could not start worker: {e}"),
        };
        failed(request, message, &mut self.ready);
        self.ctx.request_repaint();
    }

    pub(crate) fn poll(&mut self) -> Result<R, TryRecvError> {
        if let Some(r) = self.ready.pop_front() {
            return Ok(r);
        }
        let (_, rx) = self.channels.as_ref().ok_or(TryRecvError::Empty)?;
        let result = rx.try_recv();
        if matches!(result, Err(TryRecvError::Disconnected)) {
            self.channels = None;
        }
        result
    }
}

/// What the Development panel has for a file that opens
/// ([`develop_for_open`]).
#[derive(Clone, Debug, Default)]
pub struct Panel {
    /// The file the edit belongs to and the development the panel has
    /// for it.
    pub own: Option<(PathBuf, Develop)>,
    /// The bands last chosen in the panel: what a Bayer file is
    /// separated with when no recipe beside it names a development.
    pub bands: mimizan_core::dubois::Bands,
    /// The film last developed in the panel, while the program runs: a
    /// roll is photographed frame after frame, and a file that names no
    /// development opens as the next negative of it, its clear film
    /// read from its own frame.
    pub film: Option<mimizan_core::film::FilmKind>,
    /// The chroma-noise gate last chosen in the panel: what a Bayer file
    /// opens with when no recipe beside it names a development.
    pub chroma_noise: bool,
    /// The distortion correction last chosen in the panel.
    pub distortion: bool,
}

/// Work for the `Heavy` thread.
#[allow(clippy::large_enum_variant)]
pub enum Job {
    /// Decode and develop a file, with what the panel has for it.
    Open {
        path: PathBuf,
        panel: Panel,
        cameras_dir: PathBuf,
        bayer_amaze: bool,
        bayer_rcd: bool,
        bayer_lmmse: bool,
        bayer_dcb: bool,
        bayer_dht: bool,
        /// X-Trans opens through Markesteijn. Off, the program's own demosaic.
        xtrans_markesteijn: bool,
        /// 1 or 3. A 1-pass is written with suppression 0.
        xtrans_passes: u8,
        /// False-colour steps, 0 to 5. 0 is none. The 3-pass uses it.
        xtrans_suppression: u8,
    },
    /// Develop the already decoded frame again with other parameters. The
    /// frame alone, not the session: the UI may let the session go while
    /// this runs, so its planes are not held beside the new ones.
    Redevelop { source: Redevelop, develop: Develop },
    /// One export, one file. The sheet is the recipe rendered in one pass
    /// against the negative: placing, paper or look, size and border. A
    /// `.jpg` path writes the 8-bit JPEG, anything else the TIFF, in the
    /// depth and the channels `file` asks for (`print::write_as`).
    /// The desktop GUI sends the sharpening mode off; peak, when the recipe
    /// has it on, is part of that same pass. The recipe is the edit's own:
    /// its 90° turns are carried out by the print, on the file's
    /// orientation.
    Export {
        session: Arc<Session>,
        weights: Weights,
        /// Three positives into one RGB file instead of the grey print.
        plate: Option<PlateView>,
        recipe: Recipe,
        /// The TIFF's depth, and a grey sheet as RGB: the program's settings.
        file: FileOptions,
        /// The sheet is written in strips. The samples are the ones a
        /// whole-sheet render writes; this is how a TIFF that does not
        /// fit in memory is still that file.
        strips: bool,
        path: PathBuf,
    },
    /// The linear export: the separation for another program, no print.
    /// In the monochrome process the mixed negative as a linear grey TIFF
    /// with its mask beside it; in the plate process the channels as a
    /// linear DNG. Only the framing is applied: the turns, the straighten
    /// and the crop, as the print recipe carries them.
    ExportLinear {
        session: Arc<Session>,
        weights: Weights,
        /// The DNG of the channels plate instead of the grey negative.
        plate: bool,
        /// The turns, the straighten with its kernel, and the window on
        /// the turned frame.
        framing: Framing,
        path: PathBuf,
    },
}

/// What the `Heavy` thread reports back.
pub enum Event {
    /// Progress text for the toolbar while a job runs.
    Status(String),
    /// An `Open` or `Redevelop` finished.
    Opened(Arc<Session>),
    /// An `Export` or `ExportLinear` finished: the file written and its size.
    Exported { path: PathBuf, width: usize, height: usize, ms: u128 },
    /// The development would not fit in free memory and was not started.
    /// The job comes back so the UI can let the picture it holds go and
    /// send it once more; `message` is for the log when it cannot.
    Refused { job: Box<Job>, message: String },
    /// The job failed or panicked; the text is for the log.
    Failed(String),
}

impl Job {
    /// Whether the job writes a file.
    fn is_export(&self) -> bool {
        matches!(self, Job::Export { .. } | Job::ExportLinear { .. })
    }

    /// The file an `Open` or `Redevelop` is about; none for an export.
    pub fn developed_path(&self) -> Option<&Path> {
        match self {
            Job::Open { path, .. } => Some(path),
            Job::Redevelop { source, .. } => Some(&source.path),
            Job::Export { .. } | Job::ExportLinear { .. } => None,
        }
    }
}

/// The exports sent and not yet written out. The program ends with its
/// window, and the thread that writes with the program: a file still on
/// its way then stays cut off on the disk, so the window asks here first.
#[derive(Clone, Default)]
struct Writing(Arc<AtomicUsize>);

/// One export on its way. It travels with its job and is counted until it
/// is dropped: when the file is written, when the export failed or
/// panicked, or when the queue it waited in is gone.
struct WritingOne(Arc<AtomicUsize>);

impl Writing {
    fn begin(&self) -> WritingOne {
        self.0.fetch_add(1, Ordering::SeqCst);
        WritingOne(Arc::clone(&self.0))
    }

    fn any(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }
}

impl Drop for WritingOne {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A job in the queue, with its count when it is an export.
type Queued = (Job, Option<WritingOne>);

/// Handle to the `Heavy` thread; restarted if it ever dies.
pub struct Heavy {
    worker: Worker<Queued, Event>,
    pending: usize,
    writing: Writing,
}

/// Each job needs one terminal event, even if its queue was lost. Never
/// replay a queued export: the worker may already have written the file.
fn settle_lost_jobs(pending: usize, ready: &mut VecDeque<Event>) {
    let done = ready.iter().filter(|e| !matches!(e, Event::Status(_))).count();
    for _ in done..pending {
        ready.push_back(Event::Failed("open or export worker stopped".into()));
    }
}

impl Heavy {
    /// Start the thread.
    pub fn spawn(ctx: egui::Context) -> Self {
        let channels = start_heavy(&ctx);
        Self { worker: Worker::new(ctx, channels), pending: 0, writing: Writing::default() }
    }

    /// Queue a job.
    pub fn send(&mut self, job: Job) {
        let writing = job.is_export().then(|| self.writing.begin());
        self.worker.send(
            (job, writing),
            |ctx, ready| {
                settle_lost_jobs(self.pending, ready);
                start_heavy(ctx)
            },
            |(job, writing), message, ready| {
                drop(writing);
                let path = match &job {
                    Job::Open { path, .. } | Job::Export { path, .. } | Job::ExportLinear { path, .. } => {
                        path
                    }
                    Job::Redevelop { source, .. } => &source.path,
                };
                ready.push_back(Event::Failed(format!("{}: {message}", path.display())));
            },
        );
        self.pending += 1;
    }

    /// An export is queued or being written. False again by the time its
    /// `Exported` or `Failed` can be polled.
    pub fn writing(&self) -> bool {
        self.writing.any()
    }

    /// The next event, if one is waiting.
    pub fn poll(&mut self) -> Option<Event> {
        let event = match self.worker.poll() {
            Ok(e) => e,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                settle_lost_jobs(self.pending, &mut self.worker.ready);
                self.worker.ready.pop_front()?
            }
        };
        if !matches!(event, Event::Status(_)) {
            self.pending -= 1;
        }
        Some(event)
    }
}

fn start_heavy(ctx: &egui::Context) -> std::io::Result<Channels<Queued, Event>> {
    let (tx, jobs) = channel::<Queued>();
    let (events, rx) = channel::<Event>();
    let window = ctx.clone();
    background("mimizan-heavy", ctx, move || {
        while let Ok((job, writing)) = jobs.recv() {
            let outcome =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_heavy(job, &events, &window)));
            let ev = match outcome {
                Ok(Ok(ev)) => ev,
                Ok(Err(e)) => Event::Failed(format!("{e:#}")),
                Err(payload) => Event::Failed(format!("stopped: {}", panic_message(&payload))),
            };
            // The file is closed: no longer counted before the UI
            // hears of it.
            drop(writing);
            if events.send(ev).is_err() {
                break;
            }
            window.request_repaint();
        }
    })?;
    Ok((tx, rx))
}

fn run_heavy(job: Job, events: &Sender<Event>, ctx: &egui::Context) -> Result<Event> {
    let status = |s: String| {
        let _ = events.send(Event::Status(s));
        ctx.request_repaint();
    };
    match job {
        Job::Open {
            path,
            panel,
            cameras_dir,
            bayer_amaze,
            bayer_rcd,
            bayer_lmmse,
            bayer_dcb,
            bayer_dht,
            xtrans_markesteijn,
            xtrans_passes,
            xtrans_suppression,
        } => {
            match open(
                &path,
                &panel,
                &cameras_dir,
                BayerDemosaic {
                    amaze: bayer_amaze,
                    rcd: bayer_rcd,
                    lmmse: bayer_lmmse,
                    dcb: bayer_dcb,
                    dht: bayer_dht,
                },
                crate::fuji::Reading::choose(xtrans_markesteijn, xtrans_passes, xtrans_suppression),
                true,
                &status,
            ) {
                Ok(s) => Ok(Event::Opened(Arc::new(s))),
                // The decoded frame is gone with the error; the UI decodes it
                // again once it has made room.
                Err(e) if e.is::<Refused>() => Ok(Event::Refused {
                    job: Box::new(Job::Open {
                        path,
                        panel,
                        cameras_dir,
                        bayer_amaze,
                        bayer_rcd,
                        bayer_lmmse,
                        bayer_dcb,
                        bayer_dht,
                        xtrans_markesteijn,
                        xtrans_passes,
                        xtrans_suppression,
                    }),
                    message: format!("{e:#}"),
                }),
                Err(e) => Err(e),
            }
        }
        Job::Redevelop { source, develop } => match check_memory(&source.path, &source.frame, &status) {
            Ok(()) => redevelop(source, develop, &status).map(|s| Event::Opened(Arc::new(s))),
            Err(e) => Ok(Event::Refused {
                job: Box::new(Job::Redevelop { source, develop }),
                message: format!("{e:#}"),
            }),
        },
        Job::Export { session, weights, plate, recipe, file, strips, path } => {
            let dest = ExportFile { file, strips, path: &path };
            match plate {
                Some(plate) => export_plate(&session, weights, &plate, recipe, dest, &status),
                None => export(&session, weights, recipe, dest, &status),
            }
        }
        Job::ExportLinear { session, weights, plate, framing, path } => {
            export_linear(&session, weights, plate, &framing, &path, &status)
        }
    }
}

/// What a re-development needs from the session it replaces.
pub struct Redevelop {
    pub path: PathBuf,
    pub frame: Arc<mimizan_core::decode::RawFrame>,
    pub decode_ms: u128,
    pub camera_file: Option<CameraFile>,
    pub camera_file_path: Option<PathBuf>,
    /// The open frame was made by AMaZE. A re-development keeps that.
    pub from_amaze: bool,
    /// The open frame was made by RCD. A re-development keeps that.
    pub from_rcd: bool,
    /// The open frame was made by LMMSE. A re-development keeps that.
    pub from_lmmse: bool,
    /// The open frame was made by DCB. A re-development keeps that.
    pub from_dcb: bool,
    /// The open frame was made by DHT. A re-development keeps that.
    pub from_dht: bool,
}

impl Redevelop {
    pub fn of(s: &Session) -> Self {
        Self {
            path: s.path.clone(),
            frame: Arc::clone(&s.frame),
            decode_ms: s.negative.info.timing.decode_ms,
            camera_file: s.camera_file.clone(),
            camera_file_path: s.camera_file_path.clone(),
            from_amaze: s.from_amaze,
            from_rcd: s.from_rcd,
            from_lmmse: s.from_lmmse,
            from_dcb: s.from_dcb,
            from_dht: s.from_dht,
        }
    }
}

/// Free memory as the system reports it; 0 when it cannot say.
pub fn available_memory() -> u64 {
    Room::read().free
}

/// macOS makes its swap as it is needed, and Windows enlarges its page
/// file unless someone gave it a size: how much of it is free now says
/// nothing about how much a program will be given. Linux has a swap of a
/// size, and refuses what is beyond it. The same rule as the X-Trans
/// converter, and here it is how a file is opened, not a switch.
pub const SWAP_GROWS: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Free memory, and the swap that holds the rest of a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub free: u64,
    pub swap: u64,
}

impl Room {
    pub fn read() -> Self {
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        let swap = if SWAP_GROWS { u64::MAX } else { sys.free_swap() };
        Self { free: sys.available_memory(), swap }
    }

    /// Whether a file that holds `need` bytes may be begun. It fits in the
    /// free memory with the headroom, or the swap holds the rest. Both
    /// figures at 0 means nothing was measured, and the file is begun.
    /// On macOS and Windows the page file grows, so `swap` is every byte.
    pub fn holds(self, need: u64) -> bool {
        if self.free == 0 && self.swap == 0 {
            return true;
        }
        if self.free != 0 && memory_fits(need, self.free) {
            return true;
        }
        need <= self.free.saturating_add(self.swap)
    }

    /// The measured peak stands above the free memory, and the swap is
    /// what lets the file start.
    pub fn on_swap(self, need: u64) -> bool {
        self.holds(need) && self.free != 0 && need > self.free
    }
}

/// Bytes the development of this frame holds at its peak.
pub fn develop_memory(frame: &mimizan_core::decode::RawFrame) -> u64 {
    pipeline::develop_memory_of(frame)
}

/// The peak of a development of a `width`×`height` file that is not
/// decoded yet, so its sensor kind is unknown: the Bayer figure, which
/// is the larger. The browser's thumbnail metadata gives the size.
pub fn develop_memory_of_size(width: usize, height: usize) -> u64 {
    pipeline::develop_memory(width, height, SensorKind::Bayer(BayerPhase::RGGB))
}

/// How much of the free memory a development may take before the open
/// picture is let go: a third is kept over, for the allocator and
/// whatever else the process has open. The worker then starts the file
/// when the free memory or the swap holds the measured peak
/// ([`Room::holds`]).
pub const MEMORY_HEADROOM: f64 = 1.3;

/// Whether `need` bytes fit in `available` with [`MEMORY_HEADROOM`] to
/// spare. Unknown free memory (0) fits everything: there is nothing to
/// measure against.
pub fn memory_fits(need: u64, available: u64) -> bool {
    available == 0 || need as f64 <= available as f64 / MEMORY_HEADROOM
}

/// A development the machine cannot hold, refused before it started.
#[derive(Debug)]
pub struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Refuse a development the machine cannot hold, free memory and swap
/// together. Past both it ends in the OOM killer, not in an error, and
/// the panic catcher sees nothing of it. The UI lets the picture it holds
/// go and sends the job again; the message states the figures, and the UI
/// adds what to do when that was not enough.
fn check_memory(path: &Path, frame: &mimizan_core::decode::RawFrame, status: &dyn Fn(String)) -> Result<()> {
    check_hold(path, frame.width, frame.height, develop_memory(frame), status)
}

/// [`check_memory`] from the size a file states, before it is decoded.
/// The sensor kind is not known yet, so the figure is the Bayer one,
/// which is the larger.
fn check_stated(path: &Path, width: usize, height: usize, status: &dyn Fn(String)) -> Result<()> {
    check_hold(path, width, height, develop_memory_of_size(width, height), status)
}

fn check_hold(path: &Path, width: usize, height: usize, need: u64, status: &dyn Fn(String)) -> Result<()> {
    let room = Room::read();
    if room.on_swap(need) {
        status("the swap holds the rest".into());
    }
    if room.holds(need) {
        return Ok(());
    }
    let name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    Err(anyhow::Error::new(refused(&name, "developed", width, height, "separating", need, room)))
}

/// The log line when a file is past the free memory and the swap.
fn refused(name: &str, what: &str, w: usize, h: usize, while_: &str, need: u64, room: Room) -> Refused {
    let tail = if room.swap == 0 {
        format!(", {} is free and there is no swap", pr::memory_text(room.free))
    } else {
        format!(", {} is free and {} of swap", pr::memory_text(room.free), pr::memory_text(room.swap))
    };
    Refused(format!(
        "{name} not {what}: {w}x{h} would hold about {} while {while_}{tail}",
        pr::memory_text(need)
    ))
}

/// The recipe file next to a RAW: `<name>.recipe.json`.
pub fn sidecar_of(raw: &Path) -> Option<PathBuf> {
    let stem = raw.file_stem()?.to_string_lossy().to_string();
    Some(raw.with_file_name(format!("{stem}.recipe.json")))
}

/// The development the file at `opened` is given: what the recipe beside
/// it names, else the default with the bands last chosen in the panel,
/// and as a negative of the film last developed there.
/// The panel still shows what the file before was developed with, and
/// of that the bands alone go on to this file. Only the file the edit
/// already belongs to (`own`: opened again after its picture was lost)
/// comes back as the panel has it.
///
/// `opened` is the file that is read, which is not always the one that
/// was asked for: an X-Trans RAF opens as the DNG beside it, and that DNG
/// has its own recipe. `beside` reads it, and is not asked for the edit's
/// own file.
pub fn develop_for_open(panel: &Panel, opened: &Path, beside: impl FnOnce() -> Option<Recipe>) -> Develop {
    match &panel.own {
        Some((path, develop)) if path == opened => *develop,
        _ => beside().and_then(|r| r.develop).unwrap_or(Develop {
            bands: panel.bands,
            film: panel.film.map(|kind| mimizan_core::film::Film { kind, ..Default::default() }),
            chroma_noise: panel.chroma_noise,
            distortion: panel.distortion,
            ..Develop::default()
        }),
    }
}

/// The recipe beside `path`, when one is there and reads. One that does
/// not read is said when the window loads it, once the picture is there.
fn recipe_beside(path: &Path) -> Option<Recipe> {
    sidecar_of(path).filter(|p| p.is_file()).and_then(|p| Recipe::load(&p).ok())
}

/// Which Bayer demosaic runs as the file opens. At most one is set.
/// With none set, the file is the separation, the default bands.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct BayerDemosaic {
    pub amaze: bool,
    pub rcd: bool,
    pub lmmse: bool,
    pub dcb: bool,
    pub dht: bool,
}

impl BayerDemosaic {
    pub const OFF: Self = Self { amaze: false, rcd: false, lmmse: false, dcb: false, dht: false };
}

/// Write `raf` out as `dng` in `reading`, then open that DNG.
/// `replace` writes over a DNG this program already wrote. A name that
/// another program holds is left where it is.
fn write_xtrans(
    raf: &Path,
    dng: &Path,
    panel: &Panel,
    cameras_dir: &Path,
    reading: crate::fuji::Reading,
    replace: bool,
    status: &dyn Fn(String),
) -> Result<Session> {
    let sized = crate::fuji::head(raf).ok_or_else(|| anyhow::Error::msg("not an X-Trans file"))?;
    let need = crate::fuji::reading_memory(sized.width, sized.height, reading);
    let room = Room::read();
    if !room.holds(need) {
        let name = raf.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        return Err(anyhow::Error::new(refused(
            &name,
            "converted",
            sized.width,
            sized.height,
            "the DNG is written",
            need,
            room,
        )));
    }
    if room.on_swap(need) {
        status("the swap holds the rest".into());
    }
    // Written under a name of ours, carrying this process's id, and then
    // linked onto the DNG. A rewrite renames onto the name, which replaces
    // it. The old file is not deleted first. A stale staging file is ours.
    let staging = crate::fuji::staging_dng(dng);
    for stale in [crate::fuji::earlier_staging(dng), staging.clone()] {
        if std::fs::symlink_metadata(&stale).is_ok() {
            let _ = std::fs::remove_file(&stale);
        }
    }
    let written = crate::fuji::write_reading(raf, &staging, reading, status);
    let note = match written {
        Ok(note) => {
            if replace {
                if crate::fuji::name_is_there(dng) && !crate::fuji::dng_is_ours(dng) {
                    let _ = std::fs::remove_file(&staging);
                    return Err(anyhow::Error::msg(crate::fuji::taken_sentence(dng)));
                }
                std::fs::rename(&staging, dng)
                    .map_err(|e| anyhow::Error::msg(crate::fuji::write_error(e.kind(), &e.to_string())))?;
                Some(note)
            } else {
                match mimizan_core::outfile::place_new(&staging, dng) {
                    Ok(()) => Some(note),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        if crate::fuji::dng_is_ours(dng) {
                            None
                        } else {
                            return Err(anyhow::Error::msg(crate::fuji::taken_sentence(dng)));
                        }
                    }
                    Err(e) => {
                        return Err(anyhow::Error::msg(crate::fuji::write_error(e.kind(), &e.to_string())))
                    }
                }
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&staging);
            if !replace && crate::fuji::dng_is_ours(dng) {
                None
            } else if !replace && crate::fuji::name_is_there(dng) {
                return Err(anyhow::Error::msg(crate::fuji::taken_sentence(dng)));
            } else {
                return Err(anyhow::Error::msg(crate::fuji::write_error_text(&e)));
            }
        }
    };
    status(format!("opening {}", dng.display()));
    let mut session = open(dng, panel, cameras_dir, BayerDemosaic::OFF, reading, false, status)?;
    if session.negative.info.distortion.is_none() {
        session.negative.info.distortion =
            mimizan_core::distortion::profile_of(raf, session.frame.as_ref(), None);
    }
    if let Some(note) = note {
        session.note = Some(note);
    }
    Ok(session)
}

/// A fresh staging directory for a print or an X-Trans conversion. Never
/// reuse another run's `.part` or remove a user's existing files.
pub(crate) struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(folder: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = folder.join(format!(".mimizan-{}-{id}", std::process::id()));
            let builder = {
                #[cfg(unix)]
                {
                    let mut builder = std::fs::DirBuilder::new();
                    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
                    builder
                }
                #[cfg(not(unix))]
                {
                    std::fs::DirBuilder::new()
                }
            };
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Develop a batch frame without creating or replacing a DNG beside it.
/// The caller already read the sidecar. Any conversion uses a temporary
/// directory, with the original source named in the print.
pub(crate) fn open_saved(
    path: &Path,
    develop: Develop,
    cameras_dir: &Path,
    bayer: BayerDemosaic,
    reading: crate::fuji::Reading,
    status: &dyn Fn(String),
) -> Result<Session> {
    use crate::fuji::{self, Place};
    let panel = |p: &Path| Panel { own: Some((p.to_owned(), develop)), ..Panel::default() };
    let raf = match fuji::place(path) {
        Place::Ready(dng) if fuji::file_has(&dng, reading) => {
            return open(&dng, &panel(&dng), cameras_dir, BayerDemosaic::OFF, reading, false, status);
        }
        Place::Ready(_) | Place::Needs(_) | Place::Taken(_) => Some(path.to_owned()),
        Place::NotXtrans if fuji::dng_is_ours(path) && !fuji::file_has(path, reading) => {
            fuji::raf_beside(path)
        }
        Place::NotXtrans => None,
    };
    if let Some(raf) = raf {
        let staging = Scratch::new(&std::env::temp_dir())?;
        let dng = staging.0.join("frame.dng");
        let mut s = write_xtrans(&raf, &dng, &panel(&dng), cameras_dir, reading, false, status)?;
        s.path = path.to_owned();
        return Ok(s);
    }
    open(path, &panel(path), cameras_dir, bayer, reading, false, status)
}

fn open(
    path: &Path,
    panel: &Panel,
    cameras_dir: &Path,
    bayer: BayerDemosaic,
    reading: crate::fuji::Reading,
    rewrite: bool,
    status: &dyn Fn(String),
) -> Result<Session> {
    // An X-Trans RAF is opened as the DNG beside it. The first time, that
    // DNG is written here. A later open of the same DNG writes it again
    // when the reading asked for is not the one the file holds, from the
    // RAF that still sits beside it. The view stays: the path does not change.
    let mut raf_gone = false;
    match crate::fuji::place(path) {
        crate::fuji::Place::Ready(dng) => {
            if !rewrite || crate::fuji::file_has(&dng, reading) {
                status(format!("opening {}", dng.display()));
                return open(&dng, panel, cameras_dir, BayerDemosaic::OFF, reading, false, status);
            }
            return write_xtrans(path, &dng, panel, cameras_dir, reading, true, status);
        }
        crate::fuji::Place::Taken(dng) => {
            return Err(anyhow::Error::msg(crate::fuji::taken_sentence(&dng)));
        }
        crate::fuji::Place::Needs(head) if rewrite => {
            return write_xtrans(path, &head.dng, panel, cameras_dir, reading, false, status);
        }
        crate::fuji::Place::Needs(_) => {
            return Err(anyhow::Error::msg("the DNG of this X-Trans file was not written"));
        }
        crate::fuji::Place::NotXtrans => {
            if rewrite && crate::fuji::dng_is_ours(path) && !crate::fuji::file_has(path, reading) {
                if let Some(raf) = crate::fuji::raf_beside(path) {
                    return write_xtrans(&raf, path, panel, cameras_dir, reading, true, status);
                }
                raf_gone = true;
            }
        }
    }
    let mut open_note = raf_gone.then(|| crate::fuji::RAF_GONE.to_owned());
    status(format!("decoding {}", path.display()));
    let t = Instant::now();
    // The size is known before the pixels. A file the machine cannot hold
    // is refused before they are read. The kind is not, so this is the
    // Bayer figure; the check after the decode is the file's own.
    if let Ok((w, h)) = mimizan_core::decode::stated_size(path) {
        check_stated(path, w, h, status)?;
    }
    // A 6×6 mosaic is demosaiced here. The file stays the mosaic. The
    // figure above is the Bayer one; this is the demosaic, which is larger.
    let mosaic = mimizan_cli::xtrans_dng::is_mosaic(path);
    if mosaic {
        if let Ok((w, h)) = mimizan_core::decode::stated_size(path) {
            check_hold(path, w, h, crate::fuji::reading_memory(w, h, reading), status)?;
        }
    }
    let asked = match reading {
        crate::fuji::Reading::Own => mimizan_cli::xtrans_dng::Reading::Own,
        #[cfg(feature = "ports")]
        crate::fuji::Reading::Markesteijn { passes, suppression } => {
            mimizan_cli::xtrans_dng::Reading::Markesteijn { passes, suppression }
        }
    };
    let frame = mimizan_cli::xtrans_dng::open_frame(path, asked, &|line| status(line.to_owned()))
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("decoding {}", path.display()))?;
    if mosaic && open_note.is_none() {
        open_note = Some(match reading {
            crate::fuji::Reading::Own => {
                "X-Trans mosaic, this program's demosaic. Nothing is written beside the file.".to_owned()
            }
            #[cfg(feature = "ports")]
            crate::fuji::Reading::Markesteijn { .. } => {
                "X-Trans mosaic, Markesteijn. Nothing is written beside the file.".to_owned()
            }
        });
    }
    let decode_ms = t.elapsed().as_millis();
    check_memory(path, &frame, status)?;
    let (frame, made) = bayer_demosaic(path, frame, bayer, &mut open_note, status)?;
    let frame = Arc::new(frame);

    let (camera_file, camera_file_path) = camera_for(cameras_dir, &frame);
    let develop = develop_for_open(panel, path, || recipe_beside(path));
    // A Bayer file separates with the Dubois mask and the bands its
    // development names. A demosaic that ran has three channels already,
    // and an X-Trans file has no Bayer separation: neither has bands.
    let develop = if matches!(frame.kind, SensorKind::Bayer(_)) {
        develop.with_pixel_sharp(true)
    } else {
        mimizan_core::recipe::Develop { pixel_sharp: false, bands: Default::default(), ..develop }
    };
    // A frame with no film to read still opens: a roll holds a blank
    // frame, or a picture of the scene among the negatives.
    let develop = match develop.film.map(|f| f.resolve(&frame, &negative_params(&develop, None).ingest)) {
        Some(Err(e)) => {
            let line = format!("Not developed as a film negative ({e}). Opened as a picture of the scene.");
            tracing::warn!("{line}");
            open_note = Some(match open_note {
                Some(note) => format!("{note} {line}"),
                None => line,
            });
            Develop { film: None, ..develop }
        }
        _ => develop,
    };
    let mut session =
        develop_frame(path.to_path_buf(), frame, decode_ms, camera_file, camera_file_path, develop, status)?;
    session.note = open_note;
    session.from_amaze = made.amaze;
    session.from_rcd = made.rcd;
    session.from_lmmse = made.lmmse;
    session.from_dcb = made.dcb;
    session.from_dht = made.dht;
    Ok(session)
}

// A corrupt camera file must not keep a picture from opening.
fn camera_for(dir: &Path, frame: &mimizan_core::decode::RawFrame) -> (Option<CameraFile>, Option<PathBuf>) {
    let path = CameraFile::find(dir, &frame.clean_make, &frame.clean_model);
    let camera = path.as_ref().and_then(|p| match CameraFile::load(p) {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::warn!("camera file {} ignored: {e}", p.display());
            None
        }
    });
    (camera, path)
}

/// AMaZE, RCD, LMMSE, DCB or DHT, when that checkbox is on: the three
/// channels are computed here and the file that was asked for stays
/// the file. The development that follows is the one a linear DNG
/// gets. AMaZE runs when it was asked for, otherwise RCD, otherwise
/// LMMSE, otherwise DCB, otherwise DHT. Beside the frame comes the
/// demosaic that made it, and none when the frame is still the mosaic.
#[cfg(feature = "ports")]
fn bayer_demosaic(
    path: &Path,
    frame: mimizan_core::decode::RawFrame,
    asked: BayerDemosaic,
    open_note: &mut Option<String>,
    status: &dyn Fn(String),
) -> Result<(mimizan_core::decode::RawFrame, BayerDemosaic)> {
    let BayerDemosaic {
        amaze: bayer_amaze,
        rcd: bayer_rcd,
        lmmse: bayer_lmmse,
        dcb: bayer_dcb,
        dht: bayer_dht,
    } = asked;
    let mut made = BayerDemosaic::OFF;
    if !matches!(frame.kind, SensorKind::Bayer(_))
        || !(bayer_amaze || bayer_rcd || bayer_lmmse || bayer_dcb || bayer_dht)
    {
        return Ok((frame, made));
    }
    let mut need = mimizan_core::pipeline::develop_memory(frame.width, frame.height, SensorKind::Rgb);
    if bayer_lmmse && !bayer_amaze && !bayer_rcd {
        need = need.saturating_add(mimizan_cli::lmmse::working_bytes(frame.width, frame.height));
    } else if bayer_dht && !bayer_amaze && !bayer_rcd && !bayer_lmmse && !bayer_dcb {
        need = need.saturating_add(mimizan_cli::dht::working_bytes(frame.width, frame.height));
    }
    check_hold(path, frame.width, frame.height, need, status)?;
    let frame = if bayer_amaze {
        status("demosaicing with AMaZE".into());
        match mimizan_cli::amaze::rgb_frame(&frame) {
            Ok(opened) => {
                let pixels = opened.frame.width.saturating_mul(opened.frame.height).max(1);
                *open_note = Some(format!(
                    "AMaZE in {:.0} s, {:.3}% burnt out and kept",
                    opened.seconds,
                    100.0 * opened.burnt as f64 / pixels as f64
                ));
                made.amaze = true;
                opened.frame
            }
            Err(reason) => {
                *open_note =
                    Some(format!("AMaZE was not used ({reason}); this file is on the measured separation"));
                frame
            }
        }
    } else if bayer_rcd {
        status("demosaicing with RCD".into());
        match mimizan_cli::rcd::rgb_frame(&frame) {
            Ok(opened) => {
                let pixels = opened.frame.width.saturating_mul(opened.frame.height).max(1);
                *open_note = Some(format!(
                    "RCD in {:.0} s, {:.3}% burnt out and kept",
                    opened.seconds,
                    100.0 * opened.burnt as f64 / pixels as f64
                ));
                made.rcd = true;
                opened.frame
            }
            Err(reason) => {
                *open_note =
                    Some(format!("RCD was not used ({reason}); this file is on the measured separation"));
                frame
            }
        }
    } else if bayer_lmmse {
        status("demosaicing with LMMSE".into());
        match mimizan_cli::lmmse::rgb_frame(&frame) {
            Ok(opened) => {
                let pixels = opened.frame.width.saturating_mul(opened.frame.height).max(1);
                *open_note = Some(format!(
                    "LMMSE in {:.0} s, {:.3}% burnt out and kept",
                    opened.seconds,
                    100.0 * opened.burnt as f64 / pixels as f64
                ));
                made.lmmse = true;
                opened.frame
            }
            Err(reason) => {
                *open_note =
                    Some(format!("LMMSE was not used ({reason}); this file is on the measured separation"));
                frame
            }
        }
    } else if bayer_dcb {
        status("demosaicing with DCB".into());
        match mimizan_cli::dcb::rgb_frame(&frame) {
            Ok(opened) => {
                let pixels = opened.frame.width.saturating_mul(opened.frame.height).max(1);
                *open_note = Some(format!(
                    "DCB in {:.0} s, {:.3}% burnt out and kept",
                    opened.seconds,
                    100.0 * opened.burnt as f64 / pixels as f64
                ));
                made.dcb = true;
                opened.frame
            }
            Err(reason) => {
                *open_note =
                    Some(format!("DCB was not used ({reason}); this file is on the measured separation"));
                frame
            }
        }
    } else {
        status("demosaicing with DHT".into());
        match mimizan_cli::dht::rgb_frame(&frame) {
            Ok(opened) => {
                let pixels = opened.frame.width.saturating_mul(opened.frame.height).max(1);
                *open_note = Some(format!(
                    "DHT in {:.0} s, {:.3}% burnt out and kept",
                    opened.seconds,
                    100.0 * opened.burnt as f64 / pixels as f64
                ));
                made.dht = true;
                opened.frame
            }
            Err(reason) => {
                *open_note =
                    Some(format!("DHT was not used ({reason}); this file is on the measured separation"));
                frame
            }
        }
    };
    Ok((frame, made))
}

/// A build without the demosaics of others: a Bayer file is the
/// separation, whatever was asked.
#[cfg(not(feature = "ports"))]
fn bayer_demosaic(
    _path: &Path,
    frame: mimizan_core::decode::RawFrame,
    _asked: BayerDemosaic,
    _open_note: &mut Option<String>,
    _status: &dyn Fn(String),
) -> Result<(mimizan_core::decode::RawFrame, BayerDemosaic)> {
    Ok((frame, BayerDemosaic::OFF))
}

/// The memory was checked by the caller, which still has the job to send
/// back when it does not fit.
fn redevelop(r: Redevelop, develop: Develop, status: &dyn Fn(String)) -> Result<Session> {
    let from_amaze = r.from_amaze;
    let from_rcd = r.from_rcd;
    let from_lmmse = r.from_lmmse;
    let from_dcb = r.from_dcb;
    let from_dht = r.from_dht;
    let mut session =
        develop_frame(r.path, r.frame, r.decode_ms, r.camera_file, r.camera_file_path, develop, status)?;
    session.from_amaze = from_amaze;
    session.from_rcd = from_rcd;
    session.from_lmmse = from_lmmse;
    session.from_dcb = from_dcb;
    session.from_dht = from_dht;
    Ok(session)
}

fn develop_frame(
    path: PathBuf,
    frame: Arc<mimizan_core::decode::RawFrame>,
    decode_ms: u128,
    camera_file: Option<CameraFile>,
    camera_file_path: Option<PathBuf>,
    develop: Develop,
    status: &dyn Fn(String),
) -> Result<Session> {
    status(match frame.kind {
        SensorKind::Mono => "reading the sensor".into(),
        SensorKind::Rgb => "reading the channels".into(),
        SensorKind::Bayer(_) => "separating".into(),
    });
    let mut params = negative_params(&develop, camera_file.clone());
    params.distortion = mimizan_core::distortion::profile_of(&path, &frame, None);
    let negative: Negative = pipeline::negative_from_frame(&frame, &params, decode_ms)?;
    status("building preview".into());
    let t = Instant::now();
    let preview = preview_planes(&negative)?;
    let raw_hist = RawHistogram::of_frame(&frame);
    info!("preview planes + raw histogram {} ms", t.elapsed().as_millis());
    let (negative, width, height) = kept_negative(negative);
    Ok(Session {
        id: next_session_id(),
        path,
        frame,
        negative,
        width,
        height,
        camera_file,
        camera_file_path,
        develop,
        preview,
        raw_hist,
        note: None,
        from_amaze: false,
        from_rcd: false,
        from_lmmse: false,
        from_dcb: false,
        from_dht: false,
        spots: Default::default(),
    })
}

/// The plane the print is made from. A monochrome sensor is already the
/// picture. Bayer mixes the separation; the weights stay out of that plane.
fn mixed_plane(s: &Session, weights: &Weights) -> Result<Option<Plane>> {
    if s.is_mono() {
        return Ok(None);
    }
    let Some(sep) = s.separation() else {
        return Err(anyhow::anyhow!("this negative has no separation"));
    };
    Ok(Some(mix(sep, weights)))
}

/// The plane a print is made from. Colour is mixed for this print. A
/// monochrome file is the plane the session kept.
fn picture_plane<'a>(s: &'a Session, mixed: &'a Option<Plane>) -> &'a Plane {
    match mixed {
        Some(p) => p,
        None => {
            debug_assert!(s.is_mono());
            &s.negative.plane
        }
    }
}

/// Radius and amount on the negative's own pixels. The size step and the
/// borders are left out, so neither the print's scale nor the paper enters
/// the measurement; the print multiplies the radius later, above 1 and
/// below. Sharpening and the peak itself are off for the render.
fn measure_peak(
    s: &Session,
    weights: &Weights,
    mut recipe: Recipe,
    orientation: u16,
    stop: &AtomicBool,
) -> Result<Option<(f64, f64, bool)>> {
    use rayon::prelude::*;
    // `stop` is set when the measurement is no longer wanted. Checked
    // before the mix, after it, after the render and before the search,
    // so a full-resolution plane is not carried into the next stage.
    if stop.load(Ordering::Relaxed) {
        return Ok(None);
    }
    recipe.sharpen = Sharpen::Off;
    recipe.peak.on = false;
    recipe.size = None;
    recipe.border_mm = 0.0;
    recipe.black_mm = 0.0;
    let mixed = mixed_plane(s, weights);
    if stop.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let mixed = mixed?;
    let plane = picture_plane(s, &mixed);
    let src =
        PrintSource { plane, mask: None, orientation, name: s.path.display().to_string(), description: None };
    let out = pr::render_planes(
        &src,
        &PrintParams { recipe, distortion: s.negative.info.distortion.clone(), ..PrintParams::default() },
    );
    if stop.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let samples: Vec<f32> = out.plane.data.par_iter().map(|&v| v as f32).collect();
    if stop.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let tuned = mimizan_core::peak::tune(&samples, out.plane.width, out.plane.height);
    let (radius, amount) = mimizan_core::recipe::Peak::clamp_measured(tuned.radius, tuned.amount);
    Ok(Some((radius, amount, tuned.found)))
}

/// Result of one peak measurement.
pub struct PeakMeasured {
    pub radius: f64,
    pub amount: f64,
    pub found: bool,
}

/// State of a `PeakMeasure` as seen from the app.
pub enum PeakPoll {
    Waiting,
    Ready(PeakMeasured),
    /// The thread ended without a result (it logged why).
    Lost,
}

/// One measurement of the open print. Dropping it asks the thread to
/// stop, so a picture let go does not keep its planes for the rest of
/// the pass, and a result is not applied to the picture that follows.
pub struct PeakMeasure {
    rx: Receiver<PeakMeasured>,
    stop: Arc<AtomicBool>,
}

impl Drop for PeakMeasure {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl PeakMeasure {
    /// Start the measurement on its own thread.
    pub fn start(
        ctx: egui::Context,
        session: Arc<Session>,
        weights: Weights,
        recipe: Recipe,
        orientation: u16,
    ) -> Self {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_for_thread = Arc::clone(&stop);
        if let Err(e) = background("mimizan-peak", &ctx, move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                measure_peak(&session, &weights, recipe, orientation, &stop_for_thread)
            }));
            // The session's planes are the memory a let-go was waiting
            // on. They go before the window is asked to paint.
            drop(session);
            match outcome {
                Ok(Ok(Some((radius, amount, found)))) => {
                    let _ = tx.send(PeakMeasured { radius, amount, found });
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => tracing::error!("peak measure failed: {e:#}"),
                Err(_) => tracing::error!("peak measure stopped"),
            }
        }) {
            tracing::error!("peak measure not started: {e}");
            ctx.request_repaint();
        }
        Self { rx, stop }
    }

    /// Has the measurement arrived?
    pub fn poll(&self) -> PeakPoll {
        match self.rx.try_recv() {
            Ok(v) => PeakPoll::Ready(v),
            Err(TryRecvError::Empty) => PeakPoll::Waiting,
            Err(TryRecvError::Disconnected) => PeakPoll::Lost,
        }
    }
}

/// The file one export writes. `strips` is a sheet that does not fit in
/// memory: the same samples, written one strip at a time.
pub(crate) struct ExportFile<'a> {
    pub file: FileOptions,
    pub strips: bool,
    pub path: &'a Path,
}

/// A print for the screen or a contact sheet. The same mix and paper as
/// an export, without a file, description, or intermediate JPEG.
pub(crate) fn proof(
    s: &Session,
    weights: Weights,
    plate: Option<&PlateView>,
    recipe: Recipe,
) -> Result<pr::PrintOutput> {
    recipe.validate()?;
    let mut params =
        PrintParams { recipe, distortion: s.negative.info.distortion.clone(), ..Default::default() };
    let mask = if params.sharpens() { Some(s.mask_plane()?) } else { None };
    let source = |plane| PrintSource {
        plane,
        mask: mask.as_ref(),
        orientation: s.negative.orientation,
        name: s.path.display().to_string(),
        description: None,
    };
    if let Some(plate) = plate {
        let sep = s.separation().context("a plate needs a separation")?;
        let planes = mix_plate(sep, &plate.weights);
        let pi = PlateInfo::new(&plate.weights, plate.space, sep.lum.height);
        params.lamps = plate.lamps;
        Ok(pr::render_plate(planes.each_ref().map(source), &pi, &params))
    } else {
        let mixed = mixed_plane(s, &weights)?;
        Ok(pr::render_planes(&source(picture_plane(s, &mixed)), &params))
    }
}

pub(crate) fn export(
    s: &Session,
    weights: Weights,
    recipe: Recipe,
    dest: ExportFile<'_>,
    status: &dyn Fn(String),
) -> Result<Event> {
    let t = Instant::now();
    let strips = dest.strips || recipe.sheet_needs_strips();
    if strips {
        recipe.validate_for_strips()?;
    } else {
        recipe.validate()?;
    }
    status(if s.is_mono() { "placing".into() } else { "mixing".into() });
    let mixed = mixed_plane(s, &weights)?;
    let plane = picture_plane(s, &mixed);
    let params = PrintParams { recipe, distortion: s.negative.info.distortion.clone(), ..Default::default() };
    // The mask (a full f64 plane) is only read by the sharpening step.
    let mask = if params.sharpens() { Some(s.mask_plane()?) } else { None };
    let mut info = s.negative.info.clone();
    info.weights = weights;
    info.weights_raw = weights.balanced_to_raw(s.wb());
    let src = PrintSource {
        plane,
        mask: mask.as_ref(),
        orientation: s.negative.orientation,
        name: s.path.display().to_string(),
        description: serde_json::to_value(&info).ok(),
    };

    // The print: the recipe in one pass against the negative. A sheet
    // that does not fit is the same pass, one strip at a time.
    if strips {
        status("writing in strips".into());
        let info = pr::write_in_strips(&src, &params, dest.path, dest.file)?;
        return Ok(Event::Exported {
            path: dest.path.to_path_buf(),
            width: info.width,
            height: info.height,
            ms: t.elapsed().as_millis(),
        });
    }
    status("rendering".into());
    let out = pr::render_planes(&src, &params);
    status(format!("writing {}", dest.path.display()));
    pr::write_as(&out, dest.path, &params, dest.file)?;
    Ok(Event::Exported {
        path: dest.path.to_path_buf(),
        width: out.info.width,
        height: out.info.height,
        ms: t.elapsed().as_millis(),
    })
}

/// The three-colour plate: three mixes of the separation, each through
/// the same pass as the grey print plus its lamp, into one 16-bit RGB
/// file with the primaries' profile. What `mimizan print` does to a plate
/// file, without the file.
pub(crate) fn export_plate(
    s: &Session,
    weights: Weights,
    plate: &PlateView,
    recipe: Recipe,
    dest: ExportFile<'_>,
    status: &dyn Fn(String),
) -> Result<Event> {
    let t = Instant::now();
    let strips = dest.strips || recipe.sheet_needs_strips();
    if strips {
        recipe.validate_for_strips()?;
    } else {
        recipe.validate()?;
    }
    let Some(sep) = s.separation() else {
        return Err(anyhow::anyhow!("a three-colour plate needs a Bayer separation"));
    };
    status("mixing the three plates".into());
    let planes = mix_plate(sep, &plate.weights);
    let params = PrintParams {
        recipe,
        lamps: plate.lamps,
        distortion: s.negative.info.distortion.clone(),
        ..Default::default()
    };
    let mask = if params.sharpens() { Some(s.mask_plane()?) } else { None };
    let pi = PlateInfo::new(&plate.weights, plate.space, sep.lum.height);
    let mut info = s.negative.info.clone();
    info.weights = weights;
    info.weights_raw = weights.balanced_to_raw(s.wb());
    info.plate = Some(pi.clone());
    let description = serde_json::to_value(&info).ok();
    let [r, g, b] = &planes;
    let sources = [r, g, b].map(|plane| PrintSource {
        plane,
        mask: mask.as_ref(),
        orientation: s.negative.orientation,
        name: s.path.display().to_string(),
        description: description.clone(),
    });
    if strips {
        status("writing the three positives in strips".into());
        let info = pr::write_plate_in_strips(sources, &pi, &params, dest.path, dest.file)?;
        return Ok(Event::Exported {
            path: dest.path.to_path_buf(),
            width: info.width,
            height: info.height,
            ms: t.elapsed().as_millis(),
        });
    }
    status("rendering the three positives".into());
    let out = pr::render_plate(sources, &pi, &params);
    status(format!("writing {}", dest.path.display()));
    pr::write_as(&out, dest.path, &params, dest.file)?;
    Ok(Event::Exported {
        path: dest.path.to_path_buf(),
        width: out.info.width,
        height: out.info.height,
        ms: t.elapsed().as_millis(),
    })
}

/// The linear export. Monochrome process: the mixed negative (the file's
/// own plane on a monochrome sensor) as a linear grey TIFF, the mask
/// beside it. Plate process: the channels plate, white balance undone, as
/// a linear DNG with the camera's matrix. Both framed as `framing` says.
fn export_linear(
    s: &Session,
    weights: Weights,
    plate: bool,
    framing: &Framing,
    path: &Path,
    status: &dyn Fn(String),
) -> Result<Event> {
    use mimizan_core::linear::{write_dng, write_negative, DngMeta};
    let t = Instant::now();
    let mut info = s.negative.info.clone();
    info.weights = weights;
    info.weights_raw = weights.balanced_to_raw(s.wb());
    let written = if plate {
        let Some(sep) = s.separation() else {
            return Err(anyhow::anyhow!("a linear DNG needs a Bayer separation"));
        };
        status("mixing the three channels".into());
        let channels = PlateWeights::channels();
        let planes = mix_plate(sep, &channels);
        info.plate = Some(PlateInfo::new(&channels, PlateSpace::default(), sep.lum.height));
        // The DNG's samples are the channels with the balance undone, to
        // the sensor's white: no range.
        info.range = 1.0;
        let desc = serde_json::to_string(&info)?;
        let meta = DngMeta::of(&s.frame, s.wb(), &desc)
            .context("the file carries no colour matrix, so no DNG can name the camera's colour")?;
        status(format!("writing {}", path.display()));
        let [r, g, b] = &planes;
        write_dng(path, [r, g, b], framing, &meta)?
    } else {
        status(if s.is_mono() { "framing".into() } else { "mixing".into() });
        let mixed = mixed_plane(s, &weights)?;
        let plane = picture_plane(s, &mixed);
        let mask = s.mask_plane()?;
        // The range of the plane that is written: another mix than the
        // development's has another.
        info.range = mimizan_core::pipeline::scene_range(plane);
        let desc = serde_json::to_string(&info)?;
        status(format!("writing {}", path.display()));
        write_negative(path, plane, Some(&mask), framing, info.range, &desc)?
    };
    Ok(Event::Exported {
        path: path.to_path_buf(),
        width: written.width,
        height: written.height,
        ms: t.elapsed().as_millis(),
    })
}

pub struct PreviewRequest {
    pub gpu: bool,
    pub session: Arc<Session>,
    pub view: ViewParams,
    /// Window the zoomed view needs, if any. Without `inspect` the
    /// coordinates are negative pixels and `step` may skip to the screen
    /// grid. With `inspect` they are pixels of the fitted print, step 1.
    pub detail: Option<DetailAsk>,
    /// Set when a centimetre size makes 100% a window of the fitted print.
    pub inspect: Option<Recipe>,
    pub generation: u64,
}

pub struct PreviewResult {
    pub backend: Option<String>,
    pub generation: u64,
    /// The session whose pixels these are.
    pub session: u64,
    /// New whole-image preview, when the view changed.
    pub image: Option<PreviewImage>,
    /// New 1:1 window, when one was requested and changed.
    pub detail: Option<DetailImage>,
    /// Full-resolution histograms of this request, sent after the picture.
    pub histograms: Option<PreviewHistograms>,
    pub ms: u128,
    /// Set when this request failed. The picture stays as it was.
    pub failed: Option<String>,
}

impl PreviewResult {
    fn failed(generation: u64, session: u64, ms: u128, message: String) -> Self {
        Self {
            backend: None,
            generation,
            session,
            image: None,
            detail: None,
            histograms: None,
            ms,
            failed: Some(message),
        }
    }
}

/// A forget carries nothing. The request is moved once along the channel
/// and is not boxed: a box on every preview would allocate for a slider.
#[allow(clippy::large_enum_variant)]
enum PreviewMsg {
    Request(PreviewRequest),
    /// The session was let go. What the thread kept of it is dropped.
    Forget,
    /// An explicit user toggle also resets a failed GPU probe.
    ResetBackend,
}

pub struct Preview {
    worker: Worker<PreviewMsg, PreviewResult>,
    /// The newest generation asked for. The worker reads it between its
    /// stages and drops what no one wants any more.
    latest: Arc<AtomicU64>,
}

impl Preview {
    pub fn spawn(ctx: egui::Context) -> Self {
        let latest = Arc::new(AtomicU64::new(0));
        let channels = start_preview(&ctx, Arc::clone(&latest));
        Self { worker: Worker::new(ctx, channels), latest }
    }

    pub fn request(&mut self, r: PreviewRequest) {
        self.latest.store(r.generation, Ordering::Relaxed);
        self.worker.send(
            PreviewMsg::Request(r),
            |ctx, _| start_preview(ctx, Arc::clone(&self.latest)),
            |msg, message, ready| {
                if let PreviewMsg::Request(r) = msg {
                    ready.push_back(PreviewResult::failed(r.generation, r.session.id, 0, message));
                }
            },
        );
    }

    /// The session was let go. The thread drops what it kept. A picture
    /// it is already painting finishes first. One that has not been
    /// started is not started, and the next picture is taken after that.
    pub fn forget(&mut self) {
        self.worker.send_if_running(PreviewMsg::Forget);
    }

    pub fn reset_backend(&mut self) {
        self.worker.send_if_running(PreviewMsg::ResetBackend);
    }

    /// All finished results since the last poll, oldest first (an image and
    /// a window may arrive as separate results).
    pub fn poll(&mut self) -> Vec<PreviewResult> {
        std::iter::from_fn(|| self.worker.poll().ok()).collect()
    }
}

/// What the preview thread keeps between requests, so an unchanged view
/// costs nothing, a view that changes only the tone pays only the tone,
/// and a pan reuses the overlap of the last detail tile.
#[derive(Default)]
struct PreviewHold {
    gpu: PreviewGpu,
    last: Option<(u64, ViewParams)>,
    last_detail: Option<DetailAsk>,
    last_inspect: Option<Recipe>,
    held: Option<DetailTile>,
    held_print: bool,
    /// The linear picture of the held tile, when it was rendered whole:
    /// the next tone, placing or stroke re-tones it instead of rendering.
    linear: Option<(LinearKey, LinearTile)>,
    /// Settled stroke times of the held linear tile. A slider reads them
    /// and does not ask the lens again.
    detail_mask: Option<DetailMask>,
    /// The last full tone of the sharp window. A stroke being painted
    /// rewrites only the new step of it; the rest is already on screen.
    detail_face: Option<DetailFace>,
    /// The last full tone of the small preview, the same way.
    preview_face: Option<PreviewFace>,
    hists: HistCache,
    tones: ToneHold,
    stages: PreviewStages,
}

/// The toned sharp window a stroke is painted into. The strokes are in
/// the coordinates the tile's field reads.
struct DetailFace {
    ask: DetailAsk,
    place: f64,
    tone: Tone,
    lamps: Option<[f64; 3]>,
    strokes: Vec<Stroke>,
    gray: Vec<u8>,
    rgb: Option<Vec<u8>>,
}

/// Settled stroke times of one linear tile.
type DetailMask = (Vec<Stroke>, DetailAsk, bool, Arc<[MaskRow]>);

/// The toned small preview a stroke is painted into. The strokes are
/// turned with the picture, as the preview's field reads them.
struct PreviewFace {
    session: u64,
    rotation: u8,
    angle: f64,
    crop: Option<CropRect>,
    weights: Weights,
    place: f64,
    tone: Tone,
    lamps: Option<[f64; 3]>,
    plate: Option<PlateWeights>,
    distortion: bool,
    width: usize,
    height: usize,
    strokes: Vec<Stroke>,
    gray: Vec<u8>,
    rgb: Option<Vec<u8>>,
}

/// Everything the linear picture of a detail tile depends on: the picture,
/// the ask, the geometry, the mix, and the print's fit when it is one —
/// not the placing, the tone or the strokes.
#[derive(Clone, PartialEq)]
struct LinearKey {
    session: u64,
    ask: DetailAsk,
    rotation: u8,
    angle: f64,
    crop: Option<CropRect>,
    weights: Weights,
    plate: Option<PlateWeights>,
    /// The lens correction the linear picture was read through.
    distortion: bool,
    /// The print's recipe with what the tone stage reads taken out.
    print: Option<Recipe>,
}

impl LinearKey {
    /// The same mix, geometry and print, on what may be another window
    /// or another spotting of the same file.
    fn same_view(&self, other: &Self) -> bool {
        self.rotation == other.rotation
            && self.angle == other.angle
            && self.crop == other.crop
            && self.weights == other.weights
            && self.plate == other.plate
            && self.distortion == other.distortion
            && self.print == other.print
            && self.ask.step() == other.ask.step()
    }

    /// The same picture, mix and print, on what may be another window.
    fn same_picture(&self, other: &Self) -> bool {
        self.session == other.session && self.same_view(other)
    }

    fn of(req: &PreviewRequest, ask: DetailAsk) -> Self {
        let print = req.inspect.as_ref().map(|r| Recipe {
            place: 0.0,
            curve: Tone::default(),
            burns: Vec::new(),
            ..r.clone()
        });
        Self {
            session: req.session.id,
            ask,
            rotation: req.view.rotation,
            angle: req.view.angle,
            crop: req.view.crop,
            weights: req.view.weights,
            plate: req.view.plate.map(|p| p.weights),
            distortion: req.view.distortion,
            print,
        }
    }
}

/// What has arrived for the preview thread, in order.
///
/// A forget drops what the thread kept, and a picture that has not been
/// started is not started: it is the session being let go, and painting
/// it would hold those planes while the next development allocates. A
/// picture already being painted is not in this queue, so it finishes and
/// the forget applies to what that paint kept. A picture asked for after
/// the forget is taken once the hold is empty.
///
/// A zoom asks for a new window, and the first stroke may already be
/// waiting. The window is painted first, on the stroke's generation, so
/// the stroke then reads the held picture.
fn deliver_preview(
    hold: &mut PreviewHold,
    first: PreviewMsg,
    more: &Receiver<PreviewMsg>,
    mut paint: impl FnMut(&mut PreviewHold, PreviewRequest),
) {
    let mut pending: Option<PreviewRequest> = None;
    let mut window_first: Option<PreviewRequest> = None;
    let mut incoming = Some(first);
    while let Some(msg) = incoming.take().or_else(|| more.try_recv().ok()) {
        match msg {
            PreviewMsg::Request(r) => {
                if let Some(prev) = pending.take() {
                    if !prev.view.burn_live && r.view.burn_live && prev.detail.is_some() {
                        window_first = Some(PreviewRequest {
                            gpu: r.gpu,
                            session: Arc::clone(&r.session),
                            view: ViewParams { burn_live: false, burns: prev.view.burns, ..r.view.clone() },
                            detail: r.detail,
                            inspect: r.inspect.clone(),
                            generation: r.generation,
                        });
                    }
                }
                pending = Some(r);
            }
            PreviewMsg::Forget => {
                pending = None;
                window_first = None;
                *hold = PreviewHold { gpu: hold.gpu.forget_image(), ..Default::default() };
            }
            PreviewMsg::ResetBackend => {
                pending = None;
                window_first = None;
                *hold = PreviewHold::default();
            }
        }
    }
    if let Some(req) = window_first {
        paint(hold, req);
    }
    if let Some(req) = pending {
        paint(hold, req);
    }
}

fn start_preview(
    ctx: &egui::Context,
    latest: Arc<AtomicU64>,
) -> std::io::Result<Channels<PreviewMsg, PreviewResult>> {
    let (tx, reqs) = channel::<PreviewMsg>();
    let (results, rx) = channel::<PreviewResult>();
    let window = ctx.clone();
    background("mimizan-preview", ctx, move || {
        let mut hold = PreviewHold::default();
        while let Ok(first) = reqs.recv() {
            let send = |r: PreviewResult| {
                let _ = results.send(r);
                window.request_repaint();
            };
            deliver_preview(&mut hold, first, &reqs, |hold, req| {
                let generation = req.generation;
                let session = req.session.id;
                let started = Instant::now();
                let stale = || latest.load(Ordering::Relaxed) != generation;
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    paint_preview(hold, req, &stale, &send)
                }));
                if let Err(payload) = outcome {
                    // The hold may be half updated. Drop it and start clean.
                    *hold = PreviewHold::default();
                    send(PreviewResult::failed(
                        generation,
                        session,
                        started.elapsed().as_millis(),
                        format!("stopped: {}", panic_message(&payload)),
                    ));
                }
            });
        }
    })?;
    Ok((tx, rx))
}

/// The held linear window is this request's picture when the mix, the
/// geometry and the clipped grid stand. The request may still name the
/// unclipped ask; the renderer already cut that to the picture.
fn held_linear_window(
    linear: &Option<(LinearKey, LinearTile)>,
    req: &PreviewRequest,
    ask: DetailAsk,
    key: &LinearKey,
) -> bool {
    let Some((held, lin)) = linear.as_ref() else {
        return false;
    };
    if !held.same_picture(key) {
        return false;
    }
    match clipped_window(&req.session, &req.view, req.inspect.as_ref(), ask) {
        Some(clipped) => lin.ask == clipped,
        None => held == key,
    }
}

/// A spot changes the session id and a few sensor windows. The held
/// linear picture of the same clipped grid is read again only there.
fn adopt_spots(
    linear: &mut Option<(LinearKey, LinearTile)>,
    gpu: &mut PreviewGpu,
    face: &mut Option<DetailFace>,
    mask: &mut Option<DetailMask>,
    req: &PreviewRequest,
    ask: DetailAsk,
    key: &LinearKey,
) {
    let patched = {
        let Some((old_key, lin)) = linear.as_mut() else {
            return;
        };
        if old_key.session == req.session.id || !old_key.same_view(key) {
            return;
        }
        match clipped_window(&req.session, &req.view, req.inspect.as_ref(), ask) {
            None => None,
            Some(clipped) if lin.ask != clipped => return,
            Some(_) => Some(patch_linear_spots(
                lin,
                &req.session,
                &req.view,
                req.inspect.as_ref(),
                req.session.spots.touch(),
            )),
        }
    };
    match patched {
        Some(true) => {
            if let Some((old_key, _)) = linear.as_mut() {
                old_key.session = req.session.id;
            }
            gpu.invalidate_tile();
            *face = None;
            *mask = None;
        }
        Some(false) | None => *linear = None,
    }
}

/// The held window's samples may be reused only while they sit on the same
/// grid as the ask: the same exposure, the same kind of pixels (print or
/// file), and the same print. A new border, size, dpi or kernel refits the
/// picture, so the print's pixels move under the window; pieced together
/// with fresh strips, the old ones showed two pictures at two scales until
/// the view changed.
fn held_tile_stale(view_changed: bool, print_kind_changed: bool, inspect_changed: bool) -> bool {
    view_changed || print_kind_changed || inspect_changed
}

/// What a stroke being painted did to a picture already on screen.
enum Live {
    /// The new strokes miss this plane.
    Stand,
    /// These bytes replace one rectangle of it.
    Patch(Box<PreviewImage>),
    /// Tone the whole plane.
    Full,
}

enum DetailDraw {
    Stand,
    Patch(DetailImage),
    Whole,
}

/// The small preview, rewritten over the new step when the face is still
/// the picture on screen. The face keeps the strokes either way, so the
/// next step is only its own box.
fn live_preview(
    gpu: &mut PreviewGpu,
    face: &mut Option<PreviewFace>,
    stages: &mut PreviewStages,
    req: &PreviewRequest,
    table: &ToneTable,
) -> Live {
    let Some(face) = face.as_mut() else {
        return Live::Full;
    };
    let v = &req.view;
    let colour = v.plate.filter(|_| !req.session.is_mono());
    let same = face.session == req.session.id
        && face.rotation == v.rotation
        && face.angle == v.angle
        && face.crop == v.crop
        && face.weights == v.weights
        && face.place == v.place
        && face.tone == v.tone
        && face.lamps == colour.map(|p| p.lamps)
        && face.plate == colour.map(|p| p.weights)
        && face.distortion == v.distortion
        && face.gray.len() == face.width.saturating_mul(face.height);
    if !same {
        return Live::Full;
    }
    let now = mimizan_core::burn::turned(&v.burns, v.rotation);
    match preview_repaint(stages, &req.session, v, &face.strokes, &now, face.width, face.height) {
        Repaint::Whole => Live::Full,
        Repaint::Stand => {
            face.strokes = now;
            Live::Stand
        }
        Repaint::Rect(rect) => {
            if colour.is_some() && face.rgb.is_none() {
                return Live::Full;
            }
            if let Some(image) = gpu.preview(stages, &req.session, v, table, Some(rect)) {
                // The face's CPU scratch rectangle is overwritten in full
                // before it is ever extracted, including after fallback.
                face.strokes = now;
                return Live::Patch(Box::new(image));
            }
            let painted = {
                let PreviewFace { gray, rgb, .. } = &mut *face;
                let rgb = rgb.as_deref_mut().filter(|_| colour.is_some());
                paint_preview_rect(stages, &req.session, v, table, gray, rgb, rect)
            };
            if !painted {
                return Live::Full;
            }
            let gray = extract_rect(&face.gray, face.width, rect, 1);
            let rgb = face.rgb.as_ref().map(|c| extract_rect(c, face.width, rect, 3));
            face.strokes = now;
            Live::Patch(Box::new(PreviewImage {
                width: face.width,
                height: face.height,
                rotation: v.rotation,
                gray,
                rgb,
                hist_rgb: None,
                patch: Some(rect),
            }))
        }
    }
}

fn remember_preview(face: &mut Option<PreviewFace>, req: &PreviewRequest, image: &PreviewImage) {
    if image.patch.is_some()
        || image.width == 0
        || image.gray.len() != image.width.saturating_mul(image.height)
    {
        return;
    }
    let v = &req.view;
    let colour = v.plate.filter(|_| !req.session.is_mono());
    *face = Some(PreviewFace {
        session: req.session.id,
        rotation: v.rotation,
        angle: v.angle,
        crop: v.crop,
        weights: v.weights,
        place: v.place,
        tone: v.tone.clone(),
        lamps: colour.map(|p| p.lamps),
        plate: colour.map(|p| p.weights),
        distortion: v.distortion,
        width: image.width,
        height: image.height,
        strokes: mimizan_core::burn::turned(&v.burns, v.rotation),
        gray: image.gray.clone(),
        rgb: image.rgb.clone(),
    });
}

/// The sharp window, rewritten over the new step. `lin` is the linear
/// tile the face was toned from.
fn live_detail(
    gpu: &mut PreviewGpu,
    face: &mut Option<DetailFace>,
    lin: &LinearTile,
    view: &ViewParams,
    recipe: Option<&Recipe>,
    table: &ToneTable,
) -> DetailDraw {
    let Some(face) = face.as_mut() else {
        return DetailDraw::Whole;
    };
    let lamps = view.plate.map(|p| p.lamps);
    let want_rgb = lin.rgb.is_some() && view.plate.is_some();
    let same = face.ask == lin.ask
        && face.place == view.place
        && face.tone == view.tone
        && face.lamps == lamps
        && face.gray.len() == lin.gray.width.saturating_mul(lin.gray.height)
        && face.rgb.is_some() == want_rgb;
    if !same {
        return DetailDraw::Whole;
    }
    let now = field_strokes(lin, view, recipe);
    match detail_repaint(lin, view, recipe, &face.strokes, &now) {
        Repaint::Whole => DetailDraw::Whole,
        Repaint::Stand => {
            face.strokes = now;
            DetailDraw::Stand
        }
        Repaint::Rect(rect) => {
            if let Some(image) = gpu.tile(lin, view, recipe, table, Some(rect)) {
                face.strokes = now;
                return DetailDraw::Patch(image);
            }
            {
                let DetailFace { gray, rgb, .. } = &mut *face;
                tone_rect(lin, view, recipe, table, gray, rgb.as_deref_mut(), rect);
            }
            let gray = extract_rect(&face.gray, lin.gray.width, rect, 1);
            let rgb = face.rgb.as_ref().map(|c| extract_rect(c, lin.gray.width, rect, 3));
            face.strokes = now;
            DetailDraw::Patch(DetailImage { ask: lin.ask, gray, rgb, patch: Some(rect) })
        }
    }
}

/// The settled times of `lin`, reused while the strokes, the ask and the
/// correction stand. A live stroke reads the field itself.
fn ensure_detail_mask(
    slot: &mut Option<DetailMask>,
    lin: &LinearTile,
    view: &ViewParams,
    recipe: Option<&Recipe>,
) -> Option<Arc<[MaskRow]>> {
    if view.burn_live {
        *slot = None;
        return None;
    }
    let strokes = field_strokes(lin, view, recipe);
    if let Some((kept, ask, distortion, rows)) = slot.as_ref() {
        if *kept == strokes && *ask == lin.ask && *distortion == view.distortion {
            return Some(Arc::clone(rows));
        }
    }
    let rows = tile_mask(lin, view, recipe)?;
    *slot = Some((strokes, lin.ask, view.distortion, Arc::clone(&rows)));
    Some(rows)
}

fn remember_detail(
    face: &mut Option<DetailFace>,
    lin: &LinearTile,
    view: &ViewParams,
    recipe: Option<&Recipe>,
    image: &DetailImage,
) {
    if image.patch.is_some() || image.gray.len() != lin.gray.width.saturating_mul(lin.gray.height) {
        *face = None;
        return;
    }
    *face = Some(DetailFace {
        ask: lin.ask,
        place: view.place,
        tone: view.tone.clone(),
        lamps: view.plate.map(|p| p.lamps),
        strokes: field_strokes(lin, view, recipe),
        gray: image.gray.clone(),
        rgb: image.rgb.clone(),
    });
}

/// One request: the whole picture first, sent as soon as it is done, then
/// the detail window, unless a newer request has arrived meanwhile
/// (`stale`), which will ask for its own.
fn paint_preview(
    hold: &mut PreviewHold,
    req: PreviewRequest,
    stale: &dyn Fn() -> bool,
    send: &dyn Fn(PreviewResult),
) {
    let t = Instant::now();
    let key = (req.session.id, req.view.clone());
    let switched = hold.gpu.enable(req.gpu);
    if switched {
        hold.preview_face = None;
        hold.detail_face = None;
    }
    let view_changed = switched || hold.last.as_ref() != Some(&key);
    // The held window is the previous exposure. Drop it even when this
    // frame shows no sharp window, or the next zoom would reuse those pixels.
    if view_changed {
        hold.held = None;
    }
    let table = hold.tones.get(&req.view.tone, req.view.screen(&req.session));
    // Under a stroke being painted with a sharp window up, the window
    // covers what is seen: the small picture waits for the release (the
    // view differs then, and it is rendered), the window follows the hand.
    let window_covers = req.view.burn_live && req.detail.is_some();
    if view_changed && !window_covers {
        let drawn = live_preview(&mut hold.gpu, &mut hold.preview_face, &mut hold.stages, &req, table);
        // The picture outside a new step already shows it. An off-tile
        // step changes nothing on this plane, and the next one is only
        // its own box because the strokes were stored.
        let image = match drawn {
            Live::Stand => None,
            Live::Patch(image) => Some(*image),
            Live::Full => {
                let image = hold
                    .gpu
                    .preview(&mut hold.stages, &req.session, &req.view, table, None)
                    .unwrap_or_else(|| render_preview(&req.session, &req.view, &mut hold.stages, table));
                remember_preview(&mut hold.preview_face, &req, &image);
                Some(image)
            }
        };
        if let Some(image) = image {
            send(PreviewResult {
                backend: hold.gpu.status(),
                generation: req.generation,
                session: req.session.id,
                image: Some(image),
                detail: None,
                histograms: None,
                ms: t.elapsed().as_millis(),
                failed: None,
            });
        }
        hold.last = Some(key.clone());
        // The count walks the whole negative. It follows the picture. A
        // stroke being painted does not take it: the last count stays, and
        // the release asks for the picture again.
        if !req.view.burn_live && !stale() {
            let t = Instant::now();
            let (negative, view) = hold.hists.histograms(&req.session, &req.view, table);
            send(PreviewResult {
                backend: None,
                generation: req.generation,
                session: req.session.id,
                image: None,
                detail: None,
                histograms: Some(PreviewHistograms { view, negative }),
                ms: t.elapsed().as_millis(),
                failed: None,
            });
        }
    }
    let Some(ask) = req.detail else {
        // No window asked for: what was held answers nothing now, so the
        // next ask renders. A print that changed here is written down as
        // the last one, and the next ask would find it unchanged: the
        // window held from the print before goes now.
        hold.last_detail = None;
        if hold.last_inspect != req.inspect {
            hold.held = None;
        }
        hold.last_inspect = req.inspect;
        return;
    };
    let detail_due = view_changed || hold.last_detail != req.detail || hold.last_inspect != req.inspect;
    if !detail_due {
        return;
    }
    if stale() {
        // A newer request will ask for its own window; this one's is not
        // rendered, and must not count as held.
        hold.last_detail = None;
        return;
    }
    let t = Instant::now();
    let print = req.inspect.is_some();
    if held_tile_stale(view_changed, print != hold.held_print, hold.last_inspect != req.inspect) {
        hold.held = None;
    }
    hold.held_print = print;
    let linear_key = LinearKey::of(&req, ask);
    adopt_spots(
        &mut hold.linear,
        &mut hold.gpu,
        &mut hold.detail_face,
        &mut hold.detail_mask,
        &req,
        ask,
        &linear_key,
    );
    let same_linear = held_linear_window(&hold.linear, &req, ask, &linear_key);
    let tile = if same_linear {
        // Only the tone, the placing or the strokes changed: re-tone the
        // held linear picture. A stroke being painted rewrites the new
        // step of the face already on screen.
        let drawn = {
            let (_, lin) = hold.linear.as_ref().unwrap();
            live_detail(&mut hold.gpu, &mut hold.detail_face, lin, &req.view, req.inspect.as_ref(), table)
        };
        match drawn {
            DetailDraw::Stand => {
                hold.last_detail = req.detail;
                hold.last_inspect = req.inspect;
                if window_covers {
                    hold.last = Some(key);
                }
                return;
            }
            DetailDraw::Patch(image) => {
                hold.last_detail = req.detail;
                hold.last_inspect = req.inspect;
                if window_covers {
                    hold.last = Some(key);
                }
                send(PreviewResult {
                    backend: hold.gpu.status(),
                    generation: req.generation,
                    session: req.session.id,
                    image: None,
                    detail: Some(image),
                    histograms: None,
                    ms: t.elapsed().as_millis(),
                    failed: None,
                });
                return;
            }
            DetailDraw::Whole => {
                let mask = {
                    let (_, lin) = hold.linear.as_ref().unwrap();
                    ensure_detail_mask(&mut hold.detail_mask, lin, &req.view, req.inspect.as_ref())
                };
                let (_, lin) = hold.linear.as_ref().unwrap();
                let d =
                    hold.gpu.tile(lin, &req.view, req.inspect.as_ref(), table, None).unwrap_or_else(|| {
                        tone_tile_masked(lin, &req.view, req.inspect.as_ref(), table, mask.as_deref())
                    });
                remember_detail(&mut hold.detail_face, lin, &req.view, req.inspect.as_ref(), &d);
                DetailTile { ask: d.ask, gray: d.gray, rgb: d.rgb }
            }
        }
    } else {
        hold.gpu.invalidate_tile();
        hold.detail_face = None;
        hold.detail_mask = None;
        // A pan keeps the linear picture of the overlap, so the next
        // stroke reads that picture instead of warping the window again.
        let previous = hold.linear.take();
        let mut linear: Option<LinearTile> = None;
        let tile = if let Some(recipe) = &req.inspect {
            let recipe = recipe.clone();
            cover_detail(hold.held.as_ref(), ask, |sub| {
                let rect = DetailRect { x: sub.x, y: sub.y, w: sub.w, h: sub.h };
                let lin = render_print_linear(&req.session, &req.view, &recipe, rect)?;
                let mask = tile_mask(&lin, &req.view, Some(&recipe));
                let d = if sub == ask {
                    hold.gpu.tile(&lin, &req.view, Some(&recipe), table, None)
                } else {
                    None
                }
                .unwrap_or_else(|| tone_tile_masked(&lin, &req.view, Some(&recipe), table, mask.as_deref()));
                if sub == ask {
                    linear = Some(lin);
                }
                Some(d)
            })
        } else {
            cover_detail(hold.held.as_ref(), ask, |sub| {
                let lin = render_detail_linear(&req.session, &req.view, sub)?;
                let mask = tile_mask(&lin, &req.view, None);
                let d = if sub == ask { hold.gpu.tile(&lin, &req.view, None, table, None) } else { None }
                    .unwrap_or_else(|| tone_tile_masked(&lin, &req.view, None, table, mask.as_deref()));
                if sub == ask {
                    linear = Some(lin);
                }
                Some(d)
            })
        };
        if linear.is_none() {
            if let Some((old_key, old)) = previous.as_ref() {
                if old_key.same_picture(&linear_key) {
                    if let Some(recipe) = &req.inspect {
                        let rect = DetailRect { x: ask.x, y: ask.y, w: ask.w, h: ask.h };
                        if let Some(map) = print_linear_map(&req.session, &req.view, recipe, rect) {
                            linear = stitch_linear(old, map.ask, map, |sub| {
                                let rect = DetailRect { x: sub.x, y: sub.y, w: sub.w, h: sub.h };
                                render_print_linear(&req.session, &req.view, recipe, rect)
                            });
                        }
                    } else if let Some(map) = detail_linear_map(&req.session, &req.view, ask) {
                        linear = stitch_linear(old, map.ask, map, |sub| {
                            render_detail_linear(&req.session, &req.view, sub)
                        });
                    }
                }
            }
        }
        if linear.is_none() {
            linear = if let Some(recipe) = &req.inspect {
                let rect = DetailRect { x: ask.x, y: ask.y, w: ask.w, h: ask.h };
                render_print_linear(&req.session, &req.view, recipe, rect)
            } else {
                render_detail_linear(&req.session, &req.view, ask)
            };
        }
        hold.linear = linear.map(|l| (linear_key, l));
        if let Some((_, lin)) = hold.linear.as_ref() {
            let _ = ensure_detail_mask(&mut hold.detail_mask, lin, &req.view, req.inspect.as_ref());
            let d =
                DetailImage { ask: tile.ask, gray: tile.gray.clone(), rgb: tile.rgb.clone(), patch: None };
            remember_detail(&mut hold.detail_face, lin, &req.view, req.inspect.as_ref(), &d);
        }
        tile
    };
    let image = DetailImage { ask: tile.ask, gray: tile.gray.clone(), rgb: tile.rgb.clone(), patch: None };
    hold.held = Some(tile);
    hold.last_detail = req.detail;
    hold.last_inspect = req.inspect;
    send(PreviewResult {
        backend: hold.gpu.status(),
        generation: req.generation,
        session: req.session.id,
        image: None,
        detail: Some(image),
        histograms: None,
        ms: t.elapsed().as_millis(),
        failed: None,
    });
    // While the sharp window covers the stage the small picture is not
    // rendered, so nothing else records that this view was painted. The
    // next identical frame then does no work.
    if window_covers {
        hold.last = Some(key);
    }
}

/// One 1:1 box of the print. Coalesced like the preview: a slider drag
/// keeps only the newest point and recipe.
pub struct LoupeRequest {
    pub session: Arc<Session>,
    pub weights: Weights,
    /// The box in colour: the three positives with their lamps.
    pub plate: Option<PlateView>,
    pub recipe: Recipe,
    pub orientation: u16,
    pub nx: f64,
    pub ny: f64,
    /// Box side in print pixels. One screen pixel each.
    pub view: usize,
    pub generation: u64,
}

pub struct LoupeResult {
    pub generation: u64,
    pub image: SharpenLoupe,
}

pub struct Loupe {
    worker: Worker<LoupeRequest, LoupeResult>,
}

impl Loupe {
    pub fn spawn(ctx: egui::Context) -> Self {
        let channels = start_loupe(&ctx);
        Self { worker: Worker::new(ctx, channels) }
    }

    pub fn request(&mut self, r: LoupeRequest) {
        self.worker.send(
            r,
            |ctx, _| start_loupe(ctx),
            |r, message, ready| {
                tracing::error!("print box: {message}");
                ready.push_back(LoupeResult { generation: r.generation, image: failed_loupe() });
            },
        );
    }

    /// The newest finished box since the last poll. Older ones are dropped:
    /// a slider drag may have completed several, and only the latest matches
    /// the controls.
    pub fn poll(&mut self) -> Option<LoupeResult> {
        std::iter::from_fn(|| self.worker.poll().ok()).last()
    }
}

fn failed_loupe() -> SharpenLoupe {
    SharpenLoupe { gray: Vec::new(), rgb: None, width: 0, height: 0 }
}

fn start_loupe(ctx: &egui::Context) -> std::io::Result<Channels<LoupeRequest, LoupeResult>> {
    let (tx, reqs) = channel::<LoupeRequest>();
    let (results, rx) = channel::<LoupeResult>();
    let window = ctx.clone();
    background("mimizan-loupe", ctx, move || {
        while let Ok(mut req) = reqs.recv() {
            while let Ok(newer) = reqs.try_recv() {
                req = newer;
            }
            let generation = req.generation;
            // A panic used to kill this thread. The box then kept the
            // last texture forever, and every later size, dpi or kernel
            // change looked frozen.
            let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render_sharpen_loupe(
                    &req.session,
                    &req.weights,
                    req.plate.as_ref(),
                    &req.recipe,
                    req.orientation,
                    req.nx,
                    req.ny,
                    req.view,
                )
            }));
            let image = match rendered {
                Ok(image) => image,
                Err(payload) => {
                    tracing::error!("loupe render failed: {}", panic_message(&payload));
                    failed_loupe()
                }
            };
            if results.send(LoupeResult { generation, image }).is_err() {
                break;
            }
            window.request_repaint();
        }
    })?;
    Ok((tx, rx))
}

/// The spots the open picture is to have, for the `Spotter` thread.
pub struct SpotRequest {
    pub session: Arc<Session>,
    pub spots: Vec<Spot>,
}

/// What takes a session's negative to `spots`, worked out beside the
/// view. The view lays it on the planes (`Session::lay_spots`).
pub struct SpotPlan {
    /// `Session::id` of the negative it was worked out on. It fits no other.
    pub session: u64,
    pub spots: Vec<Spot>,
    /// The change, or why there is none; the text is for the log.
    pub change: std::result::Result<mimizan_core::spot::Change, String>,
    pub ms: u128,
}

/// State of the `Spotter` as seen from the app.
pub enum SpotPoll {
    Waiting,
    Ready(SpotPlan),
    /// The thread ended without answering. The next request starts it again.
    Lost,
}

/// The thread that takes spots off: it reads the film around each spot
/// and finds what closes it, which takes a moment for one and seconds
/// for the hundreds a recipe may bring. One request at a time: the next
/// is worked out on the negative the last one left.
pub struct Spotter {
    worker: Worker<SpotRequest, SpotPlan>,
}

impl Spotter {
    pub fn spawn(ctx: egui::Context) -> Self {
        let channels = start_spotter(&ctx);
        Self { worker: Worker::new(ctx, channels) }
    }

    pub fn request(&mut self, r: SpotRequest) {
        self.worker.send(
            r,
            |ctx, _| start_spotter(ctx),
            |r, message, ready| {
                ready.push_back(SpotPlan {
                    session: r.session.id,
                    spots: r.spots,
                    change: Err(message),
                    ms: 0,
                });
            },
        );
    }

    pub fn poll(&mut self) -> SpotPoll {
        match self.worker.poll() {
            Ok(plan) => SpotPoll::Ready(plan),
            Err(TryRecvError::Empty) => SpotPoll::Waiting,
            Err(TryRecvError::Disconnected) => SpotPoll::Lost,
        }
    }
}

fn start_spotter(ctx: &egui::Context) -> std::io::Result<Channels<SpotRequest, SpotPlan>> {
    let (tx, reqs) = channel::<SpotRequest>();
    let (results, rx) = channel::<SpotPlan>();
    let window = ctx.clone();
    background("mimizan-spot", ctx, move || {
        while let Ok(SpotRequest { session, spots }) = reqs.recv() {
            let t = Instant::now();
            let id = session.id;
            let outcome =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| session.spot_change(&spots)));
            // The view lays the change on the planes, and can only
            // when nothing else holds them: let go before it hears.
            drop(session);
            let change = match outcome {
                Ok(Ok(change)) => Ok(change),
                Ok(Err(e)) => Err(e.to_string()),
                Err(payload) => Err(format!("stopped: {}", panic_message(&payload))),
            };
            let plan = SpotPlan { session: id, spots, change, ms: t.elapsed().as_millis() };
            if results.send(plan).is_err() {
                break;
            }
            window.request_repaint();
        }
    })?;
    Ok((tx, rx))
}

/// The text of a caught panic, for the log and the status line.
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

#[cfg(test)]
pub(crate) use tests::grey_session;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{next_session_id, preview_planes, RawHistogram};
    use mimizan_core::cfa::BayerPhase;
    use mimizan_core::decode::{RawData, RawFrame, Rect, SensorKind};
    use mimizan_core::pipeline::NegativeParams;
    use mimizan_core::plate::{PlateSpace, PlateWeights};

    /// The bridge file: 7.2 GB to write the DNG, 6.2 GB free. The free
    /// memory refuses it; the swap holds it, and the file is begun. With
    /// no swap it is refused. A page file that grows holds any file.
    #[test]
    fn a_file_starts_when_the_swap_holds_the_rest() {
        let need = 7_200_000_000;
        let short = Room { free: 6_200_000_000, swap: 14_000_000_000 };
        assert!(!memory_fits(need, short.free));
        assert!(short.holds(need) && short.on_swap(need));
        let none = Room { free: 6_200_000_000, swap: 0 };
        assert!(!none.holds(need));
        let grows = Room { free: 3_000_000_000, swap: u64::MAX };
        assert!(grows.holds(need) && grows.on_swap(need));
        assert!(Room { free: 0, swap: 0 }.holds(need));
        let easy = Room { free: 20_000_000_000, swap: 0 };
        assert!(easy.holds(need) && !easy.on_swap(need));
        // Inside the free memory, outside the headroom: begun, and not
        // called a swap, because the peak itself fits.
        let close = Room { free: 6_000_000_000, swap: 0 };
        assert!(close.holds(5_000_000_000) && !close.on_swap(5_000_000_000));
    }

    /// A wider border refits the print: the held window's samples no longer
    /// sit on the picture's grid, and must not be pieced into the new one.
    #[test]
    fn a_new_print_drops_the_held_window() {
        assert!(held_tile_stale(false, false, true));
        assert!(held_tile_stale(true, false, false));
        assert!(held_tile_stale(false, true, false));
        // A pan of the same print reuses what is rendered.
        assert!(!held_tile_stale(false, false, false));
    }

    /// Asked to stop, the measurement returns before the mix and has no
    /// result. Left running, the small negative still has one.
    #[test]
    fn a_measurement_asked_to_end_returns_without_a_result() {
        let session = grey_session();
        let weights = Weights::default();
        let stop = AtomicBool::new(true);
        let ended = measure_peak(&session, &weights, Recipe::on_paper(), 1, &stop).unwrap();
        assert!(ended.is_none());
        let stop = AtomicBool::new(false);
        let ran = measure_peak(&session, &weights, Recipe::on_paper(), 1, &stop).unwrap();
        assert!(ran.is_some());
    }

    /// A small Bayer session of a grey ramp, top to bottom.
    pub(crate) fn grey_session() -> Session {
        let (w, h) = (40usize, 24usize);
        let raw: Vec<u16> =
            (0..w * h).map(|i| (150.0 + 700.0 * ((i / w) as f64 / h as f64)) as u16).collect();
        let frame = RawFrame {
            make: "Test".into(),
            model: "Bayer".into(),
            clean_make: String::new(),
            clean_model: String::new(),
            width: w,
            height: h,
            bits: 10,
            kind: SensorKind::Bayer(BayerPhase::RGGB),
            black_tile: [0.0; 4],
            white_rgb: [1000.0; 3],
            crop: Rect { x: 0, y: 0, w, h },
            orientation: 1,
            xyz_to_cam: None,
            illuminant: None,
            wb_as_shot: Some([1.0, 1.0, 1.0]),
            exposure: Default::default(),
            data: RawData::Integer(raw),
        };
        let params = NegativeParams { keep_separation: true, ..NegativeParams::default() };
        let negative = pipeline::negative_from_frame(&frame, &params, 0).unwrap();
        let preview = preview_planes(&negative).unwrap();
        let raw_hist = RawHistogram::of_frame(&frame);
        let (negative, width, height) = kept_negative(negative);
        Session {
            id: next_session_id(),
            path: "grey.nef".into(),
            frame: Arc::new(frame),
            negative,
            width,
            height,
            camera_file: None,
            camera_file_path: None,
            develop: Develop::default(),
            preview,
            raw_hist,
            note: None,
            from_amaze: false,
            from_rcd: false,
            from_lmmse: false,
            from_dcb: false,
            from_dht: false,
            spots: Default::default(),
        }
    }

    /// The 1:1 window of a print is asked for, the view goes back to the
    /// fit while the print gets another dpi, and the window is asked for
    /// again. The window held from the first print is on another grid:
    /// what comes back is the new print, as if nothing had been held.
    #[test]
    fn a_print_changed_while_no_window_is_up_drops_the_held_one() {
        let session = Arc::new(grey_session());
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let print = |dpi: f64| Recipe {
            size: Some(pr::PrintSize::parse("8x4.8cm").unwrap()),
            dpi,
            ..Recipe::on_paper()
        };
        let ask = DetailAsk { x: 8, y: 8, w: 48, h: 32, step: 1 };
        let window = |hold: &mut PreviewHold, detail: Option<DetailAsk>, dpi: f64, generation: u64| {
            let sent = std::cell::RefCell::new(Vec::new());
            let req = PreviewRequest {
                gpu: false,
                session: Arc::clone(&session),
                view: view.clone(),
                detail,
                inspect: Some(print(dpi)),
                generation,
            };
            paint_preview(hold, req, &|| false, &|r| sent.borrow_mut().push(r));
            sent.into_inner().into_iter().find_map(|r| r.detail).map(|d| d.gray)
        };

        let mut hold = PreviewHold::default();
        let first = window(&mut hold, Some(ask), 100.0, 1).expect("the first window");
        assert!(window(&mut hold, None, 200.0, 2).is_none());
        let again = window(&mut hold, Some(ask), 200.0, 3).expect("the window of the new print");

        let fresh = window(&mut PreviewHold::default(), Some(ask), 200.0, 1).expect("a fresh window");
        assert_ne!(first, fresh, "the two prints differ under the window");
        assert_eq!(again, fresh);

        // The same print asked for again is still served from what is held.
        assert!(window(&mut hold, None, 200.0, 4).is_none());
        assert!(hold.held.is_some());
    }

    fn export_job(session: &Arc<Session>, path: PathBuf) -> Job {
        Job::Export {
            session: Arc::clone(session),
            weights: Weights::default(),
            plate: None,
            recipe: Recipe::on_paper(),
            file: FileOptions::default(),
            strips: false,
            path,
        }
    }

    #[test]
    fn a_refused_start_finishes_each_export_and_releases_its_session() {
        let session = Arc::new(grey_session());
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        REFUSE_SPAWN.set(true);
        let mut heavy = Heavy::spawn(egui::Context::default());
        for file in ["a.tif", "b.tif"] {
            heavy.send(export_job(&session, dir.0.join(file)));
            assert!(!heavy.writing());
            assert_eq!(Arc::strong_count(&session), 1);
        }
        REFUSE_SPAWN.set(false);
        for file in ["a.tif", "b.tif"] {
            assert!(matches!(heavy.poll(), Some(Event::Failed(msg)) if msg.contains(file)));
            assert!(!dir.0.join(file).exists());
        }
        assert!(heavy.poll().is_none());
        assert!(heavy.worker.channels.is_none(), "poll must not restart the worker");
    }

    #[test]
    fn a_lost_queue_keeps_completed_events_and_fails_only_unanswered_jobs() {
        let session = Arc::new(grey_session());
        for poll_first in [false, true] {
            let (tx, jobs) = channel();
            let (events, rx) = channel();
            let worker = Worker::new(egui::Context::default(), Ok((tx, rx)));
            let mut heavy = Heavy { worker, pending: 0, writing: Writing::default() };
            heavy.send(export_job(&session, "a.tif".into()));
            heavy.send(export_job(&session, "b.tif".into()));
            events.send(Event::Status("writing".into())).unwrap();
            events.send(Event::Exported { path: "a.tif".into(), width: 1, height: 1, ms: 1 }).unwrap();
            drop(jobs);
            drop(events);
            if poll_first {
                assert!(matches!(heavy.poll(), Some(Event::Status(_))));
                assert!(matches!(heavy.poll(), Some(Event::Exported { .. })));
                assert!(matches!(heavy.poll(), Some(Event::Failed(_))));
            }
            REFUSE_SPAWN.set(true);
            heavy.send(export_job(&session, "c.tif".into()));
            REFUSE_SPAWN.set(false);
            if !poll_first {
                assert!(matches!(heavy.poll(), Some(Event::Status(_))));
                assert!(matches!(heavy.poll(), Some(Event::Exported { .. })));
                assert!(matches!(heavy.poll(), Some(Event::Failed(_))));
            }
            assert!(matches!(heavy.poll(), Some(Event::Failed(msg)) if msg.contains("c.tif")));
            assert!(heavy.poll().is_none());
            assert!(!heavy.writing());
        }
    }

    #[test]
    fn refused_spots_and_measurement_do_not_hold_the_planes_or_retry() {
        let ctx = egui::Context::default();
        let session = Arc::new(grey_session());
        let spots = vec![Spot { adaptive: false, ordered: true, d: 0.01, points: vec![[0.2, 0.4]] }];
        REFUSE_SPAWN.set(true);
        let mut spotter = Spotter::spawn(ctx.clone());
        spotter.request(SpotRequest { session: session.clone(), spots: spots.clone() });
        let peak = PeakMeasure::start(ctx, session.clone(), Weights::default(), Recipe::on_paper(), 1);
        REFUSE_SPAWN.set(false);
        assert_eq!(Arc::strong_count(&session), 1);
        let SpotPoll::Ready(plan) = spotter.poll() else { panic!("missing failed plan") };
        assert_eq!(plan.session, session.id);
        assert_eq!(plan.spots, spots);
        assert!(plan.change.is_err());
        assert!(matches!(spotter.poll(), SpotPoll::Waiting));
        assert!(spotter.worker.channels.is_none());
        assert!(matches!(peak.poll(), PeakPoll::Lost));
    }

    #[test]
    fn dropping_a_measurement_signals_stop_and_rejects_a_late_result() {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let peak = PeakMeasure { rx, stop: stop.clone() };
        assert!(matches!(peak.poll(), PeakPoll::Waiting));
        drop(peak);
        assert!(stop.load(Ordering::Relaxed));
        assert!(tx.send(PeakMeasured { radius: 1., amount: 1., found: true }).is_err());
    }

    #[test]
    fn refused_previews_and_print_boxes_keep_their_generation() {
        let ctx = egui::Context::default();
        let session = Arc::new(grey_session());
        REFUSE_SPAWN.set(true);
        let mut preview = Preview::spawn(ctx.clone());
        let mut loupe = Loupe::spawn(ctx);
        preview.request(PreviewRequest {
            gpu: false,
            session: session.clone(),
            generation: 11,
            detail: None,
            inspect: None,
            view: ViewParams {
                weights: Weights::default(),
                tone: Tone::paper(),
                place: 0.,
                rotation: 0,
                angle: 0.,
                crop: None,
                burns: Vec::new(),
                burn_live: false,
                plate: None,
                distortion: false,
            },
        });
        loupe.request(LoupeRequest {
            session: session.clone(),
            weights: Weights::default(),
            plate: None,
            recipe: Recipe::on_paper(),
            orientation: 1,
            nx: 0.5,
            ny: 0.5,
            view: 32,
            generation: 7,
        });
        REFUSE_SPAWN.set(false);
        assert_eq!(Arc::strong_count(&session), 1);
        let replies = preview.poll();
        assert_eq!(replies.len(), 1);
        assert_eq!((replies[0].generation, replies[0].session), (11, session.id));
        assert!(replies[0].failed.is_some());
        preview.forget();
        assert!(preview.worker.channels.is_none());
        let r = loupe.poll().unwrap();
        assert_eq!((r.generation, r.image.width, r.image.height), (7, 0, 0));
        assert!(loupe.poll().is_none());
        assert!(loupe.worker.channels.is_none());
    }

    /// The white balance and the mask belong to the file: the panel still
    /// shows what the file before was developed with, and the next one
    /// must not take that. It opens as the recipe beside it says, or with
    /// the default. Of what the panel had, the bands last chosen alone
    /// go on, to a file that names no development. Only the file the
    /// edit already belongs to, opened again after its picture was lost,
    /// comes back as the panel has it.
    /// The file is the one that is read: a RAW that opens as the DNG
    /// beside it takes that DNG's recipe, not its own.
    #[test]
    fn a_file_opens_with_its_own_development() {
        use mimizan_core::ingest::WhiteBalance;
        use mimizan_core::separate::MaskMode;
        let card = Develop {
            wb: WhiteBalance::Manual([2.2, 1.0, 1.4]),
            mask: MaskMode::Off,
            bands: mimizan_core::dubois::Bands::Default,
            ..Develop::default()
        };
        let gray = Develop { wb: WhiteBalance::GrayWorld, mask: MaskMode::Adaptive, ..Develop::default() };
        let beside = || Some(Recipe { develop: Some(gray), ..Recipe::on_paper() });
        let (raw, dng) = (Path::new("/f/a.nef"), Path::new("/f/a.mimizan.dng"));
        let none = Panel::default();
        assert_eq!(develop_for_open(&none, raw, || None), Develop::default());
        assert_eq!(develop_for_open(&none, raw, beside), gray);
        // An older recipe names none.
        assert_eq!(develop_for_open(&none, raw, || Some(Recipe::on_paper())), Develop::default());
        // The edit's own file: the panel, and the recipe is not read.
        let own = Panel { own: Some((raw.to_path_buf(), card)), ..Panel::default() };
        assert_eq!(develop_for_open(&own, raw, || panic!("not read")), card);
        // Another file, and the RAW opened as its DNG: the file's recipe.
        assert_eq!(develop_for_open(&own, Path::new("/f/b.nef"), beside), gray);
        assert_eq!(develop_for_open(&own, dng, beside), gray);
        assert_eq!(develop_for_open(&own, dng, || None), Develop::default());
        // The bands last chosen go on to a file that names no development,
        // and to no other: not the balance, and not over a recipe's own.
        let kept_choice = Panel { bands: mimizan_core::dubois::Bands::Default, ..own.clone() };
        let kept = Develop { bands: mimizan_core::dubois::Bands::Default, ..Develop::default() };
        assert_eq!(develop_for_open(&kept_choice, Path::new("/f/b.nef"), || None), kept);
        assert_eq!(develop_for_open(&kept_choice, raw, || Some(Recipe::on_paper())), card);
        assert_eq!(develop_for_open(&kept_choice, dng, || Some(Recipe::on_paper())), kept);
        assert_eq!(develop_for_open(&kept_choice, dng, beside), gray);
        // The chroma-noise choice last made goes on the same way.
        let gated_choice = Panel { chroma_noise: true, ..own.clone() };
        let gated = Develop { chroma_noise: true, ..Develop::default() };
        assert_eq!(develop_for_open(&gated_choice, Path::new("/f/b.nef"), || None), gated);
        assert_eq!(develop_for_open(&gated_choice, dng, beside), gray);
        assert_eq!(sidecar_of(dng), Some(PathBuf::from("/f/a.mimizan.recipe.json")));
        // The roll goes on: a file that names no development is the next
        // frame of the film last developed, its clear film read from its
        // own frame. A recipe's development is the file's own, film or
        // none, and the edit's own file comes back as the panel has it.
        use mimizan_core::film::{Film, FilmBase, FilmKind};
        let roll = Panel { film: Some(FilmKind::Colour), ..own.clone() };
        let next = Develop {
            film: Some(Film { kind: FilmKind::Colour, base: FilmBase::Auto }),
            ..Develop::default()
        };
        assert_eq!(develop_for_open(&roll, Path::new("/f/b.nef"), || None), next);
        assert_eq!(develop_for_open(&roll, Path::new("/f/b.nef"), || Some(Recipe::on_paper())), next);
        assert_eq!(develop_for_open(&roll, Path::new("/f/b.nef"), beside), gray);
        assert_eq!(develop_for_open(&roll, raw, || panic!("not read")), card);
        let measured = Develop {
            film: Some(Film { kind: FilmKind::BlackAndWhite, base: FilmBase::Measured([0.3, 0.25, 0.2]) }),
            ..Develop::default()
        };
        let saved = || Some(Recipe { develop: Some(measured), ..Recipe::on_paper() });
        assert_eq!(develop_for_open(&roll, Path::new("/f/b.nef"), saved), measured);
        assert_eq!(develop_for_open(&none, Path::new("/f/b.nef"), saved), measured);
    }

    /// The window waits for an export that is counted. It is counted from
    /// the moment it is sent, and no longer when its queue is gone or the
    /// work on it panicked, or the window could never close.
    #[test]
    fn an_export_is_counted_while_it_is_on_its_way() {
        let session = Arc::new(grey_session());
        // A queue nobody works on: what is sent stays in it.
        let (tx, jobs) = channel::<Queued>();
        let (_events, rx) = channel::<Event>();
        let worker = Worker::new(egui::Context::default(), Ok((tx, rx)));
        let mut heavy = Heavy { worker, pending: 0, writing: Writing::default() };
        assert!(!heavy.writing());
        heavy.send(Job::Open {
            path: "none.nef".into(),
            panel: Panel::default(),
            cameras_dir: PathBuf::new(),
            bayer_amaze: false,
            bayer_rcd: false,
            bayer_lmmse: false,
            bayer_dcb: false,
            bayer_dht: false,
            xtrans_markesteijn: false,
            xtrans_passes: 3,
            xtrans_suppression: 0,
        });
        assert!(!heavy.writing(), "opening a file writes none");
        heavy.send(export_job(&session, "a.tif".into()));
        heavy.send(export_job(&session, "b.tif".into()));
        assert!(heavy.writing());
        let (_open, _) = jobs.recv().unwrap();
        let (_first, one) = jobs.recv().unwrap();
        drop(one);
        assert!(heavy.writing(), "the second is still queued");
        drop(jobs);
        assert!(!heavy.writing(), "nothing is written from a queue that is gone");

        let writing = Writing::default();
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _one = writing.begin();
            assert!(writing.any());
            panic!("the export stopped");
        }));
        assert!(stopped.is_err());
        assert!(!writing.any());
    }

    /// Through the thread itself: when the UI hears that the file is
    /// written, or that it could not be, the export is no longer counted
    /// and the file is whole.
    #[test]
    fn an_export_is_no_longer_counted_when_its_event_arrives() {
        let session = Arc::new(grey_session());
        let dir = std::env::temp_dir().join(format!("mimizan-gui-writing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut heavy = Heavy::spawn(egui::Context::default());
        let settled = |heavy: &mut Heavy| loop {
            match heavy.poll() {
                Some(Event::Status(_)) | None => std::thread::sleep(std::time::Duration::from_millis(2)),
                Some(ev) => return (ev, heavy.writing()),
            }
        };

        let path = dir.join("print.tif");
        heavy.send(export_job(&session, path.clone()));
        let (ev, writing) = settled(&mut heavy);
        assert!(matches!(ev, Event::Exported { .. }));
        assert!(!writing);
        let print = mimizan_core::tiffin::read_gray(&path).unwrap();
        assert!(print.plane.width > 0);

        // A folder that is not there: the export fails and is let go.
        heavy.send(export_job(&session, dir.join("none").join("print.tif")));
        let (ev, writing) = settled(&mut heavy);
        assert!(matches!(ev, Event::Failed(_)));
        assert!(!writing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The export of a plate from a grey mosaic is a 16-bit RGB file whose
    /// three channels are equal, the same size the grey export has, and a
    /// blue lamp lifts the blue channel alone.
    #[test]
    fn plate_export_writes_grey_as_equal_channels() {
        let session = grey_session();
        let dir = std::env::temp_dir().join(format!("mimizan-gui-plate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let quiet = |_s: String| {};
        let grey = dir.join("grey.tif");
        let recipe = Recipe::on_paper();
        let file = FileOptions::default();
        let ev = export(
            &session,
            Weights::default(),
            recipe.clone(),
            ExportFile { file, strips: false, path: &grey },
            &quiet,
        )
        .unwrap();
        let Event::Exported { width, height, .. } = ev else { panic!("not exported") };
        let strips_path = dir.join("grey-strips.tif");
        export(
            &session,
            Weights::default(),
            recipe.clone(),
            ExportFile { file, strips: true, path: &strips_path },
            &quiet,
        )
        .unwrap();
        let whole = mimizan_core::tiffin::read_gray(&grey).unwrap();
        let striped = mimizan_core::tiffin::read_gray(&strips_path).unwrap();
        assert_eq!(striped.plane.data, whole.plane.data, "a strip TIFF is the whole-sheet TIFF");

        let plate =
            PlateView { weights: PlateWeights::channels(), space: PlateSpace::AdobeRgb, lamps: [0.0; 3] };
        let path = dir.join("plate.tif");
        let ev = export_plate(
            &session,
            Weights::default(),
            &plate,
            recipe.clone(),
            ExportFile { file, strips: false, path: &path },
            &quiet,
        )
        .unwrap();
        let Event::Exported { width: pw, height: ph, .. } = ev else { panic!("not exported") };
        assert_eq!((pw, ph), (width, height));
        let [r, g, b] = mimizan_core::tiffin::read_rgb16(&path).unwrap();
        assert_eq!((r.width, r.height), (width, height));
        assert_eq!(r.data, g.data, "grey prints grey");
        assert_eq!(g.data, b.data, "grey prints grey");
        let mono = mimizan_core::tiffin::read_gray(&grey).unwrap();
        assert_eq!(mono.plane.data, g.data, "the green positive is the grey print");

        let lit = PlateView { lamps: [0.0, 0.0, 0.5], ..plate };
        let path = dir.join("plate_blue.tif");
        export_plate(
            &session,
            Weights::default(),
            &lit,
            recipe.clone(),
            ExportFile { file, strips: false, path: &path },
            &quiet,
        )
        .unwrap();
        let [r2, g2, b2] = mimizan_core::tiffin::read_rgb16(&path).unwrap();
        assert_eq!(r2.data, r.data);
        assert_eq!(g2.data, g.data);
        assert!(b2.data.iter().zip(&b.data).all(|(x, y)| x >= y));
        assert!(b2.data.iter().zip(&b.data).any(|(x, y)| x > y));

        // The grey print asked for as RGB, for a print service: the same
        // sheet with three equal channels, on the sRGB curve, standing
        // for the light of the grey print.
        let path = dir.join("grey_rgb.tif");
        let as_rgb = FileOptions { eight_bit: false, rgb: true };
        let ev = export(
            &session,
            Weights::default(),
            recipe,
            ExportFile { file: as_rgb, strips: false, path: &path },
            &quiet,
        )
        .unwrap();
        let Event::Exported { width: rw, height: rh, .. } = ev else { panic!("not exported") };
        assert_eq!((rw, rh), (width, height));
        let [r3, g3, b3] = mimizan_core::tiffin::read_rgb16(&path).unwrap();
        assert_eq!(r3.data, g3.data);
        assert_eq!(g3.data, b3.data);
        for (rgb, grey) in g3.data.iter().zip(&mono.plane.data) {
            let light = mimizan_core::kodak::srgb_decode(*rgb);
            assert!((light - grey.powf(2.2)).abs() < 1e-4, "{rgb} for {grey}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The picture and the histograms are the two events, and they carry
    /// what counting both in one call used to.
    #[test]
    fn the_picture_arrives_before_its_histograms() {
        let session = Arc::new(grey_session());
        let view = ViewParams {
            weights: Weights { r: 0.4, g: 0.4, b: 0.2 },
            tone: Tone::paper(),
            place: 0.3,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let (picture, counted) = crate::session::render_preview_and_histograms(
            &session,
            &view,
            &mut HistCache::default(),
            &mut PreviewStages::default(),
        );
        let sent = std::cell::RefCell::new(Vec::new());
        paint_preview(
            &mut PreviewHold::default(),
            PreviewRequest {
                gpu: false,
                session: Arc::clone(&session),
                view: view.clone(),
                detail: None,
                inspect: None,
                generation: 1,
            },
            &|| false,
            &|r| sent.borrow_mut().push(r),
        );
        let sent = sent.into_inner();
        assert_eq!(sent.len(), 2, "the picture, then the histograms");
        let image = sent[0].image.as_ref().expect("the picture is first");
        assert!(sent[0].histograms.is_none());
        assert!(sent[0].detail.is_none());
        assert_eq!(image.gray, picture.gray);
        assert_eq!(image.rgb, picture.rgb);
        assert_eq!(image.hist_rgb, picture.hist_rgb);
        assert!(sent[1].image.is_none());
        let h = sent[1].histograms.as_ref().expect("the histograms follow");
        assert_eq!(h.view, counted.view);
        assert_eq!(h.negative, counted.negative);

        // A stroke being painted sends the picture and does not count.
        let live = ViewParams { burn_live: true, ..view };
        let sent = std::cell::RefCell::new(Vec::new());
        paint_preview(
            &mut PreviewHold::default(),
            PreviewRequest {
                gpu: false,
                session: Arc::clone(&session),
                view: live,
                detail: None,
                inspect: None,
                generation: 2,
            },
            &|| false,
            &|r| sent.borrow_mut().push(r),
        );
        let sent = sent.into_inner();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].image.is_some());
        assert!(sent[0].histograms.is_none());
    }

    /// The thread is told to forget. What it kept — the codes, the linear
    /// tile, the detail tile and the stages — is empty afterwards. A
    /// picture already sent stays sent. One asked for and not yet started
    /// is not started. One asked for after the forget is painted on an
    /// empty hold, so a poisoned tile is not reused.
    #[test]
    fn a_forget_empties_the_hold_and_leaves_the_picture_already_sent() {
        let session = Arc::new(grey_session());
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let ask = DetailAsk { x: 2, y: 2, w: 12, h: 8, step: 1 };
        let request = |view: ViewParams, generation: u64| PreviewRequest {
            gpu: false,
            session: Arc::clone(&session),
            view,
            detail: Some(ask),
            inspect: None,
            generation,
        };
        let paint =
            |hold: &mut PreviewHold, req: PreviewRequest, sent: &std::cell::RefCell<Vec<PreviewResult>>| {
                paint_preview(hold, req, &|| false, &|r| sent.borrow_mut().push(r));
            };
        let empty = |hold: &PreviewHold| {
            hold.linear.is_none()
                && hold.hists.codes_capacity() == 0
                && !hold.stages.holds_a_plane()
                && !hold.tones.holds_a_table()
                && hold.held.is_none()
                && hold.last.is_none()
                && hold.last_detail.is_none()
        };

        let sent = std::cell::RefCell::new(Vec::new());
        let mut hold = PreviewHold::default();
        paint(&mut hold, request(view.clone(), 1), &sent);
        let picture = sent.borrow()[0].image.as_ref().expect("the picture").gray.clone();
        assert!(!picture.is_empty());
        assert!(hold.linear.as_ref().is_some_and(|(_, tile)| !tile.gray.data.is_empty()));
        assert!(hold.hists.codes_capacity() > 0);
        assert!(hold.stages.holds_a_plane());
        assert!(hold.tones.holds_a_table());
        assert!(hold.held.is_some());

        // The paint has finished and the picture is on its way. The forget
        // the thread runs next empties the hold and does not take it back.
        let (_tx, rx) = channel();
        deliver_preview(&mut hold, PreviewMsg::Forget, &rx, |hold, req| paint(hold, req, &sent));
        assert_eq!(sent.borrow()[0].image.as_ref().unwrap().gray, picture);
        assert!(empty(&hold));

        // Asked for, and not yet started, when the forget arrives: not
        // painted. The hold is empty, and the picture already sent stays.
        paint(&mut hold, request(view.clone(), 2), &sent);
        assert!(!empty(&hold));
        let shifted = ViewParams { place: 0.4, ..view.clone() };
        let (tx, rx) = channel();
        tx.send(PreviewMsg::Forget).unwrap();
        let before = sent.borrow().len();
        deliver_preview(&mut hold, PreviewMsg::Request(request(shifted, 3)), &rx, |hold, req| {
            paint(hold, req, &sent)
        });
        assert_eq!(sent.borrow().len(), before, "a picture that had not started was started");
        assert!(empty(&hold));

        // Asked for after the forget: the poisoned tile is gone before the paint.
        paint(&mut hold, request(view.clone(), 4), &sent);
        hold.linear.as_mut().unwrap().1.gray.data.fill(4.0);
        let fresh = {
            let sent = std::cell::RefCell::new(Vec::new());
            paint(&mut PreviewHold::default(), request(view.clone(), 5), &sent);
            let gray = sent.borrow().iter().find_map(|r| r.detail.as_ref().map(|d| d.gray.clone())).unwrap();
            gray
        };
        let (tx, rx) = channel();
        tx.send(PreviewMsg::Request(request(view, 6))).unwrap();
        let sent = std::cell::RefCell::new(Vec::new());
        deliver_preview(&mut hold, PreviewMsg::Forget, &rx, |hold, req| paint(hold, req, &sent));
        let again = sent
            .borrow()
            .iter()
            .find_map(|r| r.detail.as_ref().map(|d| d.gray.clone()))
            .expect("the next picture");
        assert_eq!(again, fresh);
    }

    /// A Bayer file opened with a demosaic asked for. The download runs
    /// it, and the picture is three channels. A store package holds none
    /// of the demosaics of others, and the same file is the separation
    /// there, with nothing said about a demosaic.
    #[test]
    fn a_bayer_file_is_demosaiced_only_by_a_build_that_has_the_demosaic() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/bayer/pixel/raw/kodim01.dng");
        let asked = BayerDemosaic { amaze: true, ..BayerDemosaic::OFF };
        let session = open(
            &path,
            &Panel::default(),
            Path::new("no-such-cameras"),
            asked,
            crate::fuji::Reading::Own,
            false,
            &|_| {},
        )
        .unwrap();
        assert!(!(session.from_rcd || session.from_lmmse || session.from_dcb || session.from_dht));
        #[cfg(feature = "ports")]
        {
            assert!(session.from_amaze);
            assert!(matches!(session.frame.kind, SensorKind::Rgb));
            assert!(session.note.as_deref().is_some_and(|note| note.starts_with("AMaZE in ")));
        }
        #[cfg(not(feature = "ports"))]
        {
            assert!(!session.from_amaze);
            assert!(matches!(session.frame.kind, SensorKind::Bayer(BayerPhase::RGGB)));
            assert!(session.note.is_none());
        }
    }

    /// A pan keeps the linear window, so the next stroke does not read it again.
    #[test]
    fn a_pan_keeps_the_linear_window_for_the_next_stroke() {
        use mimizan_core::burn::{Light, Stroke, Tip};
        let session = Arc::new(grey_session());
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let ask = DetailAsk { x: 2, y: 2, w: 16, h: 12, step: 1 };
        let panned = DetailAsk { x: 6, y: 4, w: 16, h: 12, step: 1 };
        let paint = |hold: &mut PreviewHold, view: ViewParams, detail: DetailAsk, generation: u64| {
            paint_preview(
                hold,
                PreviewRequest {
                    gpu: false,
                    session: Arc::clone(&session),
                    view,
                    detail: Some(detail),
                    inspect: None,
                    generation,
                },
                &|| false,
                &|_| {},
            );
        };
        let mut hold = PreviewHold::default();
        paint(&mut hold, view.clone(), ask, 1);
        assert!(hold.linear.is_some());
        paint(&mut hold, view.clone(), panned, 2);
        let held = hold.linear.as_ref().expect("the pan keeps the linear window");
        let fresh = render_detail_linear(&session, &view, panned).expect("fresh window");
        assert_eq!(held.1.ask, fresh.ask);
        assert_eq!(held.1.gray.data, fresh.gray.data);
        let live = ViewParams {
            burns: vec![Stroke::Hand {
                tip: Tip { rx: 0.2, ry: 0.2, angle: 0.0, feather: 0.05 },
                stops: 0.8,
                light: Light::Both,
                points: vec![[0.0, 0.0], [0.05, 0.0]],
            }],
            burn_live: true,
            ..view
        };
        paint(&mut hold, live, panned, 3);
        assert!(hold.linear.is_some(), "the stroke reads the window the pan kept");
        assert!(hold.detail_face.is_some());
    }

    /// A zoom and the first stroke can sit in the queue together. The
    /// window is painted first, and the stroke then reads that window.
    #[test]
    fn a_stroke_waiting_behind_a_zoom_reads_the_window_the_zoom_held() {
        use mimizan_core::burn::{Light, Stroke, Tip};
        let session = Arc::new(grey_session());
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let first = DetailAsk { x: 2, y: 2, w: 16, h: 12, step: 1 };
        let zoomed = DetailAsk { x: 4, y: 3, w: 18, h: 14, step: 1 };
        let request = |view: ViewParams, detail: DetailAsk, generation: u64| PreviewRequest {
            gpu: false,
            session: Arc::clone(&session),
            view,
            detail: Some(detail),
            inspect: None,
            generation,
        };
        let mut hold = PreviewHold::default();
        paint_preview(&mut hold, request(view.clone(), first, 1), &|| false, &|_| {});
        let live = ViewParams {
            burns: vec![Stroke::Hand {
                tip: Tip { rx: 0.2, ry: 0.2, angle: 0.0, feather: 0.05 },
                stops: 0.8,
                light: Light::Both,
                points: vec![[0.0, 0.0], [0.05, 0.0]],
            }],
            burn_live: true,
            ..view.clone()
        };
        let (tx, rx) = channel();
        tx.send(PreviewMsg::Request(request(live.clone(), zoomed, 3))).unwrap();
        let painted = std::cell::RefCell::new(Vec::new());
        deliver_preview(&mut hold, PreviewMsg::Request(request(view, zoomed, 2)), &rx, |hold, req| {
            painted.borrow_mut().push(req.view.burn_live);
            paint_preview(hold, req, &|| false, &|_| {});
        });
        assert_eq!(painted.into_inner(), vec![false, true], "the window, then the stroke");
        let held = hold.linear.as_ref().expect("the zoom held the window");
        let fresh = render_detail_linear(
            &session,
            &ViewParams { burn_live: false, burns: Vec::new(), ..live },
            zoomed,
        )
        .expect("fresh zoom window");
        assert_eq!(held.1.ask, fresh.ask);
        assert_eq!(held.1.gray.data, fresh.gray.data);
        assert!(hold.detail_face.is_some(), "the stroke reads the window the zoom held");
        assert_eq!(hold.linear.as_ref().unwrap().0.ask, zoomed);
    }

    /// The renderer clips an ask that hangs over the picture. The next
    /// request names that clipped grid. It is the same window: a stroke
    /// re-tones it and does not read it again.
    #[test]
    fn a_clipped_ask_is_the_same_window_for_the_next_stroke() {
        use mimizan_core::burn::{Light, Stroke, Tip};
        let session = Arc::new(grey_session());
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let over = DetailAsk { x: 28, y: 14, w: 20, h: 16, step: 1 };
        let clipped = render_detail_linear(&session, &view, over).expect("clipped").ask;
        assert!(clipped.w < over.w || clipped.h < over.h, "the ask hangs over the picture");
        let paint = |hold: &mut PreviewHold, view: ViewParams, detail: DetailAsk, generation: u64| {
            paint_preview(
                hold,
                PreviewRequest {
                    gpu: false,
                    session: Arc::clone(&session),
                    view,
                    detail: Some(detail),
                    inspect: None,
                    generation,
                },
                &|| false,
                &|_| {},
            );
        };
        let mut hold = PreviewHold::default();
        paint(&mut hold, view.clone(), over, 1);
        let held = hold.linear.as_ref().expect("the clipped window is held").1.gray.data.clone();
        paint(&mut hold, view.clone(), clipped, 2);
        assert_eq!(
            hold.linear.as_ref().unwrap().0.ask,
            over,
            "the clipped follow-up keeps the window already read"
        );
        assert_eq!(hold.linear.as_ref().unwrap().1.gray.data, held);
        let live = ViewParams {
            burns: vec![Stroke::Hand {
                tip: Tip { rx: 0.2, ry: 0.2, angle: 0.0, feather: 0.05 },
                stops: 0.8,
                light: Light::Both,
                points: vec![[0.0, 0.0], [0.05, 0.0]],
            }],
            burn_live: true,
            ..view
        };
        paint(&mut hold, live, clipped, 3);
        assert_eq!(hold.linear.as_ref().unwrap().0.ask, over, "the stroke reads the held window");
        assert_eq!(hold.linear.as_ref().unwrap().1.gray.data, held, "the stroke reads the held window");
        assert!(hold.detail_face.is_some());
    }

    /// The same clipped-grid rule with the lens correction on.
    #[test]
    fn a_clipped_ask_with_distortion_is_the_same_window_for_the_next_stroke() {
        use mimizan_core::burn::{Light, Stroke, Tip};
        let mut session = grey_session();
        session.negative.info.distortion = Some(mimizan_core::distortion::Profile {
            source: mimizan_core::distortion::Source::File,
            lens: None,
            focal_mm: None,
            cx: 20.0,
            cy: 12.0,
            model: mimizan_core::distortion::Model::Poly3 { k1: -0.06 },
        });
        let session = Arc::new(session);
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: true,
        };
        let over = DetailAsk { x: 28, y: 14, w: 20, h: 16, step: 1 };
        let clipped = render_detail_linear(&session, &view, over).expect("clipped").ask;
        assert!(clipped.w < over.w || clipped.h < over.h);
        let paint = |hold: &mut PreviewHold, view: ViewParams, detail: DetailAsk, generation: u64| {
            paint_preview(
                hold,
                PreviewRequest {
                    gpu: false,
                    session: Arc::clone(&session),
                    view,
                    detail: Some(detail),
                    inspect: None,
                    generation,
                },
                &|| false,
                &|_| {},
            );
        };
        let mut hold = PreviewHold::default();
        paint(&mut hold, view.clone(), over, 1);
        paint(&mut hold, view.clone(), clipped, 2);
        assert_eq!(hold.linear.as_ref().unwrap().0.ask, over);
        let live = ViewParams {
            burns: vec![Stroke::Hand {
                tip: Tip { rx: 0.2, ry: 0.2, angle: 0.0, feather: 0.05 },
                stops: 0.8,
                light: Light::Both,
                points: vec![[0.0, 0.0], [0.05, 0.0]],
            }],
            burn_live: true,
            ..view
        };
        paint(&mut hold, live, clipped, 3);
        assert_eq!(hold.linear.as_ref().unwrap().0.ask, over);
        assert!(hold.detail_face.is_some());
    }

    /// A print window that hangs over the fitted print is the same rule.
    #[test]
    fn a_clipped_print_ask_is_the_same_window_for_the_next_stroke() {
        use mimizan_core::burn::{Light, Stroke, Tip};
        let session = Arc::new(grey_session());
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let recipe = Recipe {
            size: Some(mimizan_core::print::PrintSize::parse("8x4.8cm").unwrap()),
            dpi: 150.0,
            ..Recipe::on_paper()
        };
        let over = DetailAsk { x: 0, y: 0, w: 400, h: 400, step: 1 };
        let clipped = print_linear_map(
            &session,
            &view,
            &recipe,
            DetailRect { x: over.x, y: over.y, w: over.w, h: over.h },
        )
        .expect("print map")
        .ask;
        assert!(clipped.w < over.w || clipped.h < over.h);
        let paint = |hold: &mut PreviewHold, view: ViewParams, detail: DetailAsk, generation: u64| {
            paint_preview(
                hold,
                PreviewRequest {
                    gpu: false,
                    session: Arc::clone(&session),
                    view,
                    detail: Some(detail),
                    inspect: Some(recipe.clone()),
                    generation,
                },
                &|| false,
                &|_| {},
            );
        };
        let mut hold = PreviewHold::default();
        paint(&mut hold, view.clone(), over, 1);
        let held = hold.linear.as_ref().expect("print window").1.ask;
        assert_eq!(held, clipped);
        let live = ViewParams {
            burns: vec![Stroke::Hand {
                tip: Tip { rx: 0.2, ry: 0.2, angle: 0.0, feather: 0.05 },
                stops: 0.8,
                light: Light::Both,
                points: vec![[0.0, 0.0], [0.05, 0.0]],
            }],
            burn_live: true,
            ..view
        };
        paint(&mut hold, live, clipped, 2);
        assert_eq!(hold.linear.as_ref().unwrap().1.ask, clipped);
        assert!(hold.detail_face.is_some());
    }

    /// A new zoom step reads the window once. The stroke after that
    /// re-tones the held picture.
    #[test]
    fn a_new_step_reads_once_and_the_stroke_reuses_it() {
        use mimizan_core::burn::{Light, Stroke, Tip};
        let session = Arc::new(grey_session());
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let fine = DetailAsk { x: 2, y: 2, w: 16, h: 12, step: 1 };
        let coarse = DetailAsk { x: 2, y: 2, w: 8, h: 6, step: 2 };
        let paint = |hold: &mut PreviewHold, view: ViewParams, detail: DetailAsk, generation: u64| {
            paint_preview(
                hold,
                PreviewRequest {
                    gpu: false,
                    session: Arc::clone(&session),
                    view,
                    detail: Some(detail),
                    inspect: None,
                    generation,
                },
                &|| false,
                &|_| {},
            );
        };
        let mut hold = PreviewHold::default();
        paint(&mut hold, view.clone(), fine, 1);
        paint(&mut hold, view.clone(), coarse, 2);
        let held = hold.linear.as_ref().expect("coarse window").1.gray.data.clone();
        let fresh = render_detail_linear(&session, &view, coarse).expect("fresh coarse");
        assert_eq!(held, fresh.gray.data);
        let live = ViewParams {
            burns: vec![Stroke::Hand {
                tip: Tip { rx: 0.2, ry: 0.2, angle: 0.0, feather: 0.05 },
                stops: 0.8,
                light: Light::Both,
                points: vec![[0.0, 0.0], [0.05, 0.0]],
            }],
            burn_live: true,
            ..view
        };
        paint(&mut hold, live, coarse, 3);
        assert_eq!(hold.linear.as_ref().unwrap().1.gray.data, held);
        assert!(hold.detail_face.is_some());
    }

    /// A spot reads the held linear window again only where the film
    /// changed. The rest of the window stays, and the picture matches a
    /// fresh read of the spotted negative.
    #[test]
    fn a_spot_patches_the_held_linear_window() {
        let session = grey_session();
        let view = ViewParams {
            weights: Weights::default(),
            tone: Tone::paper(),
            place: 0.0,
            rotation: 0,
            angle: 0.0,
            crop: None,
            burns: Vec::new(),
            burn_live: false,
            plate: None,
            distortion: false,
        };
        let ask = DetailAsk { x: 4, y: 4, w: 20, h: 12, step: 1 };
        let mut hold = PreviewHold::default();
        let paint = |hold: &mut PreviewHold, session: &Arc<Session>, generation: u64| {
            paint_preview(
                hold,
                PreviewRequest {
                    gpu: false,
                    session: Arc::clone(session),
                    view: view.clone(),
                    detail: Some(ask),
                    inspect: None,
                    generation,
                },
                &|| false,
                &|_| {},
            );
        };
        let before = Arc::new(session);
        paint(&mut hold, &before, 1);
        let old = hold.linear.as_ref().expect("window").1.gray.data.clone();
        let mut session = Arc::try_unwrap(before).unwrap_or_else(|_| grey_session());
        let spot = Spot { adaptive: false, ordered: false, d: 0.018, points: vec![[0.0, 0.0]] };
        let change = session.spot_change(std::slice::from_ref(&spot)).unwrap();
        session.lay_spots(vec![spot], change).unwrap();
        assert!(!session.spots.touch().is_empty());
        let session = Arc::new(session);
        paint(&mut hold, &session, 2);
        let held = &hold.linear.as_ref().expect("patched window").1;
        let fresh = render_detail_linear(&session, &view, ask).expect("fresh spotted");
        assert_eq!(held.ask, fresh.ask);
        assert_eq!(held.gray.data, fresh.gray.data);
        assert_ne!(held.gray.data, old, "the spot changes the window");
    }
}
