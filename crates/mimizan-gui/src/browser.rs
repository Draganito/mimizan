//! Folder browser: the RAW files of one folder as contact sheet
//! thumbnails. The listing runs on its own thread ([`list`]); the frame
//! takes the finished folder from a channel, so a slow disk never holds
//! the window. The thumbnails come from their own worker thread that
//! always works on the newest priority list the sheet sent, so the
//! visible tiles fill first and scrolling re-orders the queue instead
//! of growing it.
//!
//! Every thumbnail is the mosaic binned to grey with the file's balance
//! and the camera file's weights (`mimizan_core::thumb`), cached on disk
//! as an 8-bit PNG keyed by path, size and modification time. An X-Trans
//! RAF is the camera's JPEG instead (`fuji`). The listing, not a
//! thumbnail, pairs it with a DNG this program wrote.

use crate::worker::{background, Channels, Worker};
use mimizan_core::calib::CameraFile;
use mimizan_core::decode::Exposure;
use mimizan_core::plate::{PlateFilters, PlateSpace};
use mimizan_core::thumb::{binned, browser_plate, Thumb};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Instant, SystemTime};

/// Long edge of a thumbnail in pixels: enough for a 160-point tile on a
/// HiDPI screen.
const THUMB_LONG_EDGE: usize = 480;

/// Extensions rawler reads (lower case).
const RAW_EXTENSIONS: &[&str] = &[
    "nef", "nrw", "dng", "cr2", "cr3", "crw", "arw", "srf", "sr2", "raf", "rw2", "pef", "orf", "erf", "mef",
    "mos", "iiq", "3fr", "fff", "kdc", "dcr", "dcs", "mrw", "x3f", "tfr", "ari", "srw", "raw",
];

/// Does the extension name a RAW format (case-insensitive)? A hidden file
/// is none: on a FAT or exFAT card macOS writes `._DSC_1.NEF` beside each
/// RAW, with the RAW's extension and none of its pixels.
pub(crate) fn is_raw(path: &Path) -> bool {
    let hidden = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'));
    !hidden
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| RAW_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Sort {
    #[default]
    Name,
    /// File modification time, newest first; a camera's file time is the capture time.
    Date,
}

impl Sort {
    pub const ALL: [Sort; 2] = [Sort::Name, Sort::Date];
    pub fn label(self) -> &'static str {
        match self {
            Sort::Name => "name",
            Sort::Date => "date",
        }
    }
}

/// What the thumbnail step learnt about the file; also the JSON next to
/// the cached PNG.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Meta {
    pub make: String,
    pub model: String,
    pub exposure: Exposure,
    pub width: usize,
    pub height: usize,
    /// The tile is the camera's JPEG, and opening this file writes the
    /// DNG. The memory estimate is that writing. An older cache leaves it
    /// off; the worker still measures the writing itself.
    #[serde(default)]
    pub xtrans: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbState {
    Pending,
    Ready,
    /// The thumbnail could not be made; the tile can still be opened.
    Failed,
}

/// One picture of the folder.
pub struct Entry {
    pub path: PathBuf,
    /// The X-Trans RAF represented by this DNG, with its actual spelling.
    pub original: Option<PathBuf>,
    pub name: String,
    pub size: u64,
    pub modified: SystemTime,
    pub thumb: Option<Thumb>,
    pub meta: Option<Meta>,
    pub state: ThumbState,
    /// Created when the tile is visible, dropped when it scrolls away.
    pub texture: Option<egui::TextureHandle>,
    /// Which asking this tile is. The thumbnail thread makes a file once
    /// for each asking of one folder scan, so a tile whose pixels were let
    /// go, and a file put back after it had left, is pictured again.
    pub ask: u32,
}

impl Entry {
    /// A file the sheet has not pictured yet. `ask` is this asking's
    /// number ([`Folder::next_ask`]).
    fn pending(path: PathBuf, md: std::fs::Metadata, ask: u32) -> Self {
        Self {
            name: path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
            size: md.len(),
            modified: md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            path,
            original: None,
            thumb: None,
            meta: None,
            state: ThumbState::Pending,
            texture: None,
            ask,
        }
    }
}

/// One folder's listing: its RAW files in the chosen order and its
/// visible subfolders.
pub struct Folder {
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    /// Bumped on every scan so thumbnails of an old listing are ignored.
    pub generation: u64,
    /// The last asking handed out in this scan. A let-go and a file put
    /// back both take the next value, so two askings of one path never
    /// share a number.
    pub asks: u32,
    /// Visible subfolders (not hidden ones), natural order: the sheet shows
    /// them as tiles before the frames.
    pub subdirs: Vec<SubDir>,
}

/// A subfolder tile. `raws` arrives from [`count_raws`] in the background.
pub struct SubDir {
    pub path: PathBuf,
    pub name: String,
    pub raws: Option<usize>,
}

impl Folder {
    /// List `path`. An entry that vanishes while the listing runs is
    /// skipped, not an error. Fails only if the folder itself cannot be
    /// read. A name that is neither a folder nor a RAW is not stated: a
    /// JPEG or a sidecar beside the files costs no further call. A link
    /// is followed, so a linked folder or file is taken for what it
    /// points to.
    pub fn scan(path: &Path, sort: Sort, generation: u64) -> std::io::Result<Self> {
        let mut entries = Vec::new();
        let mut subdirs = Vec::new();
        let mut keep_dir = |p: PathBuf| {
            let hidden = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if !hidden {
                subdirs.push(p);
            }
        };
        for e in std::fs::read_dir(path)? {
            let Ok(e) = e else { continue };
            let p = e.path();
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_symlink() {
                let Ok(md) = std::fs::metadata(&p) else { continue };
                if md.is_dir() {
                    keep_dir(p);
                } else if md.is_file() && is_raw(&p) {
                    entries.push(Entry::pending(p, md, 0));
                }
                continue;
            }
            if kind.is_dir() {
                keep_dir(p);
                continue;
            }
            if !kind.is_file() || !is_raw(&p) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            entries.push(Entry::pending(p, md, 0));
        }
        // Finish every association before moving entries. Removing in
        // descending order keeps the remaining indices valid; sort below.
        let mut pairs = crate::fuji::pairs(entries.iter().map(|e| e.path.as_path()));
        for &(raf, dng) in &pairs {
            entries[dng].original = Some(entries[raf].path.clone());
        }
        pairs.sort_unstable();
        for (raf, _) in pairs.into_iter().rev() {
            entries.swap_remove(raf);
        }
        subdirs.sort_by(|a, b| natural_cmp(&dir_name(a), &dir_name(b)));
        let subdirs =
            subdirs.into_iter().map(|p| SubDir { name: dir_name(&p), path: p, raws: None }).collect();
        let mut f = Self { path: path.to_path_buf(), entries, generation, asks: 0, subdirs };
        f.resort(sort);
        Ok(f)
    }

    /// Print previews bypass the thumbnail worker. Keep the exposure details
    /// that it already read for unchanged files when refreshing a folder.
    pub fn inherit_metadata(&mut self, previous: &mut Folder) {
        if self.path != previous.path {
            return;
        }
        let mut known: std::collections::HashMap<_, _> = previous
            .entries
            .iter_mut()
            .filter_map(|e| Some(((e.path.as_path(), e.size, e.modified), e.meta.take()?)))
            .collect();
        for e in &mut self.entries {
            e.meta = known.remove(&(e.path.as_path(), e.size, e.modified));
        }
    }

