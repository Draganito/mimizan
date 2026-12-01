//! One development: the threads that make the panes, what they tell the
//! window, and the tools they run.

use crate::algos::{Algo, Kind, Rival, Sensor};
use crate::difference::{measure, Measured};
use crate::folder::{cannot_make, clear_leftovers, kept, stamp_of, work_dir, Again, Kept, UNFINISHED};
use crate::frame::Place;
use crate::ours::{
    camera_orientation, develop_bayer, develop_markesteijn, develop_xtrans, ensure_plate, read_plate,
    sensor_of, show_mimizan, xtrans_meta,
};
use crate::picture::{load_picture, turn, Picture, Tiled};
use crate::plate::PlateMeta;
use crate::rivals::{develop_dht, develop_rawtherapee, finish_demosaic, rawtherapee_remark, Transfer};
use crate::tools::Tools;
use anyhow::{bail, Context, Result};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

pub(crate) enum Note {
    Status(String),
    /// The file's mosaic, sent before any picture.
    Sensor(Sensor),
    Ready {
        slot: usize,
        picture: Tiled,
    },
    Missed {
        slot: usize,
        error: String,
    },
    /// How far the rival in `slot` is from the left pane.
    Measured {
        slot: usize,
        measured: Measured,
    },
    /// Something about the rivals' program the window says beside them.
    Remark(String),
    Finished,
}

/// What a job's threads hold of the window: where their notes go, the
/// window to wake for one, the flag that ends the job, and how many of its
/// tools are running or still have a file to clear away.
#[derive(Clone)]
pub(crate) struct Out {
    pub(crate) tx: mpsc::Sender<Note>,
    pub(crate) ctx: egui::Context,
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) tools: Arc<AtomicUsize>,
}

impl Out {
    pub(crate) fn send(&self, note: Note) {
        let _ = self.tx.send(note);
        self.ctx.request_repaint();
    }

    pub(crate) fn status(&self, text: impl Into<String>) {
        self.send(Note::Status(text.into()));
    }

    pub(crate) fn missed(&self, slot: usize, error: String) {
        self.send(Note::Missed { slot, error });
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A development on its way: what the window holds of it.
pub(crate) struct Job {
    pub(crate) rx: Receiver<Note>,
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) tools: Arc<AtomicUsize>,
}

/// Counts a tool from its start until its files are cleared away. Closing
/// the window waits for that count.
pub(crate) struct Running<'a>(&'a AtomicUsize);

impl<'a> Running<'a> {
    pub(crate) fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The text of a caught panic.
pub(crate) fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_owned())
}

/// Which panes a job develops.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Panes {
    Both,
    /// The left pane. The rivals stay.
    Left,
}

pub(crate) fn develop_all(raw: &Path, again: Again, mut algo: Algo, panes: Panes, tools: &Tools, out: &Out) {
    let work = work_dir(raw);
    if let Err(e) = std::fs::create_dir_all(&work) {
        out.missed(0, cannot_make(&work, &e));
        return;
    }
    let sensor = match sensor_of(raw) {
        Ok(sensor) => sensor,
        Err(e) => {
            out.missed(0, format!("{e:#}"));
            return;
        }
    };
    out.send(Note::Sensor(sensor));
    let orientation = camera_orientation(raw);
    if !algo.fits(sensor) {
        algo = sensor.home();
    }
    let rivals: &'static [Rival] = sensor.rivals();
    let marker = work.join("view.txt");
    let stamp = stamp_of(raw);
    let kept = kept(std::fs::read_to_string(&marker).ok().as_deref(), &stamp, again);
    // Rivals of a file that is no longer the one in the folder would stand
    // beside the new left pane.
    let only_left = panes == Panes::Left && kept != Kept::Nothing;
    clear_leftovers(&work);
    if !only_left && kept != Kept::All {
        let _ = std::fs::write(&marker, format!("{stamp}{UNFINISHED}"));
    }
    let shared = Shared { cv: Condvar::new(), meta: Mutex::new(None) };
    let failed = AtomicBool::new(false);
    let next = AtomicUsize::new(0);

    thread::scope(|scope| {
        scope.spawn(|| {
            let made = guarded(|| {
                let file = develop_ours(raw, &work, algo, kept, &shared, out)?;
                show(out, 0, algo.key(), &file, orientation)
            });
            if let Err(e) = made {
                let error = format!("{e:#}");
                // The rivals wait for the plate. It will not come.
                publish(&shared, Err(error.clone()));
                failed.store(true, Ordering::Relaxed);
                out.missed(0, error);
            }
        });
        if only_left {
            return;
        }
        // A folder that is read holds the pictures of whichever RawTherapee
        // made them. The one installed now is asked when it is run.
        if kept != Kept::All && rivals.iter().any(|r| !matches!(r.kind, Kind::Dht)) {
            scope.spawn(|| {
                if let Some(remark) = rawtherapee_remark(tools.rawtherapee(), out) {
                    out.send(Note::Remark(remark));
                }
            });
        }
        // Two at a time. The rivals start at once and wait for the matrix
        // only when they apply it.
        for _ in 0..2 {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                let Some(rival) = rivals.get(n) else { break };
                if out.stopped() {
                    break;
                }
                let made = guarded(|| {
                    let file = develop_rival(raw, &work, rival, kept, tools, &shared, out, orientation)?;
                    show(out, n + 1, rival.key, &file, 1)
                });
                if let Err(e) = made {
                    failed.store(true, Ordering::Relaxed);
                    out.missed(n + 1, format!("{}: {e:#}", rival.label));
                }
            });
        }
    });
    if !only_left && !failed.load(Ordering::Relaxed) && !out.stopped() {
        let _ = std::fs::write(&marker, stamp);
    }
    if !out.stopped() {
        measure_panes(&work, algo, rivals, orientation, out);
    }
}

