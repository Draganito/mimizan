//! The contact sheet's index. Nothing here asks for a thumbnail or changes
//! the order of the strip. Results are folder indices, never tile numbers.

use crate::browser::{self, Entry, Folder, Meta};
use mimizan_core::decode::Exposure;
use mimizan_core::film::FilmKind;
use mimizan_core::recipe::Recipe;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Medium {
    Bw,
    Colour,
    Digital,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mark {
    pub stars: u8,
    pub picked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Filter {
    pub query: String,
    pub edited: Option<bool>,
    pub medium: Option<Medium>,
    pub min_stars: u8,
    pub picked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Match {
    Yes,
    No,
    Pending,
}

impl Filter {
    pub fn active(&self) -> bool {
        !self.query.trim().is_empty() || self.needs_recipe() || self.picked || self.min_stars > 0
    }

    fn needs_recipe(&self) -> bool {
        self.edited.is_some() || self.medium.is_some()
    }

    fn matches(&self, row: &Row, terms: &[&str], recipes: bool, metadata: bool) -> Match {
        let mark = row.mark();
        if mark.stars < self.min_stars || (self.picked && !mark.picked) {
            return Match::No;
        }
        // A known exclusion wins even while another field is being read.
        let mut result = Match::Yes;
        if self.needs_recipe() {
            if let Some(recipe) = row.recipe {
                if self.edited.is_some_and(|edit| recipe.edited != Some(edit))
                    || self.medium.is_some_and(|medium| recipe.medium != Some(medium))
                {
                    return Match::No;
                }
            } else if recipes {
                result = Match::Pending;
            } else {
                return Match::No;
            }
        }
        for term in terms {
            if !row.name.contains(term) {
                match &row.metadata {
                    Some(text) if text.contains(term) => {}
                    None if metadata => return Match::Pending,
                    _ => return Match::No,
                }
            }
        }
        result
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sidecar {
    edited: Option<bool>,
    medium: Option<Medium>,
}

impl Sidecar {
    fn read(raw: &Path) -> Self {
        let Some(path) = crate::worker::sidecar_of(raw) else { return Self::default() };
        let edited = match fs::metadata(&path) {
            Ok(md) => md.is_file(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(_) => return Self::default(),
        };
        // Existence and readability are different: even an unread recipe is
        // an edit. No recipe is not evidence that the subject wasn't film.
        let medium = edited.then(|| read_json::<Recipe>(&path, 8 << 20).ok()).flatten().map(|r| {
            match r.develop.and_then(|d| d.film).map(|film| film.kind) {
                Some(FilmKind::BlackAndWhite) => Medium::Bw,
                Some(FilmKind::Colour) => Medium::Colour,
                None => Medium::Digital,
            }
        });
        Self { edited: Some(edited), medium }
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path, limit: u64) -> io::Result<T> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file too large"));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

// Marks live with the settings, not in the disposable thumbnail cache.
// One small file per folder; include the folder itself so even a hash
// collision can't transfer marks. Keep the original filename bytes (two
// different names can have exactly the same lossy display string).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marks {
    folder: Vec<u8>,
    files: HashMap<String, Mark>,
}

fn key(path: &Path) -> String {
    use std::fmt::Write;
    let mut key = String::new();
    if let Some(name) = path.file_name() {
        for b in name.as_encoded_bytes() {
            let _ = write!(key, "{b:02x}");
        }
    }
    key
}

fn marks_path(dir: &Path, folder: &Path) -> PathBuf {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in folder.as_os_str().as_encoded_bytes() {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    dir.join(format!("{hash:016x}.json"))
}

impl Marks {
    fn read(path: &Path, folder: &Path) -> io::Result<Self> {
        let bytes = folder.as_os_str().as_encoded_bytes();
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self { folder: bytes.to_vec(), files: HashMap::new() });
            }
            Err(e) => return Err(e),
            Ok(md) if !md.is_file() => return Err(io::Error::other("not a regular marks file")),
            Ok(_) => {}
        }
        let marks: Self = read_json(path, 32 << 20)?;
        if marks.folder != bytes || marks.files.values().any(|m| m.stars > 5) {
            return Err(io::Error::other("unrecognised contact sheet marks"));
        }
        Ok(marks)
    }

    fn get(&self, path: &Path) -> Mark {
        if self.files.is_empty() {
            return Mark::default();
        }
        self.files.get(&key(path)).copied().unwrap_or_default()
    }

    fn pair(&self, path: &Path, original: Option<&Path>) -> [Mark; 2] {
        [self.get(path), original.map(|p| self.get(p)).unwrap_or_default()]
    }
}

struct Row {
    name: String,
    original: Option<PathBuf>,
    saved: [Mark; 2],
    // A completed but unreadable sidecar is a result, not a pending job.
    recipe: Option<Sidecar>,
    // None: not yet read; empty: read, but no metadata available.
    metadata: Option<String>,
    // Recheck only the affected rows as each scan batch lands.
    matched: Option<Match>,
}

impl Row {
    // Older versions could mark the RAF and the DNG independently. Do not
    // rewrite either on scan, or hide a pick or a higher star rating.
    fn mark(&self) -> Mark {
        let [a, b] = self.saved;
        Mark { stars: a.stars.max(b.stars), picked: a.picked || b.picked }
    }
}

#[derive(Default)]
pub(super) struct SheetIndex {
    folder: PathBuf,
    generation: Option<u64>,
    positions: HashMap<PathBuf, usize>,
    rows: Vec<Row>,
    visible: Vec<usize>,
    filter: Filter,
    dirty: bool,
    invalid: bool,
    recipes: Option<Scan<Sidecar>>,
    metadata: Option<Scan<String>>,
}

fn settings() -> io::Result<PathBuf> {
    mimizan_core::home::settings_dir()
        .map(|dir| dir.join("contact-sheet"))
        .ok_or_else(|| io::Error::other("no settings folder for contact sheet marks"))
}

impl SheetIndex {
    pub fn visible(&self) -> &[usize] {
        &self.visible
    }

    pub fn matching(&self, path: &Path) -> Match {
        let Some(&i) = self.positions.get(path) else { return Match::No };
        if self.filter.active() {
            self.rows[i].matched.unwrap_or(Match::No)
        } else {
            Match::Yes
        }
    }

    pub fn scanning(&self) -> bool {
        self.recipes.is_some() || self.metadata.is_some()
    }

    pub fn invalidate(&mut self) {
        // Also called on closing the sheet: wake any worker blocked on
        // a full queue, even if there will be no more frames to poll it.
        self.recipes = None;
        self.metadata = None;
        self.invalid = true;
    }

    pub fn edited(&self, path: &Path) -> Option<bool> {
        self.rows[*self.positions.get(path)?].recipe?.edited
    }

    pub fn mark(&self, path: &Path) -> Mark {
        self.positions.get(path).map_or(Mark::default(), |&i| self.rows[i].mark())
    }

    pub fn set_marks(&mut self, changes: &[(PathBuf, Mark)]) -> io::Result<()> {
        self.save(&settings()?, changes)
    }

    fn save(&mut self, dir: &Path, changes: &[(PathBuf, Mark)]) -> io::Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        let path = marks_path(dir, &self.folder);
        // Lock the stable neighbour, not the file replaced by the rename.
        // Merge changes to other frames; never replace a concurrent edit to
        // the same frame or an unreadable file with our stale view.
        let lock =
            File::options().write(true).create(true).truncate(false).open(path.with_extension("lock"))?;
        lock.try_lock()?;
        let mut marks = Marks::read(&path, &self.folder)?;
        for (raw, mark) in changes {
            if !self.positions.contains_key(raw) || mark.stars > 5 {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid contact sheet mark"));
            }
            let row = &self.rows[self.positions[raw]];
            let [a, b] = row.saved;
            for (path, saved) in std::iter::once(raw).chain(row.original.iter()).zip(row.saved) {
                let mut next = *mark;
                // A pick shouldn't settle an old disagreement over stars.
                if a.stars != 0 && b.stars != 0 && mark.stars == row.mark().stars {
                    next.stars = saved.stars;
                }
                let current = marks.get(path);
                if current != saved && current != next {
                    return Err(io::Error::other("marks changed elsewhere; refresh the folder"));
                }
                if next == Mark::default() {
                    marks.files.remove(&key(path));
                } else {
                    marks.files.insert(key(path), next);
                }
            }
        }
        let bytes = serde_json::to_vec(&marks)?;
        if bytes.len() > 32 << 20 {
            return Err(io::Error::other("too many contact sheet marks"));
        }
        mimizan_core::outfile::write_bytes(&path, &bytes)?;
        for (raw, _) in changes {
            let row = &mut self.rows[self.positions[raw]];
            row.saved = marks.pair(raw, row.original.as_deref());
            row.matched = None;
        }
        self.dirty = true;
        Ok(())
    }

    pub fn note_meta(&mut self, entry: &Entry) {
        if let (Some(&i), Some(meta)) = (self.positions.get(&entry.path), &entry.meta) {
            let row = &mut self.rows[i];
            row.metadata = Some(words(meta));
            if !self.filter.query.trim().is_empty() {
                row.matched = None;
                self.dirty = true;
            }
        }
    }

    pub fn update(&mut self, folder: &Folder, ctx: &egui::Context, filter: &Filter) {
        let fresh = self.folder != folder.path || self.generation != Some(folder.generation);
        if fresh {
            self.folder.clone_from(&folder.path);
            self.generation = Some(folder.generation);
            self.positions.clear();
            self.rows.clear();
            self.metadata = None;
            self.recipes = None;
        }
        let changed = fresh || self.invalid || self.rows.len() != folder.entries.len();
        if changed {
            self.relist(folder, ctx, fresh);
        }
        let search = !filter.query.trim().is_empty();
        if !search {
            self.metadata = None;
        } else if changed || self.filter.query.trim().is_empty() {
            let jobs: Vec<_> = folder
                .entries
                .iter()
                .zip(&self.rows)
                .filter(|(_, row)| row.metadata.is_none())
                .map(|(e, _)| (e.path.clone(), (e.size, e.modified)))
                .collect();
            let cache = browser::cache_dir();
            self.metadata = scan(ctx, jobs, move |path, (size, modified)| {
                metadata(path, size, modified, cache.as_deref())
            });
        }
        let recipes_ended = poll(&mut self.recipes, ctx, |path, recipe| {
            if let Some(&i) = self.positions.get(path) {
                let row = &mut self.rows[i];
                row.recipe = Some(recipe);
                if filter.needs_recipe() {
                    row.matched = None;
                    self.dirty = true;
                }
            }
        });
        let metadata_ended = poll(&mut self.metadata, ctx, |path, text| {
            if let Some(&i) = self.positions.get(path) {
                let row = &mut self.rows[i];
                // A thumbnail may already have delivered the full metadata.
                row.metadata.get_or_insert(text);
                row.matched = None;
                self.dirty = true;
            }
        });
        // A failed spawn or an early disconnect can leave rows without
        // results. Only a live worker can keep those matches pending.
        let ended = (recipes_ended && filter.needs_recipe()) || metadata_ended;
        let new_filter = self.filter != *filter;
        if self.dirty || new_filter || ended {
            self.filter.clone_from(filter);
            self.dirty = false;
            self.visible.clear();
            if !filter.active() {
                self.visible.extend(0..folder.entries.len());
            } else {
                let query = filter.query.to_lowercase();
                let terms: Vec<_> = query.split_whitespace().collect();
                for (i, row) in self.rows.iter_mut().enumerate() {
                    if changed
                        || new_filter
                        || row.matched.is_none()
                        || (ended && row.matched == Some(Match::Pending))
                    {
                        row.matched = Some(filter.matches(
                            row,
                            &terms,
                            self.recipes.is_some(),
                            self.metadata.is_some(),
                        ));
                    }
                    if row.matched == Some(Match::Yes) {
                        self.visible.push(i);
                    }
                }
            }
        }
    }

    fn relist(&mut self, folder: &Folder, ctx: &egui::Context, fresh: bool) {
        let mut marks = None;
        let mut previous: Vec<_> = self.rows.drain(..).map(Some).collect();
        let old_positions = std::mem::take(&mut self.positions);
        self.positions.reserve(folder.entries.len());
        self.rows.reserve(folder.entries.len());
        let mut jobs = Vec::new();
        for (i, entry) in folder.entries.iter().enumerate() {
            let old = old_positions
                .get(&entry.path)
                .and_then(|&j| previous[j].take())
                .filter(|row| row.original == entry.original);
            let row = if let Some(mut row) = old {
                // The strip may have delivered a full reading while the
                // sheet was closed and not listening for thumbnails.
                if self.invalid {
                    row.recipe = None;
                    if let Some(meta) = entry.meta.as_ref() {
                        row.metadata = Some(words(meta));
                    }
                }
                row
            } else {
                let book = marks.get_or_insert_with(|| {
                    settings()
                        .and_then(|dir| Marks::read(&marks_path(&dir, &folder.path), &folder.path))
                        .map_err(|e| tracing::warn!("contact sheet marks: {e}"))
                        .ok()
                });
                let mut name = entry.name.to_lowercase();
                if let Some(raf) = entry.original.as_deref().and_then(Path::file_name) {
                    name.push(' ');
                    name.push_str(&raf.to_string_lossy().to_lowercase());
                }
                Row {
                    name,
                    original: entry.original.clone(),
                    saved: book
                        .as_ref()
                        .map(|m| m.pair(&entry.path, entry.original.as_deref()))
                        .unwrap_or_default(),
                    recipe: None,
                    metadata: entry.meta.as_ref().map(words),
                    matched: None,
                }
            };
            if row.recipe.is_none() {
                jobs.push((entry.path.clone(), ()));
            }
            self.positions.insert(entry.path.clone(), i);
            self.rows.push(row);
        }
        if fresh || self.invalid || !jobs.is_empty() {
            self.recipes = scan(ctx, jobs, |path, ()| Sidecar::read(path));
        }
        self.invalid = false;
        self.dirty = true;
    }
}

// A separate bounded channel for each scan: replacing the receiver cancels
// its producer and makes it impossible to take a result from an old folder.
type Scan<T> = Receiver<Vec<(PathBuf, T)>>;

fn scan<J: Send + 'static, T: Send + 'static>(
    ctx: &egui::Context,
    jobs: Vec<(PathBuf, J)>,
    read: impl Fn(&Path, J) -> T + Send + 'static,
) -> Option<Scan<T>> {
    if jobs.is_empty() {
        return None;
    }
    let ctx = ctx.clone();
    let (tx, rx) = sync_channel(4);
    std::thread::Builder::new()
        .name("mimizan-sheet".into())
        .spawn(move || {
            let mut batch = Vec::new();
            let mut start = Instant::now();
            for (path, job) in jobs {
                let value = read(&path, job);
                batch.push((path, value));
                if batch.len() >= 256 || start.elapsed() >= Duration::from_millis(40) {
                    if tx.send(std::mem::take(&mut batch)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                    start = Instant::now();
                }
            }
            if !batch.is_empty() {
                let _ = tx.send(batch);
            }
            drop(tx);
            ctx.request_repaint();
        })
        .ok()?;
    Some(rx)
}

/// True on the frame when the worker disconnects, even without a final batch.
fn poll<T>(scan: &mut Option<Scan<T>>, ctx: &egui::Context, mut take: impl FnMut(&Path, T)) -> bool {
    let Some(rx) = scan else { return false };
    for _ in 0..4 {
        match rx.try_recv() {
            Ok(batch) => {
                for (path, value) in batch {
                    take(&path, value);
                }
            }
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                *scan = None;
                return true;
            }
        }
    }
    ctx.request_repaint();
    false
}

fn words(meta: &Meta) -> String {
    let e = &meta.exposure;
    let summary = e.summary();
    let captured = e.captured.as_deref().unwrap_or_default();
    format!(
        "{} {} {} {} {} {} {}",
        meta.make,
        meta.model,
        e.lens.as_deref().unwrap_or_default(),
        captured,
        captured.replacen(':', "-", 2),
        summary,
        summary.replace(' ', "").replace("f/", "f")
    )
    .to_lowercase()
}

fn metadata(path: &Path, size: u64, modified: SystemTime, cache: Option<&Path>) -> String {
    // Reading the tiny JSON alone works even if both PNGs have been evicted.
    if let Some(dir) = cache {
        let key = browser::cache_key(path, size, modified);
        if let Ok(meta) = read_json::<Meta>(&dir.join(format!("{key}.json")), 64 << 10) {
            return words(&meta);
        }
    }
    let mut meta = Meta {
        make: String::new(),
        model: String::new(),
        exposure: Exposure::default(),
        width: 0,
        height: 0,
        xtrans: false,
    };
    if let Ok(mut file) = File::open(path) {
        let _ = header(&mut file, &mut meta);
    }
    words(&meta)
}

// raw_source would read the whole RAW, and a memory map can fault on a
// removable card. Read only TIFF header tags; never follow pixel offsets,
// maker notes or chains of next-directory pointers.
fn header(file: &mut File, meta: &mut Meta) -> io::Result<()> {
    let mut start = [0; 16];
    file.read_exact(&mut start)?;
    if &start == b"FUJIFILMCCD-RAW " {
        // The RAF's JPEG starts at the big-endian offset in word 21.
        file.seek(SeekFrom::Start(84))?;
        let mut offset = [0; 4];
        file.read_exact(&mut offset)?;
        file.seek(SeekFrom::Start(u64::from(u32::from_be_bytes(offset))))?;
        let mut bytes = Vec::with_capacity(64 << 10);
        file.take(64 << 10).read_to_end(&mut bytes)?;
        if let Some(at) = bytes.windows(6).position(|b| b == b"Exif\0\0") {
            tags(&bytes[at + 6..], None, meta);
        }
    } else if &start[4..8] == b"ftyp" {
        // CR3: the camera and exposure are in two separate TIFF boxes.
        let mut bytes = Vec::with_capacity(64 << 10);
        file.take(64 << 10).read_to_end(&mut bytes)?;
        for name in [b"CMT1", b"CMT2"] {
            if let Some(at) = bytes.windows(4).position(|b| b == name) {
                tags(&bytes[at + 4..], None, meta);
            }
        }
    } else {
        let mut bytes = Vec::with_capacity(8192);
        bytes.extend(start);
        file.take(8192 - 16).read_to_end(&mut bytes)?;
        tags(&bytes, Some(file), meta);
    }
    Ok(())
}

fn tags(bytes: &[u8], mut file: Option<&mut File>, meta: &mut Meta) -> Option<()> {
    let le = match bytes.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let short = |b: &[u8]| {
        if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        }
    };
    let long = |b: &[u8]| {
        let word = [b[0], b[1], b[2], b[3]];
        if le {
            u32::from_le_bytes(word)
        } else {
            u32::from_be_bytes(word)
        }
    };
    // A DNG can put its directories *after* the pixels. Seek directly to
    // them, with a hard cap on both the reads and their sizes.
    let mut reads = 16;
    let mut read = |at: usize, n: usize| {
        if let Some(slice) = bytes.get(at..).and_then(|b| b.get(..n)) {
            return Some(Cow::Borrowed(slice));
        }
        if reads == 0 || n > 8192 {
            return None;
        }
        reads -= 1;
        let f = file.as_mut()?;
        f.seek(SeekFrom::Start(at as u64)).ok()?;
        let mut buf = vec![0; n];
        f.read_exact(&mut buf).ok()?;
        Some(Cow::Owned(buf))
    };
    let mut offset = long(bytes.get(4..8)?) as usize;
    for _ in 0..2 {
        let count = usize::from(short(&read(offset, 2)?));
        let entries = read(offset.checked_add(2)?, count * 12)?;
        offset = 0;
        for field in entries.as_chunks::<12>().0 {
            let tag = short(field);
            let kind = short(&field[2..]);
            let n = long(&field[4..]) as usize;
            let value = &field[8..];
            let at = long(value) as usize;
            let exposure = &mut meta.exposure;
            match (tag, kind, n) {
                (0x8769, 4, 1) => offset = at, // EXIF directory
                (0x8827, 3, 1) => exposure.iso = Some(u32::from(short(value))),
                (0x8827 | 0x8833, 4, 1) => exposure.iso = Some(long(value)),
                (0x829a | 0x829d | 0x920a, 5, 1) => {
                    let Some(pair) = read(at, 8) else { continue };
                    let (num, den) = (long(&pair), long(&pair[4..]));
                    if den == 0 {
                        continue;
                    }
                    let ratio = f64::from(num) / f64::from(den);
                    match tag {
                        0x829a => exposure.time = Some((num, den)),
                        0x829d => exposure.fnumber = Some(ratio),
                        _ => exposure.focal_mm = Some(ratio),
                    }
                }
                (0x10f | 0x110 | 0x9003 | 0x9004 | 0xa434 | 0xc614, 2, 1..=512) => {
                    let data = if n <= 4 { Some(Cow::Borrowed(&value[..n])) } else { read(at, n) };
                    let Some(data) = data else { continue };
                    let text = String::from_utf8_lossy(&data).trim_end_matches('\0').trim().to_string();
                    match tag {
                        0x10f => meta.make = text,
                        0x110 => meta.model = text,
                        0xc614 if meta.model.is_empty() => meta.model = text,
                        0x9003 => exposure.captured = Some(text),
                        0x9004 if exposure.captured.is_none() => exposure.captured = Some(text),
                        0xa434 => exposure.lens = Some(text),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if offset == 0 {
            break;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::Sort;
    use mimizan_core::film::Film;
    use mimizan_core::recipe::Develop;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("mimizan-sheet-{}-{name}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn finish(index: &mut SheetIndex, folder: &Folder, filter: &Filter) {
        let ctx = egui::Context::default();
        let start = Instant::now();
        loop {
            index.update(folder, &ctx, filter);
            if !index.scanning() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
    }

    // TIFF root: Make and Model, then an EXIF directory with ISO, time,
    // aperture and focal length. No pixel data, not even a preview.
    fn tiff() -> Vec<u8> {
        let mut data = b"II\x2A\0\x08\0\0\0\x03\0".to_vec();
        let entry = |dst: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
            dst.extend(tag.to_le_bytes());
            dst.extend(kind.to_le_bytes());
            dst.extend(count.to_le_bytes());
            dst.extend(value.to_le_bytes());
        };
        entry(&mut data, 0x10f, 2, 6, 50);
        entry(&mut data, 0x110, 2, 4, u32::from_le_bytes(*b"D70\0"));
        entry(&mut data, 0x8769, 4, 1, 56);
        data.extend(b"\0\0\0\0Nikon\0\x04\0");
        entry(&mut data, 0x8827, 3, 1, 400);
        entry(&mut data, 0x829a, 5, 1, 110);
        entry(&mut data, 0x829d, 5, 1, 118);
        entry(&mut data, 0x920a, 5, 1, 126);
        for n in [0u32, 1, 125, 56, 10, 50, 1] {
            data.extend(n.to_le_bytes());
        }
        data
    }

    #[test]
    fn only_confirmed_matches_appear_as_recipe_and_search_batches_arrive() {
        let dir = Dir::new("pending");
        let a = dir.0.join("a.nef");
        let b = dir.0.join("b.nef");
        let c = dir.0.join("nikon.nef");
        for raw in [&a, &b, &c] {
            fs::write(raw, b"").unwrap();
        }
        let folder = Folder::scan(&dir.0, Sort::Name, 1).unwrap();
        let ctx = egui::Context::default();
        let mut index = SheetIndex::default();
        finish(&mut index, &folder, &Filter::default());
        let mut filter = Filter {
            query: "nikon".into(),
            edited: Some(true),
            medium: Some(Medium::Bw),
            ..Default::default()
        };

        // Control arrival order without racing actual filesystem workers.
        index.invalidate();
        index.relist(&folder, &ctx, false);
        index.filter = filter.clone();
        let (recipes, rx) = sync_channel(1);
        index.recipes = Some(rx);
        let (metadata, rx) = sync_channel(1);
        index.metadata = Some(rx);
        index.update(&folder, &ctx, &filter);
        assert!(index.visible().is_empty());
        assert_eq!(index.matching(&a), Match::Pending);
        assert_eq!(index.matching(&c), Match::Pending);

        let film = Sidecar { edited: Some(true), medium: Some(Medium::Bw) };
        recipes.send(vec![(a.clone(), film), (b.clone(), Sidecar::default()), (c.clone(), film)]).unwrap();
        index.update(&folder, &ctx, &filter);
        assert_eq!(index.visible(), &[2]); // Filename alone confirms the search.
        assert_eq!(index.matching(&a), Match::Pending);
        assert_eq!(index.matching(&b), Match::No); // Unreadable is final.
        assert_eq!(index.matching(&c), Match::Yes);
        filter.picked = true;
        index.update(&folder, &ctx, &filter);
        assert_eq!(index.matching(&a), Match::No);
        filter.picked = false;
        metadata.send(vec![(a.clone(), "nikon".into())]).unwrap();
        index.update(&folder, &ctx, &filter);
        assert_eq!(index.visible(), &[0, 2]);
        assert_eq!(index.matching(&a), Match::Yes);
        assert_eq!(index.matching(&dir.0.join("gone.nef")), Match::No);
    }

    #[test]
    fn failed_or_disconnected_scans_do_not_strand_pending_rows() {
        let dir = Dir::new("disconnect");
        let raw = dir.0.join("a.nef");
        fs::write(&raw, b"").unwrap();
        let folder = Folder::scan(&dir.0, Sort::Name, 1).unwrap();
        let ctx = egui::Context::default();
        let mut index = SheetIndex::default();
        finish(&mut index, &folder, &Filter::default());
        index.invalidate();
        index.relist(&folder, &ctx, false);
        let filter = Filter { edited: Some(false), ..Default::default() };
        index.recipes = None; // Worker failed to start; do not assume unedited.
        index.update(&folder, &ctx, &filter);
        assert_eq!(index.matching(&raw), Match::No);

        let (recipes, rx) = sync_channel(1);
        index.recipes = Some(rx);
        let (metadata, rx) = sync_channel(1);
        index.metadata = Some(rx);
        let filter = Filter { query: "nikon".into(), ..filter };
        index.filter = filter.clone();
        index.rows[0].matched = None;
        index.dirty = true;
        index.update(&folder, &ctx, &filter);
        assert_eq!(index.matching(&raw), Match::Pending);
        drop(recipes);
        index.update(&folder, &ctx, &filter);
        assert_eq!(index.matching(&raw), Match::No);
        let filter = Filter { edited: None, ..filter };
        index.update(&folder, &ctx, &filter);
        assert_eq!(index.matching(&raw), Match::Pending);
        drop(metadata);
        index.update(&folder, &ctx, &filter);
        assert_eq!(index.matching(&raw), Match::No);
        assert!(index.visible().is_empty() && !index.scanning());
    }

    #[test]
    fn search_offscreen_without_pixels_in_folder_order() {
        let dir = Dir::new("search");
        let raw = dir.0.join("Été-10.NEF");
        fs::write(&raw, tiff()).unwrap();
        fs::write(dir.0.join("Été-2.NEF"), b"").unwrap();
        let mut folder = Folder::scan(&dir.0, Sort::Name, 0).unwrap();
        let mut index = SheetIndex::default();
        let filter =
            Filter { query: "ÉTÉ NEF NiKon d70 ISO400 1/125 f/5.6 50mm".into(), ..Default::default() };
        finish(&mut index, &folder, &filter);
        assert_eq!(index.visible(), &[1]);
        assert!(folder.entries.iter().all(|e| e.thumb.is_none() && e.meta.is_none()));
        folder.entries.reverse();
        index.invalidate();
        finish(&mut index, &folder, &filter);
        assert_eq!(index.visible(), &[0]);
        folder.entries.remove(0);
        finish(&mut index, &folder, &filter);
        assert!(index.visible().is_empty());
        let name_only = Filter { query: "éTé-2".into(), ..Default::default() };
        finish(&mut index, &folder, &name_only);
        assert_eq!(index.visible(), &[0]);
    }

    #[test]
    fn far_dng_directory_and_embedded_exif_use_their_own_offsets() {
        let dir = Dir::new("headers");
        let read = |name: &str, bytes: Vec<u8>| {
            let raw = dir.0.join(name);
            fs::write(&raw, &bytes).unwrap();
            metadata(&raw, bytes.len() as u64, SystemTime::UNIX_EPOCH, None)
        };
        let mut dng = tiff();
        dng[4..8].copy_from_slice(&32768u32.to_le_bytes());
        let root = dng[8..50].to_vec();
        dng.resize(32768, 0);
        dng.extend(root);
        assert!(read("far.dng", dng).contains("nikon d70"));
        let mut raf = b"FUJIFILMCCD-RAW ".to_vec();
        raf.resize(84, 0);
        raf.extend(88u32.to_be_bytes());
        raf.extend(b"\xff\xd8\xff\xe1\0\0Exif\0\0");
        raf.extend(tiff());
        assert!(read("embedded.raf", raf).contains("1/125"));
        let mut cr3 = b"\0\0\0\x10ftypcrx \0\0\0\0CMT1".to_vec();
        cr3.extend(tiff());
        assert!(read("boxes.cr3", cr3).contains("f/5.6"));
    }

    #[test]
    fn search_uses_cached_json_alone_and_tolerates_truncated_headers() {
        let dir = Dir::new("cache");
        let path = dir.0.join("missing.raf");
        let mut meta = Meta {
            make: "Fuji".into(),
            model: "X-T5".into(),
            exposure: Exposure {
                lens: Some("Fujinon".into()),
                captured: Some("2026:02:03".into()),
                ..Default::default()
            },
            width: 1,
            height: 1,
            xtrans: true,
        };
        let modified = SystemTime::UNIX_EPOCH;
        let key = browser::cache_key(&path, 42, modified);
        fs::write(dir.0.join(format!("{key}.json")), serde_json::to_vec(&meta).unwrap()).unwrap();
        let text = metadata(&path, 42, modified, Some(&dir.0));
        assert!(text.contains("fuji x-t5 fujinon 2026:02:03"));
        assert!(!metadata(&path, 43, modified, Some(&dir.0)).contains("fuji"));
        fs::write(&path, b"").unwrap();
        let mut folder = Folder::scan(&dir.0, Sort::Name, 1).unwrap();
        let mut index = SheetIndex::default();
        let filter = Filter { query: "Fujinon 2026-02-03".into(), ..Default::default() };
        finish(&mut index, &folder, &filter);
        assert!(index.visible().is_empty());
        folder.entries[0].meta = Some(meta.clone());
        index.note_meta(&folder.entries[0]);
        finish(&mut index, &folder, &filter);
        assert_eq!(index.visible(), &[0]);
        let rescanned = Folder::scan(&dir.0, Sort::Name, 2).unwrap();
        finish(&mut index, &rescanned, &filter);
        assert!(index.visible().is_empty());
        let bytes = tiff();
        for n in 0..bytes.len() {
            tags(&bytes[..n], None, &mut meta);
        }
        tags(b"MM\0\x2a\0\0\0\x08\0\x01\x88\x27\0\x03\0\0\0\x01\x03\x20\0\0", None, &mut meta);
        assert_eq!(meta.exposure.iso, Some(800));
    }

    #[test]
    fn sidecar_existence_is_independent_of_known_medium() {
        let dir = Dir::new("sidecars");
        let raw = dir.0.join("shot.dng");
        fs::write(&raw, b"").unwrap();
        let sidecar = crate::worker::sidecar_of(&raw).unwrap();
        let folder = Folder::scan(&dir.0, Sort::Name, 1).unwrap();
        let mut index = SheetIndex::default();
        let mut filter = Filter { edited: Some(false), ..Default::default() };
        finish(&mut index, &folder, &filter);
        assert_eq!(index.visible(), &[0]);
        filter.edited = Some(true);
        filter.medium = Some(Medium::Digital);
        fs::write(&sidecar, b"{").unwrap();
        index.invalidate();
        finish(&mut index, &folder, &filter);
        assert_eq!(index.edited(&raw), Some(true));
        assert!(index.visible().is_empty());
        for (medium, kind) in [
            (Medium::Digital, None),
            (Medium::Bw, Some(FilmKind::BlackAndWhite)),
            (Medium::Colour, Some(FilmKind::Colour)),
        ] {
            let film = kind.map(|kind| Film { kind, ..Default::default() });
            Recipe { develop: Some(Develop { film, ..Default::default() }), ..Default::default() }
                .save(&sidecar)
                .unwrap();
            index.invalidate();
            filter.medium = Some(medium);
            finish(&mut index, &folder, &filter);
            assert_eq!(index.visible(), &[0]);
        }
    }

    #[test]
    fn both_fuji_names_find_one_frame_and_share_marks_without_a_thumbnail() {
        let dir = Dir::new("fuji-marks");
        let raf = dir.0.join("frame.RAF");
        let dng = dir.0.join("frame.dng");
        fs::write(&raf, crate::fuji::test_raf()).unwrap();
        fs::write(&dng, crate::fuji::test_dng()).unwrap();
        let folder = Folder::scan(&dir.0, Sort::Name, 1).unwrap();
        assert_eq!(folder.entries.len(), 1);
        assert_eq!(folder.entries[0].path, dng);
        let filter = Filter { query: "frame.raf frame.dng".into(), ..Default::default() };
        let mut index = SheetIndex::default();
        finish(&mut index, &folder, &filter);
        assert_eq!(index.visible(), &[0]);
        let root = dir.0.join("settings");
        let pick = Mark { stars: 5, picked: true };
        index.save(&root, &[(dng.clone(), pick)]).unwrap();
        let path = marks_path(&root, &dir.0);
        let mut book = Marks::read(&path, &dir.0).unwrap();
        assert_eq!(book.pair(&dng, Some(&raf)), [pick, pick]);
        let prior = Mark { stars: 2, picked: false };
        book.files.insert(key(&dng), prior);
        fs::write(&path, serde_json::to_vec(&book).unwrap()).unwrap();
        assert!(index.save(&root, &[(dng.clone(), Mark::default())]).is_err());
        index.rows[0].saved = book.pair(&dng, Some(&raf));
        assert_eq!(index.mark(&dng), pick);
        let unpicked = Mark { picked: false, ..pick };
        index.save(&root, &[(dng.clone(), unpicked)]).unwrap();
        assert_eq!(Marks::read(&path, &dir.0).unwrap().pair(&dng, Some(&raf)), [prior, unpicked]);
        index.save(&root, &[(dng.clone(), Mark::default())]).unwrap();
        assert!(Marks::read(&path, &dir.0).unwrap().files.is_empty());
    }

    #[test]
    fn batch_marks_keep_other_frames_and_refuse_stale_or_unread_files() {
        let dir = Dir::new("marks");
        let a = dir.0.join("one.dng");
        let b = dir.0.join("one.nef");
        fs::write(&a, b"").unwrap();
        fs::write(&b, b"").unwrap();
        let folder = Folder::scan(&dir.0, Sort::Name, 1).unwrap();
        let root = dir.0.join("settings");
        let mut first = SheetIndex::default();
        let mut second = SheetIndex::default();
        let filter = Filter { min_stars: 4, picked: true, ..Default::default() };
        finish(&mut first, &folder, &filter);
        finish(&mut second, &folder, &filter);
        let pick = Mark { stars: 5, picked: true };
        let rated = Mark { stars: 4, picked: false };
        first.save(&root, &[(a.clone(), pick)]).unwrap();
        finish(&mut first, &folder, &filter);
        assert_eq!(first.visible(), &[0]);
        second.save(&root, &[(b.clone(), rated)]).unwrap();
        let path = marks_path(&root, &folder.path);
        let saved = Marks::read(&path, &folder.path).unwrap();
        assert_eq!(saved.get(&a), pick);
        assert_eq!(saved.get(&b), rated);
        assert!(second.save(&root, &[(b.clone(), pick), (a.clone(), rated)]).is_err());
        assert_eq!(Marks::read(&path, &folder.path).unwrap().get(&b), rated);
        assert_eq!(second.mark(&b), rated);
        assert!(first.save(&root, &[(a.clone(), Mark { stars: 6, picked: false })]).is_err());
        first.save(&root, &[(a.clone(), Mark::default())]).unwrap();
        assert_eq!(Marks::read(&path, &folder.path).unwrap().get(&a), Mark::default());
        fs::write(&path, b"not JSON").unwrap();
        assert!(first.save(&root, &[(a.clone(), pick)]).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"not JSON");
        assert!(!crate::worker::sidecar_of(&a).unwrap().exists());
    }
}