    /// Reorder the entries; the thumbnails stay with their files.
    pub fn resort(&mut self, sort: Sort) {
        match sort {
            Sort::Name => self.entries.sort_by(|a, b| natural_cmp(&a.name, &b.name)),
            Sort::Date => self
                .entries
                .sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| natural_cmp(&a.name, &b.name))),
        }
    }

    /// Position of the file in the current order.
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        self.entries.iter().position(|e| e.path == path)
    }

    /// The next asking in this scan. Two askings of one path never carry
    /// the same number, so the thumbnail thread makes the later one.
    pub fn next_ask(&mut self) -> u32 {
        self.asks = self.asks.wrapping_add(1);
        self.asks
    }

    /// A thumbnail belongs to a single asking of a single scan. It can
    /// never add or remove files, even when a conversion finishes first.
    pub fn take_thumb(&mut self, r: ThumbResult) {
        if r.generation != self.generation {
            return;
        }
        let Some(e) = self.entries.iter_mut().find(|e| e.path == r.path && e.ask == r.ask) else {
            return;
        };
        match r.result {
            Ok((thumb, meta)) => {
                tracing::debug!("thumbnail {} in {} ms", e.name, r.ms);
                e.thumb = Some(thumb);
                e.meta = Some(meta);
                e.state = ThumbState::Ready;
                e.texture = None;
            }
            Err(msg) => {
                tracing::warn!("thumbnail {}: {msg}", e.name);
                e.state = ThumbState::Failed;
            }
        }
    }

    /// Install a successful RAF open in this listing, even if the RAF was
    /// already removed. Do not give up the old tile until its replacement
    /// exists. Repeating the completion preserves an unchanged thumbnail.
    pub fn show_instead(&mut self, asked: &Path, opened: &Path, sort: Sort) -> bool {
        if opened.parent() != Some(&self.path) || !crate::fuji::pair_names(opened, asked) {
            return false;
        }
        let Ok(md) = opened.metadata() else { return false };
        if !md.is_file() {
            return false;
        }
        let mut replacement = Entry::pending(opened.to_owned(), md, 0);
        replacement.original = Some(asked.to_owned());
        if let Some(i) = self.index_of(opened) {
            let existing = &mut self.entries[i];
            if existing.size == replacement.size && existing.modified == replacement.modified {
                existing.original = replacement.original;
                self.entries.retain(|e| e.path != asked);
                return true;
            }
        }
        replacement.ask = self.next_ask();
        self.entries.retain(|e| e.path != asked && e.path != opened);
        self.entries.push(replacement);
        self.resort(sort);
        true
    }
}

/// One folder read by [`list`].
pub struct Listed {
    pub generation: u64,
    /// The path that was asked for, before it was made readable.
    pub asked: PathBuf,
    /// The path that was read.
    pub path: PathBuf,
    pub result: std::io::Result<Folder>,
}

/// Read `path` on a thread named `mimizan-folder` and send the folder.
/// The thread makes the path readable and lists it. Dropping the receiver
/// ends the thread quietly: the send finds nobody waiting and the thread
/// returns.
pub fn list(generation: u64, path: PathBuf, sort: Sort, ctx: egui::Context) -> Receiver<Listed> {
    let (tx, rx) = channel();
    if let Err(e) = background("mimizan-folder", &ctx, move || {
        let asked = path.clone();
        let path = readable_path(&path);
        let result = Folder::scan(&path, sort, generation);
        let _ = tx.send(Listed { generation, asked, path, result });
    }) {
        tracing::error!("folder listing not started: {e}");
        ctx.request_repaint();
    }
    rx
}

/// A result belongs to the folder the window asked for last. An older
/// generation, or a path the window is no longer asking for, is a folder
/// it has already left.
pub(crate) fn listing_is_current(listed: u64, now: u64, listed_path: &Path, asked: Option<&Path>) -> bool {
    listed == now && asked.is_some_and(|p| p == listed_path)
}

/// The folder the settings file names. The one on screen, or the one the
/// file already named while a listing is still being read. A path that was
/// asked for and has not been read is not stored.
pub(crate) fn folder_to_store(open: Option<&Path>, stored: Option<&Path>) -> Option<PathBuf> {
    open.map(Path::to_path_buf).or_else(|| stored.map(Path::to_path_buf))
}

/// The file's folder is the one on screen, or the one the sheet is reading.
/// A parent spelled the way `canonicalize` spells it and the path that was
/// asked for are the same folder either way.
pub(crate) fn folder_is_asked(open: Option<&Path>, asked: Option<&Path>, parent: &Path) -> bool {
    open.is_some_and(|p| p == parent) || asked.is_some_and(|p| p == parent)
}

/// What a failed listing leaves. `shown` is the folder that stays on
/// screen. `asked` is empty: the bar is no longer waiting. `mark` is
/// whether the settings are written for this failure.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FailedRead {
    pub shown: Option<PathBuf>,
    pub asked: Option<PathBuf>,
    pub mark: bool,
}

/// A folder that could not be read leaves the one on screen. The path
/// that was asked for is no longer asked, so the bar returns to that
/// folder. The settings are not marked: the unread folder is not stored,
/// and a stored folder is not cleared.
pub(crate) fn failed_read(shown: Option<&Path>, _asked: Option<&Path>) -> FailedRead {
    FailedRead { shown: shown.map(Path::to_path_buf), asked: None, mark: false }
}

/// Absolute, and without the Windows `\\?\` prefix `canonicalize` adds.
pub(crate) fn readable_path(path: &Path) -> PathBuf {
    let absolute = std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf());
    without_verbatim_prefix(&absolute)
}

/// `\\?\C:\Users` is `C:\Users`. `\\?\UNC\server\share` is `\\server\share`.
fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.as_os_str().to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest.to_string())
    } else {
        path.to_path_buf()
    }
}

/// Count the same pictures a scan would show, without fetching size and
/// modification time for every file in every subfolder.
fn picture_count(dir: &Path) -> std::io::Result<usize> {
    let paths: Vec<_> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !is_raw(&path) {
                return None;
            }
            let kind = entry.file_type().ok()?;
            (kind.is_file() || (kind.is_symlink() && path.is_file())).then_some(path)
        })
        .collect();
    Ok(paths.len() - crate::fuji::pairs(paths.iter().map(PathBuf::as_path)).len())
}

/// Counts the pictures of every folder in `dirs` on a thread and sends
/// `(generation, path, count)` as each is done, so a slow (network) folder
/// never stalls the sheet. Dropping the receiver ends the thread quietly.
pub fn count_raws(
    generation: u64,
    dirs: Vec<PathBuf>,
    ctx: egui::Context,
) -> Receiver<(u64, PathBuf, usize)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let window = ctx.clone();
    if let Err(e) = background("mimizan-dir-count", &ctx, move || {
        for d in dirs {
            let n = picture_count(&d).unwrap_or(0);
            if tx.send((generation, d, n)).is_err() {
                return;
            }
            window.request_repaint();
        }
    }) {
        tracing::error!("folder counts not started: {e}");
        ctx.request_repaint();
    }
    rx
}

/// Last path component as text (`/` for the root).
fn dir_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".to_string())
}