/// How far each rival is from the left pane, measured on the pictures the
/// panes were read from. A pane that is not there is not measured: the
/// window keeps a number only for a pane it shows.
fn measure_panes(work: &Path, algo: Algo, rivals: &[Rival], orientation: u8, out: &Out) {
    let Ok(left) = load_picture(&work.join(format!("{}.tif", algo.key()))) else { return };
    out.status("Measuring how far the panes are apart…");
    let (rgba, width, height) = turn(left.rgba, left.width, left.height, orientation);
    let left = Picture { width, height, rgba };
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                let Some(rival) = rivals.get(n) else { break };
                if out.stopped() {
                    break;
                }
                let measured = guarded(|| {
                    let right = load_picture(&work.join(format!("{}.tif", rival.key)))?;
                    Ok(measure(&left, &right))
                });
                if let Ok(measured) = measured {
                    out.send(Note::Measured { slot: n + 1, measured });
                }
            });
        }
    });
}

/// `work`, with a panic inside it as its error.
fn guarded<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|payload| bail!("stopped: {}", panic_text(payload.as_ref())))
}

/// The left pane's file, developed or found, and the plate published for
/// the rivals on the way.
fn develop_ours(
    raw: &Path,
    work: &Path,
    algo: Algo,
    kept: Kept,
    shared: &Shared,
    out: &Out,
) -> Result<PathBuf> {
    let file = work.join(format!("{}.tif", algo.key()));
    let fresh = kept == Kept::All && file.is_file();
    let anew = kept == Kept::Nothing;
    let meta = match algo {
        Algo::Separation if fresh => {
            out.status("Reading the Mimizan separation…");
            read_plate(&work.join("negative.tif"))
        }
        Algo::Separation => {
            out.status("Developing the Mimizan separation…");
            show_mimizan(raw, work, &file, anew, out)
        }
        Algo::Amaze | Algo::Rcd | Algo::Lmmse | Algo::Dcb | Algo::Dht => {
            out.status("Reading the camera matrix…");
            ensure_plate(raw, work, anew, out)
        }
        Algo::Xtrans | Algo::Markesteijn3 | Algo::Markesteijn1 => {
            out.status("Reading the camera matrix…");
            xtrans_meta(raw)
        }
    };
    publish(shared, meta.as_ref().map(PlateMeta::clone).map_err(|e| format!("{e:#}")));
    let meta = meta?;
    if !fresh && algo != Algo::Separation {
        if out.stopped() {
            bail!("stopped before the demosaic");
        }
        match algo {
            Algo::Amaze | Algo::Rcd | Algo::Lmmse | Algo::Dcb | Algo::Dht => {
                develop_bayer(raw, &meta, &file, algo, out)?
            }
            Algo::Xtrans => develop_xtrans(raw, &meta, &file, out)?,
            Algo::Markesteijn3 => develop_markesteijn(raw, &meta, &file, 3, out)?,
            Algo::Markesteijn1 => develop_markesteijn(raw, &meta, &file, 1, out)?,
            Algo::Separation => {}
        }
    }
    Ok(file)
}