/// `DSC_9.NEF` before `DSC_10.NEF`: digit runs compare by value. The runs
/// are compared as strings (leading zeros stripped, then by length, then
/// lexically), so a run of any length is fine.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn digits(s: &[u8], from: usize) -> usize {
        from + s[from..].iter().take_while(|c| c.is_ascii_digit()).count()
    }
    fn trim(s: &[u8]) -> &[u8] {
        let z = s.iter().take_while(|&&c| c == b'0').count();
        &s[z.min(s.len().saturating_sub(1))..]
    }
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    loop {
        match (a.get(i), b.get(j)) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let (ea, eb) = (digits(a, i), digits(b, j));
                let (ra, rb) = (trim(&a[i..ea]), trim(&b[j..eb]));
                let ord = ra.len().cmp(&rb.len()).then_with(|| ra.cmp(rb));
                if ord != Ordering::Equal {
                    return ord;
                }
                i = ea;
                j = eb;
            }
            (Some(ca), Some(cb)) => {
                let (la, lb) = (ca.to_ascii_lowercase(), cb.to_ascii_lowercase());
                if la != lb {
                    return la.cmp(&lb);
                }
                i += 1;
                j += 1;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Disk cache

/// `$XDG_CACHE_HOME/mimizan/thumbs`, `%LOCALAPPDATA%/mimizan/thumbs`, or
/// `~/.cache/mimizan/thumbs`.
pub(crate) fn cache_dir() -> Option<PathBuf> {
    Some(mimizan_core::home::cache_dir()?.join("thumbs"))
}

/// FNV-1a over path, size and modification time: a renamed or re-saved
/// file gets a new picture.
pub(crate) fn cache_key(path: &Path, size: u64, modified: SystemTime) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    feed(path.to_string_lossy().as_bytes());
    feed(&size.to_le_bytes());
    let secs = modified.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    feed(&secs.to_le_bytes());
    // A larger thumbnail size must not pick up the old, smaller pictures.
    feed(&(THUMB_LONG_EDGE as u64).to_le_bytes());
    // A DNG preview was cached as the sensor stored it, on its side when the picture was taken upright.
    feed(b"upright");
    format!("{h:016x}")
}

/// The cached grey and colour PNGs and the JSON, if all three are there and
/// readable and the same size. A cache from before the colour picture has
/// no `.rgb.png` and is made again.
fn cache_load(dir: &Path, key: &str) -> Option<(Thumb, Meta)> {
    let png = image::open(dir.join(format!("{key}.png"))).ok()?.into_luma8();
    let rgb = image::open(dir.join(format!("{key}.rgb.png"))).ok()?.into_rgb8();
    let meta: Meta = serde_json::from_slice(&std::fs::read(dir.join(format!("{key}.json"))).ok()?).ok()?;
    let (w, h) = (png.width() as usize, png.height() as usize);
    if (rgb.width() as usize, rgb.height() as usize) != (w, h) {
        return None;
    }
    Some((Thumb { width: w, height: h, gray: png.into_raw(), rgb: rgb.into_raw() }, meta))
}

/// Write `name` under `dir` through a temporary file and a rename, so a
/// reader never sees a half-written file.
fn write_atomic(dir: &Path, name: &str, write: impl FnOnce(&Path) -> bool) -> bool {
    let tmp = dir.join(format!("{name}.tmp"));
    let ok = write(&tmp) && std::fs::rename(&tmp, dir.join(name)).is_ok();
    if !ok {
        let _ = std::fs::remove_file(&tmp);
    }
    ok
}

/// Cache a thumbnail; failures are silent, the cache is only a shortcut.
fn cache_store(dir: &Path, key: &str, thumb: &Thumb, meta: &Meta) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let png_ok = write_atomic(dir, &format!("{key}.png"), |tmp| {
        image::save_buffer_with_format(
            tmp,
            &thumb.gray,
            thumb.width as u32,
            thumb.height as u32,
            image::ColorType::L8,
            image::ImageFormat::Png,
        )
        .is_ok()
    });
    let rgb_ok = png_ok
        && write_atomic(dir, &format!("{key}.rgb.png"), |tmp| {
            image::save_buffer_with_format(
                tmp,
                &thumb.rgb,
                thumb.width as u32,
                thumb.height as u32,
                image::ColorType::Rgb8,
                image::ImageFormat::Png,
            )
            .is_ok()
        });
    if !rgb_ok {
        return;
    }
    if let Ok(s) = serde_json::to_vec(meta) {
        write_atomic(dir, &format!("{key}.json"), |tmp| std::fs::write(tmp, &s).is_ok());
    }
}

// ---------------------------------------------------------------------------
// Worker

/// One thumbnail to make; `size` and `modified` key the disk cache.
pub struct ThumbJob {
    pub generation: u64,
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
    /// [`Entry::ask`] of the tile when it asked.
    pub ask: u32,
}

/// What the thumbnail thread has made in the folder scan it is on. The
/// sheet sends its whole list again whenever the list changes, and a list
/// may still name a file whose result is on its way back: that one is not
/// made twice. A tile the sheet has let go, and a file put back into the
/// sheet, ask under a new number and are made again; without it the tile
/// stayed "…" until the folder was read anew.
#[derive(Default)]
struct Made(HashSet<(u64, PathBuf, u32)>);

impl Made {
    /// A list of folder scan `generation` arrived: what was made for any
    /// other scan is forgotten.
    fn scan(&mut self, generation: u64) {
        self.0.retain(|(g, _, _)| *g == generation);
    }

    /// `true` the first time `job` is seen: it is to be made.
    fn first(&mut self, job: &ThumbJob) -> bool {
        self.0.insert((job.generation, job.path.clone(), job.ask))
    }
}

/// One finished thumbnail (or the reason it failed).
pub struct ThumbResult {
    pub generation: u64,
    pub path: PathBuf,
    pub ask: u32,
    pub result: Result<(Thumb, Meta), String>,
    pub ms: u128,
}

/// Handle to the thumbnail thread. A new list can restart a stopped worker.
pub struct Thumbs {
    worker: Worker<Vec<ThumbJob>, ThumbResult>,
    cameras_dir: PathBuf,
}

impl Thumbs {
    /// Start the thread.
    pub fn spawn(ctx: egui::Context, cameras_dir: PathBuf) -> Self {
        let channels = start_thumbs(&ctx, &cameras_dir);
        Self { worker: Worker::new(ctx, channels), cameras_dir }
    }

    /// Replace the worker's list: the first entries are wanted first.
    pub fn want(&mut self, jobs: Vec<ThumbJob>) {
        if jobs.is_empty() {
            self.worker.send_if_running(jobs);
            return;
        }
        self.worker.send(
            jobs,
            |ctx, _| start_thumbs(ctx, &self.cameras_dir),
            |jobs, message, ready| {
                ready.extend(jobs.into_iter().map(|job| ThumbResult {
                    generation: job.generation,
                    path: job.path,
                    ask: job.ask,
                    result: Err(message.clone()),
                    ms: 0,
                }));
            },
        );
    }

    /// Every result that arrived since the last poll.
    pub fn poll(&mut self) -> Vec<ThumbResult> {
        std::iter::from_fn(|| self.worker.poll().ok()).collect()
    }
}

fn start_thumbs(
    ctx: &egui::Context,
    cameras_dir: &Path,
) -> std::io::Result<Channels<Vec<ThumbJob>, ThumbResult>> {
    let (tx, queues) = channel::<Vec<ThumbJob>>();
    let (results, rx) = channel::<ThumbResult>();
    let window = ctx.clone();
    let cameras_dir = cameras_dir.to_path_buf();
    let cache = cache_dir();
    background("mimizan-thumbs", ctx, move || {
        let mut queue: Vec<ThumbJob> = Vec::new();
        let mut made = Made::default();
        loop {
            // Newest list wins; block only when there is nothing to do.
            let newest = if queue.is_empty() {
                match queues.recv() {
                    Ok(q) => Some(q),
                    Err(_) => return,
                }
            } else {
                None
            };
            let mut latest = newest;
            while let Ok(q) = queues.try_recv() {
                latest = Some(q);
            }
            if let Some(q) = latest {
                if let Some(first) = q.first() {
                    made.scan(first.generation);
                }
                queue = q;
                queue.reverse(); // pop() takes the front
            }
            let Some(job) = queue.pop() else { continue };
            if !made.first(&job) {
                continue;
            }
            let t = Instant::now();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                make_thumb(&job, cache.as_deref(), &cameras_dir)
            }));
            let result = match result {
                Ok(r) => r,
                Err(payload) => Err(format!("stopped: {}", crate::worker::panic_message(&payload))),
            };
            let r = ThumbResult {
                generation: job.generation,
                path: job.path,
                ask: job.ask,
                result,
                ms: t.elapsed().as_millis(),
            };
            if results.send(r).is_err() {
                return;
            }
            window.request_repaint();
        }
    })?;
    Ok((tx, rx))
}