/// A rival's file, developed by its tool or found.
#[allow(clippy::too_many_arguments)]
fn develop_rival(
    raw: &Path,
    work: &Path,
    rival: &Rival,
    kept: Kept,
    tools: &Tools,
    shared: &Shared,
    out: &Out,
    orientation: u8,
) -> Result<PathBuf> {
    let file = work.join(format!("{}.tif", rival.key));
    if kept == Kept::All && file.is_file() {
        out.status(format!("Reading {}…", rival.label));
        return Ok(file);
    }
    out.status(format!("Developing {}…", rival.label));
    let linear = work.join(format!("{}.linear.tif", rival.key));
    let _running = Running::new(&out.tools);
    let made = match rival.kind {
        Kind::Dht => develop_dht(raw, &linear, tools.dcraw(), out),
        Kind::Bayer(_) | Kind::Xtrans(_) => {
            develop_rawtherapee(raw, work, rival, &linear, tools.rawtherapee(), out)
        }
    }
    .and_then(|()| {
        let meta = wait_plate(shared)?;
        let transfer = match rival.kind {
            Kind::Dht => Transfer::Linear,
            Kind::Bayer(_) | Kind::Xtrans(_) => Transfer::Srgb,
        };
        let place = match rival.kind {
            Kind::Xtrans(_) => Place::read(raw),
            Kind::Bayer(_) | Kind::Dht => None,
        };
        finish_demosaic(&linear, &meta, &file, transfer, orientation, place)
    });
    let _ = std::fs::remove_file(&linear);
    made.map(|()| file)
}

struct Shared {
    cv: Condvar,
    meta: Mutex<Option<Result<PlateMeta, String>>>,
}

/// The plate for the rivals, or why there is none. The first word stands.
fn publish(shared: &Shared, meta: Result<PlateMeta, String>) {
    {
        let mut slot = shared.meta.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(meta);
        }
    }
    shared.cv.notify_all();
}

fn wait_plate(shared: &Shared) -> Result<PlateMeta> {
    let mut slot = shared.meta.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        match slot.as_ref() {
            Some(Ok(meta)) => return Ok(meta.clone()),
            Some(Err(e)) => bail!("{e}"),
            None => slot = shared.cv.wait(slot).unwrap_or_else(PoisonError::into_inner),
        }
    }
}

/// Reads a developed file and puts it on the graphics card, on the job's
/// thread. Ours is the sensor as it was read and is turned here; the
/// rivals come back already turned, the way RawTherapee and dcraw show
/// the file.
fn show(out: &Out, slot: usize, name: &str, path: &Path, orientation: u8) -> Result<()> {
    let picture = load_picture(path)?;
    let (rgba, width, height) = turn(picture.rgba, picture.width, picture.height, orientation);
    let picture = Tiled::upload(&out.ctx, name, &Picture { width, height, rgba });
    out.send(Note::Ready { slot, picture });
    Ok(())
}

/// Runs a tool to its end, or ends it when the job is stopped. `advice`
/// is what to do when the program is not there.
pub(crate) fn run(cmd: &mut Command, name: &str, advice: &str, out: &Out) -> Result<()> {
    run_reading(cmd, name, advice, out).map(|_| ())
}

/// [`run`], and what the tool wrote to its standard output.
pub(crate) fn run_reading(cmd: &mut Command, name: &str, advice: &str, out: &Out) -> Result<Vec<u8>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW. A console program started by a window program
        // opens a console of its own otherwise, pipes or not.
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = match cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!("{name} was not found. {advice}"),
        Err(e) => bail!("{name} could not be started: {e}"),
    };
    // Read as they are written: a tool that fills a pipe nobody reads
    // waits for ever.
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = loop {
        if let Some(status) = child.try_wait().with_context(|| name.to_owned())? {
            break status;
        }
        if out.stopped() {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{name} was stopped");
        }
        thread::sleep(Duration::from_millis(40));
    };
    let stdout = stdout.join().unwrap_or_default();
    if status.success() {
        return Ok(stdout);
    }
    let mut text = String::from_utf8_lossy(&stderr.join().unwrap_or_default()).into_owned();
    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&stdout).into_owned();
    }
    bail!("{name} failed: {}", tail_of(text.trim(), 1200));
}