/// Cache hit, or decode and bin the file and cache the result. An
/// X-Trans RAF still in the listing gets the camera's JPEG.
fn make_thumb(job: &ThumbJob, cache: Option<&Path>, cameras_dir: &Path) -> Result<(Thumb, Meta), String> {
    let key = cache_key(&job.path, job.size, job.modified);
    if let Some(hit) = cache.and_then(|d| cache_load(d, &key)) {
        return Ok(hit);
    }
    if let Some(head) = crate::fuji::head(&job.path) {
        let thumb = crate::fuji::camera_jpeg(&job.path, THUMB_LONG_EDGE)?;
        let meta = Meta {
            make: head.make,
            model: head.model,
            exposure: head.exposure,
            width: head.width,
            height: head.height,
            xtrans: true,
        };
        if let Some(d) = cache {
            cache_store(d, &key, &thumb, &meta);
        }
        return Ok((thumb, meta));
    }
    // A header can state a frame whose 16-bit samples alone are more than
    // half the free memory. Reading those samples is the allocation the
    // open path refuses, and the tile is the failure mark.
    if let Ok((w, h)) = mimizan_core::decode::stated_size(&job.path) {
        let samples = (w as u64).saturating_mul(h as u64).saturating_mul(2);
        let free = crate::worker::available_memory();
        if free > 0 && samples > free / 2 {
            let name = job
                .path
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or(std::borrow::Cow::Borrowed("the file"));
            return Err(format!(
                "{name} states {w}x{h}, and its 16-bit samples alone are more than half the free memory"
            ));
        }
    }
    // A 6×6 mosaic is not demosaiced for the tile: that is the half
    // minute and the memory of an open, for every file of the folder. Its
    // cells of one tile are binned like any mosaic, and the samples read
    // are the ones the check above counted.
    let mosaic = mimizan_cli::xtrans_dng::is_mosaic(&job.path);
    let (frame, (width, height)) = mimizan_cli::xtrans_dng::open_small(&job.path)?;
    let wb = frame.wb_as_shot.unwrap_or([1.0; 3]);
    let weights = CameraFile::find(cameras_dir, &frame.clean_make, &frame.clean_model)
        .and_then(|p| CameraFile::load(&p).ok())
        .map(|c| c.weights_balanced(wb))
        .unwrap_or_default();
    let thumb = binned(&frame, weights, &browser_plate(&frame), wb, THUMB_LONG_EDGE);
    let meta = Meta {
        make: frame.clean_make.clone(),
        model: frame.clean_model.clone(),
        exposure: frame.exposure.clone(),
        width,
        height,
        xtrans: mosaic,
    };
    if let Some(d) = cache {
        cache_store(d, &key, &thumb, &meta);
    }
    Ok((thumb, meta))
}

/// `picture` turned upright by a TIFF orientation (1..=8). An unknown
/// value leaves the stored pixels, which is how an untagged preview is shown.
#[cfg(test)]
fn turn_preview(mut picture: image::DynamicImage, orientation: u16) -> image::DynamicImage {
    let Some(turn) = u8::try_from(orientation).ok().and_then(image::metadata::Orientation::from_exif) else {
        return picture;
    };
    picture.apply_orientation(turn);
    picture
}

/// `picture` fitted so its long side is at most `long_edge`, as grey and
/// as colour. The grey is the same weights the camera JPEG uses.
#[cfg(test)]
fn thumb_from_image(mut picture: image::DynamicImage, long_edge: usize) -> Thumb {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let long = w.max(h).max(1);
    let edge = long_edge.max(1);
    if long > edge {
        let tw = (w * edge / long).max(1) as u32;
        let th = (h * edge / long).max(1) as u32;
        picture = picture.resize(tw, th, image::imageops::FilterType::Triangle);
    }
    let rgb_img = picture.into_rgb8();
    let (width, height) = (rgb_img.width() as usize, rgb_img.height() as usize);
    let rgb = rgb_img.into_raw();
    let mut gray = vec![0u8; width * height];
    for (g, px) in gray.iter_mut().zip(rgb.as_chunks::<3>().0) {
        *g =
            (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])).round() as u8;
    }
    Thumb { width, height, gray, rgb }
}

// ---------------------------------------------------------------------------
// Settings that survive a restart

/// The ruler of the Print window: what its lengths are shown and typed
/// in. The recipe keeps inches and millimetres whatever the ruler says.
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Ruler {
    /// Centimetres for the picture, millimetres for the rings.
    #[default]
    Metric,
    /// Inches for both.
    Imperial,
    /// Pixels at the print's dpi for both.
    Pixels,
}

impl Ruler {
    pub const ALL: [Ruler; 3] = [Ruler::Metric, Ruler::Imperial, Ruler::Pixels];

    /// The label on the switch.
    pub fn name(self) -> &'static str {
        match self {
            Ruler::Metric => "cm",
            Ruler::Imperial => "in",
            Ruler::Pixels => "px",
        }
    }
}

/// The file the Export button writes. A setting of the program, not of
/// the recipe: the recipe is the development, the format is the export's.
/// The sheet is the same either way; only the container differs. The
/// TIFF's depth and a grey sheet as RGB are two more settings beside it
/// (`Persisted::tiff_eight_bit`, `Persisted::grey_as_rgb`).
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    /// TIFF of 16 or 8 bits, the recipe in the description, the ICC
    /// profile embedded.
    #[default]
    Tiff,
    /// 8-bit JPEG at quality 100, the same ICC profile embedded, no
    /// chroma subsampling.
    Jpeg,
}

impl ExportFormat {
    /// The extension a name without one is given.
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Tiff => "tif",
            ExportFormat::Jpeg => "jpg",
        }
    }
}