fn drain(pipe: Option<impl std::io::Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    })
}

/// The end of `text`, at most `most` bytes of it, cut between two
/// characters.
fn tail_of(text: &str, most: usize) -> &str {
    let mut at = text.len().saturating_sub(most);
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plate::Crop;
    use crate::testing::out_for_a_test;
    use std::time::Instant;

    /// A tool's message is cut between two characters, wherever the cut
    /// falls: cutting inside one stopped the thread, and with it the job.
    #[test]
    fn the_end_of_a_tools_message_is_cut_between_characters() {
        assert_eq!(tail_of("short", 1200), "short");
        assert_eq!(tail_of("abcdef", 3), "def");
        let text = "Datei nicht gefunden: Übung für Größe…";
        for most in 0..text.len() + 2 {
            let tail = tail_of(text, most);
            assert!(tail.len() <= most && text.ends_with(tail), "{most}");
            assert!(text.len() - tail.len() >= text.len().saturating_sub(most));
        }
        assert_eq!(tail_of("aé", 1), "", "half a character is no character");
    }

    /// A rival waits for the plate. When the plate fails, or the thread
    /// that makes it stops, the rival gets the reason and does not wait
    /// for ever.
    #[test]
    fn a_rival_is_told_when_the_plate_will_not_come() {
        let shared = Shared { cv: Condvar::new(), meta: Mutex::new(None) };
        thread::scope(|scope| {
            let waiting = scope.spawn(|| wait_plate(&shared));
            let made: Result<()> = guarded(|| panic!("a decoder gave up"));
            let error = format!("{:#}", made.unwrap_err());
            assert_eq!(error, "stopped: a decoder gave up");
            publish(&shared, Err(error));
            let told = waiting.join().unwrap().err().expect("no plate").to_string();
            assert_eq!(told, "stopped: a decoder gave up");
        });
        let meta = PlateMeta {
            range: 1.0,
            rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            frame_w: 2,
            frame_h: 2,
            crop: Crop { x: 0, y: 0, w: 2, h: 2 },
        };
        publish(&shared, Ok(meta));
        assert!(wait_plate(&shared).is_err(), "the first word stands");
    }

    /// A tool that is not installed says so and what to do. A tool that
    /// runs when the job is stopped is ended, and does not run on.
    #[test]
    fn a_missing_tool_is_named_and_a_running_one_is_ended() {
        let (out, _rx) = out_for_a_test();
        let mut missing = Command::new("mimizan-no-such-tool-anywhere");
        let said = run(&mut missing, "rawtherapee-cli", "RawTherapee… chooses the program.", &out)
            .unwrap_err()
            .to_string();
        assert_eq!(said, "rawtherapee-cli was not found. RawTherapee… chooses the program.");
        if cfg!(unix) {
            let mut fails = Command::new("sh");
            fails.args(["-c", "echo Größe >&2; exit 3"]);
            let said = run(&mut fails, "tool", "", &out).unwrap_err().to_string();
            assert_eq!(said, "tool failed: Größe");
            let mut sleeps = Command::new("sleep");
            sleeps.arg("30");
            let stop = Arc::clone(&out.stop);
            let stopper = thread::spawn(move || {
                thread::sleep(Duration::from_millis(150));
                stop.store(true, Ordering::Relaxed);
            });
            let began = Instant::now();
            let said = run(&mut sleeps, "tool", "", &out).unwrap_err().to_string();
            stopper.join().unwrap();
            assert_eq!(said, "tool was stopped");
            assert!(began.elapsed() < Duration::from_secs(10));
        }
    }

    /// The window is told that a job is over even when the job's thread
    /// is lost, and a count of running tools comes back to none.
    #[test]
    fn a_running_tool_is_counted_until_it_is_cleared_away() {
        let count = AtomicUsize::new(0);
        {
            let _one = Running::new(&count);
            let _two = Running::new(&count);
            assert_eq!(count.load(Ordering::SeqCst), 2);
        }
        assert_eq!(count.load(Ordering::SeqCst), 0);
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let _one = Running::new(&count);
            panic!("stopped half way");
        }));
        assert!(unwound.is_err());
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }
}