/// `gui.json`. Every field has a default, so a file from an older or newer
/// version still loads.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Persisted {
    pub folder: Option<PathBuf>,
    pub sort: Sort,
    /// Thumbnails shown as negatives (the film), not as the print, in the
    /// monochrome process. `None` means yes.
    #[serde(alias = "strip_negative")]
    pub thumb_negative: Option<bool>,
    /// The same for the plate: inverted colour (a colour negative without
    /// its mask) or the slide. `None` means the slide.
    #[serde(alias = "strip_negative_plate")]
    pub thumb_negative_plate: Option<bool>,
    /// Docked windows open: 0 Negative, 1 Print, 2 Enlarger. `None` means all.
    pub panels: Option<[bool; 3]>,
    /// The quick guide stands in the Negative window while a picture is
    /// open. `None` on a fresh install means yes: it stays beside the
    /// first pictures until it is put away once.
    pub guide: Option<bool>,
    /// The process a file opens in when it has no recipe: the plate
    /// (`true`) or the monochrome negative. `None` means monochrome.
    pub plate: Option<bool>,
    /// Bayer files open through AMaZE, computed as the file opens, with
    /// no DNG. `None` means off.
    pub bayer_amaze: Option<bool>,
    /// Bayer files open through RCD, computed as the file opens, with
    /// no DNG. `None` means off. AMaZE, RCD, LMMSE, DCB and DHT are one choice.
    pub bayer_rcd: Option<bool>,
    /// Bayer files open through LMMSE, computed as the file opens, with
    /// no DNG. `None` means off.
    pub bayer_lmmse: Option<bool>,
    /// Bayer files open through DCB, computed as the file opens, with
    /// no DNG. `None` means off.
    pub bayer_dcb: Option<bool>,
    /// Bayer files open through DHT, computed as the file opens, with
    /// no DNG. `None` means off.
    pub bayer_dht: Option<bool>,
    /// A Bayer file is the separation. Kept so an older settings file
    /// still reads. The window does not offer it as a switch.
    pub pixel_sharp: Option<bool>,
    /// The bands a Bayer file without a development of its own is
    /// separated with. `None` means the default ones. Older settings
    /// named `pixel-sharp`; that word still reads, and it is the default
    /// set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bands: Option<mimizan_core::dubois::Bands>,
    /// The chroma-noise gate last chosen. `None` means off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chroma_noise: Option<bool>,
    /// Correct lens distortion. `None` means off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distortion: Option<bool>,
    /// X-Trans opens through Markesteijn. `None` means the program's own demosaic.
    pub xtrans_markesteijn: Option<bool>,
    /// 1 or 3. `None` means the 3-pass.
    pub xtrans_passes: Option<u8>,
    /// False-colour steps, 0 to 5. `None` means none.
    pub xtrans_suppression: Option<u8>,
    /// The program's own X-Trans demosaic works on the graphics card
    /// where one answers. `None` means on the processor.
    pub xtrans_card: Option<bool>,
    /// Moves of the paper strip that changed the grade or the exposure.
    /// The sentence in the strip stays while this is under three. A new
    /// install has none of them.
    pub grade_moves: u8,
    /// The plate's taking filters and primaries last used.
    pub plate_filters: Option<PlateFilters>,
    pub plate_space: Option<PlateSpace>,
    /// The Print window's ruler. `None` means metric.
    pub ruler: Option<Ruler>,
    /// The file the Export button writes. `None` means TIFF.
    pub format: Option<ExportFormat>,
    /// The exported TIFF has 8 bits a sample, not 16. `None` means 16.
    pub tiff_eight_bit: Option<bool>,
    /// A grey print is written as RGB with three equal channels, in sRGB.
    /// `None` means one grey channel.
    pub grey_as_rgb: Option<bool>,
    /// The sheet's two sides are typed apart instead of one following the
    /// picture's proportion. `None` means the sheet follows the picture.
    pub sheet_free: Option<bool>,
    /// The dodging brush: the hand and the card as last set. `None` on a
    /// fresh install means the defaults, and that the brush is still to
    /// be set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush: Option<crate::brush::Brush>,
    /// The spotting brush's diameter, in pixels of the negative. `None`
    /// on a fresh install means the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_px: Option<f64>,
    /// Security-scoped bookmark for the folder opened on macOS. Absent on
    /// Linux and Windows, and on a Mac build that is not sandboxed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_bookmark: Option<Vec<u8>>,
}

/// `$XDG_CONFIG_HOME/mimizan/gui.json`, `%APPDATA%/mimizan/gui.json`, or
/// `~/.config/mimizan/gui.json`.
fn config_path() -> Option<PathBuf> {
    Some(mimizan_core::home::settings_dir()?.join("gui.json"))
}

/// What [`Persisted::load`] read from `gui.json`.
pub struct ReadSettings {
    pub settings: Persisted,
    /// The file that holds settings this run must not write over. Bytes
    /// that were not a JSON object, or a file that is there and could not
    /// be read. Absent when `gui.json` was missing, or it was a JSON object.
    pub unread: Option<PathBuf>,
}

/// Where a settings file that is not a JSON object was left.
enum UnreadKept {
    /// The bytes were renamed to `gui.json.unread`.
    Moved(PathBuf),
    /// Both files stay. `gui.json.unread` was already a file, or the
    /// rename did not succeed, so the bytes are still in `gui.json`.
    Left(PathBuf),
}

impl UnreadKept {
    fn path(self) -> PathBuf {
        match self {
            UnreadKept::Moved(path) | UnreadKept::Left(path) => path,
        }
    }
}

/// `true` when `bytes` are one JSON object. An array, a bare value, and
/// bytes that are not JSON are not.
fn is_json_object(bytes: &[u8]) -> bool {
    matches!(serde_json::from_slice::<serde_json::Value>(bytes), Ok(serde_json::Value::Object(_)))
}

/// Move `path` to the same name with `.unread` when that name is free.
/// When `gui.json.unread` is already a file, leave both: the bytes
/// already kept there are not replaced, and neither is the file that
/// could not be read.
fn keep_unread(path: &Path) -> UnreadKept {
    let mut name = path.as_os_str().to_owned();
    name.push(".unread");
    let aside = PathBuf::from(name);
    if aside.is_file() {
        return UnreadKept::Left(path.to_path_buf());
    }
    match std::fs::rename(path, &aside) {
        Ok(()) => UnreadKept::Moved(aside),
        Err(_) => UnreadKept::Left(path.to_path_buf()),
    }
}

/// The settings in `path`. A missing file is the defaults. A JSON object
/// is read, and a value this version cannot read is left at its default.
/// Bytes that are not a JSON object are the defaults for this run, and
/// the file is kept: moved aside when `gui.json.unread` is free, left in
/// place when it is not. A file that is there and cannot be read is left
/// where it is, and this run does not write over it.
fn read_settings(path: &Path) -> ReadSettings {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return ReadSettings { settings: Persisted::default(), unread: None };
        }
        Err(_) => {
            return ReadSettings { settings: Persisted::default(), unread: Some(path.to_path_buf()) };
        }
    };
    if is_json_object(&bytes) {
        return ReadSettings { settings: Persisted::from_json(&bytes), unread: None };
    }
    ReadSettings { settings: Persisted::default(), unread: Some(keep_unread(path).path()) }
}

impl Persisted {
    /// The saved settings. A missing file is the defaults, and the window
    /// may write. A JSON object is read as [`Self::from_json`] reads it.
    /// Bytes that are not a JSON object are the defaults for this run.
    /// They are moved to `gui.json.unread` when that name is free, and
    /// left in `gui.json` when it is not. A file that is there and cannot
    /// be read stays where it is. `unread` names the file this run does
    /// not write over.
    pub fn load() -> ReadSettings {
        match config_path() {
            Some(path) => read_settings(&path),
            None => ReadSettings { settings: Self::default(), unread: None },
        }
    }

    /// The settings in `bytes`. A value this version cannot read (from a
    /// newer one, or a key edited by hand) is left at its default and the
    /// others are kept. Bytes that are not a JSON object are the defaults.
    fn from_json(bytes: &[u8]) -> Self {
        if let Ok(all) = serde_json::from_slice(bytes) {
            return all;
        }
        let Ok(serde_json::Value::Object(mut settings)) = serde_json::from_slice(bytes) else {
            return Self::default();
        };
        settings.retain(|name, value| {
            let alone = serde_json::Map::from_iter([(name.clone(), value.clone())]);
            serde_json::from_value::<Self>(serde_json::Value::Object(alone)).is_ok()
        });
        serde_json::from_value(serde_json::Value::Object(settings)).unwrap_or_default()
    }

    /// Write the settings; a failure is silent (read-only home, no config dir).
    pub fn save(&self) {
        let Some(p) = config_path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_vec_pretty(self) {
            let _ = mimizan_core::outfile::write_bytes(&p, &s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuji::{test_dng, test_raf};
    use crate::worker::REFUSE_SPAWN;

    #[test]
    fn failed_folder_threads_disconnect_and_wake_the_window() {
        let ctx = egui::Context::default();
        let (tx, wake) = channel();
        ctx.set_request_repaint_callback(move |_| {
            let _ = tx.send(());
        });
        for listing in [true, false] {
            // Let the initial paints settle before asking the worker.
            for _ in 0..3 {
                ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
            }
            wake.try_iter().for_each(drop);
            REFUSE_SPAWN.set(true);
            if listing {
                let rx = list(1, "folder".into(), Sort::Name, ctx.clone());
                assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
            } else {
                let rx = count_raws(1, vec!["folder".into()], ctx.clone());
                assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
            }
            REFUSE_SPAWN.set(false);
            assert!(wake.try_recv().is_ok());
        }
    }

    #[test]
    fn a_failed_thumbnail_thread_settles_only_the_tiles_that_asked() {
        let dir = crate::worker::Scratch::new(&std::env::temp_dir()).unwrap();
        for name in ["one.NEF", "two.NEF"] {
            std::fs::write(dir.0.join(name), b"raw").unwrap();
        }
        let mut folder = Folder::scan(&dir.0, Sort::Name, 7).unwrap();
        let jobs = folder
            .entries
            .iter()
            .map(|e| ThumbJob {
                generation: folder.generation,
                path: e.path.clone(),
                size: e.size,
                modified: e.modified,
                ask: e.ask,
            })
            .collect();
        REFUSE_SPAWN.set(true);
        let mut thumbs = Thumbs::spawn(egui::Context::default(), PathBuf::new());
        thumbs.want(jobs);
        REFUSE_SPAWN.set(false);
        folder.entries[1].ask = folder.next_ask();
        let replies = thumbs.poll();
        assert_eq!(replies.len(), 2);
        for reply in replies {
            assert!(reply.result.is_err());
            folder.take_thumb(reply);
        }
        assert_eq!(folder.entries[0].state, ThumbState::Failed);
        assert_eq!(folder.entries[1].state, ThumbState::Pending);
        thumbs.want(Vec::new());
        assert!(thumbs.poll().is_empty());
    }

    #[test]
    fn a_scan_pairs_before_any_thumbnails_and_counts_pictures() {
        let dir = crate::worker::Scratch::new(&std::env::temp_dir()).unwrap();
        let dir = &dir.0;
        for stem in ["one", "two", "unconverted", "foreign", "broken", "bayer", "short"] {
            let mut raf = test_raf();
            match stem {
                "bayer" => raf[112..114].copy_from_slice(&0x0130u16.to_be_bytes()),
                "short" => raf.truncate(155),
                _ => {}
            }
            std::fs::write(dir.join(format!("{stem}.RaF")), raf).unwrap();
        }
        for stem in ["one", "two", "standalone", "bayer", "short"] {
            std::fs::write(dir.join(format!("{stem}.dNG")), test_dng()).unwrap();
        }
        std::fs::write(dir.join("broken.dng"), b"II*").unwrap();
        std::fs::write(dir.join("foreign.DNG"), crate::software::tiff_with_software("Other")).unwrap();
        std::fs::create_dir(dir.join("folder.dng")).unwrap();
        for sort in Sort::ALL {
            let folder = Folder::scan(dir, sort, 1).unwrap();
            assert_eq!(folder.entries.len(), 12);
            assert_eq!(picture_count(dir).unwrap(), folder.entries.len());
            assert!(folder.entries.iter().all(|e| e.state == ThumbState::Pending));
            assert_eq!(folder.entries.iter().filter(|e| e.original.is_some()).count(), 2);
            for stem in ["one", "two"] {
                let raf = dir.join(format!("{stem}.RaF"));
                let dng = dir.join(format!("{stem}.dNG"));
                assert!(folder.index_of(&raf).is_none());
                assert_eq!(folder.entries[folder.index_of(&dng).unwrap()].original.as_ref(), Some(&raf));
                assert!(raf.is_file());
            }
            for stem in ["foreign", "broken", "unconverted", "bayer", "short"] {
                assert!(folder.index_of(&dir.join(format!("{stem}.RaF"))).is_some());
            }
        }
        let raf = dir.join("one.RaF");
        let dng = dir.join("one.dNG");
        for extra in [dir.join("one.DNG"), dir.join("one.raf")] {
            // Even on case-insensitive volumes we can model ambiguous names.
            assert!(crate::fuji::pairs([raf.as_path(), &dng, &extra].into_iter()).is_empty());
        }
    }

    #[test]
    fn natural_order_counts_digits() {
        let mut v = vec!["DSC_10.NEF", "DSC_9.NEF", "dsc_100.nef", "a.dng", "DSC_009.NEF"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a.dng", "DSC_9.NEF", "DSC_009.NEF", "DSC_10.NEF", "dsc_100.nef"]);
        // Digit runs longer than any machine integer still order by value.
        let long_a = format!("x{}.nef", "9".repeat(60));
        let long_b = format!("x1{}.nef", "0".repeat(60));
        assert_eq!(natural_cmp(&long_a, &long_b), std::cmp::Ordering::Less);
        assert_eq!(natural_cmp(&long_b, &long_a), std::cmp::Ordering::Greater);
        assert_eq!(natural_cmp("a0", "a00"), std::cmp::Ordering::Equal);
    }

    /// What a listing keeps: a RAW, a link to one, a folder and a link to
    /// a folder. A JPEG, a hidden `._` file and a hidden folder are left out.
    #[test]
    fn a_listing_keeps_raws_folders_and_what_a_link_points_to() {
        let dir = std::env::temp_dir().join(format!("mimizan-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let raw = dir.join("photo.NEF");
        std::fs::write(&raw, b"raw-bytes").unwrap();
        std::fs::write(dir.join("note.jpg"), b"jpeg").unwrap();
        std::fs::write(dir.join("._X.NEF"), b"apple").unwrap();
        std::fs::create_dir(dir.join("album")).unwrap();
        std::fs::create_dir(dir.join(".hidden")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("photo.NEF", dir.join("link.NEF")).unwrap();
            std::os::unix::fs::symlink("album", dir.join("linked")).unwrap();
        }
        let folder = Folder::scan(&dir, Sort::Name, 1).unwrap();
        let names: Vec<&str> = folder.entries.iter().map(|e| e.name.as_str()).collect();
        let dirs: Vec<&str> = folder.subdirs.iter().map(|d| d.name.as_str()).collect();
        #[cfg(unix)]
        {
            assert_eq!(names, ["link.NEF", "photo.NEF"]);
            assert_eq!(dirs, ["album", "linked"]);
            let link = folder.entries.iter().find(|e| e.name == "link.NEF").unwrap();
            assert_eq!(link.size, b"raw-bytes".len() as u64);
        }
        #[cfg(not(unix))]
        {
            assert_eq!(names, ["photo.NEF"]);
            assert_eq!(dirs, ["album"]);
        }
        let photo = folder.entries.iter().find(|e| e.name == "photo.NEF").unwrap();
        assert_eq!(photo.size, b"raw-bytes".len() as u64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn raw_extensions_are_case_insensitive() {
        assert!(is_raw(Path::new("x/DSC.NEF")));
        assert!(is_raw(Path::new("x/a.dng")));
        assert!(!is_raw(Path::new("x/a.jpg")));
        assert!(!is_raw(Path::new("x/noext")));
    }

    /// A file the Finder wrote beside a RAW on a card (`._DSC_1.NEF`) has
    /// the RAW's extension and none of its pixels.
    #[test]
    fn a_hidden_file_is_no_raw() {
        assert!(!is_raw(Path::new("x/._DSC_1.NEF")));
        assert!(!is_raw(Path::new("x/.hidden.dng")));
        assert!(is_raw(Path::new(".hidden/DSC_1.NEF")));
    }

    /// One value this version cannot read (written by a newer one, or by
    /// hand) costs that setting, not the folder and the windows with it.
    #[test]
    fn one_unreadable_setting_leaves_the_others() {
        let json = br#"{
            "folder": "/photos/2026",
            "sort": "by-moon",
            "strip": false,
            "strip_negative": false,
            "strip_negative_plate": true,
            "panels": [true, false, true],
            "strip_height": "tall",
            "brush": { "tool": "hand" },
            "a_setting_of_tomorrow": 3
        }"#;
        let p = Persisted::from_json(json);
        assert_eq!(p.folder, Some(PathBuf::from("/photos/2026")));
        assert_eq!(p.thumb_negative, Some(false));
        assert_eq!(p.thumb_negative_plate, Some(true));
        assert_eq!(p.panels, Some([true, false, true]));
        assert_eq!(p.sort, Sort::default());
        let saved = serde_json::to_value(&p).unwrap();
        assert!(saved.get("strip").is_none() && saved.get("strip_height").is_none());
        assert_eq!(Persisted::from_json(&serde_json::to_vec(&p).unwrap()), p);
        assert_eq!(p.brush, None);
        assert_eq!(p.grade_moves, 0);
        assert_eq!(Persisted::from_json(br#"{"grade_moves": 3}"#).grade_moves, 3);
        let kept = Persisted::from_json(br#"{"bands": "default", "grade_moves": 3}"#);
        assert_eq!((kept.bands, kept.grade_moves), (Some(mimizan_core::dubois::Bands::Default), 3));
        assert_eq!(
            Persisted::from_json(br#"{"bands": "compromise", "grade_moves": 3}"#).bands,
            Some(mimizan_core::dubois::Bands::Default)
        );
        assert_eq!(
            Persisted::from_json(br#"{"bands": "open", "grade_moves": 3}"#).bands,
            Some(mimizan_core::dubois::Bands::Default)
        );
        assert_eq!(
            Persisted::from_json(br#"{"bands": "pixel-sharp", "grade_moves": 3}"#).bands,
            Some(mimizan_core::dubois::Bands::Default)
        );
        assert_eq!(Persisted::from_json(br#"{"bands": "auto", "grade_moves": 3}"#).bands, None);
        assert_eq!(Persisted::from_json(br#"{"bands": "wider", "grade_moves": 3}"#).bands, None);
        assert_eq!(Persisted::from_json(br#"{"chroma_noise": true}"#).chroma_noise, Some(true));
        assert_eq!(Persisted::from_json(br#"{}"#).chroma_noise, None);
        // What is whole reads as before, and what is no JSON is the defaults.
        let whole = Persisted {
            folder: Some("/a".into()),
            ruler: Some(Ruler::default()),
            tiff_eight_bit: Some(true),
            grey_as_rgb: Some(true),
            sheet_free: Some(true),
            ..Persisted::default()
        };
        assert_eq!(Persisted::from_json(&serde_json::to_vec(&whole).unwrap()), whole);
        // A file from before the print service's settings: the archive's
        // file and the sheet in the picture's proportion.
        let older = Persisted::from_json(br#"{"format": "jpeg", "ruler": "pixels"}"#);
        assert_eq!(older.format, Some(ExportFormat::Jpeg));
        assert_eq!((older.tiff_eight_bit, older.grey_as_rgb, older.sheet_free), (None, None, None));
        assert_eq!(Persisted::from_json(b"not json"), Persisted::default());
        assert_eq!(Persisted::from_json(b"[1, 2]"), Persisted::default());
    }

    /// `{` is not an object, so it moves to `gui.json.unread` when that
    /// name is free and stays in `gui.json` when the name is taken. An
    /// object is read and left where it is, including one key this
    /// version does not know. A missing file is the defaults, and nothing
    /// is written beside it.
    #[test]
    fn settings_that_are_not_json_are_kept_and_an_object_is_read() {
        let dir = std::env::temp_dir().join(format!("mimizan-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("gui.json");
        let aside = dir.join("gui.json.unread");

        let missing = read_settings(&dir.join("absent.json"));
        assert_eq!(missing.settings, Persisted::default());
        assert!(missing.unread.is_none());
        assert!(!aside.exists());

        std::fs::write(&path, b"{").unwrap();
        let moved = read_settings(&path);
        assert_eq!(moved.settings, Persisted::default());
        assert_eq!(moved.unread.as_deref(), Some(aside.as_path()));
        assert!(!path.exists());
        assert_eq!(std::fs::read(&aside).unwrap(), b"{");

        std::fs::write(&path, b"{").unwrap();
        let left = read_settings(&path);
        assert_eq!(left.settings, Persisted::default());
        assert_eq!(left.unread.as_deref(), Some(path.as_path()));
        assert_eq!(std::fs::read(&path).unwrap(), b"{");
        assert_eq!(std::fs::read(&aside).unwrap(), b"{");

        let object = br#"{"folder": "/photos", "strip": false, "a_setting_of_tomorrow": 1}"#;
        std::fs::write(&path, object).unwrap();
        let read = read_settings(&path);
        assert_eq!(read.settings.folder, Some(PathBuf::from("/photos")));
        assert!(read.unread.is_none());
        assert_eq!(std::fs::read(&path).unwrap(), object);
        assert_eq!(std::fs::read(&aside).unwrap(), b"{");

        // A path that is there and cannot be read stays, and this run
        // does not write over it. A directory is not a file of settings.
        let blocked = dir.join("blocked.json");
        std::fs::create_dir(&blocked).unwrap();
        let unread = read_settings(&blocked);
        assert_eq!(unread.settings, Persisted::default());
        assert_eq!(unread.unread.as_deref(), Some(blocked.as_path()));
        assert!(blocked.is_dir());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Orientation 6 turns the stored preview a quarter clockwise: a 2×3
    /// picture becomes 3×2, and the top-left pixel is the top-right one.
    #[test]
    fn a_portrait_preview_stands_up() {
        let picture = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(2, 3, |x, y| {
            image::Rgb([if (x, y) == (0, 0) { 200 } else { 10 }, 0, 0])
        }));
        let turned = turn_preview(picture, 6);
        assert_eq!((turned.width(), turned.height()), (3, 2));
        assert_eq!(turned.to_rgb8().get_pixel(2, 0).0, [200, 0, 0]);
        assert_eq!(turned.to_rgb8().get_pixel(0, 0).0, [10, 0, 0]);
        let flat =
            image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(2, 3, |_, _| image::Rgb([1, 2, 3])));
        let stayed = turn_preview(flat, 1);
        assert_eq!((stayed.width(), stayed.height()), (2, 3));
    }

    #[test]
    fn a_preview_is_shrunk_to_the_strip_and_keeps_its_grey() {
        let picture = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(8, 4, |x, _| {
            image::Rgb([if x < 4 { 220 } else { 10 }, 20, 30])
        }));
        let thumb = thumb_from_image(picture, 4);
        assert_eq!(thumb.width.max(thumb.height), 4);
        assert_eq!(thumb.gray.len(), thumb.width * thumb.height);
        assert_eq!(thumb.rgb.len(), 3 * thumb.gray.len());
        assert!(thumb.rgb[0] > thumb.rgb[thumb.rgb.len() - 3]);
    }

    #[test]
    fn cache_key_changes_with_the_file() {
        let t = SystemTime::UNIX_EPOCH;
        let a = cache_key(Path::new("/a.nef"), 10, t);
        assert_eq!(a, cache_key(Path::new("/a.nef"), 10, t));
        assert_ne!(a, cache_key(Path::new("/b.nef"), 10, t));
        assert_ne!(a, cache_key(Path::new("/a.nef"), 11, t));
        assert_ne!(a, cache_key(Path::new("/a.nef"), 10, t + std::time::Duration::from_secs(1)));
    }

    /// A list that names a file again is not a second job; a tile the
    /// sheet let go is one, and so is the same file in a new scan.
    #[test]
    fn a_thumbnail_is_made_once_and_again_when_it_was_let_go() {
        let job = |generation, name: &str, ask| ThumbJob {
            generation,
            path: PathBuf::from(name),
            size: 1,
            modified: SystemTime::UNIX_EPOCH,
            ask,
        };
        let mut made = Made::default();
        made.scan(1);
        assert!(made.first(&job(1, "a.nef", 0)));
        assert!(made.first(&job(1, "b.nef", 0)));
        // The next list still names both: neither is made twice.
        made.scan(1);
        assert!(!made.first(&job(1, "a.nef", 0)));
        assert!(!made.first(&job(1, "b.nef", 0)));
        // `a` scrolled far away, lost its pixels and came back.
        assert!(made.first(&job(1, "a.nef", 1)));
        assert!(!made.first(&job(1, "a.nef", 1)));
        assert!(!made.first(&job(1, "b.nef", 0)));
        // The folder read anew: every file is made for the new scan.
        made.scan(2);
        assert!(made.first(&job(2, "a.nef", 0)));
        assert!(made.first(&job(2, "b.nef", 0)));
    }

    #[test]
    fn refresh_preserves_tooltips_only_for_the_same_file_version() {
        let dir = crate::worker::Scratch::new(&std::env::temp_dir()).unwrap();
        let raf = dir.0.join("frame.RAF");
        let dng = dir.0.join("frame.dng");
        std::fs::write(&raf, test_raf()).unwrap();
        std::fs::write(&dng, test_dng()).unwrap();
        let mut first = Folder::scan(&dir.0, Sort::Name, 1).unwrap();
        first.entries[0].meta = Some(Meta {
            make: "Fuji".into(),
            model: "X-T3".into(),
            exposure: Exposure::default(),
            width: 6000,
            height: 4000,
            xtrans: false,
        });
        let mut next = Folder::scan(&dir.0, Sort::Date, 2).unwrap();
        next.inherit_metadata(&mut first);
        assert_eq!(next.entries[0].meta.as_ref().unwrap().model, "X-T3");
        assert_eq!(next.entries[0].original.as_ref(), Some(&raf));
        let mut changed = Folder::scan(&dir.0, Sort::Name, 3).unwrap();
        changed.entries[0].size += 1;
        changed.inherit_metadata(&mut next);
        assert!(changed.entries[0].meta.is_none());
    }

    #[test]
    fn a_conversion_is_atomic_and_idempotent_even_if_the_raf_tile_has_gone() {
        let dir = crate::worker::Scratch::new(&std::env::temp_dir()).unwrap();
        let dir = &dir.0;
        let raf = dir.join("a.RAF");
        let dng = dir.join("a.dng");
        std::fs::write(&raf, test_raf()).unwrap();
        std::fs::write(dir.join("b.NEF"), b"raw").unwrap();
        let mut folder = Folder::scan(dir, Sort::Name, 1).unwrap();
        assert!(!folder.show_instead(&raf, &dng, Sort::Name));
        assert_eq!(folder.entries[0].path, raf);
        std::fs::write(&dng, test_dng()).unwrap();
        let late = |path: &Path| ThumbResult {
            generation: 1,
            path: path.to_owned(),
            ask: 0,
            result: Err("late".into()),
            ms: 1,
        };
        folder.take_thumb(late(&raf));
        assert_eq!(folder.entries.len(), 2);
        folder.entries.remove(0);
        assert!(!folder.show_instead(&dir.join("b.RAF"), &dng, Sort::Name));
        let mut other = Folder::scan(&dir.join("."), Sort::Name, 2).unwrap();
        other.path = dir.join("elsewhere");
        assert!(!other.show_instead(&raf, &dng, Sort::Name));
        assert!(folder.show_instead(&raf, &dng, Sort::Name));
        assert_eq!(folder.entries[0].path, dng);
        assert_eq!(folder.entries[0].original.as_ref(), Some(&raf));
        let ask = folder.entries[0].ask;
        assert_ne!(ask, 0);
        folder.take_thumb(late(&raf));
        folder.take_thumb(late(&dng));
        assert_eq!(folder.entries[0].state, ThumbState::Pending);
        assert!(folder.show_instead(&raf, &dng, Sort::Name));
        assert_eq!(folder.entries.len(), 2);
        assert_eq!(folder.entries[0].ask, ask);
        // A rewrite of the same path is a different thumbnail request.
        let mut rewritten = test_dng();
        rewritten.push(0);
        std::fs::write(&dng, rewritten).unwrap();
        assert!(folder.show_instead(&raf, &dng, Sort::Name));
        assert_ne!(folder.entries[0].ask, ask);
        assert_eq!(folder.entries.len(), 2);
    }

    #[test]
    fn a_verbatim_windows_path_is_a_drive_path() {
        assert_eq!(without_verbatim_prefix(Path::new(r"\\?\C:\Users")), PathBuf::from(r"C:\Users"));
        assert_eq!(without_verbatim_prefix(Path::new(r"\\?\UNC\nas\photos")), PathBuf::from(r"\\nas\photos"));
        assert_eq!(without_verbatim_prefix(Path::new("/home/dragan")), PathBuf::from("/home/dragan"));
    }

    /// The thread lists the folder it was asked for. A `.mimizan.dng`
    /// is a file of the folder, the same as any other DNG.
    #[test]
    fn a_listing_thread_sends_the_folder_it_was_asked_for() {
        let dir = std::env::temp_dir().join(format!("mimizan-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("a.NEF"), b"raw").unwrap();
        std::fs::write(dir.join("a.mimizan.dng"), b"dng").unwrap();
        std::fs::write(dir.join("note.jpg"), b"jpeg").unwrap();
        let rx = list(7, dir.clone(), Sort::Name, egui::Context::default());
        let listed = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(listing_is_current(listed.generation, 7, &listed.asked, Some(&dir)));
        assert_eq!(listed.asked, dir);
        let folder = listed.result.unwrap();
        let mut names: Vec<&str> = folder.entries.iter().map(|e| e.name.as_str()).collect();
        names.sort();
        assert_eq!(names, vec!["a.NEF", "a.mimizan.dng"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_older_listing_is_not_the_folder_now() {
        let photos = Path::new("/photos");
        let other = Path::new("/other");
        assert!(!listing_is_current(1, 2, photos, Some(photos)));
        assert!(listing_is_current(2, 2, photos, Some(photos)));
        assert!(!listing_is_current(2, 2, photos, Some(other)));
        assert!(!listing_is_current(2, 2, photos, None));
    }

    /// A quit stores the folder on screen, or the one the file already
    /// named. A path that was asked for and has not been read is not it.
    #[test]
    fn a_quit_stores_the_folder_on_screen_or_the_one_already_named() {
        let open = Path::new("/photos/canon");
        let stored = Path::new("/photos");
        assert_eq!(folder_to_store(Some(open), Some(stored)).as_deref(), Some(open));
        assert_eq!(folder_to_store(None, Some(stored)).as_deref(), Some(stored));
        assert_eq!(folder_to_store(None, None), None);
    }

    /// A screen on `/photos`, asked for `/photos/lost+found`, still shows
    /// `/photos` when that folder cannot be read. It is no longer asking,
    /// and the settings are not marked. A screen showing nothing stays
    /// empty and does not mark them either.
    #[test]
    fn a_folder_that_cannot_be_read_leaves_the_one_on_screen() {
        let photos = Path::new("/photos");
        let lost = Path::new("/photos/lost+found");
        let kept = failed_read(Some(photos), Some(lost));
        assert_eq!(kept.shown.as_deref(), Some(photos));
        assert_eq!(kept.asked, None);
        assert!(!kept.mark);
        let empty = failed_read(None, Some(lost));
        assert_eq!(empty.shown, None);
        assert_eq!(empty.asked, None);
        assert!(!empty.mark);
    }

    #[test]
    fn a_file_in_the_folder_being_read_does_not_ask_for_it_again() {
        let canon = Path::new("/photos/canon");
        let asked = Path::new("/photos");
        assert!(folder_is_asked(Some(canon), Some(asked), canon));
        assert!(folder_is_asked(None, Some(asked), asked));
        assert!(!folder_is_asked(None, Some(asked), canon));
        assert!(!folder_is_asked(None, None, asked));
    }
}
